package com.floatscreen.app

import android.app.Activity
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ActivityInfo
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.platform.LocalConfiguration
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalDensity
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.LifecycleEventObserver
import androidx.lifecycle.compose.LocalLifecycleOwner
import com.floatscreen.app.data.update.InstallResultReceiver
import com.floatscreen.app.data.update.ReleaseInfo
import com.floatscreen.app.data.update.UpdatePrefs
import com.floatscreen.app.data.update.UpdateState
import com.floatscreen.app.data.update.Updater
import com.floatscreen.app.ui.AddDisplayDialog
import com.floatscreen.app.ui.DeleteConfirmDialog
import com.floatscreen.app.ui.FloatScreenTheme
import com.floatscreen.app.ui.IpConnectDialog
import com.floatscreen.app.ui.LobbyScreen
import com.floatscreen.app.ui.SettingsScreen
import com.floatscreen.app.ui.StreamScreen
import com.floatscreen.app.ui.UpdateDisplayDialog
import com.floatscreen.app.ui.WhatsNewSheet
import kotlinx.coroutines.launch
import kotlin.math.min

class MainActivity : ComponentActivity() {
    private val client = FloatScreenClient.shared()
    private val controlIntentState = mutableStateOf(ControlIntentState())

    override fun onCreate(savedInstanceState: Bundle?) {
        enableEdgeToEdge()
        super.onCreate(savedInstanceState)
        applyIntent(intent)
        if (isFinishing) return
        setContent {
            val prefs = remember { HostPrefs(this) }
            val dynamicThemeState = remember { mutableStateOf(prefs.isDynamicThemeEnabled()) }

            FloatScreenTheme(dynamicColor = dynamicThemeState.value) {
                FloatScreenRoot(
                    client = client,
                    controlIntent = controlIntentState.value,
                    dynamicThemeEnabled = dynamicThemeState.value,
                    onToggleDynamicTheme = { enabled ->
                        dynamicThemeState.value = enabled
                        prefs.setDynamicThemeEnabled(enabled)
                    },
                    onFinishActivity = { finishCleanly() }
                )
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        applyIntent(intent)
    }

    private fun finishCleanly() {
        runCatching { finish() }
    }

    private fun applyIntent(intent: Intent?) {
        if (intent == null) return
        val streamOnly = intent.getBooleanExtra(EXTRA_STREAM_ONLY, false)
        val displayName = intent.getStringExtra(EXTRA_DISPLAY_NAME)
        val finishStream = intent.getBooleanExtra(EXTRA_FINISH_STREAM, false)

        if (finishStream) {
            controlIntentState.value = ControlIntentState(
                finishRequested = true,
                nonce = controlIntentState.value.nonce + 1
            )
            return
        }

        if (streamOnly) {
            val prefs = HostPrefs(this)
            if (!prefs.isExternalControlEnabled()) {
                controlIntentState.value = ControlIntentState(
                    finishRequested = true,
                    nonce = controlIntentState.value.nonce + 1
                )
                finishCleanly()
                return
            }
            controlIntentState.value = ControlIntentState(
                streamOnly = true,
                requestedDisplayName = displayName,
                finishRequested = false,
                nonce = controlIntentState.value.nonce + 1
            )
            return
        }

        if (intent.action == Intent.ACTION_MAIN) {
            controlIntentState.value = ControlIntentState(
                nonce = controlIntentState.value.nonce + 1
            )
        }
    }

    companion object {
        const val EXTRA_STREAM_ONLY = "com.floatscreen.app.extra.STREAM_ONLY"
        const val EXTRA_DISPLAY_NAME = "com.floatscreen.app.extra.DISPLAY_NAME"
        const val EXTRA_FINISH_STREAM = "com.floatscreen.app.extra.FINISH_STREAM"
    }
}

private data class ControlIntentState(
    val streamOnly: Boolean = false,
    val requestedDisplayName: String? = null,
    val finishRequested: Boolean = false,
    val nonce: Int = 0
)

private fun evenAlign(v: Int, minVal: Int = 320): Int {
    val clamped = v.coerceAtLeast(minVal)
    return if (clamped % 2 == 0) clamped else clamped - 1
}

@Composable
private fun FloatScreenRoot(
    client: FloatScreenClient,
    controlIntent: ControlIntentState,
    dynamicThemeEnabled: Boolean,
    onToggleDynamicTheme: (Boolean) -> Unit,
    onFinishActivity: () -> Unit
) {
    val ctx = LocalContext.current
    val activity = ctx as? Activity
    val lifecycleOwner = LocalLifecycleOwner.current
    val configuration = LocalConfiguration.current
    val density = LocalDensity.current
    val scope = rememberCoroutineScope()
    val state by client.state.collectAsState()

    val prefs = remember { HostPrefs(ctx) }
    val updatePrefs = remember { UpdatePrefs(ctx) }
    val mdns = remember { MdnsDiscovery(ctx) }
    val saved = remember { prefs.load() }
    val appVersion = remember { Updater.currentVersionName(ctx) }

    val autoLandscape = remember(configuration.screenWidthDp, configuration.screenHeightDp, density.density) {
        val longSidePx = (maxOf(configuration.screenWidthDp, configuration.screenHeightDp) * density.density).toInt()
        val shortSidePx = (minOf(configuration.screenWidthDp, configuration.screenHeightDp) * density.density).toInt()
        val scale = min(1.0f, 1920f / longSidePx.coerceAtLeast(1).toFloat())
        val w = evenAlign((longSidePx * scale).toInt(), 640)
        val h = evenAlign((shortSidePx * scale).toInt(), 360)
        Triple(w, h, 60)
    }

    var currentIp by remember { mutableStateOf(saved.ip ?: "") }
    var currentPort by remember { mutableStateOf(saved.port) }
    var externalControlEnabled by remember { mutableStateOf(prefs.isExternalControlEnabled()) }
    var showStreamStatsHud by remember { mutableStateOf(prefs.isStreamStatsHudEnabled()) }
    var isScanning by remember { mutableStateOf(false) }
    var isStreaming by remember { mutableStateOf(false) }
    var showSettings by remember { mutableStateOf(false) }
    val useFullRange by remember { mutableStateOf(false) }

    var showIpDialog by remember { mutableStateOf(false) }
    var showAddDialog by remember { mutableStateOf(false) }
    var updateTarget by remember { mutableStateOf<DisplaySummary?>(null) }
    var deleteTarget by remember { mutableStateOf<DisplaySummary?>(null) }
    var decoder by remember { mutableStateOf<H264Decoder?>(null) }

    var updateState by remember { mutableStateOf<UpdateState>(UpdateState.Idle) }
    var pendingInstallInfo by remember { mutableStateOf<ReleaseInfo?>(null) }
    var pendingInstallPath by remember { mutableStateOf<String?>(null) }
    var isLaunchingInstall by remember { mutableStateOf(false) }
    var whatsNew by remember { mutableStateOf<Pair<String, String>?>(null) }

    fun startMdnsScan() {
        isScanning = true
        mdns.start(
            onFound = { host ->
                currentIp = host.ip
                currentPort = host.port
                prefs.save(host.ip, host.port)
                isScanning = false
                mdns.stop()
                client.connect(host.ip, host.port, autoFallbackOnFail = false)
            },
            onFailed = { isScanning = false }
        )
    }

    fun exitStream(sendOffToPc: Boolean = true, finishIfStreamOnly: Boolean = false) {
        if (sendOffToPc && prefs.isExternalControlEnabled()) {
            state.activeDisplay?.let { client.sendCommand(PhoneCommand.Off(it), reliable = true) }
        }
        client.onFrameReady = null
        client.setRemoteStreaming(false)
        isStreaming = false
        val currentDecoder = decoder
        decoder = null
        currentDecoder?.release()
        activity?.let { act ->
            runCatching {
                act.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_PORTRAIT
                val controller = WindowInsetsControllerCompat(act.window, act.window.decorView)
                controller.show(WindowInsetsCompat.Type.systemBars())
            }
        }
        if (finishIfStreamOnly || controlIntent.streamOnly) {
            onFinishActivity()
        }
    }

    fun triggerApkInstall(info: ReleaseInfo, apkPath: String) {
        if (isLaunchingInstall) return
        isLaunchingInstall = true
        pendingInstallInfo = null
        pendingInstallPath = null
        state.activeDisplay?.let { client.sendCommand(PhoneCommand.Off(it), reliable = true) }
        val result = Updater.installApk(ctx, apkPath)
        updateState = result
        isLaunchingInstall = false
        if (result is UpdateState.Error &&
            Build.VERSION.SDK_INT >= Build.VERSION_CODES.O &&
            !ctx.packageManager.canRequestPackageInstalls()
        ) {
            pendingInstallInfo = info
            pendingInstallPath = apkPath
        }
    }

    LaunchedEffect(Unit) {
        whatsNew = updatePrefs.consumeWhatsNew(appVersion)
        client.onConnectFailed = { startMdnsScan() }

        client.onRemoteStreamStart = { display ->
            scope.launch {
                client.setActiveDisplay(display)
                client.setRemoteStreaming(true)
                showSettings = false
                isStreaming = true
            }
        }
        client.onRemoteStreamStop = { _ ->
            scope.launch {
                exitStream(sendOffToPc = false, finishIfStreamOnly = controlIntent.streamOnly)
            }
        }
        client.onForceExitStream = { _ ->
            scope.launch {
                exitStream(sendOffToPc = false, finishIfStreamOnly = controlIntent.streamOnly)
                if (!controlIntent.streamOnly) startMdnsScan()
            }
        }

        if (!state.connected && !state.helloAcked) {
            if (saved.ip != null) {
                client.connect(saved.ip, saved.port, autoFallbackOnFail = true)
            } else {
                startMdnsScan()
            }
        }
    }

    LaunchedEffect(Unit) {
        client.externalFinishEvent.collect {
            exitStream(sendOffToPc = false, finishIfStreamOnly = true)
        }
    }

    LaunchedEffect(controlIntent.nonce, controlIntent.finishRequested, controlIntent.streamOnly) {
        externalControlEnabled = prefs.isExternalControlEnabled()

        if (controlIntent.finishRequested) {
            exitStream(sendOffToPc = false, finishIfStreamOnly = true)
            return@LaunchedEffect
        }

        if (controlIntent.streamOnly) {
            if (!prefs.isExternalControlEnabled()) {
                exitStream(sendOffToPc = false, finishIfStreamOnly = true)
                return@LaunchedEffect
            }
            showSettings = false
            val targetName = controlIntent.requestedDisplayName ?: state.activeDisplay
            if (targetName != null) {
                val matched = state.displays.firstOrNull { it.name == targetName }
                client.setActiveDisplay(
                    matched ?: DisplaySummary(
                        slot = 0,
                        name = targetName,
                        width = state.activeWidth,
                        height = state.activeHeight,
                        fps = 60,
                        active = true,
                        powered_on = true,
                        frames = 0
                    )
                )
            }
            client.setRemoteStreaming(true)
            if (!state.connected && !state.helloAcked) {
                val latestSaved = prefs.load()
                if (latestSaved.ip != null) {
                    currentIp = latestSaved.ip
                    currentPort = latestSaved.port
                    client.connect(latestSaved.ip, latestSaved.port, autoFallbackOnFail = true)
                } else {
                    startMdnsScan()
                }
            } else if (state.connected && state.helloAcked && state.displays.isEmpty()) {
                client.sendCommand(PhoneCommand.ListDisplays, reliable = true)
            }
            isStreaming = true
        }
    }

    DisposableEffect(ctx) {
        val receiver = object : BroadcastReceiver() {
            override fun onReceive(context: Context, intent: Intent) {
                if (intent.action != InstallResultReceiver.ACTION_INSTALL_RESULT) return
                val success = intent.getBooleanExtra(InstallResultReceiver.EXTRA_SUCCESS, false)
                val message = intent.getStringExtra(InstallResultReceiver.EXTRA_MESSAGE).orEmpty()
                if (!success) {
                    updateState = UpdateState.Error(message.ifBlank { "Install failed" })
                }
            }
        }
        val filter = IntentFilter(InstallResultReceiver.ACTION_INSTALL_RESULT)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            ctx.registerReceiver(receiver, filter, Context.RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("DEPRECATION")
            ctx.registerReceiver(receiver, filter)
        }
        onDispose { runCatching { ctx.unregisterReceiver(receiver) } }
    }

    DisposableEffect(lifecycleOwner) {
        val observer = LifecycleEventObserver { _, event ->
            if (event == Lifecycle.Event.ON_RESUME) {
                externalControlEnabled = prefs.isExternalControlEnabled()
                showStreamStatsHud = prefs.isStreamStatsHudEnabled()
                if (controlIntent.streamOnly && !externalControlEnabled) {
                    exitStream(sendOffToPc = false, finishIfStreamOnly = true)
                    return@LifecycleEventObserver
                }
                val path = pendingInstallPath
                val info = pendingInstallInfo
                val hasPermission = Build.VERSION.SDK_INT < Build.VERSION_CODES.O ||
                    ctx.packageManager.canRequestPackageInstalls()
                if (path != null && info != null && hasPermission) {
                    triggerApkInstall(info, path)
                }
            }
        }
        lifecycleOwner.lifecycle.addObserver(observer)
        onDispose { lifecycleOwner.lifecycle.removeObserver(observer) }
    }

    DisposableEffect(Unit) {
        onDispose { mdns.stop() }
    }

    BackHandler(enabled = isStreaming) {
        exitStream(sendOffToPc = true, finishIfStreamOnly = controlIntent.streamOnly)
    }
    BackHandler(enabled = !isStreaming && !controlIntent.streamOnly && showSettings) {
        showSettings = false
    }

    if (isStreaming || controlIntent.streamOnly) {
        StreamScreen(
            state = state,
            client = client,
            useFullRange = useFullRange,
            showStatsHud = showStreamStatsHud,
            onDecoderReady = { decoder = it }
        )
        return
    }

    if (showSettings) {
        SettingsScreen(
            currentIp = currentIp,
            appVersion = appVersion,
            externalControlEnabled = externalControlEnabled,
            onToggleExternalControl = { enabled ->
                externalControlEnabled = enabled
                prefs.setExternalControlEnabled(enabled)
            },
            showStreamStatsHud = showStreamStatsHud,
            onToggleStreamStatsHud = { enabled ->
                showStreamStatsHud = enabled
                prefs.setStreamStatsHudEnabled(enabled)
            },
            dynamicThemeEnabled = dynamicThemeEnabled,
            onToggleDynamicTheme = onToggleDynamicTheme,
            updateState = updateState,
            onCheckUpdate = {
                updateState = UpdateState.Checking
                scope.launch { updateState = Updater.checkLatest(ctx) }
            },
            onDownloadUpdate = {
                val avail = updateState as? UpdateState.Available ?: return@SettingsScreen
                updateState = UpdateState.Downloading(avail.info, 0)
                scope.launch {
                    updateState = Updater.downloadApk(ctx, avail.info) { pct ->
                        updateState = UpdateState.Downloading(avail.info, pct)
                    }
                }
            },
            onInstallUpdate = {
                val ready = updateState as? UpdateState.ReadyToInstall ?: return@SettingsScreen
                triggerApkInstall(ready.info, ready.apkPath)
            },
            onBack = { showSettings = false }
        )
        return
    }

    LobbyScreen(
        state = state,
        isScanning = isScanning,
        onStatusButtonClick = { showIpDialog = true },
        onScanClick = { startMdnsScan() },
        onSettingsClick = { showSettings = true },
        onAddClick = { showAddDialog = true },
        onStartDisplay = { d ->
            client.setActiveDisplay(d)
            client.setRemoteStreaming(true)
            client.sendCommand(PhoneCommand.On(d.name), reliable = true)
            isStreaming = true
        },
        onRequestUpdate = { updateTarget = it },
        onRequestDelete = { deleteTarget = it }
    )

    if (showIpDialog) {
        IpConnectDialog(
            currentIp = currentIp,
            onDismiss = { showIpDialog = false },
            onScan = { startMdnsScan() },
            onConnectIp = { ip ->
                currentIp = ip
                prefs.save(ip, currentPort)
                client.connect(ip, currentPort, autoFallbackOnFail = false)
            }
        )
    }

    if (showAddDialog) {
        AddDisplayDialog(
            defaultName = Build.MODEL.ifBlank { "phone1" },
            defaultWidth = autoLandscape.first,
            defaultHeight = autoLandscape.second,
            defaultFps = autoLandscape.third,
            onDismiss = { showAddDialog = false },
            onAdd = { name, w, h, fps ->
                client.sendCommand(
                    PhoneCommand.Add(
                        name = name,
                        width = evenAlign(w),
                        height = evenAlign(h),
                        fps = fps.coerceIn(15, 120)
                    ),
                    reliable = true
                )
            }
        )
    }

    val targetToUpdate = updateTarget
    if (targetToUpdate != null) {
        UpdateDisplayDialog(
            display = targetToUpdate,
            onDismiss = { updateTarget = null },
            onUpdate = { name, w, h, fps ->
                client.sendCommand(
                    PhoneCommand.Update(
                        name = name,
                        width = evenAlign(w),
                        height = evenAlign(h),
                        fps = fps.coerceIn(15, 120)
                    ),
                    reliable = true
                )
            }
        )
    }

    val targetToDelete = deleteTarget
    if (targetToDelete != null) {
        DeleteConfirmDialog(
            displayName = targetToDelete.name,
            onDismiss = { deleteTarget = null },
            onConfirmOk = {
                if (state.activeDisplay == targetToDelete.name) exitStream()
                client.sendCommand(PhoneCommand.Remove(targetToDelete.name), reliable = true)
            }
        )
    }

    val news = whatsNew
    if (news != null) {
        WhatsNewSheet(
            version = news.first,
            changelog = news.second,
            onDismiss = { whatsNew = null }
        )
    }
}
