package dev.wrenaudio.app.service

import android.util.Base64
import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.data.PairedPcStore
import dev.wrenaudio.app.protocol.HandshakeFrameKind
import dev.wrenaudio.app.protocol.PairingHandshake
import dev.wrenaudio.app.protocol.PairingUri
import dev.wrenaudio.app.protocol.WireProtocol
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.DataInputStream
import java.io.DataOutputStream
import java.net.InetSocketAddress
import java.net.Socket

class PairingClient(private val pcs: PairedPcStore) {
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
        Socket().use { socket ->
            socket.connect(InetSocketAddress(host, port), 4_000)
            socket.soTimeout = 5_000
            val input = DataInputStream(socket.getInputStream().buffered())
            val output = DataOutputStream(socket.getOutputStream().buffered())
            HandshakeTransport.write(output, "PairInit", WireProtocol.encodeJson(init))
            val (pending, confirmation) = phone.confirm(
                WireProtocol.decodeJson(HandshakeTransport.read(input, "PairResp"))
            )
            HandshakeTransport.write(output, "PairConfirm", WireProtocol.encodeJson(confirmation))
            val key = pending.finish(WireProtocol.decodeJson(HandshakeTransport.read(input, "PairResult")))
            val id = Base64.encodeToString(key, Base64.URL_SAFE or Base64.NO_WRAP or Base64.NO_PADDING)
            val current = pcs.list()
            val existing = current.firstOrNull { it.id == id }
            PairedPc(id, pcName, Base64.encodeToString(key, Base64.NO_WRAP), socket.inetAddress.hostAddress ?: host,
                manualHost ?: existing?.manualHost, port, existing?.udpPort ?: 0,
                existing?.priority ?: ((current.maxOfOrNull { it.priority } ?: -1) + 1)).also(pcs::upsert)
        }
    }
}

internal object HandshakeTransport {
    private const val MAX_PAYLOAD = 65_536

    private fun kind(name: String): HandshakeFrameKind = HandshakeFrameKind.values().first {
        it.name.replace("_", "").equals(name, ignoreCase = true)
    }

    fun write(output: DataOutputStream, name: String, payload: ByteArray) {
        output.write(WireProtocol.encodeHandshakeFrame(kind(name), payload))
        output.flush()
    }

    // Derive the length-field layout from the shared wire encoder rather than duplicating
    // the framing constants, then read exactly one bounded frame from the TCP stream.
    private data class Layout(val header: Int, val offset: Int, val width: Int, val little: Boolean, val bias: Long) {
        fun length(bytes: ByteArray): Long {
            var value = 0L
            repeat(width) { index ->
                val i = if (little) width - index - 1 else index
                value = (value shl 8) or (bytes[offset + i].toLong() and 0xff)
            }
            return value
        }
    }

    private val layout: Layout by lazy {
        val probeSizes = listOf(17, 33, 275)
        val frames = probeSizes.map { n ->
            WireProtocol.encodeHandshakeFrame(kind("PairInit"), ByteArray(n) { 0x5a })
        }
        val header = frames.first().size - probeSizes.first()
        check(header in 2..64 && frames.zip(probeSizes).all { (frame, n) -> frame.size == header + n })
        val candidates = sequence {
            for (width in listOf(4, 2)) for (offset in 0..(header - width))
                for (little in listOf(false, true)) yield(Layout(header, offset, width, little, 0))
        }
        candidates.map { it.copy(bias = it.length(frames.first()) - probeSizes.first()) }
            .first { candidate ->
                candidate.bias in -64L..64L &&
                    frames.zip(probeSizes).all { (frame, n) -> candidate.length(frame) - candidate.bias == n.toLong() }
            }
    }

    fun read(input: DataInputStream, expected: String): ByteArray {
        val frameLayout = layout
        val header = ByteArray(frameLayout.header).also(input::readFully)
        val size = frameLayout.length(header) - frameLayout.bias
        require(size in 0L..MAX_PAYLOAD.toLong()) { "Invalid handshake frame length" }
        val frame = header.copyOf(header.size + size.toInt())
        input.readFully(frame, header.size, size.toInt())
        val (actual, payload) = WireProtocol.decodeHandshakeFrame(frame)
        require(actual == kind(expected)) { "Unexpected handshake frame" }
        return payload
    }
}
