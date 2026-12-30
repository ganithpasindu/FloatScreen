package com.floatscreen.app.data.update

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInstaller
import android.os.Build
import android.util.Log

class InstallResultReceiver : BroadcastReceiver() {

    override fun onReceive(context: Context, intent: Intent) {
        val status = intent.getIntExtra(
            PackageInstaller.EXTRA_STATUS,
            PackageInstaller.STATUS_FAILURE
        )
        val message = intent.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE).orEmpty()

        when (status) {
            PackageInstaller.STATUS_PENDING_USER_ACTION -> {
                val confirmIntent = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                    intent.getParcelableExtra(Intent.EXTRA_INTENT, Intent::class.java)
                } else {
                    @Suppress("DEPRECATION")
                    intent.getParcelableExtra(Intent.EXTRA_INTENT)
                }
                if (confirmIntent != null) {
                    confirmIntent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                    runCatching { context.startActivity(confirmIntent) }
                        .onFailure {
                            Log.e(TAG, "Failed to launch install confirmation", it)
                            sendResultEvent(
                                context,
                                success = false,
                                message = "Tap Install from notifications or allow prompts."
                            )
                        }
                }
            }

            PackageInstaller.STATUS_SUCCESS -> {
                Log.i(TAG, "Package install succeeded")
                UpdatePrefs(context).markJustUpdated()
                sendResultEvent(context, success = true, message = "")
            }

            else -> {
                Log.e(TAG, "Package install failed: status=$status, message=$message")
                val friendly = message.ifBlank { "Install failed (code $status)" }
                sendResultEvent(context, success = false, message = friendly)
            }
        }
    }

    private fun sendResultEvent(context: Context, success: Boolean, message: String) {
        val eventIntent = Intent(ACTION_INSTALL_RESULT)
            .setPackage(context.packageName)
            .putExtra(EXTRA_SUCCESS, success)
            .putExtra(EXTRA_MESSAGE, message)
        context.sendBroadcast(eventIntent)
    }

    companion object {
        private const val TAG = "InstallResultReceiver"
        const val ACTION_INSTALL_RESULT = "com.floatscreen.app.action.INSTALL_RESULT"
        const val EXTRA_SUCCESS = "extra_success"
        const val EXTRA_MESSAGE = "extra_message"
    }
}
