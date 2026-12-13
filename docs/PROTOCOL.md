# WrenAudio Wire Protocol Specification (v1)

## 1. Overview

WrenAudio separates signaling and real-time audio onto two encrypted transports:

1. **Control Channel (TCP, default port `48120`):** Persistent idle connection initiated by the Android client to the Windows server. Carries pairing, mutual authentication, keepalive/RTT pings, on-demand `START_*`/`STOP_*` stream commands, volume sync, and device telemetry.
2. **Audio Plane (UDP, default server port `48121`):** Active **only** while at least one audio stream (mic or speaker) is running. Carries low-latency encrypted Opus or Raw PCM frames with zero head-of-line blocking.

## 2. Discovery (mDNS / DNS-SD)

- Service type: `_wrenaudio._tcp.local.`
- TXT records:
  - `v=1` — protocol major version
  - `id=<hex_prefix_16>` — first 8 bytes (16 hex chars) of `SHA-256(pc_ed25519_public_key)`
  - `name=<pc_display_name>` — human-readable PC hostname/label
  - `udp=<port>` — UDP audio port (default `48121`)

## 3. Pairing URI Format (QR Code)

```text
wrenaudio://pair?v=1&ip=<lan_ip>&port=<tcp_port>&pk=<base64url_nopad_32b_ed25519>&pin=<6digits>&name=<url_encoded_name>
```

## 4. Cryptographic Primitives & Key Schedule

All primitives follow standard RFCs so Rust (`chacha20poly1305`, `x25519-dalek`, `ed25519-dalek`, `hkdf`, `sha2`, `hmac`) and Android API 29+ (BoringSSL `ChaCha20/Poly1305/NoPadding`, `HmacSHA256`, Ed25519/X25519) interoperate byte-for-byte:

- **Identity Keys:** Ed25519 (RFC 8032), 32-byte public key, 64-byte signature.
- **Key Exchange:** Ephemeral X25519 (RFC 7748), 32-byte public keys and 32-byte shared secret `ss`.
- **KDF:** HKDF-SHA256 (RFC 5869).
- **AEAD:** ChaCha20-Poly1305 (RFC 8439), 32-byte key, 12-byte nonce, 16-byte tag.
- **TCP control nonce (12 bytes)** is `0x00, 0x00, 0x00, 0x00 || seq_u64_be`. Each direction starts at zero and increments by one. UDP uses the stream-specific layout in section 6.

### 4.1 Pre-Authentication Handshake Framing (TCP)

Before session keys are derived, handshake frames use plaintext length-prefixed JSON:
```text
[ magic: u16 BE (0x5741 = "WA") ][ version: u8 (0x01) ][ frame_kind: u8 ][ len: u32 BE ][ payload bytes ]
```
`frame_kind`:
- `0x01`: `PairInit` (Phone → PC)
- `0x02`: `PairResp` (PC → Phone)
- `0x03`: `PairConfirm` (Phone → PC)
- `0x04`: `PairResult` (PC → Phone)
- `0x11`: `AuthInit` (Phone → PC)
- `0x12`: `AuthResp` (PC → Phone)
- `0x13`: `AuthFinish` (Phone → PC)
- `0xFF`: `Error`

### 4.2 Pairing Handshake (One-Time, PIN-Bound)

1. **Phone → PC (`PairInit`):** `{ phone_name, phone_ed25519_pk, phone_x25519_eph, phone_nonce_16b }`
2. **PC → Phone (`PairResp`):** (only accepted while PC Pairing Mode is active)
   - Generates `pc_x25519_eph`, `pc_nonce_16b`, computes `ss = X25519(pc_eph_sk, phone_eph_pk)`.
   - Transcript `T = SHA-256("wrenaudio-pair-v1" || phone_ed25519_pk || pc_ed25519_pk || phone_x25519_eph || pc_x25519_eph || phone_nonce || pc_nonce)`.
   - `pc_proof = HMAC-SHA256(key = pin_utf8, msg = "pc" || T || ss)`.
   - `pc_sig = Ed25519_Sign(pc_ed25519_sk, "wrenaudio-pair-pc-v1" || T)`.
   - Sends `{ pc_name, pc_ed25519_pk, pc_x25519_eph, pc_nonce_16b, pc_proof, pc_sig }`.
3. **Phone → PC (`PairConfirm`):**
   - Verifies `pc_ed25519_pk` (if QR scanned), verifies `pc_sig` and `pc_proof` using the 6-digit PIN.
   - Computes `phone_proof = HMAC-SHA256(key = pin_utf8, msg = "phone" || T || ss)` and `phone_sig = Ed25519_Sign(phone_ed25519_sk, "wrenaudio-pair-phone-v1" || T)`.
   - Sends `{ phone_proof, phone_sig }`.
4. **Compare codes.** Both apps display the first six bytes of `T` as uppercase hexadecimal in three groups of four characters, e.g. `3FAB 3A4E 7EE4` for the test vector. After checking `phone_proof` and `phone_sig`, Windows waits for explicit approval of that exchange for up to 45 seconds within the pairing window. Cancel if any digit differs.
5. **PC → Phone (`PairResult`).** Only after approval does Windows persist `phone_ed25519_pk` and respond `{ ok: true, pc_id }`. Android saves `pc_ed25519_pk` after success. Manual PIN entry requires a final confirmation on Android. This does not roll back Windows approval if canceled.

Comparison uses the existing transcript and adds no wire fields. Upgrade both endpoints for new enrollment. Older versions may lack the code display or time out during approval. Reconnection with saved keys is unchanged.

### 4.3 Session Handshake (Every Connect / Reconnect)

1. **Phone → PC (`AuthInit`):** `{ phone_ed25519_pk, phone_x25519_eph, phone_nonce_16b }`
   - PC checks `phone_ed25519_pk` is in its paired allowlist; otherwise returns `Error(Unpaired)` and closes socket.
2. **PC → Phone (`AuthResp`):**
   - Computes `ss = X25519(pc_eph_sk, phone_eph_pk)` and transcript `H = SHA-256("wrenaudio-auth-v1" || phone_ed25519_pk || pc_ed25519_pk || phone_x25519_eph || pc_x25519_eph || phone_nonce || pc_nonce)`.
   - Signs `pc_sig = Ed25519_Sign(pc_ed25519_sk, "wrenaudio-auth-pc-v1" || H)`.
   - Sends `{ pc_ed25519_pk, pc_x25519_eph, pc_nonce_16b, pc_sig, udp_port, session_token_u64 }`.
3. **Phone → PC (`AuthFinish`):**
   - Verifies `pc_ed25519_pk` is paired and `pc_sig` is valid.
   - Signs `phone_sig = Ed25519_Sign(phone_ed25519_sk, "wrenaudio-auth-phone-v1" || H)` and sends `{ phone_sig }`.
4. **Key Derivation (Both Sides):**
   - `prk = HKDF-Extract(salt = H, ikm = ss)`
   - `k_ctrl_c2s = HKDF-Expand(prk, "wrenaudio-k-ctrl-c2s-v1", 32)` (Phone → PC control)
   - `k_ctrl_s2c = HKDF-Expand(prk, "wrenaudio-k-ctrl-s2c-v1", 32)` (PC → Phone control)
   - `k_udp_mic  = HKDF-Expand(prk, "wrenaudio-k-udp-mic-v1",  32)` (Phone → PC mic UDP)
   - `k_udp_spk  = HKDF-Expand(prk, "wrenaudio-k-udp-spk-v1",  32)` (PC → Phone speaker UDP)

## 5. Encrypted Control Channel (TCP)

After `AuthFinish` succeeds, every TCP message is framed as:
```text
[ seq: u64 BE ][ len: u32 BE (ciphertext + 16B tag) ][ AEAD_ChaCha20Poly1305(key, 0x00000000||seq, aad=seq_be, plaintext) ]
```
Plaintext is UTF-8 JSON for an explicit tagged `ControlMessage`:
- `Ping { timestamp_ms: u64 }` / `Pong { timestamp_ms: u64 }`
- `StartMic { stream_id: u16, codec: CodecPreset, noise_suppression: bool, gain_db: f32 }`
- `StopMic { stream_id: u16 }`
- `StartSpeaker { stream_id: u16, codec: CodecPreset, volume: f32, muted: bool }`
- `StopSpeaker { stream_id: u16 }`
- `SetSpeakerVolume { volume: f32, muted: bool }`
- `SetMicConfig { gain_db: f32, noise_suppression: bool, noise_gate_db: f32 }`
- `PhoneState { mic_active: bool, speaker_active: bool, privacy_muted: bool, battery_pct: u8, charging: bool, route: String, audio_quality_control?: bool }`
- `AudioQuality { codec: CodecPreset }` (PC to phone) / `SetAudioQuality { codec: CodecPreset }` (phone to PC)

The PC sends `AudioQuality` only after the authenticated phone advertises `audio_quality_control: true` in `PhoneState`. The response confirms support and reports the saved mode. The phone may then send `SetAudioQuality`, and the PC persists the change and restarts affected streams. It also sends `AudioQuality` when the Windows setting changes. An omitted capability keeps the existing control messages in use.

`CodecPreset`:
- `Opus5ms`: 48 kHz, 5 ms frames (240 samples/ch), mono mic @ 64 kbps, stereo speaker @ 160 kbps
- `Opus10ms`: 48 kHz, 10 ms frames (480 samples/ch), mono mic @ 64 kbps, stereo speaker @ 128 kbps
- `RawPcm5ms`: 48 kHz, 5 ms frames (240 samples/ch), 16-bit signed LE PCM

## 6. Encrypted Audio Datagram (UDP)

```text
Offset  Size  Field
0       1     magic_ver = 0xA1
1       1     flags:
                bit 0 (0x01): direction (0 = Mic Phone->PC, 1 = Speaker PC->Phone)
                bit 1 (0x02): codec (0 = Opus, 1 = Raw PCM i16le)
                bit 2 (0x04): control/bind packet (UDP_BIND punch with empty audio)
                bit 3 (0x08): dtx_silence
2       2     stream_id (u16 BE)
4       4     seq (u32 BE, monotonic per stream)
8       4     timestamp_samples (u32 BE, 48 kHz sample clock)
12      4     session_token_low32 (u32 BE)
16      N+16  ChaCha20-Poly1305 ciphertext + 16-byte tag
```
- **AAD:** Bytes `0..16` (the entire header).
- **Nonce (12 bytes):** `0x00, 0x00 || stream_id_be (2B) || 0x00, 0x00, 0x00, 0x00 || seq_u32_be (4B)`.
- **Replay window** uses a 64-packet sliding bitmask per key and stream ID. Check the expected route and authenticate the packet before advancing its window. A delayed packet from a stopped stream must leave the current window unchanged.
- **Binding and sequence numbers.** The phone sends both types of bind packet with the uplink key, even when the speaker flag identifies a downlink stream. Windows allocates distinct stream IDs for the lifetime of a connection. Android counts microphone traffic and speaker binds separately so speaker retries do not create apparent microphone loss. Restarting the microphone within the session preserves its counter. Never wrap a sequence number or reuse a key, stream ID and sequence combination.
- **Speaker readiness.** Windows waits for an authenticated `SPEAKER | BIND` for the current speaker stream before encoding or sending its first packet. A microphone packet alone cannot establish speaker readiness. Windows keeps at most 40 ms of recent stereo capture while waiting and expires it after 40 ms without fresh input. Sequence zero is reserved for the first encoded packet. When both routes stop, forget the previous UDP address even if the TCP session remains open.
