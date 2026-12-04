use crate::messages::*;
use crate::ProtocolError as E;
use chacha20poly1305::{
    aead::{Aead, Payload},
    ChaCha20Poly1305, KeyInit,
};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{ZeroizeOnDrop, Zeroizing};

pub struct IdentityKeypair(SigningKey);

impl IdentityKeypair {
    pub fn generate() -> Self {
        Self(SigningKey::generate(&mut OsRng))
    }

    pub fn from_bytes(seed: &[u8; 32]) -> Self {
        Self(SigningKey::from_bytes(seed))
    }

    pub fn to_bytes(&self) -> [u8; 32] {
        self.0.to_bytes()
    }

    pub fn public_key(&self) -> [u8; 32] {
        self.0.verifying_key().to_bytes()
    }

    pub fn fingerprint_hex_16(&self) -> String {
        fingerprint(&self.public_key())
    }

    pub fn sign(&self, data: &[u8]) -> [u8; 64] {
        self.0.sign(data).to_bytes()
    }

    pub fn verify(pk: &[u8; 32], data: &[u8], sig: &[u8; 64]) -> Result<(), E> {
        VerifyingKey::from_bytes(pk)
            .map_err(|_| E::InvalidSignature)?
            .verify_strict(data, &Signature::from_bytes(sig))
            .map_err(|_| E::InvalidSignature)
    }
}

fn fingerprint(pk: &[u8; 32]) -> String {
    hex::encode(&Sha256::digest(pk)[..8])
}

macro_rules! transcript {
    ($name:ident, $label:literal) => {
        pub fn $name(
            phone_pk: &[u8; 32],
            pc_pk: &[u8; 32],
            phone_eph: &[u8; 32],
            pc_eph: &[u8; 32],
            phone_nonce: &[u8; 16],
            pc_nonce: &[u8; 16],
        ) -> [u8; 32] {
            let mut sha = Sha256::new();
            sha.update($label);
            sha.update(phone_pk);
            sha.update(pc_pk);
            sha.update(phone_eph);
            sha.update(pc_eph);
            sha.update(phone_nonce);
            sha.update(pc_nonce);
            sha.finalize().into()
        }
    };
}
transcript!(compute_pair_transcript, b"wrenaudio-pair-v1");
transcript!(compute_auth_transcript, b"wrenaudio-auth-v1");

struct Ephemeral {
    secret: StaticSecret,
    public: [u8; 32],
    nonce: [u8; 16],
}

impl Ephemeral {
    fn generate() -> Self {
        let secret = StaticSecret::random_from_rng(OsRng);
        let public = PublicKey::from(&secret).to_bytes();
        let mut nonce = [0; 16];
        OsRng.fill_bytes(&mut nonce);
        Self {
            secret,
            public,
            nonce,
        }
    }

    fn agree(&self, public: [u8; 32]) -> Result<Zeroizing<[u8; 32]>, E> {
        let shared = self.secret.diffie_hellman(&PublicKey::from(public));
        if !shared.was_contributory() {
            return Err(E::InvalidPacket);
        }
        Ok(Zeroizing::new(shared.to_bytes()))
    }
}

fn mac(pin: &str, role: &[u8], transcript: &[u8; 32], shared: &[u8; 32]) -> Hmac<Sha256> {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(pin.as_bytes()).expect("HMAC key");
    mac.update(role);
    mac.update(transcript);
    mac.update(shared);
    mac
}

fn proof_pin(pin: &str) -> Result<Zeroizing<String>, E> {
    if !valid_pin(pin) {
        return Err(E::InvalidProof);
    }
    Ok(Zeroizing::new(pin.to_owned()))
}

/// The PC must only call `pc_respond` while pairing mode is active.
pub struct PairingHandshake;

pub struct PairingPhone<'a> {
    identity: &'a IdentityKeypair,
    eph: Ephemeral,
    pin: Zeroizing<String>,
    expected_pc: Option<[u8; 32]>,
}

pub struct PairingPc {
    phone_pk: [u8; 32],
    pc_id: String,
    transcript: [u8; 32],
    shared: Zeroizing<[u8; 32]>,
    pin: Zeroizing<String>,
}

pub struct AwaitPairResult([u8; 32]);

impl PairingHandshake {
    pub fn phone_start<'a>(
        identity: &'a IdentityKeypair,
        phone_name: String,
        pin: &str,
        expected_pc: Option<[u8; 32]>,
    ) -> Result<(PairingPhone<'a>, PairInit), E> {
        let pin = proof_pin(pin)?;
        let eph = Ephemeral::generate();
        let init = PairInit {
            phone_name,
            phone_ed25519_pk: identity.public_key(),
            phone_x25519_eph: eph.public,
            phone_nonce_16b: eph.nonce,
        };
        Ok((
            PairingPhone {
                identity,
                eph,
                pin,
                expected_pc,
            },
            init,
        ))
    }

    pub fn pc_respond(
        identity: &IdentityKeypair,
        pc_name: String,
        pin: &str,
        init: &PairInit,
    ) -> Result<(PairingPc, PairResp), E> {
        let pin = proof_pin(pin)?;
        let eph = Ephemeral::generate();
        let pc_pk = identity.public_key();
        let transcript = compute_pair_transcript(
            &init.phone_ed25519_pk,
            &pc_pk,
            &init.phone_x25519_eph,
            &eph.public,
            &init.phone_nonce_16b,
            &eph.nonce,
        );
        let shared = eph.agree(init.phone_x25519_eph)?;
        let response = PairResp {
            pc_name,
            pc_ed25519_pk: pc_pk,
            pc_x25519_eph: eph.public,
            pc_nonce_16b: eph.nonce,
            pc_proof: mac(&pin, b"pc", &transcript, &shared)
                .finalize()
                .into_bytes()
                .into(),
            pc_sig: identity.sign(&[b"wrenaudio-pair-pc-v1".as_slice(), &transcript].concat()),
        };
        Ok((
            PairingPc {
                phone_pk: init.phone_ed25519_pk,
                pc_id: fingerprint(&pc_pk),
                transcript,
                shared,
                pin,
            },
            response,
        ))
    }
}

impl PairingPhone<'_> {
    pub fn confirm(self, resp: &PairResp) -> Result<(AwaitPairResult, PairConfirm), E> {
        if self.expected_pc.is_some_and(|pk| pk != resp.pc_ed25519_pk) {
            return Err(E::InvalidSignature);
        }
        let t = compute_pair_transcript(
            &self.identity.public_key(),
            &resp.pc_ed25519_pk,
            &self.eph.public,
            &resp.pc_x25519_eph,
            &self.eph.nonce,
            &resp.pc_nonce_16b,
        );
        IdentityKeypair::verify(
            &resp.pc_ed25519_pk,
            &[b"wrenaudio-pair-pc-v1".as_slice(), &t].concat(),
            &resp.pc_sig,
        )?;
        let shared = self.eph.agree(resp.pc_x25519_eph)?;
        mac(&self.pin, b"pc", &t, &shared)
            .verify_slice(&resp.pc_proof)
            .map_err(|_| E::InvalidProof)?;
        Ok((
            AwaitPairResult(resp.pc_ed25519_pk),
            PairConfirm {
                phone_proof: mac(&self.pin, b"phone", &t, &shared)
                    .finalize()
                    .into_bytes()
                    .into(),
                phone_sig: self
                    .identity
                    .sign(&[b"wrenaudio-pair-phone-v1".as_slice(), &t].concat()),
            },
        ))
    }
}

impl PairingPc {
    /// On success, persist the returned phone key before sending the result.
    pub fn finish(self, confirm: &PairConfirm) -> Result<([u8; 32], PairResult), E> {
        IdentityKeypair::verify(
            &self.phone_pk,
            &[b"wrenaudio-pair-phone-v1".as_slice(), &self.transcript].concat(),
            &confirm.phone_sig,
        )?;
        mac(&self.pin, b"phone", &self.transcript, &self.shared)
            .verify_slice(&confirm.phone_proof)
            .map_err(|_| E::InvalidProof)?;
        Ok((
            self.phone_pk,
            PairResult {
                ok: true,
                pc_id: self.pc_id,
            },
        ))
    }
}

impl AwaitPairResult {
    pub fn finish(self, result: &PairResult) -> Result<[u8; 32], E> {
        if !result.ok || result.pc_id != fingerprint(&self.0) {
            return Err(E::InvalidProof);
        }
        Ok(self.0)
    }
}

#[derive(PartialEq, Eq, ZeroizeOnDrop)]
pub struct SessionKeys {
    pub k_ctrl_c2s: [u8; 32],
    pub k_ctrl_s2c: [u8; 32],
    pub k_udp_mic: [u8; 32],
    pub k_udp_spk: [u8; 32],
}

impl SessionKeys {
    pub fn derive(transcript: &[u8; 32], shared: &[u8; 32]) -> Self {
        let hkdf = Hkdf::<Sha256>::new(Some(transcript), shared);
        let key = |info: &[u8]| {
            let mut out = [0; 32];
            hkdf.expand(info, &mut out)
                .expect("valid HKDF output length");
            out
        };
        Self {
            k_ctrl_c2s: key(b"wrenaudio-k-ctrl-c2s-v1"),
            k_ctrl_s2c: key(b"wrenaudio-k-ctrl-s2c-v1"),
            k_udp_mic: key(b"wrenaudio-k-udp-mic-v1"),
            k_udp_spk: key(b"wrenaudio-k-udp-spk-v1"),
        }
    }
}

pub struct SessionHandshake;

pub struct SessionPhone<'a> {
    identity: &'a IdentityKeypair,
    expected_pc: [u8; 32],
    eph: Ephemeral,
}

pub struct SessionPc {
    phone_pk: [u8; 32],
    transcript: [u8; 32],
    shared: Zeroizing<[u8; 32]>,
}

impl SessionHandshake {
    pub fn phone_start(
        identity: &IdentityKeypair,
        expected_pc: [u8; 32],
    ) -> (SessionPhone<'_>, AuthInit) {
        let eph = Ephemeral::generate();
        let init = AuthInit {
            phone_ed25519_pk: identity.public_key(),
            phone_x25519_eph: eph.public,
            phone_nonce_16b: eph.nonce,
        };
        (
            SessionPhone {
                identity,
                expected_pc,
                eph,
            },
            init,
        )
    }

    pub fn pc_respond(
        identity: &IdentityKeypair,
        init: &AuthInit,
        is_paired: impl FnOnce(&[u8; 32]) -> bool,
        udp_port: u16,
    ) -> Result<(SessionPc, AuthResp), E> {
        if !is_paired(&init.phone_ed25519_pk) {
            return Err(E::UnpairedDevice);
        }
        let eph = Ephemeral::generate();
        let pc_pk = identity.public_key();
        let transcript = compute_auth_transcript(
            &init.phone_ed25519_pk,
            &pc_pk,
            &init.phone_x25519_eph,
            &eph.public,
            &init.phone_nonce_16b,
            &eph.nonce,
        );
        let shared = eph.agree(init.phone_x25519_eph)?;
        let signature = identity.sign(&[b"wrenaudio-auth-pc-v1".as_slice(), &transcript].concat());
        Ok((
            SessionPc {
                phone_pk: init.phone_ed25519_pk,
                transcript,
                shared,
            },
            AuthResp {
                pc_ed25519_pk: pc_pk,
                pc_x25519_eph: eph.public,
                pc_nonce_16b: eph.nonce,
                pc_sig: signature,
                udp_port,
                session_token_u64: OsRng.next_u64(),
            },
        ))
    }
}

impl SessionPhone<'_> {
    pub fn finish(self, resp: &AuthResp) -> Result<(SessionKeys, AuthFinish), E> {
        if self.expected_pc != resp.pc_ed25519_pk {
            return Err(E::UnpairedDevice);
        }
        let h = compute_auth_transcript(
            &self.identity.public_key(),
            &resp.pc_ed25519_pk,
            &self.eph.public,
            &resp.pc_x25519_eph,
            &self.eph.nonce,
            &resp.pc_nonce_16b,
        );
        IdentityKeypair::verify(
            &resp.pc_ed25519_pk,
            &[b"wrenaudio-auth-pc-v1".as_slice(), &h].concat(),
            &resp.pc_sig,
        )?;
        let shared = self.eph.agree(resp.pc_x25519_eph)?;
        Ok((
            SessionKeys::derive(&h, &shared),
            AuthFinish {
                phone_sig: self
                    .identity
                    .sign(&[b"wrenaudio-auth-phone-v1".as_slice(), &h].concat()),
            },
        ))
    }
}

impl SessionPc {
    pub fn finish(self, finish: &AuthFinish) -> Result<SessionKeys, E> {
        IdentityKeypair::verify(
            &self.phone_pk,
            &[b"wrenaudio-auth-phone-v1".as_slice(), &self.transcript].concat(),
            &finish.phone_sig,
        )?;
        Ok(SessionKeys::derive(&self.transcript, &self.shared))
    }
}

#[derive(Default)]
pub struct ReplayWindow {
    highest: u64,
    seen: u64,
}

impl ReplayWindow {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn check(&self, seq: u64) -> Result<(), E> {
        if self.seen != 0 && seq <= self.highest {
            let age = self.highest - seq;
            if age >= 64 || self.seen & (1 << age) != 0 {
                return Err(E::ReplayDetected);
            }
        }
        Ok(())
    }

    pub fn accept(&mut self, seq: u64) -> Result<(), E> {
        self.check(seq)?;
        if self.seen == 0 || seq > self.highest {
            let gap = seq - self.highest;
            self.seen = if gap >= 64 { 1 } else { (self.seen << gap) | 1 };
            self.highest = seq;
        } else {
            self.seen |= 1 << (self.highest - seq);
        }
        Ok(())
    }
}

/// The two keys must be distinct and never reused for a new connection.
pub struct ControlCipher {
    send: ChaCha20Poly1305,
    receive: ChaCha20Poly1305,
    next_send: Option<u64>,
    next_receive: Option<u64>,
}

impl ControlCipher {
    pub fn new(send: &[u8; 32], receive: &[u8; 32]) -> Self {
        Self {
            send: ChaCha20Poly1305::new(send.into()),
            receive: ChaCha20Poly1305::new(receive.into()),
            next_send: Some(0),
            next_receive: Some(0),
        }
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Result<Vec<u8>, E> {
        let seq = self.next_send.ok_or(E::InvalidPacket)?;
        let len = u32::try_from(plaintext.len())
            .ok()
            .and_then(|n| n.checked_add(16))
            .ok_or(E::InvalidPacket)?;
        let aad = seq.to_be_bytes();
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(&aad);
        let body = self
            .send
            .encrypt(
                (&nonce).into(),
                Payload {
                    msg: plaintext,
                    aad: &aad,
                },
            )
            .map_err(|_| E::InvalidPacket)?;
        let mut frame = Vec::new();
        frame.extend(aad);
        frame.extend(len.to_be_bytes());
        frame.extend(body);
        self.next_send = seq.checked_add(1);
        Ok(frame)
    }

    pub fn decrypt(&mut self, frame: &[u8]) -> Result<Vec<u8>, E> {
        if frame.len() < 28 {
            return Err(E::InvalidPacket);
        }
        let aad = &frame[..8];
        let seq = u64::from_be_bytes(aad.try_into().unwrap());
        let len = u32::from_be_bytes(frame[8..12].try_into().unwrap()) as usize;
        if len != frame.len() - 12 {
            return Err(E::InvalidPacket);
        }
        let next = self.next_receive.ok_or(E::ReplayDetected)?;
        if seq < next {
            return Err(E::ReplayDetected);
        }
        if seq != next {
            return Err(E::InvalidPacket);
        }
        let mut nonce = [0; 12];
        nonce[4..].copy_from_slice(aad);
        let plaintext = self
            .receive
            .decrypt(
                (&nonce).into(),
                Payload {
                    msg: &frame[12..],
                    aad,
                },
            )
            .map_err(|_| E::DecryptionFailed)?;
        self.next_receive = seq.checked_add(1);
        Ok(plaintext)
    }
}
