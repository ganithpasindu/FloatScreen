package com.floatscreen.app.data.update

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

class UpdatedReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) {
            UpdatePrefs(context).markJustUpdated()
        }
    }
}
