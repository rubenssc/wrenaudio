# WrenAudio audit, 13 December 2026

The starting point was commit `2707687` on `main`. This review covered the Android and Windows applications, native audio paths, protocol mirrors, persistence, discovery, CI and release packaging.

## Findings and regression coverage

| Area | Observed failure | Correction and check |
| --- | --- | --- |
| Pairing | A participant in the exchange can compute the shared secret and check PIN guesses offline. A valid proof could silently enroll a phone during the pairing window. | Require approval of the corresponding transcript in Windows. Both screens display the same 48-bit code. Manual entry also requires Android confirmation. Protocol vectors and a TCP loopback exercise comparison and trust persistence. |
| Canceling enrollment | A blocked socket read could outlive the Android screen, leaving the PC waiting for approval. A late callback could also replace a newer attempt. | Close the socket when cancellation begins and check the attempt ID before changing UI state. A JVM loopback test checks for EOF within two seconds. Both apps strip control and direction override characters from new peer names. |
| Reconnect | Background retries could run on a cellular network with no Wi-Fi or VPN. A Wi-Fi-only fix would break saved VPN addresses. | Wait for a supported route, prefer the default VPN for saved addresses and retain Wi-Fi discovery. Use [network callback arguments](https://developer.android.com/reference/android/net/ConnectivityManager.NetworkCallback) for default network changes. |
| Speaker playback | An authenticated datagram from an earlier stream could move the current replay window past the new stream's first packet. | Check the expected route before updating replay state. JVM tests deliver an old high sequence, a new sequence zero, modified packets and duplicates. |
| Duplex audio | Speaker bind retries used microphone sequence numbers. The PC could interpret those gaps as audio loss. | Count binds independently, retain counters across restarts and reject reuse of a stream ID for the other role. JVM tests check sequence exhaustion and nonce uniqueness. See [RFC 8439](https://www.rfc-editor.org/rfc/rfc8439#section-4). |
| Trust changes | A connection attempt could retain a removed computer during discovery. | Invalidate the old attempt when the paired list changes. Check the current device ID and key before finishing authentication. |
| Boot and backup | The public launcher accepted a resume action intended for the notification. Backup policy left device transfer implicit on newer Android versions. | Use a private activity alias, an explicit immutable pending intent and a component check. Exclude preferences from cloud backup and device transfer. See [Android component visibility](https://developer.android.com/guide/topics/manifest/activity-alias-element) and [backup rules](https://developer.android.com/identity/data/autobackup). |
| Background microphone | On Android 11–13 a service started from the background could be alive without usable microphone access. | Offer a notification that opens the app to resume standby. See [Android 11 foreground services](https://developer.android.com/about/versions/11/privacy/foreground-services). |
| Audio activity | After a monitor change the old endpoint's demand could start the wrong stream. Disabling volume sync could leave the phone muted. | Clear affected demand, preserve unchanged routes and send neutral gain and mute state when sync turns off. Rust tests cover monitor replacement, failure and test-tone isolation. |
| Multichannel capture | Index-based routing could swap surround channels and mix the low-frequency channel into the left channel. | Compute gains once per stream from the [Windows channel mask](https://learn.microsoft.com/en-us/windows/win32/api/mmreg/ns-mmreg-waveformatextensible), reuse capture scratch space and check individual channel impulses. |
| Android audio bridge | A JNI setter for a Windows-only noise gate did no work. TCP framing also inferred the tag length from a locally encrypted packet. | Remove the redundant JNI call and read the v1 ciphertext length directly with the same upper bound as Windows. |
| Local packaging | If SDK tools were missing, a signing block could be mistaken for a verified signature. | Require [apksigner](https://developer.android.com/tools/apksigner) even when skipping builds. Use the committed dependency lock for Windows tests and builds. |

## Security limits of v1

The comparison works only when someone checks both screens. The protocol still has a short PIN proof, and existing trust records survive the update. A future version should evaluate a reviewed [password-authenticated key exchange](https://www.rfc-editor.org/rfc/rfc9382.html) with online rate limits. Changes to the transcript require coordinated versioning and new cross-platform vectors. In particular, the UDP port and routing token are outside the signed session transcript. Tampering can disrupt delivery even though audio contents are authenticated and encrypted.

Protect the Windows identity file and backups as private key material. Moving the seed into OS-protected storage needs a migration and recovery plan. See [SECURITY.md](../SECURITY.md) for current precautions.

## Dependency review

The review compared Cargo.lock with the public RustSec database and checked the selected trees for both x86-64 Windows targets. This was a local advisory comparison. It did not establish reachability of every dependency advisory.

- Updated `serde_json` from 1.0.154 to 1.0.157, which includes [parser fixes](https://rustsec.org/advisories/RUSTSEC-2026-0650.html). The application's bounded, typed frames reduce exposure. No application-level stack overflow was reproduced.
- Disabled the optional command-line and DASP features of `nnnoiseless`. This removed 22 lockfile entries including [atty](https://rustsec.org/advisories/RUSTSEC-2021-0145.html). The denoiser remains enabled.
- The [curve25519-dalek advisory](https://rustsec.org/advisories/RUSTSEC-2026-0620.html) concerns a nightly-only backend for the locked 4.1.3 release. Keep using stable Rust. The older `quick-xml` 0.30.0 and `glib` entries were absent from both Windows target trees.
- [paste](https://rustsec.org/advisories/RUSTSEC-2024-0436.html) and [ttf-parser](https://rustsec.org/advisories/RUSTSEC-2026-0192.html) remain unmaintained indirect dependencies through AccessKit and the egui font stack. Retest accessibility and rendering when upgrading those libraries.
- The Android wrapper JAR matched the [Gradle 8.13 release checksum](https://gradle.org/release-checksums/). The binary distribution is now pinned too. Gradle verifies that pin on a new download.
- Android uses Bouncy Castle 1.79 for Ed25519 and X25519. The [FrodoEngine advisory](https://github.com/advisories/GHSA-p93r-85wp-75v3) affects another algorithm. A full Maven advisory scan and a provider migration remain open.

## Local validation

- Windows GNU stable passed formatting, strict workspace Clippy and 42 tests. The loopback test passed three times in the final run. It uses a simulated audio backend and exercises unpaired-device rejection, enrollment, authentication, encrypted audio and codec switches.
- Android passed 22 tests in each of the debug and release JVM tasks. Both APKs built. On an isolated Android 11 x86-64 emulator with microphone permission granted, launching the public activity normally and with the resume action left standby stopped. This covers the public entry point only.
- Android lint reported zero errors and 14 warnings, down from 17. Nine concern newer libraries. The others cover target SDK, ChromeOS release ABI coverage, legacy backup configuration, wake-lock timeout and a redundant icon resource qualifier. Backup is disabled with `allowBackup="false"` on older Android. The wake lock still relies on explicit release. A fixed timeout alone could interrupt a long call.
- The locked Windows GNU release build and local packaging passed. The APK (4,390,847 bytes) passed v2 signature verification for API 29+, ZIP alignment and 16 KB segment alignment for all four ARM64 libraries. Both SHA-256 entries matched. The portable ZIP (4,526,276 bytes) matched the compiled binary, README and licenses byte for byte. An absent SDK path caused packaging to fail before creating output. Inno Setup 6 was unavailable, and the MSVC CI build and signing workflow were outside local verification.

## Follow-up on physical hardware

An in-place update from 0.1.0 on Windows and Android 17 preserved the pairing. Repeating manual enrollment with matching verification codes left one entry for the PC on the phone. Tests used VB-CABLE, Windows WASAPI loopback and an isolated Android display. Only audio levels and counters were collected.

- Opening VB-CABLE triggered the phone mic. Windows received a nonzero signal. The initial Lossless run counted 49 dropped frames in 2,000 received, with zero reported missing. These counters include local trimming. Windows now services due playout frames before trimming to the existing 80 ms maximum.
- The first Lossless speaker packet received was sequence 22. The first Balanced packet was sequence 10. When adding the speaker to an active microphone, Windows could also send to the microphone address before the speaker was ready. Windows now waits for a verified speaker bind for each new stream.
- Both orders of entering duplex were exercised. During a speaker-to-duplex switch, Android logged three output opens, including a recovery of the outgoing profile. The app now pauses recovery during intentional route changes and checks which stream reported the error.
- A four-second Windows app outage triggered automatic reauthentication about ten seconds after relaunch. Switching a live mic from Balanced to Fast to Lossless restored audio on each new stream. After the Windows client closed, both the CPU and Wi-Fi locks were released.

### Results after the audio fixes

The first speaker packet was sequence zero in both orders of entering duplex. Starting with the speaker and adding the mic now produced one output open for that transition. The opposite order still triggered an additional device-driven reopen. The Windows microphone test after an app restart counted zero missing and 15 dropped frames at the 1,500-frame checkpoint.

Android still takes time to switch between media and communication routes. In one Lossless test the speaker drop counter increased from 14 to 190 during the switch. It reflects queued audio discarded as well as late packets. The test confirms recovery and continued streaming. It does not establish uninterrupted playback, subjective speech quality or acoustic echo cancellation performance.

The follow-up suite includes a duplex loopback with a codec and UDP port change, a missing initial microphone bind, speaker readiness, bounded audio capture, and Android recovery decisions for all 16 profile transitions.

### Standby and reconnect measurements

- A previously authenticated address now gets one extra attempt after a 500 ms delay if the normal connection fails and the address is still trusted. With the PC app down for four seconds, time from relaunch to authentication changed from 10.14 to 0.59 seconds in standby and from 10.34 to 1.85 seconds during capture. These are individual LAN observations. The microphone resumed without intervention.
- Across four standby samples over 69 seconds and four more over 50 seconds with the console hidden, the TCP session persisted, with no active app audio tracks or CPU and Wi-Fi locks in any sample.
- In a separate duplex check with suppression temporarily off, the mic sent all 1,865 captured frames. The phone received 3,000 speaker packets with zero reported missing and 125 local drops at that checkpoint. Lossless and noise suppression were restored.
- The last duplex run with the installed builds and original settings started the speaker at sequence zero. Of 2,500 packets, zero were reported missing and 133 were dropped locally. The drop count went from 7 to 133 as the phone switched from duplex to speaker only.
- Final local checks passed 47 Rust tests, strict Clippy, formatting, three extra runs of both loopbacks and 24 JVM tests per Android variant. Both installed files matched the local Windows GNU executable and signed Android release APK. Lint reported zero errors and 14 warnings.

## PC to phone playback investigation, 14 December 2026

The previous hardware run verified packet delivery and recovery. It did not count how often the native output callback exhausted its sample queue. The receiver used the jitter estimate for startup, then steered total queued audio towards 35 ms for 5 ms packets or 40 ms for 10 ms packets. It could also declare a packet missing while the native queue still held enough audio to wait for a reordered packet. A short read from the ring switched the output directly to silence.

The regression test models 30 seconds of 10 ms Windows capture batches and nine delivery pauses of 35–60 ms. All packets eventually arrive, sometimes out of order. The JVM runs the Kotlin packet queue and playout decisions with a model of native consumption and clock correction. The baseline at `5c6de8c` used the same schedule and modeled the service loop. With 192-frame output callbacks and matched clocks, the original 5 ms path ran dry seven times for 5,503 stereo frames (114.6 ms). The 10 ms path ran dry six times for 5,465 frames (113.9 ms) despite zero declared packet losses. Steady delivery had no such gaps.

For field diagnosis, compare the speaker log's missing and dropped packets with callback starvation and device xruns. A late packet, an empty application ring, and a missed hardware deadline are different failures. The [Android low latency audio guide](https://developer.android.com/games/sdk/oboe/low-latency-audio) describes callback constraints and xrun measurements. [AudioRelay's FAQ](https://audiorelay.net/docs/help/faq) describes output and buffering options. These sources do not establish the exact settings or internal algorithm used on a particular phone.

An initial 70 ms target passed the nine-pause test but still ran dry on the physical phone. During a quiet stereo Lossless test with the virtual display running and periodic Android diagnostics, the callback was short 56,179 stereo frames in 27 incidents by packet 8,000. With the display closed and polling removed, it was short 5,592 frames in five incidents by packet 7,500. The latter run showed 10 local drops, zero declared missing packets and zero device xruns. These separate wireless runs do not isolate the overhead of either diagnostic tool.

The next revision retained the Opus target and increased Lossless headroom. The tests use all three presets, 192, 240 and 256 frame callbacks, and sender clock differences of 0 and ±150 ppm. Lossless also passed simulated 90–110 ms delays with a 256-frame callback, with mean queue depth of 125.5–128 ms and no starvation, concealment or drops. The native C++ test separately exercises the actual output ramp, gain, mute, raw PCM concealment and clock controller. Build `android/app/src/test/cpp/speaker_playback_test.cpp` as a standalone C++20 executable with assertions enabled.

Installing additional virtual devices exposed an independent Windows issue. Automatic routing selected an unrelated virtual speaker for microphone rendering and used the cable for speaker capture, bypassing the Windows default output. The word “virtual” alone no longer identifies a cable. Regression tests cover explicit endpoint choices, a second cable and mixed device lists.

### Final wireless playback check

The release builds were installed in place and verified against local SHA-256 hashes. The Android app ran on a temporary virtual display for setup. The display closed before the quiet 40-second stereo signal started. Windows captured its default HDMI output at 48 kHz and the phone used 256-frame output bursts.

At packet 8,000, 39.96 seconds after the first packet, the Lossless receiver reported zero missing or dropped packets, zero callback shortages and zero hardware xruns. It had 132 ms of queued audio. Peak gaps were 89 ms between receives and 42 ms between playout ticks. The receive measurement includes sender, network and receiver scheduling delays.

At stop, all 8,038 packets were accounted for. The final counter showed one continuous 3.395-second empty interval. This is consistent with the source ending, the queue draining and the four-second auto-stop timer expiring. The counter also measures idle silence, so use checkpoints during active playback. A second final-build run was skipped when phone media resumed. This was a single signal test, without a listening comparison or an acoustic latency measurement.

## Remaining device checks

1. Test the QR scanner and a saved address over a private VPN. Remove the computer during discovery and confirm that it stays disconnected.
2. Switch between microphone, speaker and duplex while changing quality, toggling mute and reconnecting headphones. Check the first spoken words after silence and the orientation of rear-channel test signals.
3. Disconnect Wi-Fi during playback, restore it, then close the Windows audio client. Verify that the microphone indicator and both power locks clear when idle. Repeat after reboot and a screen-off interval.
4. Measure end-to-end latency, idle power and audio dropouts on the same hardware before claiming a performance improvement.
