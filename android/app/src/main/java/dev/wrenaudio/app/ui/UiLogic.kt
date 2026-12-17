package dev.wrenaudio.app.ui

import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.protocol.CodecPreset
import dev.wrenaudio.app.service.ConnectionPhase
import dev.wrenaudio.app.service.StandbySnapshot

enum class HomeStatusTone { Neutral, Live, Danger }

data class HomeStatusSummary(
    val status: String,
    val tone: HomeStatusTone,
    val targetPcName: String?,
    val isConnected: Boolean,
    val micLive: Boolean,
    val speakerLive: Boolean,
)

private fun ConnectionPhase.isConnected(): Boolean =
    this == ConnectionPhase.Standby || this == ConnectionPhase.Active

fun deriveHomeStatus(
    standby: StandbySnapshot,
    pairedPcs: List<PairedPc>,
): HomeStatusSummary {
    val firstPc = pairedPcs.firstOrNull() ?: return HomeStatusSummary(
        status = "Not paired",
        tone = HomeStatusTone.Neutral,
        targetPcName = null,
        isConnected = false,
        micLive = false,
        speakerLive = false,
    )

    val isConnected = standby.phase.isConnected()
    val micLive = isConnected && standby.micActive && !standby.privacyMuted
    val speakerLive = isConnected && standby.speakerActive && !standby.speakerMuted
    val targetPcName = standby.pc?.name ?: firstPc.name

    val (status, tone) = when (standby.phase) {
        ConnectionPhase.Stopped -> "Off" to HomeStatusTone.Neutral
        ConnectionPhase.Connecting -> "Connecting" to HomeStatusTone.Neutral
        ConnectionPhase.Reconnecting -> "Reconnecting" to HomeStatusTone.Neutral
        ConnectionPhase.Standby -> if (standby.privacyMuted && standby.speakerMuted) {
            "Muted" to HomeStatusTone.Danger
        } else {
            "Ready" to HomeStatusTone.Live
        }
        ConnectionPhase.Active -> when {
            micLive && speakerLive -> "Two-way audio" to HomeStatusTone.Live
            micLive -> "Mic live" to HomeStatusTone.Live
            speakerLive -> "Speaker live" to HomeStatusTone.Live
            standby.privacyMuted || standby.speakerMuted -> "Muted" to HomeStatusTone.Danger
            else -> "Ready" to HomeStatusTone.Live
        }
    }

    return HomeStatusSummary(
        status = status,
        tone = tone,
        targetPcName = targetPcName,
        isConnected = isConnected,
        micLive = micLive,
        speakerLive = speakerLive,
    )
}

fun qualityLabel(codec: CodecPreset): String = when (codec) {
    CodecPreset.Opus5ms -> "Fast"
    CodecPreset.Opus10ms -> "Balanced"
    CodecPreset.RawPcm5ms -> "Lossless"
}

data class HomeMetricsSummary(
    val ping: String,
    val quality: String,
    val output: String,
)

fun deriveHomeMetrics(standby: StandbySnapshot): HomeMetricsSummary? {
    if (!standby.phase.isConnected()) return null
    val ping = standby.rttMs?.takeIf { it >= 0 }?.let { "$it ms" }
    val quality = (standby.configuredCodec ?: standby.activeCodec)?.let(::qualityLabel)
    val output = standby.route.trim().takeIf { it.isNotEmpty() }
    if (ping == null && quality == null && output == null) return null
    return HomeMetricsSummary(
        ping = ping ?: "—",
        quality = quality ?: "—",
        output = output ?: "—",
    )
}

fun audioDirectionSubtitle(live: Boolean, muted: Boolean, idleDirection: String): String = when {
    muted -> "Muted"
    live -> "Live"
    else -> idleDirection
}

fun validateManualHost(rawHost: String, allowBlank: Boolean = false): String? {
    val clean = rawHost.trim().removeSurrounding("[", "]")
    if (clean.isEmpty()) return if (allowBlank) "" else null
    if (clean.length > 253 || clean.any { it.isWhitespace() || it in "/?#@" }) return null
    return clean
}

fun parseValidPort(rawPort: String): Int? {
    val number = rawPort.trim().toIntOrNull() ?: return null
    return number.takeIf { it in 1..65535 }
}

fun isValidPin(pin: String): Boolean = pin.length == 6 && pin.all { it in '0'..'9' }

data class ManualPairingValidation(
    val isValid: Boolean,
    val hostError: String? = null,
    val portError: String? = null,
)

fun validateManualPairing(host: String, port: String, pin: String): ManualPairingValidation {
    val hostClean = validateManualHost(host, allowBlank = false)
    val hostError = if (host.isNotBlank() && hostClean == null) "Enter a valid IP or hostname." else null
    val validPort = parseValidPort(port)
    val portError = when {
        port.isBlank() -> "Enter a port (1–65535)."
        validPort == null -> "Port must be 1–65535."
        else -> null
    }
    return ManualPairingValidation(
        isValid = hostClean != null && validPort != null && isValidPin(pin),
        hostError = hostError,
        portError = portError,
    )
}
