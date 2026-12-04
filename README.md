<p align="center">
  <img src="assets/brand/logo.svg" alt="WrenAudio" width="540" />
</p>

<p align="center">
  <strong>Use your Android phone as a low-latency, wake-on-demand wireless microphone and speaker for Windows.</strong>
</p>

<p align="center">
  <a href="https://github.com/rubenssc/wrenaudio/actions/workflows/ci-windows.yml"><img src="https://img.shields.io/badge/Windows-Rust%20WASAPI-22D3EE?style=flat-square&logo=rust" alt="Windows Rust WASAPI" /></a>
  <a href="https://github.com/rubenssc/wrenaudio/actions/workflows/ci-android.yml"><img src="https://img.shields.io/badge/Android-Kotlin%20%2B%20Oboe%20NDK-22C55E?style=flat-square&logo=android" alt="Android Kotlin and Oboe NDK" /></a>
  <a href="LICENSE-MIT"><img src="https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-94A3B8?style=flat-square" alt="Dual licensed MIT or Apache-2.0" /></a>
</p>

<p align="center">
  <a href="#screenshots">Screenshots</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#audio-quality">Audio quality</a> ·
  <a href="#security-and-privacy">Security</a> ·
  <a href="#download">Download</a> ·
  <a href="#getting-started">Getting started</a> ·
  <a href="#architecture">Architecture</a>
</p>

## Screenshots

Android app screens captured during a local session.

<p align="center">
  <a href="assets/showcase/android-standby.webp"><img src="assets/showcase/android-standby.webp" width="376" alt="Ready on demand. The WrenAudio Home screen shows Studio PC connected in standby, with microphone and speaker controls below." /></a>
  <a href="assets/showcase/android-pairing.webp"><img src="assets/showcase/android-pairing.webp" width="376" alt="Pair securely. The pairing screen offers Scan code and Enter code, with fields for the PC address, port, and six-digit PIN." /></a><br />
  <a href="assets/showcase/android-computers.webp"><img src="assets/showcase/android-computers.webp" width="376" alt="Manage computers. The Computers tab shows Studio PC as connected and offers controls to manage the pairing." /></a>
  <a href="assets/showcase/android-quality.webp"><img src="assets/showcase/android-quality.webp" width="376" alt="Set audio quality. The Settings screen shows Fast, Balanced, and Lossless audio quality, plus microphone boost and noise reduction." /></a>
</p>

## How it works

### Idle standby on Android

While idle, `StandbyService` holds one encrypted TCP control connection (~0% CPU, ~15 to 25 MB RAM) with zero WakeLocks, zero WifiLocks, and zero Oboe or Opus audio buffers allocated. Android's green microphone indicator stays off until Windows asks for audio.

### Automatic Windows wake-on-demand

The Windows tray app watches WASAPI capture sessions (`IAudioSessionManager2`) and playback peaks (`IAudioMeterInformation`, above `-65 dBFS`). Opening Discord, Zoom, or OBS wakes the phone microphone automatically; closing it puts the phone back into standby after 2 s (4 s of silence for speaker playback). Either stream can also be switched between `Auto`, `On`, and `Mute` from the Overview page or system tray.

### Zero-touch audio routing

With a single virtual audio cable installed (such as the free VB-Audio Virtual Cable), WrenAudio assigns the stereo virtual cable to your microphone and automatically follows your Windows default playback device for the speaker, adapting when you plug in headphones or change monitors. With two virtual cables (such as VB-Cable A + B), microphone and speaker each get a dedicated virtual device.

### Audio pipeline and full-duplex AEC

Android switches audio profiles to match active streams: stereo `Media` for speaker-only playback, `Mic` with optional boost and noise reduction, and `VoiceCommunication` to engage hardware Acoustic Echo Cancellation (AEC) when both directions run together. Both ends run 48 kHz audio over WASAPI (`IAudioClient3`) and Oboe/AAudio with bundled static `libopus` (In-Band FEC and mic DTX), RNNoise (`nnnoiseless`) plus an 80 Hz high-pass filter on Windows, adaptive jitter buffering, and PI clock-drift resampling.

## Audio quality

Windows and a connected Android phone share the same quality preset over the authenticated control channel. Changing the mode on either device updates the other.

| Mode | Wire preset | Frame size | Encoding | Use case |
| --- | --- | --- | --- | --- |
| Fast | `Opus5ms` | 5 ms (48 kHz) | Opus LowDelay (64 kbps mono mic, 160 kbps stereo speaker) | Lowest latency on strong, stable Wi-Fi |
| Balanced (default) | `Opus10ms` | 10 ms (48 kHz) | Opus VOIP/Audio with In-Band FEC and mic DTX (64 kbps mic, 128 kbps speaker) | Everyday calls and playback; recovers from brief packet loss |
| Lossless | `RawPcm5ms` | 5 ms (48 kHz) | Uncompressed 16-bit PCM | Maximum fidelity on an uncongested LAN |

## Security and privacy

- Pairing binds long-term Ed25519 identity keys to a one-time QR code or 6-digit PIN over an ephemeral X25519 exchange and HMAC-SHA256 transcript proof. Unpaired devices are rejected before any control message is parsed.
- Every connection runs a fresh ephemeral X25519 handshake and derives four independent ChaCha20-Poly1305 session keys via HKDF-SHA256 (two for TCP control, two for UDP audio), guarded by monotonic sequence nonces and a 64-packet sliding replay window.
- Android opens microphone hardware only when a paired PC requests it, and keeps a one-tap Privacy Mute action available in the persistent standby notification.

See [SECURITY.md](SECURITY.md) and [docs/PROTOCOL.md](docs/PROTOCOL.md) for the threat model and wire specification.

## Requirements

- Windows 10 or 11 (x64), plus a virtual audio cable (such as VB-Audio Virtual Cable) for microphone or dedicated speaker routing.
- Android 10 (API 29) or newer. Hardware Liquid Glass blur and refraction apply on Android 12+ and 13+.
- Both devices on the same local Wi-Fi network or private VPN (such as Tailscale), with TCP `48120` and UDP `48121` reachable.

## Download

Prebuilt binaries for Windows and Android are published on [GitHub Releases](https://github.com/rubenssc/wrenaudio/releases/latest):

- **Windows installer:** `WrenAudio-Setup-<version>-x64.exe` (per-user install, Start Menu shortcut, optional autostart, clean uninstall)
- **Windows portable:** `wrenaudio-<version>-windows-x64-portable.zip` (standalone `wrenaudio.exe`)
- **Android app:** `wrenaudio-<version>-android.apk` (signed release APK for Android 10+)
- **Checksums:** `SHA256SUMS.txt`

Windows binaries are currently unsigned, so Microsoft Defender SmartScreen may show a warning on first launch until signing reputation is established.

## Getting started

### 1. Set up virtual audio on Windows

Install a virtual audio cable driver so Windows apps can select your phone as an audio device. A single free VB-Audio Virtual Cable works for microphone plus automatic default-output speaker routing; VB-Cable A + B gives both directions separate virtual devices. Set each virtual endpoint to 48,000 Hz in `mmsys.cpl` to avoid OS resampling. See [docs/WINDOWS_VIRTUAL_CABLE.md](docs/WINDOWS_VIRTUAL_CABLE.md) for step-by-step instructions.

### 2. Build and run the Windows app

Requires Rust stable (`x86_64-pc-windows-msvc` with Visual Studio C++ Build Tools, or `x86_64-pc-windows-gnu` with MinGW-w64 and `CMAKE_GENERATOR="MinGW Makefiles"`) and CMake on `PATH` for bundled static `libopus`.

```powershell
cd windows
cargo test --workspace
cargo build --release --bin wrenaudio
```

Run `windows\target\release\wrenaudio.exe`, or pass `--minimized` to start in the system tray. Launching the executable again brings the running console window to the front.

### 3. Build and install the Android app

Requires JDK 17+ (CI uses JDK 21), Android SDK (API 35), Android NDK `27.2.12479018`, and CMake `3.22.1`.

```powershell
cd android
.\gradlew testDebugUnitTest assembleDebug
adb install -r app\build\outputs\apk\debug\app-debug.apk
```

### 4. Pair and connect

1. Open the Windows console and click **Pair phone** in the top bar to display a QR code and 6-digit PIN.
2. In the Android app, tap **+** to open Pair, then scan the QR code or switch to **Enter code** and enter the PC IP address, port (`48120`), and PIN.
3. Choose your virtual cable output (for example `CABLE Output` or `CABLE-A Output`) as the microphone in Discord, Zoom, or OBS.

## Architecture

```text
Windows Apps (Discord / Zoom / OBS / Browser)
   │  ▲
   ▼  │  Virtual Mic (VB-Cable) & Default Playback or Virtual Speaker
┌────────────────────────────────────────────────────────────────────┐
│  WrenAudio Windows (Rust Tray + egui Console)                      │
│  WASAPI Bridge · IAudioSessionManager2 Activity & Volume Sync      │
│  Opus/PCM Codec · RNNoise · Adaptive Jitter · mDNS (_wrenaudio)    │
└───────────────┬────────────────────────────────┬───────────────────┘
                │ Encrypted TCP Control (48120)  │ Encrypted UDP Audio (48121)
                │ Persistent idle connection     │ Active streams only
┌───────────────▼────────────────────────────────▼───────────────────┐
│  WrenAudio Android (Kotlin Compose + C++20 Oboe/libopus NDK)       │
│  Zero-WakeLock StandbyService · Smart Media/Mic/Full-Duplex AEC    │
└────────────────────────────────────────────────────────────────────┘
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md), [docs/PROTOCOL.md](docs/PROTOCOL.md), and [protocol/test_vectors.json](protocol/test_vectors.json) for implementation details and cross-language test vectors.

## Repository layout

| Path | Contents |
| --- | --- |
| `windows/` | Rust workspace (`wrenaudio-protocol`, `wrenaudio-audio`, `wrenaudio-net`, `wrenaudio-app`) |
| `android/` | Kotlin and Jetpack Compose app (`dev.wrenaudio.app`) with C++20 Oboe/`libopus` JNI engine |
| `protocol/` | RFC-verified crypto and wire-framing test vectors (`test_vectors.json`) |
| `docs/` | Architecture notes, wire protocol specification, virtual cable guide, and [release runbook](docs/RELEASING.md) |
| `packaging/` | Windows Inno Setup 6 installer script (`packaging/windows/wrenaudio.iss`) |
| `scripts/` | Local release packaging script (`scripts/build-release.ps1`) |
| `design-system/` | UI design guides for Windows ([MASTER.md](design-system/wrenaudio/MASTER.md)) and Android ([ANDROID.md](design-system/wrenaudio/ANDROID.md)) |
| `assets/` | Brand SVGs, Windows tray state icons, and README screenshots |

## Troubleshooting

- Windows settings and runtime logs are stored at `%APPDATA%\WrenAudio\config.toml` and `%APPDATA%\WrenAudio\wrenaudio.log`.
- Click **Test sound** on the Windows Overview page (Speaker card) to play a 1-second test tone directly to the phone, isolating network playback from Windows loopback routing.
- If the phone cannot connect or discover your PC, allow TCP `48120` and UDP `48121` in Windows Firewall on private networks. When mDNS is blocked on a router or VPN, set the PC IP address manually from the Computers tab on Android.
- Over USB, inspect Android native audio and transport logs with `adb logcat -s WrenAudio:*`.

## Contributing

Contributions are welcome. See [CONTRIBUTING.md](CONTRIBUTING.md) for build checks, protocol vector requirements, and UI guidelines, and [CHANGELOG.md](CHANGELOG.md) for project history.

## License

Dual-licensed under either of:

- [MIT License](LICENSE-MIT)
- [Apache License, Version 2.0](LICENSE-APACHE)

at your option.
