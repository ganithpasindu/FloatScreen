package com.floatscreen.app.data.update

import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.content.pm.PackageInfo
import android.content.pm.PackageInstaller
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import androidx.core.content.pm.PackageInfoCompat
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.net.ConnectException
import java.net.HttpURLConnection
import java.net.NoRouteToHostException
import java.net.SocketException
import java.net.URL
import java.net.UnknownHostException

object Updater {
    private const val GITHUB_OWNER = "ganithpasindu"
    private const val GITHUB_REPO = "FloatScreen"

    private val floatScreenApkRegex = Regex(
        pattern = "^floatscreen-.*\\.apk$",
        options = setOf(RegexOption.IGNORE_CASE)
    )

    private val sectionHeaderRegex = Regex("""^\s{0,3}#{1,6}\s*(.+?)\s*$""")
    private val bracketHeaderRegex = Regex("""^\s*\[([^\]]+)\]\s*$""")
    private val mobileKeywords = listOf("mobile", "android", "phone", "app")
    private val excludedSectionKeywords = listOf(
        "pc", "desktop", "windows", "linux", "macos", "driver", "nvenc", "host", "server"
    )

    private fun normalizeVersion(raw: String): String {
        return raw.trim()
            .removePrefix("v")
            .removePrefix("V")
            .trim()
    }

    private fun friendlyNetworkError(throwable: Throwable, fallback: String): String {
        var cur: Throwable? = throwable
        while (cur != null) {
            when (cur) {
                is UnknownHostException,
                is NoRouteToHostException,
                is ConnectException,
                is SocketException -> return "No internet connection"
            }
            cur = cur.cause
        }
        return throwable.message?.takeIf { it.isNotBlank() } ?: fallback
    }

    fun extractMobileNotes(rawBody: String): String {
        if (rawBody.isBlank()) return "• Bug fixes and improvements."

        val lines = rawBody.replace("\r\n", "\n").lines()
        var currentSection: String? = null
        val mobileItems = mutableListOf<String>()
        val fallbackItems = mutableListOf<String>()
        var sawAnySection = false

        for (rawLine in lines) {
            val trimmed = rawLine.trim()
            if (trimmed.isEmpty()) continue

            val headerName = sectionHeaderRegex.matchEntire(trimmed)?.groupValues?.get(1)
                ?: bracketHeaderRegex.matchEntire(trimmed)?.groupValues?.get(1)

            if (headerName != null) {
                sawAnySection = true
                val normalized = headerName.lowercase()
                currentSection = when {
                    excludedSectionKeywords.any { normalized.contains(it) } -> "excluded"
                    mobileKeywords.any { normalized.contains(it) } -> "mobile"
                    else -> "other"
                }
                continue
            }

            // Skip stray lines that look like a section label without markdown markers
            val lower = trimmed.lowercase()
            if (excludedSectionKeywords.any { lower == it || lower.startsWith("$it ") || lower.endsWith(" $it") }) {
                currentSection = "excluded"
                continue
            }

            val cleanedLine = trimmed
                .removePrefix("-")
                .removePrefix("*")
                .removePrefix("•")
                .trim()
                .replace(Regex("""^#{1,6}\s*"""), "")
                .trim()

            if (cleanedLine.isEmpty()) continue

            // Ignore single random letters/noise if release body has junk lines
            val formatted = "• $cleanedLine"

            when (currentSection) {
                "mobile" -> mobileItems += formatted
                "excluded" -> Unit
                else -> {
                    if (!sawAnySection && excludedSectionKeywords.none { lower.contains(it) }) {
                        fallbackItems += formatted
                    }
                }
            }
        }

        val chosen = if (mobileItems.isNotEmpty()) mobileItems else fallbackItems
        val deduped = chosen.distinct()
        return if (deduped.isNotEmpty()) {
            deduped.joinToString("\n")
        } else {
            "• Bug fixes and improvements."
        }
    }

    fun currentVersionName(context: Context): String {
        return runCatching {
            val info = currentPackageInfo(context)
            normalizeVersion(info.versionName ?: "1.0")
        }.getOrDefault("1.0")
    }

    fun currentVersionCode(context: Context): Long {
        return runCatching {
            PackageInfoCompat.getLongVersionCode(currentPackageInfo(context))
        }.getOrDefault(0L)
    }

    private fun currentPackageInfo(context: Context): PackageInfo {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            context.packageManager.getPackageInfo(
                context.packageName,
                PackageManager.PackageInfoFlags.of(0)
            )
        } else {
            @Suppress("DEPRECATION")
            context.packageManager.getPackageInfo(context.packageName, 0)
        }
    }

    private fun findApkAssetUrl(assets: JSONArray?): String {
        if (assets == null) return ""

        var fallbackApkUrl = ""
        for (i in 0 until assets.length()) {
            val asset = assets.optJSONObject(i) ?: continue
            val name = asset.optString("name", "").trim()
            val url = asset.optString("browser_download_url", "").trim()
            if (url.isEmpty()) continue

            if (floatScreenApkRegex.matches(name)) {
                return url
            }
            if (fallbackApkUrl.isEmpty() && name.endsWith(".apk", ignoreCase = true)) {
                fallbackApkUrl = url
            }
        }
        return fallbackApkUrl
    }

    suspend fun checkLatest(context: Context): UpdateState = withContext(Dispatchers.IO) {
        val current = currentVersionName(context)
        runCatching {
            val url = URL("https://api.github.com/repos/$GITHUB_OWNER/$GITHUB_REPO/releases/latest")
            val conn = (url.openConnection() as HttpURLConnection).apply {
                requestMethod = "GET"
                connectTimeout = 8000
                readTimeout = 8000
                setRequestProperty("Accept", "application/vnd.github+json")
            }
            val code = conn.responseCode
            if (code == 404) {
                return@withContext UpdateState.UpToDate(current)
            }
            if (code !in 200..299) {
                return@withContext UpdateState.Error("GitHub HTTP $code")
            }

            val body = conn.inputStream.bufferedReader().use { it.readText() }
            val json = JSONObject(body)

            val rawTag = normalizeVersion(json.optString("tag_name", ""))
            val mobileNotes = extractMobileNotes(json.optString("body", ""))
            val apkUrl = findApkAssetUrl(json.optJSONArray("assets"))

            if (rawTag.isEmpty() || apkUrl.isEmpty()) {
                return@withContext UpdateState.UpToDate(current)
            }

            if (isNewerVersion(rawTag, current)) {
                UpdateState.Available(ReleaseInfo(rawTag, mobileNotes, apkUrl))
            } else {
                UpdateState.UpToDate(current)
            }
        }.getOrElse { t ->
            UpdateState.Error(friendlyNetworkError(t, "Check failed"))
        }
    }

    suspend fun downloadApk(
        context: Context,
        info: ReleaseInfo,
        onProgress: (Int) -> Unit
    ): UpdateState = withContext(Dispatchers.IO) {
        runCatching {
            val cleanVersion = normalizeVersion(info.versionName)
            val notesToSave = extractMobileNotes(info.changelog)
            val outDir = File(context.cacheDir, "updates").apply { mkdirs() }
            val apkFile = File(outDir, "FloatScreen-$cleanVersion.apk")

            val conn = (URL(info.apkUrl).openConnection() as HttpURLConnection).apply {
                connectTimeout = 10000
                readTimeout = 20000
                instanceFollowRedirects = true
            }
            val code = conn.responseCode
            if (code !in 200..299) {
                return@withContext UpdateState.Error("Download failed (HTTP $code)")
            }

            val total = conn.contentLengthLong
            var downloaded = 0L

            conn.inputStream.use { input ->
                FileOutputStream(apkFile).use { output ->
                    val buf = ByteArray(16 * 1024)
                    while (true) {
                        val n = input.read(buf)
                        if (n <= 0) break
                        output.write(buf, 0, n)
                        downloaded += n
                        if (total > 0) {
                            onProgress(((downloaded * 100L) / total).toInt().coerceIn(0, 100))
                        }
                    }
                }
            }

            UpdatePrefs(context).savePendingChangelog(cleanVersion, notesToSave)
            UpdateState.ReadyToInstall(
                info.copy(versionName = cleanVersion, changelog = notesToSave),
                apkFile.absolutePath
            )
        }.getOrElse { t ->
            UpdateState.Error(friendlyNetworkError(t, "Download failed"))
        }
    }

    fun installApk(context: Context, apkPath: String): UpdateState {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            if (!context.packageManager.canRequestPackageInstalls()) {
                val settingsIntent = Intent(
                    Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                    Uri.parse("package:${context.packageName}")
                ).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                context.startActivity(settingsIntent)
                return UpdateState.Error("Allow 'Install unknown apps' and tap Install again.")
            }
        }

        val apkFile = File(apkPath)
        if (!apkFile.exists()) return UpdateState.Error("APK file missing")

        return runCatching {
            val installer = context.packageManager.packageInstaller
            val params = PackageInstaller.SessionParams(PackageInstaller.SessionParams.MODE_FULL_INSTALL).apply {
                setAppPackageName(context.packageName)
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    setRequireUserAction(PackageInstaller.SessionParams.USER_ACTION_NOT_REQUIRED)
                }
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                    setRequestUpdateOwnership(true)
                }
            }

            val sessionId = installer.createSession(params)
            installer.openSession(sessionId).use { session ->
                session.openWrite("base.apk", 0, apkFile.length()).use { out ->
                    FileInputStream(apkFile).use { input ->
                        input.copyTo(out)
                    }
                    session.fsync(out)
                }

                val intent = Intent(context, InstallResultReceiver::class.java)
                    .setPackage(context.packageName)
                val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                    PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE
                } else {
                    PendingIntent.FLAG_UPDATE_CURRENT
                }
                val pendingIntent = PendingIntent.getBroadcast(context, sessionId, intent, flags)
                session.commit(pendingIntent.intentSender)
            }
            UpdateState.Installing
        }.getOrElse {
            UpdateState.Error(it.message ?: "Install failed")
        }
    }

    private fun isNewerVersion(remote: String, local: String): Boolean {
        val r = normalizeVersion(remote).split(".").map { it.toIntOrNull() ?: 0 }
        val l = normalizeVersion(local).split(".").map { it.toIntOrNull() ?: 0 }
        val max = maxOf(r.size, l.size)
        for (i in 0 until max) {
            val rv = r.getOrElse(i) { 0 }
            val lv = l.getOrElse(i) { 0 }
            if (rv != lv) return rv > lv
        }
        return false
    }
}
