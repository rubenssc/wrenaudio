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
            jitter: AdaptiveJitterBuffer::new(frame_ms, frame_ms.max(15), 80),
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
        // A late timer wakeup owes the sink more than one codec frame.
        for _ in 0..16 {
            if now < self.due {
                return Ok(());
            }
            self.due += self.interval;
            if !self.play_frame(stats)? {
                break;
            }
        }
        if self.due <= now {
            self.due = now + self.interval;
        }
        Ok(())
    }

    fn play_frame(&mut self, stats: &mut AudioStats) -> Result<bool, AudioError> {
        let frame_ms = u32::from(self.codec.preset().frame_samples()) / 48;
        self.jitter
            .trim_excess(self.jitter.target_depth_ms().div_ceil(frame_ms) as usize + 4);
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
            pending: VecDeque::new(),
            sent_packets: 0,
        })
    }

    fn collect_capture(&mut self) -> Result<(), AudioError> {
        // A WASAPI wakeup can deliver several 5 ms chunks at once.
        for _ in 0..16 {
            match self.source.recv_frame(Duration::ZERO) {
                Ok(Some(frame)) => self.pending.extend(frame),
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
    fn receive(
        &mut self,
        bytes: &[u8],
        addr: SocketAddr,
        cipher: &AudioPacketCipher,
        token: u32,
        arrival_ms: u64,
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
        } else if bind {
            if let Some(route) = self
                .speaker
                .as_mut()
                .filter(|route| route.id == h.stream_id)
            {
                // UDP_BIND travels phone -> PC and therefore uses the uplink key even
                // when it names the downlink stream. No downlink nonce can be reused.
                if cipher.open(&mut route.bind_replay, bytes).is_ok() {
                    if self.peer != Some(addr) {
                        tracing::info!(%addr, stream_id = h.stream_id, bind, "UDP peer bound");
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
            command = incoming.recv() => match command {
                Some(PlaneCommand::Mic(route)) => {
                    routes.mic = route;
                    stats.mic_level = 0.0;
                    stats.jitter_ms = 0.0;
                    stats.loss_pct = 0.0;
                }
                Some(PlaneCommand::Speaker(route)) => {
                    routes.speaker = route;
                    stats.speaker_level = 0.0;
                }
                Some(PlaneCommand::MicConfig(gain, gate, enabled)) => {
                    if let Some(mic) = &mut routes.mic {
                        mic.processor.configure(gain, gate, enabled);
                    }
                }
                None => break,
            },
            packet = socket.recv_from(&mut buf) => {
                if let Ok((count, addr)) = packet {
                    if addr.ip() == remote_ip {
                        #[cfg(windows)]
                        let previous_peer = routes.peer;
                        routes.receive(&buf[..count], addr, &keys.mic, token, started.elapsed().as_millis() as u64);
                        #[cfg(windows)]
                        if routes.peer != previous_peer {
                            drop(qos.take());
                            qos = routes.peer.and_then(|peer| win_udp::QosFlow::attach(&socket, peer));
                        }
                    }
                }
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
                    stats.mic_level = 0.0;
                    let _ = events.send(Internal::MicStreamFailed(connection_id, stream_id)).await;
                }
                if let Some(stream_id) = routes.speaker.as_mut().and_then(|route| {
                    route.collect_capture().err().map(|_| route.id)
                }) {
                    routes.speaker = None;
                    stats.speaker_level = 0.0;
                    let _ = events.send(Internal::SpeakerStreamFailed(connection_id, stream_id)).await;
                } else if let Some(route) = &mut routes.speaker {
                    let stream_id = route.id;
                    let mut sent_packets = route.sent_packets;
                    for (packet, level) in route.capture_packets(&keys.speaker, token, &mut stats) {
                        let Some(peer) = routes.peer else { continue; };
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
                publish.send_replace(stats);
            }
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
            speaker.collect_capture(),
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

        route.collect_capture().unwrap();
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
}
