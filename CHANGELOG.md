# Changelog

All notable changes to **WrenAudio** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- Initial architecture and wire protocol specification (`docs/PROTOCOL.md`, `protocol/test_vectors.json`).
- Windows Rust workspace (`wrenaudio-protocol`, `wrenaudio-audio`, `wrenaudio-net`, `wrenaudio-app`) with WASAPI virtual-cable bridge, automatic `IAudioSessionManager2` activity & volume sync, Opus/PCM codecs, and System Tray + `egui` control console.
- Android app (`dev.wrenaudio.app`) with Kotlin + Jetpack Compose Material 3 UI, thin C++20 Oboe/`libopus` JNI engine, smart Media/Mic/Full-Duplex AEC profile switching, QR/PIN pairing, and zero-WakeLock standby service.
