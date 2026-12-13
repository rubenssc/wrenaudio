package dev.wrenaudio.app.service

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.util.Base64
import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.data.PairedPcStore
import dev.wrenaudio.app.protocol.HandshakeFrameKind
import dev.wrenaudio.app.protocol.PairResp
import dev.wrenaudio.app.protocol.PairingHandshake
import dev.wrenaudio.app.protocol.PairingUri
import dev.wrenaudio.app.protocol.WireProtocol
import dev.wrenaudio.app.protocol.computePairTranscript
import dev.wrenaudio.app.protocol.formatPairVerificationCode
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.coroutineScope
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer

data class PairingOutcome(
    val pc: PairedPc,
    val verificationCode: String,
    val persisted: Boolean,
)

internal fun sanitizeDisplayName(raw: String, fallback: String): String {
    fun clean(value: String): String = value.filterNot { c ->
        c.isISOControl() ||
            c.category == CharCategory.FORMAT ||
            c.category == CharCategory.LINE_SEPARATOR ||
            c.category == CharCategory.PARAGRAPH_SEPARATOR
    }.trim().take(64)
    return clean(raw).ifEmpty { clean(fallback).ifEmpty { "PC" } }
}

internal suspend fun <T> withCancellableSocket(block: (Socket) -> T): T = coroutineScope {
    val socket = Socket()
    val closer = launch(Dispatchers.IO, start = CoroutineStart.UNDISPATCHED) {
        try {
            awaitCancellation()
        } finally {
            runCatching { socket.close() }
        }
    }
    try {
        withContext(Dispatchers.IO) {
            try {
                socket.use(block)
            } catch (e: IOException) {
                currentCoroutineContext().ensureActive()
                throw e
            }
        }
    } finally {
        closer.cancel()
    }
}

class PairingClient(context: Context, private val pcs: PairedPcStore) {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)

    suspend fun pair(
        uri: String,
        phoneName: String,
        onVerificationCode: (String) -> Unit = {},
    ): PairingOutcome = PairingUri.parse(uri).let {
        pair(it.ip, it.port.toInt(), it.pin, it.name, phoneName, it.pk, onVerificationCode = onVerificationCode)
    }

    suspend fun pair(
        host: String,
        port: Int,
        pin: String,
        pcName: String,
        phoneName: String,
        expectedPc: ByteArray? = null,
        manualHost: String? = null,
        onVerificationCode: (String) -> Unit = {},
    ): PairingOutcome {
        val job = currentCoroutineContext()[Job]
        fun checkActive() {
            if (job?.isActive == false) throw CancellationException()
        }
        return withCancellableSocket { sock ->
            val (phone, init) = PairingHandshake.phoneStart(pcs.identity(), phoneName, pin, expectedPc)
            val active = connectivity.activeNetwork
            val activeCaps = active?.let(connectivity::getNetworkCapabilities)
            val preferredNetwork = when {
                activeCaps?.hasTransport(NetworkCapabilities.TRANSPORT_VPN) == true -> active
                activeCaps?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true -> active
                else -> null
            }
            val bound = preferredNetwork?.takeIf {
                try {
                    it.bindSocket(sock)
                    true
                } catch (_: IOException) {
                    // The preferred network may have disappeared since the capabilities check.
                    false
                }
            }
            val endpoint = if (bound == null) InetSocketAddress(host, port)
                else InetSocketAddress(bound.getByName(host), port)
            sock.connect(endpoint, 4_000)
            sock.soTimeout = 5_000
            val input = DataInputStream(sock.getInputStream().buffered())
            val output = DataOutputStream(sock.getOutputStream().buffered())
            HandshakeTransport.write(output, HandshakeFrameKind.PairInit, WireProtocol.encodeJson(init))
            val resp = WireProtocol.decodeJson<PairResp>(HandshakeTransport.readFrame(input, HandshakeFrameKind.PairResp))
            val (pending, confirmation) = phone.confirm(resp)
            val transcript = computePairTranscript(
                init.phoneEd25519Pk, resp.pcEd25519Pk, init.phoneX25519Eph, resp.pcX25519Eph,
                init.phoneNonce16b, resp.pcNonce16b,
            )
            val verificationCode = formatPairVerificationCode(transcript)
            checkActive()
            onVerificationCode(verificationCode)
            checkActive()
            HandshakeTransport.write(output, HandshakeFrameKind.PairConfirm, WireProtocol.encodeJson(confirmation))
            sock.soTimeout = PAIR_RESULT_TIMEOUT_MS
            val key = pending.finish(WireProtocol.decodeJson(HandshakeTransport.readFrame(input, HandshakeFrameKind.PairResult)))
            checkActive()
            val id = Base64.encodeToString(key, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
            val current = pcs.list()
            val existing = current.firstOrNull { it.id == id }
            val pc = PairedPc(
                id, sanitizeDisplayName(resp.pcName, pcName), Base64.encodeToString(key, Base64.NO_WRAP),
                sock.inetAddress.hostAddress ?: host, manualHost ?: existing?.manualHost, port,
                existing?.udpPort ?: 0, existing?.priority ?: ((current.maxOfOrNull { it.priority } ?: -1) + 1),
            )
            val persistNow = expectedPc != null
            if (persistNow) {
                checkActive()
                pcs.upsert(pc)
            }
            PairingOutcome(pc, verificationCode, persisted = persistNow)
        }
    }

    private companion object {
        const val PAIR_RESULT_TIMEOUT_MS = 50_000
    }
}

internal class HandshakeRejectedException(message: String) : IOException(message)

internal object HandshakeTransport {
    private const val MAX_PAYLOAD = 65_536
    private const val HEADER_SIZE = 8
    private const val LENGTH_OFFSET = 4
    private const val MAX_ERROR_BYTES = 512

    fun write(output: DataOutputStream, kind: HandshakeFrameKind, payload: ByteArray) {
        output.write(WireProtocol.encodeHandshakeFrame(kind, payload))
        output.flush()
    }

    fun readFrame(input: DataInputStream, expected: HandshakeFrameKind): ByteArray {
        val header = ByteArray(HEADER_SIZE).also(input::readFully)
        val size = ByteBuffer.wrap(header, LENGTH_OFFSET, Int.SIZE_BYTES).int
        if (size !in 0..MAX_PAYLOAD) throw IOException("Invalid handshake frame length")
        val frame = header.copyOf(HEADER_SIZE + size)
        input.readFully(frame, HEADER_SIZE, size)
        val (actual, payload) = WireProtocol.decodeHandshakeFrame(frame)
        if (actual == HandshakeFrameKind.Error) {
            val detail = payload.decodeToString(endIndex = minOf(payload.size, MAX_ERROR_BYTES))
                .filterNot { it.isISOControl() || it.category == CharCategory.FORMAT }.trim()
            throw HandshakeRejectedException(
                if (detail.isEmpty()) "PC rejected the handshake" else "PC rejected the handshake: $detail"
            )
        }
        if (actual != expected) throw IOException("Unexpected handshake frame: expected $expected, received $actual")
        return payload
    }
}
