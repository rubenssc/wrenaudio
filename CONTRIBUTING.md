# Contributing to WrenAudio

Thank you for your interest in contributing to **WrenAudio**!

## Repository Layout

- `windows/` — Rust Cargo workspace (`wrenaudio-protocol`, `wrenaudio-audio`, `wrenaudio-net`, `wrenaudio-app`)
- `android/` — Kotlin + Jetpack Compose + C++20 Oboe/`libopus` NDK app (`dev.wrenaudio.app`)
- `protocol/` — Shared deterministic test vectors (`test_vectors.json`)
- `docs/` — Wire protocol spec, architecture notes, and setup guides
- `design-system/wrenaudio/` — UI/UX design guides for Windows (`MASTER.md`) and Android (`ANDROID.md`)

## Before Submitting a PR

1. **Protocol changes:** Update `docs/PROTOCOL.md` and `protocol/test_vectors.json`, and ensure both Rust and Kotlin vector tests pass.
2. **Windows (Rust):**
   ```powershell
   cd windows
   cargo fmt --check
   cargo clippy --workspace --all-targets
   cargo test --workspace
   ```
3. **Android (Kotlin + C++):**
   ```powershell
   cd android
   .\gradlew testDebugUnitTest assembleDebug
   ```
4. **UI changes:** Follow `design-system/wrenaudio/MASTER.md` (Windows) and `design-system/wrenaudio/ANDROID.md` (Android): token colors, no emojis as structural icons, ≥48dp Android touch targets, and Dark + Light contrast parity on Android.

## Licensing

By contributing, you agree that your contributions will be dual-licensed under the MIT and Apache-2.0 licenses.
