package com.floatscreen.app.wake

import android.os.IBinder

object WakeContract {
    const val DESCRIPTOR = "com.floatscreen.app.IFloatScreenControl"

    const val TX_IS_CONTROL_ENABLED = IBinder.FIRST_CALL_TRANSACTION + 0
    const val TX_IS_CONNECTED = IBinder.FIRST_CALL_TRANSACTION + 1
    const val TX_ENSURE_CONNECTED = IBinder.FIRST_CALL_TRANSACTION + 2
    const val TX_GET_DISPLAYS_JSON = IBinder.FIRST_CALL_TRANSACTION + 3
    const val TX_START_STREAM = IBinder.FIRST_CALL_TRANSACTION + 4
    const val TX_STOP_STREAM = IBinder.FIRST_CALL_TRANSACTION + 5
    const val TX_STOP_BACKGROUND = IBinder.FIRST_CALL_TRANSACTION + 6
    const val TX_REQUEST_IDR = IBinder.FIRST_CALL_TRANSACTION + 7

    const val RESULT_OK = 1
    const val RESULT_FAILED = 0
    const val RESULT_DISABLED = -1

    const val ACTION_WAKE_CONTROL = "com.floatscreen.app.action.WAKE_CONTROL"
}
