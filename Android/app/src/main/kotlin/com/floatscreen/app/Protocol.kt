package com.floatscreen.app

import kotlinx.serialization.SerialName
import kotlinx.serialization.Serializable
import java.nio.ByteBuffer
import java.nio.ByteOrder

object WireConst {
    const val MAGIC: Short = 0x4653 // "FS"
    const val HEADER_LEN = 12
    const val MSG_TYPE_MSG: Byte = 0x01
    const val MSG_TYPE_ACK: Byte = 0x02
    const val MSG_TYPE_FRAME: Byte = 0x03
    const val MSG_TYPE_PING: Byte = 0x04
    const val FRAME_FLAG_IDR: Int = 1 shl 15
}

data class WireHeader(
    val magic: Short,
    val msgType: Byte,
    val clientId: Byte,
    val seqOrFrame: Int,
    val partOrTotal: Int
) {
    fun encode(payload: ByteArray = ByteArray(0)): ByteArray {
        val buf = ByteBuffer.allocate(WireConst.HEADER_LEN + payload.size)
            .order(ByteOrder.LITTLE_ENDIAN)
        buf.putShort(magic)
        buf.put(msgType)
        buf.put(clientId)
        buf.putInt(seqOrFrame)
        buf.putInt(partOrTotal)
        if (payload.isNotEmpty()) buf.put(payload)
        return buf.array()
    }

    companion object {
        fun decode(data: ByteArray, length: Int): WireHeader? {
            if (length < WireConst.HEADER_LEN) return null
            val buf = ByteBuffer.wrap(data, 0, length).order(ByteOrder.LITTLE_ENDIAN)
            val magic = buf.short
            if (magic != WireConst.MAGIC) return null
            return WireHeader(
                magic = magic,
                msgType = buf.get(),
                clientId = buf.get(),
                seqOrFrame = buf.int,
                partOrTotal = buf.int
            )
        }
    }
}

@Serializable
sealed class PhoneCommand {
    @Serializable @SerialName("hello")
    data class Hello(val device: String, val udp_port: Int? = null) : PhoneCommand()

    @Serializable @SerialName("list")
    data object ListDisplays : PhoneCommand()

    @Serializable @SerialName("add")
    data class Add(val name: String, val width: Int? = 1280, val height: Int? = 720, val fps: Int? = 30) : PhoneCommand()

    @Serializable @SerialName("update")
    data class Update(val name: String, val width: Int, val height: Int, val fps: Int) : PhoneCommand()

    @Serializable @SerialName("on")
    data class On(val name: String, val display: String? = null) : PhoneCommand()

    @Serializable @SerialName("off")
    data class Off(val name: String) : PhoneCommand()

    @Serializable @SerialName("remove")
    data class Remove(val name: String) : PhoneCommand()

    @Serializable @SerialName("idr")
    data class Idr(val name: String, val reason: String? = "phone") : PhoneCommand()

    @Serializable @SerialName("key_down")
    data class KeyDown(val code: Int) : PhoneCommand()

    @Serializable @SerialName("key_up")
    data class KeyUp(val code: Int) : PhoneCommand()

    @Serializable @SerialName("touch")
    data class Touch(val x: Float, val y: Float, val action: String) : PhoneCommand()
}

@Serializable
data class DisplaySummary(
    val slot: Int,
    val name: String,
    val width: Int,
    val height: Int,
    val fps: Int,
    val active: Boolean,
    val powered_on: Boolean,
    val frames: Int
)

@Serializable
sealed class PcEvent {
    @Serializable @SerialName("hello_ack")
    data class HelloAck(val client_id: Int, val ok: Boolean) : PcEvent()

    @Serializable @SerialName("status")
    data class Status(val ok: Boolean, val action: String, val message: String) : PcEvent()

    @Serializable @SerialName("displays")
    data class Displays(val items: List<DisplaySummary>) : PcEvent()

    @Serializable @SerialName("stream_started")
    data class StreamStarted(
        val name: String,
        val width: Int? = null,
        val height: Int? = null,
        val fps: Int? = null
    ) : PcEvent()

    @Serializable @SerialName("stream_stopped")
    data class StreamStopped(
        val name: String? = null,
        val reason: String? = null
    ) : PcEvent()

    @Serializable @SerialName("peer_crashed")
    data class PeerCrashed(val message: String? = null) : PcEvent()
}
