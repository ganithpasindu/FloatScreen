package com.floatscreen.app.data.update

import android.content.Context

class UpdatePrefs(context: Context) {
    private val prefs = context.getSharedPreferences("floatscreen_update_prefs", Context.MODE_PRIVATE)

    private fun normalizeVersion(raw: String): String {
        return raw.trim()
            .removePrefix("v")
            .removePrefix("V")
            .trim()
    }

    fun savePendingChangelog(versionName: String, changelog: String) {
        prefs.edit()
            .putString("pending_version", normalizeVersion(versionName))
            .putString("pending_changelog", changelog)
            .commit()
    }

    fun markJustUpdated() {
        prefs.edit()
            .putBoolean("show_whats_new", true)
            .commit()
    }

    fun consumeWhatsNew(currentVersion: String): Pair<String, String>? {
        val cleanCurrent = normalizeVersion(currentVersion)
        val lastSeen = prefs.getString("last_seen_version", null)
        val pendingVersion = prefs.getString("pending_version", null)
        val pendingNotes = prefs.getString("pending_changelog", "") ?: ""
        val flagSet = prefs.getBoolean("show_whats_new", false)

        // First ever install: record baseline version without popping What's New
        if (lastSeen == null) {
            prefs.edit().putString("last_seen_version", cleanCurrent).commit()
            return null
        }

        val versionChanged = cleanCurrent != lastSeen
        val shouldShow = flagSet || (versionChanged && pendingVersion != null)

        if (!shouldShow) {
            if (versionChanged) {
                prefs.edit().putString("last_seen_version", cleanCurrent).commit()
            }
            return null
        }

        val displayVersion = pendingVersion ?: cleanCurrent
        val notes = pendingNotes.trim().ifBlank { "Bug fixes and improvements." }

        prefs.edit()
            .putBoolean("show_whats_new", false)
            .putString("last_seen_version", cleanCurrent)
            .remove("pending_version")
            .remove("pending_changelog")
            .commit()

        return displayVersion to notes
    }
}
