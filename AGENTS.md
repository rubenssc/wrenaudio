# WrenAudio — Agent & Project Guide

## Project Overview
**WrenAudio** is an open-source, low-latency, low-resource wireless microphone and speaker bridge between an **Android phone** and a **Windows PC** over LAN Wi-Fi.
- **Standby Philosophy:** Android runs continuously in the background with near-zero battery/CPU/RAM usage (persistent idle encrypted TCP control channel only; zero WakeLock, WifiLock, or Oboe audio streams while idle). Microphone and speaker streams activate strictly on demand when Windows detects WASAPI audio activity or when overridden manually.
- **GitHub Target (Local-Only Until Authorized):** `https://github.com/rubenssc/wrenaudio` (`rubenssc` / `Ruben Chaudhary`, GitHub ID `146335867`).

## Repository Layout
```text
C:\Users\Ruben\Documents\wrenaudio\
├── AGENTS.md                 # Stable project rules, build commands, and constraints
├── PLAN.md                   # Architecture decisions, milestones, and checklist
├── HANDOFF.md                # Compact live handoff snapshot (<100 lines, overwritten in place)
├── README.md                 # Project documentation (MIT OR Apache-2.0 dual licensed)
├── design-system/wrenaudio/MASTER.md  # Acoustic Studio Precision UI/UX & icon tokens
├── docs/                     # PROTOCOL.md, ARCHITECTURE.md, WINDOWS_VIRTUAL_CABLE.md
├── protocol/test_vectors.json # Cross-platform RFC-verified crypto & framing vectors
├── assets/brand/             # icon.svg, logo.svg, 6-state tray SVGs
├── windows/                  # Rust workspace (WASAPI + Tokio + egui + System Tray)
│   └── crates/
│       ├── wrenaudio-protocol/ # Wire framing, Ed25519/X25519/HKDF/ChaCha20-Poly1305, jitter buffer
│       ├── wrenaudio-audio/    # AudioBackend trait, WASAPI render/loopback/activity monitor, codecs, DSP
│       ├── wrenaudio-net/      # TCP control server, UDP audio plane, mDNS advertiser, config store
│       └── wrenaudio-app/      # System tray, egui console UI, autostart, file logger
└── android/                  # Kotlin + Jetpack Compose + C++20 Oboe/libopus NDK app
    └── app/src/main/
        ├── cpp/              # CMakeLists.txt, spsc_ring_buffer.h, audio_engine.{h,cpp}, jni_bridge.cpp
        └── java/dev/wrenaudio/app/
            ├── protocol/     # Kotlin mirror of wrenaudio-protocol verified against test_vectors.json
            ├── audio/        # NativeAudioEngine JNI wrapper, AudioRoutingController
            ├── data/         # PairedPcStore, PreferencesStore
            ├── net/          # PcDiscoveryManager (NSD/mDNS)
            ├── service/      # StandbyService foreground service, StandbyState, ReconnectBackoff
            └── ui/           # Compose Material 3 Dark+Light screens & pairing scanner
```

## Tech Stack & Identifiers
- **Windows:** Rust `stable-x86_64-pc-windows-gnu` (WinLibs MinGW-w64 UCRT), `windows` crate (WASAPI + `IAudioClient3` + MMCSS + qWAVE), `tokio`, `eframe`/`egui`, `tray-icon`, `mdns-sd`, `opus2` (bundled static Xiph `libopus`), `nnnoiseless` (pure-Rust RNNoise), `chacha20poly1305`, `ed25519-dalek`, `x25519-dalek`.
  - Default Windows codec preset: `Opus10ms` (`Opus5ms` and `RawPcm5ms` also available). Requires CMake on `PATH` and `$env:CMAKE_GENERATOR = "MinGW Makefiles"` for bundled static `libopus`.
- **Android:** Application ID `dev.wrenaudio.app`, `minSdk = 29`, `targetSdk = 35`, Kotlin + Jetpack Compose Material 3, Gradle `8.13`, Android NDK `27.2.12479018`, CMake `3.22.1`, Oboe `1.9.3`, `libopus 1.5.2` (`OPUS_FIXED_POINT=OFF` to avoid AArch64 NEON linker errors).
- **Protocol:** Persistent encrypted TCP control (`48120`), on-demand encrypted UDP audio (`48121`), mDNS `_wrenaudio._tcp.local.`, pairing URI `wrenaudio://pair?...`.

## Host Environment & Build/Test Commands
> **Critical Windows Host Quirk:** System `TEMP`/`TMP` points to `C:\WINDOWS\TEMP` (unwritable to non-admin). Always override `$env:TEMP` and `$env:TMP` to `$env:LOCALAPPDATA\Temp` in Cargo/Gradle shells. In Codex `workspace-write` sandbox, avoid shell commands (`apply_patch` only) and run builds from the host shell.

### Windows Build, Lint & Test (PowerShell)
```powershell
$env:TEMP = "$env:LOCALAPPDATA\Temp"
$env:TMP = "$env:LOCALAPPDATA\Temp"
$env:CARGO_TARGET_DIR = "$env:LOCALAPPDATA\Temp\wrenaudio-target"
$mingw = "$env:LOCALAPPDATA\Microsoft\WinGet\Packages\BrechtSanders.WinLibs.POSIX.UCRT_Microsoft.Winget.Source_8wekyb3d8bbwe\mingw64\bin"
$env:PATH = "$env:USERPROFILE\.cargo\bin;$mingw;C:\Program Files\CMake\bin;$env:PATH"
$env:CMAKE_GENERATOR = "MinGW Makefiles"
Set-Location "C:\Users\Ruben\Documents\wrenaudio\windows"

cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release --bin wrenaudio
Stop-Process -Name wrenaudio -Force -ErrorAction SilentlyContinue
Copy-Item -Force "$env:CARGO_TARGET_DIR\release\wrenaudio.exe" "C:\Users\Ruben\Documents\wrenaudio\windows\target\release\wrenaudio.exe"
```

### Android Build, Test & Deploy (PowerShell)
```powershell
$env:TEMP = "$env:LOCALAPPDATA\Temp"
$env:TMP = "$env:LOCALAPPDATA\Temp"
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$env:JAVA_HOME = "C:\Program Files\Android\Android Studio\jbr"
Set-Location "C:\Users\Ruben\Documents\wrenaudio\android"

.\gradlew.bat testDebugUnitTest assembleDebug
& "$env:ANDROID_HOME\platform-tools\adb.exe" install -r "app\build\outputs\apk\debug\app-debug.apk"
```

### Live Diagnostics
- **Windows log:** `%APPDATA%\WrenAudio\wrenaudio.log`
- **Windows config:** `%APPDATA%\WrenAudio\config.toml`
- **Android logcat:** `& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" logcat -d -s WrenAudio:*`

## Conventions & Hard Constraints
1. **Git & GitHub Isolation (STRICT):**
   - Repo-local `.git/config` is pinned to `Ruben Chaudhary <146335867+rubenssc@users.noreply.github.com>` and `credential.https://github.com.username = rubenssc`.
   - NEVER modify global `~/.gitconfig` (`Chloe`) or the default `gh` CLI account (`homelander11`).
   - The user grants standing authorization to commit WrenAudio task changes locally. After a task is complete and the relevant checks pass, review the diff and make a focused commit with the task changes and any required handoff updates.
   - Leave unrelated or pre-existing changes out of the commit. Follow task-specific limits on committing, including requests to leave work uncommitted.
   - Get separate explicit user authorization before adding a remote, pushing, publishing, or running destructive Git commands.
2. **UI/UX (`design-system/wrenaudio/MASTER.md`):**
   - Zero emojis as structural icons; use crisp geometric icons and tabular monospace telemetry.
   - Maintain *Acoustic Studio Precision* dark-first styling on Windows and Dark + Light parity on Android.
3. **Zero Clippy Warnings:** Always keep `cargo clippy --workspace --all-targets -- -D warnings` clean.
4. **Protocol Parity:** Any change to handshake, framing, flags, or crypto must stay byte-identical across Rust and Kotlin and pass `protocol/test_vectors.json`.
5. **Handoff Discipline:** Update `PLAN.md` checkboxes and overwrite `HANDOFF.md` (<100 lines) after every significant verified task.
