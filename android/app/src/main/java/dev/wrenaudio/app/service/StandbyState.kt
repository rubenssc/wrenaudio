package dev.wrenaudio.app.service

import dev.wrenaudio.app.protocol.CodecPreset

enum class AudioProfile { Idle, SpeakerOnly, MicOnly, FullDuplexAec }

enum class ConnectionPhase { Stopped, Connecting, Standby, Active, Reconnecting }

data class StandbySnapshot(
    val phase: ConnectionPhase = ConnectionPhase.Stopped,
    val profile: AudioProfile = AudioProfile.Idle,
    val pc: dev.wrenaudio.app.data.PairedPc? = null,
    val micActive: Boolean = false,
    val speakerActive: Boolean = false,
    val privacyMuted: Boolean = false,
    val batteryPct: Int = 0,
    val charging: Boolean = false,
    val route: String = "Speaker",
    val micLevel: Float = 0f,
    val speakerLevel: Float = 0f,
    val rttMs: Int? = null,
    val speakerMuted: Boolean = false,
    val activeCodec: CodecPreset? = null,
    val configuredCodec: CodecPreset? = null,
)

fun computeAudioProfile(micActive: Boolean, speakerActive: Boolean): AudioProfile = when {
    micActive && speakerActive -> AudioProfile.FullDuplexAec
    micActive -> AudioProfile.MicOnly
    speakerActive -> AudioProfile.SpeakerOnly
    else -> AudioProfile.Idle
}

class ReconnectBackoff {
    private var index = 0

    fun nextDelayMs(): Long {
        val delay = delays[index]
        if (index < delays.lastIndex) index++
        return delay
    }

    fun reset() { index = 0 }

    private companion object {
        val delays = longArrayOf(2_000, 5_000, 15_000, 30_000, 60_000)
    }
}

internal data class FastReconnectTarget(
    val pcId: String,
    val host: String,
    val port: Int,
)

internal class FastReconnectRetry {
    private var armed: FastReconnectTarget? = null

    fun recordAuthenticated(pcId: String, host: String, port: Int) {
        if (host.isNotBlank() && port > 0) {
            armed = FastReconnectTarget(pcId, host, port)
        }
    }

    fun takeForAttempt(): FastReconnectTarget? = armed.also { armed = null }

    fun clear() {
        armed = null
    }

    companion object {
        const val RETRY_DELAY_MS = 500L

        fun isEligible(
            target: FastReconnectTarget?,
            pcId: String,
            port: Int,
            savedHosts: List<String>,
            trusted: Boolean,
            hasNetwork: Boolean,
        ): Boolean =
            target != null &&
                trusted &&
                hasNetwork &&
                target.pcId == pcId &&
                target.port == port &&
                target.host in savedHosts
    }
}
