# WrenAudio Architecture

## Core Design Principles

1. **Zero-Resource Standby:** Neither Windows nor Android keeps audio engines, codecs, or high-power Wi-Fi locks running while idle.
2. **Wake-on-Demand Automation:** Windows automatically detects application audio activity on the virtual Microphone and Speaker endpoints and signals the phone over an idle encrypted TCP control socket.
3. **Real-Time Glitch-Free Audio:** Bounded Rust channels (`crossbeam-channel`), C++20 wait-free SPSC ring buffers in the Android NDK, event-driven WASAPI (`IAudioClient3`), and Google Oboe/AAudio prevent GC pauses and mutex stalls on audio callbacks.
4. **Clean Abstraction Boundaries:** Windows audio I/O sits behind an `AudioBackend` trait so a future custom signed WDK SysVAD driver can drop in without altering networking, codecs, or UI.

## Windows Audio & Activity Pipeline (`windows/`)

- **Virtual Mic Path (Phone → Windows):**
  - Windows apps open the virtual cable capture endpoint (e.g., `CABLE-A Output`).
  - `ActivityMonitor` watches `IAudioSessionManager2` (`IAudioSessionNotification` + `IAudioSessionEvents`) on that capture endpoint.
  - When any external app enters `AudioSessionStateActive`, WrenAudio sends `StartMic` to the phone and opens a low-latency WASAPI render stream on `CABLE-A Input`.
  - When all external capture sessions go inactive for the configured grace period (default `2.0 s`), WrenAudio closes the WASAPI render stream and sends `StopMic`.
- **Virtual Speaker Path (Windows → Phone):**
  - Windows apps play to the virtual cable render endpoint (e.g., `CABLE-B Input`).
  - `ActivityMonitor` watches `IAudioSessionManager2`, `IAudioMeterInformation` (peak > `-65 dBFS`), and `IAudioEndpointVolumeCallback`.
  - Active non-silent playback triggers `StartSpeaker` and opens a low-latency WASAPI capture stream on `CABLE-B Output` (or loopback on `CABLE-B Input`).
  - Volume/mute changes on Windows immediately propagate `SetSpeakerVolume` to the phone; `4.0 s` of silence triggers `StopSpeaker`.

## Android Power & Smart Audio Profile Lifecycle (`android/`)

### Standby Mode (`Idle`)
- `StandbyService` runs as a low-priority silent Foreground Service (`FOREGROUND_SERVICE_TYPE_MICROPHONE | FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK`), started while the app is foregrounded to satisfy Android 14/15 while-in-use permission rules.
- While idle:
  - Green microphone indicator stays **OFF** (hardware is closed).
  - Native C++ Oboe streams & `libopus` codecs are **not allocated**.
  - **0 WakeLocks** and **0 WifiLocks** are held.
  - One coroutine blocks on encrypted TCP `read()`; when the PC is offline, reconnection backs off (`2s → 5s → 15s → 30s → 60s`) and wakes immediately on `ConnectivityManager.NetworkCallback` Wi-Fi changes.

### Active Streaming (`MicOnly` / `SpeakerOnly` / `FullDuplexAec`)
- On `StartMic` or `StartSpeaker`:
  - Acquires `PARTIAL_WAKE_LOCK` + `WifiManager.WIFI_MODE_FULL_LOW_LATENCY` (cutting Wi-Fi power-save latency spikes from ~100 ms down to ~2 ms).
  - Initializes only the requested Oboe stream(s) and `libopus` instance(s).
  - **Smart Profile Switching:**
    - `SpeakerOnly`: `AudioManager.MODE_NORMAL`, Oboe `Usage::Media`, stereo 48 kHz.
    - `MicOnly`: Oboe `InputPreset::VoiceCommunication` (if noise suppression enabled) or `InputPreset::Unprocessed`, mono 48 kHz.
    - `FullDuplexAec`: `AudioManager.MODE_IN_COMMUNICATION`, Oboe `Usage::VoiceCommunication` + `InputPreset::VoiceCommunication` to engage Android HAL hardware Acoustic Echo Cancellation (AEC) and automatic headset/speakerphone routing.
- On `StopMic` / `StopSpeaker` returning both streams to `Idle`:
  - Closes Oboe streams, frees native buffers, resets `AudioManager.MODE_NORMAL`, and immediately releases both `WakeLock` and `WIFI_MODE_FULL_LOW_LATENCY`.
