# Changelog

All notable changes to WrenAudio are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.2] - 2026-12-17

**Update both devices before pairing a new phone.** Compare the verification codes on both screens before approving the connection. Existing pairings still work.

### Changed
- Windows Overview groups each audio direction with its level and mode. Select the quality badge to change modes. Removing a paired phone now requires confirmation.
- Android Home shows connection status in the header and groups Ping, Quality and Output above the microphone and speaker controls. Setup prompts appear after pairing.
- On Android 11 and later, tap the notification after a reboot to resume standby. WrenAudio waits for Wi-Fi or a default VPN before reconnecting.

### Fixed
- Reduced crackling during uneven Wi-Fi delivery. Android smooths playback gaps and buffers 70–115 ms for Opus or 120–150 ms for Lossless. The extra buffering adds some delay.
- Fixed lost audio at speaker startup and during switches to two-way audio. Windows waits for the phone to be ready and keeps up to 40 ms of recent audio for startup.
- Improved microphone recovery after scheduling delays. Late packets and setup retries no longer disrupt new streams.
- Fixed automatic routing when other virtual audio devices are installed, corrected multichannel playback and restored normal volume when volume sync is disabled.
- After a brief interruption, Android retries the last authenticated PC before discovery. Reconnection checks whether the device is still paired.
- Fixed controls hidden behind the Android navigation bar or keyboard. Windows now distinguishes waiting for a phone from a ready connection and shows speaker activity even when the phone microphone is muted.

### Security
- New pairings require explicit Windows approval. Canceling pairing closes the pending exchange.
- Restricted notification-based resume to the Android app and excluded its preferences from device transfer.
- Added mandatory APK signature verification to local packaging and pinned the Gradle distribution checksum.

## [0.1.1] - 2026-12-09

### Added
- Prepared two-stage Authenticode signing for tagged Windows releases through SignPath Foundation.
- Static MSVC CRT linking (`+crt-static`) on Windows releases so `wrenaudio.exe` runs standalone without requiring a separate Visual C++ Redistributable install.

### Changed
- Reduced the signed Android release APK by **92.3%** (`54.16 MB` → `4.19 MB`) via R8 full-mode shrinking, resource shrinking, English-only resource filtering, inline Material Rounded icons replacing `material-icons-extended`, single-format ZXing `QRCodeReader`, static Oboe `1.9.3` + `c++_static` + thin LTO, and mobile-only release ABIs (`arm64-v8a`, `armeabi-v7a`) with 16 KB ELF page alignment.
- Reduced the Windows release executable by **61.7%** (`22.43 MB` → `8.59 MB`, portable ZIP `8.04 MB` → `~4.2 MB`) using thin LTO, single codegen unit, and symbol stripping.
- Unified Windows and Android app icons under the Monoline Wren design.
- Hardened CI and release packaging with cross-platform version checks, Android debug + release tests and R8 builds, artifact size and 16 KB alignment guards, `mapping.txt` archival, and an Inno Setup installer smoke test.

### Fixed
- Fixed a native `SIGSEGV` crash on Android 16 in `AudioEngine::onAudioReady` caused by mutating read-only AAudio `AudioRecord` input callback buffers in-place.
- Fixed low microphone recording volume on Android (`MicOnly` mode) by using `InputPreset::Generic` instead of heavily attenuated handset/voice-recognition presets while keeping `VoiceCommunication` for full-duplex hardware AEC.
- Fixed double microphone gain application across Windows and Android (Windows `MicProcessor` is now the single post-RNNoise gain owner while honoring saved Android local preferences).
- Fixed native Oboe channel conversion and validation (`setChannelConversionAllowed(true)` + channel-count verification) to prevent output buffer overflows on mono SCO/earpiece routes.
- Hardened automatic reconnection and standby efficiency: instant same-phone TCP reconnect on Windows, standby TCP read timeout on Android, transient UDP `PortUnreachableException` resilience, deduplicated `ACTION_BATTERY_CHANGED` standby updates, LAN IPv4 mDNS/QR selection, Wi-Fi-bound pairing with preserved PC name, safer `AudioRoutingController` with USB audio support, WASAPI invalidated-stream recovery, and UI/tray polish.
- Replaced `LICENSE-APACHE` stub with the full Apache License 2.0 text and retained third-party Apache notices in the Android APK.

## [0.1.0] - 2026-12-04

### Added
- Wire protocol v1 with Ed25519 + X25519 PIN-bound QR/manual pairing, per-session HKDF-SHA256 key derivation, ChaCha20-Poly1305 AEAD encryption, replay protection, and shared cross-language test vectors (`docs/PROTOCOL.md`, `protocol/test_vectors.json`).
- Windows Rust application (`wrenaudio-protocol`, `wrenaudio-audio`, `wrenaudio-net`, `wrenaudio-app`) with WASAPI (`IAudioClient3`) virtual-cable and loopback bridge, automatic `IAudioSessionManager2` / `IAudioMeterInformation` wake-on-demand, zero-touch audio routing, bundled static `libopus` (`Fast`, `Balanced`, `Lossless`), RNNoise (`nnnoiseless`) + 80 Hz high-pass filter, adaptive jitter buffer, PI clock-drift resampling, 6-state system tray, single-instance focus wake, and opaque `egui` console.
- Android application (`dev.wrenaudio.app`) with Kotlin + Jetpack Compose Quiet Signal UI, Liquid Glass navigation bar, C++20 Oboe/AAudio + `libopus 1.5.2` JNI engine, zero-WakeLock `StandbyService`, smart `Media` / `Mic` / `FullDuplexAec` profile switching, and synchronized audio quality controls.
- Release packaging and automation: embedded Windows app icon and version metadata, Inno Setup 6 Windows installer (`packaging/windows/wrenaudio.iss`), Android release APK signing support, local packager (`scripts/build-release.ps1`), and tag-driven GitHub Releases workflow (`.github/workflows/release.yml`).

[Unreleased]: https://github.com/rubenssc/wrenaudio/compare/v0.1.2...HEAD
[0.1.2]: https://github.com/rubenssc/wrenaudio/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/rubenssc/wrenaudio/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/rubenssc/wrenaudio/releases/tag/v0.1.0
