package dev.wrenaudio.app.service

import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.protocol.AudioPacketHeader
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.net.InetAddress
import java.net.InetSocketAddress
import java.net.ServerSocket
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

class StandbyStateTest {
    @Test
    fun computesEveryProfile() {
        assertEquals(AudioProfile.Idle, computeAudioProfile(micActive = false, speakerActive = false))
        assertEquals(AudioProfile.SpeakerOnly, computeAudioProfile(micActive = false, speakerActive = true))
        assertEquals(AudioProfile.MicOnly, computeAudioProfile(micActive = true, speakerActive = false))
        assertEquals(AudioProfile.FullDuplexAec, computeAudioProfile(micActive = true, speakerActive = true))
    }

    @Test
    fun backoffIncreasesAndCapsAtOneMinute() {
        val backoff = ReconnectBackoff()
        assertEquals(listOf(2_000L, 5_000L, 15_000L, 30_000L, 60_000L, 60_000L),
            List(6) { backoff.nextDelayMs() })
    }

    @Test
    fun backoffResetRestartsSequence() {
        val backoff = ReconnectBackoff()
        repeat(8) { backoff.nextDelayMs() }
        backoff.reset()
        assertEquals(2_000L, backoff.nextDelayMs())
        assertEquals(5_000L, backoff.nextDelayMs())
    }

    @Test
    fun uplinkSequencerInterleavesMicAndSpeakerBindWithoutGaps() {
        val sequencer = UplinkSequencer(token = 0x11223344u)
        val spkBindFlags = AudioPacketHeader.SPEAKER or AudioPacketHeader.BIND
        val micBind = sequencer.nextMicHeader(1u, AudioPacketHeader.BIND, 0u)
        val mic0 = sequencer.nextMicHeader(1u, 0, 0u)
        val spk0 = sequencer.nextSpeakerBindHeader(2u, spkBindFlags)
        val spk1 = sequencer.nextSpeakerBindHeader(2u, spkBindFlags)
        val mic1 = sequencer.nextMicHeader(1u, 0, 480u)
        val spk2 = sequencer.nextSpeakerBindHeader(2u, spkBindFlags)
        val mic2 = sequencer.nextMicHeader(1u, AudioPacketHeader.DTX_SILENCE, 960u)

        assertEquals(listOf(0u, 1u, 2u, 3u), listOf(micBind.seq, mic0.seq, mic1.seq, mic2.seq))
        assertEquals(listOf(0u, 1u, 2u), listOf(spk0.seq, spk1.seq, spk2.seq))
        val nonces = listOf(micBind, mic0, spk0, spk1, mic1, spk2, mic2).map { it.nonce().toList() }
        assertEquals(nonces.size, nonces.toSet().size)
    }

    @Test
    fun uplinkSequencerSameStreamAndNewStreamRestartNeverReusesNonce() {
        val sequencer = UplinkSequencer(token = 0x55667788u)
        val spkBindFlags = AudioPacketHeader.SPEAKER or AudioPacketHeader.BIND
        val emitted = mutableListOf<AudioPacketHeader>()

        // Initial mic stream 1u
        emitted += sequencer.nextMicHeader(1u, AudioPacketHeader.BIND, 0u)
        emitted += sequencer.nextMicHeader(1u, 0, 0u)
        // Same-stream restart on mic 1u (e.g. privacy mute or NS toggle)
        emitted += sequencer.nextMicHeader(1u, AudioPacketHeader.BIND, 480u)
        emitted += sequencer.nextMicHeader(1u, 0, 480u)
        // New mic stream 3u
        emitted += sequencer.nextMicHeader(3u, AudioPacketHeader.BIND, 960u)
        emitted += sequencer.nextMicHeader(3u, 0, 960u)

        // Initial speaker stream 2u, same-stream restart 2u, and new speaker stream 4u
        emitted += sequencer.nextSpeakerBindHeader(2u, spkBindFlags)
        emitted += sequencer.nextSpeakerBindHeader(2u, spkBindFlags)
        emitted += sequencer.nextSpeakerBindHeader(4u, spkBindFlags)

        assertEquals(listOf(0u, 1u, 2u, 3u, 4u, 5u), emitted.take(6).map { it.seq })
        assertEquals(listOf(0u, 1u, 2u), emitted.drop(6).map { it.seq })
        val nonces = emitted.map { it.nonce().toList() }
        assertEquals(nonces.size, nonces.toSet().size)
    }

    @Test
    fun uplinkSequencerFailsClosedOnExhaustionAndCrossRoleStreamIdReuse() {
        val spkBindFlags = AudioPacketHeader.SPEAKER or AudioPacketHeader.BIND

        val micExhausting = UplinkSequencer(token = 1u, initialMicSeq = UInt.MAX_VALUE)
        assertEquals(UInt.MAX_VALUE, micExhausting.nextMicHeader(1u, 0, 0u).seq)
        assertThrows(IllegalStateException::class.java) { micExhausting.nextMicHeader(1u, 0, 480u) }
        assertThrows(IllegalStateException::class.java) { micExhausting.nextMicHeader(3u, 0, 960u) }
        assertEquals(0u, micExhausting.nextSpeakerBindHeader(2u, spkBindFlags).seq)

        val spkExhausting = UplinkSequencer(token = 2u, initialSpeakerBindSeq = UInt.MAX_VALUE)
        assertEquals(UInt.MAX_VALUE, spkExhausting.nextSpeakerBindHeader(2u, spkBindFlags).seq)
        assertThrows(IllegalStateException::class.java) { spkExhausting.nextSpeakerBindHeader(2u, spkBindFlags) }
        assertThrows(IllegalStateException::class.java) { spkExhausting.nextSpeakerBindHeader(4u, spkBindFlags) }
        assertEquals(0u, spkExhausting.nextMicHeader(1u, 0, 0u).seq)

        val idSafe = UplinkSequencer(token = 3u)
        idSafe.registerStreamId(1u, UplinkStreamRole.Mic)
        assertThrows(IllegalStateException::class.java) { idSafe.registerStreamId(1u, UplinkStreamRole.SpeakerBind) }
        assertThrows(IllegalStateException::class.java) { idSafe.nextSpeakerBindHeader(1u, spkBindFlags) }
        // Rejected cross-role call must not consume speaker-bind sequence 0.
        assertEquals(0u, idSafe.nextSpeakerBindHeader(2u, spkBindFlags).seq)
        assertThrows(IllegalStateException::class.java) { idSafe.registerStreamId(2u, UplinkStreamRole.Mic) }
        assertThrows(IllegalStateException::class.java) { idSafe.nextMicHeader(2u, 0, 0u) }
        // Rejected cross-role call must not consume mic sequence 0.
        assertEquals(0u, idSafe.nextMicHeader(1u, 0, 0u).seq)
        assertTrue(idSafe.nextMicHeader(1u, 0, 480u).seq == 1u)
    }

    @Test
    fun resumeIntentRequiresNonExportedAliasComponentAndAction() {
        assertTrue(StandbyService.isResumeIntent(StandbyService.RESUME_ACTIVITY_CLASS, StandbyService.ACTION_RESUME))
        assertFalse(StandbyService.isResumeIntent("dev.wrenaudio.app.ui.MainActivity", StandbyService.ACTION_RESUME))
        assertFalse(StandbyService.isResumeIntent(null, StandbyService.ACTION_RESUME))
        assertFalse(StandbyService.isResumeIntent(StandbyService.RESUME_ACTIVITY_CLASS, "android.intent.action.MAIN"))
        assertFalse(StandbyService.isResumeIntent(StandbyService.RESUME_ACTIVITY_CLASS, null))
    }

    @Test
    fun pairedAttemptTrustRejectsStaleGenerationRemovedPcAndKeyMismatch() {
        val pcA = PairedPc("pc-a", "Studio", "key-a", "192.168.1.10", null, 48120)
        val pcB = PairedPc("pc-b", "Office", "key-b", "192.168.1.11", null, 48120)
        val pcARotated = pcA.copy(publicKeyB64 = "key-a-new")

        assertTrue(isPairedAttemptTrusted(3L, 3L, pcA.id, pcA.publicKeyB64, listOf(pcA, pcB)))
        assertFalse(isPairedAttemptTrusted(3L, 4L, pcA.id, pcA.publicKeyB64, listOf(pcA, pcB)))
        assertFalse(isPairedAttemptTrusted(3L, 3L, pcA.id, pcA.publicKeyB64, listOf(pcB)))
        assertFalse(isPairedAttemptTrusted(3L, 3L, pcA.id, pcA.publicKeyB64, emptyList()))
        assertFalse(isPairedAttemptTrusted(3L, 3L, pcA.id, pcA.publicKeyB64, listOf(pcARotated)))
        assertFalse(isPairedAttemptTrusted(3L, 3L, pcA.id, pcA.publicKeyB64, listOf(pcB.copy(publicKeyB64 = pcA.publicKeyB64))))
    }

    @Test
    fun cancellableSocketClosesBlockedReadPromptlyAndSignalsEof() = runBlocking {
        ServerSocket(0, 1, InetAddress.getLoopbackAddress()).use { server ->
            val accepted = CompletableDeferred<java.net.Socket>()
            val readerEntered = CountDownLatch(1)
            val acceptor = Thread {
                try {
                    accepted.complete(server.accept())
                } catch (t: Throwable) {
                    accepted.completeExceptionally(t)
                }
            }.apply { start() }

            val clientJob = launch {
                withCancellableSocket { sock ->
                    sock.connect(InetSocketAddress(InetAddress.getLoopbackAddress(), server.localPort), 2_000)
                    sock.soTimeout = 30_000
                    readerEntered.countDown()
                    sock.getInputStream().read()
                }
            }
            val serverSocket = withTimeout(2_000) { accepted.await() }
            try {
                assertTrue(readerEntered.await(2, TimeUnit.SECONDS))
                clientJob.cancel(CancellationException("user cancelled"))
                withTimeout(2_000) { clientJob.join() }
                assertTrue(clientJob.isCancelled)
                serverSocket.soTimeout = 2_000
                assertEquals(-1, serverSocket.getInputStream().read())
            } finally {
                runCatching { serverSocket.close() }
                acceptor.join(2_000)
            }
        }
    }

    @Test
    fun sanitizeDisplayNameStripsControlsNewlinesAndBidiOverrides() {
        assertEquals("Studio PC", sanitizeDisplayName("Studio\r\n\u202E PC\u2066\u0007", "fallback"))
        assertEquals("MyHost", sanitizeDisplayName("\n\u202E\t", "My\rHost"))
    }

    @Test
    fun recoveryPauseAppliesOnlyToNonIdleTransitionsEnteringOrLeavingFullDuplex() {
        val expectedPaused = setOf(
            AudioProfile.SpeakerOnly to AudioProfile.FullDuplexAec,
            AudioProfile.MicOnly to AudioProfile.FullDuplexAec,
            AudioProfile.FullDuplexAec to AudioProfile.SpeakerOnly,
            AudioProfile.FullDuplexAec to AudioProfile.MicOnly,
        )
        for (old in AudioProfile.entries) {
            for (next in AudioProfile.entries) {
                assertEquals(
                    "transition $old -> $next",
                    (old to next) in expectedPaused,
                    shouldPauseNativeRecovery(old, next),
                )
            }
        }
    }

    @Test
    fun fastReconnectRetryIsOneShotEligibleOnlyForSameTrustedSavedTargetAndResetsOnClear() {
        val retry = FastReconnectRetry()
        // Cold start: nothing armed.
        assertEquals(null, retry.takeForAttempt())
        assertFalse(
            FastReconnectRetry.isEligible(
                target = null,
                pcId = "pc-a",
                port = 48120,
                savedHosts = listOf("192.168.1.10"),
                trusted = true,
                hasNetwork = true,
            ),
        )

        // Armed after authenticated session; consumed on first outer attempt even if it fails.
        retry.recordAuthenticated("pc-a", "192.168.1.10", 48120)
        val target = retry.takeForAttempt()
        assertEquals(FastReconnectTarget("pc-a", "192.168.1.10", 48120), target)
        assertEquals(null, retry.takeForAttempt())

        // Eligibility checks: same PC, port, saved host, trusted, and network available.
        assertTrue(
            FastReconnectRetry.isEligible(
                target, "pc-a", 48120, listOf("192.168.1.10"), trusted = true, hasNetwork = true,
            ),
        )
        assertFalse(
            FastReconnectRetry.isEligible(
                target, "pc-b", 48120, listOf("192.168.1.10"), trusted = true, hasNetwork = true,
            ),
        )
        assertFalse(
            FastReconnectRetry.isEligible(
                target, "pc-a", 48121, listOf("192.168.1.10"), trusted = true, hasNetwork = true,
            ),
        )
        assertFalse(
            FastReconnectRetry.isEligible(
                target, "pc-a", 48120, listOf("192.168.1.99"), trusted = true, hasNetwork = true,
            ),
        )
        assertFalse(
            FastReconnectRetry.isEligible(
                target, "pc-a", 48120, listOf("192.168.1.10"), trusted = false, hasNetwork = true,
            ),
        )
        assertFalse(
            FastReconnectRetry.isEligible(
                target, "pc-a", 48120, listOf("192.168.1.10"), trusted = true, hasNetwork = false,
            ),
        )

        // Clear resets armed target (e.g. network drop, paired list change, or empty list).
        retry.recordAuthenticated("pc-a", "192.168.1.10", 48120)
        retry.clear()
        assertEquals(null, retry.takeForAttempt())
    }
}
