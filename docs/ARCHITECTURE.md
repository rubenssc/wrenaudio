# WrenAudio Architecture

## Core Design Principles

1. **Zero-Resource Standby:** Neither Windows nor Android keeps audio engines, codecs, or high-power Wi-Fi locks running while idle.
2. **Wake-on-Demand Automation:** Windows automatically detects application audio activity on the virtual Microphone and Speaker endpoints and signals the phone over an idle encrypted TCP control socket.
3. **Real-time audio.** Windows uses bounded Rust channels with WASAPI. On Android, single-producer, single-consumer rings separate the native Oboe callbacks from networking and decoding. The speaker callback counts shortages without allocating or logging.
4. **Clean Abstraction Boundaries:** Windows audio I/O sits behind an `AudioBackend` trait so a future custom signed WDK SysVAD driver can drop in without altering networking, codecs, or UI.

## Windows Audio & Activity Pipeline (`windows/`)

- **Virtual Mic Path (Phone → Windows):**
  - Windows apps open the virtual cable capture endpoint (e.g., `CABLE-A Output`).
  - The monitor enumerates capture sessions with `IAudioSessionManager2`. Session creation and endpoint changes wake it early. Polling also catches activity changes in existing sessions.
  - When any external app enters `AudioSessionStateActive`, WrenAudio sends `StartMic` to the phone and opens a low-latency WASAPI render stream on `CABLE-A Input`.
  - When all external capture sessions go inactive for the configured grace period (default `2.0 s`), WrenAudio closes the WASAPI render stream and sends `StopMic`.
- **Virtual Speaker Path (Windows → Phone):**
  - Windows apps play to the virtual cable render endpoint (e.g., `CABLE-B Input`).
  - `ActivityMonitor` watches `IAudioSessionManager2`, `IAudioMeterInformation` (peak > `-65 dBFS`), and `IAudioEndpointVolumeCallback`.
  - Active non-silent playback triggers `StartSpeaker` and opens a low-latency WASAPI capture stream on `CABLE-B Output` (or loopback on `CABLE-B Input`).
  - When volume sync is enabled, Windows sends `SetSpeakerVolume` to the phone. The default silence timeout is four seconds.

## Android Power & Smart Audio Profile Lifecycle (`android/`)

### Standby Mode (`Idle`)
- `StandbyService` runs as a low-priority silent Foreground Service (`FOREGROUND_SERVICE_TYPE_MICROPHONE | FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK`), started while the app is foregrounded to satisfy Android 14/15 while-in-use permission rules.
- While idle:
  - Green microphone indicator stays **OFF** (hardware is closed).
  - Native C++ Oboe streams & `libopus` codecs are **not allocated**.
  - **0 WakeLocks** and **0 WifiLocks** are held.
  - One coroutine blocks on encrypted TCP `read()`. Reconnection backs off (`2s → 5s → 15s → 30s → 60s`) and wakes on supported network changes. After losing an authenticated session, a failed connection to its saved address gets one additional retry after 500 ms before discovery. The phone rechecks trust and network availability. Cold starts and extended outages use the regular schedule.

### Active Streaming (`MicOnly` / `SpeakerOnly` / `FullDuplexAec`)
- On `StartMic` or `StartSpeaker`:
  - Acquires `PARTIAL_WAKE_LOCK` and requests `WifiManager.WIFI_MODE_FULL_LOW_LATENCY`. The effect of the Wi-Fi request depends on the device and power state.
  - Initializes only the requested Oboe stream(s) and `libopus` instance(s).
  - **Smart Profile Switching:**
    - `SpeakerOnly`: `AudioManager.MODE_NORMAL`, Oboe `Usage::Media`, stereo 48 kHz.
    - `MicOnly` uses Oboe `InputPreset::Generic` at 48 kHz mono. Windows handles the noise gate and optional RNNoise processing.
    - `FullDuplexAec` uses Oboe `Usage::VoiceCommunication` for output. It requests `InputPreset::VoiceCommunication` for input when both devices enable suppression, otherwise `Generic`. Echo cancellation depends on the device. WrenAudio takes control of communication routing only if the current mode is normal.
  - During transitions between a single stream and duplex, the service pauses native recovery until it has finished routing and switching streams. Oboe error callbacks identify the stream generation so delayed notifications from old streams cannot restart a healthy replacement.
- On `StopMic` / `StopSpeaker` returning both streams to `Idle`:
  - Closes Oboe streams, frees native buffers, resets `AudioManager.MODE_NORMAL`, and immediately releases both `WakeLock` and `WIFI_MODE_FULL_LOW_LATENCY`.

### Speaker playback

The Android service targets 70–115 ms of buffered audio for Opus and 120–150 ms for Lossless. Those totals include the native queue, which targets 30 ms for Opus and 55 ms for Lossless. Keeping the rest in packet form gives reordered packets time to arrive. After 60 ms without new packets, a short clip can start even if the buffer has yet to fill. A missing sequence triggers concealment only as its playback deadline approaches.

The native resampler tracks persistent clock differences with a correction limit of ±0.15%. The output callback tapers the signal on starvation and fades it back in over about 1 ms. Raw PCM also fades back from loss concealment. Packet counts, callback shortages and device xruns are sampled separately. The target describes audio in the application queues. Capture, transmission and device output add latency.
