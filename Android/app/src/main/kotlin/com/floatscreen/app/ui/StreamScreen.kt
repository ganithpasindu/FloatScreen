package com.floatscreen.app.ui

import android.app.Activity
import android.content.pm.ActivityInfo
import android.graphics.PorterDuff
import android.graphics.PorterDuffColorFilter
import android.os.Build
import android.view.MotionEvent
import android.view.SurfaceHolder
import android.view.SurfaceView
import android.view.WindowManager
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableLongStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import com.airbnb.lottie.LottieProperty
import com.airbnb.lottie.compose.LottieAnimation
import com.airbnb.lottie.compose.LottieCompositionSpec
import com.airbnb.lottie.compose.LottieConstants
import com.airbnb.lottie.compose.animateLottieCompositionAsState
import com.airbnb.lottie.compose.rememberLottieComposition
import com.airbnb.lottie.compose.rememberLottieDynamicProperties
import com.airbnb.lottie.compose.rememberLottieDynamicProperty
import com.floatscreen.app.ClientUiState
import com.floatscreen.app.FloatScreenClient
import com.floatscreen.app.H264Decoder
import com.floatscreen.app.PhoneCommand
import com.floatscreen.app.R
import kotlinx.coroutines.delay
import java.util.Locale

private fun formatBitrate(kbps: Int): String {
    val safeKbps = kbps.coerceAtLeast(0)
    return if (safeKbps >= 1000) {
        val mbps = safeKbps / 1000.0
        String.format(Locale.US, "%.1f MB/s", mbps)
    } else {
        "$safeKbps KB/s"
    }
}

@Composable
fun StreamScreen(
    state: ClientUiState,
    client: FloatScreenClient,
    useFullRange: Boolean,
    showStatsHud: Boolean = true,
    onDecoderReady: (H264Decoder?) -> Unit
) {
    val activity = LocalContext.current as? Activity
    val scheme = MaterialTheme.colorScheme

    val latestWidth by rememberUpdatedState(state.activeWidth)
    val latestHeight by rememberUpdatedState(state.activeHeight)
    val latestDisplay by rememberUpdatedState(state.activeDisplay)

    var sessionStartFrames by remember(state.activeDisplay) {
        mutableLongStateOf(state.framesDecoded)
    }
    var hasDecodedInSession by remember(state.activeDisplay) {
        mutableLongStateOf(0L)
    }
    var waitedTooLongForKeyFrame by remember(state.activeDisplay) {
        mutableLongStateOf(0L)
    }

    LaunchedEffect(state.framesDecoded, state.activeDisplay) {
        if (state.framesDecoded < sessionStartFrames) {
            sessionStartFrames = state.framesDecoded
        }
        hasDecodedInSession = (state.framesDecoded - sessionStartFrames).coerceAtLeast(0L)
    }

    val showLoadingOverlay = hasDecodedInSession == 0L

    LaunchedEffect(showLoadingOverlay, state.activeDisplay) {
        waitedTooLongForKeyFrame = 0L
        if (!showLoadingOverlay) return@LaunchedEffect
        var elapsed = 0L
        while (elapsed < 12_000L) {
            delay(1_000L)
            elapsed += 1_000L
            waitedTooLongForKeyFrame = elapsed
            if (elapsed == 2_000L || elapsed == 6_000L) {
                client.requestIdrNow(reason = "wait_keyframe")
            }
        }
    }

    val composition by rememberLottieComposition(LottieCompositionSpec.RawRes(R.raw.loading_stream))
    val progress by animateLottieCompositionAsState(
        composition = composition,
        iterations = LottieConstants.IterateForever,
        isPlaying = showLoadingOverlay
    )

    val primaryArgb = scheme.primary.toArgb()
    val secondaryArgb = scheme.secondary.toArgb()
    val primaryFilter = remember(primaryArgb) {
        PorterDuffColorFilter(primaryArgb, PorterDuff.Mode.SRC_IN)
    }
    val secondaryFilter = remember(secondaryArgb) {
        PorterDuffColorFilter(secondaryArgb, PorterDuff.Mode.SRC_IN)
    }

    val dynamicProperties = rememberLottieDynamicProperties(
        rememberLottieDynamicProperty(LottieProperty.COLOR, primaryArgb, "**"),
        rememberLottieDynamicProperty(LottieProperty.STROKE_COLOR, secondaryArgb, "**"),
        rememberLottieDynamicProperty(LottieProperty.COLOR_FILTER, primaryFilter, "**"),
        rememberLottieDynamicProperty(LottieProperty.COLOR, secondaryArgb, "small_cycle", "**"),
        rememberLottieDynamicProperty(LottieProperty.COLOR_FILTER, secondaryFilter, "small_cycle", "**"),
        rememberLottieDynamicProperty(LottieProperty.COLOR, secondaryArgb, "cycle2", "**"),
        rememberLottieDynamicProperty(LottieProperty.COLOR_FILTER, secondaryFilter, "cycle2", "**")
    )

    LaunchedEffect(Unit) {
        activity?.let { act ->
            WindowCompat.setDecorFitsSystemWindows(act.window, false)
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                val lp = act.window.attributes
                lp.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
                act.window.attributes = lp
            }
            act.window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            act.requestedOrientation = ActivityInfo.SCREEN_ORIENTATION_SENSOR_LANDSCAPE
            val controller = WindowInsetsControllerCompat(act.window, act.window.decorView)
            controller.hide(WindowInsetsCompat.Type.systemBars())
            controller.systemBarsBehavior =
                WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }
    }

    DisposableEffect(Unit) {
        onDispose {
            client.onFrameReady = null
            activity?.let { act ->
                act.window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            }
        }
    }

    Box(
        modifier = Modifier
            .fillMaxSize()
            .background(Color.Black),
        contentAlignment = Alignment.Center
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { context ->
                SurfaceView(context).apply {
                    setZOrderOnTop(false)
                    setZOrderMediaOverlay(false)
                    var localDecoder: H264Decoder? = null
                    var lastMoveSendMs = 0L

                    holder.addCallback(object : SurfaceHolder.Callback {
                        override fun surfaceCreated(holder: SurfaceHolder) {
                            val old = localDecoder
                            localDecoder = null
                            client.onFrameReady = null
                            old?.release()

                            val created = H264Decoder(
                                surface = holder.surface,
                                width = latestWidth,
                                height = latestHeight,
                                useFullRange = useFullRange,
                                overrideColorMetadata = true
                            )
                            localDecoder = created
                            onDecoderReady(created)
                            client.onFrameReady = { frame, isIdr ->
                                created.decode(frame, isIdr)
                            }
                            latestDisplay?.let {
                                client.sendCommand(
                                    PhoneCommand.Idr(name = it, reason = "surface_ready"),
                                    reliable = false
                                )
                            }
                        }

                        override fun surfaceChanged(
                            holder: SurfaceHolder,
                            format: Int,
                            w: Int,
                            h: Int
                        ) {
                            localDecoder?.reconfigure(latestWidth, latestHeight)
                        }

                        override fun surfaceDestroyed(holder: SurfaceHolder) {
                            val old = localDecoder
                            localDecoder = null
                            client.onFrameReady = null
                            onDecoderReady(null)
                            old?.release()
                        }
                    })

                    setOnTouchListener { v, event ->
                        val x = (event.x / v.width.coerceAtLeast(1)).coerceIn(0f, 1f)
                        val y = (event.y / v.height.coerceAtLeast(1)).coerceIn(0f, 1f)
                        val action = when (event.actionMasked) {
                            MotionEvent.ACTION_DOWN -> "down"
                            MotionEvent.ACTION_MOVE -> {
                                val now = System.currentTimeMillis()
                                if (now - lastMoveSendMs < 16L) return@setOnTouchListener true
                                lastMoveSendMs = now
                                "move"
                            }
                            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                                if (event.actionMasked == MotionEvent.ACTION_UP) performClick()
                                "up"
                            }
                            else -> return@setOnTouchListener false
                        }
                        client.sendCommand(PhoneCommand.Touch(x, y, action), reliable = false)
                        true
                    }
                }
            }
        )

        if (showStatsHud) {
            val rttText = state.rttMs?.let { "~${it} ms" } ?: "-- ms"
            Surface(
                shape = RoundedCornerShape(999.dp),
                color = scheme.surface.copy(alpha = 0.52f),
                modifier = Modifier
                    .align(Alignment.TopCenter)
                    .statusBarsPadding()
                    .padding(top = 10.dp)
            ) {
                Row(
                    modifier = Modifier.padding(horizontal = 14.dp, vertical = 6.dp),
                    horizontalArrangement = Arrangement.spacedBy(10.dp),
                    verticalAlignment = Alignment.CenterVertically
                ) {
                    Text(
                        text = "${state.fps} FPS",
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = scheme.primary
                    )
                    Text(
                        text = "•",
                        style = MaterialTheme.typography.labelMedium,
                        color = scheme.onSurface.copy(alpha = 0.5f)
                    )
                    Text(
                        text = rttText,
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.Medium,
                        color = scheme.onSurface
                    )
                    Text(
                        text = "•",
                        style = MaterialTheme.typography.labelMedium,
                        color = scheme.onSurface.copy(alpha = 0.5f)
                    )
                    Text(
                        text = formatBitrate(state.kbps),
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.Medium,
                        color = scheme.secondary
                    )
                }
            }
        }

        AnimatedVisibility(
            visible = showLoadingOverlay,
            enter = fadeIn(),
            exit = fadeOut()
        ) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .background(scheme.background.copy(alpha = 0.90f)),
                contentAlignment = Alignment.Center
            ) {
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    verticalArrangement = Arrangement.spacedBy(12.dp),
                    modifier = Modifier.padding(24.dp)
                ) {
                    if (composition != null) {
                        LottieAnimation(
                            composition = composition,
                            progress = { progress },
                            dynamicProperties = dynamicProperties,
                            modifier = Modifier.size(140.dp)
                        )
                    } else {
                        CircularProgressIndicator(
                            color = scheme.primary,
                            trackColor = scheme.primaryContainer,
                            modifier = Modifier.size(48.dp)
                        )
                    }

                    Text(
                        text = if (state.helloAcked) "Waiting for keyframe..." else "Connecting to PC...",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.SemiBold,
                        color = scheme.onBackground
                    )
                    Text(
                        text = state.activeDisplay ?: "Waiting for display",
                        style = MaterialTheme.typography.bodySmall,
                        color = scheme.onSurfaceVariant
                    )

                    if (waitedTooLongForKeyFrame >= 3_000L) {
                        Text(
                            text = "Black frame? Open the display or tap Request IDR to resync.",
                            style = MaterialTheme.typography.bodySmall,
                            color = scheme.onSurfaceVariant
                        )
                        Button(
                            onClick = { client.requestIdrNow(reason = "user_retry") },
                            colors = ButtonDefaults.buttonColors(
                                containerColor = scheme.primary,
                                contentColor = scheme.onPrimary
                            )
                        ) {
                            Text("Request IDR")
                        }
                    }
                }
            }
        }
    }
}
