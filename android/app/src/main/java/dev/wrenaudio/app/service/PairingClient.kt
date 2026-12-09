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
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.net.InetSocketAddress
import java.net.Socket
import java.nio.ByteBuffer

class PairingClient(context: Context, private val pcs: PairedPcStore) {
    private val connectivity = context.getSystemService(ConnectivityManager::class.java)

    suspend fun pair(uri: String, phoneName: String): PairedPc = PairingUri.parse(uri).let {
        pair(it.ip, it.port.toInt(), it.pin, it.name, phoneName, it.pk)
    }

    suspend fun pair(
        host: String,
        port: Int,
        pin: String,
        pcName: String,
        phoneName: String,
        expectedPc: ByteArray? = null,
        manualHost: String? = null,
    ): PairedPc = withContext(Dispatchers.IO) {
        val (phone, init) = PairingHandshake.phoneStart(pcs.identity(), phoneName, pin, expectedPc)
        val wifi = connectivity.activeNetwork?.takeIf {
            connectivity.getNetworkCapabilities(it)?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        }
        Socket().use { socket ->
            val boundWifi = wifi?.takeIf {
                try {
                    it.bindSocket(socket)
                    true
                } catch (_: IOException) {
                    // The Wi-Fi network may have disappeared since the capabilities check.
                    false
                }
            }
            val endpoint = if (boundWifi == null) InetSocketAddress(host, port)
                else InetSocketAddress(boundWifi.getByName(host), port)
            socket.connect(endpoint, 4_000)
            socket.soTimeout = 5_000
            val input = DataInputStream(socket.getInputStream().buffered())
            val output = DataOutputStream(socket.getOutputStream().buffered())
            HandshakeTransport.write(output, HandshakeFrameKind.PairInit, WireProtocol.encodeJson(init))
            val resp = WireProtocol.decodeJson<PairResp>(HandshakeTransport.readFrame(input, HandshakeFrameKind.PairResp))
            val (pending, confirmation) = phone.confirm(resp)
            HandshakeTransport.write(output, HandshakeFrameKind.PairConfirm, WireProtocol.encodeJson(confirmation))
            val key = pending.finish(WireProtocol.decodeJson(HandshakeTransport.readFrame(input, HandshakeFrameKind.PairResult)))
            val id = Base64.encodeToString(key, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
            val current = pcs.list()
            val existing = current.firstOrNull { it.id == id }
            PairedPc(id, resp.pcName.ifBlank { pcName }, Base64.encodeToString(key, Base64.NO_WRAP), socket.inetAddress.hostAddress ?: host,
                manualHost ?: existing?.manualHost, port, existing?.udpPort ?: 0,
                existing?.priority ?: ((current.maxOfOrNull { it.priority } ?: -1) + 1)).also(pcs::upsert)
        }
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
