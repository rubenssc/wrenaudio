use crate::{
    backend::{receive_frame, try_enqueue},
    dsp::float_to_i16,
    ActivityMonitorConfig, ActivityMonitorHandle, AudioBackend, AudioEndpointInfo, AudioError,
    EndpointFlow, MicSink, SincResampler, SpeakerSource, StreamActivityEvent,
};
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError, Sender};
use std::{
    collections::VecDeque,
    slice,
    time::{Duration, Instant},
};
use windows::{
    core::{w, Interface, PCWSTR, PWSTR},
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0, WAIT_TIMEOUT},
        Media::Audio::{
            eCapture, eConsole, eRender, AudioSessionStateActive, EDataFlow, ERole,
            Endpoints::{
                IAudioEndpointVolume, IAudioEndpointVolumeCallback,
                IAudioEndpointVolumeCallback_Impl, IAudioMeterInformation,
            },
            IAudioCaptureClient, IAudioClient, IAudioClient3, IAudioRenderClient,
            IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2,
            IAudioSessionNotification, IAudioSessionNotification_Impl, IMMDevice,
            IMMDeviceEnumerator, IMMEndpoint, IMMNotificationClient, IMMNotificationClient_Impl,
            MMDeviceEnumerator, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            AUDCLNT_STREAMFLAGS_LOOPBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            AUDIO_VOLUME_NOTIFICATION_DATA, DEVICE_STATE, DEVICE_STATE_ACTIVE, WAVEFORMATEX,
        },
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize,
                StructuredStorage::PropVariantToStringAlloc, CLSCTX_ALL, COINIT_MULTITHREADED,
                STGM_READ,
            },
            Threading::{
                AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW,
                CreateWaitableTimerExW, SetWaitableTimerEx, WaitForSingleObject,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS,
            },
        },
        UI::Shell::PropertiesSystem::PROPERTYKEY,
    },
};

#[derive(Default)]
pub struct WasapiBackend;

struct Apartment;
impl Apartment {
    fn enter() -> Result<Self, AudioError> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok() }
            .map_err(|e| AudioError::Com(e.to_string()))?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct ComMemory<T>(*mut T);
impl<T> Drop for ComMemory<T> {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}

struct Event(HANDLE);
impl Event {
    fn new() -> Result<Self, AudioError> {
        Ok(Self(unsafe { CreateEventW(None, false, false, None)? }))
    }

    fn ready(&self) -> Result<bool, AudioError> {
        match unsafe { WaitForSingleObject(self.0, 25) } {
            WAIT_OBJECT_0 => Ok(true),
            WAIT_TIMEOUT => Ok(false),
            _ => Err(AudioError::Wasapi("audio event wait failed".into())),
        }
    }
}
impl Drop for Event {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

struct Mmcss(HANDLE);
impl Mmcss {
    fn enter() -> Option<Self> {
        let mut task_index = 0;
        match unsafe { AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut task_index) } {
            Ok(handle) => Some(Self(handle)),
            Err(error) => {
                tracing::debug!(%error, "MMCSS Pro Audio unavailable");
                None
            }
        }
    }
}
impl Drop for Mmcss {
    fn drop(&mut self) {
        let _ = unsafe { AvRevertMmThreadCharacteristics(self.0) };
    }
}

/// A periodic high-resolution timer owned and waited by one worker thread.
pub struct HighResTimer(Event);
impl HighResTimer {
    pub fn new(period_ms: i32) -> Result<Self, AudioError> {
        if period_ms <= 0 {
            return Err(AudioError::InvalidFormat("nonpositive timer period".into()));
        }
        let timer = Event(unsafe {
            CreateWaitableTimerExW(
                None,
                None,
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )?
        });
        let due = -10_000 * i64::from(period_ms);
        unsafe { SetWaitableTimerEx(timer.0, &due, period_ms, None, None, None, 0)? };
        Ok(Self(timer))
    }

    pub fn wait(&self) -> bool {
        unsafe { WaitForSingleObject(self.0 .0, 25) != WAIT_FAILED }
    }
}

struct RunningClient(IAudioClient);
impl Drop for RunningClient {
    fn drop(&mut self) {
        let _ = unsafe { self.0.Stop() };
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator, AudioError> {
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

fn device(enumerator: &IMMDeviceEnumerator, id: &str) -> Result<IMMDevice, AudioError> {
    if id.is_empty() || id.contains('\0') {
        return Err(AudioError::DeviceNotFound(id.into()));
    }
    let wide: Vec<_> = id.encode_utf16().chain([0]).collect();
    unsafe { enumerator.GetDevice(PCWSTR(wide.as_ptr())) }
        .map_err(|_| AudioError::DeviceNotFound(id.into()))
}

fn flow(device: &IMMDevice) -> Result<EndpointFlow, AudioError> {
    let endpoint: IMMEndpoint = device.cast()?;
    let flow = unsafe { endpoint.GetDataFlow()? };
    if flow == eRender {
        Ok(EndpointFlow::Render)
    } else if flow == eCapture {
        Ok(EndpointFlow::Capture)
    } else {
        Err(AudioError::InvalidFormat("unknown endpoint flow".into()))
    }
}

fn read_wide(value: PWSTR) -> Result<String, AudioError> {
    let memory = ComMemory(value.0);
    unsafe { PWSTR(memory.0).to_string() }.map_err(|e| AudioError::Wasapi(e.to_string()))
}

#[derive(Clone, Copy)]
enum SampleKind {
    Float32,
    Pcm16,
    Pcm24,
    Pcm32,
}

#[derive(Clone, Copy)]
struct Format {
    rate: u32,
    channels: u16,
    block: usize,
    kind: SampleKind,
    channel_mask: u32,
}

const SPEAKER_FRONT_LEFT: u32 = 0x0000_0001;
const SPEAKER_FRONT_RIGHT: u32 = 0x0000_0002;
const SPEAKER_FRONT_CENTER: u32 = 0x0000_0004;
const SPEAKER_LOW_FREQUENCY: u32 = 0x0000_0008;
const SPEAKER_BACK_LEFT: u32 = 0x0000_0010;
const SPEAKER_BACK_RIGHT: u32 = 0x0000_0020;
const SPEAKER_FRONT_LEFT_OF_CENTER: u32 = 0x0000_0040;
const SPEAKER_FRONT_RIGHT_OF_CENTER: u32 = 0x0000_0080;
const SPEAKER_BACK_CENTER: u32 = 0x0000_0100;
const SPEAKER_SIDE_LEFT: u32 = 0x0000_0200;
const SPEAKER_SIDE_RIGHT: u32 = 0x0000_0400;
const SPEAKER_TOP_CENTER: u32 = 0x0000_0800;
const SPEAKER_TOP_FRONT_LEFT: u32 = 0x0000_1000;
const SPEAKER_TOP_FRONT_CENTER: u32 = 0x0000_2000;
const SPEAKER_TOP_FRONT_RIGHT: u32 = 0x0000_4000;
const SPEAKER_TOP_BACK_LEFT: u32 = 0x0000_8000;
const SPEAKER_TOP_BACK_CENTER: u32 = 0x0001_0000;
const SPEAKER_TOP_BACK_RIGHT: u32 = 0x0002_0000;

struct StereoDownmix {
    gains: Vec<(f32, f32)>,
}

impl StereoDownmix {
    fn new(channels: u16, channel_mask: u32) -> Self {
        let count = usize::from(channels);
        let w = std::f32::consts::FRAC_1_SQRT_2;
        if count == 0 {
            return Self { gains: Vec::new() };
        }
        if count == 1 {
            return Self {
                gains: vec![(1.0, 1.0)],
            };
        }
        if count == 2
            && (channel_mask == 0 || channel_mask == (SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT))
        {
            return Self {
                gains: vec![(1.0, 0.0), (0.0, 1.0)],
            };
        }
        let effective_mask = if channel_mask != 0 {
            channel_mask
        } else {
            match count {
                4 => {
                    SPEAKER_FRONT_LEFT
                        | SPEAKER_FRONT_RIGHT
                        | SPEAKER_BACK_LEFT
                        | SPEAKER_BACK_RIGHT
                }
                6 => {
                    SPEAKER_FRONT_LEFT
                        | SPEAKER_FRONT_RIGHT
                        | SPEAKER_FRONT_CENTER
                        | SPEAKER_LOW_FREQUENCY
                        | SPEAKER_BACK_LEFT
                        | SPEAKER_BACK_RIGHT
                }
                8 => {
                    SPEAKER_FRONT_LEFT
                        | SPEAKER_FRONT_RIGHT
                        | SPEAKER_FRONT_CENTER
                        | SPEAKER_LOW_FREQUENCY
                        | SPEAKER_BACK_LEFT
                        | SPEAKER_BACK_RIGHT
                        | SPEAKER_SIDE_LEFT
                        | SPEAKER_SIDE_RIGHT
                }
                _ => 0,
            }
        };
        let mut gains = Vec::with_capacity(count);
        if effective_mask != 0 {
            let mut mask = effective_mask & 0x0003_FFFF;
            while mask != 0 && gains.len() < count {
                let bit = mask.isolate_lowest_one();
                mask &= mask - 1;
                let pair = match bit {
                    SPEAKER_FRONT_LEFT => (1.0, 0.0),
                    SPEAKER_FRONT_RIGHT => (0.0, 1.0),
                    SPEAKER_LOW_FREQUENCY => (0.0, 0.0),
                    SPEAKER_FRONT_CENTER
                    | SPEAKER_BACK_CENTER
                    | SPEAKER_TOP_CENTER
                    | SPEAKER_TOP_FRONT_CENTER
                    | SPEAKER_TOP_BACK_CENTER => (w, w),
                    SPEAKER_BACK_LEFT
                    | SPEAKER_FRONT_LEFT_OF_CENTER
                    | SPEAKER_SIDE_LEFT
                    | SPEAKER_TOP_FRONT_LEFT
                    | SPEAKER_TOP_BACK_LEFT => (w, 0.0),
                    SPEAKER_BACK_RIGHT
                    | SPEAKER_FRONT_RIGHT_OF_CENTER
                    | SPEAKER_SIDE_RIGHT
                    | SPEAKER_TOP_FRONT_RIGHT
                    | SPEAKER_TOP_BACK_RIGHT => (0.0, w),
                    _ => (0.0, 0.0),
                };
                gains.push(pair);
            }
        }
        // Sensible fallback for unspecified or extra channels beyond the mask.
        while gains.len() < count {
            let idx = gains.len();
            let pair = match idx {
                0 => (1.0, 0.0),
                1 => (0.0, 1.0),
                2 if count == 3 => (w, w),
                _ if idx % 2 == 0 => (w, 0.0),
                _ => (0.0, w),
            };
            gains.push(pair);
        }
        Self { gains }
    }

    #[inline]
    fn mix_frame(&self, format: Format, frame: &[u8]) -> [f32; 2] {
        let (mut left, mut right) = (0.0_f32, 0.0_f32);
        for (ch, &(gl, gr)) in self.gains.iter().enumerate() {
            if gl == 0.0 && gr == 0.0 {
                continue;
            }
            let sample = format.read(frame, ch);
            left += sample * gl;
            right += sample * gr;
        }
        if self.gains.len() > 2 {
            left = left.clamp(-1.0, 1.0);
            right = right.clamp(-1.0, 1.0);
        }
        [left, right]
    }
}

impl Format {
    fn parse(raw: &ComMemory<WAVEFORMATEX>) -> Result<Self, AudioError> {
        let fmt = unsafe { raw.0.read_unaligned() };
        let mut tag = fmt.wFormatTag;
        let mut channel_mask = 0u32;
        if tag == 0xfffe && fmt.cbSize >= 22 {
            // WAVEFORMATEXTENSIBLE: dwChannelMask at byte 20, SubFormat at byte 24.
            let ext = unsafe { slice::from_raw_parts(raw.0.cast::<u8>().add(20), 20) };
            channel_mask = u32::from_le_bytes(ext[0..4].try_into().unwrap());
            let tail = &ext[4..20];
            if tail[2..] == [0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xaa, 0, 0x38, 0x9b, 0x71] {
                tag = u16::from_le_bytes([tail[0], tail[1]]);
            }
        }
        let bits = fmt.wBitsPerSample;
        let kind = match (tag, bits) {
            (3, 32) => SampleKind::Float32,
            (1, 16) => SampleKind::Pcm16,
            (1, 24) => SampleKind::Pcm24,
            (1, 32) => SampleKind::Pcm32,
            _ => {
                return Err(AudioError::InvalidFormat(format!(
                    "WASAPI tag {tag}, {bits} bits"
                )))
            }
        };
        let channels = fmt.nChannels;
        let rate = fmt.nSamplesPerSec;
        let block = usize::from(fmt.nBlockAlign);
        if channels == 0 || rate == 0 || block != usize::from(channels) * usize::from(bits / 8) {
            return Err(AudioError::InvalidFormat(
                "invalid WASAPI channel/stride/rate".into(),
            ));
        }
        Ok(Self {
            rate,
            channels,
            block,
            kind,
            channel_mask,
        })
    }

    fn read(self, frame: &[u8], ch: usize) -> f32 {
        let bytes = self.block / usize::from(self.channels);
        let src = &frame[ch * bytes..][..bytes];
        match self.kind {
            SampleKind::Float32 => f32::from_le_bytes(src.try_into().unwrap()),
            SampleKind::Pcm16 => f32::from(i16::from_le_bytes(src.try_into().unwrap())) / 32768.0,
            SampleKind::Pcm24 => {
                i32::from_le_bytes([0, src[0], src[1], src[2]]) as f32 / 2147483648.0
            }
            SampleKind::Pcm32 => i32::from_le_bytes(src.try_into().unwrap()) as f32 / 2147483648.0,
        }
    }

    fn write(self, frame: &mut [u8], v: f32) {
        let width = self.block / usize::from(self.channels);
        for slot in frame.chunks_exact_mut(width) {
            match self.kind {
                SampleKind::Float32 => slot.copy_from_slice(&v.to_le_bytes()),
                SampleKind::Pcm16 => slot.copy_from_slice(&float_to_i16(v).to_le_bytes()),
                SampleKind::Pcm24 | SampleKind::Pcm32 => {
                    let v = (f64::from(v) * 2147483648.0) as i32;
                    slot.copy_from_slice(&v.to_le_bytes()[4 - width..]);
                }
            }
        }
    }
}

fn initialize_client3(
    device: &IMMDevice,
    event: &Event,
) -> Result<(IAudioClient, Format), AudioError> {
    let client: IAudioClient3 = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let mix = ComMemory(unsafe { client.GetMixFormat()? });
    let format = Format::parse(&mix)?;
    let (mut default, mut fundamental, mut min, mut max) = (0, 0, 0, 0);
    unsafe {
        client.GetSharedModeEnginePeriod(
            mix.0,
            &mut default,
            &mut fundamental,
            &mut min,
            &mut max,
        )?;
        client.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, min, mix.0, None)?;
        client.SetEventHandle(event.0)?;
    }
    Ok((client.cast()?, format))
}

fn initialize(
    device: &IMMDevice,
    event: Option<&Event>,
    loopback: bool,
    render: bool,
) -> Result<(IAudioClient, Format), AudioError> {
    if let (true, Some(event)) = (render, event) {
        match initialize_client3(device, event) {
            Ok(client) => return Ok(client),
            Err(error) => tracing::debug!(%error, "minimum WASAPI engine period unavailable"),
        }
    }
    // Timer-driven loopback also works on drivers without event-driven loopback support.
    let (flags, buffer_duration) = if loopback {
        (AUDCLNT_STREAMFLAGS_LOOPBACK, 200_000)
    } else {
        (AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0)
    };
    let initialize = |client: &IAudioClient, flags, format| -> Result<(), AudioError> {
        unsafe {
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                buffer_duration,
                0,
                format,
                None,
            )?;
            if let Some(event) = event {
                client.SetEventHandle(event.0)?;
            }
        }
        Ok(())
    };
    let channels = if render { 1 } else { 2 };
    let requested = WAVEFORMATEX {
        wFormatTag: 3,
        nChannels: channels,
        nSamplesPerSec: 48_000,
        nAvgBytesPerSec: 48_000 * u32::from(channels) * 4,
        nBlockAlign: channels * 4,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
    match initialize(
        &client,
        flags | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
        &requested,
    ) {
        Ok(()) => {
            return Ok((
                client,
                Format {
                    rate: 48_000,
                    channels,
                    block: usize::from(channels) * 4,
                    kind: SampleKind::Float32,
                    channel_mask: 0,
                },
            ))
        }
        Err(error) => tracing::debug!(%error, "WASAPI format conversion unavailable"),
    }
    // Initialize (or setting its event) can leave the first client unusable.
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None)? };
    let mix = ComMemory(unsafe { client.GetMixFormat()? });
    let format = Format::parse(&mix)?;
    initialize(&client, flags, mix.0)?;
    Ok((client, format))
}

fn render(
    id: &str,
    input: Receiver<Vec<i16>>,
    stop: Receiver<()>,
    ready: &Sender<Result<(), AudioError>>,
) -> Result<(), AudioError> {
    let _apartment = Apartment::enter()?;
    let _mmcss = Mmcss::enter();
    let dev = device(&enumerator()?, id)?;
    if flow(&dev)? != EndpointFlow::Render {
        return Err(AudioError::DeviceNotFound(id.into()));
    }
    let event = Event::new()?;
    let (client, format) = initialize(&dev, Some(&event), false, true)?;
    let service: IAudioRenderClient = unsafe { client.GetService()? };
    let capacity = unsafe { client.GetBufferSize()? };
    let mut resampler = SincResampler::new(48_000, format.rate, 1)?;
    let mut pending = VecDeque::new();
    let prebuffer = (format.rate / 75) as usize;
    let retained = ((format.rate / 15) as usize).max(capacity as usize + prebuffer);
    let rate = f64::from(format.rate);
    let target_samples = rate * 0.015;
    let mut smoothed = target_samples;
    let mut integral = 0.0_f64;
    let mut primed = false;
    unsafe {
        service.GetBuffer(capacity)?;
        service.ReleaseBuffer(capacity, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
        client.Start()?;
    }
    let client = RunningClient(client);
    tracing::info!(
        endpoint = id,
        rate = format.rate,
        channels = format.channels,
        capacity,
        "WASAPI microphone render started"
    );
    ready.send(Ok(())).map_err(|_| AudioError::ChannelClosed)?;
    while stop.try_recv().is_err() {
        if !event.ready()? {
            continue;
        }
        for frame in input.try_iter().take(16) {
            let samples: Vec<_> = frame.iter().map(|&v| f32::from(v) / 32768.0).collect();
            pending.extend(resampler.process_f32(&samples)?);
        }
        if pending.len() > retained {
            pending.drain(..pending.len() - retained);
        }
        let count = capacity.saturating_sub(unsafe { client.0.GetCurrentPadding()? });
        if count == 0 {
            continue;
        }
        let ptr = unsafe { service.GetBuffer(count)? };
        let available = if primed || pending.len() >= prebuffer.max(count as usize) {
            pending.len().min(count as usize)
        } else {
            0
        };
        if primed && available == count as usize {
            let dt = f64::from(count) / rate;
            smoothed +=
                (1.0 - (-dt / 0.25).exp()) * ((pending.len() - available) as f64 - smoothed);
            let error = (smoothed - target_samples) / rate;
            integral = (integral + 0.20 * error * dt).clamp(-0.005, 0.005);
            let limit = if error.abs() > 0.020 { 0.015 } else { 0.005 };
            resampler.set_drift_ratio(1.0 + (0.55 * error + integral).clamp(-limit, limit));
        } else {
            smoothed = target_samples;
        }
        primed = available == count as usize;
        let flags = if available == 0 {
            AUDCLNT_BUFFERFLAGS_SILENT.0 as u32
        } else {
            let buffer = unsafe { slice::from_raw_parts_mut(ptr, count as usize * format.block) };
            let (audio, silence) = buffer.split_at_mut(available * format.block);
            let fade = if available < count as usize {
                available.min((format.rate / 500).max(1) as usize)
            } else {
                0
            };
            for (index, (frame, mut sample)) in audio
                .chunks_exact_mut(format.block)
                .zip(pending.drain(..available))
                .enumerate()
            {
                let remaining = available - index - 1;
                if remaining < fade {
                    sample *= remaining as f32 / fade as f32;
                }
                format.write(frame, sample);
            }
            silence.fill(0);
            0
        };
        unsafe { service.ReleaseBuffer(count, flags)? };
    }
    Ok(())
}

fn capture(
    id: &str,
    output: Sender<Vec<i16>>,
    stop: Receiver<()>,
    ready: &Sender<Result<(), AudioError>>,
) -> Result<(), AudioError> {
    let _apartment = Apartment::enter()?;
    let _mmcss = Mmcss::enter();
    let dev = device(&enumerator()?, id)?;
    let loopback = flow(&dev)? == EndpointFlow::Render;
    let event = (!loopback).then(Event::new).transpose()?;
    let (client, format) = initialize(&dev, event.as_ref(), loopback, false)?;
    tracing::info!(
        endpoint = id,
        loopback,
        rate = format.rate,
        channels = format.channels,
        "WASAPI capture started"
    );
    let service: IAudioCaptureClient = unsafe { client.GetService()? };
    let mut resampler = (format.rate != 48_000)
        .then(|| SincResampler::new(format.rate, 48_000, 2))
        .transpose()?;
    let downmix = StereoDownmix::new(format.channels, format.channel_mask);
    let mut samples = Vec::new();
    let mut pending = VecDeque::new();
    let mut timer = loopback.then(|| HighResTimer::new(4).ok()).flatten();
    unsafe { client.Start()? };
    let _client = RunningClient(client);
    ready.send(Ok(())).map_err(|_| AudioError::ChannelClosed)?;
    while stop.try_recv().is_err() {
        if let Some(event) = &event {
            if !event.ready()? {
                continue;
            }
        } else {
            if timer.as_ref().is_some_and(|timer| !timer.wait()) {
                timer = None;
            }
            if timer.is_none()
                && !matches!(
                    stop.recv_timeout(Duration::from_millis(4)),
                    Err(RecvTimeoutError::Timeout)
                )
            {
                return Ok(());
            }
        }
        while unsafe { service.GetNextPacketSize()? } != 0 {
            let mut ptr = std::ptr::null_mut();
            let (mut count, mut flags) = (0, 0);
            unsafe { service.GetBuffer(&mut ptr, &mut count, &mut flags, None, None)? };
            samples.clear();
            let stereo_len = count as usize * 2;
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || ptr.is_null() {
                samples.resize(stereo_len, 0.0);
            } else {
                samples.reserve(stereo_len);
                let raw = unsafe { slice::from_raw_parts(ptr, count as usize * format.block) };
                for frame in raw.chunks_exact(format.block) {
                    samples.extend_from_slice(&downmix.mix_frame(format, frame));
                }
            }
            unsafe { service.ReleaseBuffer(count)? };
            if let Some(resampler) = &mut resampler {
                let resampled = resampler.process_f32(&samples)?;
                pending.extend(resampled.into_iter().map(float_to_i16));
            } else {
                pending.extend(samples.iter().copied().map(float_to_i16));
            }
            while pending.len() >= 480 {
                let frame = pending.drain(..480).collect();
                if matches!(
                    output.try_send(frame),
                    Err(crossbeam_channel::TrySendError::Disconnected(_))
                ) {
                    return Ok(());
                }
            }
        }
    }
    Ok(())
}

struct WasapiMic {
    tx: Sender<Vec<i16>>,
    _worker: ActivityMonitorHandle,
}
impl MicSink for WasapiMic {
    fn push_frame(&mut self, pcm: &[i16]) -> Result<(), AudioError> {
        try_enqueue(&self.tx, pcm.to_vec())
    }
}

struct WasapiSpeaker {
    rx: Receiver<Vec<i16>>,
    _worker: ActivityMonitorHandle,
}
impl SpeakerSource for WasapiSpeaker {
    fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Vec<i16>>, AudioError> {
        receive_frame(&self.rx, timeout)
    }
}

fn launch(
    name: &str,
    worker: impl FnOnce(Receiver<()>, &Sender<Result<(), AudioError>>) -> Result<(), AudioError>
        + Send
        + 'static,
) -> Result<ActivityMonitorHandle, AudioError> {
    let (tx, rx) = bounded(1);
    let handle = ActivityMonitorHandle::spawn(name, move |stop| {
        if let Err(error) = worker(stop, &tx) {
            tracing::warn!(%error, "WASAPI worker stopped");
            let _ = tx.try_send(Err(error));
        }
    })?;
    rx.recv().map_err(|_| AudioError::ChannelClosed)??;
    Ok(handle)
}

fn any_active(manager: &IAudioSessionManager2) -> Result<bool, AudioError> {
    let sessions = unsafe { manager.GetSessionEnumerator()? };
    for i in 0..unsafe { sessions.GetCount()? } {
        let Ok(session) = (unsafe { sessions.GetSession(i) }) else {
            continue;
        };
        let Ok(state) = (unsafe { session.GetState() }) else {
            continue;
        };
        if state != AudioSessionStateActive {
            continue;
        }
        if let Ok(details) = session.cast::<IAudioSessionControl2>() {
            if unsafe { details.GetProcessId() }.is_ok_and(|pid| pid != std::process::id()) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[windows::core::implement(IMMNotificationClient)]
struct EndpointNotifications {
    sender: Sender<()>,
}

impl EndpointNotifications_Impl {
    fn wake(&self) {
        let _ = self.sender.try_send(());
    }
}

#[allow(non_snake_case)]
impl IMMNotificationClient_Impl for EndpointNotifications_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows::core::Result<()> {
        self.wake();
        Ok(())
    }
    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows::core::Result<()> {
        self.wake();
        Ok(())
    }
    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows::core::Result<()> {
        self.wake();
        Ok(())
    }
    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        _: ERole,
        _: &PCWSTR,
    ) -> windows::core::Result<()> {
        self.wake();
        Ok(())
    }
    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> windows::core::Result<()> {
        if *key == PKEY_Device_FriendlyName {
            self.wake();
        }
        Ok(())
    }
}

#[windows::core::implement(IAudioEndpointVolumeCallback)]
struct VolumeNotifications {
    sender: Sender<()>,
}

#[allow(non_snake_case)]
impl IAudioEndpointVolumeCallback_Impl for VolumeNotifications_Impl {
    fn OnNotify(&self, _: *mut AUDIO_VOLUME_NOTIFICATION_DATA) -> windows::core::Result<()> {
        let _ = self.sender.try_send(());
        Ok(())
    }
}

#[windows::core::implement(IAudioSessionNotification)]
struct SessionNotifications {
    sender: Sender<()>,
}

#[allow(non_snake_case)]
impl IAudioSessionNotification_Impl for SessionNotifications_Impl {
    fn OnSessionCreated(&self, _: Option<&IAudioSessionControl>) -> windows::core::Result<()> {
        let _ = self.sender.try_send(());
        Ok(())
    }
}

struct Registration<F: FnMut()>(F);
impl<F: FnMut()> Drop for Registration<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

fn session_notifications(
    manager: &IAudioSessionManager2,
    sender: Sender<()>,
) -> Option<Registration<impl FnMut() + '_>> {
    let callback: IAudioSessionNotification = SessionNotifications { sender }.into();
    unsafe { manager.RegisterSessionNotification(&callback) }.ok()?;
    Some(Registration(move || {
        let _ = unsafe { manager.UnregisterSessionNotification(&callback) };
    }))
}

fn monitor_loop(
    cfg: ActivityMonitorConfig,
    events: Sender<StreamActivityEvent>,
    stop: Receiver<()>,
    ready: &Sender<Result<(), AudioError>>,
) -> Result<(), AudioError> {
    let _apartment = Apartment::enter()?;
    let enumerator = enumerator()?;
    let lookup = |id: Option<&str>, expected| -> Option<IMMDevice> {
        let found = device(&enumerator, id?).ok()?;
        (flow(&found).ok()? == expected).then_some(found)
    };
    let mic = lookup(
        cfg.mic_capture_endpoint_id.as_deref(),
        EndpointFlow::Capture,
    );
    let speaker = lookup(
        cfg.speaker_render_endpoint_id.as_deref(),
        EndpointFlow::Render,
    );
    let sessions =
        |dev: &IMMDevice| unsafe { dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).ok() };
    let mic_sessions = mic.as_ref().and_then(sessions);
    let speaker_sessions = speaker.as_ref().and_then(sessions);
    let meter = speaker.as_ref().and_then(|dev| unsafe {
        dev.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None)
            .ok()
    });
    let volume = speaker
        .as_ref()
        .and_then(|dev| unsafe { dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok() });
    let (endpoint_tx, endpoint_rx) = bounded(1);
    let (wake_tx, wake_rx) = bounded(1);
    let endpoints_cb: IMMNotificationClient = EndpointNotifications {
        sender: endpoint_tx.clone(),
    }
    .into();
    let _endpoints_registration =
        match unsafe { enumerator.RegisterEndpointNotificationCallback(&endpoints_cb) } {
            Ok(()) => Some(Registration(|| {
                let _ = unsafe { enumerator.UnregisterEndpointNotificationCallback(&endpoints_cb) };
            })),
            Err(error) => {
                tracing::debug!(%error, "WASAPI endpoint notifications unavailable");
                None
            }
        };
    let volume_cb: IAudioEndpointVolumeCallback = VolumeNotifications {
        sender: wake_tx.clone(),
    }
    .into();
    let _volume_registration = volume.as_ref().and_then(|volume| {
        unsafe { volume.RegisterControlChangeNotify(&volume_cb) }.ok()?;
        let volume_cb = &volume_cb;
        Some(Registration(move || {
            let _ = unsafe { volume.UnregisterControlChangeNotify(volume_cb) };
        }))
    });
    let _mic_registration = mic_sessions
        .as_ref()
        .and_then(|manager| session_notifications(manager, wake_tx.clone()));
    let _speaker_registration = speaker_sessions
        .as_ref()
        .and_then(|manager| session_notifications(manager, wake_tx.clone()));
    tracing::info!(
        mic_id = ?cfg.mic_capture_endpoint_id,
        speaker_id = ?cfg.speaker_render_endpoint_id,
        has_mic_sessions = mic_sessions.is_some(),
        has_speaker_sessions = speaker_sessions.is_some(),
        has_meter = meter.is_some(),
        has_volume = volume.is_some(),
        "WASAPI activity monitor started"
    );
    let threshold = 10.0_f32.powf(cfg.silence_threshold_dbfs / 20.0);
    let active = |s: &IAudioSessionManager2| any_active(s).unwrap_or(false);
    let mut last_mic = None::<Instant>;
    let mut last_speaker = None::<Instant>;
    let mut state = (None, None, None::<(f32, bool)>);
    let mut endpoints_changed = false;
    ready.send(Ok(())).map_err(|_| AudioError::ChannelClosed)?;
    loop {
        let now = Instant::now();
        if endpoints_changed
            && events
                .try_send(StreamActivityEvent::EndpointsChanged)
                .is_ok()
        {
            endpoints_changed = false;
        }
        if mic_sessions.as_ref().is_some_and(active) {
            last_mic = Some(now);
        }
        let peak_active = meter
            .as_ref()
            .is_some_and(|m| unsafe { m.GetPeakValue() }.is_ok_and(|v| v > threshold));
        let speaker_session_active = speaker_sessions.as_ref().is_some_and(active);
        if peak_active || (meter.is_none() && speaker_session_active) {
            last_speaker = Some(now);
        }
        let mic =
            last_mic.is_some_and(|t| (now - t) <= Duration::from_millis(cfg.mic_release_grace_ms));
        let speaker = last_speaker
            .is_some_and(|t| (now - t) <= Duration::from_millis(cfg.speaker_silence_timeout_ms));
        if state.0 != Some(mic) && events.try_send(StreamActivityEvent::MicDemand(mic)).is_ok() {
            state.0 = Some(mic);
        }
        if state.1 != Some(speaker)
            && events
                .try_send(StreamActivityEvent::SpeakerDemand(speaker))
                .is_ok()
        {
            state.1 = Some(speaker);
        }
        if let Some(volume) = &volume {
            if let (Ok(level), Ok(muted)) =
                unsafe { (volume.GetMasterVolumeLevelScalar(), volume.GetMute()) }
            {
                let muted = muted.as_bool();
                let changed = state.2.is_none_or(|(old, was_muted)| {
                    (level - old).abs() > 0.001 || muted != was_muted
                });
                if changed
                    && events
                        .try_send(StreamActivityEvent::SpeakerVolume {
                            volume: level,
                            muted,
                        })
                        .is_ok()
                {
                    state.2 = Some((level, muted));
                }
            }
        }
        let timeout = Duration::from_millis(if speaker_session_active || speaker {
            40
        } else {
            250
        });
        crossbeam_channel::select! {
            recv(stop) -> _ => return Ok(()),
            recv(endpoint_rx) -> _ => endpoints_changed = true,
            recv(wake_rx) -> _ => {},
            default(timeout) => {},
        }
    }
}

fn is_virtual_cable_hint(name: &str, channels: u16) -> bool {
    let upper = name.to_ascii_uppercase();
    !upper.contains("16CH")
        && (channels == 0 || channels <= 2)
        && ["CABLE", "VB-AUDIO"]
            .iter()
            .any(|part| upper.contains(part))
}

impl AudioBackend for WasapiBackend {
    fn list_endpoints(&self) -> Result<Vec<AudioEndpointInfo>, AudioError> {
        let _apartment = Apartment::enter()?;
        let enumerator = enumerator()?;
        let mut result = Vec::new();
        for (native, flow) in [
            (eRender, EndpointFlow::Render),
            (eCapture, EndpointFlow::Capture),
        ] {
            let devices = unsafe { enumerator.EnumAudioEndpoints(native, DEVICE_STATE_ACTIVE)? };
            let default_id = unsafe { enumerator.GetDefaultAudioEndpoint(native, eConsole) }
                .ok()
                .and_then(|dev| unsafe { dev.GetId() }.ok())
                .and_then(|pw| read_wide(pw).ok());
            for index in 0..unsafe { devices.GetCount()? } {
                let Ok(endpoint) = (unsafe { devices.Item(index) }) else {
                    continue;
                };
                let Ok(raw_id) = (unsafe { endpoint.GetId() }) else {
                    continue;
                };
                let Ok(id) = read_wide(raw_id) else {
                    continue;
                };
                let name = (|| -> Result<String, AudioError> {
                    let store = unsafe { endpoint.OpenPropertyStore(STGM_READ)? };
                    let value = unsafe { store.GetValue(&PKEY_Device_FriendlyName)? };
                    read_wide(unsafe { PropVariantToStringAlloc(&value)? })
                })()
                .unwrap_or_else(|_| id.clone());
                let (sample_rate, channels) = (|| -> Result<_, AudioError> {
                    let client: IAudioClient = unsafe { endpoint.Activate(CLSCTX_ALL, None)? };
                    let fmt = ComMemory(unsafe { client.GetMixFormat()? });
                    let raw = unsafe { fmt.0.read_unaligned() };
                    Ok((raw.nSamplesPerSec, raw.nChannels))
                })()
                .unwrap_or((0, 0));
                let is_virtual_hint = is_virtual_cable_hint(&name, channels);
                let is_default = default_id.as_deref() == Some(id.as_str());
                result.push(AudioEndpointInfo {
                    id,
                    name,
                    flow,
                    sample_rate,
                    channels,
                    is_virtual_hint,
                    is_default,
                });
            }
        }
        Ok(result)
    }

    fn open_mic_sink(&self, id: &str) -> Result<Box<dyn MicSink>, AudioError> {
        let id = id.to_owned();
        let (tx, rx) = bounded(16);
        let worker = launch("wasapi-mic-render", move |stop, ready| {
            render(&id, rx, stop, ready)
        })?;
        Ok(Box::new(WasapiMic {
            tx,
            _worker: worker,
        }))
    }

    fn open_speaker_source(&self, id: &str) -> Result<Box<dyn SpeakerSource>, AudioError> {
        let id = id.to_owned();
        let (tx, rx) = bounded(16);
        let worker = launch("wasapi-speaker-capture", move |stop, ready| {
            capture(&id, tx, stop, ready)
        })?;
        Ok(Box::new(WasapiSpeaker {
            rx,
            _worker: worker,
        }))
    }

    fn start_activity_monitor(
        &self,
        config: ActivityMonitorConfig,
        events: Sender<StreamActivityEvent>,
    ) -> Result<ActivityMonitorHandle, AudioError> {
        launch("wasapi-activity", move |stop, ready| {
            monitor_loop(config, events, stop, ready)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_mix(channels: u16, channel_mask: u32, active_channel: usize) -> [f32; 2] {
        let format = Format {
            rate: 48_000,
            channels,
            block: usize::from(channels) * 4,
            kind: SampleKind::Float32,
            channel_mask,
        };
        let downmix = StereoDownmix::new(channels, channel_mask);
        let mut frame = vec![0u8; format.block];
        frame[active_channel * 4..(active_channel + 1) * 4].copy_from_slice(&1.0_f32.to_le_bytes());
        downmix.mix_frame(format, &frame)
    }

    fn assert_pair(actual: [f32; 2], expected: [f32; 2]) {
        assert!(
            (actual[0] - expected[0]).abs() < 1e-6 && (actual[1] - expected[1]).abs() < 1e-6,
            "expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn downmix_preserves_mono_and_stereo() {
        assert_pair(impulse_mix(1, 0, 0), [1.0, 1.0]);
        assert_pair(impulse_mix(2, 0, 0), [1.0, 0.0]);
        assert_pair(impulse_mix(2, 0, 1), [0.0, 1.0]);
        let stereo_mask = SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT;
        assert_pair(impulse_mix(2, stereo_mask, 0), [1.0, 0.0]);
        assert_pair(impulse_mix(2, stereo_mask, 1), [0.0, 1.0]);
    }

    #[test]
    fn downmix_5_1_omits_lfe_centers_both_and_maps_surrounds_without_swap() {
        let w = std::f32::consts::FRAC_1_SQRT_2;
        let mask_51_back = SPEAKER_FRONT_LEFT
            | SPEAKER_FRONT_RIGHT
            | SPEAKER_FRONT_CENTER
            | SPEAKER_LOW_FREQUENCY
            | SPEAKER_BACK_LEFT
            | SPEAKER_BACK_RIGHT;
        let mask_51_side = SPEAKER_FRONT_LEFT
            | SPEAKER_FRONT_RIGHT
            | SPEAKER_FRONT_CENTER
            | SPEAKER_LOW_FREQUENCY
            | SPEAKER_SIDE_LEFT
            | SPEAKER_SIDE_RIGHT;
        for mask in [mask_51_back, mask_51_side, 0] {
            assert_pair(impulse_mix(6, mask, 0), [1.0, 0.0]); // FL
            assert_pair(impulse_mix(6, mask, 1), [0.0, 1.0]); // FR
            assert_pair(impulse_mix(6, mask, 2), [w, w]); // FC -> both
            assert_pair(impulse_mix(6, mask, 3), [0.0, 0.0]); // LFE -> omitted
            assert_pair(impulse_mix(6, mask, 4), [w, 0.0]); // BL/SL -> left
            assert_pair(impulse_mix(6, mask, 5), [0.0, w]); // BR/SR -> right
        }
    }

    #[test]
    fn downmix_7_1_honors_speaker_bit_order_and_omits_lfe() {
        let w = std::f32::consts::FRAC_1_SQRT_2;
        let mask_71 = SPEAKER_FRONT_LEFT
            | SPEAKER_FRONT_RIGHT
            | SPEAKER_FRONT_CENTER
            | SPEAKER_LOW_FREQUENCY
            | SPEAKER_BACK_LEFT
            | SPEAKER_BACK_RIGHT
            | SPEAKER_SIDE_LEFT
            | SPEAKER_SIDE_RIGHT;
        for mask in [mask_71, 0] {
            assert_pair(impulse_mix(8, mask, 0), [1.0, 0.0]); // FL
            assert_pair(impulse_mix(8, mask, 1), [0.0, 1.0]); // FR
            assert_pair(impulse_mix(8, mask, 2), [w, w]); // FC
            assert_pair(impulse_mix(8, mask, 3), [0.0, 0.0]); // LFE
            assert_pair(impulse_mix(8, mask, 4), [w, 0.0]); // BL
            assert_pair(impulse_mix(8, mask, 5), [0.0, w]); // BR
            assert_pair(impulse_mix(8, mask, 6), [w, 0.0]); // SL
            assert_pair(impulse_mix(8, mask, 7), [0.0, w]); // SR
        }
    }

    #[test]
    fn virtual_cable_hint_excludes_bare_virtual_devices_and_multichannel_cables() {
        assert!(!is_virtual_cable_hint("Virtual Speakers", 2));
        assert!(!is_virtual_cable_hint("Virtual Mic", 1));
        assert!(!is_virtual_cable_hint("App Virtual Audio Device", 2));
        assert!(!is_virtual_cable_hint(
            "CABLE In 16ch (VB-Audio Virtual Cable)",
            2
        ));
        assert!(!is_virtual_cable_hint("VB-Audio Cable 8ch", 8));
        assert!(is_virtual_cable_hint(
            "CABLE Input (VB-Audio Virtual Cable)",
            2
        ));
        assert!(is_virtual_cable_hint(
            "CABLE Output (VB-Audio Virtual Cable)",
            2
        ));
        assert!(is_virtual_cable_hint("CABLE-A Input (VB-Audio Cable A)", 2));
        assert!(is_virtual_cable_hint("VB-Audio Hi-Fi Cable Input", 0));
    }
}
