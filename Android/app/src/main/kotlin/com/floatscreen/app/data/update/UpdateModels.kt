package com.floatscreen.app.data.update

data class ReleaseInfo(
    val versionName: String,
    val changelog: String,
    val apkUrl: String
)

sealed class UpdateState {
    data object Idle : UpdateState()
    data object Checking : UpdateState()
    data class UpToDate(val currentVersion: String) : UpdateState()
    data class Available(val info: ReleaseInfo) : UpdateState()
    data class Downloading(val info: ReleaseInfo, val progress: Int) : UpdateState()
    data class ReadyToInstall(val info: ReleaseInfo, val apkPath: String) : UpdateState()
    data object Installing : UpdateState()
    data class Error(val message: String) : UpdateState()
}
