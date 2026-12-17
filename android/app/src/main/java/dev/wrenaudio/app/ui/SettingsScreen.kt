package dev.wrenaudio.app.ui

import android.os.Build
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.selection.selectable
import androidx.compose.foundation.selection.selectableGroup
import androidx.compose.foundation.selection.toggleable
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material.icons.rounded.Info
import androidx.compose.material3.Icon
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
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
import dev.wrenaudio.app.ui.theme.WrenIcons
import dev.wrenaudio.app.ui.theme.WrenTheme
import java.util.Locale

private val MicGainRange = -12f..24f
private data class QualityMode(val codec: CodecPreset, val label: String, val description: String, val icon: ImageVector)

private val AudioQualityModes = listOf(
    QualityMode(CodecPreset.Opus5ms, "Fast", "Favors low delay. Best on strong, stable Wi-Fi.", WrenIcons.Speed),
    QualityMode(CodecPreset.Opus10ms, "Balanced", "Recommended. Clear sound that handles weaker Wi-Fi.", WrenIcons.Tune),
    QualityMode(CodecPreset.RawPcm5ms, "Lossless", "Uncompressed. Uses more bandwidth and adds delay.", WrenIcons.GraphicEq),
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
                    val isSelected = codec == selected
                    ListRow(
                        icon, label, description,
                        modifier = Modifier
                            .selectable(
                                selected = isSelected,
                                enabled = canChange,
                                role = Role.RadioButton,
                            ) { onAudioQualityChange(codec) }
                            .semantics {
                                stateDescription = if (isSelected) "Selected" else "Not selected"
                            },
                        tone = if (isSelected) IconTone.Live else IconTone.Neutral,
                        titleColor = if (canChange || isSelected) colors.textPrimary else colors.textSecondary,
                        trailing = {
                            if (isSelected) {
                                Icon(
                                    Icons.Rounded.Check,
                                    contentDescription = "Selected",
                                    tint = colors.live,
                                )
                            }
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
            val gainText = String.format(Locale.ROOT, "%+.1f dB", gain)
            ListRow(WrenIcons.Mic, "Boost", trailing = {
                Text(gainText, style = WrenTheme.type.telemetry, color = colors.textSecondary)
            })
            Slider(
                value = gain,
                onValueChange = onGainPreview,
                onValueChangeFinished = onGainCommit,
                valueRange = MicGainRange,
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(start = 16.dp, end = 16.dp, bottom = 8.dp)
                    .semantics {
                        contentDescription = "Microphone boost"
                        stateDescription = gainText
                    },
                colors = SliderDefaults.colors(
                    thumbColor = colors.textPrimary,
                    activeTrackColor = colors.textPrimary,
                    inactiveTrackColor = colors.surfaceRaised,
                    activeTickColor = colors.onInverse,
                    inactiveTickColor = colors.textTertiary,
                ),
            )
            InsetDivider()
            SettingToggle(WrenIcons.GraphicEq, "Noise reduction", "Reduces background noise and echo.",
                preferences.noiseSuppression) { enabled -> onChange { it.copy(noiseSuppression = enabled) } }
        }
        SettingsSection("General") {
            SettingToggle(WrenIcons.VolumeUp, "Match PC volume", "Phone volume follows your PC.",
                preferences.syncVolume) { enabled -> onChange { it.copy(syncVolume = enabled) } }
            InsetDivider()
            val (restartTitle, restartSubtitle) = if (Build.VERSION.SDK_INT >= 30) {
                "Resume after restart" to "Tap the notification to start standby."
            } else {
                "Start automatically" to "Turn on after the phone restarts."
            }
            SettingToggle(WrenIcons.RestartAlt, restartTitle, restartSubtitle,
                preferences.autoStartOnBoot) { enabled -> onChange { it.copy(autoStartOnBoot = enabled) } }
            InsetDivider()
            ListRow(WrenIcons.BatteryAlert, "Background activity", trailing = {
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
