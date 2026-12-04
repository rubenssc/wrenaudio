use crate::AudioError;
use opus2::{Application, Bitrate, Channels, Decoder, Encoder, Signal};
use wrenaudio_protocol::CodecPreset;

pub trait AudioCodec: Send {
    fn encode_i16(&mut self, pcm: &[i16]) -> Result<Vec<u8>, AudioError>;
    fn decode_i16(&mut self, packet: &[u8]) -> Result<Vec<i16>, AudioError>;
    fn decode_plc(&mut self) -> Result<Vec<i16>, AudioError>;
    /// Recover the previous frame without playing the supplied packet itself.
    fn decode_fec(&mut self, _next_packet: &[u8]) -> Result<Vec<i16>, AudioError> {
        self.decode_plc()
    }
    fn is_raw_pcm(&self) -> bool;
    fn preset(&self) -> CodecPreset;
}

pub fn available_preset(preset: CodecPreset) -> CodecPreset {
    preset
}

pub fn create_codec(preset: CodecPreset, channels: u8) -> Result<Box<dyn AudioCodec>, AudioError> {
    if preset != CodecPreset::RawPcm5ms {
        return Ok(Box::new(OpusCodec::new(preset, channels)?));
    }
    Ok(Box::new(RawPcmCodec::new(
        preset.frame_samples(),
        channels,
    )?))
}

pub struct RawPcmCodec {
    samples: usize,
    last: Vec<i16>,
    channels: usize,
    lost_frames: usize,
}

impl RawPcmCodec {
    pub fn new(frame_samples: u16, channels: u8) -> Result<Self, AudioError> {
        if !matches!(frame_samples, 240 | 480) || !matches!(channels, 1 | 2) {
            return Err(AudioError::InvalidFormat(
                "expected 5/10 ms and mono/stereo".into(),
            ));
        }
        let samples = usize::from(frame_samples) * usize::from(channels);
        Ok(Self {
            samples,
            last: vec![0; samples],
            channels: usize::from(channels),
            lost_frames: 3,
        })
    }

    fn check_size(&self, actual: usize, expected: usize) -> Result<(), AudioError> {
        if actual != expected {
            return Err(AudioError::Codec(format!(
                "expected {expected} items, got {actual}"
            )));
        }
        Ok(())
    }
}

impl AudioCodec for RawPcmCodec {
    fn encode_i16(&mut self, pcm: &[i16]) -> Result<Vec<u8>, AudioError> {
        self.check_size(pcm.len(), self.samples)?;
        Ok(pcm.iter().flat_map(|sample| sample.to_le_bytes()).collect())
    }

    fn decode_i16(&mut self, packet: &[u8]) -> Result<Vec<i16>, AudioError> {
        self.check_size(packet.len(), self.samples * 2)?;
        let (chunks, _) = packet.as_chunks::<2>();
        for (sample, bytes) in self.last.iter_mut().zip(chunks) {
            *sample = i16::from_le_bytes([bytes[0], bytes[1]]);
        }
        self.lost_frames = 0;
        Ok(self.last.clone())
    }

    fn decode_plc(&mut self) -> Result<Vec<i16>, AudioError> {
        if self.lost_frames >= 3 {
            return Ok(vec![0; self.samples]);
        }
        let frames = self.samples / self.channels;
        let tail = &self.last[self.samples - self.channels..];
        let mut pcm = Vec::with_capacity(self.samples);
        // Continue from the last sample of each channel instead of looping a waveform.
        for i in 0..frames {
            let t = (self.lost_frames * frames + i) as f32 / (3 * frames - 1) as f32;
            let fade = 0.5 * (1.0 + (std::f32::consts::PI * t).cos());
            pcm.extend(
                tail.iter()
                    .map(|&sample| (f32::from(sample) * fade).round() as i16),
            );
        }
        self.lost_frames += 1;
        Ok(pcm)
    }

    fn is_raw_pcm(&self) -> bool {
        true
    }
    fn preset(&self) -> CodecPreset {
        CodecPreset::RawPcm5ms
    }
}

pub struct OpusCodec {
    encoder: Encoder,
    decoder: Decoder,
    preset: CodecPreset,
    channels: usize,
}

impl OpusCodec {
    pub fn new(preset: CodecPreset, channels: u8) -> Result<Self, AudioError> {
        let layout = match channels {
            1 => Channels::Mono,
            2 => Channels::Stereo,
            _ => {
                return Err(AudioError::InvalidFormat(
                    "Opus requires mono or stereo".into(),
                ))
            }
        };
        let voice = channels == 1;
        let (application, bitrate) = match preset {
            CodecPreset::Opus10ms if voice => (Application::Voip, 64_000),
            CodecPreset::Opus10ms => (Application::Audio, 128_000),
            CodecPreset::Opus5ms => (Application::LowDelay, if voice { 64_000 } else { 160_000 }),
            CodecPreset::RawPcm5ms => {
                return Err(AudioError::InvalidFormat(
                    "PCM is not an Opus preset".into(),
                ))
            }
        };
        let adapt = |e: opus2::Error| AudioError::Codec(e.to_string());
        let mut encoder = Encoder::new(48_000, layout, application).map_err(adapt)?;
        encoder.set_bitrate(Bitrate::Bits(bitrate)).map_err(adapt)?;
        if preset == CodecPreset::Opus10ms {
            encoder.set_inband_fec(true).map_err(adapt)?;
            encoder
                .set_packet_loss_perc(if voice { 10 } else { 5 })
                .map_err(adapt)?;
            if voice {
                encoder.set_signal(Signal::Voice).map_err(adapt)?;
                encoder.set_dtx(true).map_err(adapt)?;
            }
        }
        let decoder = Decoder::new(48_000, layout).map_err(adapt)?;
        Ok(Self {
            encoder,
            decoder,
            preset,
            channels: usize::from(channels),
        })
    }

    fn decode(&mut self, packet: &[u8], fec: bool) -> Result<Vec<i16>, AudioError> {
        let expected = usize::from(self.preset.frame_samples());
        let mut pcm = vec![0; expected * self.channels];
        let frames = self
            .decoder
            .decode(packet, &mut pcm, fec)
            .map_err(|e| AudioError::Codec(e.to_string()))?;
        if frames != expected {
            return Err(AudioError::Codec("unexpected Opus frame duration".into()));
        }
        Ok(pcm)
    }
}

impl AudioCodec for OpusCodec {
    fn encode_i16(&mut self, pcm: &[i16]) -> Result<Vec<u8>, AudioError> {
        if pcm.len() != usize::from(self.preset.frame_samples()) * self.channels {
            return Err(AudioError::Codec("unexpected Opus sample count".into()));
        }
        let mut out = vec![0; 1275];
        let len = self
            .encoder
            .encode(pcm, &mut out)
            .map_err(|e| AudioError::Codec(e.to_string()))?;
        out.truncate(len);
        Ok(out)
    }

    fn decode_i16(&mut self, packet: &[u8]) -> Result<Vec<i16>, AudioError> {
        if packet.is_empty() {
            return Err(AudioError::Codec("empty Opus packet".into()));
        }
        self.decode(packet, false)
    }

    fn decode_plc(&mut self) -> Result<Vec<i16>, AudioError> {
        self.decode(&[], false)
    }
    fn decode_fec(&mut self, next_packet: &[u8]) -> Result<Vec<i16>, AudioError> {
        if self.preset == CodecPreset::Opus10ms && !next_packet.is_empty() {
            return self
                .decode(next_packet, true)
                .or_else(|_| self.decode_plc());
        }
        self.decode_plc()
    }
    fn is_raw_pcm(&self) -> bool {
        false
    }
    fn preset(&self) -> CodecPreset {
        self.preset
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raw_round_trip_and_fade() {
        let mut codec = RawPcmCodec::new(480, 2).unwrap();
        let pcm = vec![12345; 960];
        let packet = codec.encode_i16(&pcm).unwrap();
        assert_eq!(&packet[..2], &12345_i16.to_le_bytes());
        assert_eq!(codec.decode_i16(&packet).unwrap(), pcm);
        let first = codec.decode_fec(&[1]).unwrap();
        let second = codec.decode_plc().unwrap();
        let third = codec.decode_plc().unwrap();
        assert!(first[0] > first[959] && second[0] < first[0]);
        assert!((first[959] - second[0]).abs() < 32);
        assert_eq!(third[959], 0);
        assert_eq!(codec.decode_plc().unwrap(), vec![0; 960]);
        assert!(codec.decode_i16(&packet[..17]).is_err());
    }

    #[test]
    fn opus_round_trip_and_loss_recovery() {
        for (preset, channels) in [
            (CodecPreset::Opus10ms, 1),
            (CodecPreset::Opus10ms, 2),
            (CodecPreset::Opus5ms, 1),
            (CodecPreset::Opus5ms, 2),
        ] {
            let mut codec = create_codec(preset, channels).unwrap();
            assert!(!codec.is_raw_pcm());
            assert_eq!(codec.preset(), preset);
            let samples = usize::from(preset.frame_samples()) * usize::from(channels);
            let pcm: Vec<i16> = (0..samples)
                .map(|i| (10_000.0 * (i as f32 * 0.08).sin()) as i16)
                .collect();
            let first = codec.encode_i16(&pcm).unwrap();
            let decoded = codec.decode_i16(&first).unwrap();
            assert_eq!(decoded.len(), samples);
            assert!(decoded.iter().any(|&s| s != 0));
            let _lost = codec.encode_i16(&pcm).unwrap();
            let next = codec.encode_i16(&pcm).unwrap();
            assert_eq!(codec.decode_fec(&next).unwrap().len(), samples);
            assert_eq!(codec.decode_i16(&next).unwrap().len(), samples);
            assert_eq!(codec.decode_plc().unwrap().len(), samples);
            assert_eq!(codec.decode_fec(&[]).unwrap().len(), samples);
            assert_eq!(codec.decode_fec(&[3]).unwrap().len(), samples);
        }
    }
}
