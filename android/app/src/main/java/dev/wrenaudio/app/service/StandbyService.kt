package dev.wrenaudio.app.service

import android.Manifest
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.content.pm.ServiceInfo
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.net.wifi.WifiManager
import android.os.BatteryManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import android.os.SystemClock
import android.util.Log
import androidx.core.content.ContextCompat
import dev.wrenaudio.app.R
import dev.wrenaudio.app.audio.AudioRoutingController
import dev.wrenaudio.app.audio.NativeAudioEngine
import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.data.PairedPcStore
import dev.wrenaudio.app.data.PreferencesStore
import dev.wrenaudio.app.net.PcDiscoveryManager
import dev.wrenaudio.app.protocol.AudioPacketCipher
import dev.wrenaudio.app.protocol.AudioPacketFilter
import dev.wrenaudio.app.protocol.AudioPacketHeader
import dev.wrenaudio.app.protocol.CodecPreset
import dev.wrenaudio.app.protocol.ControlCipher
import dev.wrenaudio.app.protocol.ControlMessage
import dev.wrenaudio.app.protocol.HandshakeFrameKind
import dev.wrenaudio.app.protocol.ReplayWindow
import dev.wrenaudio.app.protocol.SessionHandshake
import dev.wrenaudio.app.protocol.SessionKeys
import dev.wrenaudio.app.protocol.WireProtocol
import dev.wrenaudio.app.protocol.sealAudioPacket
import dev.wrenaudio.app.ui.MainActivity
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.delay
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetSocketAddress
import java.net.Socket
import java.net.SocketTimeoutException
import java.nio.ByteBuffer
import java.security.MessageDigest
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong
import java.util.concurrent.locks.LockSupport

internal enum class UplinkStreamRole { Mic, SpeakerBind }

internal fun shouldPauseNativeRecovery(oldProfile: AudioProfile, nextProfile: AudioProfile): Boolean =
    oldProfile != AudioProfile.Idle &&
        nextProfile != AudioProfile.Idle &&
        oldProfile != nextProfile &&
        (oldProfile == AudioProfile.FullDuplexAec || nextProfile == AudioProfile.FullDuplexAec)

internal fun isPairedAttemptTrusted(
    expectedGeneration: Long,
    currentGeneration: Long,
    targetId: String,
    targetPublicKeyB64: String,
    currentPaired: List<PairedPc>,
): Boolean = expectedGeneration == currentGeneration &&
    currentPaired.any { it.id == targetId && it.publicKeyB64 == targetPublicKeyB64 }

internal class UplinkSequencer(
    private val token: UInt,
    initialMicSeq: UInt = 0u,
    initialSpeakerBindSeq: UInt = 0u,
) {
    private val roleLock = Any()
    private val micIds = LongArray(1024)
    private val speakerIds = LongArray(1024)
    @Volatile private var lastMicId: Int = -1
    private val nextMicSeq = AtomicLong(initialMicSeq.toLong())
    private val nextSpeakerBindSeq = AtomicLong(initialSpeakerBindSeq.toLong())

    fun registerStreamId(streamId: UShort, role: UplinkStreamRole) {
        claimRole(streamId.toInt(), role)
    }

    fun nextMicHeader(streamId: UShort, flags: Int, timestamp: UInt): AudioPacketHeader {
        check(flags and AudioPacketHeader.SPEAKER == 0) { "Mic uplink header must not set SPEAKER flag" }
        val id = streamId.toInt()
        if (id != lastMicId) {
            claimRole(id, UplinkStreamRole.Mic)
        }
        val seq = nextSeq(nextMicSeq, "UDP mic sequence exhausted")
        return AudioPacketHeader(flags.toUByte(), streamId, seq, timestamp, token)
    }

    fun nextSpeakerBindHeader(streamId: UShort, flags: Int): AudioPacketHeader {
        val required = AudioPacketHeader.SPEAKER or AudioPacketHeader.BIND
        check(flags and required == required) { "Speaker bind header must set SPEAKER and BIND flags" }
        claimRole(streamId.toInt(), UplinkStreamRole.SpeakerBind)
        val seq = nextSeq(nextSpeakerBindSeq, "UDP speaker bind sequence exhausted")
        return AudioPacketHeader(flags.toUByte(), streamId, seq, 0u, token)
    }

    private fun claimRole(id: Int, role: UplinkStreamRole) = synchronized(roleLock) {
        val word = id ushr 6
        val bit = 1L shl (id and 63)
        when (role) {
            UplinkStreamRole.Mic -> {
                check((speakerIds[word] and bit) == 0L) {
                    "Conflicting stream ID $id for Mic (already used by SpeakerBind)"
                }
                micIds[word] = micIds[word] or bit
                lastMicId = id
            }
            UplinkStreamRole.SpeakerBind -> {
                check((micIds[word] and bit) == 0L) {
                    "Conflicting stream ID $id for SpeakerBind (already used by Mic)"
                }
                speakerIds[word] = speakerIds[word] or bit
            }
        }
    }

    private fun nextSeq(counter: AtomicLong, exhaustedMessage: String): UInt {
        while (true) {
            val current = counter.get()
            check(current <= MAX_SEQ) { exhaustedMessage }
            if (counter.compareAndSet(current, current + 1L)) return current.toUInt()
        }
    }

    private companion object {
        const val MAX_SEQ = 0xFFFF_FFFFL
    }
}

class StandbyService : Service() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val wifiAvailable = Channel<Unit>(Channel.CONFLATED)
    private val stateChanged = Channel<Unit>(Channel.CONFLATED)
    private val privacyMuted = AtomicBoolean(false)
    private val localSpeakerMute = AtomicBoolean(false)
    private val configChanged = AtomicBoolean(false)
    private val socketLock = Any()
    private var audioQualityRequests: Channel<CodecPreset>? = null
    private var stopped = false
    private var pairedListGeneration = 0L
    private var controlSocket: Socket? = null
    private var controlNetwork: Network? = null
    private var wifiNetwork: Network? = null
    private var vpnNetwork: Network? = null
    private var manager: Job? = null
    private lateinit var routing: AudioRoutingController
    private lateinit var pcs: PairedPcStore
    private lateinit var settings: PreferencesStore
    private lateinit var discovery: PcDiscoveryManager
    private lateinit var connectivity: ConnectivityManager
    private data class BatteryState(val pct: Int, val charging: Boolean)
    @Volatile private var batteryState = BatteryState(0, false)
    private val onWifi = object : ConnectivityManager.NetworkCallback() {
        override fun onAvailable(network: Network) {
            synchronized(socketLock) {
                if (stopped) return
                wifiNetwork = network
                if (controlSocket != null && controlNetwork != network && controlNetwork != vpnNetwork) {
                    runCatching { controlSocket?.close() }
                }
            }
            wifiAvailable.trySend(Unit)
        }

        override fun onLost(network: Network) {
            synchronized(socketLock) {
                if (wifiNetwork == network) wifiNetwork = null
                if (controlNetwork == network) runCatching { controlSocket?.close() }
            }
        }
    }
    private val onDefaultNetwork = object : ConnectivityManager.NetworkCallback() {
        override fun onCapabilitiesChanged(network: Network, capabilities: NetworkCapabilities) {
            val isVpn = capabilities.hasTransport(NetworkCapabilities.TRANSPORT_VPN)
            var notify = false
            synchronized(socketLock) {
                if (stopped) return
                if (isVpn) {
                    if (vpnNetwork != network) {
                        vpnNetwork = network
                        if (controlSocket != null && controlNetwork != network) {
                            runCatching { controlSocket?.close() }
                        }
                        notify = true
                    }
                } else if (vpnNetwork == network) {
                    vpnNetwork = null
                    if (controlNetwork == network) {
                        runCatching { controlSocket?.close() }
                    }
                    notify = wifiNetwork != null
                }
            }
            if (notify) wifiAvailable.trySend(Unit)
        }

        override fun onLost(network: Network) {
            var wakeWifi = false
            synchronized(socketLock) {
                if (vpnNetwork == network) {
                    vpnNetwork = null
                    wakeWifi = wifiNetwork != null
                }
                if (controlNetwork == network) runCatching { controlSocket?.close() }
            }
            if (wakeWifi) wifiAvailable.trySend(Unit)
        }
    }
    private val batteryChanges = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            updateBatteryState(intent)
        }
    }
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null

    private fun updateBatteryState(intent: Intent?) {
        if (intent == null) return
        val level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, 0)
        val scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100)
        val status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, 0)
        val next = BatteryState((level * 100 / scale.coerceAtLeast(1)).coerceIn(0, 100),
            status == BatteryManager.BATTERY_STATUS_CHARGING || status == BatteryManager.BATTERY_STATUS_FULL)
        if (next != batteryState) {
            batteryState = next
            stateChanged.trySend(Unit)
        }
    }

    override fun onCreate() {
        super.onCreate()
        pcs = PairedPcStore(this)
        settings = PreferencesStore(this)
        discovery = PcDiscoveryManager(this)
        routing = AudioRoutingController(this) { stateChanged.trySend(Unit) }
        connectivity = getSystemService(ConnectivityManager::class.java)
        val active = connectivity.activeNetwork
        val activeCaps = active?.let(connectivity::getNetworkCapabilities)
        vpnNetwork = active?.takeIf { activeCaps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true }
        wifiNetwork = active?.takeIf {
            activeCaps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true &&
                activeCaps.hasTransport(NetworkCapabilities.TRANSPORT_VPN) != true
        }
        connectivity.registerNetworkCallback(
            NetworkRequest.Builder().addTransportType(NetworkCapabilities.TRANSPORT_WIFI).build(), onWifi
        )
        connectivity.registerDefaultNetworkCallback(onDefaultNetwork)
        updateBatteryState(ContextCompat.registerReceiver(this, batteryChanges, IntentFilter(Intent.ACTION_BATTERY_CHANGED),
            ContextCompat.RECEIVER_NOT_EXPORTED))
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_SET_AUDIO_QUALITY) {
            val name = intent.getStringExtra(EXTRA_AUDIO_QUALITY)
            CodecPreset.entries.firstOrNull { it.name == name }?.let { codec ->
                synchronized(socketLock) { audioQualityRequests?.trySend(codec) }
            }
            if (manager?.isActive != true) stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_TOGGLE_SPEAKER_MUTE || intent?.action == ACTION_RELOAD_CONFIG) {
            if (manager?.isActive != true) {
                stopSelf()
                return START_NOT_STICKY
            }
            if (intent.action == ACTION_TOGGLE_SPEAKER_MUTE) {
                synchronized(socketLock) {
                    localSpeakerMute.set(!localSpeakerMute.get())
                    liveSnapshot.value = liveSnapshot.value.copy(speakerMuted = localSpeakerMute.get())
                }
            } else {
                configChanged.set(true)
                if (intent.getBooleanExtra(EXTRA_PAIRED_LIST_CHANGED, false)) {
                    synchronized(socketLock) {
                        pairedListGeneration++
                        runCatching { controlSocket?.close() }
                    }
                    wifiAvailable.trySend(Unit)
                }
            }
            stateChanged.trySend(Unit)
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_STOP) {
            settings.setStandbyEnabled(false)
            stopSelf()
            return START_NOT_STICKY
        }
        if (intent?.action == ACTION_PRIVACY_MUTE) {
            if (manager?.isActive != true) {
                stopSelf()
                return START_NOT_STICKY
            }
            synchronized(socketLock) {
                privacyMuted.set(!privacyMuted.get())
                liveSnapshot.value = liveSnapshot.value.copy(privacyMuted = privacyMuted.get())
            }
            stateChanged.trySend(Unit)
        }
        if (manager?.isActive != true) {
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) !=
                PackageManager.PERMISSION_GRANTED) {
                stopSelf()
                return START_NOT_STICKY
            }
            createNotificationChannel(this)
            try {
                if (Build.VERSION.SDK_INT >= 34) {
                    startForeground(NOTIFICATION_ID, notification(),
                        ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE or
                            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
                } else {
                    startForeground(NOTIFICATION_ID, notification())
                }
            } catch (_: SecurityException) {
                stopSelf()
                return START_NOT_STICKY
            }
            getSystemService(NotificationManager::class.java).cancel(RESUME_NOTIFICATION_ID)
            settings.setStandbyEnabled(true)
            manager = scope.launch { maintainConnection() }
        } else {
            refreshNotification()
        }
        return START_NOT_STICKY
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onDestroy() {
        synchronized(socketLock) {
            stopped = true
            runCatching { controlSocket?.close() }
        }
        scope.cancel()
        connectivity.unregisterNetworkCallback(onWifi)
        connectivity.unregisterNetworkCallback(onDefaultNetwork)
        unregisterReceiver(batteryChanges)
        routing.close()
        releasePower()
        liveSnapshot.value = StandbySnapshot()
        stopForeground(STOP_FOREGROUND_REMOVE)
        super.onDestroy()
    }

    private suspend fun maintainConnection() {
        val backoff = ReconnectBackoff()
        val fastRetry = FastReconnectRetry()
        while (currentCoroutineContext().isActive) {
            if (wifiAvailable.tryReceive().isSuccess) {
                backoff.reset()
            }
            val attemptGeneration = synchronized(socketLock) { pairedListGeneration }
            fun isCurrent(): Boolean = synchronized(socketLock) { pairedListGeneration == attemptGeneration }
            fun hasStandbyNetwork(): Boolean = synchronized(socketLock) { vpnNetwork != null || wifiNetwork != null }
            val paired = try { pcs.list() } catch (_: Exception) { emptyList() }
            if (paired.isEmpty()) {
                fastRetry.clear()
                publish(ConnectionPhase.Reconnecting)
                stateChanged.receive()
                backoff.reset()
                continue
            }
            if (!hasStandbyNetwork()) {
                fastRetry.clear()
                publish(ConnectionPhase.Reconnecting)
                wifiAvailable.receive()
                backoff.reset()
                continue
            }
            publish(ConnectionPhase.Connecting)
            val fastRetryTarget = fastRetry.takeForAttempt()
            var discovered: List<PcDiscoveryManager.DiscoveredPc>? = null
            val fingerprints = paired.associate { pc ->
                pc.id to runCatching {
                    MessageDigest.getInstance("SHA-256").digest(pc.publicKey()).take(8)
                        .joinToString("") { it.toUByte().toString(16).padStart(2, '0') }
                }.getOrNull()
            }
            val knownIds = fingerprints.values.filterNotNull().toSet()
            attempt@ for (pc in paired) {
                if (!isCurrent() || !hasStandbyNetwork()) break@attempt
                val onAuthenticated: (String, Int) -> Unit = { host, port ->
                    backoff.reset()
                    fastRetry.recordAuthenticated(pc.id, host, port)
                }
                val savedHosts = listOfNotNull(pc.manualHost, pc.lastIp)
                val savedTriedOnWifi = synchronized(socketLock) { vpnNetwork == null }
                if (tryEndpoints(pc, pc.port, savedHosts, attemptGeneration, preferVpn = true, onAuthenticated)) break@attempt
                if (!isCurrent()) break@attempt
                if (FastReconnectRetry.isEligible(
                        fastRetryTarget, pc.id, pc.port, savedHosts,
                        trusted = isAttemptStillTrusted(attemptGeneration, pc),
                        hasNetwork = hasStandbyNetwork(),
                    )
                ) {
                    delay(FastReconnectRetry.RETRY_DELAY_MS)
                    if (!isCurrent() || !hasStandbyNetwork()) break@attempt
                    if (isAttemptStillTrusted(attemptGeneration, pc) &&
                        tryEndpoints(pc, fastRetryTarget!!.port, listOf(fastRetryTarget.host), attemptGeneration, preferVpn = true, onAuthenticated)
                    ) {
                        break@attempt
                    }
                    if (!isCurrent()) break@attempt
                }
                if (synchronized(socketLock) { wifiNetwork } == null) continue@attempt
                val endpoints = discovered ?: discovery.discover().also { discovered = it }
                if (!isCurrent()) break@attempt
                val fingerprint = fingerprints[pc.id]
                val matches = endpoints.filter { fingerprint != null && it.id.equals(fingerprint, ignoreCase = true) } +
                    endpoints.filter {
                        it.id?.lowercase()?.let(knownIds::contains) != true &&
                            it.name.equals(pc.name, ignoreCase = true)
                    }
                for (endpoint in matches) {
                    if (!isCurrent() || synchronized(socketLock) { wifiNetwork } == null) break@attempt
                    if (savedTriedOnWifi && endpoint.port == pc.port && endpoint.host in savedHosts) continue
                    if (tryEndpoints(pc, endpoint.port, listOf(endpoint.host), attemptGeneration, preferVpn = false, onAuthenticated)) {
                        break@attempt
                    }
                }
            }
            if (!isCurrent()) {
                fastRetry.clear()
                backoff.reset()
                continue
            }
            publish(ConnectionPhase.Reconnecting)
            if (!hasStandbyNetwork()) {
                fastRetry.clear()
                wifiAvailable.receive()
                backoff.reset()
            } else if (withTimeoutOrNull(backoff.nextDelayMs()) { wifiAvailable.receive() } != null) {
                backoff.reset()
            }
        }
    }

    private fun isAttemptStillTrusted(attemptGeneration: Long, pc: PairedPc): Boolean {
        val currentGeneration = synchronized(socketLock) { pairedListGeneration }
        if (currentGeneration != attemptGeneration) return false
        val currentPaired = try { pcs.list() } catch (_: Exception) { return false }
        return isPairedAttemptTrusted(attemptGeneration, currentGeneration, pc.id, pc.publicKeyB64, currentPaired)
    }

    private suspend fun tryEndpoints(
        pc: PairedPc,
        port: Int,
        hosts: List<String>,
        attemptGeneration: Long,
        preferVpn: Boolean,
        authenticated: (String, Int) -> Unit,
    ): Boolean {
        for (host in hosts.filter(String::isNotBlank).distinct()) {
            currentCoroutineContext().ensureActive()
            var verified = false
            val socket = Socket()
            try {
                val network = synchronized(socketLock) {
                    if (stopped) throw CancellationException()
                    if (pairedListGeneration != attemptGeneration) return false
                    val selected = (if (preferVpn) vpnNetwork ?: wifiNetwork else wifiNetwork) ?: return false
                    controlSocket = socket
                    controlNetwork = selected
                    selected
                }
                network.bindSocket(socket)
                val endpoint = InetSocketAddress(network.getByName(host), port)
                socket.connect(endpoint, 2_000)
                socket.tcpNoDelay = true
                socket.keepAlive = true
                socket.soTimeout = 4_000
                val input = DataInputStream(socket.getInputStream().buffered())
                val output = DataOutputStream(socket.getOutputStream().buffered())
                val identity = pcs.identity()
                if (!isAttemptStillTrusted(attemptGeneration, pc)) return false
                val (auth, init) = SessionHandshake.phoneStart(identity, pc.publicKey())
                HandshakeTransport.write(output, HandshakeFrameKind.AuthInit, WireProtocol.encodeJson(init))
                val response: dev.wrenaudio.app.protocol.AuthResp =
                    WireProtocol.decodeJson(HandshakeTransport.readFrame(input, HandshakeFrameKind.AuthResp))
                val (keys, finish) = auth.finish(response)
                keys.use {
                    if (!isAttemptStillTrusted(attemptGeneration, pc)) return false
                    HandshakeTransport.write(output, HandshakeFrameKind.AuthFinish, WireProtocol.encodeJson(finish))
                    require(response.udpPort.toInt() != 0)
                    socket.soTimeout = 105_000
                    if (!isAttemptStillTrusted(attemptGeneration, pc)) return false
                    val resolvedHost = socket.inetAddress.hostAddress ?: host
                    pcs.recordEndpoint(pc.id, resolvedHost, port, response.udpPort.toInt())
                    verified = true
                    Log.i(TAG, "Connected and authenticated to ${pc.name} (${socket.inetAddress.hostAddress}:$port, udp=${response.udpPort.toInt()})")
                    authenticated(resolvedHost, port)
                    ControlCipher(keys.kCtrlC2s, keys.kCtrlS2c).use { cipher ->
                        ConnectedSession(socket, network, keys, response.udpPort.toInt(), response.sessionTokenU64.toUInt())
                            .run(pc, input, output, cipher)
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                // A failed authentication, transport, or device is never reused.
                Log.w(TAG, "Connection to $host:$port ended: ${e.javaClass.simpleName}: ${e.message}")
            } finally {
                runCatching { socket.close() }
                synchronized(socketLock) {
                    if (controlSocket === socket) {
                        controlSocket = null
                        controlNetwork = null
                    }
                }
            }
            if (verified) return true
        }
        return false
    }

    private data class Mic(
        val id: UShort, val codec: CodecPreset, val ns: Boolean, val gain: Float,
        val remoteNs: Boolean, val remoteGain: Float,
    )
    private data class Speaker(val id: UShort, val codec: CodecPreset)
    private class SpeakerPacket {
        val bytes = ByteArray(UDP_BUFFER_SIZE)
        var size = 0
    }

    private inner class ConnectedSession(
        private val tcp: Socket,
        private val network: Network,
        private val keys: SessionKeys,
        private val udpPort: Int,
        private val token: UInt,
    ) {
        private var requestedMic: Mic? = null
        private var mic: Mic? = null
        private var speaker: Speaker? = null
        private var runningSpeaker: Speaker? = null
        private var syncSpeakerVolume = settings.load().syncVolume
        private val qualityRequests = Channel<CodecPreset>(Channel.CONFLATED)
        private var configuredCodec: CodecPreset? = null
        private var pcSpeakerVolume = 1f
        private var pcSpeakerMuted = false
        private var meterJob: Job? = null
        private var rttMs: Int? = null
        private var pendingPing: ULong? = null
        private var engine: NativeAudioEngine? = null
        private var holdsEngineGate = false
        private var udp: DatagramSocket? = null
        private var micJob: Job? = null
        private var speakerJob: Job? = null
        private val uplinkSequencer = UplinkSequencer(token)
        private var micTimestamp = 0u
        private val lastUdpWarningAt = AtomicLong(-UDP_WARNING_INTERVAL_MS)

        suspend fun run(pc: PairedPc, input: DataInputStream, output: DataOutputStream, cipher: ControlCipher) =
            coroutineScope {
                val commands = Channel<ByteArray>(1)
                val activeProbe = Channel<Unit>(Channel.CONFLATED)
                val initial = publish(ConnectionPhase.Standby, pc)
                var lastPhoneState = initial
                val first = cipher.encrypt(WireProtocol.encodeJson<ControlMessage>(initial))
                output.write(first)
                output.flush()
                val connectedAt = SystemClock.elapsedRealtime().toULong()
                pendingPing = connectedAt
                send(output, cipher, ControlMessage.Ping(connectedAt))
                val reader = launch {
                    try {
                        while (isActive) commands.send(readControl(input))
                    } catch (e: IOException) {
                        commands.close(e)
                    } finally {
                        commands.close()
                    }
                }
                try {
                    while (isActive) {
                        var probeRequested = false
                        var requestedQuality: CodecPreset? = null
                        val message = select<ControlMessage?> {
                            commands.onReceiveCatching { received ->
                                val bytes = received.getOrThrow()
                                WireProtocol.decodeJson<ControlMessage>(cipher.decrypt(bytes))
                            }
                            stateChanged.onReceive { null }
                            qualityRequests.onReceive {
                                requestedQuality = it
                                null
                            }
                            activeProbe.onReceive {
                                probeRequested = true
                                null
                            }
                        }
                        val quality = requestedQuality
                        if (quality != null) {
                            send(output, cipher, ControlMessage.SetAudioQuality(quality))
                            continue
                        }
                        if (probeRequested) {
                            if (mic != null || runningSpeaker != null) {
                                val now = SystemClock.elapsedRealtime().toULong()
                                pendingPing = now
                                send(output, cipher, ControlMessage.Ping(now))
                            }
                            continue
                        }
                        if (message is ControlMessage.Ping) {
                            send(output, cipher, ControlMessage.Pong(message.timestampMs))
                            continue
                        }
                        if (message is ControlMessage.Pong && message.timestampMs == pendingPing) {
                            rttMs = (SystemClock.elapsedRealtime() - message.timestampMs.toLong())
                                .coerceIn(0L, Int.MAX_VALUE.toLong()).toInt()
                            pendingPing = null
                        }
                        if (configChanged.getAndSet(false)) {
                            val config = settings.load()
                            requestedMic = requestedMic?.let {
                                it.copy(ns = it.remoteNs && config.noiseSuppression,
                                    gain = if (it.remoteGain != 0f) it.remoteGain else config.micGainDb)
                            }
                            syncSpeakerVolume = config.syncVolume
                        }
                        handle(message)
                        updateStreams(this)
                        val active = mic != null || runningSpeaker != null
                        val phoneState = publish(if (active) ConnectionPhase.Active else ConnectionPhase.Standby,
                            pc, mic != null, runningSpeaker != null, rttMs,
                            mic?.codec ?: runningSpeaker?.codec, configuredCodec)
                        if (phoneState != lastPhoneState) {
                            send(output, cipher, phoneState)
                            lastPhoneState = phoneState
                        }
                        if (active && meterJob == null) {
                            val audio = checkNotNull(engine)
                            meterJob = launch {
                                var probeAt = SystemClock.elapsedRealtime() + 5_000
                                while (isActive) {
                                    val levels = audio.packedLevels()
                                    synchronized(socketLock) {
                                        val current = liveSnapshot.value
                                        if (!stopped && current.phase == ConnectionPhase.Active) {
                                            liveSnapshot.value = current.copy(
                                                micLevel = if (current.micActive) (levels ushr 32) / 32768f else 0f,
                                                speakerLevel = if (current.speakerActive) (levels and 0xffffffffL) / 32768f else 0f,
                                            )
                                        }
                                    }
                                    val now = SystemClock.elapsedRealtime()
                                    if (now >= probeAt) {
                                        activeProbe.trySend(Unit)
                                        probeAt = now + 5_000
                                    }
                                    delay(50)
                                }
                            }
                            val now = SystemClock.elapsedRealtime().toULong()
                            pendingPing = now
                            send(output, cipher, ControlMessage.Ping(now))
                        }
                    }
                } finally {
                    synchronized(socketLock) {
                        if (audioQualityRequests === qualityRequests) audioQualityRequests = null
                        qualityRequests.close()
                    }
                    runCatching { tcp.close() }
                    udp?.close()
                    withContext(NonCancellable) {
                        reader.cancelAndJoin()
                        meterJob?.cancelAndJoin()
                        cancelMic()
                        speakerJob?.cancelAndJoin()
                        closeEngine()
                    }
                }
            }

        private fun handle(message: ControlMessage?) {
            when (message) {
                is ControlMessage.AudioQuality -> {
                    configuredCodec = message.codec
                    Log.i(TAG, "PC audio quality=${message.codec}")
                    synchronized(socketLock) {
                        if (!stopped) audioQualityRequests = qualityRequests
                    }
                }
                is ControlMessage.StartMic -> {
                    Log.i(TAG, "StartMic stream=${message.streamId} codec=${message.codec}")
                    uplinkSequencer.registerStreamId(message.streamId, UplinkStreamRole.Mic)
                    val local = settings.load()
                    requestedMic = Mic(message.streamId, message.codec,
                        ns = message.noiseSuppression && local.noiseSuppression,
                        gain = if (message.gainDb != 0f) message.gainDb else local.micGainDb,
                        remoteNs = message.noiseSuppression, remoteGain = message.gainDb)
                }
                is ControlMessage.StopMic -> {
                    Log.i(TAG, "StopMic stream=${message.streamId}")
                    if (requestedMic?.id == message.streamId) requestedMic = null
                }
                is ControlMessage.StartSpeaker -> {
                    Log.i(TAG, "StartSpeaker stream=${message.streamId} codec=${message.codec} frameMs=${frameMs(message.codec)} volume=${message.volume} muted=${message.muted}")
                    uplinkSequencer.registerStreamId(message.streamId, UplinkStreamRole.SpeakerBind)
                    speaker = Speaker(message.streamId, message.codec)
                    pcSpeakerVolume = message.volume
                    pcSpeakerMuted = message.muted
                }
                is ControlMessage.StopSpeaker -> {
                    Log.i(TAG, "StopSpeaker stream=${message.streamId}")
                    if (speaker?.id == message.streamId) speaker = null
                }
                is ControlMessage.SetSpeakerVolume -> {
                    Log.i(TAG, "SetSpeakerVolume volume=${message.volume} muted=${message.muted}")
                    pcSpeakerVolume = message.volume
                    pcSpeakerMuted = message.muted
                }
                is ControlMessage.SetMicConfig -> {
                    val local = settings.load()
                    requestedMic = requestedMic?.copy(ns = message.noiseSuppression && local.noiseSuppression,
                        gain = if (message.gainDb != 0f) message.gainDb else local.micGainDb,
                        remoteNs = message.noiseSuppression, remoteGain = message.gainDb)
                }
                else -> Unit
            }
        }

        private suspend fun updateStreams(sessionScope: CoroutineScope) {
            val nextMic = requestedMic.takeUnless { privacyMuted.get() }
            val nextSpeaker = speaker
            val restartMic = nextMic?.id != mic?.id || nextMic?.codec != mic?.codec || nextMic?.ns != mic?.ns
            val restartSpeaker = runningSpeaker != nextSpeaker
            if (restartMic) {
                cancelMic()
            }
            if (restartSpeaker) {
                speakerJob?.cancelAndJoin()
                speakerJob = null
            }
            val profile = computeAudioProfile(nextMic != null, nextSpeaker != null)
            val oldProfile = computeAudioProfile(mic != null, runningSpeaker != null)
            if (profile == AudioProfile.Idle) {
                meterJob?.cancelAndJoin()
                meterJob = null
                closeEngine()
                udp?.close()
                udp = null
                mic = null
                runningSpeaker = null
                return
            }
            if (!holdsEngineGate) {
                nativeEngineGate.lock(this)
                holdsEngineGate = true
            }
            val pausedEngine = if (shouldPauseNativeRecovery(oldProfile, profile)) {
                engine?.also { it.setRecoveryPaused(true) }
            } else {
                null
            }
            val connection: DatagramSocket
            val audio: NativeAudioEngine
            try {
                prepareActiveAudio(profile)
                connection = udp ?: DatagramSocket().also {
                    try {
                        network.bindSocket(it)
                        runCatching { it.trafficClass = 0xB8 }
                        it.connect(tcp.inetAddress, udpPort)
                        it.soTimeout = 40
                        udp = it
                    } catch (e: Exception) {
                        runCatching { it.close() }
                        throw e
                    }
                }
                if (restartMic && nextMic != null) {
                    // Establish the route while the microphone hardware is starting.
                    try {
                        sendUdp(
                            connection,
                            uplinkSequencer.nextMicHeader(nextMic.id, flags(nextMic.codec, false) or BIND, micTimestamp),
                            EMPTY,
                        )
                        Log.i(TAG, "Sent initial UDP_BIND mic stream=${nextMic.id}")
                    } catch (e: IOException) {
                        // Windows can also learn the return address from the first mic frame.
                        logUdpError("Initial UDP_BIND mic stream=${nextMic.id}", e)
                    }
                }
                audio = engine ?: NativeAudioEngine().also { engine = it }
                val speakerGain = when {
                    localSpeakerMute.get() || (syncSpeakerVolume && pcSpeakerMuted) -> 0f
                    syncSpeakerVolume -> pcSpeakerVolume
                    else -> 1f
                }
                audio.setSpeakerGain(speakerGain)
                if (oldProfile != profile) Log.i(TAG, "Stream profile $oldProfile -> $profile")
                if (restartMic) {
                    val operation = if (nextMic == null) "stopMic" else "startMic"
                    logStreamResult(operation) {
                        if (nextMic == null) audio.stopMic() else audio.startMic(nextMic.codec, nextMic.ns, nextMic.gain)
                    }
                }
                if (restartSpeaker) {
                    val operation = if (nextSpeaker == null) "stopSpeaker" else "startSpeaker"
                    logStreamResult(operation) {
                        if (nextSpeaker == null) audio.stopSpeaker() else audio.startSpeaker(nextSpeaker.codec)
                    }
                }
            } finally {
                pausedEngine?.setRecoveryPaused(false)
            }
            nextMic?.let {
                audio.setMicGain(it.gain)
            }
            if (restartMic && nextMic != null) {
                micJob = sessionScope.launch(Dispatchers.IO) { transmitMic(connection, audio, nextMic) }
            }
            if (restartSpeaker && nextSpeaker != null) {
                Log.i(TAG, "Sending initial UDP_BIND speaker stream=${nextSpeaker.id} to ${tcp.inetAddress.hostAddress}:$udpPort")
                try {
                    sendUdp(
                        connection,
                        uplinkSequencer.nextSpeakerBindHeader(nextSpeaker.id, flags(nextSpeaker.codec, true) or BIND),
                        EMPTY,
                    )
                } catch (e: IOException) {
                    currentCoroutineContext().ensureActive()
                    if (connection.isClosed) throw e
                    logUdpError("Initial UDP_BIND speaker stream=${nextSpeaker.id}", e)
                }
                speakerJob = sessionScope.launch(Dispatchers.IO) { receiveSpeaker(connection, audio, nextSpeaker) }
            }
            mic = nextMic
            runningSpeaker = nextSpeaker
        }

        private fun closeEngine() {
            if (!holdsEngineGate) return
            try {
                engine?.close()
            } finally {
                engine = null
                try {
                    resetAudio()
                } finally {
                    holdsEngineGate = false
                    nativeEngineGate.unlock(this)
                }
            }
        }

        private fun logUdpError(operation: String, error: IOException) {
            val now = SystemClock.elapsedRealtime()
            val previous = lastUdpWarningAt.get()
            if (now - previous >= UDP_WARNING_INTERVAL_MS && lastUdpWarningAt.compareAndSet(previous, now)) {
                Log.w(TAG, "$operation failed: ${error.javaClass.simpleName}: ${error.message}")
            }
        }

        private suspend fun cancelMic() {
            val job = micJob ?: return
            job.cancel()
            engine?.wakeMic()
            job.join()
            micJob = null
        }

        private inline fun logStreamResult(operation: String, action: () -> Boolean) {
            try {
                val success = action()
                Log.i(TAG, "$operation success=$success")
                check(success) { "$operation failed" }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (e: Exception) {
                Log.e(TAG, "$operation failed", e)
                throw e
            }
        }

        private fun sendUdp(socket: DatagramSocket, header: AudioPacketHeader, bytes: ByteArray) {
            val encrypted = sealAudioPacket(keys.kUdpMic, header, bytes)
            socket.send(DatagramPacket(encrypted, encrypted.size))
        }

        private suspend fun transmitMic(socket: DatagramSocket, audio: NativeAudioEngine, mic: Mic) {
            val context = currentCoroutineContext()
            val buffer = ByteArray(UDP_BUFFER_SIZE)
            val encrypted = ByteArray(UDP_BUFFER_SIZE)
            val datagram = DatagramPacket(encrypted, encrypted.size)
            val baseFlags = flags(mic.codec, false)
            val frameSamples = mic.codec.frameSamples.toInt()
            val silenceThreshold = mic.codec.sampleRate.toInt() * 150 / 1000
            var captured = 0L
            var sent = 0L
            var dtxFrames = 0L
            try {
                AudioPacketCipher(keys.kUdpMic).use { cipher ->
                    withAudioThreadPriority {
                        var silentSamples = 0
                        var lastSilenceAt = Long.MIN_VALUE
                        while (context.isActive && !socket.isClosed) {
                            val size = audio.waitReadEncodedMicFrame(buffer)
                            if (!context.isActive) break
                            if (size == 0) continue
                            captured++
                            val timestamp = micTimestamp
                            micTimestamp += frameSamples.toUInt()
                            if (privacyMuted.get()) {
                                silentSamples = 0
                                lastSilenceAt = Long.MIN_VALUE
                                continue
                            }
                            if (audio.isLastMicFrameSilent()) {
                                if (silentSamples <= silenceThreshold) silentSamples += frameSamples
                            } else {
                                silentSamples = 0
                                lastSilenceAt = Long.MIN_VALUE
                            }
                            val dtx = silentSamples > silenceThreshold
                            if (dtx) {
                                dtxFrames++
                                val now = SystemClock.elapsedRealtime()
                                if (lastSilenceAt != Long.MIN_VALUE && now - lastSilenceAt < 200L) continue
                                lastSilenceAt = now
                            }
                            val packetFlags = if (dtx) baseFlags or DTX_SILENCE else baseFlags
                            datagram.length = cipher.seal(
                                uplinkSequencer.nextMicHeader(mic.id, packetFlags, timestamp),
                                if (dtx) EMPTY else buffer, if (dtx) 0 else size, encrypted,
                            )
                            try {
                                socket.send(datagram)
                            } catch (e: IOException) {
                                if (socket.isClosed || !context.isActive) break
                                logUdpError("UDP microphone send stream=${mic.id}", e)
                                continue
                            }
                            sent++
                            if (sent == 1L || sent % 500L == 0L) {
                                Log.i(TAG, "UDP microphone packets sent=$sent stream=${mic.id}")
                            }
                        }
                    }
                }
            } finally {
                Log.i(TAG, "Mic stream stopped: stream=${mic.id} captured=$captured sent=$sent dtx=$dtxFrames")
                audio.wakeMic()
            }
        }

        private suspend fun receiveSpeaker(socket: DatagramSocket, audio: NativeAudioEngine, speaker: Speaker) =
            coroutineScope {
                val frameMs = frameMs(speaker.codec)
                val policy = SpeakerPlayoutPolicy<SpeakerPacket>(
                    frameMs = frameMs,
                    sampleRate = speaker.codec.sampleRate.toInt(),
                    rawPcm = speaker.codec == CodecPreset.RawPcm5ms,
                )
                // Strictly more slots than the jitter buffer's maximum 96-packet span.
                val slots = Array(256) { SpeakerPacket() }
                val streamReplay = ReplayWindow()
                val jitterLock = Any()
                val windowPeakTickGapMs = AtomicLong(0L)
                val sessionPeakTickGapMs = AtomicLong(0L)
                fun recordMax(target: AtomicLong, value: Long) {
                    var prev = target.get()
                    while (value > prev && !target.compareAndSet(prev, value)) {
                        prev = target.get()
                    }
                }
                val playout = launch(Dispatchers.IO) {
                    val context = currentCoroutineContext()
                    val payload = ByteArray(UDP_BUFFER_SIZE)
                    val periodNs = frameMs * 1_000_000L
                    withAudioThreadPriority {
                        var decodeErrors = 0
                        val frameSamples = policy.frameSamples
                        val target = policy.nativeTargetFrames
                        var lastTickNs = 0L
                        while (context.isActive) {
                            val tickNowNs = System.nanoTime()
                            if (lastTickNs != 0L) {
                                val tickGapMs = ((tickNowNs - lastTickNs) / 1_000_000L).coerceAtLeast(0L)
                                recordMax(windowPeakTickGapMs, tickGapMs)
                                recordMax(sessionPeakTickGapMs, tickGapMs)
                            }
                            lastTickNs = tickNowNs
                            val deadline = tickNowNs + periodNs
                            var queued = audio.queuedSpeakerFrames()
                            val plan = synchronized(jitterLock) { policy.prepareTick(queued) }
                            if (plan.driftTargetFrames > 0) {
                                audio.updateSpeakerDriftHint(plan.totalBufferedFrames, plan.driftTargetFrames)
                            }
                            while (queued < target && context.isActive) {
                                val packet = synchronized(jitterLock) {
                                    val kind = policy.popForNative(queued)
                                    if (kind == SpeakerPopKind.NONE) return@synchronized Int.MIN_VALUE
                                    val source = policy.poppedFrame
                                    val size = source?.size ?: 0
                                    if (source != null && size > 0) {
                                        source.bytes.copyInto(payload, endIndex = size)
                                    }
                                    when (kind) {
                                        SpeakerPopKind.FRAME -> size
                                        SpeakerPopKind.FEC -> -size
                                        SpeakerPopKind.PLC -> 0
                                        SpeakerPopKind.NONE -> Int.MIN_VALUE
                                    }
                                }
                                if (packet == Int.MIN_VALUE) break
                                val written = when {
                                    packet < 0 -> audio.writeEncodedSpeakerFec(payload, -packet)
                                    packet == 0 -> audio.decodeSpeakerPlc()
                                    else -> audio.writeEncodedSpeakerFrame(payload, packet)
                                }
                                if (!written) {
                                    if (decodeErrors < 5) {
                                        decodeErrors++
                                        Log.w(TAG, "Speaker decode/write failed (#$decodeErrors): stream=${speaker.id} codec=${speaker.codec} payloadBytes=${kotlin.math.abs(packet)}")
                                    }
                                    if (packet <= 0 || !audio.decodeSpeakerPlc()) break
                                }
                                // Limit each refill even if a callback consumes frames mid-tick.
                                queued += frameSamples
                            }
                            while (context.isActive) {
                                val remaining = deadline - System.nanoTime()
                                if (remaining <= 0L) break
                                LockSupport.parkNanos(remaining)
                            }
                        }
                    }
                }
                val context = currentCoroutineContext()
                val bytes = ByteArray(UDP_BUFFER_SIZE)
                val plaintext = ByteArray(UDP_BUFFER_SIZE)
                val datagram = DatagramPacket(bytes, bytes.size)
                val expectedPacket = AudioPacketFilter.forSpeaker(speaker.id, token, speaker.codec)
                var receivedCount = 0L
                var decryptErrors = 0
                var lastBindAt = SystemClock.elapsedRealtime()
                var lastRxNs = 0L
                var windowPeakRxGapMs = 0L
                var sessionPeakRxGapMs = 0L
                try {
                    AudioPacketCipher(keys.kUdpSpk).use { cipher ->
                        withAudioThreadPriority {
                            while (context.isActive && !socket.isClosed) {
                                if (receivedCount == 0L && SystemClock.elapsedRealtime() - lastBindAt >= 250L) {
                                    try {
                                        sendUdp(
                                            socket,
                                            uplinkSequencer.nextSpeakerBindHeader(speaker.id, flags(speaker.codec, true) or BIND),
                                            EMPTY,
                                        )
                                    } catch (e: IOException) {
                                        if (socket.isClosed || !context.isActive) break
                                        logUdpError("UDP_BIND speaker retry stream=${speaker.id}", e)
                                    }
                                    lastBindAt = SystemClock.elapsedRealtime()
                                }
                                try {
                                    datagram.length = bytes.size
                                    socket.receive(datagram)
                                } catch (_: SocketTimeoutException) {
                                    continue
                                } catch (e: IOException) {
                                    if (socket.isClosed || !context.isActive) break
                                    logUdpError("UDP speaker receive stream=${speaker.id}", e)
                                    LockSupport.parkNanos(10_000_000L)
                                    continue
                                }
                                val opened = try {
                                    cipher.open(streamReplay, bytes, datagram.length, plaintext, expectedPacket)
                                } catch (e: Exception) {
                                    if (decryptErrors < 5) {
                                        decryptErrors++
                                        Log.w(TAG, "UDP speaker decrypt/replay error (#$decryptErrors): ${e.message}")
                                    }
                                    null
                                } ?: continue
                                val rxNowNs = System.nanoTime()
                                if (lastRxNs != 0L) {
                                    val rxGapMs = ((rxNowNs - lastRxNs) / 1_000_000L).coerceAtLeast(0L)
                                    if (rxGapMs > windowPeakRxGapMs) windowPeakRxGapMs = rxGapMs
                                    if (rxGapMs > sessionPeakRxGapMs) sessionPeakRxGapMs = rxGapMs
                                }
                                lastRxNs = rxNowNs
                                val (header, size) = opened
                                val wireFlags = header.flags.toInt()
                                receivedCount++
                                val shouldLog = receivedCount == 1L || receivedCount % 500L == 0L
                                val queuedNow = if (shouldLog) audio.queuedSpeakerFrames() else 0
                                var totalBufMs = 0
                                var targetBufMs = 0
                                val stats = synchronized(jitterLock) {
                                    val dtx = wireFlags and DTX_SILENCE != 0
                                    val slot = slots[header.seq.toInt() and (slots.size - 1)]
                                    if (policy.push(header.seq, SystemClock.elapsedRealtime().toULong(), slot, dtx)) {
                                        slot.size = if (dtx) 0 else size
                                        if (slot.size > 0) plaintext.copyInto(slot.bytes, endIndex = slot.size)
                                    }
                                    if (shouldLog) {
                                        totalBufMs = policy.totalBufferedMs(queuedNow)
                                        targetBufMs = policy.totalTargetMs()
                                        policy.stats()
                                    } else {
                                        null
                                    }
                                }
                                if (stats != null) {
                                    val playback = audio.speakerPlaybackStats()
                                    val peakTickGap = windowPeakTickGapMs.getAndSet(0L)
                                    val peakRxGap = windowPeakRxGapMs
                                    windowPeakRxGapMs = 0L
                                    Log.i(TAG, "UDP speaker packets received=$receivedCount seq=${header.seq} " +
                                        "payloadBytes=$size missing=${stats.missing} dropped=${stats.dropped} " +
                                        "jitterMs=${stats.jitterMs} queuedFrames=$queuedNow " +
                                        "totalBufMs=$totalBufMs targetBufMs=$targetBufMs " +
                                        "peakRxGapMs=$peakRxGap peakTickGapMs=$peakTickGap " +
                                        "starveEvents=${playback.starvationEvents} starveZeroFrames=${playback.starvationZeroFrames} " +
                                        "deviceXruns=${playback.deviceXruns}")
                                }
                            }
                        }
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (e: Exception) {
                    if (isActive) Log.e(TAG, "UDP speaker receive failed: stream=${speaker.id}", e)
                    throw e
                } finally {
                    playout.cancel()
                    val queuedFinal = audio.queuedSpeakerFrames()
                    var totalBufMs = 0
                    var targetBufMs = 0
                    val finalStats = synchronized(jitterLock) {
                        totalBufMs = policy.totalBufferedMs(queuedFinal)
                        targetBufMs = policy.totalTargetMs()
                        policy.stats()
                    }
                    val playback = audio.speakerPlaybackStats()
                    Log.i(TAG, "Speaker stream stopped: stream=${speaker.id} codec=${speaker.codec} " +
                        "received=$receivedCount missing=${finalStats.missing} dropped=${finalStats.dropped} " +
                        "jitterMs=${finalStats.jitterMs} queuedFrames=$queuedFinal " +
                        "totalBufMs=$totalBufMs targetBufMs=$targetBufMs " +
                        "maxRxGapMs=$sessionPeakRxGapMs maxTickGapMs=${sessionPeakTickGapMs.get()} " +
                        "starveEvents=${playback.starvationEvents} starveCallbacks=${playback.starvationCallbacks} " +
                        "starveZeroFrames=${playback.starvationZeroFrames} deviceXruns=${playback.deviceXruns}")
                }
            }
    }

    // Only wrap non-suspending loops, so priority never leaks to another coroutine or thread.
    private inline fun withAudioThreadPriority(block: () -> Unit) {
        val tid = Process.myTid()
        val previous = runCatching { Process.getThreadPriority(tid) }.getOrNull()
        if (previous != null) {
            runCatching { Process.setThreadPriority(tid, Process.THREAD_PRIORITY_URGENT_AUDIO) }
        }
        try {
            block()
        } finally {
            if (previous != null) runCatching { Process.setThreadPriority(tid, previous) }
        }
    }

    private fun readControl(input: DataInputStream): ByteArray {
        val header = ByteArray(12).also(input::readFully)
        val length = ByteBuffer.wrap(header, 8, 4).int
        if (length !in 16..16_384) throw IOException("Invalid control frame length")
        return header.copyOf(12 + length).also { input.readFully(it, 12, length) }
    }

    private fun send(output: DataOutputStream, cipher: ControlCipher, message: ControlMessage) {
        output.write(cipher.encrypt(WireProtocol.encodeJson<ControlMessage>(message)))
        output.flush()
    }

    private fun frameMs(codec: CodecPreset): Int = (codec.frameSamples.toInt() * 1000) / codec.sampleRate.toInt()

    private fun flags(codec: CodecPreset, speaker: Boolean): Int =
        (if (speaker) SPEAKER else 0) or (if (codec == CodecPreset.RawPcm5ms) RAW_PCM else 0)

    private fun prepareActiveAudio(profile: AudioProfile) = synchronized(socketLock) {
        check(!stopped)
        acquirePower()
        routing.applyProfile(profile)
    }

    private fun resetAudio() = synchronized(socketLock) {
        releasePower()
        if (!stopped) routing.applyProfile(AudioProfile.Idle)
    }

    @Suppress("DEPRECATION")
    private fun acquirePower() {
        if (wakeLock != null) return
        val power = getSystemService(PowerManager::class.java)
        val wifi = applicationContext.getSystemService(WifiManager::class.java)
        wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "WrenAudio:active").apply {
            setReferenceCounted(false)
        }
        try {
            wakeLock?.acquire()
            wifiLock = wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_LOW_LATENCY, "WrenAudio:active").apply {
                setReferenceCounted(false)
            }
            wifiLock?.acquire()
        } catch (e: RuntimeException) {
            releasePower()
            throw e
        }
    }

    private fun releasePower() = synchronized(socketLock) {
        wifiLock?.let { if (it.isHeld) it.release() }
        wifiLock = null
        wakeLock?.let { if (it.isHeld) it.release() }
        wakeLock = null
    }

    private fun publish(
        phase: ConnectionPhase,
        pc: PairedPc? = null,
        mic: Boolean = false,
        speaker: Boolean = false,
        rtt: Int? = null,
        codec: CodecPreset? = null,
        configuredCodec: CodecPreset? = null,
    ): ControlMessage.PhoneState = synchronized(socketLock) {
        val (pct, charging) = batteryState
        val muted = privacyMuted.get()
        val route = if (!stopped) routing.activeRoute() else "Speaker"
        if (!stopped) {
            val previous = liveSnapshot.value
            val next = StandbySnapshot(phase, computeAudioProfile(mic, speaker), pc, mic, speaker,
                muted, pct, charging, route, if (mic) previous.micLevel else 0f,
                if (speaker) previous.speakerLevel else 0f, rtt, localSpeakerMute.get(), codec, configuredCodec)
            liveSnapshot.value = next
            if (previous.phase != next.phase || previous.privacyMuted != next.privacyMuted) {
                refreshNotification()
            }
        }
        ControlMessage.PhoneState(mic, speaker, muted, pct.toUByte(), charging, route, audioQualityControl = true)
    }

    private fun refreshNotification() {
        getSystemService(NotificationManager::class.java).notify(NOTIFICATION_ID, notification())
    }

    private fun notification(): Notification {
        val status = when (liveSnapshot.value.phase) {
            ConnectionPhase.Active -> R.string.status_active
            ConnectionPhase.Standby -> R.string.status_standby
            else -> R.string.status_connecting
        }
        return Notification.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_wren)
            .setContentTitle(getString(R.string.app_name))
            .setContentText(getString(status))
            .setContentIntent(activityIntent(this))
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            .addAction(Notification.Action.Builder(null,
                getString(if (privacyMuted.get()) R.string.privacy_unmute else R.string.privacy_mute),
                action(ACTION_PRIVACY_MUTE, 1)).build())
            .addAction(Notification.Action.Builder(null, getString(R.string.stop_standby), action(ACTION_STOP, 2)).build())
            .build()
    }

    private fun action(value: String, request: Int): PendingIntent = PendingIntent.getService(this, request,
        Intent(this, StandbyService::class.java).setAction(value), PendingIntent.FLAG_IMMUTABLE)

    companion object {
        private const val TAG = "WrenAudio"
        private const val CHANNEL_ID = "wrenaudio.standby"
        private const val NOTIFICATION_ID = 310
        private const val RESUME_NOTIFICATION_ID = 311
        private const val ACTION_STOP = "dev.wrenaudio.app.STOP"
        private const val ACTION_PRIVACY_MUTE = "dev.wrenaudio.app.PRIVACY"
        internal const val ACTION_RESUME = "dev.wrenaudio.app.RESUME"
        internal const val RESUME_ACTIVITY_CLASS = "dev.wrenaudio.app.ui.ResumeStandby"
        const val ACTION_TOGGLE_SPEAKER_MUTE = "dev.wrenaudio.app.SPEAKER_MUTE"
        const val ACTION_RELOAD_CONFIG = "dev.wrenaudio.app.RELOAD_CONFIG"
        const val ACTION_SET_AUDIO_QUALITY = "dev.wrenaudio.app.SET_AUDIO_QUALITY"
        const val EXTRA_AUDIO_QUALITY = "dev.wrenaudio.app.AUDIO_QUALITY"
        const val EXTRA_PAIRED_LIST_CHANGED = "dev.wrenaudio.app.PAIRED_LIST_CHANGED"
        const val ACTION_STOP_STANDBY = ACTION_STOP
        const val ACTION_TOGGLE_PRIVACY_MUTE = ACTION_PRIVACY_MUTE
        private const val SPEAKER = 1
        private const val RAW_PCM = 2
        private const val BIND = 4
        private const val DTX_SILENCE = 8
        private const val UDP_BUFFER_SIZE = 2048
        private const val UDP_WARNING_INTERVAL_MS = 5_000L
        // Hold for the entire active native engine lifetime, including cancelled-session cleanup.
        private val nativeEngineGate = Mutex()
        private val EMPTY = ByteArray(0)
        private val liveSnapshot = MutableStateFlow(StandbySnapshot())
        val snapshot: StateFlow<StandbySnapshot> = liveSnapshot.asStateFlow()

        internal fun isResumeIntent(componentClassName: String?, action: String?): Boolean =
            componentClassName == RESUME_ACTIVITY_CLASS && action == ACTION_RESUME

        internal fun activityIntent(context: Context, resume: Boolean = false): PendingIntent {
            val intent = if (resume) {
                Intent(ACTION_RESUME).apply {
                    component = ComponentName(context, RESUME_ACTIVITY_CLASS)
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                }
            } else {
                Intent(context, MainActivity::class.java).apply {
                    addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
                }
            }
            return PendingIntent.getActivity(context, if (resume) 1 else 0, intent, PendingIntent.FLAG_IMMUTABLE)
        }

        internal fun createNotificationChannel(context: Context) {
            context.getSystemService(NotificationManager::class.java).createNotificationChannel(
                NotificationChannel(CHANNEL_ID, context.getString(R.string.standby_channel), NotificationManager.IMPORTANCE_LOW)
                    .apply { setSound(null, null); enableVibration(false); setShowBadge(false) }
            )
        }

        internal fun postResumeNotification(context: Context) {
            createNotificationChannel(context)
            context.getSystemService(NotificationManager::class.java).notify(RESUME_NOTIFICATION_ID,
                Notification.Builder(context, CHANNEL_ID)
                    .setSmallIcon(R.drawable.ic_stat_wren)
                    .setContentTitle(context.getString(R.string.app_name))
                    .setContentText(context.getString(R.string.resume_standby))
                    .setContentIntent(activityIntent(context, resume = true))
                    .setAutoCancel(true)
                    .setShowWhen(false)
                    .build())
        }
    }
}
