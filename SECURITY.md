# Security Policy

## Supported Versions

| Version | Security updates |
| --- | --- |
| 0.1.0 (latest release) | Supported |
| Older builds | Not supported |

## Security Model

WrenAudio allows a paired Windows PC to remotely wake an Android phone's microphone and speaker over Wi-Fi LAN or VPN (such as Tailscale). Security and privacy are enforced at every layer:

- **Mutual Device Authentication:** Pairing exchanges long-term **Ed25519** (RFC 8032) public keys bound to a 6-digit PIN via an ephemeral **X25519** (RFC 7748) exchange and **HMAC-SHA256** transcript confirmation. Unpaired devices are rejected before any control message is accepted.
- **Per-Session Forward Secrecy:** Every connection performs a fresh ephemeral X25519 key exchange authenticated by both devices' persisted Ed25519 keys, deriving four independent **ChaCha20-Poly1305** (RFC 8439) keys via **HKDF-SHA256** (RFC 5869).
- **Replay Protection:** Monotonic 64-bit sequence nonces and a 64-packet sliding replay window reject replayed or tampered packets.
- **Hardware Privacy Indicator & Instant Mute:** Android's microphone stream is only opened while actively requested by a paired PC, triggering the OS green microphone privacy indicator only during active capture. A one-tap **Privacy Mute** action is always available in the persistent standby notification.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities. Report vulnerabilities privately via GitHub Security Advisories at `https://github.com/rubenssc/wrenaudio/security/advisories/new`.

## Verifying Release Downloads

Download `SHA256SUMS.txt` from the same official GitHub release as your artifact. Compare its entry against the hash from `Get-FileHash -Algorithm SHA256 <file>` (PowerShell) or `sha256sum <file>`. Do not install the artifact if the hashes differ.
