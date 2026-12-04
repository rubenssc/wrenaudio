# WrenAudio — Live Handoff

## Last Updated

- 2026-12-05 00:20 (+05:45) · Antigravity (Gemini)

## Current Status & Recent Progress

- Completed full GitHub publish and `v0.1.0` release preparation (strictly local; no remote or push performed):
  - Formatted all 21 Rust files with `cargo fmt --all`; `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, all 33/33 Rust tests (including `loopback_session`), and `cargo build --release --bin wrenaudio` passed.
  - Added multi-size Windows app icon (`wrenaudio.ico`, 16–256 px), `VS_VERSION_INFO` (`wrenaudio.rc`), and zero-dependency `build.rs` supporting both `gnu` (`windres`) and `msvc` (`rc.exe` / Windows SDK). Verified embedded metadata on `windows/target/release/wrenaudio.exe`.
  - Configured Android release signing in `android/app/build.gradle.kts` (env-var precedence for CI secrets over untracked `android/keystore.properties`) and added JNI ProGuard keep rule. Generated a 4096-bit RSA PKCS12 release keystore at `C:\Users\Ruben\.wrenaudio-release\wrenaudio-release.jks` (outside repo). Passed `.\gradlew.bat testDebugUnitTest assembleRelease` and verified the signed APK with `apksigner verify` (APK Signature Scheme v2).
  - Added Inno Setup 6 Windows installer (`packaging/windows/wrenaudio.iss`), PowerShell 5.1 release packager (`scripts/build-release.ps1`), and tag-driven GitHub Releases workflow (`.github/workflows/release.yml`).
  - Packaged local `dist/v0.1.0/` (gitignored): `wrenaudio-0.1.0-windows-x64-portable.zip`, `wrenaudio-0.1.0-android.apk`, and `SHA256SUMS.txt`. (Inno Setup 6 is not installed locally; `release.yml` builds `WrenAudio-Setup-0.1.0-x64.exe` automatically on `windows-latest`.)
  - Updated `README.md` (Download section + repo layout), `CHANGELOG.md` (`0.1.0`), `CONTRIBUTING.md`, `docs/RELEASING.md`, and `.gitignore` (`dist/`, `android/keystore.properties`).
- Prior verified milestones remain intact: opaque Windows console with tab underlines, native tray wake/reopen, Android Quiet Signal UI + Liquid Glass navbar, and refreshed README showcase screenshots.

## Modified Files

- `windows/crates/wrenaudio-app/{build.rs,assets/wrenaudio.rc,assets/wrenaudio.ico}` — embedded Windows icon and version metadata.
- `windows/crates/*/src/*.rs`, `windows/crates/*/tests/*.rs` — formatted with `cargo fmt --all`.
- `android/app/{build.gradle.kts,proguard-rules.pro}` — release signing config and JNI keep rule.
- `packaging/windows/wrenaudio.iss` — Inno Setup 6 per-user/optional-elevation Windows installer.
- `scripts/build-release.ps1` — local `dist/v<version>/` packager with signature verification and SHA-256 checksums.
- `.github/workflows/release.yml` — tag-triggered Windows + Android release build and GitHub Release publisher.
- `README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `docs/RELEASING.md`, `.gitignore`, `PLAN.md`, `HANDOFF.md`.

## Pending Tasks

1. Wait for explicit user authorization to add `origin` (`https://github.com/rubenssc/wrenaudio.git`), push `main`, configure the 4 Android signing GitHub Actions secrets, and tag `v0.1.0`.
2. Optional local hardware checks on CPH2719 and Windows desktop: hardware Liquid Glass blur/refraction in dark/light themes, cross-device audio quality sync, Test sound tone, full-duplex, single-cable contention, hotplug, and Wi-Fi reconnect.
3. Optional: install Inno Setup 6 locally if building `WrenAudio-Setup-0.1.0-x64.exe` before pushing `v0.1.0` to GitHub Actions.

## Known Issues & Blockers

- Windows release binaries are currently unsigned (Microsoft Defender SmartScreen will warn on first launch until signed or reputation builds).
- Android release keystore lives outside Git at `C:\Users\Ruben\.wrenaudio-release\wrenaudio-release.jks` — must be backed up securely and added as `WRENAUDIO_KEYSTORE_*` GitHub Secrets before tagging `v0.1.0`.
- Gradle must run outside the agent sandbox because `~/.gradle` wrapper locks are not writable inside it.

## Next Steps for Resuming Agent

1. If the user authorizes publishing to GitHub, follow `docs/RELEASING.md` while keeping repo-local `rubenssc` Git identity isolated from global Git (`Chloe`) and default `gh` (`homelander11`).
2. Otherwise, continue any remaining physical-device hardware checks or install Inno Setup 6 locally if requested.
