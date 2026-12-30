package com.floatscreen.app

import android.content.Context

data class SavedHost(
    val ip: String?,
    val port: Int
)

class HostPrefs(context: Context) {
    private val prefs = context.getSharedPreferences("floatscreen_host", Context.MODE_PRIVATE)

    fun load(): SavedHost {
        val ip = prefs.getString(KEY_IP, null)?.trim()?.takeIf { it.isNotEmpty() }
        val port = prefs.getInt(KEY_PORT, 5000).coerceIn(1, 65535)
        return SavedHost(ip = ip, port = port)
    }

    fun save(ip: String, port: Int) {
        prefs.edit()
            .putString(KEY_IP, ip.trim())
            .putInt(KEY_PORT, port.coerceIn(1, 65535))
            .apply()
    }

    fun isExternalControlEnabled(): Boolean {
        return prefs.getBoolean(KEY_EXTERNAL_CONTROL, true)
    }

    fun setExternalControlEnabled(enabled: Boolean) {
        prefs.edit().putBoolean(KEY_EXTERNAL_CONTROL, enabled).apply()
    }

    fun isDynamicThemeEnabled(): Boolean {
        return prefs.getBoolean(KEY_DYNAMIC_THEME, false)
    }

    fun setDynamicThemeEnabled(enabled: Boolean) {
        prefs.edit().putBoolean(KEY_DYNAMIC_THEME, enabled).apply()
    }

    fun isStreamStatsHudEnabled(): Boolean {
        return prefs.getBoolean(KEY_SHOW_STREAM_STATS_HUD, true)
    }

    fun setStreamStatsHudEnabled(enabled: Boolean) {
        prefs.edit().putBoolean(KEY_SHOW_STREAM_STATS_HUD, enabled).apply()
    }

    companion object {
        private const val KEY_IP = "host_ip"
        private const val KEY_PORT = "host_port"
        private const val KEY_EXTERNAL_CONTROL = "external_control_enabled"
        private const val KEY_DYNAMIC_THEME = "dynamic_theme_enabled"
        private const val KEY_SHOW_STREAM_STATS_HUD = "show_stream_stats_hud"
    }
}
