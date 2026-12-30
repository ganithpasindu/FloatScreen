package com.floatscreen.app

import android.os.Build
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asSharedFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.serialization.json.Json
import java.io.ByteArrayOutputStream
import java.net.DatagramPacket
import java.net.DatagramSocket
import java.net.InetAddress
import java.nio.ByteBuffer
import java.nio.ByteOrder
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicLong

data class ClientUiState(
    val connected: Boolean = false,
    val helloAcked: Boolean = false,
    val statusText: String = "Disconnected",
    val displays: List<DisplaySummary> = emptyList(),
    val activeDisplay: String? = null,
    val activeWidth: Int = 1280,
    val activeHeight: Int = 720,
    val framesDecoded: Long = 0,
    val idrRequests: Long = 0,
    val remoteStreaming: Boolean = false,
    val fps: Int = 0,
    val rttMs: Long? = null,
    val kbps: Int = 0
)

class FloatScreenClient(
    private val clientId: Byte = 1
) {
    private val json = Json {
        ignoreUnknownKeys = true
        classDiscriminator = "type"
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val frameLock = Any()

    @Volatile private var socket: DatagramSocket? = null
    @Volatile private var serverAddr: InetAddress? = null
    @Volatile private var serverPort: Int = 5000
    private var recvJob: Job? = null
    private var pingJob: Job? = null
    private var statsJob: Job? = null

    @Volatile private var lastPeerMs: Long = 0L
    @Volatile private var lastFrameMs: Long = 0L
    @Volatile private var lastPingSentMs: Long = 0L
    @Volatile private var streamTimeoutTriggered = false

    private val frameCounter = AtomicLong(0L)
    private val byteCounter = AtomicLong(0L)

    private val nextSeq = AtomicInteger(1)
    private val pendingAck = ConcurrentHashMap<Int, Pair<ByteArray, Int>>()

    private val _state = MutableStateFlow(ClientUiState())
    val state = _state.asStateFlow()

    private val _externalFinishEvent = MutableSharedFlow<Unit>(extraBufferCapacity = 1)
    val externalFinishEvent = _externalFinishEvent.asSharedFlow()

    @Volatile var onFrameReady: ((ByteArray, Boolean) -> Unit)? = null
    @Volatile var onConnectFailed: (() -> Unit)? = null
    @Volatile var onRemoteStreamStart: ((DisplaySummary) -> Unit)? = null
    @Volatile var onRemoteStreamStop: ((String?) -> Unit)? = null
    @Volatile var onForceExitStream: ((String) -> Unit)? = null

    private var curFrameId = -1
    private var lastCompletedFrameId = -1
    private var curTotalChunks = 0
    private var curIsIdr = false
    private val curChunks = HashMap<Int, ByteArray>()

    @Volatile private var lastIdrReqMs = 0L

    fun requestExternalFinish() {
        _externalFinishEvent.tryEmit(Unit)
    }

    fun requestIdrNow(reason: String = "manual") {
        val name = _state.value.activeDisplay ?: return
        sendCommand(PhoneCommand.Idr(name = name, reason = reason), reliable = false)
        _state.update { it.copy(idrRequests = it.idrRequests + 1) }
    }

    fun connect(ip: String, port: Int, autoFallbackOnFail: Boolean = false) {
        val cleanIp = ip.trim()
        if (cleanIp.isEmpty() || port !in 1..65535) return
        disconnect()
        scope.launch {
            runCatching {
                val addr = InetAddress.getByName(cleanIp)
                val sock = DatagramSocket().apply {
                    receiveBufferSize = 4 * 1024 * 1024
                    soTimeout = 1_000
                }
                socket = sock
                serverAddr = addr
                serverPort = port

                val now = System.currentTimeMillis()
                lastPeerMs = now
                lastFrameMs = now
                lastPingSentMs = 0L
                streamTimeoutTriggered = false
                frameCounter.set(0L)
                byteCounter.set(0L)

                _state.update {
                    it.copy(
                        connected = true,
                        helloAcked = false,
                        remoteStreaming = false,
                        fps = 0,
                        rttMs = null,
                        kbps = 0,
                        statusText = "Connecting to $cleanIp:$port..."
                    )
                }

                startRecvLoop(sock)
                startPingAndRetryLoop(autoFallbackOnFail)
                startStatsLoop()

                sendCommand(PhoneCommand.Hello(device = Build.MODEL, udp_port = sock.localPort), reliable = true)
                sendCommand(PhoneCommand.ListDisplays, reliable = true)
            }.onFailure {
                _state.update { s ->
                    s.copy(
                        connected = false,
                        helloAcked = false,
                        remoteStreaming = false,
                        fps = 0,
                        rttMs = null,
                        kbps = 0,
                        statusText = "Connect failed: ${it.message}"
                    )
                }
                if (autoFallbackOnFail) onConnectFailed?.invoke()
            }
        }
    }

    fun disconnect() {
        recvJob?.cancel()
        pingJob?.cancel()
        statsJob?.cancel()
        val sock = socket
        socket = null
        runCatching { sock?.close() }
        pendingAck.clear()
        synchronized(frameLock) {
            curFrameId = -1
            lastCompletedFrameId = -1
            curTotalChunks = 0
            curIsIdr = false
            curChunks.clear()
        }
        lastPingSentMs = 0L
        streamTimeoutTriggered = false
        frameCounter.set(0L)
        byteCounter.set(0L)
        _state.update { ClientUiState(statusText = "Disconnected") }
    }

    fun release() {
        disconnect()
        scope.cancel()
    }

    fun sendCommand(cmd: PhoneCommand, reliable: Boolean = true) {
        val sock = socket ?: return
        val addr = serverAddr ?: return
        val port = serverPort
        if (sock.isClosed) return

        val seq = nextSeq.getAndIncrement()
        val payload = json.encodeToString(PhoneCommand.serializer(), cmd).toByteArray(Charsets.UTF_8)
        val pkt = WireHeader(
            magic = WireConst.MAGIC,
            msgType = WireConst.MSG_TYPE_MSG,
            clientId = clientId,
            seqOrFrame = seq,
            partOrTotal = payload.size
        ).encode(payload)

        if (reliable) {
            pendingAck[seq] = pkt to 4
        }
        scope.launch {
            if (!sock.isClosed) {
                runCatching { sock.send(DatagramPacket(pkt, pkt.size, addr, port)) }
            }
        }
    }

    private fun sendAck(seq: Int) {
        val sock = socket ?: return
        val addr = serverAddr ?: return
        val port = serverPort
        if (sock.isClosed) return

        val payload = ByteBuffer.allocate(4).order(ByteOrder.LITTLE_ENDIAN).putInt(seq).array()
        val pkt = WireHeader(
            magic = WireConst.MAGIC,
            msgType = WireConst.MSG_TYPE_ACK,
            clientId = clientId,
            seqOrFrame = seq,
            partOrTotal = payload.size
        ).encode(payload)
        runCatching { sock.send(DatagramPacket(pkt, pkt.size, addr, port)) }
    }

    private fun startStatsLoop() {
        statsJob?.cancel()
        statsJob = scope.launch {
            while (isActive) {
                delay(1_000L)
                val frames = frameCounter.getAndSet(0L).toInt()
                val bytes = byteCounter.getAndSet(0L)
                val kbps = ((bytes * 8L) / 1000L).toInt().coerceAtLeast(0)
                _state.update { it.copy(fps = frames, kbps = kbps) }
            }
        }
    }

    private fun startPingAndRetryLoop(autoFallbackOnFail: Boolean) {
        pingJob = scope.launch {
            var ticks = 0
            var fallbackTriggered = false
            while (isActive) {
                delay(200)
                val sock = socket ?: break
                val addr = serverAddr ?: break
                val port = serverPort
                if (sock.isClosed) break

                val snapshot = pendingAck.entries.toList()
                for ((seq, entry) in snapshot) {
                    if (!pendingAck.containsKey(seq)) continue
                    val (pkt, left) = entry
                    if (left > 0) {
                        runCatching { sock.send(DatagramPacket(pkt, pkt.size, addr, port)) }
                        pendingAck.computeIfPresent(seq) { _, cur -> cur.first to (cur.second - 1) }
                    } else {
                        pendingAck.remove(seq)
                    }
                }

                ticks++
                if (ticks >= 5) {
                    ticks = 0
                    val ping = WireHeader(
                        magic = WireConst.MAGIC,
                        msgType = WireConst.MSG_TYPE_PING,
                        clientId = clientId,
                        seqOrFrame = 0,
                        partOrTotal = 0
                    ).encode()
                    lastPingSentMs = System.currentTimeMillis()
                    runCatching { sock.send(DatagramPacket(ping, ping.size, addr, port)) }
                }

                val now = System.currentTimeMillis()
                val elapsed = now - lastPeerMs

                if (!_state.value.helloAcked && elapsed > 3000L && autoFallbackOnFail && !fallbackTriggered) {
                    fallbackTriggered = true
                    _state.update { it.copy(statusText = "Saved IP unreachable, scanning mDNS...") }
                    onConnectFailed?.invoke()
                }

                val peerDead = _state.value.helloAcked && (elapsed > 5000L)
                if (_state.value.remoteStreaming && peerDead && !streamTimeoutTriggered) {
                    streamTimeoutTriggered = true
                    _state.update {
                        it.copy(
                            connected = false,
                            helloAcked = false,
                            remoteStreaming = false,
                            fps = 0,
                            kbps = 0,
                            statusText = "PC disconnected / crashed"
                        )
                    }
                    onForceExitStream?.invoke("PC disconnected / crashed")
                }
            }
        }
    }

    private fun recordPingRttIfPending() {
        val sent = lastPingSentMs
        if (sent > 0L) {
            val now = System.currentTimeMillis()
            val rtt = (now - sent).coerceIn(1L, 9_999L)
            lastPingSentMs = 0L
            _state.update { it.copy(rttMs = rtt) }
        }
    }

    private fun startRecvLoop(sock: DatagramSocket) {
        recvJob = scope.launch {
            val buf = ByteArray(65535)
            val dp = DatagramPacket(buf, buf.size)
            while (isActive && !sock.isClosed) {
                runCatching {
                    sock.receive(dp)
                    val hdr = WireHeader.decode(dp.data, dp.length) ?: return@runCatching
                    val payloadLen = dp.length - WireConst.HEADER_LEN
                    if (payloadLen < 0) return@runCatching

                    when (hdr.msgType) {
                        WireConst.MSG_TYPE_ACK -> {
                            lastPeerMs = System.currentTimeMillis()
                            if (hdr.seqOrFrame == 0) {
                                recordPingRttIfPending()
                            } else {
                                pendingAck.remove(hdr.seqOrFrame)
                            }
                        }
                        WireConst.MSG_TYPE_MSG -> {
                            lastPeerMs = System.currentTimeMillis()
                            sendAck(hdr.seqOrFrame)
                            val text = String(dp.data, WireConst.HEADER_LEN, payloadLen, Charsets.UTF_8)
                            handlePcEvent(text)
                        }
                        WireConst.MSG_TYPE_FRAME -> {
                            val now = System.currentTimeMillis()
                            lastFrameMs = now
                            lastPeerMs = now
                            byteCounter.addAndGet(payloadLen.toLong())
                            val chunk = dp.data.copyOfRange(WireConst.HEADER_LEN, dp.length)
                            handleFrameChunk(hdr.seqOrFrame, hdr.partOrTotal, chunk)
                        }
                        WireConst.MSG_TYPE_PING -> {
                            lastPeerMs = System.currentTimeMillis()
                            recordPingRttIfPending()
                        }
                    }
                }
            }
        }
    }

    private fun handlePcEvent(rawJson: String) {
        runCatching {
            when (val ev = json.decodeFromString(PcEvent.serializer(), rawJson)) {
                is PcEvent.HelloAck -> {
                    _state.update {
                        it.copy(
                            connected = true,
                            helloAcked = ev.ok,
                            statusText = if (ev.ok) "Connected (ID ${ev.client_id})" else "Hello rejected"
                        )
                    }
                }
                is PcEvent.Status -> {
                    _state.update { it.copy(statusText = "${ev.action}:${ev.message}") }
                    if (ev.action in listOf("add", "remove", "on", "off", "update")) {
                        sendCommand(PhoneCommand.ListDisplays, reliable = true)
                    }
                }
                is PcEvent.Displays -> {
                    _state.update { s ->
                        val activeName = s.activeDisplay
                        val matchedActive = activeName?.let { n -> ev.items.firstOrNull { it.name == n } }
                        s.copy(
                            displays = ev.items,
                            activeWidth = matchedActive?.width ?: s.activeWidth,
                            activeHeight = matchedActive?.height ?: s.activeHeight
                        )
                    }
                }
                is PcEvent.StreamStarted -> {
                    streamTimeoutTriggered = false
                    lastFrameMs = System.currentTimeMillis()
                    val matched = _state.value.displays.firstOrNull { it.name == ev.name }
                        ?: DisplaySummary(
                            slot = 0,
                            name = ev.name,
                            width = ev.width ?: _state.value.activeWidth,
                            height = ev.height ?: _state.value.activeHeight,
                            fps = ev.fps ?: 60,
                            active = true,
                            powered_on = true,
                            frames = 0
                        )
                    _state.update {
                        it.copy(
                            activeDisplay = matched.name,
                            activeWidth = ev.width ?: matched.width,
                            activeHeight = ev.height ?: matched.height,
                            remoteStreaming = true,
                            statusText = "Streaming ${matched.name}"
                        )
                    }
                    onRemoteStreamStart?.invoke(matched)
                }
                is PcEvent.StreamStopped -> {
                    _state.update {
                        it.copy(
                            remoteStreaming = false,
                            fps = 0,
                            kbps = 0,
                            statusText = ev.reason?.let { r -> "Stopped: $r" } ?: "Stream stopped by PC"
                        )
                    }
                    onRemoteStreamStop?.invoke(ev.name)
                }
                is PcEvent.PeerCrashed -> {
                    streamTimeoutTriggered = true
                    _state.update {
                        it.copy(
                            connected = false,
                            helloAcked = false,
                            remoteStreaming = false,
                            fps = 0,
                            kbps = 0,
                            statusText = "PC crashed: ${ev.message ?: "unknown"}"
                        )
                    }
                    onForceExitStream?.invoke("PC crashed")
                }
            }
        }
    }

    private fun handleFrameChunk(frameId: Int, partOrTotal: Int, payload: ByteArray) {
        val chunkIdx = (partOrTotal ushr 16) and 0xFFFF
        val totalChunks = partOrTotal and 0x7FFF
        val isIdr = (partOrTotal and WireConst.FRAME_FLAG_IDR) != 0
        if (totalChunks <= 0 || chunkIdx >= totalChunks) return

        var assembled: Pair<ByteArray, Boolean>? = null
        var idrReason: String? = null

        synchronized(frameLock) {
            if (frameId != curFrameId) {
                if (curFrameId != -1 && curChunks.size < curTotalChunks && !isIdr) {
                    idrReason = "chunk_missing"
                } else if (lastCompletedFrameId != -1 && frameId != lastCompletedFrameId + 1 && !isIdr) {
                    idrReason = "frame_gap"
                }
                curFrameId = frameId
                curTotalChunks = totalChunks
                curIsIdr = isIdr
                curChunks.clear()
            } else if (isIdr) {
                curIsIdr = true
            }

            curChunks[chunkIdx] = payload

            if (curTotalChunks > 0 && curChunks.size == curTotalChunks) {
                val out = ByteArrayOutputStream(curTotalChunks * 1200)
                for (i in 0 until curTotalChunks) {
                    val part = curChunks[i]
                    if (part == null) {
                        curChunks.clear()
                        curFrameId = -1
                        curTotalChunks = 0
                        curIsIdr = false
                        idrReason = "missing_part"
                        break
                    }
                    out.write(part)
                }
                if (idrReason == null) {
                    assembled = out.toByteArray() to curIsIdr
                    lastCompletedFrameId = frameId
                    curChunks.clear()
                    curFrameId = -1
                    curTotalChunks = 0
                    curIsIdr = false
                }
            }
        }

        idrReason?.let { requestIdrSafe(it) }

        val (fullFrame, frameIsIdr) = assembled ?: return
        frameCounter.incrementAndGet()
        onFrameReady?.invoke(fullFrame, frameIsIdr)
        _state.update { it.copy(framesDecoded = it.framesDecoded + 1) }
    }

    private fun requestIdrSafe(reason: String) {
        val name = _state.value.activeDisplay ?: return
        val now = System.currentTimeMillis()
        if (now - lastIdrReqMs < 350L) return
        lastIdrReqMs = now
        sendCommand(PhoneCommand.Idr(name = name, reason = reason), reliable = false)
        _state.update { it.copy(idrRequests = it.idrRequests + 1) }
    }

    fun setActiveDisplay(summary: DisplaySummary?) {
        _state.update {
            it.copy(
                activeDisplay = summary?.name,
                activeWidth = summary?.width ?: 1280,
                activeHeight = summary?.height ?: 720
            )
        }
    }

    fun setRemoteStreaming(streaming: Boolean) {
        _state.update { it.copy(remoteStreaming = streaming) }
    }

    companion object {
        @Volatile
        private var sharedInstance: FloatScreenClient? = null

        fun shared(): FloatScreenClient {
            return sharedInstance ?: synchronized(this) {
                sharedInstance ?: FloatScreenClient().also { sharedInstance = it }
            }
        }
    }
}
