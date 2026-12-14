# Changelog

All notable changes to WrenAudio are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed
- Compare the verification code on Android and Windows before approving a new phone. Update both apps for pairing. Existing pairs can reconnect as before.
- Android 11 and later use a notification to resume standby after reboot. Standby waits for Wi-Fi or a default VPN before reconnecting.

### Fixed
- Keep extra audio ready on Android for late and reordered packets. Smooth the edges of gaps and limit playback speed correction to 0.15%. The receiver targets 70–115 ms of buffered audio for Opus and 120–150 ms for Lossless. This adds some delay.
- Keep automatic Windows routing from treating unrelated virtual speakers and microphones as cable endpoints. Explicit selections still take priority.
- Wait for the phone to bind each speaker stream before sending audio, including when the microphone is already active. Retain up to 40 ms of recent audio during startup and discard stale samples.
- Forget the old UDP address when both streams stop. Let Windows microphone playout catch up after a late wake before trimming excess buffered audio.
- Prevent Android from reopening an obsolete audio profile while switching into or out of duplex mode.
- Retry the last authenticated PC once before network discovery after a brief interruption.
- Prevent late speaker packets and speaker setup retries from disrupting new audio streams. Clear stale activity after Windows audio endpoint changes and restore neutral volume when sync is disabled.
- Route multichannel loopback audio by speaker position and reuse capture buffers.
- Recheck trust during reconnect, restrict notification-driven resume to the app and exclude Android preferences from device transfer.
- Require APK signature verification for local packaging and pin the Gradle distribution checksum.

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

[Unreleased]: https://github.com/rubenssc/wrenaudio/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/rubenssc/wrenaudio/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/rubenssc/wrenaudio/releases/tag/v0.1.0
