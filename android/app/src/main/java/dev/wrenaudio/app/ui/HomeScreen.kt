package dev.wrenaudio.app.ui

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.VolumeOff
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.BatteryAlert
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.MicOff
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import dev.wrenaudio.app.service.ConnectionPhase
import dev.wrenaudio.app.ui.components.GroupCard
import dev.wrenaudio.app.ui.components.IconTone
import dev.wrenaudio.app.ui.components.InsetDivider
import dev.wrenaudio.app.ui.components.LevelMeter
import dev.wrenaudio.app.ui.components.ListRow
import dev.wrenaudio.app.ui.components.PrimaryButton
import dev.wrenaudio.app.ui.components.RoundIconAction
import dev.wrenaudio.app.ui.components.ScreenColumn
import dev.wrenaudio.app.ui.components.SecondaryButton
import dev.wrenaudio.app.ui.components.SectionLabel
import dev.wrenaudio.app.ui.components.StateMotionMillis
import dev.wrenaudio.app.ui.components.TextAction
import dev.wrenaudio.app.ui.theme.WrenTheme

@Composable
fun HomeScreen(
    state: MainUiState,
    onStandby: () -> Unit,
    onPrivacy: () -> Unit,
    onMuteSpeaker: () -> Unit,
    onMicPermission: () -> Unit,
    onNotifications: () -> Unit,
    onBatteryOptimization: () -> Unit,
    onPairPc: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = WrenTheme.colors
    val session = state.standby
    val phase = session.phase
    val running = phase != ConnectionPhase.Stopped
    val connected = phase == ConnectionPhase.Standby || phase == ConnectionPhase.Active
    val micLive = session.micActive && !session.privacyMuted
    val speakerLive = session.speakerActive && !session.speakerMuted
    val firstPc = state.pairedPcs.firstOrNull()
    val pcName = session.pc?.name ?: firstPc?.name.orEmpty()
    val needsPairing = firstPc == null
    val audio = when {
        session.micActive && session.speakerActive -> "microphone and speaker"
        session.speakerActive -> "speaker"
        else -> "microphone"
    }
    val (status, subtitle) = if (needsPairing) {
        "Not set up" to "Pair your Windows PC to use this phone as its microphone and speaker."
    } else when (phase) {
        ConnectionPhase.Stopped -> "Off" to "Turn on to let your PC use this phone whenever it needs audio."
        ConnectionPhase.Connecting -> "Connecting" to "Looking for ${firstPc?.name ?: pcName}…"
        ConnectionPhase.Reconnecting -> "Reconnecting" to "Looking for ${firstPc?.name ?: pcName}…"
        ConnectionPhase.Standby -> "Ready" to "Connected to $pcName. Audio starts on its own when your PC needs it."
        ConnectionPhase.Active -> "Live" to "$pcName is using your $audio."
    }

    ScreenColumn(title = null, modifier = modifier) {
        Text("WrenAudio", style = WrenTheme.type.title, color = colors.textSecondary)
        Column(Modifier.fillMaxWidth(), horizontalAlignment = Alignment.CenterHorizontally,
            verticalArrangement = Arrangement.spacedBy(8.dp)) {
            SignalOrb(phase, maxOf(session.micLevel, session.speakerLevel), onStandby)
            Text(status, Modifier.semantics { liveRegion = LiveRegionMode.Polite },
                style = WrenTheme.type.status, color = colors.textPrimary, textAlign = TextAlign.Center)
            Text(subtitle, style = WrenTheme.type.body, color = colors.textSecondary,
                textAlign = TextAlign.Center, maxLines = 2, overflow = TextOverflow.Ellipsis)
            if (connected && !needsPairing) {
                val telemetry = buildList {
                    session.rttMs?.let { add("$it ms") }
                    if (session.batteryPct > 0 || session.charging) {
                        add("${session.batteryPct}% battery" + if (session.charging) " charging" else "")
                    }
                    session.route.takeIf { it.isNotBlank() }?.let { add(it) }
                }.joinToString(" · ")
                if (telemetry.isNotEmpty()) {
                    Text(telemetry, style = WrenTheme.type.telemetry, color = colors.textTertiary,
                        textAlign = TextAlign.Center)
                }
            }
        }
        when {
            needsPairing -> PrimaryButton("Pair a computer", onPairPc, Modifier.fillMaxWidth())
            running -> SecondaryButton("Turn off", onStandby, Modifier.fillMaxWidth())
            else -> PrimaryButton("Turn on", onStandby, Modifier.fillMaxWidth())
        }
        if (!state.micGranted || !state.notificationsGranted || !state.batteryExempt) {
            Column {
                SectionLabel("Finish setup")
                GroupCard {
                    if (!state.micGranted) {
                        SetupRow(Icons.Rounded.Mic, "Microphone access",
                            "Needed to send your voice to the PC.", onMicPermission)
                    }
                    if (!state.notificationsGranted) {
                        if (!state.micGranted) InsetDivider()
                        SetupRow(Icons.Rounded.Notifications, "Notifications",
                            "Shows when audio is in use.", onNotifications)
                    }
                    if (!state.batteryExempt) {
                        if (!state.micGranted || !state.notificationsGranted) InsetDivider()
                        SetupRow(Icons.Rounded.BatteryAlert, "Background activity",
                            "Keeps WrenAudio ready while the screen is off.", onBatteryOptimization)
                    }
                }
            }
        }
        if (running) {
            Column {
                SectionLabel("Audio")
                GroupCard {
                    AudioRow("Microphone", "Phone to PC", Icons.Rounded.Mic, Icons.Rounded.MicOff,
                        micLive, session.privacyMuted, session.micLevel, onPrivacy)
                    InsetDivider()
                    AudioRow("Speaker", "PC to phone", Icons.AutoMirrored.Rounded.VolumeUp,
                        Icons.AutoMirrored.Rounded.VolumeOff, speakerLive, session.speakerMuted,
                        session.speakerLevel, onMuteSpeaker)
                }
            }
        }
    }
}

@Composable
private fun SignalOrb(phase: ConnectionPhase, level: Float, onClick: () -> Unit) {
    val colors = WrenTheme.colors
    val connecting = phase == ConnectionPhase.Connecting || phase == ConnectionPhase.Reconnecting
    val active = phase == ConnectionPhase.Active
    val ready = phase == ConnectionPhase.Standby
    val motion = if (connecting || active) {
        val transition = rememberInfiniteTransition(label = "Signal")
        transition.animateFloat(
            initialValue = 0f, targetValue = 1f,
            animationSpec = infiniteRepeatable(tween(1_600, easing = FastOutSlowInEasing), RepeatMode.Reverse),
            label = "Signal pulse",
        )
    } else null
    val amplitude by animateFloatAsState(
        if (active && level.isFinite()) level.coerceIn(0f, 1f) else 0f,
        tween(StateMotionMillis, easing = FastOutSlowInEasing), label = "Signal level",
    )
    val disc by animateColorAsState(
        when {
            active -> colors.live
            ready -> colors.liveSoft
            else -> colors.surfaceRaised
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing), label = "Signal disc",
    )
    val ink by animateColorAsState(
        when {
            active -> colors.onInverse
            ready -> colors.live
            else -> colors.textSecondary
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing), label = "Signal glyph",
    )
    val ringTint by animateColorAsState(
        when {
            connecting -> colors.textTertiary.copy(alpha = 0.42f)
            active -> colors.live.copy(alpha = 0.13f)
            else -> colors.hairline
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing), label = "Signal rings",
    )
    val outerTint by animateColorAsState(
        if (ready) colors.liveSoft else when {
            connecting -> colors.textTertiary.copy(alpha = 0.42f)
            active -> colors.live.copy(alpha = 0.13f)
            else -> colors.hairline
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing), label = "Signal outer ring",
    )
    val action = if (phase == ConnectionPhase.Stopped) "Turn on" else "Turn off"
    Box(
        Modifier.size(184.dp).clip(CircleShape).clickable(role = Role.Button, onClick = onClick)
            .semantics { contentDescription = action },
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val pulse = motion?.value ?: 0f
            repeat(3) { ring ->
                val offset = when {
                    connecting -> pulse * (4f + ring * 2f)
                    active -> pulse * (2f + amplitude * (4f + ring))
                    else -> 0f
                }
                val tint = if (ring == 2) outerTint else ringTint
                val opacity = when {
                    connecting -> tint.alpha - pulse * 0.25f
                    active -> tint.alpha + amplitude * 0.24f + pulse * 0.06f
                    else -> tint.alpha
                }
                drawCircle(tint.copy(alpha = opacity.coerceIn(0f, 1f)),
                    radius = (52f + ring * 15f + offset).dp.toPx(), style = Stroke(1.dp.toPx()))
            }
        }
        Box(Modifier.size(88.dp).background(disc, CircleShape), contentAlignment = Alignment.Center) {
            Icon(Icons.Rounded.PowerSettingsNew, null, Modifier.size(36.dp), tint = ink)
        }
    }
}

@Composable
private fun SetupRow(icon: ImageVector, title: String, description: String, onAllow: () -> Unit) {
    ListRow(icon, title, description, tone = IconTone.Attention, trailing = { TextAction("Allow", onAllow) })
}

@Composable
private fun AudioRow(
    title: String,
    idle: String,
    icon: ImageVector,
    mutedIcon: ImageVector,
    live: Boolean,
    muted: Boolean,
    level: Float,
    onToggle: () -> Unit,
) {
    val colors = WrenTheme.colors
    val tone = when {
        muted -> IconTone.Danger
        live -> IconTone.Live
        else -> IconTone.Neutral
    }
    ListRow(
        icon, title, when {
            muted -> "Muted"
            live -> "Live"
            else -> idle
        },
        tone = tone,
        subtitleColor = when {
            muted -> colors.danger
            live -> colors.live
            else -> colors.textSecondary
        },
        trailing = {
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                if (live) LevelMeter(level, colors.live)
                RoundIconAction(if (muted) mutedIcon else icon,
                    if (muted) "Unmute ${title.lowercase()}" else "Mute ${title.lowercase()}",
                    onToggle, tone = if (muted) IconTone.Danger else IconTone.Neutral)
            }
        },
    )
}
