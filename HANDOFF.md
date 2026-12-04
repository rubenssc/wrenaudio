# WrenAudio — Live Handoff

## Last Updated

- 2026-12-04 23:36 (+05:45) · Antigravity (Gemini)

## Current Status & Recent Progress

- Rewrote and restructured `README.md` for GitHub publication: added section jump links, organized How it works (standby, wake-on-demand, zero-touch routing, audio pipeline/AEC), added an Audio quality table, Security and privacy, Requirements, end-to-end Getting started (virtual cable, MSVC/GNU Windows build, Android build/install, QR/PIN pairing), updated Architecture diagram, Repository layout table, Troubleshooting, and Contributing. Verified all local links, anchors, UI labels, and UTF-8 formatting.
- Removed the square blue Windows tab fill. The installed console uses a blue selection underline and a light underline when keyboard focus moves to an inactive tab. Verified all three tabs with mouse and keyboard, plus strict Clippy, 33 tests, and the release build.
- Installed the tray fix at `windows/target/release/wrenaudio.exe`. The app started hidden with `--minimized`, opened on a normal launch, and reopened on the same process after closing the console to the tray.
- Tray actions and repeat launches now wake the Windows message loop directly. Left-click opens the console and right-click opens its menu. A native Quit menu event passed automated dispatch and hidden-window wake checks. All 33 Windows tests, strict Clippy, and the release build passed.
- The Windows console now uses opaque surfaces and a fixed top strip for Overview, Routing, Settings, and Pair phone. The floating glass renderer, ambient glow, and extra bottom scroll padding were removed. The Windows design spec is in `design-system/wrenaudio/MASTER.md`.
- Android Home telemetry now shows latency and audio route. Verified connected standby in both themes on the emulator, and all 13 JVM tests and the debug build passed. Installed the updated APK on CPH2719 and verified its SHA-256 hash against the tested build.
- Refreshed the four 1000 × 1710 README mockups with more clearance around the native clock, Wi-Fi, and battery icons. The API 30 emulator paired with a loopback WrenAudio peer for the connected views. The screen and status-bar pixels match the captures, and the gallery fits desktop and mobile widths.
- The user authorized agents to commit their completed, verified WrenAudio changes locally by default. `AGENTS.md` records the standing permission and the separate approval for remotes and publication.
- Recorded the first local Git baseline on `main`. Audited the candidate files for generated artifacts and scanned for common credential patterns. GitHub publication is pending authorization.
- Baseline verification passed Windows Clippy, 31 Rust tests, the Windows release build, and Android's 13 tests and debug build.
- Fixed the Android Liquid Glass navbar's rectangular press overlay. The tab uses the moving glass highlight for touch feedback and a rounded outline for keyboard focus.
- Compared baseline and fixed screenshots in dark and light themes on the API 30 emulator. The pressed tab no longer changed color outside the animated highlight. Verified taps, rapid switches, drag selection, and keyboard focus.
- `testDebugUnitTest assembleDebug` passed all 13 JVM tests. The patched debug APK installed on CPH2719 without opening the app.
- The Android UI was redesigned from scratch as **Quiet Signal**. The spec is in `design-system/wrenaudio/ANDROID.md`, and `MASTER.md` now covers Windows only.
  - The UI is monochrome. Color appears only for state: green for live, red for muted or destructive, amber for setup. Titles use large type, and grouped cards have hairline borders.
  - Home has a signal orb that toggles standby and a one-word status (Not set up / Off / Connecting / Ready / Live). It also shows a plain-language subtitle, one telemetry line, a Turn on/off button, a Finish setup card, and Audio rows with mic and speaker meters and mute buttons.
  - Computers lists paired PCs. Each row has a Connected pill and an overflow sheet with Move up, Set address manually, and Forget.
  - Settings is grouped into Audio quality, Microphone, General, and About.
  - Pair opens full screen. It has a Scan code / Enter code segmented control, a rounded viewfinder with corner brackets, and six PIN boxes.
  - The Liquid Glass nav bar (`ui/glass/`) has Home, Computers, and Settings tabs.
- The QR scanning logic (CameraX + ZXing), ViewModel API, and service, data, and protocol code are unchanged.
- Gradle must run outside the agent sandbox because the wrapper lock in `~\.gradle` is not writable inside it.

## Modified Files

- `windows/crates/wrenaudio-app/src/{main,tray,ui}.rs` — single-instance activation, native tray dispatch, and startup visibility.
- `windows/crates/wrenaudio-app/src/{main,theme,ui}.rs` — desktop navigation, window size, and opaque console styles. The old `glass_nav.rs` module was deleted.
- `design-system/wrenaudio/MASTER.md` — Windows console layout and color tokens.
- `android/.../ui/HomeScreen.kt`, `design-system/wrenaudio/ANDROID.md` — display and spec for Home telemetry.
- `assets/showcase/android-*.webp` — updated Android captures and wider clearance around the status bar.
- `README.md` — finalized GitHub documentation (screenshots, how it works, quality table, security, requirements, build/pairing quickstart, architecture, repository layout, troubleshooting, contributing).
- `AGENTS.md` — standing permission for focused local commits.
- `.gitignore` — exclude generated Java heap dumps from Git.
- `android/.../ui/glass/LiquidGlassNavBar.kt` — tab touch feedback and rounded keyboard-focus outline.
- `android/app/src/main/java/dev/wrenaudio/app/ui/theme/{Color,Theme,Type}.kt` — `WrenColors`/`LocalWrenColors`/`WrenTheme`/`WrenType` tokens. The old `LocalWrenExtendedColors`/`telemetryStyle` were removed.
- `android/.../ui/components/QuietComponents.kt` — new shared primitives.
- `android/.../ui/{HomeScreen,DevicesScreen,SettingsScreen,PairingScreen,MainActivity}.kt` — rewritten.
- `design-system/wrenaudio/ANDROID.md` (new), `MASTER.md` (scope note).
- Pre-redesign UI backup: `C:\Users\Ruben\.gemini\antigravity\brain\87b3746a-cdea-4d31-b8af-ccee89242c5f\scratch\ui-backup\`.

## Pending Tasks

1. Check the installed Windows console at normal and minimum sizes, including all three pages and the Pair phone dialog. The notification-area menu entries can be exercised manually, including a full Quit of the running app.
2. Review dark and light themes on CPH2719, including hardware blur and refraction.
3. Verify on CPH2719 that changing quality from either app updates the other, then restore Balanced.
4. Verify the diagnostic tone, full duplex, single-cable contention, device hotplug, and Wi-Fi reconnect.
5. Finalize the walkthrough. Keep the repo local until the user authorizes a remote or publication.

## Known Issues & Blockers

- Emulator screenshots exercised the fallback glass renderer on API 30. The API 36 phone has the updated APK and still needs a visual check of the hardware glass effects.
- Windows GNU builds require host TEMP/TMP, CMake on PATH, and `CMAKE_GENERATOR=MinGW Makefiles`.
- `cargo fmt --all -- --check` reports existing formatting differences in 22 Rust files. Keep formatting fixes in a focused change.

## Next Steps for Resuming Agent

1. Use the running Windows release at the path above when desktop control is available.
2. Continue the pending phone and hardware tests above.
