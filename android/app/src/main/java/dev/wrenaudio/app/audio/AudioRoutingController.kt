package dev.wrenaudio.app.audio

import android.content.Context
import android.media.AudioDeviceCallback
import android.media.AudioDeviceInfo
import android.media.AudioManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import dev.wrenaudio.app.service.AudioProfile

@Suppress("DEPRECATION")
class AudioRoutingController(context: Context, private val onRouteChanged: () -> Unit) : AutoCloseable {
    private val audio = context.getSystemService(AudioManager::class.java)
    private var profile = AudioProfile.Idle
    private var ownsCommunicationMode = false
    private val callback = object : AudioDeviceCallback() {
        override fun onAudioDevicesAdded(addedDevices: Array<out AudioDeviceInfo>) = routesChanged()
        override fun onAudioDevicesRemoved(removedDevices: Array<out AudioDeviceInfo>) = routesChanged()
    }

    init {
        audio.registerAudioDeviceCallback(callback, Handler(Looper.getMainLooper()))
    }

    @Synchronized
    fun applyProfile(next: AudioProfile) {
        if (profile == next) return
        val previous = profile
        profile = next
        if (next == AudioProfile.FullDuplexAec) {
            if (audio.mode == AudioManager.MODE_NORMAL) {
                audio.mode = AudioManager.MODE_IN_COMMUNICATION
                ownsCommunicationMode = true
            }
            if (ownsCommunicationMode) selectCommunicationDevice()
        } else {
            resetCommunicationRoute()
        }
        Log.i("WrenAudio", "Audio profile $previous -> $next (mode=${audio.mode})")
    }

    @Synchronized
    fun activeRoute(): String {
        val devices = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
        val device = if (profile == AudioProfile.FullDuplexAec && Build.VERSION.SDK_INT >= 31) {
            audio.communicationDevice
        } else if (profile == AudioProfile.FullDuplexAec && audio.isSpeakerphoneOn) {
            devices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
        } else {
            devices.firstOrNull { it.isWired() } ?: devices.firstOrNull { it.isBluetooth() }
        }
        return when {
            device?.isWired() == true -> "Wired Headset"
            device?.isBluetooth() == true -> "Bluetooth"
            device?.type == AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> "Earpiece"
            device == null && profile == AudioProfile.FullDuplexAec && Build.VERSION.SDK_INT < 31 &&
                !audio.isSpeakerphoneOn -> "Earpiece"
            else -> "Speaker"
        }
    }

    private fun routesChanged() {
        synchronized(this) {
            if (profile == AudioProfile.FullDuplexAec && ownsCommunicationMode) selectCommunicationDevice()
        }
        onRouteChanged()
    }

    private fun selectCommunicationDevice() {
        if (Build.VERSION.SDK_INT >= 31) {
            val devices = audio.availableCommunicationDevices.groupBy {
                when {
                    it.isWired() -> 0
                    it.isBluetooth() && it.type != AudioDeviceInfo.TYPE_BLUETOOTH_A2DP -> 1
                    it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> 2
                    it.type == AudioDeviceInfo.TYPE_BUILTIN_EARPIECE -> 3
                    else -> 4
                }
            }
            for (priority in 0..3) {
                for (dev in devices[priority].orEmpty()) {
                    if (runCatching { audio.setCommunicationDevice(dev) }.getOrDefault(false)) return
                }
            }
        } else {
            val devices = audio.getDevices(AudioManager.GET_DEVICES_OUTPUTS)
            val sco = devices.any { it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO } &&
                devices.none { it.isWired() }
            if (sco) audio.startBluetoothSco() else if (audio.isBluetoothScoOn) audio.stopBluetoothSco()
            audio.isBluetoothScoOn = sco
            audio.isSpeakerphoneOn = !sco && devices.none { it.isWired() }
        }
    }

    private fun resetCommunicationRoute() {
        if (!ownsCommunicationMode) return
        ownsCommunicationMode = false
        if (Build.VERSION.SDK_INT >= 31) audio.clearCommunicationDevice()
        else {
            if (audio.isBluetoothScoOn) audio.stopBluetoothSco()
            audio.isBluetoothScoOn = false
            audio.isSpeakerphoneOn = false
        }
        audio.mode = AudioManager.MODE_NORMAL
    }

    override fun close() {
        audio.unregisterAudioDeviceCallback(callback)
        applyProfile(AudioProfile.Idle)
    }

    private fun AudioDeviceInfo.isWired(): Boolean = type in wiredTypes
    private fun AudioDeviceInfo.isBluetooth(): Boolean = type in bluetoothTypes

    private companion object {
        val wiredTypes = setOf(AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE)
        val bluetoothTypes = buildSet {
            add(AudioDeviceInfo.TYPE_BLUETOOTH_SCO)
            add(AudioDeviceInfo.TYPE_BLUETOOTH_A2DP)
            add(AudioDeviceInfo.TYPE_HEARING_AID)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                add(AudioDeviceInfo.TYPE_BLE_HEADSET)
                add(AudioDeviceInfo.TYPE_BLE_SPEAKER)
            }
        }
    }
}
