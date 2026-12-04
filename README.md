<p align="center">
  <img src="assets/brand/logo.svg" alt="WrenAudio" width="540" />
</p>

<p align="center">
  <strong>Turn your Android phone into an ultra-low-latency, wake-on-demand wireless microphone and speaker for Windows.</strong>
</p>

<p align="center">
  <a href="https://github.com/rubenssc/wrenaudio/actions/workflows/ci-windows.yml"><img src="https://img.shields.io/badge/Windows-Rust%20WASAPI-22D3EE?style=flat-square&logo=rust" alt="Windows Rust" /></a>
  <a href="https://github.com/rubenssc/wrenaudio/actions/workflows/ci-android.yml"><img src="https://img.shields.io/badge/Android-Kotlin%20%2B%20Oboe%20NDK-22C55E?style=flat-square&logo=android" alt="Android Kotlin" /></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-94A3B8?style=flat-square" alt="License" /></a>
</p>

---

## Android in action

Screens captured in the Android app during a local demo session.

<p align="center">
  <a href="assets/showcase/android-standby.webp"><img src="assets/showcase/android-standby.webp" width="376" alt="Ready on demand. The WrenAudio Home screen shows Studio PC connected in standby, with microphone and speaker controls below." /></a>
  <a href="assets/showcase/android-pairing.webp"><img src="assets/showcase/android-pairing.webp" width="376" alt="Pair securely. The pairing screen offers Scan code and Enter code, with fields for the PC address, port, and six-digit PIN." /></a><br />
  <a href="assets/showcase/android-computers.webp"><img src="assets/showcase/android-computers.webp" width="376" alt="Manage computers. The Computers tab shows Studio PC as connected and offers controls to manage the pairing." /></a>
  <a href="assets/showcase/android-quality.webp"><img src="assets/showcase/android-quality.webp" width="376" alt="Set audio quality. The Settings screen shows Fast, Balanced, and Lossless audio quality, plus microphone boost and noise reduction." /></a>
</p>

## Why WrenAudio?

Most wireless phone-microphone apps keep your phone awake, burn battery continuously, or stream uncompressed audio over unencrypted sockets. **WrenAudio** is built around four core engineering goals:

- **Near-Zero Standby Footprint:** The Android service holds a single idle encrypted TCP connection (~0% CPU, ~15–25 MB RAM, **0 WakeLocks**, **0 WifiLocks**, and **0 audio buffers allocated** while idle). Microphone and speaker hardware only initialize when your Windows PC actively requests them.
- **Automatic Windows Activity Detection:** WrenAudio monitors Windows WASAPI sessions (`IAudioSessionManager2`) and audio peaks (`IAudioMeterInformation`) on your virtual microphone and virtual speaker endpoints. Open Discord, Zoom, or OBS and your phone mic wakes automatically; close it and your phone returns to sleep (and Android's green mic dot turns off) within seconds.
- **Audio Quality:** Choose **Fast** for shorter frames, **Balanced** for everyday use and better recovery from brief packet loss, or **Lossless** for uncompressed audio on a strong connection. Change the same setting from Windows or a connected Android phone.
- **Smart Full-Duplex AEC & Encrypted Pairing:** Automatically switches Android between hi-fi stereo `Media` (speaker-only), clean/noise-suppressed `Mic`, and `VoiceCommunication` hardware **Acoustic Echo Cancellation (AEC)** when both mic and speaker run simultaneously. Authenticated with one-time QR/PIN **Ed25519 + X25519** pairing and **ChaCha20-Poly1305** packet encryption.

## Architecture Overview

```text
Windows Apps (Discord / Zoom / Browser)
   │  ▲
   ▼  │  Selectable Windows Virtual Mic & Virtual Speaker (VB-Cable A + B)
┌────────────────────────────────────────────────────────────────────┐
│  WrenAudio Windows (Rust Tray + egui Console)                      │
│  WASAPI Bridge • IAudioSessionManager2 Activity & Volume Sync      │
│  Opus/PCM Codec • Adaptive Jitter Buffer • mDNS (_wrenaudio._tcp)  │
└───────────────┬────────────────────────────────┬───────────────────┘
                │ Encrypted TCP Control (idle)   │ Encrypted UDP Audio (active only)
┌───────────────▼────────────────────────────────▼───────────────────┐
│  WrenAudio Android (Kotlin Compose + C++20 Oboe/libopus NDK)       │
│  Zero-WakeLock StandbyService • Smart Media/Mic/Full-Duplex AEC    │
└────────────────────────────────────────────────────────────────────┘
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [docs/PROTOCOL.md](docs/PROTOCOL.md) for deep technical details.

## Quickstart

### 1. Windows Virtual Audio Devices
Install a virtual audio cable driver so your phone appears as selectable Windows audio devices. See the step-by-step guide in [docs/WINDOWS_VIRTUAL_CABLE.md](docs/WINDOWS_VIRTUAL_CABLE.md) (works with a single free VB-Cable for Mic-only or Speaker-only, or VB-Cable A + B for simultaneous Mic + Speaker).

### 2. Build the Windows App (Rust)
Requires Rust stable (`x86_64-pc-windows-msvc`), Visual Studio C++ Build Tools, and CMake.

```powershell
cd windows
cargo test --workspace
cargo build --release
```

### 3. Build the Android App (Kotlin + NDK)
Requires JDK 17+, Android SDK (API 35), Android NDK, and CMake.

```powershell
cd android
.\gradlew testDebugUnitTest
.\gradlew assembleDebug
```

## Project Structure

- `windows/` — Rust Cargo workspace (`wrenaudio-protocol`, `wrenaudio-audio`, `wrenaudio-net`, `wrenaudio-app`)
- `android/` — Android Kotlin/Compose app (`dev.wrenaudio.app`) + thin C++20 Oboe/`libopus` JNI engine
- `protocol/` — Deterministic cross-language crypto & wire-framing test vectors (`test_vectors.json`)
- `docs/` — Architecture, wire protocol specification, and Windows virtual audio setup guide
- `design-system/` & `assets/brand/` — UI/UX design tokens, vector brand marks, and Windows tray state icons

## License

Dual-licensed under either of:

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

at your option.
