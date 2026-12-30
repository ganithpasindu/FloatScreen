package com.floatscreen.app.wake

import android.app.Service
import android.content.Intent
import android.os.Binder
import android.os.IBinder
import android.os.Parcel
import android.util.Log
import com.floatscreen.app.FloatScreenClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class FloatScreenControlService : Service() {

    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val coordinator by lazy {
        WakeCoordinator(
            context = applicationContext,
            scope = serviceScope
        )
    }

    private val controlBinder = object : Binder() {
        override fun onTransact(code: Int, data: Parcel, reply: Parcel?, flags: Int): Boolean {
            return try {
                when (code) {
                    WakeContract.TX_IS_CONTROL_ENABLED -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        reply?.writeNoException()
                        reply?.writeInt(if (coordinator.isControlEnabled()) 1 else 0)
                        true
                    }

                    WakeContract.TX_IS_CONNECTED -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        reply?.writeNoException()
                        reply?.writeInt(
                            when {
                                !coordinator.isControlEnabled() -> WakeContract.RESULT_DISABLED
                                coordinator.isConnected() -> WakeContract.RESULT_OK
                                else -> WakeContract.RESULT_FAILED
                            }
                        )
                        true
                    }

                    WakeContract.TX_ENSURE_CONNECTED -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        val ip = data.readString()
                        val port = data.readInt()
                        val timeoutMs = data.readLong().coerceIn(500L, 15_000L)
                        reply?.writeNoException()

                        if (!coordinator.isControlEnabled()) {
                            reply?.writeInt(WakeContract.RESULT_DISABLED)
                        } else {
                            val ok = coordinator.awaitBinder(timeoutMs + 4_000L) {
                                coordinator.ensureConnected(ip, port, timeoutMs)
                            } ?: false
                            reply?.writeInt(if (ok) WakeContract.RESULT_OK else WakeContract.RESULT_FAILED)
                        }
                        true
                    }

                    WakeContract.TX_GET_DISPLAYS_JSON -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        val refresh = data.readInt() == 1
                        val timeoutMs = data.readLong().coerceIn(300L, 10_000L)
                        reply?.writeNoException()

                        if (!coordinator.isControlEnabled()) {
                            reply?.writeInt(WakeContract.RESULT_DISABLED)
                        } else {
                            val payload = coordinator.awaitBinder(timeoutMs + 4_500L) {
                                coordinator.getDisplaysJson(refresh, timeoutMs)
                            } ?: "[]"
                            reply?.writeInt(WakeContract.RESULT_OK)
                            reply?.writeString(payload)
                        }
                        true
                    }

                    WakeContract.TX_START_STREAM -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        val name = data.readString().orEmpty()
                        val ip = data.readString()
                        val port = data.readInt()
                        reply?.writeNoException()

                        if (!coordinator.isControlEnabled()) {
                            reply?.writeInt(WakeContract.RESULT_DISABLED)
                        } else {
                            val ok = coordinator.awaitBinder(10_000L) {
                                coordinator.prepareDisplayStream(name, ip, port)
                            } ?: false
                            reply?.writeInt(if (ok) WakeContract.RESULT_OK else WakeContract.RESULT_FAILED)
                        }
                        true
                    }

                    WakeContract.TX_STOP_STREAM -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        val name = data.readString()
                        val finishActivity = data.readInt() == 1
                        reply?.writeNoException()

                        if (!coordinator.isControlEnabled()) {
                            reply?.writeInt(WakeContract.RESULT_DISABLED)
                        } else {
                            serviceScope.launch {
                                runCatching { coordinator.stopDisplayStream(name, finishActivity) }
                            }
                            reply?.writeInt(WakeContract.RESULT_OK)
                        }
                        true
                    }

                    WakeContract.TX_STOP_BACKGROUND -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        reply?.writeNoException()
                        if (!coordinator.isControlEnabled()) {
                            reply?.writeInt(WakeContract.RESULT_DISABLED)
                        } else {
                            serviceScope.launch {
                                runCatching { coordinator.stopBackground { stopSelf() } }
                            }
                            reply?.writeInt(WakeContract.RESULT_OK)
                        }
                        true
                    }

                    WakeContract.TX_REQUEST_IDR -> {
                        data.enforceInterface(WakeContract.DESCRIPTOR)
                        val name = data.readString()
                        val reason = data.readString() ?: "bridge_open"
                        reply?.writeNoException()

                        if (!coordinator.isControlEnabled()) {
                            reply?.writeInt(WakeContract.RESULT_DISABLED)
                        } else {
                            val ok = coordinator.requestIdr(name, reason)
                            reply?.writeInt(if (ok) WakeContract.RESULT_OK else WakeContract.RESULT_FAILED)
                        }
                        true
                    }

                    else -> super.onTransact(code, data, reply, flags)
                }
            } catch (e: SecurityException) {
                Log.w(TAG, "Binder permission denied", e)
                reply?.writeException(e)
                true
            } catch (e: Throwable) {
                Log.e(TAG, "Binder transaction failed (code=$code)", e)
                reply?.writeNoException()
                reply?.writeInt(WakeContract.RESULT_FAILED)
                true
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (!coordinator.isControlEnabled()) {
            stopSelfResult(startId)
            return START_NOT_STICKY
        }
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder = controlBinder

    override fun onTaskRemoved(rootIntent: Intent?) {
        super.onTaskRemoved(rootIntent)
        coordinator.onTaskRemoved()
    }

    override fun onDestroy() {
        coordinator.release()
        serviceScope.cancel()
        super.onDestroy()
    }

    companion object {
        private const val TAG = "FloatScreenControlSvc"

        const val DESCRIPTOR = WakeContract.DESCRIPTOR
        const val TX_IS_CONTROL_ENABLED = WakeContract.TX_IS_CONTROL_ENABLED
        const val TX_IS_CONNECTED = WakeContract.TX_IS_CONNECTED
        const val TX_ENSURE_CONNECTED = WakeContract.TX_ENSURE_CONNECTED
        const val TX_GET_DISPLAYS_JSON = WakeContract.TX_GET_DISPLAYS_JSON
        const val TX_START_STREAM = WakeContract.TX_START_STREAM
        const val TX_STOP_STREAM = WakeContract.TX_STOP_STREAM
        const val TX_STOP_BACKGROUND = WakeContract.TX_STOP_BACKGROUND
        const val TX_REQUEST_IDR = WakeContract.TX_REQUEST_IDR

        const val RESULT_OK = WakeContract.RESULT_OK
        const val RESULT_FAILED = WakeContract.RESULT_FAILED
        const val RESULT_DISABLED = WakeContract.RESULT_DISABLED

        fun sharedClient(): FloatScreenClient = FloatScreenClient.shared()
    }
}
