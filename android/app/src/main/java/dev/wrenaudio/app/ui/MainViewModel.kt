package dev.wrenaudio.app.ui

import android.Manifest
import android.app.Application
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.PowerManager
import androidx.compose.runtime.Immutable
import androidx.core.content.ContextCompat
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import dev.wrenaudio.app.data.AppPreferences
import dev.wrenaudio.app.data.PairedPc
import dev.wrenaudio.app.data.PairedPcStore
import dev.wrenaudio.app.data.PreferencesStore
import dev.wrenaudio.app.protocol.CodecPreset
import dev.wrenaudio.app.service.ConnectionPhase
import dev.wrenaudio.app.service.HandshakeRejectedException
import dev.wrenaudio.app.service.PairingClient
import dev.wrenaudio.app.service.PairingOutcome
import dev.wrenaudio.app.service.StandbyService
import dev.wrenaudio.app.service.StandbySnapshot
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharingStarted
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.combine
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.flow.stateIn
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

enum class MainTab { Home, Devices, Settings }
enum class PairingTab { Scan, Manual }

@Immutable
data class PairingUiState(
    val visible: Boolean = false,
    val tab: PairingTab = PairingTab.Scan,
    val connecting: Boolean = false,
    val verificationCode: String? = null,
    val awaitingPhoneConfirmation: Boolean = false,
    val error: String? = null,
) {
    val scanning: Boolean
        get() = visible && tab == PairingTab.Scan && !connecting && !awaitingPhoneConfirmation && error == null
}

@Immutable
data class MainUiState(
    val standby: StandbySnapshot = StandbySnapshot(),
    val pairedPcs: List<PairedPc> = emptyList(),
    val preferences: AppPreferences = AppPreferences(),
    val micGranted: Boolean = false,
    val notificationsGranted: Boolean = true,
    val cameraGranted: Boolean = false,
    val batteryExempt: Boolean = false,
    val pairing: PairingUiState = PairingUiState(),
    val manualPairing: ManualPairingInput = ManualPairingInput(),
    val deviceDialog: DeviceDialog? = null,
    val tab: MainTab = MainTab.Home,
    val appVersion: String = "",
)

sealed interface UiEvent {
    data class Snackbar(val message: String) : UiEvent
    data object RequestMicPermission : UiEvent
    data object RequestNotificationPermission : UiEvent
    data object RequestCameraPermission : UiEvent
    data object OpenBatteryOptimizationSettings : UiEvent
}

class MainViewModel(application: Application) : AndroidViewModel(application) {
    private val pcs = PairedPcStore(application)
    private val preferences = PreferencesStore(application)
    private val pairing = PairingClient(application, pcs)
    private val storeDispatcher = Dispatchers.IO.limitedParallelism(1)
    private val eventsChannel = Channel<UiEvent>(Channel.BUFFERED)
    val events = eventsChannel.receiveAsFlow()
    private val local = MutableStateFlow(MainUiState(preferences = preferences.load(),
        appVersion = application.packageManager.getPackageInfo(application.packageName, 0).versionName.orEmpty()))
    val state: StateFlow<MainUiState> = combine(local, StandbyService.snapshot) { ui, service ->
        ui.copy(standby = service)
    }.stateIn(viewModelScope, SharingStarted.WhileSubscribed(5_000), local.value)
    private var startAfterPermission = false
    private var pairingAttemptId = 0L
    private var pairingJob: Job? = null
    private var manualSaveJob: Job? = null
    private var pendingManualPc: PairedPc? = null

    init {
        refreshSystemHealth(application)
        viewModelScope.launch {
            try {
                val saved = withContext(storeDispatcher) { pcs.list() }
                local.update { it.copy(pairedPcs = saved) }
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                eventsChannel.trySend(UiEvent.Snackbar("Could not load paired PCs"))
            }
        }
    }

    fun selectTab(tab: MainTab) = local.update { it.copy(tab = tab) }

    fun refreshSystemHealth(context: Context) {
        fun granted(permission: String) = ContextCompat.checkSelfPermission(context, permission) ==
            PackageManager.PERMISSION_GRANTED
        val power = context.getSystemService(PowerManager::class.java)
        local.update {
            it.copy(micGranted = granted(Manifest.permission.RECORD_AUDIO),
                notificationsGranted = Build.VERSION.SDK_INT < 33 || granted(Manifest.permission.POST_NOTIFICATIONS),
                cameraGranted = granted(Manifest.permission.CAMERA),
                batteryExempt = power.isIgnoringBatteryOptimizations(context.packageName))
        }
    }

    fun requestMicPermission() { eventsChannel.trySend(UiEvent.RequestMicPermission) }
    fun requestNotifications() { eventsChannel.trySend(UiEvent.RequestNotificationPermission) }
    fun requestCameraPermission() { eventsChannel.trySend(UiEvent.RequestCameraPermission) }
    fun openBatteryOptimization() { eventsChannel.trySend(UiEvent.OpenBatteryOptimizationSettings) }

    fun toggleStandby(context: Context) {
        if (StandbyService.snapshot.value.phase == ConnectionPhase.Stopped) resumeStandby(context)
        else sendAction(context, StandbyService.ACTION_STOP_STANDBY)
    }

    fun resumeStandby(context: Context) {
        refreshSystemHealth(context)
        if (!local.value.micGranted) {
            startAfterPermission = true
            requestMicPermission()
            return
        }
        try {
            ContextCompat.startForegroundService(context, Intent(context, StandbyService::class.java))
        } catch (_: RuntimeException) {
            eventsChannel.trySend(UiEvent.Snackbar("Could not start standby"))
        }
    }

    fun onMicPermissionResult(granted: Boolean, context: Context) {
        val shouldStart = startAfterPermission
        startAfterPermission = false
        refreshSystemHealth(context)
        if (granted && shouldStart) resumeStandby(context)
    }

    fun togglePrivacyMute(context: Context) = sendAction(context, StandbyService.ACTION_TOGGLE_PRIVACY_MUTE)
    fun toggleSpeakerMute(context: Context) = sendAction(context, StandbyService.ACTION_TOGGLE_SPEAKER_MUTE)

    fun setAudioQuality(codec: CodecPreset) = sendAction(
        getApplication(), StandbyService.ACTION_SET_AUDIO_QUALITY, codec = codec,
    )

    private fun sendAction(
        context: Context, action: String, pairedListChanged: Boolean = false, codec: CodecPreset? = null,
    ) {
        if (StandbyService.snapshot.value.phase == ConnectionPhase.Stopped) return
        try {
            val intent = Intent(context, StandbyService::class.java).setAction(action)
                .putExtra(StandbyService.EXTRA_PAIRED_LIST_CHANGED, pairedListChanged)
            if (codec != null) intent.putExtra(StandbyService.EXTRA_AUDIO_QUALITY, codec.name)
            context.startService(intent)
        } catch (_: RuntimeException) {
            eventsChannel.trySend(UiEvent.Snackbar("Standby is not available"))
        }
    }

    fun openPairing() {
        pairingAttemptId++
        pairingJob?.cancel()
        pairingJob = null
        manualSaveJob?.cancel()
        manualSaveJob = null
        pendingManualPc = null
        local.update {
            it.copy(pairing = PairingUiState(visible = true), manualPairing = ManualPairingInput())
        }
    }

    fun closePairing() {
        pairingAttemptId++
        pairingJob?.cancel()
        pairingJob = null
        manualSaveJob?.cancel()
        manualSaveJob = null
        pendingManualPc = null
        local.update {
            it.copy(pairing = PairingUiState(), manualPairing = ManualPairingInput())
        }
    }

    fun choosePairingTab(tab: PairingTab) = local.update {
        if (it.pairing.connecting || it.pairing.awaitingPhoneConfirmation) it
        else it.copy(pairing = it.pairing.copy(tab = tab, error = null))
    }
    fun retryScanning() = choosePairingTab(PairingTab.Scan)
    fun cameraUnavailable() = pairingError("The camera is unavailable. Try again or use manual pairing.")
    fun updatePairingInput(input: ManualPairingInput) = local.update { it.copy(manualPairing = input) }
    fun setDeviceDialog(dialog: DeviceDialog?) = local.update { it.copy(deviceDialog = dialog) }

    fun pairWithQrUri(uri: String) {
        if (!local.value.pairing.scanning) return
        pair { onCode -> pairing.pair(uri, Build.MODEL, onVerificationCode = onCode) }
    }

    fun pairManually(ip: String, port: String, pin: String) {
        val host = ip.trim().removeSurrounding("[", "]")
        val number = port.toIntOrNull()
        if (host.isEmpty() || host.length > 253 || host.any { it.isWhitespace() || it in "/?#@" } ||
            number == null || number !in 1..65535 || pin.length != 6 || pin.any { it !in '0'..'9' }) {
            pairingError("Enter a host, a valid port, and a six-digit PIN.")
            return
        }
        pair { onCode ->
            pairing.pair(host, number, pin, host, Build.MODEL, manualHost = host, onVerificationCode = onCode)
        }
    }

    fun confirmManualPairing() {
        if (manualSaveJob?.isActive == true) return
        val pc = pendingManualPc ?: return
        val attemptId = pairingAttemptId
        pendingManualPc = null
        manualSaveJob = viewModelScope.launch {
            try {
                val saved = withContext(storeDispatcher) {
                    pcs.upsert(pc)
                    pcs.list()
                }
                if (pairingAttemptId != attemptId) return@launch
                local.update {
                    it.copy(pairedPcs = saved, pairing = PairingUiState(), manualPairing = ManualPairingInput(), tab = MainTab.Devices)
                }
                sendAction(getApplication(), StandbyService.ACTION_RELOAD_CONFIG, true)
                eventsChannel.trySend(UiEvent.Snackbar("Paired with ${pc.name}"))
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                if (pairingAttemptId == attemptId) {
                    pairingError("Could not save the paired PC.")
                }
            } finally {
                if (pairingAttemptId == attemptId) {
                    manualSaveJob = null
                }
            }
        }
    }

    private fun pair(block: suspend ((String) -> Unit) -> PairingOutcome) {
        if (!local.value.pairing.visible || local.value.pairing.connecting || local.value.pairing.awaitingPhoneConfirmation) return
        val attemptId = ++pairingAttemptId
        pendingManualPc = null
        local.update {
            it.copy(pairing = it.pairing.copy(connecting = true, verificationCode = null, awaitingPhoneConfirmation = false, error = null))
        }
        pairingJob = viewModelScope.launch {
            try {
                val outcome = block { code ->
                    local.update { state ->
                        if (pairingAttemptId == attemptId && state.pairing.visible && state.pairing.connecting) {
                            state.copy(pairing = state.pairing.copy(verificationCode = code))
                        } else state
                    }
                }
                if (pairingAttemptId != attemptId) return@launch
                if (outcome.persisted) {
                    val saved = withContext(storeDispatcher) { pcs.list() }
                    if (pairingAttemptId != attemptId) return@launch
                    local.update {
                        it.copy(pairedPcs = saved, pairing = PairingUiState(), manualPairing = ManualPairingInput(), tab = MainTab.Devices)
                    }
                    sendAction(getApplication(), StandbyService.ACTION_RELOAD_CONFIG, true)
                    eventsChannel.trySend(UiEvent.Snackbar("Paired with ${outcome.pc.name}"))
                } else {
                    pendingManualPc = outcome.pc
                    local.update {
                        it.copy(
                            pairing = it.pairing.copy(
                                connecting = false,
                                verificationCode = outcome.verificationCode,
                                awaitingPhoneConfirmation = true,
                                error = null,
                            )
                        )
                    }
                }
            } catch (e: CancellationException) {
                throw e
            } catch (e: HandshakeRejectedException) {
                if (pairingAttemptId == attemptId) {
                    pairingError(e.message ?: "Pairing was rejected by the PC.")
                }
            } catch (_: Exception) {
                if (pairingAttemptId == attemptId) {
                    pairingError("Pairing failed. Check the address and PIN, or scan a fresh QR code.")
                }
            } finally {
                if (pairingAttemptId == attemptId) {
                    pairingJob = null
                }
            }
        }
    }

    private fun pairingError(error: String) {
        pendingManualPc = null
        local.update {
            it.copy(
                pairing = it.pairing.copy(
                    connecting = false,
                    verificationCode = null,
                    awaitingPhoneConfirmation = false,
                    error = error,
                )
            )
        }
    }

    fun removePairedPc(id: String) = editPcs { pcs.remove(id) }

    fun movePcPriorityUp(id: String) = editPcs {
        val ordered = pcs.list()
        val index = ordered.indexOfFirst { it.id == id }
        if (index > 0) {
            val reordered = ordered.toMutableList()
            val pc = reordered.removeAt(index)
            reordered.add(index - 1, pc)
            pcs.reorder(reordered.map { it.id })
        }
    }

    fun updateManualHost(id: String, host: String) = editPcs {
        val clean = host.trim().removeSurrounding("[", "]")
        require(clean.length <= 253 && clean.none { it.isWhitespace() || it in "/?#@" })
        pcs.list().firstOrNull { it.id == id }?.let {
            pcs.upsert(it.copy(manualHost = clean.ifEmpty { null }))
        }
    }

    private fun editPcs(block: () -> Unit) {
        viewModelScope.launch {
            try {
                val items = withContext(storeDispatcher) {
                    block()
                    pcs.list()
                }
                local.update { it.copy(pairedPcs = items) }
                sendAction(getApplication(), StandbyService.ACTION_RELOAD_CONFIG, true)
            } catch (e: CancellationException) {
                throw e
            } catch (_: Exception) {
                eventsChannel.trySend(UiEvent.Snackbar("Could not update paired PCs"))
            }
        }
    }

    fun updatePreferences(update: (AppPreferences) -> AppPreferences) {
        val current = local.value.preferences.copy(
            standbyEnabled = StandbyService.snapshot.value.phase != ConnectionPhase.Stopped
        )
        val next = update(current)
        preferences.save(next)
        local.update { it.copy(preferences = next) }
        sendAction(getApplication(), StandbyService.ACTION_RELOAD_CONFIG)
    }

    fun previewMicGain(gain: Float) = local.update { it.copy(preferences = it.preferences.copy(micGainDb = gain)) }
    fun commitMicGain() = updatePreferences { it }
}
