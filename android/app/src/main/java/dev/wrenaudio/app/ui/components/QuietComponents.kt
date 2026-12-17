package dev.wrenaudio.app.ui.components

import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.RowScope
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import dev.wrenaudio.app.ui.theme.WrenColors
import dev.wrenaudio.app.ui.theme.WrenTheme
import kotlin.math.ceil

val GlassNavClearance = 80.dp
val GlassScrollBottomPadding = 48.dp
val SectionGap = 28.dp
const val StateMotionMillis = 220

@Composable
fun ScreenColumn(
    title: String?,
    modifier: Modifier = Modifier,
    trailing: (@Composable () -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit,
) {
    Column(
        modifier
            .fillMaxSize()
            .statusBarsPadding()
            .navigationBarsPadding()
            .padding(bottom = GlassNavClearance)
            .verticalScroll(rememberScrollState())
            .padding(start = 20.dp, top = 16.dp, end = 20.dp, bottom = GlassScrollBottomPadding),
        verticalArrangement = Arrangement.spacedBy(SectionGap),
    ) {
        if (title != null) {
            Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
                Text(title, Modifier.weight(1f), color = WrenTheme.colors.textPrimary, style = WrenTheme.type.display)
                trailing?.invoke()
            }
        }
        content()
    }
}

@Composable
fun SectionLabel(text: String) {
    Text(text, Modifier.padding(start = 4.dp, bottom = 8.dp),
        color = WrenTheme.colors.textSecondary, style = WrenTheme.type.caption)
}

@Composable
fun GroupCard(modifier: Modifier = Modifier, content: @Composable ColumnScope.() -> Unit) {
    val colors = WrenTheme.colors
    val shape = RoundedCornerShape(24.dp)
    Column(
        modifier.fillMaxWidth().clip(shape).background(colors.surface).border(1.dp, colors.hairline, shape),
        content = content,
    )
}

@Composable
fun InsetDivider() {
    HorizontalDivider(Modifier.padding(start = 74.dp), thickness = 1.dp, color = WrenTheme.colors.hairline)
}

enum class IconTone { Neutral, Live, Danger, Attention }

private fun IconTone.fill(colors: WrenColors) = when (this) {
    IconTone.Neutral -> colors.surfaceRaised
    IconTone.Live -> colors.liveSoft
    IconTone.Danger -> colors.dangerSoft
    IconTone.Attention -> colors.attentionSoft
}

private fun IconTone.ink(colors: WrenColors) = when (this) {
    IconTone.Neutral -> colors.textPrimary
    IconTone.Live -> colors.live
    IconTone.Danger -> colors.danger
    IconTone.Attention -> colors.attention
}

@Composable
fun IconWell(icon: ImageVector, tone: IconTone = IconTone.Neutral, size: Dp = 44.dp) {
    val colors = WrenTheme.colors
    Box(Modifier.size(size).background(tone.fill(colors), RoundedCornerShape(14.dp)),
        contentAlignment = Alignment.Center) {
        Icon(icon, null, Modifier.size(if (size > 44.dp) 40.dp else 24.dp), tint = tone.ink(colors))
    }
}

@Composable
fun RoundIconAction(
    icon: ImageVector,
    description: String,
    onClick: () -> Unit,
    tone: IconTone = IconTone.Neutral,
    enabled: Boolean = true,
) {
    val colors = WrenTheme.colors
    Box(
        Modifier.size(48.dp).clip(CircleShape).clickable(enabled = enabled, role = Role.Button, onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        Box(Modifier.size(44.dp).background(tone.fill(colors), CircleShape), contentAlignment = Alignment.Center) {
            Icon(icon, description, tint = if (enabled) tone.ink(colors) else colors.textTertiary)
        }
    }
}

@Composable
fun ListRow(
    icon: ImageVector,
    title: String,
    subtitle: String? = null,
    modifier: Modifier = Modifier,
    tone: IconTone = IconTone.Neutral,
    titleColor: Color = WrenTheme.colors.textPrimary,
    subtitleColor: Color = WrenTheme.colors.textSecondary,
    supporting: (@Composable () -> Unit)? = null,
    trailing: (@Composable RowScope.() -> Unit)? = null,
    onClick: (() -> Unit)? = null,
) {
    val click = if (onClick != null) Modifier.clickable(role = Role.Button, onClick = onClick) else Modifier
    Row(
        modifier.fillMaxWidth().then(click).heightIn(min = 48.dp).padding(horizontal = 16.dp, vertical = 14.dp),
        horizontalArrangement = Arrangement.spacedBy(14.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        IconWell(icon, tone)
        Column(Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(2.dp)) {
            Text(title, style = WrenTheme.type.title, color = titleColor)
            if (subtitle != null) Text(subtitle, style = WrenTheme.type.body, color = subtitleColor)
            supporting?.invoke()
        }
        trailing?.invoke(this)
    }
}

@Composable
fun PrimaryButton(
    text: String, onClick: () -> Unit, modifier: Modifier = Modifier,
    enabled: Boolean = true, loading: Boolean = false,
) {
    val colors = WrenTheme.colors
    QuietButton(text, onClick, modifier, enabled, loading, colors.textPrimary, colors.onInverse, 24.dp)
}

@Composable
fun SecondaryButton(
    text: String, onClick: () -> Unit, modifier: Modifier = Modifier,
    enabled: Boolean = true, loading: Boolean = false,
) {
    val colors = WrenTheme.colors
    QuietButton(text, onClick, modifier, enabled, loading, colors.surfaceRaised, colors.textPrimary, 24.dp)
}

@Composable
fun TextAction(
    text: String, onClick: () -> Unit, modifier: Modifier = Modifier,
    enabled: Boolean = true, loading: Boolean = false, color: Color = WrenTheme.colors.textPrimary,
) {
    QuietButton(text, onClick, modifier, enabled, loading, Color.Transparent, color, 8.dp)
}

@Composable
private fun QuietButton(
    text: String, onClick: () -> Unit, modifier: Modifier, enabled: Boolean, loading: Boolean,
    fill: Color, ink: Color, horizontalPadding: Dp,
) {
    val colors = WrenTheme.colors
    val available = enabled || loading
    val foreground = if (available) ink else colors.textTertiary
    Surface(
        onClick = onClick,
        enabled = enabled && !loading,
        modifier = modifier.heightIn(min = 54.dp).widthIn(min = 48.dp),
        shape = CircleShape,
        color = if (available || fill == Color.Transparent) fill else colors.surfaceRaised,
        contentColor = foreground,
    ) {
        Row(Modifier.padding(horizontal = horizontalPadding, vertical = 6.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp, Alignment.CenterHorizontally),
            verticalAlignment = Alignment.CenterVertically) {
            if (loading) CircularProgressIndicator(Modifier.size(18.dp), color = foreground,
                trackColor = Color.Transparent, strokeWidth = 2.dp)
            Text(text, style = WrenTheme.type.button, textAlign = TextAlign.Center)
        }
    }
}

@Composable
fun QuietSwitch(checked: Boolean, onCheckedChange: ((Boolean) -> Unit)?) {
    val colors = WrenTheme.colors
    Switch(
        checked = checked,
        onCheckedChange = onCheckedChange,
        colors = SwitchDefaults.colors(
            checkedThumbColor = colors.onInverse,
            checkedTrackColor = colors.textPrimary,
            checkedBorderColor = Color.Transparent,
            uncheckedThumbColor = colors.textTertiary,
            uncheckedTrackColor = colors.surfaceRaised,
            uncheckedBorderColor = Color.Transparent,
        ),
    )
}

@Composable
fun SegmentedControl(
    options: List<String>, selected: Int, onSelect: (Int) -> Unit, enabled: Boolean = true,
) {
    val colors = WrenTheme.colors
    Row(
        Modifier.fillMaxWidth().heightIn(min = 48.dp).background(colors.surfaceRaised, CircleShape)
            .selectableGroup().padding(2.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        options.forEachIndexed { index, option ->
            val current = index == selected
            val appearance = if (current) Modifier.background(colors.surface, CircleShape)
                .border(1.dp, colors.hairline, CircleShape) else Modifier
            Box(
                Modifier.weight(1f).heightIn(min = 44.dp).clip(CircleShape).then(appearance)
                    .selectable(current, enabled = enabled, role = Role.Tab) { onSelect(index) }
                    .padding(horizontal = 8.dp, vertical = 6.dp),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    option,
                    style = WrenTheme.type.caption,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                    color = if (current) colors.textPrimary else colors.textSecondary,
                )
            }
        }
    }
}

@Composable
fun LevelMeter(level: Float, color: Color) {
    val quiet = WrenTheme.colors.hairline
    val amplitude by animateFloatAsState(level.takeIf { it.isFinite() }?.coerceIn(0f, 1f) ?: 0f,
        animationSpec = tween(StateMotionMillis, easing = FastOutSlowInEasing), label = "Audio level")
    val lit = ceil(amplitude * 5).toInt()
    Row(horizontalArrangement = Arrangement.spacedBy(3.dp), verticalAlignment = Alignment.Bottom) {
        repeat(5) { index ->
            Box(Modifier.size(width = 3.dp, height = (6 + index * 3).dp)
                .background(if (index < lit) color else quiet, CircleShape))
        }
    }
}

@Composable
fun StatusPill(text: String, tone: IconTone) {
    val colors = WrenTheme.colors
    val ink = tone.ink(colors)
    Row(
        Modifier.background(tone.fill(colors), CircleShape).padding(horizontal = 8.dp, vertical = 4.dp),
        horizontalArrangement = Arrangement.spacedBy(5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(Modifier.size(5.dp).background(ink, CircleShape))
        Text(text, color = ink, style = WrenTheme.type.caption, maxLines = 1, overflow = TextOverflow.Ellipsis)
    }
}

@Composable
fun QuietField(
    value: String,
    onValueChange: (String) -> Unit,
    label: String,
    keyboardOptions: KeyboardOptions,
    modifier: Modifier = Modifier,
    placeholder: String = "",
    enabled: Boolean = true,
) {
    val colors = WrenTheme.colors
    Column(modifier, verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Text(label, style = WrenTheme.type.caption, color = colors.textSecondary)
        BasicTextField(
            value,
            onValueChange,
            modifier = Modifier.fillMaxWidth().semantics { contentDescription = label },
            enabled = enabled,
            singleLine = true,
            textStyle = WrenTheme.type.body.copy(color = if (enabled) colors.textPrimary else colors.textSecondary),
            cursorBrush = SolidColor(colors.textPrimary),
            keyboardOptions = keyboardOptions,
            decorationBox = { inner ->
                Box(
                    Modifier.fillMaxWidth().heightIn(min = 56.dp)
                        .background(colors.surfaceRaised, RoundedCornerShape(16.dp)).padding(horizontal = 16.dp),
                    contentAlignment = Alignment.CenterStart,
                ) {
                    if (value.isEmpty() && placeholder.isNotEmpty()) {
                        Text(placeholder, style = WrenTheme.type.body, color = colors.textTertiary, maxLines = 1)
                    }
                    inner()
                }
            },
        )
    }
}
