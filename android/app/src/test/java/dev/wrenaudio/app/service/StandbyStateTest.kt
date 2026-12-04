package dev.wrenaudio.app.service

import org.junit.Assert.assertEquals
import org.junit.Test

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
}
