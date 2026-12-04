# WrenAudio — Architecture Plan & Milestones

## Key Architectural Decisions

| Area | Decision | Rationale |
| --- | --- | --- |
| **Brand & IDs** | `WrenAudio`, `dev.wrenaudio.app`, `_wrenaudio._tcp.local.` | Verified collision-free across GitHub, Google Play, Microsoft Store, and crates.io (replaced initial `AirAudio`). |
| **Windows Virtual Audio** | WASAPI bridge behind `AudioBackend` trait using existing virtual cables (VB-Audio Virtual Cable) + direct loopback on any render endpoint | Ships immediately without requiring kernel-mode EV-signed driver signing while remaining driver-extensible. |
| **Virtual Cable Filtering** | Exclude `16CH` / `channels > 2` companion endpoints (`CABLE In 16ch`) from `is_virtual_hint` | Prevents VB-Cable's unused 16ch endpoint from hijacking automatic `speaker_render` / `speaker_capture` routing. |
| **Zero-Touch Auto-Routing** | Auto-select stereo virtual cable for Mic and auto-follow Windows's default playback device for Speaker (unless a 2nd virtual cable exists), polling default-device/hotplug changes every ~1.2 s and recovering from unplugged saved IDs | Eliminates single-cable Mic/Speaker conflicts out of the box and automatically adapts when users plug in headphones or switch monitors. |
| **Windows console** | Keep the native title bar and place the three console pages and the Pair phone action in a fixed top strip. Use opaque surfaces and standard rectangular controls. | Keeps navigation visible while content scrolls and preserves the full width of a narrow desktop window. |
| **Android Quiet Signal** | Use the Android design tokens and a floating Liquid Glass bar with Android 12+ `RenderNode` and `RenderEffect` blur and Android 13+ AGSL refraction. | Keeps the phone’s existing tab and pairing interactions in the Android layout. |
| **Wake-on-Demand** | Automatic WASAPI `IAudioSessionManager2` + `IAudioMeterInformation` + `IAudioEndpointVolume` polling + manual `Auto / ForceOn / Muted` overrides | Keeps Android completely idle when no PC audio/mic is active while supporting instant manual overrides. |
| **Transport & Security** | Persistent encrypted TCP control (`48120`) + on-demand encrypted UDP audio (`48121`); Ed25519 + X25519 + HKDF-SHA256 + ChaCha20-Poly1305 | Near-zero idle network/battery overhead with forward-secret authenticated streams and replay protection. |
| **Android Audio Engine** | Thin C++20 Oboe/AAudio + `libopus 1.5.2` JNI engine with smart profiles (`Idle` / `SpeakerOnly` / `MicOnly` / `FullDuplexAec`) and 3-tier Oboe open fallback (`LowLatency` -> `None` -> `OpenSLES`) | Low-latency jitter-free audio, hardware AEC in duplex mode, zero audio/lock allocations in standby, OEM compatibility (Oppo/OnePlus). |
| **Speaker playback** | Send complete capture batches, maintain packet cadence through quiet passages, and refill a 30 ms Android audio queue over shared Oboe media output. Apply synced Windows volume as a gain on WrenAudio audio. | Bounds latency, keeps the playback clock continuous, and tolerates uneven arrivals while preserving device volume. |
| **Audio quality settings** | Windows and a connected Android phone can select Fast (`Opus5ms`), Balanced (`Opus10ms`, default), or Lossless (`RawPcm5ms`). Windows stores the shared selection and confirms changes on the authenticated control channel after capability discovery. | Gives each mode a clear purpose, applies both controls to the same stream configuration, and keeps older app versions compatible. |
| **Microphone playout** | Drain captured phone frames in bounded batches, catch up due frames on Windows, and accumulate 20 ms before feeding WASAPI after start or underrun. | Keeps brief scheduling delays from creating gaps in the virtual microphone. |
| **Microphone startup** | Acquire Android's active-mode locks and send the authenticated mic bind before opening Oboe. Log the bind and first frame from the Windows route's monotonic clock. | Lets the network route initialize during hardware startup and measures cold starts while retaining lock-free standby. |
| **Audio Pipeline & Codec Hardening** | Bundled static Xiph `libopus` (`opus2` BSD-3-Clause) enabled by default on Windows (`Opus10ms` default: `VOIP`+In-Band FEC+DTX for mic, `Audio`+In-Band FEC for speaker; `Opus5ms` `LowDelay` & `RawPcm5ms` selectable); ring-slot `AdaptiveJitterBuffer` with FEC peek-ahead & DTX timing reset; 80 Hz Butterworth HPF + `nnnoiseless` (RNNoise) + 220 ms hold-time gate on Windows; 8-tap Lanczos `SincResampler` + PI clock-drift controller on Windows & cubic PI drift resampler on Android; MMCSS `"Pro Audio"` + `IAudioClient3` + `AUTOCONVERTPCM` + `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION` + COM event callbacks + qWAVE QoS on Windows; Oboe `Exclusive`/MMAP + `LatencyTuner` + `Usage::Game` + futex event-driven mic + cached `AudioPacketCipher` + WMM `0xB8` (`AC_VO`) + `THREAD_PRIORITY_URGENT_AUDIO` on Android | Cuts Wi-Fi airtime 12–24×, recovers single-packet Wi-Fi loss via real Opus In-Band FEC, eliminates multi-hour crystal clock drift & aliasing, removes 15.6 ms timer burstiness and Kotlin GC/JNI overhead, and lowers idle/active CPU and battery draw while preserving wire protocol v1 security and zero-resource standby. |
| **Windows Diagnostics** | `tracing_subscriber` file logging to `%APPDATA%\WrenAudio\wrenaudio.log` + built-in `Test Speaker (1s)` 440 Hz tone + default output mismatch guidance | Makes `windows_subsystem = "windows"` release builds observable and isolates WASAPI capture issues from network/Android playback. |

---

## Milestones & Task Checklist

### Milestone 1: Foundation, Branding, Repo Isolation & Protocol
- [x] Verify collision-free name (`WrenAudio`) and configure repo-local Git identity/credentials for `rubenssc` (isolated from global Git and `homelander11`)
- [x] Author governance, docs, CI workflows, design tokens (`MASTER.md`), and geometric SVG brand/tray assets
- [x] Generate RFC-verified cross-platform `protocol/test_vectors.json`
- [x] Implement & verify `wrenaudio-protocol` (Rust, 9/9 tests) and Kotlin protocol mirror (9/9 JVM tests)

### Milestone 2: Windows Rust Application (`windows/`)
- [x] Implement `wrenaudio-audio` (WASAPI render/capture/loopback, activity monitor, DSP, codecs, mock backend — 4/4 unit tests)
- [x] Implement `wrenaudio-net` (TCP auth/pairing/control, UDP audio plane, mDNS advertiser, config store — 3/3 unit + loopback tests)
- [x] Implement `wrenaudio-app` (6-state procedural system tray, `egui` console, QR pairing, autostart — 1/1 unit test)
- [x] Fix VB-Cable `CABLE In 16ch` auto-routing hijack, add `%APPDATA%\WrenAudio\wrenaudio.log` diagnostics, add `Test Speaker (1s)` 440 Hz tone, and display resolved routes + default Windows output warning
- [x] Pass `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (17/17), and build release `wrenaudio.exe`

### Milestone 3: Android Kotlin + NDK Application (`android/`)
- [x] Implement C++20 Oboe `1.9.3` + `libopus 1.5.2` JNI engine (`arm64-v8a`, `armeabi-v7a`, `x86_64`) with 3-tier Oboe stream fallback and `__android_log_print` diagnostics
- [x] Implement `StandbyService` foreground service, `AudioRoutingController`, `PcDiscoveryManager`, stores, and Compose Material 3 Dark+Light UI
- [x] Harden Android speaker downlink (`ReplayWindow` per stream, `UDP_BIND` retry, safe `bindSocket`, rate-limited `WrenAudio` logcat diagnostics)
- [x] Pass `.\gradlew.bat testDebugUnitTest assembleDebug` and deploy debug APK to physical device (`CPH2719`)

### Milestone 4: Live Hardware End-to-End Verification & Polish
- [x] Preserve batched WASAPI speaker frames and keep Android device volume independent of Windows. Windows Clippy, 18 tests and release build, and Android's 12 JVM tests and debug build passed.
- [x] Restore speaker batch sending and stable playout after the audio-pipeline update. The user reported improved live playback on CPH2719 in Lossless and Balanced testing.
- [/] Synchronize plain-language audio quality settings across Windows and Android. The controls are installed and protocol vectors plus two-way loopback passed. Physical device synchronization remains to be verified.
- [x] Verify live **PC -> Phone Speaker** with real Windows playback on `CPH2719`. The user confirmed clear playback and stable phone volume.
- [ ] Verify the **Test Speaker (1s)** diagnostic tone on `CPH2719`.
- [x] Verify live **Phone -> PC Microphone** audio using `CABLE Output`. The user confirmed clear speech after the scheduling fix. The late-tick regression and Windows loopback integration tests passed.
- [x] Shorten microphone startup on `CPH2719`. Two Auto retests reached the first UDP audio frame in about 0.20–0.62 s from Windows demand, compared with 1.6–3.6 s in the prior logs.
- [ ] Verify **Full-Duplex / Single-Cable Contention** UX and automatic reconnection across Wi-Fi toggle / standby wake
- [x] Acquire the single-instance mutex before logging starts. Verified that a duplicate launch exits successfully and preserves the running instance and its log.
- [x] Send an activation event to the running Windows console on a normal second launch. The event regression test, all 32 Windows tests, Clippy, and the release build passed. Installed the release and confirmed one responding console with an established phone connection.
- [x] Wake the Windows console for native tray commands even while it is hidden. Verified native Quit menu dispatch to a hidden test window, tray-only startup, and reopening the installed app after closing to the tray. All 33 Windows tests, Clippy, and the release build passed.
- [x] Build the initial Windows and Android consoles and zero-touch audio auto-configuration. Verified with Windows Clippy, 21 Rust tests, a Windows release launch, and Android `testDebugUnitTest assembleDebug`.
- [x] Replace the Windows glass interface with an opaque console and fixed top navigation. Windows Clippy, all 31 tests, and the release build passed.
- [x] Remove the square selection fill from the Windows tabs. Verified the active and keyboard-focus underlines, mouse and keyboard navigation, strict Clippy, and all 33 Windows tests on the rebuilt release.
- [ ] Review the three Windows pages and the Pair phone dialog at normal and minimum window sizes.
- [x] Research mature phone-as-mic/speaker apps and implement cross-platform audio pipeline, DSP, codec, jitter, clock-drift, QoS, and efficiency upgrades (static Xiph `libopus` default on Windows, real Opus In-Band FEC + DTX, `nnnoiseless` RNNoise + 80 Hz HPF + hold-time gate, PI clock-drift adaptive resampling, MMCSS/`IAudioClient3`/high-res timers/COM event callbacks/qWAVE on Windows, Oboe `Exclusive`/MMAP/`LatencyTuner`/futex mic/cached `AudioPacketCipher`/WMM `AC_VO` on Android). Verified with `cargo clippy --workspace --all-targets -- -D warnings` (0 warnings), 30/30 Rust tests, Windows release build, and Android `testDebugUnitTest assembleDebug` (0 Kotlin main warnings, all 3 NDK ABIs).
- [/] Redesign the Android app from scratch as **Quiet Signal** (`design-system/wrenaudio/ANDROID.md`): monochrome tokens with color only for state, signal-orb Home, Computers list with action sheet, grouped Settings, and a segmented Pair screen with PIN boxes. The Liquid Glass bar is unchanged. `testDebugUnitTest assembleDebug` passed with no Kotlin warnings and the APK is installed on CPH2719. The on-device visual review is still pending.
- [x] Remove the rectangular touch ripple from the Android Liquid Glass tabs. Retain the animated glass highlight and a rounded keyboard-focus outline. Verified in both themes on the API 30 emulator, passed all 13 JVM tests, built the debug APK, and installed it on CPH2719.
- [x] Add a responsive Android screenshot showcase to the README. Four real app captures highlight standby, pairing, connected PCs, and audio quality. Verified all local asset links, exact capture pixels inside the device frames, and desktop and mobile layouts.
- [x] Remove the battery percentage from Android Home telemetry and re-export the README screenshots with enough room for the native status bar. Verified connected Home in both themes, all 13 Android JVM tests, the debug APK, and the desktop and mobile gallery layouts. Installed and verified the APK on CPH2719.
- [x] Record the initial local Git baseline on `main`. Windows Clippy, 31 tests, and the release build passed. Android’s 13 tests and the debug build passed. Generated files, including Java heap dumps, are ignored.
- [x] Give WrenAudio agents standing permission to make focused local commits after verification. GitHub publication still requires separate authorization.
- [x] Address existing Rust formatting differences (`cargo fmt --all`) so Windows CI (`cargo fmt --all -- --check`) passes cleanly on push.
- [x] Prepare v0.1.0 GitHub Release packaging: embedded Windows app icon & version metadata (`build.rs`, `wrenaudio.rc`, `wrenaudio.ico`), Inno Setup 6 Windows installer (`packaging/windows/wrenaudio.iss`), Android release APK signing (`android/app/build.gradle.kts` + untracked keystore), local packager (`scripts/build-release.ps1`), tag-driven `.github/workflows/release.yml`, and release docs (`README.md`, `CHANGELOG.md`, `CONTRIBUTING.md`, `docs/RELEASING.md`). Verified with Windows `cargo fmt --check`, strict Clippy, 33/33 Rust tests, Windows release build, Android `testDebugUnitTest assembleRelease`, `apksigner verify`, and local `dist/v0.1.0/` packaging.
- [x] Publish repository to `https://github.com/rubenssc/wrenaudio`, verify both CI workflows green on `main`, configure Android release signing secrets, and publish GitHub Release `v0.1.0` (`WrenAudio-Setup-0.1.0-x64.exe`, `wrenaudio-0.1.0-windows-x64-portable.zip`, `wrenaudio-0.1.0-android.apk`, `SHA256SUMS.txt`).
