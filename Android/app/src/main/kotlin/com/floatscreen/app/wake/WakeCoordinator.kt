package com.floatscreen.app.wake

import android.content.Context
import com.floatscreen.app.DisplaySummary
import com.floatscreen.app.FloatScreenClient
import com.floatscreen.app.HostPrefs
import com.floatscreen.app.MdnsDiscovery
import com.floatscreen.app.PhoneCommand
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.serialization.encodeToString
import kotlinx.serialization.json.Json
import java.util.concurrent.atomic.AtomicBoolean

class WakeCoordinator(
    private val context: Context,
    private val scope: CoroutineScope,
    private val client: FloatScreenClient = FloatScreenClient.shared(),
    private val prefs: HostPrefs = HostPrefs(context)
) {
    private val json = Json { encodeDefaults = true }
    private val connectMutex = Mutex()
    private val stopping = AtomicBoolean(false)

    @Volatile
    private var mdns: MdnsDiscovery? = null

    fun isControlEnabled(): Boolean = prefs.isExternalControlEnabled()

    fun isConnected(): Boolean {
        if (!isControlEnabled()) return false
        val s = client.state.value
        return s.connected && s.helloAcked
    }

    fun <T> awaitBinder(maxWaitMs: Long, block: suspend () -> T): T? {
        val deferred = CompletableDeferred<T>()
        scope.launch {
            runCatching { deferred.complete(block()) }
                .onFailure { deferred.completeExceptionally(it) }
        }
        return runCatching {
            kotlinx.coroutines.runBlocking {
                withTimeoutOrNull(maxWaitMs) { deferred.await() }
            }
        }.getOrNull()
    }

    suspend fun ensureConnected(ip: String?, port: Int, timeoutMs: Long): Boolean {
        if (!isControlEnabled()) return false
        stopping.set(false)

        val requestedIp = ip?.trim()?.takeIf { it.isNotEmpty() }
        if (isConnected() && requestedIp == null) return true

        return connectMutex.withLock {
            if (!isControlEnabled()) return@withLock false
            if (isConnected() && requestedIp == null) return@withLock true

            val saved = prefs.load()
            val targetIp = requestedIp ?: saved.ip
            val targetPort = if (port in 1..65535) port else saved.port

            if (targetIp != null) {
                prefs.save(targetIp, targetPort)
                client.connect(targetIp, targetPort, autoFallbackOnFail = false)
            } else {
                startMdnsOnce(targetPort)
            }

            if (waitUntilConnected(timeoutMs)) {
                stopMdns()
                return@withLock true
            }

            startMdnsOnce(targetPort)
            if (waitUntilConnected(3_500L)) {
                stopMdns()
                return@withLock true
            }

            false
        }
    }

    suspend fun getDisplaysJson(refresh: Boolean, timeoutMs: Long): String {
        if (!isControlEnabled()) return "[]"
        if (!isConnected()) {
            val saved = prefs.load()
            ensureConnected(saved.ip, saved.port, timeoutMs.coerceAtMost(4_000L))
        }
        if (refresh && isConnected()) {
            client.sendCommand(PhoneCommand.ListDisplays, reliable = true)
            val deadline = System.currentTimeMillis() + timeoutMs
            while (System.currentTimeMillis() < deadline) {
                if (!isControlEnabled()) return "[]"
                if (client.state.value.displays.isNotEmpty()) break
                delay(100)
            }
        }
        return json.encodeToString(client.state.value.displays)
    }

    suspend fun prepareDisplayStream(name: String, ip: String?, port: Int): Boolean {
        if (!isControlEnabled() || name.isBlank()) return false
        if (!ensureConnected(ip, port, 4_500L)) return false

        client.sendCommand(PhoneCommand.ListDisplays, reliable = true)
        val deadline = System.currentTimeMillis() + 900L
        while (System.currentTimeMillis() < deadline) {
            if (client.state.value.displays.any { it.name == name }) break
            delay(75L)
        }

        val state = client.state.value
        val summary = state.displays.firstOrNull { it.name == name } ?: DisplaySummary(
            slot = 0,
            name = name,
            width = state.activeWidth,
            height = state.activeHeight,
            fps = 60,
            active = true,
            powered_on = true,
            frames = 0
        )

        client.setActiveDisplay(summary)
        client.setRemoteStreaming(true)
        client.sendCommand(PhoneCommand.On(name), reliable = true)
        client.requestIdrNow(reason = "wake_prepare")
        return true
    }

    fun requestIdr(name: String?, reason: String): Boolean {
        if (!isControlEnabled() || !isConnected()) return false
        val target = name?.takeIf { it.isNotBlank() } ?: client.state.value.activeDisplay ?: return false
        client.sendCommand(PhoneCommand.Idr(name = target, reason = reason), reliable = false)
        return true
    }

    fun stopDisplayStream(name: String?, finishActivity: Boolean) {
        if (!isControlEnabled()) return
        val target = name ?: client.state.value.activeDisplay
        if (target != null) {
            client.sendCommand(PhoneCommand.Off(target), reliable = true)
        }
        client.setRemoteStreaming(false)
        if (finishActivity) {
            client.requestExternalFinish()
        }
    }

    fun stopBackground(onStopSelf: () -> Unit) {
        if (!stopping.compareAndSet(false, true)) return
        stopMdns()
        if (isControlEnabled()) {
            client.state.value.activeDisplay?.let {
                client.sendCommand(PhoneCommand.Off(it), reliable = true)
            }
        }
        client.requestExternalFinish()
        client.disconnect()
        onStopSelf()
    }

    fun onTaskRemoved() {
        stopMdns()
    }

    fun release() {
        stopMdns()
    }

    private suspend fun waitUntilConnected(timeoutMs: Long): Boolean {
        val deadline = System.currentTimeMillis() + timeoutMs
        while (System.currentTimeMillis() < deadline) {
            if (!isControlEnabled() || stopping.get()) return false
            if (isConnected()) return true
            delay(100)
        }
        return isConnected()
    }

    private fun startMdnsOnce(fallbackPort: Int) {
        if (!isControlEnabled()) return
        stopMdns()
        val discovery = MdnsDiscovery(context)
        mdns = discovery
        discovery.start(
            onFound = { host ->
                if (!isControlEnabled()) {
                    stopMdns()
                    return@start
                }
                prefs.save(host.ip, host.port)
                client.connect(host.ip, host.port, autoFallbackOnFail = false)
                stopMdns()
            },
            onFailed = {
                if (!isControlEnabled()) return@start
                val saved = prefs.load()
                if (saved.ip != null) {
                    client.connect(saved.ip, fallbackPort, autoFallbackOnFail = false)
                }
            }
        )
    }

    private fun stopMdns() {
        mdns?.stop()
        mdns = null
    }
}
