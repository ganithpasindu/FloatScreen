package com.floatscreen.app.wake

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import com.floatscreen.app.HostPrefs

class WakeReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent?) {
        if (intent?.action != WakeContract.ACTION_WAKE_CONTROL) return

        val appCtx = context.applicationContext
        val prefs = HostPrefs(appCtx)
        if (!prefs.isExternalControlEnabled()) return

        val serviceIntent = Intent(appCtx, FloatScreenControlService::class.java)
        runCatching { appCtx.startService(serviceIntent) }
    }
}
