package com.floatscreen.app

import android.media.MediaCodec
import android.media.MediaFormat
import android.os.Build
import android.util.Log
import android.view.Surface
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicLong

class H264Decoder(
    private val surface: Surface,
    private var width: Int = 1280,
    private var height: Int = 720,
    private val useFullRange: Boolean = false,
    private val overrideColorMetadata: Boolean = false
) {
    private val codecLock = Any()
    private var codec: MediaCodec? = null
    private val running = AtomicBoolean(false)
    private val released = AtomicBoolean(false)
    private var outputFormat: MediaFormat? = null
    private var csdConfigured = false

    private var cachedSps: ByteArray? = null
    private var cachedPps: ByteArray? = null
    private var sawKeyFrameSinceReset = false

    private val renderedFramesCounter = AtomicLong(0L)
    val renderedFrames: Long get() = renderedFramesCounter.get()

    @Volatile var hasFatalError: Boolean = false
        private set

    init {
        start(width, height)
    }

    private fun isSurfaceReady(): Boolean {
        if (released.get()) return false
        return runCatching { surface.isValid }.getOrDefault(false)
    }

    private fun buildFormat(w: Int, h: Int): MediaFormat {
        return MediaFormat.createVideoFormat(MediaFormat.MIMETYPE_VIDEO_AVC, w, h).apply {
            if (overrideColorMetadata && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                setInteger(MediaFormat.KEY_COLOR_STANDARD, MediaFormat.COLOR_STANDARD_BT709)
                setInteger(
                    MediaFormat.KEY_COLOR_RANGE,
                    if (useFullRange) MediaFormat.COLOR_RANGE_FULL else MediaFormat.COLOR_RANGE_LIMITED
                )
                setInteger(MediaFormat.KEY_COLOR_TRANSFER, MediaFormat.COLOR_TRANSFER_SDR_VIDEO)
            }
            cachedSps?.let { setByteBuffer("csd-0", ByteBuffer.wrap(it)) }
            cachedPps?.let { setByteBuffer("csd-1", ByteBuffer.wrap(it)) }
        }
    }

    fun reconfigure(w: Int, h: Int) {
        val cleanW = w.coerceAtLeast(16)
        val cleanH = h.coerceAtLeast(16)
        synchronized(codecLock) {
            if (released.get() || !isSurfaceReady()) return
            if (running.get() && width == cleanW && height == cleanH && !hasFatalError) {
                return
            }
            width = cleanW
            height = cleanH
            start(cleanW, cleanH)
        }
    }

    fun invalidateKeyFrame() {
        synchronized(codecLock) {
            sawKeyFrameSinceReset = false
        }
    }

    private fun start(w: Int, h: Int) {
        synchronized(codecLock) {
            releaseLocked()
            if (released.get() || !isSurfaceReady()) {
                hasFatalError = true
                return
            }
            hasFatalError = false
            try {
                val format = buildFormat(w.coerceAtLeast(16), h.coerceAtLeast(16))
                val mc = MediaCodec.createDecoderByType(MediaFormat.MIMETYPE_VIDEO_AVC)
                mc.configure(format, surface, null, 0)
                mc.start()
                codec = mc
                csdConfigured = cachedSps != null && cachedPps != null
                sawKeyFrameSinceReset = false
                running.set(true)
            } catch (e: Exception) {
                hasFatalError = true
                Log.e(TAG, "Failed to start MediaCodec (${w}x${h})", e)
                releaseLocked()
            }
        }
    }

    fun decode(nalData: ByteArray, isIdr: Boolean) {
        if (nalData.isEmpty() || released.get()) return

        synchronized(codecLock) {
            if (released.get() || !isSurfaceReady()) {
                releaseLocked()
                return
            }

            if (codec == null || !running.get()) {
                start(width, height)
            }
            val activeCodec = codec ?: return

            try {
                updateCsdCacheFromAnnexB(nalData)

                val hasSpsPpsInPacket = hasAnnexBCsd(nalData)
                val effectiveIdr = isIdr || hasIdrNal(nalData)

                if (!csdConfigured && cachedSps != null && cachedPps != null) {
                    val csdBundle = buildAnnexBCsdBundle(cachedSps!!, cachedPps!!)
                    if (queueRawBuffer(activeCodec, csdBundle, MediaCodec.BUFFER_FLAG_CODEC_CONFIG)) {
                        csdConfigured = true
                    }
                }

                if (!sawKeyFrameSinceReset && !effectiveIdr && !hasSpsPpsInPacket) {
                    drainOutputLocked(activeCodec)
                    return
                }

                val flags = when {
                    effectiveIdr -> {
                        sawKeyFrameSinceReset = true
                        if (hasSpsPpsInPacket) csdConfigured = true
                        MediaCodec.BUFFER_FLAG_KEY_FRAME
                    }
                    hasSpsPpsInPacket -> MediaCodec.BUFFER_FLAG_CODEC_CONFIG
                    else -> 0
                }

                if (!queueRawBuffer(activeCodec, nalData, flags) && nalData.size > 256_000) {
                    start(width, height)
                    val restarted = codec ?: return
                    if (cachedSps != null && cachedPps != null) {
                        val csdBundle = buildAnnexBCsdBundle(cachedSps!!, cachedPps!!)
                        queueRawBuffer(restarted, csdBundle, MediaCodec.BUFFER_FLAG_CODEC_CONFIG)
                    }
                    queueRawBuffer(restarted, nalData, MediaCodec.BUFFER_FLAG_KEY_FRAME)
                }

                drainOutputLocked(codec ?: return)
            } catch (e: Exception) {
                Log.e(TAG, "Decode error, recovering codec", e)
                csdConfigured = false
                sawKeyFrameSinceReset = false
                start(width, height)
            }
        }
    }

    private fun queueRawBuffer(mc: MediaCodec, data: ByteArray, flags: Int): Boolean {
        val inIdx = mc.dequeueInputBuffer(10_000)
        if (inIdx < 0) return false
        val inputBuffer = mc.getInputBuffer(inIdx) ?: return false
        if (inputBuffer.capacity() < data.size) {
            Log.w(TAG, "Input buffer too small: cap=${inputBuffer.capacity()}, size=${data.size}")
            return false
        }
        inputBuffer.clear()
        inputBuffer.put(data)
        val ptsUs = System.nanoTime() / 1_000L
        mc.queueInputBuffer(inIdx, 0, data.size, ptsUs, flags)
        return true
    }

    fun flush() {
        synchronized(codecLock) {
            if (released.get()) return
            val mc = codec ?: return
            if (!running.get()) return
            try {
                mc.flush()
                csdConfigured = false
                sawKeyFrameSinceReset = false
            } catch (e: Exception) {
                Log.w(TAG, "Flush failed, restarting codec", e)
                start(width, height)
            }
        }
    }

    fun release() {
        released.set(true)
        synchronized(codecLock) {
            releaseLocked()
        }
    }

    private fun drainOutputLocked(mc: MediaCodec) {
        val info = MediaCodec.BufferInfo()
        var steps = 0
        while (steps < 64) {
            val outIdx = mc.dequeueOutputBuffer(info, 0)
            when {
                outIdx >= 0 -> {
                    val shouldRender = info.size > 0 &&
                        (info.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0 &&
                        isSurfaceReady()
                    mc.releaseOutputBuffer(outIdx, shouldRender)
                    if (shouldRender) {
                        renderedFramesCounter.incrementAndGet()
                    }
                }
                outIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                    outputFormat = mc.outputFormat
                    Log.d(TAG, "Output format changed: $outputFormat")
                }
                else -> return
            }
            steps++
        }
    }

    private fun updateCsdCacheFromAnnexB(data: ByteArray) {
        val nals = splitAnnexBNals(data)
        for (nal in nals) {
            if (nal.isEmpty()) continue
            when (nal[0].toInt() and 0x1F) {
                7 -> cachedSps = prependStartCode(nal)
                8 -> cachedPps = prependStartCode(nal)
            }
        }
    }

    private fun hasIdrNal(data: ByteArray): Boolean {
        return splitAnnexBNals(data).any { it.isNotEmpty() && (it[0].toInt() and 0x1F) == 5 }
    }

    private fun hasAnnexBCsd(data: ByteArray): Boolean {
        var foundSps = false
        var foundPps = false
        for (nal in splitAnnexBNals(data)) {
            if (nal.isEmpty()) continue
            when (nal[0].toInt() and 0x1F) {
                7 -> foundSps = true
                8 -> foundPps = true
            }
            if (foundSps && foundPps) return true
        }
        return false
    }

    private fun prependStartCode(nalPayload: ByteArray): ByteArray {
        val out = ByteArrayOutputStream(4 + nalPayload.size)
        out.write(byteArrayOf(0, 0, 0, 1))
        out.write(nalPayload)
        return out.toByteArray()
    }

    private fun buildAnnexBCsdBundle(sps: ByteArray, pps: ByteArray): ByteArray {
        val out = ByteArrayOutputStream(sps.size + pps.size)
        out.write(sps)
        out.write(pps)
        return out.toByteArray()
    }

    private fun splitAnnexBNals(data: ByteArray): List<ByteArray> {
        val result = ArrayList<ByteArray>()
        val starts = ArrayList<Int>()
        val startLens = ArrayList<Int>()

        var i = 0
        while (i + 3 < data.size) {
            if (data[i] == 0.toByte() && data[i + 1] == 0.toByte()) {
                if (data[i + 2] == 1.toByte()) {
                    starts.add(i + 3)
                    startLens.add(3)
                    i += 3
                    continue
                } else if (i + 4 < data.size && data[i + 2] == 0.toByte() && data[i + 3] == 1.toByte()) {
                    starts.add(i + 4)
                    startLens.add(4)
                    i += 4
                    continue
                }
            }
            i++
        }

        if (starts.isEmpty()) return emptyList()

        for (idx in starts.indices) {
            val start = starts[idx]
            val end = if (idx + 1 < starts.size) starts[idx + 1] - startLens[idx + 1] else data.size
            if (end > start) result.add(data.copyOfRange(start, end))
        }
        return result
    }

    private fun releaseLocked() {
        running.set(false)
        val mc = codec
        codec = null
        outputFormat = null
        csdConfigured = false
        sawKeyFrameSinceReset = false
        if (mc != null) {
            try { mc.stop() } catch (_: Exception) {}
            try { mc.release() } catch (_: Exception) {}
        }
    }

    companion object {
        private const val TAG = "H264Decoder"
    }
}
