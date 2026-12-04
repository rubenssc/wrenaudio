package dev.wrenaudio.app.data

import android.content.Context

data class AppPreferences(
    val micGainDb: Float = 0f,
    val noiseSuppression: Boolean = true,
    val syncVolume: Boolean = true,
    val autoStartOnBoot: Boolean = false,
    val standbyEnabled: Boolean = false,
)

class PreferencesStore(context: Context) {
    private val prefs = context.getSharedPreferences("wrenaudio.settings", Context.MODE_PRIVATE)

    fun load(): AppPreferences = AppPreferences(
        micGainDb = prefs.getFloat("micGain", 0f),
        noiseSuppression = prefs.getBoolean("noiseSuppression", true),
        syncVolume = prefs.getBoolean("syncVolume", true),
        autoStartOnBoot = prefs.getBoolean("autoStartOnBoot", false),
        standbyEnabled = prefs.getBoolean("standbyEnabled", false),
    )

    fun save(value: AppPreferences) {
        prefs.edit()
            .putFloat("micGain", value.micGainDb)
            .putBoolean("noiseSuppression", value.noiseSuppression).putBoolean("syncVolume", value.syncVolume)
            .putBoolean("autoStartOnBoot", value.autoStartOnBoot).putBoolean("standbyEnabled", value.standbyEnabled)
            .apply()
    }

    fun setStandbyEnabled(enabled: Boolean) {
        prefs.edit().putBoolean("standbyEnabled", enabled).apply()
    }
}
