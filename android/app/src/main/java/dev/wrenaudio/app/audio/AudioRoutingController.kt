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
            audio.mode = AudioManager.MODE_IN_COMMUNICATION
            selectCommunicationDevice()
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
            if (profile == AudioProfile.FullDuplexAec) selectCommunicationDevice()
        }
        onRouteChanged()
    }

    private fun selectCommunicationDevice() {
        if (Build.VERSION.SDK_INT >= 31) {
            val devices = audio.availableCommunicationDevices
            val selected = devices.firstOrNull { it.isWired() }
                ?: devices.firstOrNull { it.isBluetooth() }
                ?: devices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
                ?: devices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_EARPIECE }
            if (selected != null) audio.setCommunicationDevice(selected)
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
        if (audio.mode == AudioManager.MODE_IN_COMMUNICATION) {
            if (Build.VERSION.SDK_INT >= 31) audio.clearCommunicationDevice()
            else {
                if (audio.isBluetoothScoOn) audio.stopBluetoothSco()
                audio.isBluetoothScoOn = false
                audio.isSpeakerphoneOn = false
            }
            audio.mode = AudioManager.MODE_NORMAL
        }
    }

    override fun close() {
        audio.unregisterAudioDeviceCallback(callback)
        applyProfile(AudioProfile.Idle)
    }

    private fun AudioDeviceInfo.isWired(): Boolean = type in wiredTypes
    private fun AudioDeviceInfo.isBluetooth(): Boolean = type in bluetoothTypes

    private companion object {
        val wiredTypes = setOf(AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET)
        val bluetoothTypes = setOf(AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLUETOOTH_A2DP,
            AudioDeviceInfo.TYPE_BLE_HEADSET, AudioDeviceInfo.TYPE_BLE_SPEAKER, AudioDeviceInfo.TYPE_HEARING_AID)
    }
}
