<h1 align="center">
  <img src="assets/brand/logo.svg" alt="WrenAudio: use your Android phone as a wireless microphone and speaker for Windows" width="540" />
</h1>

<p align="center">
  <strong>Use your Android phone as a wireless microphone and speaker for your Windows PC.</strong><br />
  Low latency over Wi-Fi, end-to-end encrypted, and asleep until an app actually needs audio.
</p>

<p align="center">
  <a href="https://github.com/rubenssc/wrenaudio/releases/latest"><img src="https://img.shields.io/github/v/release/rubenssc/wrenaudio?style=flat-square&color=22D3EE&label=release" alt="Latest release" /></a>
  <a href="https://github.com/rubenssc/wrenaudio/releases"><img src="https://img.shields.io/github/downloads/rubenssc/wrenaudio/total?style=flat-square&color=22C55E" alt="Total downloads" /></a>
  <a href="https://github.com/rubenssc/wrenaudio/actions/workflows/ci-windows.yml"><img src="https://img.shields.io/github/actions/workflow/status/rubenssc/wrenaudio/ci-windows.yml?branch=main&style=flat-square&logo=rust&label=Windows%20CI" alt="Windows CI status" /></a>
  <a href="https://github.com/rubenssc/wrenaudio/actions/workflows/ci-android.yml"><img src="https://img.shields.io/github/actions/workflow/status/rubenssc/wrenaudio/ci-android.yml?branch=main&style=flat-square&logo=android&label=Android%20CI" alt="Android CI status" /></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20%2F%20Apache--2.0-94A3B8?style=flat-square" alt="Dual licensed MIT or Apache-2.0" /></a>
  <a href="https://github.com/rubenssc/wrenaudio/stargazers"><img src="https://img.shields.io/github/stars/rubenssc/wrenaudio?style=flat-square&color=FACC15" alt="GitHub stars" /></a>
</p>

<p align="center">
  <a href="https://github.com/rubenssc/wrenaudio/releases/latest"><strong>Download</strong></a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#features">Features</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#faq">FAQ</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

<p align="center">
  <a href="assets/showcase/android-standby.webp"><img src="assets/showcase/android-standby.webp" width="200" alt="WrenAudio Home screen: Studio PC connected in standby, with microphone and speaker controls" /></a>
  <a href="assets/showcase/android-pairing.webp"><img src="assets/showcase/android-pairing.webp" width="200" alt="Pairing screen with Scan code and Enter code options, PC address, port, and six-digit PIN" /></a>
  <a href="assets/showcase/android-computers.webp"><img src="assets/showcase/android-computers.webp" width="200" alt="Computers tab showing Studio PC as connected, with pairing management controls" /></a>
  <a href="assets/showcase/android-quality.webp"><img src="assets/showcase/android-quality.webp" width="200" alt="Settings screen with Fast, Balanced, and Lossless audio quality, microphone boost, and noise reduction" /></a>
</p>

WrenAudio is a free, open-source app pair for Android and Windows. Your phone shows up as a microphone in Discord, Zoom, Microsoft Teams, OBS, games, and browser calls, and it can also play your PC's sound through the phone speaker or headphones plugged into the phone. It runs over your local Wi-Fi with no account, no cloud relay, and no USB cable.

Between calls, WrenAudio keeps only a small encrypted control connection open and leaves the phone's microphone and audio engine off. When a Windows app starts recording or playing sound, the phone wakes its microphone or speaker; when the app stops, the phone goes back to standby within seconds.

## Use cases

- A desktop PC with no microphone, or a laptop mic that sounds worse than your phone
- Voice chat in Discord or in-game while gaming
- Video calls in Zoom, Teams, or Google Meet
- Streaming and recording in OBS Studio
- Listening to PC audio on your phone, or on wired or Bluetooth headphones connected to it
- Two-way calls with the phone acting as both mic and speaker, with hardware echo cancellation

## Features

| Feature | Details |
| --- | --- |
| Wake on demand | Windows watches for apps that open a capture stream or play non-silent audio, then starts the matching stream on the phone. Each direction can also be forced `On` or `Mute`. |
| Near-zero idle cost | In standby the Android service holds one TCP connection with no WakeLock, no WifiLock, and no audio buffers. The green microphone indicator stays off. |
| Low latency | 48 kHz audio in 5 ms or 10 ms frames over UDP, WASAPI `IAudioClient3` on Windows, and Oboe/AAudio on Android. |
| Three quality modes | Fast (Opus LowDelay), Balanced (Opus with in-band FEC), or Lossless (raw 16-bit PCM). Changing the mode on one device updates the other. |
| Clean voice | RNNoise noise suppression and an 80 Hz high-pass filter on Windows, plus optional mic boost and noise reduction on Android. |
| Full duplex with AEC | When mic and speaker run together, Android switches to its voice-communication profile to engage hardware acoustic echo cancellation. |
| Encrypted and paired | QR code or 6-digit PIN pairing, Ed25519 device identities, and ChaCha20-Poly1305 encryption on both control and audio traffic. |
| Smart routing | Works with one free virtual audio cable. The speaker stream follows your Windows default playback device as it changes. |
| Tray app | Rust system tray app with a console window, optional autostart, and status icons for each stream state. |
| Open source | Dual licensed MIT or Apache-2.0. No ads, no account, and no analytics SDKs. |

## Quick start

You need Windows 10 or 11 (x64), an Android 10+ phone, and both devices on the same Wi-Fi network.

1. **Install a virtual audio cable on Windows.** Apps need an input device to select, so install the free [VB-Audio Virtual Cable](https://vb-audio.com/Cable/). Set the cable endpoints to 48,000 Hz in `mmsys.cpl`. [docs/WINDOWS_VIRTUAL_CABLE.md](docs/WINDOWS_VIRTUAL_CABLE.md) has the full walkthrough, including a two-cable setup.
2. **Install WrenAudio on Windows.** Download `WrenAudio-Setup-<version>-x64.exe` from the [latest release](https://github.com/rubenssc/wrenaudio/releases/latest) and run it, or use the portable zip.
3. **Install WrenAudio on Android.** Download `wrenaudio-<version>-android.apk` from the same release on your phone and open it. Android will ask you to allow installs from your browser or file manager.
4. **Pair.** Update both apps before pairing a new phone. In Windows, click **Pair phone**. On Android, tap **Pair a computer** or **+**. Scan the QR code, or choose **Enter code** and enter the PC address, port `48120`, and PIN. Compare all three groups of the verification code on both screens. If they match, click **Codes match** on Windows. For manual entry, also confirm on Android. Cancel if either code is missing or different. Existing pairs can reconnect without repeating this step.
5. **Connect.** Open **Home** on Android. If the phone shows **Off**, tap **Turn on** and allow microphone access when prompted. Windows shows **Waiting** until the phone connects. **Ready** means the connection is open and audio can start on demand.
6. **Pick the mic in your app.** In Discord, Zoom, OBS, or Windows Sound settings, choose `CABLE Output` (or `CABLE-A Output` with two cables) as the microphone. Opening that input starts the phone microphone in **Auto** mode.

> [!NOTE]
> The Windows binaries are not code-signed yet, so Microsoft Defender SmartScreen may warn on first launch. Choose **More info** and then **Run anyway**. You can check every download against `SHA256SUMS.txt` in the release.

## Download

All builds are on [GitHub Releases](https://github.com/rubenssc/wrenaudio/releases/latest).

| File | Platform | Notes |
| --- | --- | --- |
| `WrenAudio-Setup-<version>-x64.exe` | Windows 10/11 x64 | Per-user installer with Start Menu shortcut, optional autostart, and clean uninstall |
| `wrenaudio-<version>-windows-x64-portable.zip` | Windows 10/11 x64 | Standalone `wrenaudio.exe`, no install needed |
| `wrenaudio-<version>-android.apk` | Android 10+ | Signed release APK |
| `SHA256SUMS.txt` | | Checksums for all files |

## How it works

```text
Windows apps (Discord / Zoom / Teams / OBS / browser)
   │  ▲
   ▼  │  Virtual mic (VB-Cable) and default playback or virtual speaker
┌────────────────────────────────────────────────────────────────────┐
│  WrenAudio for Windows (Rust tray + egui console)                  │
│  WASAPI bridge · session activity and volume sync                  │
│  Opus/PCM codec · RNNoise · adaptive jitter buffer · mDNS          │
└───────────────┬────────────────────────────────┬───────────────────┘
                │ Encrypted TCP control (48120)  │ Encrypted UDP audio (48121)
                │ Always on, idle                │ Only while streaming
┌───────────────▼────────────────────────────────▼───────────────────┐
│  WrenAudio for Android (Kotlin Compose + C++20 Oboe/libopus NDK)   │
│  Zero-WakeLock standby service · Media / Mic / Full-duplex AEC     │
└────────────────────────────────────────────────────────────────────┘
```

### Standby on Android

While connected and idle, `StandbyService` holds one encrypted TCP control connection. It releases audio streams and power locks when streaming stops. On Android 11 and later, allow notifications and tap the resume notification after reboot if you enabled start on boot. You can also resume standby from the app.

### Wake on demand from Windows

The tray app watches WASAPI capture sessions (`IAudioSessionManager2`) and playback peaks (`IAudioMeterInformation`, above -65 dBFS). When Discord, Zoom, or OBS opens the virtual mic, the phone microphone starts. When the app releases it, the phone returns to standby after 2 seconds; speaker playback stops after 4 seconds of silence. Both timeouts are adjustable. Each stream can also be set to `Auto`, `On`, or `Mute` from the Overview page or the tray menu.

### Routing

With one virtual cable, WrenAudio uses the cable for the microphone and captures your Windows default playback device for the speaker, following it when you plug in headphones or switch outputs. With two cables (VB-Cable A + B), the microphone and speaker each get their own virtual device.

### Audio pipeline

Android picks an audio profile to match the active streams: stereo `Media` for speaker only, `Mic` with optional boost and noise reduction, and `VoiceCommunication` when both directions run so the hardware echo canceller engages. Both sides run 48 kHz audio through bundled static `libopus` with in-band FEC and mic DTX, an adaptive jitter buffer, and PI-controlled clock-drift resampling. Windows adds RNNoise (`nnnoiseless`) and an 80 Hz high-pass filter on the microphone path.

### Quality modes

Click the quality setting on Windows **Overview** or open **Settings** on either connected device. The change applies to the next stream. **Ping** measures the network round trip. Audio delay also depends on capture, encoding, buffering and playback. Windows reports jitter and packet loss for the incoming microphone stream only.

The quality mode is shared over the control channel, so changing it on either device updates the other.

| Mode | Wire preset | Frame | Encoding | Best for |
| --- | --- | --- | --- | --- |
| Fast | `Opus5ms` | 5 ms | Opus LowDelay, 64 kbps mono mic, 160 kbps stereo speaker | Lowest latency on strong, stable Wi-Fi |
| Balanced (default) | `Opus10ms` | 10 ms | Opus VOIP/Audio with in-band FEC and mic DTX, 64 kbps mic, 128 kbps speaker | Everyday calls and playback; recovers from brief packet loss |
| Lossless | `RawPcm5ms` | 5 ms | Uncompressed 16-bit PCM | Maximum fidelity on an uncongested LAN |

## Security and privacy

- Pairing uses Ed25519 device identities, ephemeral X25519, a PIN proof and a verification code derived from the exchange. Scanning the QR code also checks the PC public key. See the [security model](SECURITY.md#security-model) before pairing on a shared network.
- Every connection runs a fresh X25519 handshake and derives four ChaCha20-Poly1305 session keys with HKDF-SHA256 (two for TCP control, two for UDP audio). Monotonic sequence nonces and a 64-packet sliding window block replays.
- Android opens the microphone only when a paired PC asks for it. The standby notification has a one-tap Privacy Mute.
- Audio stays on your network. There is no account, server, or cloud relay.

[SECURITY.md](SECURITY.md) covers the threat model and how to report vulnerabilities. [docs/CODE_SIGNING_POLICY.md](docs/CODE_SIGNING_POLICY.md) documents our Windows release code signing policy (applying for free open-source signing via SignPath Foundation). [docs/PROTOCOL.md](docs/PROTOCOL.md) is the wire specification.

## FAQ

**Do I need a virtual audio cable?**
For the microphone, yes. Windows apps can only pick an existing input device, and the virtual cable provides one. The speaker direction works without a cable because WrenAudio captures your default playback device.

**Does it work over USB or the internet?**
WrenAudio connects over Wi-Fi on your local network. It also works over a private VPN such as Tailscale, as long as TCP `48120` and UDP `48121` are reachable. USB is not supported.

**Will it drain my phone battery?**
In standby the app keeps one idle TCP connection and holds no WakeLock or WifiLock, so the battery cost is close to that of any app with a background connection. Audio processing runs only while a stream is active.

**Does it need root?**
No. It is a normal Android app that uses standard microphone and foreground service permissions.

**Is there a macOS, Linux, or iPhone version?**
Not yet. WrenAudio currently supports Windows 10/11 and Android 10+.

**How does it compare to WO Mic or AudioRelay?**
WrenAudio is fully open source, encrypts all traffic, needs no account, and starts and stops streams automatically based on what Windows apps are doing. If you need USB, Bluetooth transport, or other platforms, those apps cover more ground today.

## Troubleshooting

- Settings and logs live at `%APPDATA%\WrenAudio\config.toml` and `%APPDATA%\WrenAudio\wrenaudio.log`.
- If the phone can't find or reach your PC, allow TCP `48120` and UDP `48121` in Windows Firewall for private networks. If your router or VPN blocks mDNS discovery, enter the PC's IP address on the Android Computers tab.
- Click **Test sound** on the Speaker card in the Windows Overview page to send a 1-second tone straight to the phone. If you hear it, the network path works and any problem is in Windows playback routing.
- With the phone on USB debugging, read native audio and transport logs with `adb logcat -s WrenAudio:*`.

Still stuck? [Open an issue](https://github.com/rubenssc/wrenaudio/issues/new/choose) and attach the Windows log.

## Build from source

### Windows

Requires Rust stable and CMake on `PATH` (for bundled static `libopus`). Use either the `x86_64-pc-windows-msvc` toolchain with Visual Studio C++ Build Tools, or `x86_64-pc-windows-gnu` with MinGW-w64 and `CMAKE_GENERATOR="MinGW Makefiles"`.

```powershell
cd windows
cargo test --workspace
cargo build --release --bin wrenaudio
```

Run `windows\target\release\wrenaudio.exe`, or pass `--minimized` to start in the tray. Launching it again brings the running window to the front.

### Android

Requires JDK 17+ (CI uses JDK 21), Android SDK API 35, Android NDK `27.2.12479018`, and CMake `3.22.1`.

```powershell
cd android
.\gradlew testDebugUnitTest assembleDebug
adb install -r app\build\outputs\apk\debug\app-debug.apk
```

### Project layout

| Path | Contents |
| --- | --- |
| `windows/` | Rust workspace: `wrenaudio-protocol`, `wrenaudio-audio`, `wrenaudio-net`, `wrenaudio-app` |
| `android/` | Kotlin and Jetpack Compose app (`dev.wrenaudio.app`) with a C++20 Oboe/`libopus` JNI engine |
| `protocol/` | RFC-verified crypto and framing test vectors shared by both platforms (`test_vectors.json`) |
| `docs/` | [Architecture](docs/ARCHITECTURE.md), [wire protocol](docs/PROTOCOL.md), [virtual cable guide](docs/WINDOWS_VIRTUAL_CABLE.md), [release runbook](docs/RELEASING.md), and [code signing policy](docs/CODE_SIGNING_POLICY.md) |
| `packaging/` | Inno Setup 6 installer script (`packaging/windows/wrenaudio.iss`) |
| `scripts/` | Local release packaging script (`scripts/build-release.ps1`) |
| `design-system/` | UI guides for [Windows](design-system/wrenaudio/MASTER.md) and [Android](design-system/wrenaudio/ANDROID.md) |
| `assets/` | Brand SVGs, tray state icons, and README screenshots |

## Contributing

Bug reports, device test results, and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) explains the build checks, protocol vector rules, and UI guidelines. Release history is in [CHANGELOG.md](CHANGELOG.md).

If WrenAudio is useful to you, a star on GitHub helps other people find it.

## License

Dual licensed under either the [MIT License](LICENSE-MIT) or the [Apache License, Version 2.0](LICENSE-APACHE), at your option.
