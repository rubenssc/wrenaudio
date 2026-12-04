# Changelog

All notable changes to WrenAudio are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-04

### Added
- Wire protocol v1 with Ed25519 + X25519 PIN-bound QR/manual pairing, per-session HKDF-SHA256 key derivation, ChaCha20-Poly1305 AEAD encryption, replay protection, and shared cross-language test vectors (`docs/PROTOCOL.md`, `protocol/test_vectors.json`).
- Windows Rust application (`wrenaudio-protocol`, `wrenaudio-audio`, `wrenaudio-net`, `wrenaudio-app`) with WASAPI (`IAudioClient3`) virtual-cable and loopback bridge, automatic `IAudioSessionManager2` / `IAudioMeterInformation` wake-on-demand, zero-touch audio routing, bundled static `libopus` (`Fast`, `Balanced`, `Lossless`), RNNoise (`nnnoiseless`) + 80 Hz high-pass filter, adaptive jitter buffer, PI clock-drift resampling, 6-state system tray, single-instance focus wake, and opaque `egui` console.
- Android application (`dev.wrenaudio.app`) with Kotlin + Jetpack Compose Quiet Signal UI, Liquid Glass navigation bar, C++20 Oboe/AAudio + `libopus 1.5.2` JNI engine, zero-WakeLock `StandbyService`, smart `Media` / `Mic` / `FullDuplexAec` profile switching, and synchronized audio quality controls.
- Release packaging and automation: embedded Windows app icon and version metadata, Inno Setup 6 Windows installer (`packaging/windows/wrenaudio.iss`), Android release APK signing support, local packager (`scripts/build-release.ps1`), and tag-driven GitHub Releases workflow (`.github/workflows/release.yml`).
