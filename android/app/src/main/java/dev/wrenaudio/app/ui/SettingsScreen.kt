package dev.wrenaudio.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.VolumeUp
import androidx.compose.material.icons.rounded.BatteryAlert
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.GraphicEq
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.RestartAlt
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material.icons.rounded.Tune
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.dp
import dev.wrenaudio.app.data.AppPreferences
import dev.wrenaudio.app.protocol.CodecPreset
import dev.wrenaudio.app.ui.components.GroupCard
import dev.wrenaudio.app.ui.components.IconTone
import dev.wrenaudio.app.ui.components.InsetDivider
import dev.wrenaudio.app.ui.components.ListRow
import dev.wrenaudio.app.ui.components.QuietSwitch
import dev.wrenaudio.app.ui.components.ScreenColumn
import dev.wrenaudio.app.ui.components.SectionLabel
import dev.wrenaudio.app.ui.components.StatusPill
import dev.wrenaudio.app.ui.components.TextAction
import dev.wrenaudio.app.ui.theme.WrenTheme
import java.util.Locale

private val MicGainRange = -12f..24f
private data class QualityMode(val codec: CodecPreset, val label: String, val description: String, val icon: ImageVector)

private val AudioQualityModes = listOf(
    QualityMode(CodecPreset.Opus5ms, "Fast", "Lowest delay. Best on strong, stable Wi-Fi.", Icons.Rounded.Speed),
    QualityMode(CodecPreset.Opus10ms, "Balanced", "Recommended. Clear sound that copes with weaker Wi-Fi.", Icons.Rounded.Tune),
    QualityMode(CodecPreset.RawPcm5ms, "Lossless", "Uncompressed. Uses the most bandwidth.", Icons.Rounded.GraphicEq),
)

@Composable
fun SettingsScreen(
    preferences: AppPreferences,
    batteryExempt: Boolean,
    appVersion: String,
    activeCodec: CodecPreset?,
    configuredCodec: CodecPreset?,
    onAudioQualityChange: (CodecPreset) -> Unit,
    onChange: ((AppPreferences) -> AppPreferences) -> Unit,
    onGainPreview: (Float) -> Unit,
    onGainCommit: () -> Unit,
    onBatteryOptimization: () -> Unit,
    modifier: Modifier = Modifier,
) {
    val colors = WrenTheme.colors
    val canChange = configuredCodec != null
    val selected = configuredCodec ?: activeCodec

    ScreenColumn("Settings", modifier) {
        Column {
            SectionLabel("Audio quality")
            GroupCard(Modifier.selectableGroup()) {
                AudioQualityModes.forEachIndexed { index, (codec, label, description, icon) ->
                    if (index > 0) InsetDivider()
                    ListRow(
                        icon, label, description,
                        modifier = Modifier.selectable(selected = codec == selected, enabled = canChange,
                            role = Role.RadioButton) { onAudioQualityChange(codec) },
                        titleColor = if (canChange || codec == selected) colors.textPrimary else colors.textSecondary,
                        trailing = {
                            if (codec == selected) Icon(Icons.Rounded.Check, null, tint = colors.textPrimary)
                        },
                    )
                }
            }
            if (!canChange) {
                Text("Connect to your PC to change quality. The setting is shared by both devices.",
                    Modifier.padding(start = 4.dp, top = 8.dp), style = WrenTheme.type.caption, color = colors.textSecondary)
            }
        }
        SettingsSection("Microphone") {
            val gain = preferences.micGainDb.takeIf { it.isFinite() }?.coerceIn(MicGainRange) ?: 0f
            ListRow(Icons.Rounded.Mic, "Boost", trailing = {
                Text(String.format(Locale.ROOT, "%+.1f dB", gain), style = WrenTheme.type.telemetry,
                    color = colors.textSecondary)
            })
            Slider(
                value = gain,
                onValueChange = onGainPreview,
                onValueChangeFinished = onGainCommit,
                valueRange = MicGainRange,
                modifier = Modifier.fillMaxWidth().padding(start = 16.dp, end = 16.dp, bottom = 8.dp),
                colors = SliderDefaults.colors(
                    thumbColor = colors.textPrimary,
                    activeTrackColor = colors.textPrimary,
                    inactiveTrackColor = colors.surfaceRaised,
                    activeTickColor = colors.onInverse,
                    inactiveTickColor = colors.textTertiary,
                ),
            )
            InsetDivider()
            SettingToggle(Icons.Rounded.GraphicEq, "Noise reduction", "Reduces background noise and echo.",
                preferences.noiseSuppression) { enabled -> onChange { it.copy(noiseSuppression = enabled) } }
        }
        SettingsSection("General") {
            SettingToggle(Icons.AutoMirrored.Rounded.VolumeUp, "Match PC volume", "Phone volume follows your PC.",
                preferences.syncVolume) { enabled -> onChange { it.copy(syncVolume = enabled) } }
            InsetDivider()
            SettingToggle(Icons.Rounded.RestartAlt, "Start automatically", "Turn on after the phone restarts.",
                preferences.autoStartOnBoot) { enabled -> onChange { it.copy(autoStartOnBoot = enabled) } }
            InsetDivider()
            ListRow(Icons.Rounded.BatteryAlert, "Background activity", trailing = {
                if (batteryExempt) StatusPill("Allowed", IconTone.Live)
                else TextAction("Allow", onBatteryOptimization)
            })
        }
        SettingsSection("About") {
            ListRow(Icons.Rounded.Info, "WrenAudio", "Open source · MIT or Apache-2.0", trailing = {
                if (appVersion.isNotBlank()) {
                    Text(appVersion, style = WrenTheme.type.telemetry, color = colors.textSecondary)
                }
            })
        }
    }
}

@Composable
private fun SettingsSection(label: String, content: @Composable ColumnScope.() -> Unit) {
    Column(verticalArrangement = Arrangement.Top) {
        SectionLabel(label)
        GroupCard(content = content)
    }
}

@Composable
private fun SettingToggle(
    icon: ImageVector,
    title: String,
    subtitle: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
) {
    ListRow(icon, title, subtitle,
        modifier = Modifier.toggleable(value = checked, role = Role.Switch, onValueChange = onCheckedChange),
        trailing = { QuietSwitch(checked, onCheckedChange = null) })
}
