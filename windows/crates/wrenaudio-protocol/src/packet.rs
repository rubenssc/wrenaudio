use crate::{ProtocolError as E, ReplayWindow};
use chacha20poly1305::{
    aead::{Aead, AeadInPlace, Payload},
    ChaCha20Poly1305, KeyInit,
};

const TAG_SIZE: usize = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioPacketHeader {
    pub flags: u8,
    pub stream_id: u16,
    pub seq: u32,
    pub timestamp_samples: u32,
    pub session_token_low32: u32,
}

impl AudioPacketHeader {
    pub const MAGIC_VER: u8 = 0xA1;
    pub const SIZE: usize = 16;
    pub const SPEAKER: u8 = 1;
    pub const RAW_PCM: u8 = 2;
    pub const BIND: u8 = 4;
    pub const DTX_SILENCE: u8 = 8;

    pub fn encode(self) -> [u8; Self::SIZE] {
        let mut out = [0; Self::SIZE];
        out[0] = Self::MAGIC_VER;
        out[1] = self.flags;
        out[2..4].copy_from_slice(&self.stream_id.to_be_bytes());
        out[4..8].copy_from_slice(&self.seq.to_be_bytes());
        out[8..12].copy_from_slice(&self.timestamp_samples.to_be_bytes());
        out[12..16].copy_from_slice(&self.session_token_low32.to_be_bytes());
        out
    }

    pub fn decode(data: &[u8]) -> Result<Self, E> {
        if data.len() < Self::SIZE {
            return Err(E::InvalidPacket);
        }
        if data[0] != Self::MAGIC_VER {
            return Err(E::InvalidMagic);
        }
        Ok(Self {
            flags: data[1],
            stream_id: u16::from_be_bytes(data[2..4].try_into().unwrap()),
            seq: u32::from_be_bytes(data[4..8].try_into().unwrap()),
            timestamp_samples: u32::from_be_bytes(data[8..12].try_into().unwrap()),
            session_token_low32: u32::from_be_bytes(data[12..16].try_into().unwrap()),
        })
    }

    pub fn nonce(self) -> [u8; 12] {
        let mut nonce = [0; 12];
        nonce[2..4].copy_from_slice(&self.stream_id.to_be_bytes());
        nonce[8..12].copy_from_slice(&self.seq.to_be_bytes());
        nonce
    }

    fn validate(self, payload: &[u8]) -> Result<(), E> {
        if self.flags & !0x0f != 0 || self.flags & Self::BIND != 0 && !payload.is_empty() {
            return Err(E::InvalidPacket);
        }
        Ok(())
    }
}

pub struct AudioPacketCipher {
    cipher: ChaCha20Poly1305,
}

impl AudioPacketCipher {
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            cipher: ChaCha20Poly1305::new(key.into()),
        }
    }

    /// Never reuse a (key, stream_id, seq) tuple, even after stopping a stream.
    pub fn seal(&self, header: AudioPacketHeader, plaintext: &[u8]) -> Result<Vec<u8>, E> {
        let mut out = Vec::new();
        self.seal_into(header, plaintext, &mut out)?;
        Ok(out)
    }

    /// Replace `out` with the datagram, reusing its allocated capacity.
    pub fn seal_into(
        &self,
        header: AudioPacketHeader,
        plaintext: &[u8],
        out: &mut Vec<u8>,
    ) -> Result<(), E> {
        header.validate(plaintext)?;
        out.clear();
        out.reserve(AudioPacketHeader::SIZE + plaintext.len() + TAG_SIZE);
        out.extend_from_slice(&header.encode());
        out.extend_from_slice(plaintext);
        let (aad, body) = out.split_at_mut(AudioPacketHeader::SIZE);
        let Ok(tag) = self
            .cipher
            .encrypt_in_place_detached((&header.nonce()).into(), aad, body)
        else {
            out.clear();
            return Err(E::InvalidPacket);
        };
        out.extend_from_slice(&tag);
        Ok(())
    }

    /// Supply the replay window for the expected direction and stream ID.
    pub fn open(
        &self,
        replay: &mut ReplayWindow,
        datagram: &[u8],
    ) -> Result<(AudioPacketHeader, Vec<u8>), E> {
        if datagram.len() < AudioPacketHeader::SIZE + TAG_SIZE {
            return Err(E::InvalidPacket);
        }
        let header = AudioPacketHeader::decode(datagram)?;
        let seq = u64::from(header.seq);
        replay.check(seq)?;
        let (aad, body) = datagram.split_at(AudioPacketHeader::SIZE);
        let plaintext = self
            .cipher
            .decrypt((&header.nonce()).into(), Payload { msg: body, aad })
            .map_err(|_| E::DecryptionFailed)?;
        header.validate(&plaintext)?;
        replay.accept(seq)?;
        Ok((header, plaintext))
    }
}

/// Never reuse a (key, stream_id, seq) tuple, even after stopping a stream.
pub fn seal_audio_packet(
    key: &[u8; 32],
    header: AudioPacketHeader,
    plaintext: &[u8],
) -> Result<Vec<u8>, E> {
    AudioPacketCipher::new(key).seal(header, plaintext)
}

/// Supply the replay window for the expected direction and stream ID.
pub fn open_audio_packet(
    key: &[u8; 32],
    replay: &mut ReplayWindow,
    datagram: &[u8],
) -> Result<(AudioPacketHeader, Vec<u8>), E> {
    AudioPacketCipher::new(key).open(replay, datagram)
}
