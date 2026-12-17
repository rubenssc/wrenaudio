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
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Notifications
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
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
import dev.wrenaudio.app.ui.components.StatusPill
import dev.wrenaudio.app.ui.components.TextAction
import dev.wrenaudio.app.ui.theme.WrenIcons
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
    val session = state.standby
    val phase = session.phase
    val running = phase != ConnectionPhase.Stopped
    val needsPairing = state.pairedPcs.isEmpty()
    val summary = deriveHomeStatus(session, state.pairedPcs)
    val metrics = deriveHomeMetrics(session)
    val showSetup = !needsPairing && (!state.micGranted || !state.notificationsGranted || !state.batteryExempt)
    val config = LocalConfiguration.current
    val compactHero = config.screenHeightDp < 700 || config.screenWidthDp < 360 || config.fontScale >= 1.3f
    val tallHero = config.screenHeightDp >= 780 && config.screenWidthDp >= 360 && config.fontScale < 1.3f
    val stackHeader = config.fontScale >= 1.35f || config.screenWidthDp < 320

    ScreenColumn(title = null, modifier = modifier) {
        HomeHeader(
            status = summary.status,
            tone = summary.tone,
            targetPcName = summary.targetPcName,
            stacked = stackHeader,
        )

        BoxWithConstraints(Modifier.fillMaxWidth(), contentAlignment = Alignment.Center) {
            val orbSize = when {
                compactHero || maxWidth < 320.dp -> 148.dp
                tallHero -> 188.dp
                else -> 172.dp
            }
            SignalOrb(
                phase = phase,
                tone = summary.tone,
                statusLabel = summary.status,
                level = maxOf(
                    if (summary.micLive) session.micLevel else 0f,
                    if (summary.speakerLive) session.speakerLevel else 0f,
                ),
                needsPairing = needsPairing,
                orbSize = orbSize,
                onClick = if (needsPairing) onPairPc else onStandby,
            )
        }

        when {
            needsPairing -> PrimaryButton("Pair a computer", onPairPc, Modifier.fillMaxWidth())
            running -> SecondaryButton("Turn off", onStandby, Modifier.fillMaxWidth())
            else -> PrimaryButton("Turn on", onStandby, Modifier.fillMaxWidth())
        }

        val audioSection: @Composable () -> Unit = {
            AudioControlsSection(
                micLive = summary.micLive,
                micMuted = session.privacyMuted,
                micLevel = session.micLevel,
                speakerLive = summary.speakerLive,
                speakerMuted = session.speakerMuted,
                speakerLevel = session.speakerLevel,
                metrics = metrics,
                stackMetrics = stackHeader,
                onPrivacy = onPrivacy,
                onMuteSpeaker = onMuteSpeaker,
            )
        }
        val setupSection: @Composable () -> Unit = {
            FinishSetupSection(
                micGranted = state.micGranted,
                notificationsGranted = state.notificationsGranted,
                batteryExempt = state.batteryExempt,
                onMicPermission = onMicPermission,
                onNotifications = onNotifications,
                onBatteryOptimization = onBatteryOptimization,
            )
        }

        if (summary.isConnected) {
            audioSection()
            if (showSetup) setupSection()
        } else {
            if (showSetup) setupSection()
            if (running && !needsPairing) audioSection()
        }
    }
}

private fun HomeStatusTone.toIconTone(): IconTone = when (this) {
    HomeStatusTone.Neutral -> IconTone.Neutral
    HomeStatusTone.Live -> IconTone.Live
    HomeStatusTone.Danger -> IconTone.Danger
}

@Composable
private fun HomeHeader(
    status: String,
    tone: HomeStatusTone,
    targetPcName: String?,
    stacked: Boolean,
) {
    val colors = WrenTheme.colors
    val pcName = targetPcName?.takeIf { it.isNotBlank() }
    val brand: @Composable (Modifier) -> Unit = { brandModifier ->
        Column(
            modifier = brandModifier,
            verticalArrangement = Arrangement.spacedBy(2.dp),
        ) {
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                WrenBrandMark(tone)
                Text(
                    text = "WrenAudio",
                    style = WrenTheme.type.title,
                    color = colors.textPrimary,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            if (pcName != null) {
                Text(
                    text = pcName,
                    modifier = Modifier.padding(start = 30.dp),
                    style = WrenTheme.type.caption,
                    color = colors.textSecondary,
                    maxLines = 1,
                    softWrap = false,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }
    }
    val statusBadge: @Composable () -> Unit = {
        Box(Modifier.semantics { liveRegion = LiveRegionMode.Polite }) {
            StatusPill(text = status, tone = tone.toIconTone())
        }
    }
    if (stacked) {
        Column(
            Modifier.fillMaxWidth(),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            brand(Modifier.fillMaxWidth())
            statusBadge()
        }
    } else {
        Row(
            Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = if (pcName == null) Alignment.CenterVertically else Alignment.Top,
        ) {
            brand(Modifier.weight(1f))
            statusBadge()
        }
    }
}

@Composable
private fun WrenBrandMark(tone: HomeStatusTone) {
    val colors = WrenTheme.colors
    val strokeColor = colors.textPrimary
    val accent = when (tone) {
        HomeStatusTone.Live -> colors.live
        HomeStatusTone.Danger -> colors.danger
        HomeStatusTone.Neutral -> colors.textSecondary
    }
    Canvas(Modifier.size(22.dp)) {
        val sx = size.width / 24f
        val sy = size.height / 24f
        val body = Path().apply {
            moveTo(4.0f * sx, 9.2f * sy)
            lineTo(5.6f * sx, 13.8f * sy)
            cubicTo(6.8f * sx, 16.8f * sy, 10.2f * sx, 18.2f * sy, 13.4f * sx, 17.6f * sy)
            cubicTo(17.2f * sx, 16.8f * sy, 19.2f * sx, 13.8f * sy, 19.2f * sx, 10.4f * sy)
            cubicTo(19.2f * sx, 7.8f * sy, 17.2f * sx, 6.2f * sy, 14.8f * sx, 6.2f * sy)
            cubicTo(12.4f * sx, 6.2f * sy, 11.0f * sx, 8.2f * sy, 9.8f * sx, 10.0f * sy)
            cubicTo(9.1f * sx, 11.1f * sy, 8.2f * sx, 11.5f * sy, 7.1f * sx, 11.5f * sy)
        }
        drawPath(
            path = body,
            color = strokeColor,
            style = Stroke(width = 1.7.dp.toPx(), cap = StrokeCap.Round, join = StrokeJoin.Round),
        )
        drawLine(
            color = strokeColor,
            start = Offset(19.2f * sx, 9.4f * sy),
            end = Offset(21.6f * sx, 9.0f * sy),
            strokeWidth = 1.7.dp.toPx(),
            cap = StrokeCap.Round,
        )
        drawCircle(
            color = accent,
            radius = 1.4.dp.toPx(),
            center = Offset(15.2f * sx, 9.6f * sy),
        )
    }
}

@Composable
private fun AudioControlsSection(
    micLive: Boolean,
    micMuted: Boolean,
    micLevel: Float,
    speakerLive: Boolean,
    speakerMuted: Boolean,
    speakerLevel: Float,
    metrics: HomeMetricsSummary?,
    stackMetrics: Boolean,
    onPrivacy: () -> Unit,
    onMuteSpeaker: () -> Unit,
) {
    val colors = WrenTheme.colors
    GroupCard {
        if (metrics != null) {
            MetricsSummaryStrip(
                metrics = metrics,
                stacked = stackMetrics,
            )
            HorizontalDivider(thickness = 1.dp, color = colors.hairline)
        }
        AudioRow(
            title = "Microphone",
            idle = "Phone to PC",
            icon = WrenIcons.Mic,
            mutedIcon = WrenIcons.MicOff,
            live = micLive,
            muted = micMuted,
            level = micLevel,
            onToggle = onPrivacy,
        )
        InsetDivider()
        AudioRow(
            title = "Speaker",
            idle = "PC to phone",
            icon = WrenIcons.VolumeUp,
            mutedIcon = WrenIcons.VolumeOff,
            live = speakerLive,
            muted = speakerMuted,
            level = speakerLevel,
            onToggle = onMuteSpeaker,
        )
    }
}

@Composable
private fun MetricsSummaryStrip(
    metrics: HomeMetricsSummary,
    stacked: Boolean,
) {
    val colors = WrenTheme.colors
    if (stacked) {
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            StackedMetricRow(label = "Ping", value = metrics.ping)
            HorizontalDivider(thickness = 1.dp, color = colors.hairline)
            StackedMetricRow(label = "Quality", value = metrics.quality)
            HorizontalDivider(thickness = 1.dp, color = colors.hairline)
            StackedMetricRow(label = "Output", value = metrics.output)
        }
    } else {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(IntrinsicSize.Min)
                .padding(horizontal = 8.dp, vertical = 12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            MetricColumn(label = "Ping", value = metrics.ping, modifier = Modifier.weight(1f))
            MetricVerticalSeparator()
            MetricColumn(label = "Quality", value = metrics.quality, modifier = Modifier.weight(1f))
            MetricVerticalSeparator()
            MetricColumn(label = "Output", value = metrics.output, modifier = Modifier.weight(1f))
        }
    }
}

@Composable
private fun MetricVerticalSeparator() {
    Box(
        Modifier
            .padding(vertical = 4.dp)
            .width(1.dp)
            .fillMaxHeight()
            .background(WrenTheme.colors.hairline),
    )
}

@Composable
private fun MetricColumn(
    label: String,
    value: String,
    modifier: Modifier = Modifier,
) {
    val colors = WrenTheme.colors
    Column(
        modifier = modifier
            .padding(horizontal = 6.dp)
            .semantics(mergeDescendants = true) {},
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(2.dp),
    ) {
        Text(
            text = label,
            style = WrenTheme.type.caption.copy(fontSize = 11.sp, lineHeight = 14.sp),
            color = colors.textTertiary,
            textAlign = TextAlign.Center,
        )
        Text(
            text = value,
            style = WrenTheme.type.telemetry.copy(
                fontSize = 14.sp,
                lineHeight = 19.sp,
                fontWeight = FontWeight.Medium,
            ),
            color = colors.textPrimary,
            textAlign = TextAlign.Center,
        )
    }
}

@Composable
private fun StackedMetricRow(
    label: String,
    value: String,
) {
    val colors = WrenTheme.colors
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .semantics(mergeDescendants = true) {},
        horizontalArrangement = Arrangement.spacedBy(12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Text(
            text = label,
            style = WrenTheme.type.caption.copy(fontSize = 11.sp, lineHeight = 14.sp),
            color = colors.textTertiary,
        )
        Text(
            text = value,
            modifier = Modifier.weight(1f),
            style = WrenTheme.type.telemetry.copy(
                fontSize = 14.sp,
                lineHeight = 19.sp,
                fontWeight = FontWeight.Medium,
            ),
            color = colors.textPrimary,
            textAlign = TextAlign.End,
        )
    }
}

@Composable
private fun FinishSetupSection(
    micGranted: Boolean,
    notificationsGranted: Boolean,
    batteryExempt: Boolean,
    onMicPermission: () -> Unit,
    onNotifications: () -> Unit,
    onBatteryOptimization: () -> Unit,
) {
    Column {
        SectionLabel("Finish setup")
        GroupCard {
            if (!micGranted) {
                SetupRow(
                    WrenIcons.Mic,
                    "Microphone access",
                    "Needed to send your voice to the PC.",
                    onMicPermission,
                )
            }
            if (!notificationsGranted) {
                if (!micGranted) InsetDivider()
                SetupRow(
                    Icons.Rounded.Notifications,
                    "Notifications",
                    "Shows when audio is in use.",
                    onNotifications,
                )
            }
            if (!batteryExempt) {
                if (!micGranted || !notificationsGranted) InsetDivider()
                SetupRow(
                    WrenIcons.BatteryAlert,
                    "Background activity",
                    "Keeps WrenAudio ready while the screen is off.",
                    onBatteryOptimization,
                )
            }
        }
    }
}

@Composable
private fun SignalOrb(
    phase: ConnectionPhase,
    tone: HomeStatusTone,
    statusLabel: String,
    level: Float,
    needsPairing: Boolean,
    orbSize: Dp,
    onClick: () -> Unit,
) {
    val colors = WrenTheme.colors
    val connecting = phase == ConnectionPhase.Connecting || phase == ConnectionPhase.Reconnecting
    val activeLive = phase == ConnectionPhase.Active && tone == HomeStatusTone.Live
    val muted = tone == HomeStatusTone.Danger
    val ready = tone == HomeStatusTone.Live && !activeLive
    val motion = if (connecting || activeLive) {
        val transition = rememberInfiniteTransition(label = "Signal")
        transition.animateFloat(
            initialValue = 0f,
            targetValue = 1f,
            animationSpec = infiniteRepeatable(
                tween(1_600, easing = FastOutSlowInEasing),
                RepeatMode.Reverse,
            ),
            label = "Signal pulse",
        )
    } else null
    val amplitude by animateFloatAsState(
        if (activeLive && level.isFinite()) level.coerceIn(0f, 1f) else 0f,
        tween(StateMotionMillis, easing = FastOutSlowInEasing),
        label = "Signal level",
    )
    val disc by animateColorAsState(
        when {
            muted -> colors.dangerSoft
            activeLive -> colors.live
            ready -> colors.liveSoft
            else -> colors.surfaceRaised
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing),
        label = "Signal disc",
    )
    val ink by animateColorAsState(
        when {
            muted -> colors.danger
            activeLive -> colors.onInverse
            ready -> colors.live
            else -> colors.textSecondary
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing),
        label = "Signal glyph",
    )
    val ringTint by animateColorAsState(
        when {
            muted -> colors.danger.copy(alpha = 0.24f)
            connecting -> colors.textTertiary.copy(alpha = 0.45f)
            activeLive -> colors.live.copy(alpha = 0.16f)
            else -> colors.hairline
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing),
        label = "Signal rings",
    )
    val outerTint by animateColorAsState(
        when {
            muted -> colors.dangerSoft
            ready -> colors.liveSoft
            connecting -> colors.textTertiary.copy(alpha = 0.45f)
            activeLive -> colors.live.copy(alpha = 0.16f)
            else -> colors.hairline
        },
        tween(StateMotionMillis, easing = FastOutSlowInEasing),
        label = "Signal outer ring",
    )
    val action = when {
        needsPairing -> "Pair a computer"
        phase == ConnectionPhase.Stopped -> "Turn on"
        else -> "Turn off"
    }
    val discSize = orbSize * 0.48f
    Box(
        Modifier.size(orbSize).clip(CircleShape).clickable(role = Role.Button, onClick = onClick)
            .semantics {
                contentDescription = action
                stateDescription = statusLabel
            },
        contentAlignment = Alignment.Center,
    ) {
        Canvas(Modifier.fillMaxSize()) {
            val pulse = motion?.value ?: 0f
            val maxRadius = size.minDimension * 0.48f
            val baseRadius = size.minDimension * 0.29f
            val step = (maxRadius - baseRadius) / 2.4f
            repeat(3) { ring ->
                val offset = when {
                    connecting -> pulse * (step * 0.26f)
                    activeLive -> pulse * (step * (0.14f + amplitude * 0.22f))
                    else -> 0f
                }
                val tint = if (ring == 2) outerTint else ringTint
                val opacity = when {
                    connecting -> tint.alpha - pulse * 0.20f
                    activeLive -> tint.alpha + amplitude * 0.24f + pulse * 0.06f
                    else -> tint.alpha
                }
                val radius = (baseRadius + ring * step + offset).coerceAtMost(maxRadius)
                drawCircle(
                    color = tint.copy(alpha = opacity.coerceIn(0f, 1f)),
                    radius = radius,
                    style = Stroke(1.dp.toPx()),
                )
            }
        }
        Box(Modifier.size(discSize).background(disc, CircleShape), contentAlignment = Alignment.Center) {
            Icon(
                if (needsPairing) WrenIcons.Computer else WrenIcons.PowerSettingsNew,
                null,
                Modifier.size(discSize * 0.41f),
                tint = ink,
            )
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
    val statusText = audioDirectionSubtitle(live, muted, idle)
    val tone = when {
        muted -> IconTone.Danger
        live -> IconTone.Live
        else -> IconTone.Neutral
    }
    ListRow(
        icon = if (muted) mutedIcon else icon,
        title = title,
        subtitle = statusText,
        modifier = Modifier.semantics { stateDescription = statusText },
        tone = tone,
        subtitleColor = when {
            muted -> colors.danger
            live -> colors.live
            else -> colors.textSecondary
        },
        trailing = {
            Row(
                horizontalArrangement = Arrangement.spacedBy(8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                if (live) LevelMeter(level, colors.live)
                RoundIconAction(
                    icon = if (muted) mutedIcon else icon,
                    description = if (muted) "Unmute ${title.lowercase()}" else "Mute ${title.lowercase()}",
                    onClick = onToggle,
                    tone = if (muted) IconTone.Danger else IconTone.Neutral,
                )
            }
        },
    )
}
