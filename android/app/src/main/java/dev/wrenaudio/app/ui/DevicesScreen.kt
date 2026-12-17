package dev.wrenaudio.app.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Edit
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.ui.components.GroupCard
import dev.wrenaudio.app.ui.components.IconTone
import dev.wrenaudio.app.ui.components.IconWell
import dev.wrenaudio.app.ui.components.InsetDivider
import dev.wrenaudio.app.ui.components.ListRow
import dev.wrenaudio.app.ui.components.PrimaryButton
import dev.wrenaudio.app.ui.components.QuietField
import dev.wrenaudio.app.ui.components.RoundIconAction
import dev.wrenaudio.app.ui.components.ScreenColumn
import dev.wrenaudio.app.ui.components.StatusPill
import dev.wrenaudio.app.ui.components.TextAction
import dev.wrenaudio.app.ui.theme.WrenIcons
import dev.wrenaudio.app.ui.theme.WrenTheme

sealed interface DeviceDialog {
    data class Edit(val id: String, val host: String) : DeviceDialog
    data class Unpair(val id: String) : DeviceDialog
}

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun DevicesScreen(
    pcs: List<PairedPc>,
    dialog: DeviceDialog?,
    onPair: () -> Unit,
    onMoveUp: (String) -> Unit,
    onDialog: (DeviceDialog?) -> Unit,
    onSaveHost: (String, String) -> Unit,
    onUnpair: (String) -> Unit,
    modifier: Modifier = Modifier,
    activePcId: String? = null,
) {
    val colors = WrenTheme.colors
    var menuPcId by rememberSaveable { mutableStateOf<String?>(null) }
    ScreenColumn(
        "Computers",
        modifier,
        trailing = if (pcs.isNotEmpty()) {
            { RoundIconAction(Icons.Rounded.Add, "Pair a computer", onPair) }
        } else null,
    ) {
        if (pcs.isEmpty()) {
            Column(
                Modifier.fillMaxWidth().padding(top = 28.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                IconWell(WrenIcons.Computer, size = 88.dp)
                Text("No computers yet", style = WrenTheme.type.title, color = colors.textPrimary,
                    textAlign = TextAlign.Center)
                Text("Open WrenAudio on your Windows PC and scan the code it shows.",
                    style = WrenTheme.type.body, color = colors.textSecondary, textAlign = TextAlign.Center)
            }
            PrimaryButton("Pair a computer", onPair, Modifier.fillMaxWidth())
        } else {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                GroupCard {
                    pcs.forEachIndexed { index, pc ->
                        if (index > 0) InsetDivider()
                        val connected = pc.id == activePcId
                        val host = pc.manualHost ?: pc.lastIp
                        val address = if (':' in host && !host.startsWith("[")) "[$host]:${pc.port}" else "$host:${pc.port}"
                        ListRow(
                            WrenIcons.Computer, pc.name, address,
                            tone = if (connected) IconTone.Live else IconTone.Neutral,
                            supporting = if (connected) {
                                { StatusPill("Connected", IconTone.Live) }
                            } else null,
                            trailing = {
                                RoundIconAction(WrenIcons.MoreHoriz, "Options for ${pc.name}",
                                    onClick = { menuPcId = pc.id })
                            },
                            onClick = { menuPcId = pc.id },
                        )
                    }
                }
                Text("WrenAudio connects to the first available computer in this list.",
                    Modifier.padding(start = 4.dp), style = WrenTheme.type.caption, color = colors.textSecondary)
            }
        }
    }

    val targetIndex = pcs.indexOfFirst { it.id == menuPcId }
    if (targetIndex >= 0) {
        val target = pcs[targetIndex]
        ModalBottomSheet(
            onDismissRequest = { menuPcId = null },
            containerColor = colors.surface,
            contentColor = colors.textPrimary,
            shape = RoundedCornerShape(topStart = 24.dp, topEnd = 24.dp),
            tonalElevation = 0.dp,
        ) {
            if (targetIndex > 0) {
                ListRow(WrenIcons.ArrowUpward, "Move up", "Tried first when several PCs are available",
                    onClick = {
                        menuPcId = null
                        onMoveUp(target.id)
                    })
                InsetDivider()
            }
            ListRow(Icons.Rounded.Edit, "Set address manually", onClick = {
                menuPcId = null
                onDialog(DeviceDialog.Edit(target.id, target.manualHost.orEmpty()))
            })
            InsetDivider()
            ListRow(WrenIcons.DeleteOutline, "Forget this computer", tone = IconTone.Danger,
                titleColor = colors.danger, onClick = {
                    menuPcId = null
                    onDialog(DeviceDialog.Unpair(target.id))
                })
        }
    }

    when (dialog) {
        is DeviceDialog.Edit -> {
            var host by rememberSaveable(dialog.id, dialog.host) { mutableStateOf(dialog.host) }
            val validated = validateManualHost(host, allowBlank = true)
            val valid = validated != null
            AlertDialog(
                onDismissRequest = { onDialog(null) },
                shape = RoundedCornerShape(24.dp),
                containerColor = colors.surface,
                tonalElevation = 0.dp,
                title = { Text("Set address manually", style = WrenTheme.type.title) },
                text = {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        QuietField(
                            host,
                            { host = it.take(253) },
                            "PC address",
                            KeyboardOptions(keyboardType = KeyboardType.Uri),
                            placeholder = "192.168.1.20",
                        )
                        if (!valid) {
                            Text(
                                "Enter a valid IP address or hostname.",
                                style = WrenTheme.type.caption,
                                color = colors.danger,
                            )
                        } else {
                            Text(
                                "Leave blank to use the discovered address.",
                                style = WrenTheme.type.caption,
                                color = colors.textSecondary,
                            )
                        }
                    }
                },
                confirmButton = { TextAction("Save", { onSaveHost(dialog.id, host.trim()) }, enabled = valid) },
                dismissButton = { TextAction("Cancel", { onDialog(null) }) },
            )
        }
        is DeviceDialog.Unpair -> {
            val name = pcs.firstOrNull { it.id == dialog.id }?.name ?: "this computer"
            AlertDialog(
                onDismissRequest = { onDialog(null) },
                shape = RoundedCornerShape(24.dp),
                containerColor = colors.surface,
                tonalElevation = 0.dp,
                title = { Text("Forget this computer", style = WrenTheme.type.title) },
                text = {
                    Text("To reconnect to $name, you'll need to pair it again.", style = WrenTheme.type.body,
                        color = colors.textSecondary)
                },
                confirmButton = { TextAction("Forget", { onUnpair(dialog.id) }, color = colors.danger) },
                dismissButton = { TextAction("Cancel", { onDialog(null) }) },
            )
        }
        null -> Unit
    }
}
