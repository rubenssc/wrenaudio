# WrenAudio — Live Handoff

## Last Updated

- 2026-12-05 22:35 (+05:45) · Antigravity (Gemini)

## Current Status & Recent Progress

- **README rewrite for discoverability (local commit, not pushed):** keyword-rich H1/intro, live release/downloads/CI/stars badges, use cases, feature table, download-first Quick start, FAQ, and Build from source moved lower. Facts re-verified against code (-65 dBFS, 2 s/4 s timeouts, Opus bitrates, 80 Hz HPF, Pair phone, Test sound, `--minimized`). Fixed stale single-cable Option B in `docs/WINDOWS_VIRTUAL_CABLE.md` to match `Routes::resolve` (mic on cable, speaker on default playback).

- **Published WrenAudio to GitHub:** `https://github.com/rubenssc/wrenaudio` (`main` tracking `origin/main`, repo-local `rubenssc` identity preserved without modifying global Git or `gh` defaults).
- **Published GitHub Release `v0.1.0`:** `https://github.com/rubenssc/wrenaudio/releases/tag/v0.1.0` (Release run `47402404846` — `windows-release` 2m3s, `android-release` 4m20s, `publish-release` 12s):
  - `WrenAudio-Setup-0.1.0-x64.exe` (Inno Setup 6 Windows installer)
  - `wrenaudio-0.1.0-windows-x64-portable.zip` (portable Windows x64 binary)
  - `wrenaudio-0.1.0-android.apk` (signed Android release APK, verified with `apksigner`)
  - `SHA256SUMS.txt`
- **Both CI workflows green on `main`:**
  - `Windows (Rust) CI` (`47399870388`, 7m15s): `cargo fmt --check`, strict Clippy, all Rust tests, release binary.
  - `Android (Kotlin + NDK) CI` (`47401313081`, 5m34s): fixed `ci-android.yml` and `release.yml` (`03f6ae4`) to use preinstalled `$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager` and `actions/setup-java@v5` after Google removed the legacy `tools` package.
- Configured all four Android signing secrets (`WRENAUDIO_KEYSTORE_BASE64`, `WRENAUDIO_KEYSTORE_PASSWORD`, `WRENAUDIO_KEY_ALIAS`, `WRENAUDIO_KEY_PASSWORD`) on `rubenssc/wrenaudio` from the local keystore at `C:\Users\Ruben\.wrenaudio-release\wrenaudio-release.jks`.

## Modified Files

- `.github/workflows/{ci-android.yml,release.yml}` — preinstalled `sdkmanager` + `setup-java@v5`, tag-driven GitHub Release pipeline.
- `windows/crates/wrenaudio-app/{build.rs,assets/wrenaudio.rc,assets/wrenaudio.ico}` — embedded Windows icon and version metadata.
- `android/app/{build.gradle.kts,proguard-rules.pro}` — release signing config and JNI ProGuard rule.
- `packaging/windows/wrenaudio.iss`, `scripts/build-release.ps1` — Inno Setup 6 installer and local packager.
- `README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `docs/RELEASING.md`, `.gitignore`, `PLAN.md`, `HANDOFF.md`.

## Pending Tasks

1. Push the README commit when authorized, and set the GitHub repo description/topics (suggested in chat).
2. Back up `C:\Users\Ruben\.wrenaudio-release\wrenaudio-release.jks` and `android/keystore.properties` in a safe offline location (required for all future Android APK upgrades).
3. Optional hardware verification on CPH2719 and Windows desktop: hardware Liquid Glass blur/refraction in dark/light themes, cross-device quality sync, Test sound tone, full-duplex, single-cable contention, hotplug, and Wi-Fi reconnect.
4. Optional post-launch hardening: apply for open-source Windows code signing (e.g., SignPath Foundation) to eliminate Microsoft Defender SmartScreen warnings.

## Known Issues & Blockers

- Windows release binaries are currently unsigned (SmartScreen warning on first run).
- Gradle must run outside the agent sandbox because `~/.gradle` wrapper locks are not writable inside it.

## Next Steps for Resuming Agent

1. Check GitHub Issues / Actions on `rubenssc/wrenaudio` or continue hardware verification and `v0.1.1` / `v0.2.0` features.
