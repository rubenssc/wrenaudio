use crate::{server::Internal, AppConfig, NetError};
use std::{
    collections::VecDeque,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::UdpSocket,
    sync::{mpsc, watch},
    task::JoinHandle,
};
use wrenaudio_audio::{
    create_codec, AudioBackend, AudioCodec, AudioError, MicProcessor, MicSink, SpeakerSource,
};
use wrenaudio_protocol::{
    AdaptiveJitterBuffer, AudioPacketCipher, AudioPacketHeader, PopOutcome, ReplayWindow,
    SessionKeys,
};

const MIC_MAX_BUFFER_MS: u32 = 80;
const UNBOUND_SPEAKER_MAX_MS: usize = 40;
const UNBOUND_SPEAKER_MAX_AGE: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct AudioStats {
    pub mic_level: f32,
    pub speaker_level: f32,
    pub jitter_ms: f64,
    pub loss_pct: f64,
}

pub(crate) struct MicRoute {
    pub id: u16,
    sink: Box<dyn MicSink>,
    codec: Box<dyn AudioCodec>,
    jitter: AdaptiveJitterBuffer<Option<Vec<u8>>>,
    replay: ReplayWindow,
    processor: MicProcessor,
    interval: Duration,
    due: Instant,
    opened_at: Instant,
}

impl MicRoute {
    pub fn open(
        backend: &dyn AudioBackend,
        endpoint: &str,
        config: &AppConfig,
        id: u16,
    ) -> Result<Self, NetError> {
        let codec = create_codec(config.codec_preset, 1)?;
        let frame_ms = u32::from(codec.preset().frame_samples()) / 48;
        let sink = backend.open_mic_sink(endpoint)?;
        let opened_at = Instant::now();
        Ok(Self {
            id,
            sink,
            codec,
            jitter: AdaptiveJitterBuffer::new(frame_ms, frame_ms.max(15), MIC_MAX_BUFFER_MS),
            replay: ReplayWindow::new(),
            processor: MicProcessor::new(
                config.mic_gain_db,
                config.noise_gate_db,
                config.noise_suppression,
            ),
            interval: Duration::from_millis(u64::from(frame_ms)),
            due: opened_at,
            opened_at,
        })
    }

    fn play(&mut self, now: Instant, stats: &mut AudioStats) -> Result<(), AudioError> {
        if now < self.due {
            return Ok(());
        }
        // A late timer wakeup owes the sink more than one codec frame.
        for _ in 0..16 {
            if now < self.due {
                break;
            }
            self.due += self.interval;
            if !self.play_frame(stats)? {
                break;
            }
        }
        if self.due <= now {
            self.due = now + self.interval;
        }
        let frame_ms = u32::from(self.codec.preset().frame_samples()) / 48;
        self.jitter
            .trim_excess((MIC_MAX_BUFFER_MS / frame_ms).max(1) as usize);
        Ok(())
    }

    fn play_frame(&mut self, stats: &mut AudioStats) -> Result<bool, AudioError> {
        let mut pcm = match self.jitter.pop() {
            PopOutcome::Frame(Some(packet)) => self.codec.decode_i16(&packet),
            PopOutcome::Frame(None) => {
                Ok(vec![0; usize::from(self.codec.preset().frame_samples())])
            }
            PopOutcome::MissingForPlc => match self.jitter.peek_next() {
                Some(Some(next)) => self.codec.decode_fec(next),
                _ => self.codec.decode_plc(),
            },
            PopOutcome::Underrun => {
                stats.mic_level = 0.0;
                return Ok(false);
            }
        }
        .or_else(|_| self.codec.decode_plc())
        .unwrap_or_default();
        self.processor.process(&mut pcm);
        stats.mic_level = self.processor.peak_level();
        if !pcm.is_empty() {
            match self.sink.push_frame(&pcm) {
                Ok(()) => {}
                Err(AudioError::ChannelClosed) => {
                    tracing::warn!(stream_id = self.id, "Microphone render channel closed");
                    return Err(AudioError::ChannelClosed);
                }
                Err(error) => tracing::debug!(%error, "mic output frame dropped"),
            }
        }
        let jitter = self.jitter.stats();
        stats.jitter_ms = jitter.jitter_ms;
        let played = jitter
            .received
            .saturating_sub(jitter.buffered_frames as u64);
        let total = played + jitter.missing;
        stats.loss_pct = if total == 0 {
            0.0
        } else {
            100.0 * jitter.missing as f64 / total as f64
        };
        Ok(true)
    }
}

pub(crate) struct SpeakerRoute {
    pub id: u16,
    source: Box<dyn SpeakerSource>,
    codec: Box<dyn AudioCodec>,
    seq: Option<u32>,
    timestamp: u32,
    bind_replay: ReplayWindow,
    bound_peer: Option<SocketAddr>,
    last_capture_at: Option<Instant>,
    pending: VecDeque<i16>,
    sent_packets: u64,
}

impl SpeakerRoute {
    pub fn open(
        backend: &dyn AudioBackend,
        endpoint: &str,
        config: &AppConfig,
        id: u16,
    ) -> Result<Self, NetError> {
        Self::open_source(backend.open_speaker_source(endpoint)?, config, id)
    }

    pub fn open_source(
        source: Box<dyn SpeakerSource>,
        config: &AppConfig,
        id: u16,
    ) -> Result<Self, NetError> {
        let codec = create_codec(config.codec_preset, 2)?;
        Ok(Self {
            id,
            source,
            codec,
            seq: Some(0),
            timestamp: 0,
            bind_replay: ReplayWindow::new(),
            bound_peer: None,
            last_capture_at: None,
            pending: VecDeque::new(),
            sent_packets: 0,
        })
    }

    fn stereo_frame_samples(&self) -> usize {
        usize::from(self.codec.preset().frame_samples()) * 2
    }

    fn max_unbound_samples(&self) -> usize {
        let frame_ms = usize::from(self.codec.preset().frame_samples()) / 48;
        (UNBOUND_SPEAKER_MAX_MS / frame_ms.max(1)).max(1) * self.stereo_frame_samples()
    }

    fn expire_unbound(&mut self, now: Instant) {
        if self.bound_peer.is_some() {
            return;
        }
        if self
            .last_capture_at
            .is_some_and(|at| now.saturating_duration_since(at) > UNBOUND_SPEAKER_MAX_AGE)
        {
            self.pending.clear();
            self.last_capture_at = None;
        }
    }

    fn trim_unbound(&mut self) {
        if self.bound_peer.is_some() {
            return;
        }
        let max_samples = self.max_unbound_samples();
        if self.pending.len() > max_samples {
            let frame = self.stereo_frame_samples();
            let excess = self.pending.len() - max_samples;
            let drop = excess.div_ceil(frame) * frame;
            self.pending.drain(..drop.min(self.pending.len()));
        }
    }

    fn bind_peer(&mut self, addr: SocketAddr, now: Instant) -> bool {
        let changed = self.bound_peer != Some(addr);
        if self.bound_peer.is_none() {
            self.expire_unbound(now);
            self.trim_unbound();
        }
        self.bound_peer = Some(addr);
        changed
    }

    fn collect_capture(&mut self, now: Instant) -> Result<(), AudioError> {
        self.expire_unbound(now);
        let mut received = false;
        // A WASAPI wakeup can deliver several 5 ms chunks at once.
        for _ in 0..16 {
            match self.source.recv_frame(Duration::ZERO) {
                Ok(Some(frame)) => {
                    self.pending.extend(frame);
                    received = true;
                }
                Ok(None) => break,
                Err(AudioError::ChannelClosed) => {
                    tracing::warn!(stream_id = self.id, "Speaker capture channel closed");
                    return Err(AudioError::ChannelClosed);
                }
                Err(error) => {
                    tracing::debug!(%error, "speaker input unavailable");
                    break;
                }
            }
        }
        if received {
            self.last_capture_at = Some(now);
            self.trim_unbound();
        }
        Ok(())
    }

    fn capture_packets<'a>(
        &'a mut self,
        cipher: &'a AudioPacketCipher,
        token: u32,
        stats: &'a mut AudioStats,
    ) -> impl Iterator<Item = (Vec<u8>, f32)> + 'a {
        stats.speaker_level = 0.0;
        std::iter::from_fn(move || {
            self.packet(cipher, token, stats)
                .map(|packet| (packet, stats.speaker_level))
        })
    }

    fn packet(
        &mut self,
        cipher: &AudioPacketCipher,
        token: u32,
        stats: &mut AudioStats,
    ) -> Option<Vec<u8>> {
        let frame_samples = u32::from(self.codec.preset().frame_samples());
        let samples = frame_samples as usize * 2;
        if self.pending.len() < samples {
            return None;
        }
        let pcm: Vec<_> = self.pending.drain(..samples).collect();
        stats.speaker_level = pcm
            .iter()
            .map(|&s| f32::from(s).abs() / 32768.0)
            .fold(0.0, f32::max);
        let timestamp = self.timestamp;
        self.timestamp = self.timestamp.wrapping_add(frame_samples);
        let seq = self.seq?;
        let mut flags = AudioPacketHeader::SPEAKER;
        if self.codec.is_raw_pcm() {
            flags |= AudioPacketHeader::RAW_PCM;
        }
        // Keep the speaker clock continuous through quiet passages while the route is active.
        let payload = self.codec.encode_i16(&pcm).ok()?;
        let header = AudioPacketHeader {
            flags,
            stream_id: self.id,
            seq,
            timestamp_samples: timestamp,
            session_token_low32: token,
        };
        self.seq = seq.checked_add(1);
        cipher.seal(header, &payload).ok()
    }
}

pub(crate) enum PlaneCommand {
    Mic(Option<Box<MicRoute>>),
    Speaker(Option<Box<SpeakerRoute>>),
    MicConfig(f32, f32, bool),
}

pub(crate) struct UdpPlane {
    commands: mpsc::UnboundedSender<PlaneCommand>,
    stats: watch::Receiver<AudioStats>,
    task: JoinHandle<()>,
}

struct DirectionKeys {
    mic: AudioPacketCipher,
    speaker: AudioPacketCipher,
}

impl UdpPlane {
    pub fn spawn(
        socket: Arc<UdpSocket>,
        remote_ip: IpAddr,
        token: u32,
        keys: &SessionKeys,
        events: (u64, mpsc::Sender<Internal>),
    ) -> Self {
        let (commands, incoming) = mpsc::unbounded_channel();
        let (publish, stats) = watch::channel(AudioStats::default());
        let keys = DirectionKeys {
            mic: AudioPacketCipher::new(&keys.k_udp_mic),
            speaker: AudioPacketCipher::new(&keys.k_udp_spk),
        };
        let task = tokio::spawn(run(
            socket, remote_ip, token, keys, incoming, publish, events,
        ));
        Self {
            commands,
            stats,
            task,
        }
    }

    pub fn send(&self, command: PlaneCommand) {
        let _ = self.commands.send(command);
    }
    pub fn stats(&self) -> AudioStats {
        *self.stats.borrow()
    }
}

impl Drop for UdpPlane {
    fn drop(&mut self) {
        self.task.abort();
    }
}

struct RouteState {
    mic: Option<Box<MicRoute>>,
    speaker: Option<Box<SpeakerRoute>>,
    peer: Option<SocketAddr>,
}

#[cfg(windows)]
mod win_udp {
    use super::*;
    use std::{os::windows::io::AsRawSocket, thread};
    use windows::Win32::{
        Foundation::HANDLE,
        NetworkManagement::QoS::{
            QOSAddSocketToFlow, QOSCloseHandle, QOSCreateHandle, QOSRemoveSocketFromFlow,
            QOSTrafficTypeAudioVideo, QOS_NON_ADAPTIVE_FLOW, QOS_VERSION,
        },
        Networking::WinSock::{
            AF_INET, AF_INET6, IN6_ADDR, IN6_ADDR_0, IN_ADDR, IN_ADDR_0, SOCKADDR, SOCKADDR_IN,
            SOCKADDR_IN6, SOCKADDR_IN6_0, SOCKET,
        },
    };
    use wrenaudio_audio::HighResTimer;

    pub(super) struct QosFlow {
        handle: HANDLE,
        socket: Arc<UdpSocket>,
        flow_id: u32,
    }

    // qWAVE handles are process-wide. The owned socket outlives the flow.
    unsafe impl Send for QosFlow {}

    impl QosFlow {
        pub(super) fn attach(socket: &Arc<UdpSocket>, peer: SocketAddr) -> Option<Self> {
            let version = QOS_VERSION {
                MajorVersion: 1,
                MinorVersion: 0,
            };
            let mut handle = HANDLE::default();
            if !unsafe { QOSCreateHandle(&version, &mut handle) }.as_bool() {
                return None;
            }
            let raw = SOCKET(socket.as_raw_socket() as usize);
            let mut flow_id = 0;
            let mut add = |destination| unsafe {
                QOSAddSocketToFlow(
                    handle,
                    raw,
                    destination,
                    QOSTrafficTypeAudioVideo,
                    QOS_NON_ADAPTIVE_FLOW,
                    &mut flow_id,
                )
                .as_bool()
            };
            // A connected socket needs no destination. The shared server socket
            // is unconnected, so give qWAVE the authenticated destination if needed.
            let added = add(None)
                || match peer {
                    SocketAddr::V4(peer) => {
                        let address = SOCKADDR_IN {
                            sin_family: AF_INET,
                            sin_port: peer.port().to_be(),
                            sin_addr: IN_ADDR {
                                S_un: IN_ADDR_0 {
                                    S_addr: u32::from_ne_bytes(peer.ip().octets()),
                                },
                            },
                            sin_zero: [0; 8],
                        };
                        add(Some(std::ptr::from_ref(&address).cast::<SOCKADDR>()))
                    }
                    SocketAddr::V6(peer) => {
                        let address = SOCKADDR_IN6 {
                            sin6_family: AF_INET6,
                            sin6_port: peer.port().to_be(),
                            sin6_flowinfo: peer.flowinfo().to_be(),
                            sin6_addr: IN6_ADDR {
                                u: IN6_ADDR_0 {
                                    Byte: peer.ip().octets(),
                                },
                            },
                            Anonymous: SOCKADDR_IN6_0 {
                                sin6_scope_id: peer.scope_id(),
                            },
                        };
                        add(Some(std::ptr::from_ref(&address).cast::<SOCKADDR>()))
                    }
                };
            if added {
                Some(Self {
                    handle,
                    socket: Arc::clone(socket),
                    flow_id,
                })
            } else {
                let _ = unsafe { QOSCloseHandle(handle) };
                None
            }
        }
    }

    impl Drop for QosFlow {
        fn drop(&mut self) {
            unsafe {
                let _ = QOSRemoveSocketFromFlow(
                    self.handle,
                    SOCKET(self.socket.as_raw_socket() as usize),
                    self.flow_id,
                    0,
                );
                let _ = QOSCloseHandle(self.handle);
            }
        }
    }

    pub(super) struct Pacer {
        pub(super) ticks: mpsc::Receiver<()>,
        _stop: crossbeam_channel::Sender<()>,
    }

    impl Pacer {
        pub(super) fn start() -> Option<Self> {
            let (signal, ticks) = mpsc::channel(1);
            let (stop, commands) = crossbeam_channel::bounded::<()>(0);
            let _worker = thread::Builder::new()
                .name("wrenaudio-udp-pacer".into())
                .spawn(move || {
                    let mut timer = HighResTimer::new(5).ok();
                    loop {
                        if !matches!(
                            commands.try_recv(),
                            Err(crossbeam_channel::TryRecvError::Empty)
                        ) {
                            break;
                        }
                        if timer.as_ref().is_some_and(|timer| !timer.wait()) {
                            timer = None;
                        }
                        if timer.is_none()
                            && !matches!(
                                commands.recv_timeout(Duration::from_millis(5)),
                                Err(crossbeam_channel::RecvTimeoutError::Timeout)
                            )
                        {
                            break;
                        }
                        if matches!(
                            signal.try_send(()),
                            Err(mpsc::error::TrySendError::Closed(_))
                        ) {
                            break;
                        }
                    }
                })
                .ok()?;
            Some(Self { ticks, _stop: stop })
        }
    }
}

impl RouteState {
    fn clear_peer_if_idle(&mut self) {
        if self.mic.is_none() && self.speaker.is_none() {
            self.peer = None;
        }
    }

    fn receive(
        &mut self,
        bytes: &[u8],
        addr: SocketAddr,
        cipher: &AudioPacketCipher,
        token: u32,
        arrival_ms: u64,
        now: Instant,
    ) {
        let Ok(h) = AudioPacketHeader::decode(bytes) else {
            return;
        };
        let bind = h.flags & AudioPacketHeader::BIND != 0;
        if h.session_token_low32 != token || (!bind && h.flags & AudioPacketHeader::SPEAKER != 0) {
            return;
        }
        if let Some(route) = self.mic.as_mut().filter(|route| route.id == h.stream_id) {
            let raw = h.flags & AudioPacketHeader::RAW_PCM != 0;
            if !bind && route.codec.is_raw_pcm() != raw {
                return;
            }
            if let Ok((_, payload)) = cipher.open(&mut route.replay, bytes) {
                if bind {
                    tracing::info!(%addr, stream_id = h.stream_id, since_open_ms = route.opened_at.elapsed().as_millis(),
                        "UDP microphone peer bound");
                    self.peer = Some(addr);
                } else if self.peer.is_none() || self.peer == Some(addr) {
                    if self.peer != Some(addr) {
                        tracing::info!(%addr, stream_id = h.stream_id, bind, "UDP peer bound");
                    }
                    self.peer = Some(addr);
                    let dtx = h.flags & AudioPacketHeader::DTX_SILENCE != 0;
                    if dtx {
                        route.jitter.reset_timing();
                    }
                    let pushed = route
                        .jitter
                        .push(h.seq, arrival_ms, (!dtx).then_some(payload));
                    if dtx {
                        route.jitter.reset_timing();
                    }
                    if pushed {
                        let stats = route.jitter.stats();
                        if stats.received == 1 {
                            tracing::info!(
                                stream_id = route.id,
                                seq = h.seq,
                                since_open_ms = route.opened_at.elapsed().as_millis(),
                                "First UDP microphone frame"
                            );
                        } else if stats.received.is_multiple_of(500) {
                            tracing::info!(
                                stream_id = route.id,
                                seq = h.seq,
                                received = stats.received,
                                missing = stats.missing,
                                dropped = stats.dropped,
                                "UDP microphone frames buffered"
                            );
                        }
                    }
                }
            }
        } else if bind && h.flags & AudioPacketHeader::SPEAKER != 0 {
            if let Some(route) = self
                .speaker
                .as_mut()
                .filter(|route| route.id == h.stream_id)
            {
                // UDP_BIND travels phone -> PC and therefore uses the uplink key even
                // when it names the downlink stream. No downlink nonce can be reused.
                if cipher.open(&mut route.bind_replay, bytes).is_ok() {
                    let speaker_changed = route.bind_peer(addr, now);
                    if speaker_changed || self.peer != Some(addr) {
                        tracing::info!(
                            %addr,
                            stream_id = h.stream_id,
                            bind,
                            "UDP speaker peer bound"
                        );
                    }
                    self.peer = Some(addr);
                }
            }
        }
    }
}

async fn run(
    socket: Arc<UdpSocket>,
    remote_ip: IpAddr,
    token: u32,
    keys: DirectionKeys,
    mut incoming: mpsc::UnboundedReceiver<PlaneCommand>,
    publish: watch::Sender<AudioStats>,
    (connection_id, events): (u64, mpsc::Sender<Internal>),
) {
    let started = Instant::now();
    let mut tick = tokio::time::interval(Duration::from_millis(5));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut routes = RouteState {
        mic: None,
        speaker: None,
        peer: None,
    };
    let mut stats = AudioStats::default();
    let mut buf = [0; 2048];
    let mut was_active = false;
    #[cfg(windows)]
    let (mut pacer, mut qos) = (None, None);
    loop {
        let active = routes.mic.is_some() || routes.speaker.is_some();
        if active != was_active {
            was_active = active;
            if active {
                tick.reset();
            } else {
                routes.peer = None;
            }
            #[cfg(windows)]
            {
                pacer = if active {
                    win_udp::Pacer::start()
                } else {
                    None
                };
                qos = if active {
                    routes
                        .peer
                        .and_then(|peer| win_udp::QosFlow::attach(&socket, peer))
                } else {
                    None
                };
            }
        }
        tokio::select! {
            biased;
            command = incoming.recv() => match command {
                Some(PlaneCommand::Mic(route)) => {
                    routes.mic = route;
                    routes.clear_peer_if_idle();
                    #[cfg(windows)]
                    if routes.peer.is_none() {
                        qos = None;
                    }
                    stats.mic_level = 0.0;
                    stats.jitter_ms = 0.0;
                    stats.loss_pct = 0.0;
                }
                Some(PlaneCommand::Speaker(route)) => {
                    routes.speaker = route;
                    routes.clear_peer_if_idle();
                    #[cfg(windows)]
                    if routes.peer.is_none() {
                        qos = None;
                    }
                    stats.speaker_level = 0.0;
                }
                Some(PlaneCommand::MicConfig(gain, gate, enabled)) => {
                    if let Some(mic) = &mut routes.mic {
                        mic.processor.configure(gain, gate, enabled);
                    }
                }
                None => break,
            },
            _ = async {
                #[cfg(windows)]
                if let Some(pacer) = &mut pacer {
                    if pacer.ticks.recv().await.is_some() {
                        return;
                    }
                }
                tick.tick().await;
            }, if active => {
                let now = Instant::now();
                if let Some(stream_id) = routes.mic.as_mut().and_then(|route| {
                    route.play(now, &mut stats).err().map(|_| route.id)
                }) {
                    routes.mic = None;
                    routes.clear_peer_if_idle();
                    stats.mic_level = 0.0;
                    let _ = events.send(Internal::MicStreamFailed(connection_id, stream_id)).await;
                }
                if let Some(stream_id) = routes.speaker.as_mut().and_then(|route| {
                    route.collect_capture(now).err().map(|_| route.id)
                }) {
                    routes.speaker = None;
                    routes.clear_peer_if_idle();
                    stats.speaker_level = 0.0;
                    let _ = events.send(Internal::SpeakerStreamFailed(connection_id, stream_id)).await;
                } else if let Some(route) = &mut routes.speaker {
                    if let Some(peer) = route.bound_peer {
                        let stream_id = route.id;
                        let mut sent_packets = route.sent_packets;
                        for (packet, level) in route.capture_packets(&keys.speaker, token, &mut stats) {
                            match socket.try_send_to(&packet, peer) {
                                Ok(_) => {
                                    sent_packets += 1;
                                    if sent_packets == 1 || sent_packets.is_multiple_of(500) {
                                        tracing::info!(
                                            stream_id, %peer, sent_packets, level, "UDP speaker packets sent"
                                        );
                                    }
                                }
                                Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {}
                                Err(err) => tracing::warn!(%err, "UDP speaker send failed"),
                            }
                        }
                        route.sent_packets = sent_packets;
                    }
                }
                publish.send_replace(stats);
            }
            packet = socket.recv_from(&mut buf) => {
                if let Ok((count, addr)) = packet {
                    if addr.ip() == remote_ip {
                        let now = Instant::now();
                        #[cfg(windows)]
                        let previous_peer = routes.peer;
                        routes.receive(
                            &buf[..count],
                            addr,
                            &keys.mic,
                            token,
                            now.saturating_duration_since(started).as_millis() as u64,
                            now,
                        );
                        #[cfg(windows)]
                        if routes.peer != previous_peer {
                            drop(qos.take());
                            qos = routes.peer.and_then(|peer| win_udp::QosFlow::attach(&socket, peer));
                        }
                    }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use wrenaudio_audio::InMemoryMockBackend;
    use wrenaudio_protocol::CodecPreset;

    #[test]
    fn closed_audio_channels_surface_as_stream_failures() {
        struct ClosedAudio;
        impl MicSink for ClosedAudio {
            fn push_frame(&mut self, _: &[i16]) -> Result<(), AudioError> {
                Err(AudioError::ChannelClosed)
            }
        }
        impl SpeakerSource for ClosedAudio {
            fn recv_frame(&mut self, _: Duration) -> Result<Option<Vec<i16>>, AudioError> {
                Err(AudioError::ChannelClosed)
            }
        }
        let config = AppConfig {
            codec_preset: CodecPreset::RawPcm5ms,
            ..AppConfig::default()
        };
        let backend = InMemoryMockBackend::default();
        let mut mic = MicRoute::open(&backend, "mock-render", &config, 1).unwrap();
        mic.sink = Box::new(ClosedAudio);
        for seq in 0..4 {
            mic.jitter.push(seq, u64::from(seq) * 5, Some(vec![0; 480]));
        }
        assert!(matches!(
            mic.play(mic.due, &mut AudioStats::default()),
            Err(AudioError::ChannelClosed)
        ));
        let mut speaker = SpeakerRoute::open_source(Box::new(ClosedAudio), &config, 2).unwrap();
        assert!(matches!(
            speaker.collect_capture(Instant::now()),
            Err(AudioError::ChannelClosed)
        ));
    }

    #[test]
    fn microphone_plays_every_frame_due_after_a_late_tick() {
        let backend = InMemoryMockBackend::default();
        let config = AppConfig {
            codec_preset: CodecPreset::RawPcm5ms,
            noise_suppression: false,
            ..AppConfig::default()
        };
        let mut route = MicRoute::open(&backend, "mock-render", &config, 1).unwrap();
        let mic = backend.microphone_frames();
        let mut stats = AudioStats::default();
        for seq in 0..8 {
            let sample = seq as i16 + 1;
            route.jitter.push(
                seq,
                u64::from(seq) * 5,
                Some(sample.to_le_bytes().repeat(240)),
            );
        }

        let late = route.due + Duration::from_millis(15);
        route.play(late, &mut stats).unwrap();

        let mut reference = MicProcessor::new(0.0, -55.0, false);
        for sample in 1..=4_i16 {
            let mut expected = vec![sample; 240];
            reference.process(&mut expected);
            assert_eq!(mic.try_recv().unwrap(), expected);
        }
        assert!(mic.try_recv().is_err());
        assert_eq!(route.due, late + Duration::from_millis(5));
    }

    #[test]
    fn speaker_preserves_every_frame_from_a_capture_batch() {
        let backend = InMemoryMockBackend::default();
        let config = AppConfig {
            codec_preset: CodecPreset::RawPcm5ms,
            ..AppConfig::default()
        };
        let mut route = SpeakerRoute::open(&backend, "mock-render", &config, 1).unwrap();
        let cipher = AudioPacketCipher::new(&[0; 32]);
        let mut stats = AudioStats::default();
        let mut replay = ReplayWindow::new();

        for seq in 0..8 {
            let sample = seq as i16 + 1;
            backend
                .queue_speaker_frame([sample, -sample].repeat(240))
                .unwrap();
        }

        route.collect_capture(Instant::now()).unwrap();
        let packets: Vec<_> = route.capture_packets(&cipher, 1, &mut stats).collect();
        assert_eq!(packets.len(), 8);
        for (seq, (packet, _)) in (0_u32..).zip(packets) {
            let (header, pcm) = cipher.open(&mut replay, &packet).unwrap();
            let sample = seq as i16 + 1;
            let stereo_sample = [sample.to_le_bytes(), (-sample).to_le_bytes()].concat();
            assert_eq!(header.seq, seq);
            assert_eq!(header.timestamp_samples, seq * 240);
            assert_eq!(pcm, stereo_sample.repeat(240));
        }
        assert!(route.packet(&cipher, 1, &mut stats).is_none());
    }

    #[test]
    fn microphone_recovers_a_gap_from_the_following_opus_packet() {
        struct TrackedCodec(Box<dyn AudioCodec>, Arc<AtomicUsize>);
        impl AudioCodec for TrackedCodec {
            fn encode_i16(&mut self, pcm: &[i16]) -> Result<Vec<u8>, AudioError> {
                self.0.encode_i16(pcm)
            }
            fn decode_i16(&mut self, packet: &[u8]) -> Result<Vec<i16>, AudioError> {
                self.0.decode_i16(packet)
            }
            fn decode_plc(&mut self) -> Result<Vec<i16>, AudioError> {
                self.0.decode_plc()
            }
            fn decode_fec(&mut self, packet: &[u8]) -> Result<Vec<i16>, AudioError> {
                self.1.fetch_add(1, Ordering::Relaxed);
                self.0.decode_fec(packet)
            }
            fn is_raw_pcm(&self) -> bool {
                self.0.is_raw_pcm()
            }
            fn preset(&self) -> CodecPreset {
                self.0.preset()
            }
        }
        let backend = InMemoryMockBackend::default();
        let config = AppConfig {
            noise_suppression: false,
            ..AppConfig::default()
        };
        assert_eq!(config.codec_preset, CodecPreset::Opus10ms);
        let mut route = MicRoute::open(&backend, "mock-render", &config, 1).unwrap();
        let fec_calls = Arc::new(AtomicUsize::new(0));
        route.codec = Box::new(TrackedCodec(route.codec, Arc::clone(&fec_calls)));
        let mic = backend.microphone_frames();
        let mut encoder = create_codec(config.codec_preset, 1).unwrap();
        let pcm: [i16; 480] = std::array::from_fn(|i| (7000.0 * (i as f32 * 0.08).sin()) as i16);
        for seq in 0..3 {
            let encoded = encoder.encode_i16(&pcm).unwrap();
            if seq != 1 {
                route.jitter.push(seq, u64::from(seq) * 10, Some(encoded));
            }
        }
        let mut stats = AudioStats::default();
        for _ in 0..3 {
            assert!(route.play_frame(&mut stats).unwrap());
            assert_eq!(mic.try_recv().unwrap().len(), 480);
        }
        assert_eq!(fec_calls.load(Ordering::Relaxed), 1);
        assert_eq!(route.jitter.stats().missing, 1);
        assert_eq!(route.jitter.stats().buffered_frames, 0);
    }

    #[test]
    fn speaker_keeps_its_sample_clock_through_quiet_passages() {
        let backend = InMemoryMockBackend::default();
        let mut route =
            SpeakerRoute::open(&backend, "mock-render", &AppConfig::default(), 1).unwrap();
        let cipher = AudioPacketCipher::new(&[0; 32]);
        let mut replay = ReplayWindow::new();
        let mut stats = AudioStats::default();
        for frame in 0..32 {
            let audible = frame == 31;
            route.pending.extend([if audible { 4000 } else { 0 }; 960]);
            let packet = route.packet(&cipher, 1, &mut stats).unwrap();
            let (header, payload) = cipher.open(&mut replay, &packet).unwrap();
            assert_eq!(header.seq, frame);
            assert_eq!(header.timestamp_samples, frame * 480);
            assert_eq!(header.flags & AudioPacketHeader::DTX_SILENCE, 0);
            assert!(!payload.is_empty());
        }
        assert!(route.pending.is_empty());
    }

    #[test]
    fn speaker_route_gates_on_own_bind_keeps_freshest_40ms_and_starts_at_seq_zero() {
        let backend = InMemoryMockBackend::default();
        let config = AppConfig {
            codec_preset: CodecPreset::RawPcm5ms,
            noise_suppression: false,
            ..AppConfig::default()
        };
        let mic = MicRoute::open(&backend, "mock-render", &config, 1).unwrap();
        let speaker = SpeakerRoute::open(&backend, "mock-render", &config, 2).unwrap();
        let mut routes = RouteState {
            mic: Some(Box::new(mic)),
            speaker: Some(Box::new(speaker)),
            peer: None,
        };
        let uplink = AudioPacketCipher::new(&[1; 32]);
        let downlink = AudioPacketCipher::new(&[2; 32]);
        let addr_a: SocketAddr = "127.0.0.1:41001".parse().unwrap();
        let addr_b: SocketAddr = "127.0.0.1:41002".parse().unwrap();
        let t0 = Instant::now();

        // Mic BIND sets routes.peer, but must NOT unlock speaker sending.
        let mic_bind = uplink
            .seal(
                AudioPacketHeader {
                    flags: AudioPacketHeader::RAW_PCM | AudioPacketHeader::BIND,
                    stream_id: 1,
                    seq: 0,
                    timestamp_samples: 0,
                    session_token_low32: 7,
                },
                &[],
            )
            .unwrap();
        routes.receive(&mic_bind, addr_a, &uplink, 7, 0, t0);
        assert_eq!(routes.peer, Some(addr_a));
        assert!(routes.speaker.as_ref().unwrap().bound_peer.is_none());

        // Capture 16 frames (80 ms) while unbound: only freshest 40 ms (8 frames) are kept, seq stays 0.
        let spk = routes.speaker.as_mut().unwrap();
        for i in 1..=16_i16 {
            backend.queue_speaker_frame([i, -i].repeat(240)).unwrap();
            spk.collect_capture(t0 + Duration::from_millis(u64::from(i as u16) * 5))
                .unwrap();
        }
        assert!(spk.bound_peer.is_none());
        assert_eq!(spk.seq, Some(0));
        assert_eq!(spk.timestamp, 0);
        assert_eq!(spk.pending.len(), 8 * 480);

        // Authenticated speaker BIND unlocks sending starting at seq 0 with freshest 8 frames (9..=16).
        let spk_bind = uplink
            .seal(
                AudioPacketHeader {
                    flags: AudioPacketHeader::SPEAKER
                        | AudioPacketHeader::RAW_PCM
                        | AudioPacketHeader::BIND,
                    stream_id: 2,
                    seq: 0,
                    timestamp_samples: 0,
                    session_token_low32: 7,
                },
                &[],
            )
            .unwrap();
        let bind_at = t0 + Duration::from_millis(85);
        routes.receive(&spk_bind, addr_a, &uplink, 7, 85, bind_at);
        let spk = routes.speaker.as_mut().unwrap();
        assert_eq!(spk.bound_peer, Some(addr_a));

        let mut stats = AudioStats::default();
        let mut replay = ReplayWindow::new();
        let packets: Vec<_> = spk.capture_packets(&downlink, 7, &mut stats).collect();
        assert_eq!(packets.len(), 8);
        for (idx, (packet, _)) in packets.into_iter().enumerate() {
            let (hdr, pcm) = downlink.open(&mut replay, &packet).unwrap();
            assert_eq!(hdr.seq, idx as u32);
            assert_eq!(hdr.timestamp_samples, idx as u32 * 240);
            let sample = idx as i16 + 9;
            let expected = [sample.to_le_bytes(), (-sample).to_le_bytes()]
                .concat()
                .repeat(240);
            assert_eq!(pcm, expected);
        }

        // Speaker BIND retry/rebind updates bound_peer and routes.peer.
        let spk_rebind = uplink
            .seal(
                AudioPacketHeader {
                    flags: AudioPacketHeader::SPEAKER
                        | AudioPacketHeader::RAW_PCM
                        | AudioPacketHeader::BIND,
                    stream_id: 2,
                    seq: 1,
                    timestamp_samples: 0,
                    session_token_low32: 7,
                },
                &[],
            )
            .unwrap();
        routes.receive(
            &spk_rebind,
            addr_b,
            &uplink,
            7,
            90,
            bind_at + Duration::from_millis(5),
        );
        assert_eq!(routes.speaker.as_ref().unwrap().bound_peer, Some(addr_b));
        assert_eq!(routes.peer, Some(addr_b));
    }

    #[test]
    fn speaker_route_expires_old_unbound_sound_after_delay() {
        let backend = InMemoryMockBackend::default();
        let config = AppConfig {
            codec_preset: CodecPreset::RawPcm5ms,
            ..AppConfig::default()
        };
        let mut route = SpeakerRoute::open(&backend, "mock-render", &config, 3).unwrap();
        let t0 = Instant::now();
        for _ in 0..4 {
            backend.queue_speaker_frame(vec![1111_i16; 480]).unwrap();
        }
        route.collect_capture(t0).unwrap();
        assert_eq!(route.pending.len(), 4 * 480);

        // After > 40 ms without fresh capture, old buffered sound expires before bind.
        let t_late = t0 + Duration::from_millis(100);
        route.bind_peer("127.0.0.1:41003".parse().unwrap(), t_late);
        assert!(route.pending.is_empty());

        backend.queue_speaker_frame(vec![2222_i16; 480]).unwrap();
        route.collect_capture(t_late).unwrap();
        let cipher = AudioPacketCipher::new(&[3; 32]);
        let mut replay = ReplayWindow::new();
        let mut stats = AudioStats::default();
        let packets: Vec<_> = route.capture_packets(&cipher, 9, &mut stats).collect();
        assert_eq!(packets.len(), 1);
        let (hdr, pcm) = cipher.open(&mut replay, &packets[0].0).unwrap();
        assert_eq!(hdr.seq, 0);
        assert_eq!(pcm, 2222_i16.to_le_bytes().repeat(480));
    }

    #[test]
    fn idle_transition_resets_stale_peer_so_new_mic_frame_binds_without_bind() {
        let backend = InMemoryMockBackend::default();
        let config = AppConfig {
            codec_preset: CodecPreset::RawPcm5ms,
            noise_suppression: false,
            ..AppConfig::default()
        };
        let cipher = AudioPacketCipher::new(&[4; 32]);
        let addr_old: SocketAddr = "127.0.0.1:41010".parse().unwrap();
        let addr_new: SocketAddr = "127.0.0.1:41011".parse().unwrap();
        let t0 = Instant::now();
        let mut routes = RouteState {
            mic: Some(Box::new(
                MicRoute::open(&backend, "mock-render", &config, 1).unwrap(),
            )),
            speaker: None,
            peer: None,
        };
        let old_bind = cipher
            .seal(
                AudioPacketHeader {
                    flags: AudioPacketHeader::RAW_PCM | AudioPacketHeader::BIND,
                    stream_id: 1,
                    seq: 0,
                    timestamp_samples: 0,
                    session_token_low32: 11,
                },
                &[],
            )
            .unwrap();
        routes.receive(&old_bind, addr_old, &cipher, 11, 0, t0);
        assert_eq!(routes.peer, Some(addr_old));

        // Transition to idle resets stale peer.
        routes.mic = None;
        routes.clear_peer_if_idle();
        assert!(routes.peer.is_none());

        // New mic route accepts an authenticated non-BIND packet from a new ephemeral port.
        routes.mic = Some(Box::new(
            MicRoute::open(&backend, "mock-render", &config, 2).unwrap(),
        ));
        let payload = 500_i16.to_le_bytes().repeat(240);
        let frame = cipher
            .seal(
                AudioPacketHeader {
                    flags: AudioPacketHeader::RAW_PCM,
                    stream_id: 2,
                    seq: 0,
                    timestamp_samples: 0,
                    session_token_low32: 11,
                },
                &payload,
            )
            .unwrap();
        routes.receive(
            &frame,
            addr_new,
            &cipher,
            11,
            10,
            t0 + Duration::from_millis(10),
        );
        assert_eq!(routes.peer, Some(addr_new));
        assert_eq!(routes.mic.as_ref().unwrap().jitter.stats().received, 1);
    }

    #[test]
    fn mic_steady_playout_tolerates_burst_at_late_tick_and_bounds_excess_latency() {
        let backend = InMemoryMockBackend::default();
        let config = AppConfig {
            codec_preset: CodecPreset::RawPcm5ms,
            noise_suppression: false,
            ..AppConfig::default()
        };
        let mut route = MicRoute::open(&backend, "mock-render", &config, 1).unwrap();
        let mic = backend.microphone_frames();
        let mut stats = AudioStats::default();
        let payload = 1000_i16.to_le_bytes().repeat(240);

        // Steady 5 ms playout: no drops, no missing frames.
        let mut seq = 0_u32;
        let mut now = route.due;
        for _ in 0..3 {
            route
                .jitter
                .push(seq, u64::from(seq) * 5, Some(payload.clone()));
            seq += 1;
        }
        for _ in 0..20 {
            route.play(now, &mut stats).unwrap();
            let _ = mic.try_recv();
            now += Duration::from_millis(5);
            route
                .jitter
                .push(seq, u64::from(seq) * 5, Some(payload.clone()));
            seq += 1;
        }
        assert_eq!(route.jitter.stats().dropped, 0);
        assert_eq!(route.jitter.stats().missing, 0);

        // Late tick (+35 ms, 7 frames owed) with a 12-frame (60 ms) arrival burst: catch-up plays before trim.
        let burst_at = u64::from(seq) * 5 + 35;
        for _ in 0..12 {
            route.jitter.push(seq, burst_at, Some(payload.clone()));
            seq += 1;
        }
        now += Duration::from_millis(35);
        route.play(now, &mut stats).unwrap();
        while mic.try_recv().is_ok() {}
        assert_eq!(route.jitter.stats().dropped, 0);
        assert_eq!(route.jitter.stats().missing, 0);
        assert!(route.jitter.buffered_span_ms() <= MIC_MAX_BUFFER_MS);

        // Excessive backlog (24 frames = 120 ms) when only 1 frame is due is trimmed to the 80 ms ceiling.
        let overload_at = burst_at + 5;
        for _ in 0..24 {
            route.jitter.push(seq, overload_at, Some(payload.clone()));
            seq += 1;
        }
        now = route.due;
        route.play(now, &mut stats).unwrap();
        assert!(route.jitter.stats().dropped > 0);
        assert!(route.jitter.buffered_span_ms() <= MIC_MAX_BUFFER_MS);
    }
}
