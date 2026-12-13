package dev.wrenaudio.app.protocol

import java.io.File
import javax.crypto.Mac
import javax.crypto.spec.SecretKeySpec
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.jsonObject
import kotlinx.serialization.json.jsonPrimitive
import org.bouncycastle.crypto.params.X25519PrivateKeyParameters
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class ProtocolVectorTest {
    private val vectors by lazy {
        val workingDirectory = File(checkNotNull(System.getProperty("user.dir"))).canonicalFile
        val path = generateSequence(workingDirectory) { it.parentFile }
            .map { it.resolve("protocol/test_vectors.json") }
            .firstOrNull { it.isFile } ?: error("Cannot locate ../../protocol/test_vectors.json")
        Json.parseToJsonElement(path.readText()).jsonObject
    }

    private fun s(name: String) = vectors.getValue(name).jsonPrimitive.content
    private fun bytes(name: String) = s(name).chunked(2).map { it.toInt(16).toByte() }.toByteArray()

    private inline fun <reified T> jsonRoundTrip(value: T): T =
        WireProtocol.decodeJson(WireProtocol.encodeJson(value))

    private fun rejects(error: ProtocolError, operation: () -> Unit) {
        assertEquals(error, assertThrows(ProtocolException::class.java) { operation() }.error)
    }

    @Test
    fun pairingExchange() {
        val phone = IdentityKeypair.generate()
        val pc = IdentityKeypair.generate()
        val (client, init) = PairingHandshake.phoneStart(phone, "Phone", "031415", pc.publicKey())
        val (server, resp) = PairingHandshake.pcRespond(pc, "PC", "031415", jsonRoundTrip(init))
        val (pending, confirm) = client.confirm(jsonRoundTrip(resp))
        val (phonePk, result) = server.finish(jsonRoundTrip(confirm))
        assertArrayEquals(phone.publicKey(), phonePk)
        assertArrayEquals(pc.publicKey(), pending.finish(jsonRoundTrip(result)))
    }

    @Test
    fun pairingRejectsWrongPinAndInvalidSignatures() {
        val phone = IdentityKeypair.generate()
        val pc = IdentityKeypair.generate()
        for ((pin, corrupt) in listOf("999999" to false, "031415" to true)) {
            val (client, init) = PairingHandshake.phoneStart(phone, "Phone", pin)
            val (_, resp) = PairingHandshake.pcRespond(pc, "PC", "031415", init)
            if (corrupt) {
                resp.pcSig[0] = (resp.pcSig[0].toInt() xor 1).toByte()
            }
            rejects(if (corrupt) ProtocolError.InvalidSignature else ProtocolError.InvalidProof) {
                client.confirm(resp)
            }
        }
        val (client, init) = PairingHandshake.phoneStart(phone, "Phone", "031415")
        val (server, resp) = PairingHandshake.pcRespond(pc, "PC", "031415", init)
        val (_, confirm) = client.confirm(resp)
        confirm.phoneSig[0] = (confirm.phoneSig[0].toInt() xor 1).toByte()
        rejects(ProtocolError.InvalidSignature) { server.finish(confirm) }
    }

    @Test
    fun sessionExchangeAndAllowlist() {
        val phone = IdentityKeypair.generate()
        val pc = IdentityKeypair.generate()
        val (client, init) = SessionHandshake.phoneStart(phone, pc.publicKey())
        rejects(ProtocolError.UnpairedDevice) { SessionHandshake.pcRespond(pc, init, { false }, 48121u) }
        val (server, resp) = SessionHandshake.pcRespond(
            pc, jsonRoundTrip(init), { it.contentEquals(phone.publicKey()) }, 48121u,
        )
        val (clientKeys, finish) = client.finish(jsonRoundTrip(resp))
        clientKeys.use { a ->
            server.finish(jsonRoundTrip(finish)).use { b ->
                assertArrayEquals(a.kCtrlC2s, b.kCtrlC2s)
                assertArrayEquals(a.kCtrlS2c, b.kCtrlS2c)
                assertArrayEquals(a.kUdpMic, b.kUdpMic)
                assertArrayEquals(a.kUdpSpk, b.kUdpSpk)
            }
        }
    }

    @Test
    fun deterministicHandshakeVectors() {
        assertEquals("1", s("version"))
        val phoneSeed = bytes("phone_identity_seed")
        val pcSeed = bytes("pc_identity_seed")
        val phone = IdentityKeypair.fromBytes(phoneSeed)
        val pc = IdentityKeypair.fromBytes(pcSeed)
        assertArrayEquals(phoneSeed, phone.toBytes())
        assertArrayEquals(pcSeed, pc.toBytes())
        val p = phone.publicKey()
        val c = pc.publicKey()
        assertArrayEquals(bytes("phone_public_key"), p)
        assertArrayEquals(bytes("pc_public_key"), c)
        assertEquals(s("pc_id"), pc.fingerprintHex16())

        val xPhone = X25519PrivateKeyParameters(bytes("phone_x25519_scalar"), 0)
        val xPc = X25519PrivateKeyParameters(bytes("pc_x25519_scalar"), 0)
        val pe = xPhone.generatePublicKey()
        val ce = xPc.generatePublicKey()
        assertArrayEquals(bytes("phone_x25519_eph"), pe.encoded)
        assertArrayEquals(bytes("pc_x25519_eph"), ce.encoded)
        val ss = ByteArray(32).also { xPhone.generateSecret(ce, it, 0) }
        assertArrayEquals(bytes("shared_secret"), ss)
        assertArrayEquals(ss, ByteArray(32).also { xPc.generateSecret(pe, it, 0) })
        val pn = bytes("phone_nonce")
        val cn = bytes("pc_nonce")
        val t = computePairTranscript(p, c, pe.encoded, ce.encoded, pn, cn)
        val h = computeAuthTranscript(p, c, pe.encoded, ce.encoded, pn, cn)
        assertArrayEquals(bytes("pair_transcript"), t)
        assertEquals("3FAB 3A4E 7EE4", formatPairVerificationCode(t))
        assertArrayEquals(bytes("auth_transcript"), h)

        fun checkSignature(id: IdentityKeypair, label: String, digest: ByteArray, name: String) {
            val input = label.encodeToByteArray() + digest
            val expected = bytes(name)
            assertArrayEquals(expected, id.sign(input))
            IdentityKeypair.verify(id.publicKey(), input, expected)
        }
        checkSignature(pc, "wrenaudio-pair-pc-v1", t, "pc_pair_signature")
        checkSignature(phone, "wrenaudio-pair-phone-v1", t, "phone_pair_signature")
        checkSignature(pc, "wrenaudio-auth-pc-v1", h, "pc_auth_signature")
        checkSignature(phone, "wrenaudio-auth-phone-v1", h, "phone_auth_signature")
        for (role in listOf("pc", "phone")) {
            val mac = Mac.getInstance("HmacSHA256")
            mac.init(SecretKeySpec(s("pin").encodeToByteArray(), "HmacSHA256"))
            assertArrayEquals(bytes("${role}_pair_proof"), mac.doFinal(role.encodeToByteArray() + t + ss))
        }
        SessionKeys.derive(h, ss).use { keys ->
            assertArrayEquals(bytes("k_ctrl_c2s"), keys.kCtrlC2s)
            assertArrayEquals(bytes("k_ctrl_s2c"), keys.kCtrlS2c)
            assertArrayEquals(bytes("k_udp_mic"), keys.kUdpMic)
            assertArrayEquals(bytes("k_udp_spk"), keys.kUdpSpk)
        }
    }

    @Test
    fun handshakeFrameVectors() {
        val init = PairInit("Phone", bytes("phone_public_key"), bytes("phone_x25519_eph"), bytes("phone_nonce"))
        val payload = WireProtocol.encodeJson(init)
        assertEquals(s("pair_init_json"), payload.decodeToString())
        val frame = WireProtocol.encodeHandshakeFrame(HandshakeFrameKind.PairInit, payload)
        assertArrayEquals(bytes("pair_init_frame"), frame)
        val (kind, body) = WireProtocol.decodeHandshakeFrame(frame)
        assertEquals(HandshakeFrameKind.PairInit, kind)
        assertArrayEquals(payload, body)
        rejects(ProtocolError.InvalidPacket) { WireProtocol.decodeHandshakeFrame(frame.copyOf(frame.size - 1)) }
    }

    @Test
    fun controlChannelVectorAndReplay() {
        val c2s = bytes("k_ctrl_c2s")
        val s2c = bytes("k_ctrl_s2c")
        val ping: ControlMessage = ControlMessage.Ping(ULong.MAX_VALUE)
        val plain = WireProtocol.encodeJson(ping)
        assertEquals(s("control_json"), plain.decodeToString())
        ControlCipher(c2s, s2c).use { tx ->
            ControlCipher(s2c, c2s).use { rx ->
                val frame = tx.encrypt(plain)
                assertArrayEquals(bytes("control_frame"), frame)
                val second = tx.encrypt(plain)
                rejects(ProtocolError.InvalidPacket) { rx.decrypt(second) }
                val bad = frame.copyOf()
                bad[12] = (bad[12].toInt() xor 1).toByte()
                rejects(ProtocolError.DecryptionFailed) { rx.decrypt(bad) }
                assertEquals(ping, WireProtocol.decodeJson<ControlMessage>(rx.decrypt(frame)))
                rejects(ProtocolError.ReplayDetected) { rx.decrypt(frame) }
                assertArrayEquals(plain, rx.decrypt(second))
            }
        }
    }

    @Test
    fun audioQualityControlPreservesLegacyPhoneState() {
        val phoneState = ControlMessage.PhoneState(false, false, false, 75u, false, "Speaker")
        val cases = listOf<Pair<String, ControlMessage>>(
            "audio_quality_request_json" to ControlMessage.SetAudioQuality(CodecPreset.Opus5ms),
            "audio_quality_state_json" to ControlMessage.AudioQuality(CodecPreset.Opus10ms),
            "legacy_phone_state_json" to phoneState,
            "audio_quality_capable_phone_state_json" to phoneState.copy(audioQualityControl = true),
        )
        for ((key, message) in cases) {
            val expected = s(key)
            assertEquals(expected, WireProtocol.encodeJson(message).decodeToString())
            assertEquals(message, WireProtocol.decodeJson<ControlMessage>(expected.encodeToByteArray()))
        }
    }

    @Test
    fun udpVectorAndReplay() {
        val key = bytes("k_udp_mic")
        val plaintext = bytes("audio_payload")
        val header = AudioPacketHeader(AudioPacketHeader.RAW_PCM.toUByte(), 0x1234u, 0x01020304u, 0x89abcdefu, 0x76543210u)
        assertArrayEquals(bytes("audio_header"), header.encode())
        assertArrayEquals(bytes("audio_nonce"), header.nonce())
        val packet = sealAudioPacket(key, header, plaintext)
        assertArrayEquals(bytes("audio_datagram"), packet)
        val replay = ReplayWindow()
        val altered = packet.copyOf()
        altered[8] = (altered[8].toInt() xor 1).toByte()
        rejects(ProtocolError.DecryptionFailed) { openAudioPacket(key, replay, altered) }
        val (opened, body) = openAudioPacket(key, replay, packet)
        assertEquals(header, opened)
        assertArrayEquals(plaintext, body)
        rejects(ProtocolError.ReplayDetected) { openAudioPacket(key, replay, packet) }
        replay.accept(header.seq.toULong() - 63uL)
        rejects(ProtocolError.ReplayDetected) { replay.accept(header.seq.toULong() - 64uL) }
    }

    @Test
    fun delayedPreviousStreamPacketDoesNotPoisonNewReplayWindow() {
        val key = bytes("k_udp_spk")
        val payload = bytes("audio_payload")
        val token = 0x76543210u
        val oldStreamPacket = sealAudioPacket(
            key,
            AudioPacketHeader(AudioPacketHeader.SPEAKER.toUByte(), 1u, 500u, 240_000u, token),
            payload,
        )
        val newSeqZero = sealAudioPacket(
            key,
            AudioPacketHeader(AudioPacketHeader.SPEAKER.toUByte(), 2u, 0u, 0u, token),
            payload,
        )
        val newSeqOne = sealAudioPacket(
            key,
            AudioPacketHeader(AudioPacketHeader.SPEAKER.toUByte(), 2u, 1u, 480u, token),
            payload,
        )
        val newSeqTwoDtx = sealAudioPacket(
            key,
            AudioPacketHeader((AudioPacketHeader.SPEAKER or AudioPacketHeader.DTX_SILENCE).toUByte(), 2u, 2u, 960u, token),
            ByteArray(0),
        )
        val replay = ReplayWindow()
        val filter = AudioPacketFilter.forSpeaker(2u, token, CodecPreset.Opus10ms)
        val out = ByteArray(256)
        AudioPacketCipher(key).use { cipher ->
            rejects(ProtocolError.InvalidPacket) {
                cipher.open(replay, oldStreamPacket, oldStreamPacket.size, out, filter)
            }
            val (h0, len0) = cipher.open(replay, newSeqZero, newSeqZero.size, out, filter)
            assertEquals(2u.toUShort(), h0.streamId)
            assertEquals(0u, h0.seq)
            assertArrayEquals(payload, out.copyOf(len0))

            val (h1, len1) = cipher.open(replay, newSeqOne, newSeqOne.size, out, filter)
            assertEquals(1u, h1.seq)
            assertArrayEquals(payload, out.copyOf(len1))

            val (h2, len2) = cipher.open(replay, newSeqTwoDtx, newSeqTwoDtx.size, out, filter)
            assertEquals(2u, h2.seq)
            assertEquals(0, len2)

            rejects(ProtocolError.ReplayDetected) {
                cipher.open(replay, newSeqZero, newSeqZero.size, out, filter)
            }
        }
    }

    @Test
    fun speakerFilterRejectsWrongRouteAndTamperWithoutPoisoningReplay() {
        val key = bytes("k_udp_spk")
        val payload = bytes("audio_payload")
        val token = 0x12345678u
        val filterOpus = AudioPacketFilter.forSpeaker(2u, token, CodecPreset.Opus10ms)
        val wrongRoutes = listOf(
            // Wrong session token
            sealAudioPacket(key, AudioPacketHeader(AudioPacketHeader.SPEAKER.toUByte(), 2u, 400u, 0u, token xor 1u), payload),
            // Wrong direction (mic instead of speaker)
            sealAudioPacket(key, AudioPacketHeader(0u, 2u, 401u, 0u, token), payload),
            // Bind flag set on speaker audio receiver
            sealAudioPacket(key, AudioPacketHeader((AudioPacketHeader.SPEAKER or AudioPacketHeader.BIND).toUByte(), 2u, 402u, 0u, token), ByteArray(0)),
            // Wrong codec (RAW_PCM when Opus expected)
            sealAudioPacket(key, AudioPacketHeader((AudioPacketHeader.SPEAKER or AudioPacketHeader.RAW_PCM).toUByte(), 2u, 403u, 0u, token), payload),
        )
        val validZero = sealAudioPacket(key, AudioPacketHeader(AudioPacketHeader.SPEAKER.toUByte(), 2u, 0u, 0u, token), payload)
        val tamperedZero = validZero.copyOf().also { it[AudioPacketHeader.SIZE] = (it[AudioPacketHeader.SIZE].toInt() xor 1).toByte() }
        val replay = ReplayWindow()
        val out = ByteArray(256)
        AudioPacketCipher(key).use { cipher ->
            for (bad in wrongRoutes) {
                rejects(ProtocolError.InvalidPacket) {
                    cipher.open(replay, bad, bad.size, out, filterOpus)
                }
            }
            // Tampered packet matching expected route fails AEAD without poisoning replay.
            rejects(ProtocolError.DecryptionFailed) {
                cipher.open(replay, tamperedZero, tamperedZero.size, out, filterOpus)
            }
            val (opened, len) = cipher.open(replay, validZero, validZero.size, out, filterOpus)
            assertEquals(0u, opened.seq)
            assertArrayEquals(payload, out.copyOf(len))
            rejects(ProtocolError.ReplayDetected) {
                cipher.open(replay, validZero, validZero.size, out, filterOpus)
            }
            // Reverse codec check: Opus packet rejected when RawPcm5ms expected.
            val rawReplay = ReplayWindow()
            val filterRaw = AudioPacketFilter.forSpeaker(2u, token, CodecPreset.RawPcm5ms)
            rejects(ProtocolError.InvalidPacket) {
                cipher.open(rawReplay, validZero, validZero.size, out, filterRaw)
            }
        }
    }

    @Test
    fun pairingUriRoundTrip() {
        val uri = PairingUri("192.168.1.23", 48120u, bytes("pc_public_key"), s("pin"), "PC + caf\u00e9 & audio")
        assertEquals(s("pairing_uri"), uri.toString())
        val parsed = PairingUri.parse(uri.toString())
        assertEquals(uri.ip, parsed.ip)
        assertEquals(uri.port, parsed.port)
        assertArrayEquals(uri.pk, parsed.pk)
        assertEquals(uri.pin, parsed.pin)
        assertEquals(uri.name, parsed.name)
        rejects(ProtocolError.InvalidPairingUri) { PairingUri.parse(uri.toString().replace("%C3%A9", "%FF")) }
    }

    @Test
    fun jitterReordersWrapAndReportsLoss() {
        val jitter = AdaptiveJitterBuffer<String>(5u, 10u, 20u)
        assertEquals(PopOutcome.Underrun, jitter.pop())
        assertTrue(jitter.push(0u, 0uL, "second"))
        assertEquals(PopOutcome.Underrun, jitter.pop())
        assertTrue(jitter.push(UInt.MAX_VALUE, 1uL, "first"))
        assertEquals(PopOutcome.Frame("first"), jitter.pop())
        assertEquals(PopOutcome.Frame("second"), jitter.pop())
        assertTrue(jitter.push(2u, 20uL, "fourth"))
        assertTrue(jitter.push(3u, 25uL, "fifth"))
        assertEquals(PopOutcome.MissingForPlc, jitter.pop())
        assertFalse(jitter.push(1u, 26uL, "late"))
        assertEquals(PopOutcome.Frame("fourth"), jitter.pop())
        assertEquals(PopOutcome.Frame("fifth"), jitter.pop())
        assertEquals(PopOutcome.Underrun, jitter.pop())
        val stats = jitter.stats()
        assertEquals(4uL, stats.received)
        assertEquals(1uL, stats.missing)
        assertEquals(1uL, stats.dropped)
        assertEquals(0, stats.bufferedFrames)
        assertTrue(stats.targetDepthMs > 10u)
    }
}
