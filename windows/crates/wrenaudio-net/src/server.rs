use crate::{
    discovery::pairing_ipv4,
    handshake,
    udp::{AudioStats, MicRoute, PlaneCommand, SpeakerRoute, UdpPlane},
    AppConfig, ConfigStore, DiscoveryAdvertiser, NetError, OverrideMode, PairedPhone,
};
use rand::{rngs::OsRng, Rng};
use std::{
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    net::{tcp::OwnedWriteHalf, TcpListener, TcpStream, UdpSocket},
    sync::{mpsc, oneshot, watch, Semaphore},
    task::JoinHandle,
};
use wrenaudio_audio::{
    ActivityMonitorConfig, ActivityMonitorHandle, AudioBackend, AudioEndpointInfo, AudioError,
    EndpointFlow, SpeakerSource, StreamActivityEvent,
};
use wrenaudio_protocol::{ControlCipher, ControlMessage, IdentityKeypair, PairingUri, SessionKeys};

const PAIR_LIFETIME: Duration = Duration::from_secs(120);
pub(crate) const PAIR_APPROVAL_TIMEOUT: Duration = Duration::from_secs(45);

pub fn pair_verification_code(transcript: &[u8; 32]) -> String {
    format!(
        "{:02X}{:02X} {:02X}{:02X} {:02X}{:02X}",
        transcript[0], transcript[1], transcript[2], transcript[3], transcript[4], transcript[5]
    )
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ConnectionStatus {
    #[default]
    Offline,
    Listening,
    Connected {
        phone_id: String,
        phone_name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PairingStatus {
    pub uri: String,
    pub pin: String,
    pub remaining_seconds: u64,
    pub verification_code: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RuntimeSnapshot {
    pub connection: ConnectionStatus,
    pub pairing: Option<PairingStatus>,
    pub config: AppConfig,
    pub endpoints: Vec<AudioEndpointInfo>,
    pub pc_id: String,
    pub rtt_ms: Option<f64>,
    pub jitter_ms: f64,
    pub loss_pct: f64,
    pub mic_active: bool,
    pub speaker_active: bool,
    pub testing_speaker: bool,
    pub mic_level: f32,
    pub speaker_level: f32,
    pub phone_privacy_muted: bool,
    pub phone_battery_pct: Option<u8>,
    pub phone_charging: bool,
    pub phone_route: Option<String>,
    pub routing_note: Option<String>,
    pub last_error: Option<String>,
}

impl RuntimeSnapshot {
    pub fn speaker_disabled(&self, config: &AppConfig) -> bool {
        Routes::resolve(config, &self.endpoints).speaker_disabled()
    }

    pub fn resolved_audio_endpoints(&self, config: &AppConfig) -> [Option<&AudioEndpointInfo>; 4] {
        let routes = Routes::resolve(config, &self.endpoints);
        [
            routes.mic_render,
            routes.mic_capture,
            routes.speaker_render,
            routes.speaker_capture,
        ]
        .map(|id| {
            self.endpoints
                .iter()
                .find(|endpoint| Some(&endpoint.id) == id.as_ref())
        })
    }

    pub fn offline(config: AppConfig, last_error: Option<String>) -> Self {
        Self {
            connection: ConnectionStatus::Offline,
            pairing: None,
            config,
            endpoints: Vec::new(),
            pc_id: String::new(),
            rtt_ms: None,
            jitter_ms: 0.0,
            loss_pct: 0.0,
            mic_active: false,
            speaker_active: false,
            testing_speaker: false,
            mic_level: 0.0,
            speaker_level: 0.0,
            phone_privacy_muted: false,
            phone_battery_pct: None,
            phone_charging: false,
            phone_route: None,
            routing_note: None,
            last_error,
        }
    }
}

#[derive(Debug)]
pub enum AppCommand {
    StartPairing,
    ApprovePair(String),
    CancelPairing,
    SetMicOverride(OverrideMode),
    SetSpeakerOverride(OverrideMode),
    TestSpeakerTone,
    ApplyConfig(Box<AppConfig>),
    RefreshEndpoints,
    AutoConfigure,
    Revoke(String),
    Shutdown,
}

struct ToneSpeakerSource {
    started_at: Instant,
    position: usize,
}

impl ToneSpeakerSource {
    fn new(started_at: Instant) -> Self {
        Self {
            started_at,
            position: 0,
        }
    }

    fn frame_at(&mut self, now: Instant) -> Option<Vec<i16>> {
        const FRAME: usize = 240;
        const WARMUP: usize = 60 * FRAME;
        const TONE: usize = 200 * FRAME;
        if self.position >= WARMUP + TONE
            || now < self.started_at + Duration::from_millis((self.position / 48) as u64)
        {
            return None;
        }
        let mut samples = Vec::with_capacity(2 * FRAME);
        for index in self.position..self.position + FRAME {
            let sample = if index < WARMUP {
                0
            } else {
                let t = index - WARMUP;
                let fade = t.min(TONE - 1 - t).min(FRAME - 1) as f32 / (FRAME - 1) as f32;
                let phase = t as f32 * (std::f32::consts::TAU * 440.0 / 48_000.0);
                (phase.sin() * 8192.0 * fade).round() as i16
            };
            samples.extend([sample, sample]);
        }
        self.position += FRAME;
        Some(samples)
    }
}

impl SpeakerSource for ToneSpeakerSource {
    fn recv_frame(&mut self, _timeout: Duration) -> Result<Option<Vec<i16>>, AudioError> {
        Ok(self.frame_at(Instant::now()))
    }
}

pub struct WrenServer {
    tcp_addr: SocketAddr,
    udp_addr: SocketAddr,
    state: watch::Receiver<RuntimeSnapshot>,
    commands: mpsc::Sender<AppCommand>,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}

impl WrenServer {
    pub async fn bind(
        ip: IpAddr,
        config: AppConfig,
        identity: IdentityKeypair,
        backend: Arc<dyn AudioBackend>,
    ) -> Result<Self, NetError> {
        Self::start(ip, config, identity, backend, None).await
    }

    pub async fn bind_persisted(
        ip: IpAddr,
        config: AppConfig,
        identity: IdentityKeypair,
        backend: Arc<dyn AudioBackend>,
        store: ConfigStore,
    ) -> Result<Self, NetError> {
        Self::start(ip, config, identity, backend, Some(store)).await
    }

    async fn start(
        ip: IpAddr,
        mut config: AppConfig,
        identity: IdentityKeypair,
        backend: Arc<dyn AudioBackend>,
        store: Option<ConfigStore>,
    ) -> Result<Self, NetError> {
        config.normalize();
        let listener = TcpListener::bind(SocketAddr::new(ip, config.tcp_port)).await?;
        let socket = Arc::new(UdpSocket::bind(SocketAddr::new(ip, config.udp_port)).await?);
        let tcp_addr = listener.local_addr()?;
        let udp_addr = socket.local_addr()?;
        config.tcp_port = tcp_addr.port();
        config.udp_port = udp_addr.port();
        let mut snapshot = RuntimeSnapshot::offline(config, None);
        snapshot.connection = ConnectionStatus::Listening;
        snapshot.pc_id = identity.fingerprint_hex_16();
        let (publish, state) = watch::channel(snapshot.clone());
        let (commands, incoming) = mpsc::channel(64);
        let (bus, events) = mpsc::channel(64);
        let (stop, shutdown) = oneshot::channel();
        let (activity_tx, activity_rx) = crossbeam_channel::bounded(64);
        let mut actor = Actor {
            snapshot,
            store,
            backend,
            identity: Arc::new(identity),
            socket,
            tcp_addr,
            udp_addr,
            bus,
            publish,
            activity_tx,
            activity_rx,
            monitor: None,
            monitored: (None, None),
            advertising: None,
            pairing: None,
            connection: None,
            mic_demand: false,
            speaker_demand: false,
            speaker_volume: (1.0, false),
            test_tone_until: None,
            epoch: Instant::now(),
        };
        actor.refresh_endpoints();
        actor.restart_monitor();
        actor.refresh_advertising();
        actor.publish_snapshot();
        let task = tokio::spawn(actor.run(listener, incoming, events, shutdown));
        Ok(Self {
            tcp_addr,
            udp_addr,
            state,
            commands,
            stop: Some(stop),
            task: Some(task),
        })
    }

    pub fn tcp_addr(&self) -> SocketAddr {
        self.tcp_addr
    }
    pub fn udp_addr(&self) -> SocketAddr {
        self.udp_addr
    }
    pub fn state(&self) -> watch::Receiver<RuntimeSnapshot> {
        self.state.clone()
    }
    pub fn commands(&self) -> mpsc::Sender<AppCommand> {
        self.commands.clone()
    }

    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for WrenServer {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

pub(crate) struct PairOffer {
    pub nonce: u64,
    pub pin: String,
    pub name: String,
}

struct PendingPairApproval {
    phone: PairedPhone,
    verification_code: String,
    deadline: Instant,
    reply: oneshot::Sender<Result<(), NetError>>,
}

struct PairLease {
    offer: PairOffer,
    uri: String,
    expires: Instant,
    attempts: u8,
    pending: Option<PendingPairApproval>,
}

pub(crate) struct PendingSession {
    pub stream: TcpStream,
    pub remote: SocketAddr,
    pub phone_key: [u8; 32],
    pub token: u32,
    pub keys: SessionKeys,
}

pub(crate) enum Internal {
    PairOffer(oneshot::Sender<Option<PairOffer>>),
    CommitPair {
        nonce: u64,
        phone: PairedPhone,
        verification_code: String,
        reply: oneshot::Sender<Result<(), NetError>>,
    },
    Lookup([u8; 32], oneshot::Sender<bool>),
    Connected(Box<PendingSession>),
    Control(u64, ControlMessage),
    Disconnected(u64),
    MicStreamFailed(u64, u16),
    SpeakerStreamFailed(u64, u16),
}

struct Connection {
    id: u64,
    phone_key: [u8; 32],
    remote_ip: IpAddr,
    token: u32,
    keys: SessionKeys,
    writer: OwnedWriteHalf,
    cipher: ControlCipher,
    reader_task: JoinHandle<()>,
    plane: Option<UdpPlane>,
    mic_id: Option<u16>,
    speaker_id: Option<u16>,
    next_id: Option<u16>,
    last_ping: Instant,
    pending_ping: Option<(u64, Instant)>,
    audio_quality_control: bool,
}

impl Connection {
    fn new(pending: PendingSession, bus: mpsc::Sender<Internal>) -> Self {
        let PendingSession {
            stream,
            remote,
            phone_key,
            token,
            keys,
        } = pending;
        let id = OsRng.gen();
        let (mut reader, writer) = stream.into_split();
        let mut receive = ControlCipher::new(&keys.k_ctrl_s2c, &keys.k_ctrl_c2s);
        let reader_task = tokio::spawn(async move {
            while let Ok(message) = handshake::read_control(&mut reader, &mut receive).await {
                if bus.send(Internal::Control(id, message)).await.is_err() {
                    return;
                }
            }
            let _ = bus.send(Internal::Disconnected(id)).await;
        });
        let cipher = ControlCipher::new(&keys.k_ctrl_s2c, &keys.k_ctrl_c2s);
        Self {
            id,
            phone_key,
            remote_ip: remote.ip(),
            token,
            keys,
            writer,
            cipher,
            reader_task,
            plane: None,
            mic_id: None,
            speaker_id: None,
            next_id: Some(1),
            last_ping: Instant::now(),
            pending_ping: None,
            audio_quality_control: false,
        }
    }

    fn stream_id(&mut self) -> Result<u16, NetError> {
        let id = self
            .next_id
            .ok_or(NetError::Config("stream IDs exhausted; reconnect"))?;
        self.next_id = id.checked_add(1);
        Ok(id)
    }

    fn plane(&mut self, udp: &Arc<UdpSocket>, bus: &mpsc::Sender<Internal>) -> &UdpPlane {
        self.plane.get_or_insert_with(|| {
            UdpPlane::spawn(
                Arc::clone(udp),
                self.remote_ip,
                self.token,
                &self.keys,
                (self.id, bus.clone()),
            )
        })
    }

    async fn send(&mut self, message: ControlMessage) -> Result<(), NetError> {
        handshake::write_control(&mut self.writer, &mut self.cipher, &message).await
    }

    async fn stop_mic(&mut self) -> Result<(), NetError> {
        if let Some(stream_id) = self.mic_id.take() {
            if let Some(plane) = &self.plane {
                plane.send(PlaneCommand::Mic(None));
            }
            self.send(ControlMessage::StopMic { stream_id }).await?;
        }
        Ok(())
    }

    async fn stop_speaker(&mut self) -> Result<(), NetError> {
        if let Some(stream_id) = self.speaker_id.take() {
            if let Some(plane) = &self.plane {
                plane.send(PlaneCommand::Speaker(None));
            }
            self.send(ControlMessage::StopSpeaker { stream_id }).await?;
            tracing::info!(stream_id, "Sent StopSpeaker");
        }
        Ok(())
    }

    fn stop_idle_plane(&mut self) {
        if self.mic_id.is_none() && self.speaker_id.is_none() {
            self.plane = None;
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

#[derive(PartialEq, Eq)]
struct Routes {
    mic_render: Option<String>,
    mic_capture: Option<String>,
    speaker_render: Option<String>,
    speaker_capture: Option<String>,
}

impl Routes {
    fn resolve(config: &AppConfig, endpoints: &[AudioEndpointInfo]) -> Self {
        let valid = |opt: &Option<String>, flow: Option<EndpointFlow>| {
            opt.as_ref()
                .filter(|id| {
                    id.is_empty()
                        || endpoints
                            .iter()
                            .any(|e| e.id == **id && flow.is_none_or(|f| e.flow == f))
                })
                .cloned()
        };
        let first = |flow| {
            endpoints
                .iter()
                .find(|e| e.flow == flow && e.is_virtual_hint)
        };
        let mic_render = valid(&config.mic_render_endpoint_id, Some(EndpointFlow::Render))
            .or_else(|| first(EndpointFlow::Render).map(|e| e.id.clone()));
        let mic_capture = valid(&config.mic_capture_endpoint_id, Some(EndpointFlow::Capture))
            .or_else(|| first(EndpointFlow::Capture).map(|e| e.id.clone()));
        let other_render = |e: &&AudioEndpointInfo| {
            e.flow == EndpointFlow::Render && Some(&e.id) != mic_render.as_ref()
        };
        let speaker_render = valid(
            &config.speaker_render_endpoint_id,
            Some(EndpointFlow::Render),
        )
        .or_else(|| {
            endpoints
                .iter()
                .find(|e| other_render(e) && e.is_virtual_hint)
                .map(|e| e.id.clone())
        })
        .or_else(|| {
            endpoints
                .iter()
                .find(|e| other_render(e) && e.is_default)
                .map(|e| e.id.clone())
        })
        .or_else(|| {
            endpoints
                .iter()
                .find(|e| other_render(e) && e.channels <= 2)
                .map(|e| e.id.clone())
        })
        .or_else(|| endpoints.iter().find(other_render).map(|e| e.id.clone()))
        .or_else(|| mic_render.as_ref().filter(|id| !id.is_empty()).cloned());
        let speaker_capture =
            valid(&config.speaker_capture_endpoint_id, None).or_else(|| speaker_render.clone());
        Self {
            mic_render,
            mic_capture,
            speaker_render,
            speaker_capture,
        }
    }

    fn speaker_disabled(&self) -> bool {
        self.speaker_capture.as_deref() == Some("")
    }

    fn monitored_endpoints(&self) -> (Option<&str>, Option<&str>) {
        let mic = self
            .mic_capture
            .as_deref()
            .filter(|id| !id.is_empty() && self.mic_render.as_deref() != Some(""));
        let speaker = self
            .speaker_render
            .as_deref()
            .filter(|id| !id.is_empty() && !self.speaker_disabled());
        (mic, speaker)
    }

    fn shares_cable(&self) -> bool {
        self.speaker_capture
            .as_deref()
            .is_some_and(|id| !id.is_empty())
            && (self.mic_render == self.speaker_capture || self.mic_capture == self.speaker_capture)
    }
}

struct Actor {
    snapshot: RuntimeSnapshot,
    store: Option<ConfigStore>,
    backend: Arc<dyn AudioBackend>,
    identity: Arc<IdentityKeypair>,
    socket: Arc<UdpSocket>,
    tcp_addr: SocketAddr,
    udp_addr: SocketAddr,
    bus: mpsc::Sender<Internal>,
    publish: watch::Sender<RuntimeSnapshot>,
    activity_tx: crossbeam_channel::Sender<StreamActivityEvent>,
    activity_rx: crossbeam_channel::Receiver<StreamActivityEvent>,
    monitor: Option<ActivityMonitorHandle>,
    monitored: (Option<String>, Option<String>),
    advertising: Option<DiscoveryAdvertiser>,
    pairing: Option<PairLease>,
    connection: Option<Connection>,
    mic_demand: bool,
    speaker_demand: bool,
    speaker_volume: (f32, bool),
    test_tone_until: Option<Instant>,
    epoch: Instant,
}

impl Actor {
    async fn run(
        mut self,
        listener: TcpListener,
        mut incoming: mpsc::Receiver<AppCommand>,
        mut events: mpsc::Receiver<Internal>,
        mut shutdown: oneshot::Receiver<()>,
    ) {
        let handshakes = Arc::new(Semaphore::new(16));
        let mut tick = tokio::time::interval(Duration::from_millis(30));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            let result = tokio::select! {
                _ = &mut shutdown => break,
                command = incoming.recv() => {
                    match command {
                        Some(AppCommand::Shutdown) | None => break,
                        Some(command) => self.on_command(command).await,
                    }
                }
                event = events.recv() => match event {
                    Some(event) => self.on_internal(event).await,
                    None => break,
                },
                socket = listener.accept() => {
                    match socket {
                        Ok((stream, remote)) => {
                            if let Ok(permit) = Arc::clone(&handshakes).try_acquire_owned() {
                                let (identity, bus, udp) =
                                    (Arc::clone(&self.identity), self.bus.clone(), self.udp_addr.port());
                                tokio::spawn(async move {
                                    let _permit = permit;
                                    handshake::serve(stream, remote, identity, udp, bus).await;
                                });
                            }
                        }
                        Err(error) => {
                            tracing::warn!(%error, "TCP accept failed");
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    }
                    Ok(())
                }
                _ = tick.tick() => self.on_tick().await,
            };
            if let Err(error) = result {
                tracing::debug!(%error, "phone disconnected");
                self.disconnect();
            }
            self.publish_snapshot();
        }
        self.disconnect();
        self.pairing = None;
        self.snapshot.connection = ConnectionStatus::Offline;
        self.publish_snapshot();
    }

    fn refresh_advertising(&mut self) {
        self.advertising = None;
        if self.tcp_addr.ip().is_loopback() {
            return;
        }
        match DiscoveryAdvertiser::start(
            &self.snapshot.config.pc_name,
            &self.snapshot.pc_id,
            self.tcp_addr.port(),
            self.udp_addr.port(),
            self.tcp_addr.ip(),
        ) {
            Ok(ads) => self.advertising = Some(ads),
            Err(error) => tracing::warn!(%error, "mDNS unavailable"),
        }
    }

    fn refresh_endpoints(&mut self) {
        match self.backend.list_endpoints() {
            Ok(endpoints) => {
                for endpoint in &endpoints {
                    tracing::info!(
                        id = %endpoint.id, name = %endpoint.name, flow = ?endpoint.flow,
                        rate = endpoint.sample_rate, channels = endpoint.channels,
                        virtual_hint = endpoint.is_virtual_hint, default = endpoint.is_default,
                        "Windows audio endpoint"
                    );
                }
                self.snapshot.endpoints = endpoints;
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to enumerate Windows audio endpoints");
                self.snapshot.last_error = Some(error.to_string());
            }
        }
        let routes = self.routes();
        let endpoint_name = |id: Option<&str>| {
            self.snapshot
                .endpoints
                .iter()
                .find(|endpoint| Some(endpoint.id.as_str()) == id)
                .map(|endpoint| endpoint.name.as_str())
        };
        tracing::info!(
            mic_render = ?endpoint_name(routes.mic_render.as_deref()),
            mic_capture = ?endpoint_name(routes.mic_capture.as_deref()),
            speaker_render = ?endpoint_name(routes.speaker_render.as_deref()),
            speaker_capture = ?endpoint_name(routes.speaker_capture.as_deref()),
            "Resolved audio routes"
        );
    }

    fn restart_monitor(&mut self) {
        self.monitor = None;
        for _ in self.activity_rx.try_iter() {}
        let cfg = &self.snapshot.config;
        let routes = self.routes();
        let (mic, speaker) = routes.monitored_endpoints();
        let next_mic = mic.map(str::to_owned);
        let next_speaker = speaker.map(str::to_owned);
        let config = ActivityMonitorConfig {
            mic_capture_endpoint_id: next_mic.clone(),
            speaker_render_endpoint_id: next_speaker.clone(),
            mic_release_grace_ms: cfg.mic_idle_timeout_ms,
            speaker_silence_timeout_ms: cfg.speaker_idle_timeout_ms,
            ..ActivityMonitorConfig::default()
        };
        let started = self
            .backend
            .start_activity_monitor(config, self.activity_tx.clone());
        let ok = started.is_ok();
        reconcile_monitor_demand(
            &mut self.monitored,
            (next_mic, next_speaker),
            ok,
            &mut self.mic_demand,
            &mut self.speaker_demand,
        );
        match started {
            Ok(monitor) => self.monitor = Some(monitor),
            Err(error) => self.snapshot.last_error = Some(error.to_string()),
        }
    }

    fn routes(&self) -> Routes {
        Routes::resolve(&self.snapshot.config, &self.snapshot.endpoints)
    }

    fn disconnect(&mut self) {
        if let Some(conn) = &self.connection {
            let remote_ip = conn.writer.peer_addr().ok().map(|addr| addr.ip());
            tracing::info!(?remote_ip, "Phone disconnected");
        }
        self.connection = None;
        self.test_tone_until = None;
        self.snapshot.routing_note = None;
        self.snapshot.connection = ConnectionStatus::Listening;
        self.snapshot.rtt_ms = None;
        self.snapshot.phone_privacy_muted = false;
        self.snapshot.phone_battery_pct = None;
        self.snapshot.phone_charging = false;
        self.snapshot.phone_route = None;
    }

    fn publish_snapshot(&mut self) {
        self.snapshot.pairing = self.pairing.as_ref().map(|lease| {
            let ttl = lease.expires.saturating_duration_since(Instant::now());
            PairingStatus {
                uri: lease.uri.clone(),
                pin: lease.offer.pin.clone(),
                remaining_seconds: ttl.as_millis().div_ceil(1000) as u64,
                verification_code: lease
                    .pending
                    .as_ref()
                    .map(|pending| pending.verification_code.clone()),
            }
        });
        self.snapshot.mic_active = self.connection.as_ref().is_some_and(|c| c.mic_id.is_some());
        self.snapshot.speaker_active = self
            .connection
            .as_ref()
            .is_some_and(|c| c.speaker_id.is_some());
        self.snapshot.testing_speaker = self.test_tone_until.is_some();
        let stats = self
            .connection
            .as_ref()
            .and_then(|c| c.plane.as_ref())
            .map_or_else(AudioStats::default, UdpPlane::stats);
        self.snapshot.mic_level = if self.snapshot.mic_active {
            stats.mic_level
        } else {
            0.0
        };
        self.snapshot.speaker_level = if self.snapshot.speaker_active {
            stats.speaker_level
        } else {
            0.0
        };
        self.snapshot.jitter_ms = if self.snapshot.mic_active {
            stats.jitter_ms
        } else {
            0.0
        };
        self.snapshot.loss_pct = if self.snapshot.mic_active {
            stats.loss_pct
        } else {
            0.0
        };
        self.publish.send_if_modified(|current| {
            if *current == self.snapshot {
                return false;
            }
            current.clone_from(&self.snapshot);
            true
        });
    }

    fn new_pairing(&mut self) {
        let mut ip = self.tcp_addr.ip();
        if ip.is_unspecified() {
            let Some(lan_ip) = pairing_ipv4() else {
                self.pairing = None;
                self.snapshot.last_error =
                    Some("No usable LAN IPv4 address for pairing. Connect this PC to the local network and try again.".into());
                return;
            };
            ip = IpAddr::V4(lan_ip);
        }
        self.snapshot.last_error = None;
        let pin = format!("{:06}", OsRng.gen_range(0..1_000_000));
        let name = self.snapshot.config.pc_name.clone();
        let uri = PairingUri {
            ip,
            port: self.tcp_addr.port(),
            pk: self.identity.public_key(),
            pin: pin.clone(),
            name: name.clone(),
        }
        .to_string();
        self.pairing = Some(PairLease {
            uri,
            offer: PairOffer {
                nonce: OsRng.gen(),
                pin,
                name,
            },
            expires: Instant::now() + PAIR_LIFETIME,
            attempts: 0,
            pending: None,
        });
    }

    fn save(&mut self, config: AppConfig) -> Result<(), NetError> {
        if let Some(store) = &self.store {
            store.save_config(&config)?;
        }
        self.snapshot.config = config;
        Ok(())
    }

    async fn stop_changed_routes(&mut self, old_routes: &Routes) -> Result<(), NetError> {
        let new_routes = self.routes();
        if *old_routes == new_routes {
            return Ok(());
        }
        if let Some(conn) = &mut self.connection {
            if old_routes.mic_render != new_routes.mic_render {
                conn.stop_mic().await?;
            }
            if old_routes.speaker_capture != new_routes.speaker_capture
                && self.test_tone_until.is_none()
            {
                conn.stop_speaker().await?;
            }
        }
        Ok(())
    }

    async fn on_command(&mut self, command: AppCommand) -> Result<(), NetError> {
        if matches!(command, AppCommand::StartPairing) {
            self.new_pairing();
            return Ok(());
        }
        if let AppCommand::ApprovePair(code) = command {
            let now = Instant::now();
            let Some(lease) = self.pairing.as_mut() else {
                return Ok(());
            };
            if now >= lease.expires {
                self.pairing = None;
                return Ok(());
            }
            let Some(pending) = lease.pending.as_ref() else {
                return Ok(());
            };
            if now >= pending.deadline || pending.reply.is_closed() {
                lease.pending = None;
                return Ok(());
            }
            if pending.verification_code != code {
                return Ok(());
            }
            let Some(pending) = lease.pending.take() else {
                return Ok(());
            };
            let mut next = self.snapshot.config.clone();
            next.paired_phones
                .retain(|existing| existing.id != pending.phone.id);
            next.paired_phones.push(pending.phone);
            let result = self.save(next);
            if result.is_ok() {
                self.pairing = None;
            }
            let _ = pending.reply.send(result);
            return Ok(());
        }
        if matches!(command, AppCommand::CancelPairing) {
            self.pairing = None;
            return Ok(());
        }
        if matches!(command, AppCommand::RefreshEndpoints) {
            self.snapshot.last_error = None;
            let old_routes = self.routes();
            self.refresh_endpoints();
            self.restart_monitor();
            self.stop_changed_routes(&old_routes).await?;
            return self.reconcile().await;
        }
        let old = self.snapshot.config.clone();
        let mut next = old.clone();
        let old_routes = self.routes();
        let auto_configure = matches!(command, AppCommand::AutoConfigure);
        match command {
            AppCommand::AutoConfigure => {
                next.mic_render_endpoint_id = None;
                next.mic_capture_endpoint_id = None;
                next.speaker_render_endpoint_id = None;
                next.speaker_capture_endpoint_id = None;
                if old.mic_render_endpoint_id.as_deref() == Some("")
                    && next.mic_override == OverrideMode::Muted
                {
                    next.mic_override = OverrideMode::Auto;
                }
                if old_routes.speaker_disabled() && next.speaker_override == OverrideMode::Muted {
                    next.speaker_override = OverrideMode::Auto;
                }
            }
            AppCommand::TestSpeakerTone => {
                if old_routes.speaker_disabled() {
                    return Ok(());
                }
                let Some(conn) = &mut self.connection else {
                    self.snapshot.last_error =
                        Some("Connect a phone before testing speaker.".into());
                    return Ok(());
                };
                conn.stop_speaker().await?;
                self.snapshot.last_error = None;
                self.test_tone_until = Some(Instant::now() + Duration::from_millis(1400));
                return self.reconcile().await;
            }
            AppCommand::SetMicOverride(mode) => next.mic_override = mode,
            AppCommand::SetSpeakerOverride(mode) => next.speaker_override = mode,
            AppCommand::ApplyConfig(config) => {
                next = *config;
                next.paired_phones.clone_from(&old.paired_phones);
                next.tcp_port = old.tcp_port;
                next.udp_port = old.udp_port;
                next.normalize();
            }
            AppCommand::Revoke(id) => next.paired_phones.retain(|phone| phone.id != id),
            _ => return Ok(()),
        }
        self.snapshot.last_error = None;
        if let Err(error) = self.save(next.clone()) {
            self.snapshot.last_error = Some(error.to_string());
            return Ok(());
        }
        if old.pc_name != next.pc_name {
            self.refresh_advertising();
        }
        if auto_configure {
            self.refresh_endpoints();
        }
        if old_routes.monitored_endpoints() != self.routes().monitored_endpoints()
            || old.mic_idle_timeout_ms != next.mic_idle_timeout_ms
            || old.speaker_idle_timeout_ms != next.speaker_idle_timeout_ms
        {
            self.restart_monitor();
        }
        if self
            .connection
            .as_ref()
            .is_some_and(|c| self.phone(c.phone_key).is_none())
        {
            self.disconnect();
            return Ok(());
        }
        if let Some(conn) = &mut self.connection {
            let codec_changed = old.codec_preset != next.codec_preset;
            if codec_changed {
                conn.stop_mic().await?;
                conn.stop_speaker().await?;
            }
            if codec_changed && conn.audio_quality_control {
                conn.send(ControlMessage::AudioQuality {
                    codec: next.codec_preset,
                })
                .await?;
            }
            if (old.mic_gain_db, old.noise_suppression, old.noise_gate_db)
                != (next.mic_gain_db, next.noise_suppression, next.noise_gate_db)
            {
                conn.send(ControlMessage::SetMicConfig {
                    gain_db: 0.0,
                    noise_suppression: next.noise_suppression,
                    noise_gate_db: next.noise_gate_db,
                })
                .await?;
                if let Some(plane) = &conn.plane {
                    plane.send(PlaneCommand::MicConfig(
                        next.mic_gain_db,
                        next.noise_gate_db,
                        next.noise_suppression,
                    ));
                }
            }
            if let Some((volume, muted)) = sync_volume_update(
                old.sync_speaker_volume,
                next.sync_speaker_volume,
                self.speaker_volume,
                self.test_tone_until.is_some(),
            ) {
                conn.send(ControlMessage::SetSpeakerVolume { volume, muted })
                    .await?;
            }
        }
        self.stop_changed_routes(&old_routes).await?;
        self.reconcile().await
    }

    fn phone(&self, key: [u8; 32]) -> Option<&PairedPhone> {
        self.snapshot
            .config
            .paired_phones
            .iter()
            .find(|phone| phone.public_key() == Some(key))
    }

    async fn on_internal(&mut self, event: Internal) -> Result<(), NetError> {
        match event {
            Internal::PairOffer(reply) => {
                let offer = self.pairing.as_mut().filter(|lease| {
                    Instant::now() < lease.expires && lease.attempts < 8 && lease.pending.is_none()
                });
                let _ = reply.send(offer.map(|lease| {
                    lease.attempts += 1;
                    PairOffer {
                        nonce: lease.offer.nonce,
                        pin: lease.offer.pin.clone(),
                        name: lease.offer.name.clone(),
                    }
                }));
            }
            Internal::CommitPair {
                nonce,
                phone,
                verification_code,
                reply,
            } => {
                let now = Instant::now();
                if let Some(lease) = self.pairing.as_mut().filter(|lease| {
                    lease.offer.nonce == nonce
                        && now < lease.expires
                        && lease.pending.is_none()
                        && !reply.is_closed()
                }) {
                    lease.pending = Some(PendingPairApproval {
                        phone,
                        verification_code,
                        deadline: now + PAIR_APPROVAL_TIMEOUT,
                        reply,
                    });
                } else {
                    let _ = reply.send(Err(NetError::PairingUnavailable));
                }
            }
            Internal::Lookup(key, reply) => {
                let _ = reply.send(self.phone(key).is_some());
            }
            Internal::Connected(pending) => {
                if self
                    .connection
                    .as_ref()
                    .is_some_and(|conn| conn.phone_key == pending.phone_key)
                {
                    self.disconnect();
                }
                if self.connection.is_none() {
                    if let Some(phone) = self.phone(pending.phone_key) {
                        let conn = Connection::new(*pending, self.bus.clone());
                        let remote_ip = conn.writer.peer_addr().ok().map(|addr| addr.ip());
                        tracing::info!(phone = %phone.name, ?remote_ip, "Phone connected and authenticated");
                        self.snapshot.connection = ConnectionStatus::Connected {
                            phone_id: phone.id.clone(),
                            phone_name: phone.name.clone(),
                        };
                        self.connection = Some(conn);
                        self.reconcile().await?;
                    }
                }
            }
            Internal::Disconnected(id) => {
                if self.connection.as_ref().is_some_and(|conn| conn.id == id) {
                    self.disconnect();
                }
            }
            Internal::MicStreamFailed(id, stream_id) => {
                if let Some(conn) = self
                    .connection
                    .as_mut()
                    .filter(|conn| conn.id == id && conn.mic_id == Some(stream_id))
                {
                    conn.stop_mic().await?;
                    self.reconcile().await?;
                }
            }
            Internal::SpeakerStreamFailed(id, stream_id) => {
                if let Some(conn) = self
                    .connection
                    .as_mut()
                    .filter(|conn| conn.id == id && conn.speaker_id == Some(stream_id))
                {
                    conn.stop_speaker().await?;
                    self.reconcile().await?;
                }
            }
            Internal::Control(id, message) => {
                let Some(conn) = self.connection.as_mut().filter(|conn| conn.id == id) else {
                    return Ok(());
                };
                match message {
                    ControlMessage::Ping { timestamp_ms } => {
                        conn.send(ControlMessage::Pong { timestamp_ms }).await?;
                    }
                    ControlMessage::Pong { timestamp_ms } => {
                        if let Some((_, sent)) =
                            conn.pending_ping.filter(|(seq, _)| *seq == timestamp_ms)
                        {
                            self.snapshot.rtt_ms = Some(sent.elapsed().as_secs_f64() * 1000.0);
                            conn.pending_ping = None;
                        }
                    }
                    ControlMessage::PhoneState {
                        privacy_muted,
                        battery_pct,
                        charging,
                        route,
                        audio_quality_control,
                        ..
                    } => {
                        self.snapshot.phone_privacy_muted = privacy_muted;
                        self.snapshot.phone_battery_pct = Some(battery_pct);
                        self.snapshot.phone_charging = charging;
                        self.snapshot.phone_route = Some(route);
                        if audio_quality_control && !conn.audio_quality_control {
                            conn.audio_quality_control = true;
                            conn.send(ControlMessage::AudioQuality {
                                codec: self.snapshot.config.codec_preset,
                            })
                            .await?;
                        }
                    }
                    ControlMessage::SetAudioQuality { codec }
                        if conn.audio_quality_control
                            && codec != self.snapshot.config.codec_preset =>
                    {
                        tracing::info!(?codec, "Phone requested audio quality");
                        let mut config = self.snapshot.config.clone();
                        config.codec_preset = codec;
                        self.on_command(AppCommand::ApplyConfig(Box::new(config)))
                            .await?;
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    async fn on_tick(&mut self) -> Result<(), NetError> {
        let now = Instant::now();
        if self
            .pairing
            .as_ref()
            .is_some_and(|lease| now >= lease.expires)
        {
            self.pairing = None;
        } else if let Some(lease) = self.pairing.as_mut() {
            if lease
                .pending
                .as_ref()
                .is_some_and(|pending| now >= pending.deadline || pending.reply.is_closed())
            {
                lease.pending = None;
            }
        }
        let mut changed = false;
        if self
            .test_tone_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.test_tone_until = None;
            if let Some(conn) = &mut self.connection {
                conn.stop_speaker().await?;
            }
            changed = true;
        }
        while let Ok(event) = self.activity_rx.try_recv() {
            match event {
                StreamActivityEvent::EndpointsChanged => {
                    let old_routes = self.routes();
                    self.refresh_endpoints();
                    self.restart_monitor();
                    self.stop_changed_routes(&old_routes).await?;
                    changed = true;
                }
                StreamActivityEvent::MicDemand(demand) => {
                    changed |= self.mic_demand != demand;
                    self.mic_demand = demand;
                }
                StreamActivityEvent::SpeakerDemand(demand) => {
                    changed |= self.speaker_demand != demand;
                    self.speaker_demand = demand;
                }
                StreamActivityEvent::SpeakerVolume { volume, muted } => {
                    self.speaker_volume = (volume, muted);
                    if self.snapshot.config.sync_speaker_volume && self.test_tone_until.is_none() {
                        if let Some(conn) = &mut self.connection {
                            conn.send(ControlMessage::SetSpeakerVolume { volume, muted })
                                .await?;
                        }
                    }
                }
            }
        }
        if changed {
            self.reconcile().await?;
        }
        if let Some(conn) = &mut self.connection {
            let streaming = conn.mic_id.is_some() || conn.speaker_id.is_some();
            let interval = Duration::from_secs(if streaming { 5 } else { 45 });
            if let Some((_, sent)) = conn.pending_ping {
                if sent.elapsed() >= Duration::from_secs(90) {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "no Pong received").into());
                }
            } else if conn.last_ping.elapsed() >= interval {
                let timestamp_ms = self.epoch.elapsed().as_millis() as u64;
                conn.send(ControlMessage::Ping { timestamp_ms }).await?;
                conn.last_ping = Instant::now();
                conn.pending_ping = Some((timestamp_ms, conn.last_ping));
            }
        }
        Ok(())
    }

    async fn reconcile(&mut self) -> Result<(), NetError> {
        let routes = self.routes();
        let cfg = &self.snapshot.config;
        let Some(conn) = &mut self.connection else {
            return Ok(());
        };
        let testing_speaker = self.test_tone_until.is_some();
        let mut mic =
            routes.mic_render.as_deref() != Some("") && cfg.mic_override.permits(self.mic_demand);
        let mut speaker = !routes.speaker_disabled()
            && (testing_speaker || cfg.speaker_override.permits(self.speaker_demand));
        self.snapshot.routing_note = None;
        if !testing_speaker && mic && speaker && routes.shares_cable() {
            // A single virtual cable must not send the received microphone back to the phone.
            if cfg.speaker_override == OverrideMode::ForceOn
                && cfg.mic_override == OverrideMode::Auto
            {
                mic = false;
            } else {
                speaker = false;
                self.snapshot.routing_note = Some(
                    "Single virtual cable is in use by Microphone. Mute Mic, set Speaker to Force On, or choose your PC playback device as Speaker Render.".into(),
                );
            }
        }
        tracing::info!(
            mic_demand = self.mic_demand, speaker_demand = self.speaker_demand,
            mic_level = self.snapshot.mic_level, speaker_level = self.snapshot.speaker_level,
            mic_override = ?cfg.mic_override, speaker_override = ?cfg.speaker_override,
            mic_active = conn.mic_id.is_some(), speaker_active = conn.speaker_id.is_some(),
            mic_requested = mic, speaker_requested = speaker, testing_speaker,
            "Reconciled audio stream demand"
        );
        if !mic {
            conn.stop_mic().await?;
        }
        if !speaker {
            conn.stop_speaker().await?;
        }
        if mic && conn.mic_id.is_none() {
            let id = conn.stream_id()?;
            let opened = routes
                .mic_render
                .as_deref()
                .ok_or(NetError::Config("select a Mic Render endpoint"))
                .and_then(|ep| MicRoute::open(self.backend.as_ref(), ep, cfg, id));
            match opened {
                Ok(route) => {
                    conn.plane(&self.socket, &self.bus)
                        .send(PlaneCommand::Mic(Some(Box::new(route))));
                    conn.send(ControlMessage::StartMic {
                        stream_id: id,
                        codec: cfg.codec_preset,
                        noise_suppression: cfg.noise_suppression,
                        gain_db: 0.0,
                    })
                    .await?;
                    tracing::info!(stream_id = id, codec = ?cfg.codec_preset, "Sent StartMic");
                    conn.mic_id = Some(id);
                }
                Err(error) => {
                    tracing::warn!(%error, "Failed to open microphone stream");
                    self.snapshot.last_error = Some(error.to_string());
                }
            }
        }
        if speaker && conn.speaker_id.is_none() {
            let id = conn.stream_id()?;
            let endpoint = routes.speaker_capture.as_deref();
            let opened = if testing_speaker {
                SpeakerRoute::open_source(Box::new(ToneSpeakerSource::new(Instant::now())), cfg, id)
            } else {
                endpoint
                    .ok_or(NetError::Config(
                        "select a Speaker Capture or Render endpoint",
                    ))
                    .and_then(|ep| SpeakerRoute::open(self.backend.as_ref(), ep, cfg, id))
            };
            match opened {
                Ok(route) => {
                    conn.plane(&self.socket, &self.bus)
                        .send(PlaneCommand::Speaker(Some(Box::new(route))));
                    let (volume, muted) = if testing_speaker {
                        (0.8, false)
                    } else if cfg.sync_speaker_volume {
                        self.speaker_volume
                    } else {
                        (1.0, false)
                    };
                    conn.send(ControlMessage::StartSpeaker {
                        stream_id: id,
                        codec: cfg.codec_preset,
                        volume,
                        muted,
                    })
                    .await?;
                    conn.speaker_id = Some(id);
                    tracing::info!(
                        stream_id = id, endpoint = ?endpoint.filter(|_| !testing_speaker), volume, muted,
                        codec = ?cfg.codec_preset, testing_speaker, "Sent StartSpeaker"
                    );
                    if testing_speaker {
                        tracing::info!(stream_id = id, "Started 440 Hz speaker test tone");
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, testing_speaker, "Failed to open speaker stream");
                    self.snapshot.last_error = Some(error.to_string());
                }
            }
        }
        conn.stop_idle_plane();
        Ok(())
    }
}

fn reconcile_monitor_demand(
    monitored: &mut (Option<String>, Option<String>),
    next: (Option<String>, Option<String>),
    monitor_started: bool,
    mic_demand: &mut bool,
    speaker_demand: &mut bool,
) {
    if !monitor_started {
        *mic_demand = false;
        *speaker_demand = false;
        *monitored = (None, None);
        return;
    }
    if monitored.0 != next.0 || next.0.is_none() {
        *mic_demand = false;
    }
    if monitored.1 != next.1 || next.1.is_none() {
        *speaker_demand = false;
    }
    *monitored = next;
}

fn sync_volume_update(
    old_sync: bool,
    new_sync: bool,
    speaker_volume: (f32, bool),
    testing_speaker: bool,
) -> Option<(f32, bool)> {
    if old_sync == new_sync || testing_speaker {
        return None;
    }
    Some(if new_sync {
        speaker_volume
    } else {
        (1.0, false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route_test_endpoint(
        id: &str,
        flow: EndpointFlow,
        is_virtual_hint: bool,
        is_default: bool,
    ) -> AudioEndpointInfo {
        AudioEndpointInfo {
            id: id.into(),
            name: id.into(),
            flow,
            sample_rate: 48_000,
            channels: 2,
            is_virtual_hint,
            is_default,
        }
    }

    #[test]
    fn automatic_speaker_render_prefers_windows_default_playback_to_avoid_cable_conflict() {
        let endpoints = [
            route_test_endpoint("CABLE Input", EndpointFlow::Render, true, false),
            route_test_endpoint("CABLE Output", EndpointFlow::Capture, true, false),
            route_test_endpoint("HDMI", EndpointFlow::Render, false, true),
        ];
        let routes = Routes::resolve(&AppConfig::default(), &endpoints);
        assert_eq!(routes.mic_render.as_deref(), Some("CABLE Input"));
        assert_eq!(routes.mic_capture.as_deref(), Some("CABLE Output"));
        assert_eq!(routes.speaker_render.as_deref(), Some("HDMI"));
        assert_eq!(routes.speaker_capture.as_deref(), Some("HDMI"));
        assert!(!routes.shares_cable());
    }

    #[test]
    fn automatic_route_ignores_non_cable_virtual_devices_and_preserves_manual_and_two_cable() {
        let cable_in = "CABLE Input (VB-Audio Virtual Cable)";
        let cable_out = "CABLE Output (VB-Audio Virtual Cable)";
        let endpoints = [
            route_test_endpoint("Virtual Speakers", EndpointFlow::Render, false, false),
            route_test_endpoint("HDMI", EndpointFlow::Render, false, true),
            route_test_endpoint(cable_in, EndpointFlow::Render, true, false),
            route_test_endpoint(cable_out, EndpointFlow::Capture, true, false),
            route_test_endpoint("Virtual Mic", EndpointFlow::Capture, false, false),
        ];
        let auto = Routes::resolve(&AppConfig::default(), &endpoints);
        assert_eq!(auto.mic_render.as_deref(), Some(cable_in));
        assert_eq!(auto.mic_capture.as_deref(), Some(cable_out));
        assert_eq!(auto.speaker_render.as_deref(), Some("HDMI"));
        assert_eq!(auto.speaker_capture.as_deref(), Some("HDMI"));
        assert!(!auto.shares_cable());

        let manual = Routes::resolve(
            &AppConfig {
                mic_capture_endpoint_id: Some("Virtual Mic".into()),
                speaker_render_endpoint_id: Some("Virtual Speakers".into()),
                ..AppConfig::default()
            },
            &endpoints,
        );
        assert_eq!(manual.mic_render.as_deref(), Some(cable_in));
        assert_eq!(manual.mic_capture.as_deref(), Some("Virtual Mic"));
        assert_eq!(manual.speaker_render.as_deref(), Some("Virtual Speakers"));
        assert_eq!(manual.speaker_capture.as_deref(), Some("Virtual Speakers"));

        let cable_b = "CABLE-A Input (VB-Audio Cable A)";
        let two_cables = [
            route_test_endpoint("Virtual Speakers", EndpointFlow::Render, false, false),
            route_test_endpoint("HDMI", EndpointFlow::Render, false, true),
            route_test_endpoint(cable_in, EndpointFlow::Render, true, false),
            route_test_endpoint(cable_out, EndpointFlow::Capture, true, false),
            route_test_endpoint(cable_b, EndpointFlow::Render, true, false),
        ];
        let dual = Routes::resolve(&AppConfig::default(), &two_cables);
        assert_eq!(dual.mic_render.as_deref(), Some(cable_in));
        assert_eq!(dual.mic_capture.as_deref(), Some(cable_out));
        assert_eq!(dual.speaker_render.as_deref(), Some(cable_b));
        assert_eq!(dual.speaker_capture.as_deref(), Some(cable_b));
    }

    #[test]
    fn missing_saved_speaker_falls_back_to_automatic() {
        let endpoints = [
            route_test_endpoint("CABLE Input", EndpointFlow::Render, true, false),
            route_test_endpoint("HDMI", EndpointFlow::Render, false, true),
        ];
        let config = AppConfig {
            speaker_render_endpoint_id: Some("unplugged USB headset".into()),
            ..AppConfig::default()
        };
        let routes = Routes::resolve(&config, &endpoints);
        assert_eq!(routes.speaker_render.as_deref(), Some("HDMI"));
        assert_eq!(routes.speaker_capture.as_deref(), Some("HDMI"));
    }

    #[test]
    fn disabled_routes_are_not_monitored_and_capture_override_takes_precedence() {
        let endpoints = [
            route_test_endpoint("CABLE Output", EndpointFlow::Capture, true, false),
            route_test_endpoint("HDMI", EndpointFlow::Render, false, true),
        ];
        let mut config = AppConfig {
            mic_render_endpoint_id: Some(String::new()),
            speaker_capture_endpoint_id: Some(String::new()),
            ..AppConfig::default()
        };
        let routes = Routes::resolve(&config, &endpoints);
        assert!(routes.speaker_disabled());
        assert_eq!(routes.monitored_endpoints(), (None, None));

        config.speaker_render_endpoint_id = Some(String::new());
        config.speaker_capture_endpoint_id = None;
        assert!(Routes::resolve(&config, &endpoints).speaker_disabled());

        config.speaker_capture_endpoint_id = Some("CABLE Output".into());
        let routes = Routes::resolve(&config, &endpoints);
        assert!(!routes.speaker_disabled());
        assert_eq!(routes.monitored_endpoints(), (None, None));
    }

    #[test]
    fn automatic_speaker_render_uses_multichannel_alternative_before_sharing_mic_cable() {
        let render = |name: &str, channels, is_virtual_hint| AudioEndpointInfo {
            id: name.into(),
            name: name.into(),
            flow: EndpointFlow::Render,
            sample_rate: 48_000,
            channels,
            is_virtual_hint,
            is_default: false,
        };
        let stereo = "CABLE Input (VB-Audio Virtual Cable)";
        let endpoints = [
            render("CABLE In 16ch (VB-Audio Virtual Cable)", 16, false),
            render(stereo, 2, true),
        ];
        let routes = Routes::resolve(&AppConfig::default(), &endpoints);
        assert_eq!(routes.mic_render.as_deref(), Some(stereo));
        assert_eq!(
            routes.speaker_render.as_deref(),
            Some("CABLE In 16ch (VB-Audio Virtual Cable)")
        );
        assert_eq!(routes.speaker_capture, routes.speaker_render);
        assert!(!routes.shares_cable());
    }

    #[test]
    fn test_tone_has_silence_then_one_second_of_faded_stereo() {
        let start = Instant::now();
        let mut source = ToneSpeakerSource::new(start);
        for index in 0..260 {
            let now = start + Duration::from_millis(index * 5);
            let frame = source.frame_at(now).unwrap();
            assert!(source.frame_at(now).is_none());
            assert_eq!(frame.len(), 480);
            assert!(frame
                .as_chunks::<2>()
                .0
                .iter()
                .all(|pair| pair[0] == pair[1]));
            if index < 60 {
                assert!(frame.iter().all(|&sample| sample == 0));
            } else {
                assert!(frame.iter().any(|&sample| sample != 0));
            }
            if index == 60 {
                assert_eq!(frame[0], 0);
            }
            if index == 259 {
                assert_eq!(frame[479], 0);
            }
        }
        assert!(source
            .frame_at(start + Duration::from_millis(1300))
            .is_none());
    }

    #[test]
    fn monitor_restart_clears_changed_or_failed_demand_and_preserves_unchanged_routes() {
        let mut monitored = (Some("mic-a".into()), Some("spk-a".into()));
        let mut mic_demand = true;
        let mut speaker_demand = true;

        // Refresh with unchanged endpoints preserves active demand.
        reconcile_monitor_demand(
            &mut monitored,
            (Some("mic-a".into()), Some("spk-a".into())),
            true,
            &mut mic_demand,
            &mut speaker_demand,
        );
        assert!(mic_demand);
        assert!(speaker_demand);

        // Changing speaker endpoint clears speaker demand while preserving unchanged mic demand.
        reconcile_monitor_demand(
            &mut monitored,
            (Some("mic-a".into()), Some("spk-b".into())),
            true,
            &mut mic_demand,
            &mut speaker_demand,
        );
        assert!(mic_demand);
        assert!(!speaker_demand);
        assert_eq!(monitored, (Some("mic-a".into()), Some("spk-b".into())));

        // Monitor start failure clears all demand and resets monitored endpoints.
        speaker_demand = true;
        reconcile_monitor_demand(
            &mut monitored,
            (Some("mic-a".into()), Some("spk-b".into())),
            false,
            &mut mic_demand,
            &mut speaker_demand,
        );
        assert!(!mic_demand);
        assert!(!speaker_demand);
        assert_eq!(monitored, (None, None));
    }

    #[test]
    fn sync_speaker_volume_toggle_sends_neutral_when_disabled_and_skips_test_tone() {
        assert_eq!(
            sync_volume_update(true, false, (0.35, true), false),
            Some((1.0, false))
        );
        assert_eq!(
            sync_volume_update(false, true, (0.35, true), false),
            Some((0.35, true))
        );
        assert_eq!(sync_volume_update(true, true, (0.35, true), false), None);
        assert_eq!(sync_volume_update(true, false, (0.35, true), true), None);
        assert_eq!(sync_volume_update(false, true, (0.35, true), true), None);
    }

    #[test]
    fn pair_verification_code_matches_protocol_vector() {
        let mut transcript = [0_u8; 32];
        transcript[..6].copy_from_slice(&[0x3f, 0xab, 0x3a, 0x4e, 0x7e, 0xe4]);
        assert_eq!(pair_verification_code(&transcript), "3FAB 3A4E 7EE4");
    }
}
