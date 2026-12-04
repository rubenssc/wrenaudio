package dev.wrenaudio.app.service

import android.Manifest
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import androidx.core.content.ContextCompat
import dev.wrenaudio.app.data.PreferencesStore

class BootReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != Intent.ACTION_BOOT_COMPLETED || !PreferencesStore(context).load().autoStartOnBoot) return
        if (Build.VERSION.SDK_INT >= 34 || ContextCompat.checkSelfPermission(context, Manifest.permission.RECORD_AUDIO)
            != PackageManager.PERMISSION_GRANTED) {
            StandbyService.postResumeNotification(context)
        } else {
            try {
                ContextCompat.startForegroundService(context, Intent(context, StandbyService::class.java))
            } catch (_: IllegalStateException) {
                StandbyService.postResumeNotification(context)
            } catch (_: SecurityException) {
                StandbyService.postResumeNotification(context)
            }
        }
    }
}
