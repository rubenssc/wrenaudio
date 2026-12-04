package dev.wrenaudio.app.ui

import android.Manifest
import android.content.ActivityNotFoundException
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings as AndroidSettings
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.animation.Crossfade
import androidx.compose.animation.core.tween
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Add
import androidx.compose.material.icons.rounded.Computer
import androidx.compose.material.icons.rounded.Home
import androidx.compose.material.icons.rounded.Mic
import androidx.compose.material.icons.rounded.MicOff
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.dismiss
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.repeatOnLifecycle
import dev.wrenaudio.app.service.ConnectionPhase
import dev.wrenaudio.app.service.StandbyService
import dev.wrenaudio.app.ui.glass.LiquidGlassNavBar
import dev.wrenaudio.app.ui.glass.LiquidGlassTab
import dev.wrenaudio.app.ui.glass.recordLiquidGlassBackdrop
import dev.wrenaudio.app.ui.glass.rememberLiquidGlassBackdropState
import dev.wrenaudio.app.ui.theme.WrenAudioTheme
import dev.wrenaudio.app.ui.theme.WrenTheme
import kotlinx.coroutines.flow.collect
import kotlinx.coroutines.launch

class MainActivity : ComponentActivity() {
    private val model by lazy {
        androidx.lifecycle.ViewModelProvider(this)[MainViewModel::class.java]
    }

    private val micPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        model.onMicPermissionResult(it, this)
    }
    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        model.refreshSystemHealth(this)
    }
    private val cameraPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        model.refreshSystemHealth(this)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val bars = SystemBarStyle.auto(android.graphics.Color.TRANSPARENT, android.graphics.Color.TRANSPARENT)
        enableEdgeToEdge(statusBarStyle = bars, navigationBarStyle = bars)
        setContent {
            WrenAudioTheme {
                val state by model.state.collectAsStateWithLifecycle()
                val snackbars = remember { SnackbarHostState() }
                LaunchedEffect(model, snackbars) {
                    lifecycle.repeatOnLifecycle(Lifecycle.State.RESUMED) {
                        model.events.collect { event ->
                            when (event) {
                                is UiEvent.Snackbar -> launch { snackbars.showSnackbar(event.message) }
                                UiEvent.RequestMicPermission -> micPermission.launch(Manifest.permission.RECORD_AUDIO)
                                UiEvent.RequestNotificationPermission -> if (Build.VERSION.SDK_INT >= 33) {
                                    notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
                                }
                                UiEvent.RequestCameraPermission -> cameraPermission.launch(Manifest.permission.CAMERA)
                                UiEvent.OpenBatteryOptimizationSettings -> if (!openBatterySettings()) {
                                    launch { snackbars.showSnackbar("Battery optimization settings are unavailable") }
                                }
                            }
                            Unit
                        }
                    }
                }
                MainScaffold(state, snackbars)
            }
        }
    }

    @Composable
    private fun MainScaffold(state: MainUiState, snackbars: SnackbarHostState) {
        BackHandler(enabled = state.pairing.visible, onBack = model::closePairing)
        val backdrop = rememberLiquidGlassBackdropState()
        val colors = WrenTheme.colors
        val tabState = rememberSaveableStateHolder()
        val active = state.standby.phase == ConnectionPhase.Active
        val privacyMuted = active && state.standby.privacyMuted
        val tabs = remember {
            listOf(
                LiquidGlassTab("Home", Icons.Rounded.Home),
                LiquidGlassTab("Computers", Icons.Rounded.Computer),
                LiquidGlassTab("Settings", Icons.Rounded.Settings),
            )
        }
        Box(Modifier.fillMaxSize().background(colors.background)) {
            val content = Modifier.fillMaxSize()
            if (state.pairing.visible) {
                PairingScreen(state.pairing, state.manualPairing, state.cameraGranted,
                    onInput = model::updatePairingInput, onTab = model::choosePairingTab, onClose = model::closePairing,
                    onCameraPermission = model::requestCameraPermission, onQr = model::pairWithQrUri,
                    onScanFailure = model::cameraUnavailable, onRetry = model::retryScanning,
                    onPair = { model.pairManually(state.manualPairing.host, state.manualPairing.port, state.manualPairing.pin) },
                    modifier = content.imePadding())
            } else {
                Box(content.recordLiquidGlassBackdrop(backdrop)) {
                    Crossfade(state.tab, animationSpec = tween(180), label = "Main tab") { tab ->
                        tabState.SaveableStateProvider(tab.name) {
                            when (tab) {
                                MainTab.Home -> HomeScreen(
                                    state = state,
                                    onStandby = { model.toggleStandby(this@MainActivity) },
                                    onPrivacy = { model.togglePrivacyMute(this@MainActivity) },
                                    onMuteSpeaker = { model.toggleSpeakerMute(this@MainActivity) },
                                    onMicPermission = model::requestMicPermission,
                                    onNotifications = model::requestNotifications,
                                    onBatteryOptimization = model::openBatteryOptimization,
                                    onPairPc = model::openPairing,
                                    modifier = content,
                                )
                                MainTab.Devices -> DevicesScreen(
                                    state.pairedPcs,
                                    state.deviceDialog,
                                    onPair = model::openPairing,
                                    onMoveUp = model::movePcPriorityUp,
                                    onDialog = model::setDeviceDialog,
                                    onSaveHost = { id, host ->
                                        model.setDeviceDialog(null)
                                        model.updateManualHost(id, host)
                                    },
                                    onUnpair = { id ->
                                        model.setDeviceDialog(null)
                                        model.removePairedPc(id)
                                    },
                                    modifier = content,
                                    activePcId = state.standby.pc?.id?.takeIf {
                                        active || state.standby.phase == ConnectionPhase.Standby
                                    },
                                )
                                MainTab.Settings -> SettingsScreen(
                                    state.preferences,
                                    state.batteryExempt,
                                    state.appVersion,
                                    activeCodec = state.standby.activeCodec,
                                    configuredCodec = state.standby.configuredCodec,
                                    onAudioQualityChange = model::setAudioQuality,
                                    onChange = model::updatePreferences,
                                    onGainPreview = model::previewMicGain,
                                    onGainCommit = model::commitMicGain,
                                    onBatteryOptimization = model::openBatteryOptimization,
                                    modifier = content,
                                )
                            }
                        }
                    }
                }
                LiquidGlassNavBar(
                    tabs = tabs,
                    selectedIndex = state.tab.ordinal,
                    onSelect = { model.selectTab(MainTab.entries[it]) },
                    backdropState = backdrop,
                    pageBackground = colors.background,
                    actionIcon = when {
                        !active -> Icons.Rounded.Add
                        privacyMuted -> Icons.Rounded.MicOff
                        else -> Icons.Rounded.Mic
                    },
                    actionContentDescription = when {
                        !active -> "Pair a computer"
                        privacyMuted -> "Unmute microphone"
                        else -> "Mute microphone"
                    },
                    onActionClick = {
                        if (active) model.togglePrivacyMute(this@MainActivity) else model.openPairing()
                    },
                    modifier = Modifier.align(Alignment.BottomCenter),
                    actionAccent = if (privacyMuted) colors.danger else null,
                    darkTheme = colors.isDark,
                )
            }
            SnackbarHost(
                hostState = snackbars,
                modifier = Modifier.align(Alignment.BottomCenter).navigationBarsPadding().imePadding()
                    .padding(start = 20.dp, end = 20.dp, bottom = if (state.pairing.visible) 12.dp else 86.dp),
            ) { data ->
                Surface(
                    modifier = Modifier.semantics { dismiss { data.dismiss(); true } },
                    shape = RoundedCornerShape(16.dp),
                    color = colors.textPrimary,
                    contentColor = colors.onInverse,
                ) {
                    Text(data.visuals.message, Modifier.padding(horizontal = 16.dp, vertical = 12.dp),
                        style = WrenTheme.type.body)
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
    }

    override fun onPostResume() {
        super.onPostResume()
        model.refreshSystemHealth(this)
        if (intent.action == StandbyService.ACTION_RESUME) {
            intent.action = null
            model.resumeStandby(this)
        }
    }

    private fun openBatterySettings(): Boolean {
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.REQUEST_IGNORE_BATTERY_OPTIMIZATIONS) ==
            PackageManager.PERMISSION_GRANTED &&
            launchSettings(Intent(AndroidSettings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS, Uri.fromParts("package", packageName, null)))) {
            return true
        }
        return launchSettings(Intent(AndroidSettings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) ||
            launchSettings(Intent(AndroidSettings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null)))
    }

    private fun launchSettings(intent: Intent): Boolean = try {
        startActivity(intent)
        true
    } catch (_: ActivityNotFoundException) {
        false
    } catch (_: SecurityException) {
        false
    }
}
