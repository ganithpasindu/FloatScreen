package com.floatscreen.app.ui

import android.app.Activity
import android.os.Build
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.dynamicDarkColorScheme
import androidx.compose.material3.dynamicLightColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.key
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat

private val FloatScreenDarkGreenScheme = darkColorScheme(
    primary = Color(0xFF34D399),
    onPrimary = Color(0xFF042F24),
    primaryContainer = Color(0xFF065F46),
    onPrimaryContainer = Color(0xFFD1FAE5),

    secondary = Color(0xFF4ADE80),
    onSecondary = Color(0xFF052E16),
    secondaryContainer = Color(0xFF14532D),
    onSecondaryContainer = Color(0xFFDCFCE7),

    tertiary = Color(0xFF2DD4BF),
    onTertiary = Color(0xFF042F2E),

    background = Color(0xFF07130E),
    onBackground = Color(0xFFECFDF5),

    surface = Color(0xFF0D1F17),
    onSurface = Color(0xFFECFDF5),
    surfaceVariant = Color(0xFF153024),
    onSurfaceVariant = Color(0xFFA7F3D0),

    outline = Color(0xFF2D6A4F),
    error = Color(0xFFF87171),
    onError = Color(0xFF450A0A)
)

private val FloatScreenLightGreenScheme = lightColorScheme(
    primary = Color(0xFF059669),
    onPrimary = Color(0xFFFFFFFF),
    primaryContainer = Color(0xFFD1FAE5),
    onPrimaryContainer = Color(0xFF064E3B),

    secondary = Color(0xFF16A34A),
    onSecondary = Color(0xFFFFFFFF),
    secondaryContainer = Color(0xFFDCFCE7),
    onSecondaryContainer = Color(0xFF14532D),

    tertiary = Color(0xFF0D9488),
    onTertiary = Color(0xFFFFFFFF),

    background = Color(0xFFF4FBF7),
    onBackground = Color(0xFF0B1F16),

    surface = Color(0xFFFFFFFF),
    onSurface = Color(0xFF0B1F16),
    surfaceVariant = Color(0xFFE3F4EA),
    onSurfaceVariant = Color(0xFF1F4D38),

    outline = Color(0xFF86EFAC),
    error = Color(0xFFDC2626),
    onError = Color(0xFFFFFFFF)
)

@Composable
fun FloatScreenTheme(
    darkTheme: Boolean = isSystemInDarkTheme(),
    dynamicColor: Boolean = false,
    content: @Composable () -> Unit
) {
    val context = LocalContext.current
    val useDynamic = dynamicColor && Build.VERSION.SDK_INT >= Build.VERSION_CODES.S
    val scheme = when {
        useDynamic && darkTheme -> dynamicDarkColorScheme(context)
        useDynamic -> dynamicLightColorScheme(context)
        darkTheme -> FloatScreenDarkGreenScheme
        else -> FloatScreenLightGreenScheme
    }

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = !darkTheme
                isAppearanceLightNavigationBars = !darkTheme
            }
        }
    }

    key(useDynamic, darkTheme) {
        MaterialTheme(
            colorScheme = scheme,
            content = content
        )
    }
}
