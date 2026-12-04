use crate::AudioError;
use crossbeam_channel::{bounded, Receiver, RecvTimeoutError, Sender, TrySendError};
use std::{
    sync::Mutex,
    thread::{self, JoinHandle},
    time::Duration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointFlow {
    Render,
    Capture,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioEndpointInfo {
    pub id: String,
    pub name: String,
    pub flow: EndpointFlow,
    pub sample_rate: u32,
    pub channels: u16,
    pub is_virtual_hint: bool,
    pub is_default: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StreamActivityEvent {
    MicDemand(bool),
    SpeakerDemand(bool),
    SpeakerVolume { volume: f32, muted: bool },
    EndpointsChanged,
}

#[derive(Clone, Debug)]
pub struct ActivityMonitorConfig {
    pub mic_capture_endpoint_id: Option<String>,
    pub speaker_render_endpoint_id: Option<String>,
    pub mic_release_grace_ms: u64,
    pub speaker_silence_timeout_ms: u64,
    pub silence_threshold_dbfs: f32,
}

impl Default for ActivityMonitorConfig {
    fn default() -> Self {
        Self {
            mic_capture_endpoint_id: None,
            speaker_render_endpoint_id: None,
            mic_release_grace_ms: 2000,
            speaker_silence_timeout_ms: 4000,
            silence_threshold_dbfs: -65.0,
        }
    }
}

pub trait MicSink: Send {
    fn push_frame(&mut self, samples_mono_48k: &[i16]) -> Result<(), AudioError>;
}

pub trait SpeakerSource: Send {
    fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Vec<i16>>, AudioError>;
}

pub struct ActivityMonitorHandle {
    stop: Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl ActivityMonitorHandle {
    pub(crate) fn spawn(
        name: &str,
        work: impl FnOnce(Receiver<()>) + Send + 'static,
    ) -> Result<Self, AudioError> {
        let (stop, rx) = bounded(1);
        let worker = thread::Builder::new()
            .name(name.into())
            .spawn(move || work(rx))
            .map_err(|e| AudioError::Wasapi(e.to_string()))?;
        Ok(Self {
            stop,
            worker: Some(worker),
        })
    }
}

impl Drop for ActivityMonitorHandle {
    fn drop(&mut self) {
        let _ = self.stop.try_send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub trait AudioBackend: Send + Sync + 'static {
    fn list_endpoints(&self) -> Result<Vec<AudioEndpointInfo>, AudioError>;
    fn open_mic_sink(&self, endpoint_id: &str) -> Result<Box<dyn MicSink>, AudioError>;
    fn open_speaker_source(&self, endpoint_id: &str) -> Result<Box<dyn SpeakerSource>, AudioError>;
    fn start_activity_monitor(
        &self,
        config: ActivityMonitorConfig,
        events: Sender<StreamActivityEvent>,
    ) -> Result<ActivityMonitorHandle, AudioError>;
}

pub struct InMemoryMockBackend {
    endpoints: Vec<AudioEndpointInfo>,
    mic_tx: Sender<Vec<i16>>,
    mic_rx: Receiver<Vec<i16>>,
    speaker_tx: Sender<Vec<i16>>,
    speaker_rx: Receiver<Vec<i16>>,
    activity_tx: Sender<StreamActivityEvent>,
    activity_rx: Receiver<StreamActivityEvent>,
    current_activity: Mutex<[StreamActivityEvent; 3]>,
}

impl Default for InMemoryMockBackend {
    fn default() -> Self {
        let (mic_tx, mic_rx) = bounded(128);
        let (speaker_tx, speaker_rx) = bounded(128);
        let (activity_tx, activity_rx) = bounded(128);
        let endpoint = |id: &str, flow, channels| AudioEndpointInfo {
            id: id.into(),
            name: id.into(),
            flow,
            sample_rate: 48_000,
            channels,
            is_virtual_hint: true,
            is_default: false,
        };
        Self {
            endpoints: vec![
                endpoint("mock-render", EndpointFlow::Render, 2),
                endpoint("mock-capture", EndpointFlow::Capture, 2),
            ],
            mic_tx,
            mic_rx,
            speaker_tx,
            speaker_rx,
            activity_tx,
            activity_rx,
            current_activity: Mutex::new([
                StreamActivityEvent::MicDemand(false),
                StreamActivityEvent::SpeakerDemand(false),
                StreamActivityEvent::SpeakerVolume {
                    volume: 1.0,
                    muted: false,
                },
            ]),
        }
    }
}

impl InMemoryMockBackend {
    pub fn microphone_frames(&self) -> Receiver<Vec<i16>> {
        self.mic_rx.clone()
    }

    pub fn queue_speaker_frame(&self, stereo: Vec<i16>) -> Result<(), AudioError> {
        try_enqueue(&self.speaker_tx, stereo)
    }

    pub fn activity(&self, event: StreamActivityEvent) -> Result<(), AudioError> {
        let index = match event {
            StreamActivityEvent::MicDemand(_) => 0,
            StreamActivityEvent::SpeakerDemand(_) => 1,
            StreamActivityEvent::SpeakerVolume { .. } => 2,
            StreamActivityEvent::EndpointsChanged => return try_enqueue(&self.activity_tx, event),
        };
        self.current_activity
            .lock()
            .map_err(|_| AudioError::ChannelClosed)?[index] = event;
        try_enqueue(&self.activity_tx, event)
    }

    fn endpoint(&self, id: &str, flow: Option<EndpointFlow>) -> Result<(), AudioError> {
        if self
            .endpoints
            .iter()
            .any(|p| p.id == id && flow.is_none_or(|f| p.flow == f))
        {
            Ok(())
        } else {
            Err(AudioError::DeviceNotFound(id.into()))
        }
    }
}

pub(crate) fn try_enqueue<T>(tx: &Sender<T>, value: T) -> Result<(), AudioError> {
    match tx.try_send(value) {
        Ok(()) => Ok(()),
        Err(TrySendError::Full(_)) => Err(AudioError::Wasapi("audio queue is full".into())),
        Err(TrySendError::Disconnected(_)) => Err(AudioError::ChannelClosed),
    }
}

pub(crate) fn receive_frame(
    rx: &Receiver<Vec<i16>>,
    timeout: Duration,
) -> Result<Option<Vec<i16>>, AudioError> {
    match rx.recv_timeout(timeout) {
        Ok(frame) => Ok(Some(frame)),
        Err(RecvTimeoutError::Timeout) => Ok(None),
        Err(RecvTimeoutError::Disconnected) => Err(AudioError::ChannelClosed),
    }
}

struct MockMic(Sender<Vec<i16>>);
impl MicSink for MockMic {
    fn push_frame(&mut self, frame: &[i16]) -> Result<(), AudioError> {
        try_enqueue(&self.0, frame.to_vec())
    }
}
struct MockSpeaker(Receiver<Vec<i16>>);
impl SpeakerSource for MockSpeaker {
    fn recv_frame(&mut self, timeout: Duration) -> Result<Option<Vec<i16>>, AudioError> {
        receive_frame(&self.0, timeout)
    }
}

impl AudioBackend for InMemoryMockBackend {
    fn list_endpoints(&self) -> Result<Vec<AudioEndpointInfo>, AudioError> {
        Ok(self.endpoints.clone())
    }

    fn open_mic_sink(&self, id: &str) -> Result<Box<dyn MicSink>, AudioError> {
        self.endpoint(id, Some(EndpointFlow::Render))?;
        Ok(Box::new(MockMic(self.mic_tx.clone())))
    }

    fn open_speaker_source(&self, id: &str) -> Result<Box<dyn SpeakerSource>, AudioError> {
        self.endpoint(id, None)?;
        Ok(Box::new(MockSpeaker(self.speaker_rx.clone())))
    }

    fn start_activity_monitor(
        &self,
        _config: ActivityMonitorConfig,
        events: Sender<StreamActivityEvent>,
    ) -> Result<ActivityMonitorHandle, AudioError> {
        let initial = *self
            .current_activity
            .lock()
            .map_err(|_| AudioError::ChannelClosed)?;
        let changes = self.activity_rx.clone();
        ActivityMonitorHandle::spawn("mock-activity", move |stop| {
            for event in initial {
                if events.try_send(event).is_err() {
                    return;
                }
            }
            loop {
                crossbeam_channel::select! {
                    recv(stop) -> _ => break,
                    recv(changes) -> event => match event {
                        Ok(event) => { let _ = events.try_send(event); }
                        Err(_) => break,
                    },
                }
            }
        })
    }
}
