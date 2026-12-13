package dev.wrenaudio.app.protocol

import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.charset.CharacterCodingException
import java.util.Base64
import kotlinx.serialization.KSerializer
import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerializationException
import kotlinx.serialization.descriptors.PrimitiveKind
import kotlinx.serialization.descriptors.PrimitiveSerialDescriptor
import kotlinx.serialization.encodeToString
import kotlinx.serialization.encoding.Decoder
import kotlinx.serialization.encoding.Encoder
import kotlinx.serialization.json.Json

enum class ProtocolError {
    InvalidMagic, UnsupportedVersion, InvalidSignature, InvalidProof, UnpairedDevice,
    ReplayDetected, DecryptionFailed, InvalidPacket, InvalidPairingUri, Serialization,
}

class ProtocolException(val error: ProtocolError, cause: Throwable? = null) :
    Exception(error.name, cause)

internal fun checkProtocol(condition: Boolean, error: ProtocolError = ProtocolError.InvalidPacket) {
    if (!condition) throw ProtocolException(error)
}

internal fun validPin(pin: String) = pin.length == 6 && pin.all { it in '0'..'9' }

private fun base64(bytes: ByteArray): String = Base64.getUrlEncoder().withoutPadding().encodeToString(bytes)

private fun decodeBytes(value: String, size: Int): ByteArray {
    val bytes = Base64.getUrlDecoder().decode(value)
    require(bytes.size == size && base64(bytes) == value) { "Invalid base64url byte field" }
    return bytes
}

// Use canonical base64url (no padding) for byte strings and "type" for controls.
internal abstract class FixedBytesSerializer(size: Int) : KSerializer<ByteArray> {
    private val width = size
    override val descriptor = PrimitiveSerialDescriptor("WrenAudio.Bytes$size", PrimitiveKind.STRING)

    override fun serialize(encoder: Encoder, value: ByteArray) {
        if (value.size != width) throw SerializationException("Incorrect byte field length")
        encoder.encodeString(base64(value))
    }

    override fun deserialize(decoder: Decoder): ByteArray {
        return try {
            decodeBytes(decoder.decodeString(), width)
        } catch (e: IllegalArgumentException) {
            throw SerializationException("Invalid base64url byte field", e)
        }
    }
}

internal object Bytes16 : FixedBytesSerializer(16)
internal object Bytes32 : FixedBytesSerializer(32)
internal object Bytes64 : FixedBytesSerializer(64)

@Serializable
enum class CodecPreset {
    Opus5ms, Opus10ms, RawPcm5ms;

    val sampleRate get() = 48_000
    val frameSamples get() = if (this == Opus10ms) 480 else 240
    fun channels(speaker: Boolean) = if (speaker) 2 else 1
}

enum class HandshakeFrameKind(val wire: Int) {
    PairInit(1), PairResp(2), PairConfirm(3), PairResult(4),
    AuthInit(0x11), AuthResp(0x12), AuthFinish(0x13), Error(0xff),
}

object WireProtocol {
    @PublishedApi
    internal val json = Json { classDiscriminator = "type"; ignoreUnknownKeys = true }

    inline fun <reified T> encodeJson(value: T): ByteArray = try {
        json.encodeToString(value).encodeToByteArray()
    } catch (e: IllegalArgumentException) {
        throw ProtocolException(ProtocolError.Serialization, e)
    }

    inline fun <reified T> decodeJson(payload: ByteArray): T = try {
        json.decodeFromString(payload.decodeToString(throwOnInvalidSequence = true))
    } catch (e: IllegalArgumentException) {
        throw ProtocolException(ProtocolError.Serialization, e)
    } catch (e: CharacterCodingException) {
        throw ProtocolException(ProtocolError.Serialization, e)
    }

    fun encodeHandshakeFrame(kind: HandshakeFrameKind, payload: ByteArray): ByteArray {
        checkProtocol(payload.size <= Int.MAX_VALUE - 8)
        return ByteBuffer.allocate(8 + payload.size)
            .put(byteArrayOf(0x57, 0x41, 1, kind.wire.toByte()))
            .putInt(payload.size).put(payload).array()
    }

    fun decodeHandshakeFrame(frame: ByteArray): Pair<HandshakeFrameKind, ByteArray> {
        checkProtocol(frame.size >= 8)
        checkProtocol(frame[0] == 0x57.toByte() && frame[1] == 0x41.toByte(), ProtocolError.InvalidMagic)
        checkProtocol(frame[2] == 1.toByte(), ProtocolError.UnsupportedVersion)
        val kind = HandshakeFrameKind.entries.find { it.wire == frame[3].toUByte().toInt() }
            ?: throw ProtocolException(ProtocolError.InvalidPacket)
        checkProtocol(ByteBuffer.wrap(frame, 4, 4).int == frame.size - 8)
        return kind to frame.copyOfRange(8, frame.size)
    }
}

@Serializable
data class PairInit(
    @SerialName("phone_name") val phoneName: String,
    @SerialName("phone_ed25519_pk") @Serializable(with = Bytes32::class) val phoneEd25519Pk: ByteArray,
    @SerialName("phone_x25519_eph") @Serializable(with = Bytes32::class) val phoneX25519Eph: ByteArray,
    @SerialName("phone_nonce_16b") @Serializable(with = Bytes16::class) val phoneNonce16b: ByteArray,
)

@Serializable
data class PairResp(
    @SerialName("pc_name") val pcName: String,
    @SerialName("pc_ed25519_pk") @Serializable(with = Bytes32::class) val pcEd25519Pk: ByteArray,
    @SerialName("pc_x25519_eph") @Serializable(with = Bytes32::class) val pcX25519Eph: ByteArray,
    @SerialName("pc_nonce_16b") @Serializable(with = Bytes16::class) val pcNonce16b: ByteArray,
    @SerialName("pc_proof") @Serializable(with = Bytes32::class) val pcProof: ByteArray,
    @SerialName("pc_sig") @Serializable(with = Bytes64::class) val pcSig: ByteArray,
)

@Serializable
data class PairConfirm(
    @SerialName("phone_proof") @Serializable(with = Bytes32::class) val phoneProof: ByteArray,
    @SerialName("phone_sig") @Serializable(with = Bytes64::class) val phoneSig: ByteArray,
)

@Serializable
data class PairResult(
    @SerialName("ok") val ok: Boolean,
    @SerialName("pc_id") val pcId: String,
)

@Serializable
data class AuthInit(
    @SerialName("phone_ed25519_pk") @Serializable(with = Bytes32::class) val phoneEd25519Pk: ByteArray,
    @SerialName("phone_x25519_eph") @Serializable(with = Bytes32::class) val phoneX25519Eph: ByteArray,
    @SerialName("phone_nonce_16b") @Serializable(with = Bytes16::class) val phoneNonce16b: ByteArray,
)

@Serializable
data class AuthResp(
    @SerialName("pc_ed25519_pk") @Serializable(with = Bytes32::class) val pcEd25519Pk: ByteArray,
    @SerialName("pc_x25519_eph") @Serializable(with = Bytes32::class) val pcX25519Eph: ByteArray,
    @SerialName("pc_nonce_16b") @Serializable(with = Bytes16::class) val pcNonce16b: ByteArray,
    @SerialName("pc_sig") @Serializable(with = Bytes64::class) val pcSig: ByteArray,
    @SerialName("udp_port") val udpPort: UShort,
    @SerialName("session_token_u64") val sessionTokenU64: ULong,
)

@Serializable
data class AuthFinish(
    @SerialName("phone_sig") @Serializable(with = Bytes64::class) val phoneSig: ByteArray,
)

@Serializable
sealed interface ControlMessage {
    @Serializable
    @SerialName("Ping")
    data class Ping(
        @SerialName("timestamp_ms") val timestampMs: ULong,
    ) : ControlMessage

    @Serializable
    @SerialName("Pong")
    data class Pong(
        @SerialName("timestamp_ms") val timestampMs: ULong,
    ) : ControlMessage

    @Serializable
    @SerialName("StartMic")
    data class StartMic(
        @SerialName("stream_id") val streamId: UShort,
        @SerialName("codec") val codec: CodecPreset,
        @SerialName("noise_suppression") val noiseSuppression: Boolean,
        @SerialName("gain_db") val gainDb: Float,
    ) : ControlMessage

    @Serializable
    @SerialName("StopMic")
    data class StopMic(
        @SerialName("stream_id") val streamId: UShort,
    ) : ControlMessage

    @Serializable
    @SerialName("StartSpeaker")
    data class StartSpeaker(
        @SerialName("stream_id") val streamId: UShort,
        @SerialName("codec") val codec: CodecPreset,
        @SerialName("volume") val volume: Float,
        @SerialName("muted") val muted: Boolean,
    ) : ControlMessage

    @Serializable
    @SerialName("StopSpeaker")
    data class StopSpeaker(
        @SerialName("stream_id") val streamId: UShort,
    ) : ControlMessage

    @Serializable
    @SerialName("SetSpeakerVolume")
    data class SetSpeakerVolume(
        @SerialName("volume") val volume: Float,
        @SerialName("muted") val muted: Boolean,
    ) : ControlMessage

    @Serializable
    @SerialName("SetMicConfig")
    data class SetMicConfig(
        @SerialName("gain_db") val gainDb: Float,
        @SerialName("noise_suppression") val noiseSuppression: Boolean,
        @SerialName("noise_gate_db") val noiseGateDb: Float,
    ) : ControlMessage

    @Serializable
    @SerialName("SetAudioQuality")
    data class SetAudioQuality(val codec: CodecPreset) : ControlMessage

    @Serializable
    @SerialName("AudioQuality")
    data class AudioQuality(val codec: CodecPreset) : ControlMessage

    @Serializable
    @SerialName("PhoneState")
    data class PhoneState(
        @SerialName("mic_active") val micActive: Boolean,
        @SerialName("speaker_active") val speakerActive: Boolean,
        @SerialName("privacy_muted") val privacyMuted: Boolean,
        @SerialName("battery_pct") val batteryPct: UByte,
        @SerialName("charging") val charging: Boolean,
        @SerialName("route") val route: String,
        @SerialName("audio_quality_control") val audioQualityControl: Boolean = false,
    ) : ControlMessage
}

class PairingUri(ip: String, val port: UShort, pk: ByteArray, val pin: String, val name: String) {
    val ip: String = normalizeIp(ip)
    private val publicKey = pk.copyOf()
    val pk: ByteArray get() = publicKey.copyOf()

    init {
        checkProtocol(port != 0.toUShort() && pk.size == 32 && validPin(pin), ProtocolError.InvalidPairingUri)
    }

    override fun toString() =
        "wrenaudio://pair?v=1&ip=$ip&port=$port&pk=${base64(publicKey)}&pin=$pin&name=${percentEncode(name)}"

    companion object {
        fun parse(uri: String): PairingUri {
            val prefix = "wrenaudio://pair?"
            val error = ProtocolError.InvalidPairingUri
            checkProtocol(uri.startsWith(prefix) && '#' !in uri, error)
            val fields = mutableMapOf<String, String>()
            for (part in uri.removePrefix(prefix).split('&')) {
                val parts = part.split('=', limit = 2)
                checkProtocol(parts.size == 2 && fields.put(parts[0], parts[1]) == null, error)
            }
            fun get(key: String) = fields[key] ?: throw ProtocolException(error)
            checkProtocol(fields.size == 6, error)
            checkProtocol(get("v") == "1", ProtocolError.UnsupportedVersion)
            val port = get("port")
            checkProtocol(port.isNotEmpty() && port.all { it in '0'..'9' }, error)
            return try {
                PairingUri(get("ip"), port.toUShort(), decodeBytes(get("pk"), 32), get("pin"), percentDecode(get("name")))
            } catch (e: IllegalArgumentException) {
                throw ProtocolException(error, e)
            } catch (e: CharacterCodingException) {
                throw ProtocolException(error, e)
            }
        }
    }
}

private fun ipv4(text: String): List<Int> {
    val error = ProtocolError.InvalidPairingUri
    val parts = text.split('.')
    checkProtocol(parts.size == 4, error)
    return parts.map {
        checkProtocol(it.isNotEmpty() && (it.length == 1 || it[0] != '0') && it.all { c -> c in '0'..'9' }, error)
        it.toUByteOrNull()?.toInt() ?: throw ProtocolException(error)
    }
}

private fun normalizeIp(text: String): String {
    if (':' !in text) return ipv4(text).joinToString(".")
    val error = ProtocolError.InvalidPairingUri
    var address = text
    if ('.' in text) {
        val v4 = ipv4(text.substringAfterLast(':'))
        val high = ((v4[0] shl 8) or v4[1]).toString(16)
        val low = ((v4[2] shl 8) or v4[3]).toString(16)
        address = text.substringBeforeLast(':') + ":$high:$low"
    }
    val sides = address.split("::")
    checkProtocol(sides.size <= 2, error)
    fun words(side: String): List<Int> = if (side.isEmpty()) emptyList() else side.split(':').map {
        checkProtocol(it.length in 1..4 && it.all { c -> c in '0'..'9' || c in 'a'..'f' || c in 'A'..'F' }, error)
        it.toInt(16)
    }
    val left = words(sides.first())
    val right = if (sides.size == 2) words(sides.last()) else emptyList()
    val gap = 8 - left.size - right.size
    checkProtocol(if (sides.size == 2) gap > 0 else gap == 0, error)
    val all = left + List(gap) { 0 } + right
    if (all.take(5).all { it == 0 } && all[5] == 0xffff) {
        return "::ffff:" + listOf(all[6] shr 8, all[6] and 255, all[7] shr 8, all[7] and 255).joinToString(".")
    }
    var bestStart = 0
    var bestLength = 1
    var i = 0
    while (i < 8) {
        if (all[i] != 0) {
            i++
        } else {
            val start = i
            while (i < 8 && all[i] == 0) i++
            if (i - start > bestLength) {
                bestStart = start
                bestLength = i - start
            }
        }
    }
    fun hex(words: List<Int>) = words.joinToString(":") { it.toString(16) }
    return if (bestLength == 1) hex(all) else hex(all.take(bestStart)) + "::" + hex(all.drop(bestStart + bestLength))
}

private const val HEX = "0123456789ABCDEF"

private fun percentEncode(value: String): String = buildString {
    for (byte in value.encodeToByteArray()) {
        val b = byte.toInt() and 255
        val c = b.toChar()
        if (c in 'A'..'Z' || c in 'a'..'z' || c in '0'..'9' || c in "-._~") append(c)
        else append('%').append(HEX[b shr 4]).append(HEX[b and 15])
    }
}

private fun percentDecode(value: String): String {
    val input = value.encodeToByteArray()
    val out = ByteArrayOutputStream()
    var i = 0
    fun digit(): Int {
        checkProtocol(i < input.size, ProtocolError.InvalidPairingUri)
        val c = input[i++].toInt().toChar()
        val d = HEX.indexOf(c.uppercaseChar())
        checkProtocol(d >= 0, ProtocolError.InvalidPairingUri)
        return d
    }
    while (i < input.size) {
        val b = input[i++].toInt()
        out.write(if (b == 37) digit() * 16 + digit() else b)
    }
    return out.toByteArray().decodeToString(throwOnInvalidSequence = true)
}

data class AudioPacketHeader(
    val flags: UByte,
    val streamId: UShort,
    val seq: UInt,
    val timestampSamples: UInt,
    val sessionTokenLow32: UInt,
) {
    fun encode(): ByteArray = ByteArray(SIZE).also(::encodeInto)

    internal fun encodeInto(out: ByteArray) {
        out[0] = MAGIC_VER.toByte()
        out[1] = flags.toByte()
        out[2] = (streamId.toInt() ushr 8).toByte()
        out[3] = streamId.toByte()
        out.putUInt(4, seq)
        out.putUInt(8, timestampSamples)
        out.putUInt(12, sessionTokenLow32)
    }

    fun nonce(): ByteArray = ByteArray(12).also(::nonceInto)

    internal fun nonceInto(out: ByteArray) {
        // The other bytes are zero in both a fresh nonce and the reusable scratch buffer.
        out[2] = (streamId.toInt() ushr 8).toByte()
        out[3] = streamId.toByte()
        out.putUInt(8, seq)
    }

    internal fun validate(payloadLength: Int) {
        checkProtocol(flags.toInt() and 0xf0 == 0 && (flags.toInt() and BIND == 0 || payloadLength == 0))
    }

    companion object {
        const val MAGIC_VER = 0xA1
        const val SIZE = 16
        const val SPEAKER = 1
        const val RAW_PCM = 2
        const val BIND = 4
        const val DTX_SILENCE = 8

        fun decode(data: ByteArray): AudioPacketHeader {
            checkProtocol(data.size >= SIZE)
            checkProtocol(data[0].toUByte().toInt() == MAGIC_VER, ProtocolError.InvalidMagic)
            return AudioPacketHeader(
                data[1].toUByte(), ((data[2].toUByte().toInt() shl 8) or data[3].toUByte().toInt()).toUShort(),
                data.readUInt(4), data.readUInt(8), data.readUInt(12),
            )
        }
    }
}

data class AudioPacketFilter(
    val streamId: UShort,
    val sessionTokenLow32: UInt,
    val speaker: Boolean,
    val bind: Boolean,
    val rawPcm: Boolean,
) {
    fun matches(header: AudioPacketHeader): Boolean {
        val wireFlags = header.flags.toInt()
        return header.streamId == streamId &&
            header.sessionTokenLow32 == sessionTokenLow32 &&
            ((wireFlags and AudioPacketHeader.SPEAKER) != 0) == speaker &&
            ((wireFlags and AudioPacketHeader.BIND) != 0) == bind &&
            ((wireFlags and AudioPacketHeader.RAW_PCM) != 0) == rawPcm
    }

    companion object {
        fun forSpeaker(streamId: UShort, sessionTokenLow32: UInt, codec: CodecPreset): AudioPacketFilter =
            AudioPacketFilter(
                streamId = streamId,
                sessionTokenLow32 = sessionTokenLow32,
                speaker = true,
                bind = false,
                rawPcm = codec == CodecPreset.RawPcm5ms,
            )
    }
}

private fun ByteArray.putUInt(offset: Int, value: UInt) {
    this[offset] = (value shr 24).toByte()
    this[offset + 1] = (value shr 16).toByte()
    this[offset + 2] = (value shr 8).toByte()
    this[offset + 3] = value.toByte()
}

private fun ByteArray.readUInt(offset: Int): UInt =
    (this[offset].toUByte().toUInt() shl 24) or (this[offset + 1].toUByte().toUInt() shl 16) or
        (this[offset + 2].toUByte().toUInt() shl 8) or this[offset + 3].toUByte().toUInt()

/** Never reuse a (key, stream ID, sequence) tuple, even after stopping a stream. */
fun sealAudioPacket(key: ByteArray, header: AudioPacketHeader, plaintext: ByteArray): ByteArray =
    AudioPacketCipher(key).use { it.sealToBytes(header, plaintext) }

/** Supply the replay window for the expected direction and stream ID. */
fun openAudioPacket(
    key: ByteArray,
    replay: ReplayWindow,
    datagram: ByteArray,
    expected: AudioPacketFilter? = null,
): Pair<AudioPacketHeader, ByteArray> = AudioPacketCipher(key).use { it.openToBytes(replay, datagram, expected) }
