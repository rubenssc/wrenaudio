package dev.wrenaudio.app.protocol

import java.nio.ByteBuffer
import java.security.GeneralSecurityException
import java.security.InvalidAlgorithmParameterException
import java.security.MessageDigest
import java.security.NoSuchAlgorithmException
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.Mac
import javax.crypto.spec.IvParameterSpec
import javax.crypto.spec.SecretKeySpec
import javax.security.auth.DestroyFailedException
import javax.security.auth.Destroyable
import org.bouncycastle.crypto.params.Ed25519PrivateKeyParameters
import org.bouncycastle.crypto.params.Ed25519PublicKeyParameters
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.bouncycastle.crypto.params.X25519PublicKeyParameters
import org.bouncycastle.crypto.signers.Ed25519Signer

private val random = SecureRandom()

class IdentityKeypair private constructor(private val key: Ed25519PrivateKeyParameters) {
    fun toBytes(): ByteArray = key.encoded
    fun publicKey(): ByteArray = key.generatePublicKey().encoded
    fun fingerprintHex16(): String = fingerprint(publicKey())

    fun sign(data: ByteArray): ByteArray = Ed25519Signer().run {
        init(true, key)
        update(data, 0, data.size)
        generateSignature()
    }

    companion object {
        fun generate() = IdentityKeypair(Ed25519PrivateKeyParameters(random))

        fun fromBytes(seed: ByteArray): IdentityKeypair {
            checkProtocol(seed.size == 32, ProtocolError.InvalidSignature)
            return IdentityKeypair(Ed25519PrivateKeyParameters(seed, 0))
        }

        fun verify(pk: ByteArray, data: ByteArray, sig: ByteArray) {
            checkProtocol(pk.size == 32 && sig.size == 64, ProtocolError.InvalidSignature)
            val verified = Ed25519Signer().run {
                init(false, Ed25519PublicKeyParameters(pk, 0))
                update(data, 0, data.size)
                verifySignature(sig)
            }
            checkProtocol(verified, ProtocolError.InvalidSignature)
        }
    }
}

private fun fingerprint(pk: ByteArray): String = MessageDigest.getInstance("SHA-256").digest(pk)
    .take(8).joinToString("") { it.toUByte().toString(16).padStart(2, '0') }

private fun transcript(label: String, vararg inputs: ByteArray): ByteArray {
    val hash = MessageDigest.getInstance("SHA-256")
    hash.update(label.encodeToByteArray())
    inputs.forEachIndexed { i, input ->
        checkProtocol(input.size == if (i < 4) 32 else 16)
        hash.update(input)
    }
    return hash.digest()
}

private const val PAIR_CODE_HEX = "0123456789ABCDEF"

fun formatPairVerificationCode(transcript: ByteArray): String {
    checkProtocol(transcript.size == 32)
    return buildString(14) {
        for (i in 0 until 6) {
            if (i == 2 || i == 4) append(' ')
            val b = transcript[i].toInt() and 0xff
            append(PAIR_CODE_HEX[b ushr 4])
            append(PAIR_CODE_HEX[b and 0x0f])
        }
    }
}

fun computePairTranscript(
    phonePk: ByteArray, pcPk: ByteArray, phoneEph: ByteArray, pcEph: ByteArray,
    phoneNonce: ByteArray, pcNonce: ByteArray,
): ByteArray = transcript("wrenaudio-pair-v1", phonePk, pcPk, phoneEph, pcEph, phoneNonce, pcNonce)

fun computeAuthTranscript(
    phonePk: ByteArray, pcPk: ByteArray, phoneEph: ByteArray, pcEph: ByteArray,
    phoneNonce: ByteArray, pcNonce: ByteArray,
): ByteArray = transcript("wrenaudio-auth-v1", phonePk, pcPk, phoneEph, pcEph, phoneNonce, pcNonce)

private fun hmac(key: ByteArray, vararg parts: ByteArray): ByteArray = Mac.getInstance("HmacSHA256").run {
    init(SecretKeySpec(key, "HmacSHA256"))
    parts.forEach { update(it) }
    doFinal()
}

private fun proof(pin: ByteArray, role: String, transcript: ByteArray, secret: ByteArray): ByteArray =
    hmac(pin, role.encodeToByteArray(), transcript, secret)

private fun proofPin(pin: String): ByteArray {
    checkProtocol(validPin(pin), ProtocolError.InvalidProof)
    return pin.encodeToByteArray()
}

private fun signed(label: String, transcript: ByteArray) = label.encodeToByteArray() + transcript

internal class Ephemeral {
    private val key = X25519PrivateKeyParameters(random)
    val publicKey: ByteArray = key.generatePublicKey().encoded
    val nonce = ByteArray(16).also(random::nextBytes)

    fun agree(peer: ByteArray): ByteArray {
        checkProtocol(peer.size == 32)
        return try {
            ByteArray(32).also { key.generateSecret(X25519PublicKeyParameters(peer, 0), it, 0) }
        } catch (e: IllegalStateException) {
            throw ProtocolException(ProtocolError.InvalidPacket, e)
        }
    }
}

/** The PC must only call pcRespond while pairing mode is active. */
object PairingHandshake {
    fun phoneStart(
        identity: IdentityKeypair,
        phoneName: String,
        pin: String,
        expectedPc: ByteArray? = null,
    ): Pair<PairingPhone, PairInit> {
        val secretPin = proofPin(pin)
        val eph = Ephemeral()
        return PairingPhone(identity, eph, secretPin, expectedPc?.copyOf()) to
            PairInit(phoneName, identity.publicKey(), eph.publicKey.copyOf(), eph.nonce.copyOf())
    }

    fun pcRespond(
        identity: IdentityKeypair,
        pcName: String,
        pin: String,
        init: PairInit,
    ): Pair<PairingPc, PairResp> {
        val secretPin = proofPin(pin)
        val eph = Ephemeral()
        val pk = identity.publicKey()
        try {
            val t = computePairTranscript(
                init.phoneEd25519Pk, pk, init.phoneX25519Eph, eph.publicKey, init.phoneNonce16b, eph.nonce,
            )
            val shared = eph.agree(init.phoneX25519Eph)
            return PairingPc(init.phoneEd25519Pk.copyOf(), fingerprint(pk), t, shared, secretPin) to
                PairResp(pcName, pk, eph.publicKey, eph.nonce, proof(secretPin, "pc", t, shared),
                    identity.sign(signed("wrenaudio-pair-pc-v1", t)))
        } catch (e: ProtocolException) {
            secretPin.fill(0)
            throw e
        }
    }
}

class PairingPhone internal constructor(
    private val identity: IdentityKeypair,
    ephemeral: Ephemeral,
    private val pin: ByteArray,
    private val expectedPc: ByteArray?,
) {
    private var ephemeral: Ephemeral? = ephemeral

    fun confirm(resp: PairResp): Pair<AwaitPairResult, PairConfirm> {
        val eph = ephemeral ?: throw ProtocolException(ProtocolError.InvalidPacket)
        ephemeral = null
        try {
            checkProtocol(expectedPc == null || expectedPc.contentEquals(resp.pcEd25519Pk),
                ProtocolError.InvalidSignature)
            val t = computePairTranscript(
                identity.publicKey(), resp.pcEd25519Pk, eph.publicKey, resp.pcX25519Eph,
                eph.nonce, resp.pcNonce16b,
            )
            IdentityKeypair.verify(resp.pcEd25519Pk, signed("wrenaudio-pair-pc-v1", t), resp.pcSig)
            val shared = eph.agree(resp.pcX25519Eph)
            try {
                checkProtocol(MessageDigest.isEqual(proof(pin, "pc", t, shared), resp.pcProof),
                    ProtocolError.InvalidProof)
                return AwaitPairResult(resp.pcEd25519Pk.copyOf()) to PairConfirm(
                    proof(pin, "phone", t, shared), identity.sign(signed("wrenaudio-pair-phone-v1", t)),
                )
            } finally {
                shared.fill(0)
            }
        } finally {
            pin.fill(0)
        }
    }
}

class PairingPc internal constructor(
    private val phonePk: ByteArray,
    private val pcId: String,
    private val transcript: ByteArray,
    shared: ByteArray,
    private val pin: ByteArray,
) {
    private var shared: ByteArray? = shared

    /** On success, persist the returned phone key before sending the result. */
    fun finish(confirm: PairConfirm): Pair<ByteArray, PairResult> {
        val secret = shared ?: throw ProtocolException(ProtocolError.InvalidPacket)
        shared = null
        try {
            IdentityKeypair.verify(phonePk, signed("wrenaudio-pair-phone-v1", transcript), confirm.phoneSig)
            checkProtocol(MessageDigest.isEqual(proof(pin, "phone", transcript, secret), confirm.phoneProof),
                ProtocolError.InvalidProof)
            return phonePk to PairResult(true, pcId)
        } finally {
            secret.fill(0)
            pin.fill(0)
        }
    }
}

class AwaitPairResult internal constructor(pcPk: ByteArray) {
    private var pcPk: ByteArray? = pcPk

    fun finish(result: PairResult): ByteArray {
        val pk = pcPk ?: throw ProtocolException(ProtocolError.InvalidPacket)
        pcPk = null
        checkProtocol(result.ok && result.pcId == fingerprint(pk), ProtocolError.InvalidProof)
        return pk
    }
}

class SessionKeys private constructor(
    val kCtrlC2s: ByteArray,
    val kCtrlS2c: ByteArray,
    val kUdpMic: ByteArray,
    val kUdpSpk: ByteArray,
) : AutoCloseable {
    override fun close() {
        listOf(kCtrlC2s, kCtrlS2c, kUdpMic, kUdpSpk).forEach { it.fill(0) }
    }

    companion object {
        fun derive(transcript: ByteArray, shared: ByteArray): SessionKeys {
            checkProtocol(transcript.size == 32 && shared.size == 32)
            val prk = hmac(transcript, shared)
            // RFC 5869 HKDF-Expand for exactly one SHA-256 output block.
            fun key(label: String) = hmac(prk, label.encodeToByteArray(), byteArrayOf(1))
            try {
                return SessionKeys(key("wrenaudio-k-ctrl-c2s-v1"), key("wrenaudio-k-ctrl-s2c-v1"),
                    key("wrenaudio-k-udp-mic-v1"), key("wrenaudio-k-udp-spk-v1"))
            } finally {
                prk.fill(0)
            }
        }
    }
}

object SessionHandshake {
    fun phoneStart(identity: IdentityKeypair, expectedPc: ByteArray): Pair<SessionPhone, AuthInit> {
        val eph = Ephemeral()
        return SessionPhone(identity, expectedPc.copyOf(), eph) to
            AuthInit(identity.publicKey(), eph.publicKey.copyOf(), eph.nonce.copyOf())
    }

    fun pcRespond(
        identity: IdentityKeypair,
        init: AuthInit,
        isPaired: (ByteArray) -> Boolean,
        udpPort: UShort,
    ): Pair<SessionPc, AuthResp> {
        checkProtocol(isPaired(init.phoneEd25519Pk.copyOf()), ProtocolError.UnpairedDevice)
        val eph = Ephemeral()
        val pk = identity.publicKey()
        val h = computeAuthTranscript(
            init.phoneEd25519Pk, pk, init.phoneX25519Eph, eph.publicKey, init.phoneNonce16b, eph.nonce,
        )
        val shared = eph.agree(init.phoneX25519Eph)
        return SessionPc(init.phoneEd25519Pk.copyOf(), h, shared) to AuthResp(
            pk, eph.publicKey, eph.nonce, identity.sign(signed("wrenaudio-auth-pc-v1", h)),
            udpPort, random.nextLong().toULong(),
        )
    }
}

class SessionPhone internal constructor(
    private val identity: IdentityKeypair,
    private val expectedPc: ByteArray,
    ephemeral: Ephemeral,
) {
    private var ephemeral: Ephemeral? = ephemeral

    fun finish(resp: AuthResp): Pair<SessionKeys, AuthFinish> {
        val eph = ephemeral ?: throw ProtocolException(ProtocolError.InvalidPacket)
        ephemeral = null
        checkProtocol(expectedPc.contentEquals(resp.pcEd25519Pk), ProtocolError.UnpairedDevice)
        val h = computeAuthTranscript(
            identity.publicKey(), resp.pcEd25519Pk, eph.publicKey, resp.pcX25519Eph, eph.nonce, resp.pcNonce16b,
        )
        IdentityKeypair.verify(resp.pcEd25519Pk, signed("wrenaudio-auth-pc-v1", h), resp.pcSig)
        val shared = eph.agree(resp.pcX25519Eph)
        try {
            return SessionKeys.derive(h, shared) to AuthFinish(identity.sign(signed("wrenaudio-auth-phone-v1", h)))
        } finally {
            shared.fill(0)
        }
    }
}

class SessionPc internal constructor(
    private val phonePk: ByteArray,
    private val transcript: ByteArray,
    shared: ByteArray,
) {
    private var shared: ByteArray? = shared

    fun finish(finish: AuthFinish): SessionKeys {
        val secret = shared ?: throw ProtocolException(ProtocolError.InvalidPacket)
        shared = null
        try {
            IdentityKeypair.verify(phonePk, signed("wrenaudio-auth-phone-v1", transcript), finish.phoneSig)
            return SessionKeys.derive(transcript, secret)
        } finally {
            secret.fill(0)
        }
    }
}

class ReplayWindow {
    private var highest = 0uL
    private var seen = 0uL

    fun check(seq: ULong) {
        if (seen != 0uL && seq <= highest) {
            val age = highest - seq
            checkProtocol(age < 64uL && (seen and (1uL shl age.toInt())) == 0uL, ProtocolError.ReplayDetected)
        }
    }

    fun accept(seq: ULong) {
        check(seq)
        if (seen == 0uL || seq > highest) {
            val gap = seq - highest
            seen = if (gap >= 64uL) 1uL else (seen shl gap.toInt()) or 1uL
            highest = seq
        } else {
            seen = seen or (1uL shl (highest - seq).toInt())
        }
    }
}

private fun newChaChaCipher(): Cipher = try {
    Cipher.getInstance("ChaCha20-Poly1305")
} catch (_: NoSuchAlgorithmException) {
    Cipher.getInstance("ChaCha20/Poly1305/NoPadding")
}

internal fun aead(
    encrypt: Boolean, key: ByteArray, nonce: ByteArray, aad: ByteArray, data: ByteArray,
): ByteArray {
    checkProtocol(key.size == 32)
    try {
        val cipher = newChaChaCipher()
        cipher.init(if (encrypt) Cipher.ENCRYPT_MODE else Cipher.DECRYPT_MODE,
            SecretKeySpec(key, "ChaCha20"), IvParameterSpec(nonce))
        cipher.updateAAD(aad)
        return cipher.doFinal(data)
    } catch (e: GeneralSecurityException) {
        throw ProtocolException(if (encrypt) ProtocolError.InvalidPacket else ProtocolError.DecryptionFailed, e)
    }
}

private const val AUDIO_TAG_SIZE = 16
private const val AUDIO_OVERHEAD = AudioPacketHeader.SIZE + AUDIO_TAG_SIZE

/** Reuse one instance per UDP direction on one thread. */
class AudioPacketCipher(key: ByteArray) : AutoCloseable {
    // Preserve validation order in the one-shot API, including invalid keys.
    private var keyCopy = if (key.size == 32) key.copyOf() else null
    private var keySpec: SecretKeySpec? = null
    private var cipher: Cipher? = null
    private val headerScratch = ByteArray(AudioPacketHeader.SIZE)
    private val nonceScratch = ByteArray(12)

    private fun packetKey(): SecretKeySpec {
        keySpec?.let { return it }
        val bytes = keyCopy ?: throw ProtocolException(ProtocolError.InvalidPacket)
        return SecretKeySpec(bytes, "ChaCha20").also {
            bytes.fill(0)
            keyCopy = null
            keySpec = it
        }
    }

    private fun cipherFor(mode: Int, key: SecretKeySpec, header: AudioPacketHeader): Cipher {
        val current = cipher ?: newChaChaCipher().also { cipher = it }
        header.nonceInto(nonceScratch)
        // JCA requires a defensive IV copy; packet bytes stay in caller-owned buffers.
        try {
            current.init(mode, key, IvParameterSpec(nonceScratch))
        } catch (e: InvalidAlgorithmParameterException) {
            if (mode != Cipher.DECRYPT_MODE) throw e
            // Some providers also reject repeated decrypt nonces. A failed tag must
            // not prevent retrying the same sequence. Reset with a non-wire IV.
            nonceScratch[0] = 1
            try {
                current.init(mode, key, IvParameterSpec(nonceScratch))
            } finally {
                nonceScratch[0] = 0
            }
            current.init(mode, key, IvParameterSpec(nonceScratch))
        }
        return current
    }

    /** Never reuse a (key, stream ID, sequence) tuple, even after stopping a stream. */
    fun seal(
        header: AudioPacketHeader, plaintext: ByteArray, plaintextLength: Int = plaintext.size, out: ByteArray,
    ): Int {
        checkProtocol(plaintextLength in 0..plaintext.size && plaintextLength <= Int.MAX_VALUE - AUDIO_OVERHEAD)
        header.validate(plaintextLength)
        val length = AUDIO_OVERHEAD + plaintextLength
        checkProtocol(out.size >= length)
        val key = packetKey()
        try {
            header.encodeInto(headerScratch)
            val current = cipherFor(Cipher.ENCRYPT_MODE, key, header)
            current.updateAAD(headerScratch)
            val written = current.doFinal(plaintext, 0, plaintextLength, out, AudioPacketHeader.SIZE)
            checkProtocol(written == plaintextLength + AUDIO_TAG_SIZE)
            headerScratch.copyInto(out)
            return length
        } catch (e: GeneralSecurityException) {
            throw ProtocolException(ProtocolError.InvalidPacket, e)
        }
    }

    /** Supply the replay window for the expected direction and stream ID. */
    fun open(
        replay: ReplayWindow,
        datagram: ByteArray,
        datagramLength: Int = datagram.size,
        out: ByteArray,
        expected: AudioPacketFilter? = null,
    ): Pair<AudioPacketHeader, Int> {
        checkProtocol(datagramLength in AUDIO_OVERHEAD..datagram.size)
        val header = AudioPacketHeader.decode(datagram)
        if (expected != null) {
            checkProtocol(expected.matches(header))
        }
        val seq = header.seq.toULong()
        replay.check(seq)
        val expectedLength = datagramLength - AUDIO_OVERHEAD
        checkProtocol(out.size >= expectedLength)
        val key = packetKey()
        val written = try {
            val current = cipherFor(Cipher.DECRYPT_MODE, key, header)
            current.updateAAD(datagram, 0, AudioPacketHeader.SIZE)
            current.doFinal(datagram, AudioPacketHeader.SIZE, datagramLength - AudioPacketHeader.SIZE, out, 0)
        } catch (e: GeneralSecurityException) {
            out.fill(0, 0, expectedLength)
            throw ProtocolException(ProtocolError.DecryptionFailed, e)
        }
        try {
            checkProtocol(written == expectedLength)
            header.validate(written)
            replay.accept(seq)
        } catch (e: ProtocolException) {
            out.fill(0, 0, expectedLength)
            throw e
        }
        return header to written
    }

    internal fun sealToBytes(header: AudioPacketHeader, plaintext: ByteArray): ByteArray {
        checkProtocol(plaintext.size <= Int.MAX_VALUE - AUDIO_OVERHEAD)
        return ByteArray(AUDIO_OVERHEAD + plaintext.size).also { seal(header, plaintext, out = it) }
    }

    fun openToBytes(
        replay: ReplayWindow,
        datagram: ByteArray,
        expected: AudioPacketFilter? = null,
    ): Pair<AudioPacketHeader, ByteArray> {
        checkProtocol(datagram.size >= AUDIO_OVERHEAD)
        val plaintext = ByteArray(datagram.size - AUDIO_OVERHEAD)
        val (header) = open(replay, datagram, out = plaintext, expected = expected)
        return header to plaintext
    }

    override fun close() {
        val key: Any? = keySpec
        keyCopy?.fill(0)
        keyCopy = null
        keySpec = null
        cipher = null
        headerScratch.fill(0)
        nonceScratch.fill(0)
        try {
            // JCA does not guarantee that a provider's internal key copies are destroyable.
            (key as? Destroyable)?.destroy()
        } catch (_: DestroyFailedException) {
            // The key was defensively copied by SecretKeySpec; it is no longer retained here.
        }
    }
}

/** The two keys must be distinct and never reused for a new connection. */
class ControlCipher(sendKey: ByteArray, receiveKey: ByteArray) : AutoCloseable {
    private val send = sendKey.copyOf()
    private val receive = receiveKey.copyOf()
    private var nextSend: ULong? = 0uL
    private var nextReceive: ULong? = 0uL

    init {
        checkProtocol(send.size == 32 && receive.size == 32)
    }

    fun encrypt(plaintext: ByteArray): ByteArray {
        val seq = nextSend ?: throw ProtocolException(ProtocolError.InvalidPacket)
        checkProtocol(plaintext.size <= Int.MAX_VALUE - 28)
        val aad = ByteBuffer.allocate(8).putLong(seq.toLong()).array()
        val ciphertext = aead(true, send, ByteArray(4) + aad, aad, plaintext)
        val frame = ByteBuffer.allocate(12 + ciphertext.size)
            .put(aad).putInt(ciphertext.size).put(ciphertext).array()
        nextSend = if (seq == ULong.MAX_VALUE) null else seq + 1uL
        return frame
    }

    fun decrypt(frame: ByteArray): ByteArray {
        checkProtocol(frame.size >= 28)
        val buffer = ByteBuffer.wrap(frame)
        val seq = buffer.long.toULong()
        checkProtocol(buffer.int == frame.size - 12)
        val next = nextReceive ?: throw ProtocolException(ProtocolError.ReplayDetected)
        checkProtocol(seq >= next, ProtocolError.ReplayDetected)
        checkProtocol(seq == next)
        val aad = frame.copyOfRange(0, 8)
        val plain = aead(false, receive, ByteArray(4) + aad, aad, frame.copyOfRange(12, frame.size))
        nextReceive = if (seq == ULong.MAX_VALUE) null else seq + 1uL
        return plain
    }

    override fun close() {
        send.fill(0)
        receive.fill(0)
        nextSend = null
        nextReceive = null
    }
}
