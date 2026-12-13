# Security Policy

## Supported Versions

| Version | Security updates |
| --- | --- |
| Latest 0.1.x release | Supported |
| Older builds | Not supported |

## Security Model

WrenAudio allows a paired Windows PC to remotely wake an Android phone's microphone and speaker over Wi-Fi LAN or VPN. Pair only on a trusted network with both devices in front of you.

Prefer the QR code, which pins the PC public key. Compare all 12 hexadecimal digits on both screens before approving a new phone. Device names are untrusted labels. A participant in the v1 exchange can test guesses for the short PIN offline. The PIN proof is not a password-authenticated key exchange. Never approve a request based on the PIN or name alone.

Windows records trust when you approve. If you cancel on Android after that, remove the phone on Windows too. Existing pairings carry over across updates. Remove and re-pair any identity you cannot account for.

Protect `%APPDATA%\WrenAudio\identity.json` and its backups. The Windows identity seed is base64-encoded and relies on file permissions for protection. Do not attach this file to bug reports. Keep `config.toml` private too, as it contains the paired device list.

- **Mutual Device Authentication:** Pairing exchanges long-term **Ed25519** (RFC 8032) public keys bound to a 6-digit PIN via an ephemeral **X25519** (RFC 7748) exchange and **HMAC-SHA256** transcript confirmation. Unpaired devices are rejected before any control message is accepted.
- **Per-Session Forward Secrecy:** Every connection performs a fresh ephemeral X25519 key exchange authenticated by both devices' persisted Ed25519 keys, deriving four independent **ChaCha20-Poly1305** (RFC 8439) keys via **HKDF-SHA256** (RFC 5869).
- **Replay protection.** TCP control frames must arrive in order with consecutive 64-bit sequence numbers. UDP uses a 32-bit sequence number and a 64-packet replay window for each stream and direction.
- **Hardware Privacy Indicator & Instant Mute:** Android's microphone stream is only opened while actively requested by a paired PC, triggering the OS green microphone privacy indicator only during active capture. A one-tap **Privacy Mute** action is always available in the persistent standby notification.

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for security vulnerabilities. Report vulnerabilities privately via GitHub Security Advisories at `https://github.com/rubenssc/wrenaudio/security/advisories/new`.

## Verifying Release Downloads

Download `SHA256SUMS.txt` from the same official GitHub release as your artifact. Compare its entry against the hash from `Get-FileHash -Algorithm SHA256 <file>` (PowerShell) or `sha256sum <file>`. Do not install the artifact if the hashes differ.
