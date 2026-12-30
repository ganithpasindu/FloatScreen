package com.floatscreen.app

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import androidx.annotation.RequiresApi
import java.net.Inet4Address
import java.net.InetAddress
import java.util.concurrent.Executors
import java.util.concurrent.atomic.AtomicBoolean

data class DiscoveredHost(val name: String, val ip: String, val port: Int)

class MdnsDiscovery(context: Context) {
    private val nsdManager = context.getSystemService(Context.NSD_SERVICE) as NsdManager
    private val callbackExecutor = Executors.newSingleThreadExecutor()
    private val isDiscovering = AtomicBoolean(false)

    private var discoveryListener: NsdManager.DiscoveryListener? = null
    private var infoCallback: Any? = null
    private var lastResolvedIp: String? = null
    private var lastResolvedPort: Int = -1
    private var lastResolvedMs: Long = 0L

    private fun pickBestHostAddress(addresses: List<InetAddress>): String? {
        val ipv4 = addresses.firstOrNull { addr ->
            addr is Inet4Address && !addr.isLoopbackAddress && !addr.isLinkLocalAddress
        } ?: addresses.firstOrNull { addr ->
            addr is Inet4Address && !addr.isLoopbackAddress
        }
        if (ipv4 != null) return ipv4.hostAddress

        val fallback = addresses.firstOrNull { !it.isLoopbackAddress }
        return fallback?.hostAddress?.substringBefore('%')
    }

    fun start(onFound: (DiscoveredHost) -> Unit, onFailed: (() -> Unit)? = null) {
        stop()

        val listener = object : NsdManager.DiscoveryListener {
            override fun onDiscoveryStarted(serviceType: String) {
                isDiscovering.set(true)
            }

            override fun onDiscoveryStopped(serviceType: String) {
                isDiscovering.set(false)
            }

            override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
                isDiscovering.set(false)
                cleanupCallbacksOnly()
                onFailed?.invoke()
            }

            override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
                isDiscovering.set(false)
            }

            override fun onServiceLost(serviceInfo: NsdServiceInfo) {
                lastResolvedIp = null
                lastResolvedPort = -1
                lastResolvedMs = 0L
            }

            override fun onServiceFound(serviceInfo: NsdServiceInfo) {
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                    resolveApi34Plus(serviceInfo, onFound)
                } else {
                    resolveLegacy(serviceInfo, onFound)
                }
            }
        }

        discoveryListener = listener
        runCatching {
            nsdManager.discoverServices("_floatscreen._udp.", NsdManager.PROTOCOL_DNS_SD, listener)
        }.onFailure {
            isDiscovering.set(false)
            cleanupCallbacksOnly()
            onFailed?.invoke()
        }
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private fun resolveApi34Plus(serviceInfo: NsdServiceInfo, onFound: (DiscoveredHost) -> Unit) {
        val cb = object : NsdManager.ServiceInfoCallback {
            override fun onServiceInfoCallbackRegistrationFailed(errorCode: Int) {}

            override fun onServiceUpdated(info: NsdServiceInfo) {
                val ip = pickBestHostAddress(info.hostAddresses) ?: return
                val port = if (info.port > 0) info.port else 5000
                emitIfStable(DiscoveredHost(info.serviceName, ip, port), onFound)
            }

            override fun onServiceLost() {
                lastResolvedIp = null
                lastResolvedPort = -1
                lastResolvedMs = 0L
            }

            override fun onServiceInfoCallbackUnregistered() {}
        }
        infoCallback = cb
        runCatching {
            nsdManager.registerServiceInfoCallback(serviceInfo, callbackExecutor, cb)
        }
    }

    @Suppress("DEPRECATION")
    private fun resolveLegacy(serviceInfo: NsdServiceInfo, onFound: (DiscoveredHost) -> Unit) {
        nsdManager.resolveService(serviceInfo, object : NsdManager.ResolveListener {
            override fun onResolveFailed(info: NsdServiceInfo, errorCode: Int) {}

            override fun onServiceResolved(info: NsdServiceInfo) {
                @Suppress("DEPRECATION")
                val hostAddr = info.host ?: return
                val ip = pickBestHostAddress(listOf(hostAddr)) ?: return
                val port = if (info.port > 0) info.port else 5000
                emitIfStable(DiscoveredHost(info.serviceName, ip, port), onFound)
            }
        })
    }

    private fun emitIfStable(host: DiscoveredHost, onFound: (DiscoveredHost) -> Unit) {
        val now = System.currentTimeMillis()
        val sameEndpoint = host.ip == lastResolvedIp && host.port == lastResolvedPort
        if (sameEndpoint && now - lastResolvedMs < 1500L) return
        lastResolvedIp = host.ip
        lastResolvedPort = host.port
        lastResolvedMs = now
        onFound(host)
    }

    private fun cleanupCallbacksOnly() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            val cb = infoCallback as? NsdManager.ServiceInfoCallback
            cb?.let { runCatching { nsdManager.unregisterServiceInfoCallback(it) } }
        }
        infoCallback = null
        discoveryListener = null
    }

    fun stop() {
        val listener = discoveryListener
        val wasDiscovering = isDiscovering.getAndSet(false)
        cleanupCallbacksOnly()
        if (listener != null && wasDiscovering) {
            runCatching { nsdManager.stopServiceDiscovery(listener) }
        }
    }

    fun release() {
        stop()
        runCatching { callbackExecutor.shutdownNow() }
    }
}
