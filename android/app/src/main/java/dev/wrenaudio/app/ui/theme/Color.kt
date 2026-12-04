package dev.wrenaudio.app.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color

@Immutable
data class WrenColors(
    val background: Color,
    val surface: Color,
    val surfaceRaised: Color,
    val hairline: Color,
    val textPrimary: Color,
    val textSecondary: Color,
    val textTertiary: Color,
    val onInverse: Color,
    val live: Color,
    val liveSoft: Color,
    val danger: Color,
    val dangerSoft: Color,
    val attention: Color,
    val attentionSoft: Color,
    val isDark: Boolean,
)

internal val DarkColors = WrenColors(
    background = Color(0xFF0C0C0E),
    surface = Color(0xFF161619),
    surfaceRaised = Color(0xFF202024),
    hairline = Color.White.copy(alpha = 0.08f),
    textPrimary = Color(0xFFF4F4F5),
    textSecondary = Color(0xFF9A9AA3),
    textTertiary = Color(0xFF5E5E66),
    onInverse = Color(0xFF0C0C0E),
    live = Color(0xFF3EE0A1),
    liveSoft = Color(0xFF3EE0A1).copy(alpha = 0.14f),
    danger = Color(0xFFFF5C5C),
    dangerSoft = Color(0xFFFF5C5C).copy(alpha = 0.14f),
    attention = Color(0xFFF5B53F),
    attentionSoft = Color(0xFFF5B53F).copy(alpha = 0.14f),
    isDark = true,
)

internal val LightColors = WrenColors(
    background = Color(0xFFF6F6F4),
    surface = Color.White,
    surfaceRaised = Color(0xFFEEEEEB),
    hairline = Color.Black.copy(alpha = 0.07f),
    textPrimary = Color(0xFF111113),
    textSecondary = Color(0xFF6B6B73),
    textTertiary = Color(0xFFA0A0A8),
    onInverse = Color.White,
    live = Color(0xFF0E9F6E),
    liveSoft = Color(0xFF0E9F6E).copy(alpha = 0.12f),
    danger = Color(0xFFD93636),
    dangerSoft = Color(0xFFD93636).copy(alpha = 0.10f),
    attention = Color(0xFFB7791F),
    attentionSoft = Color(0xFFB7791F).copy(alpha = 0.12f),
    isDark = false,
)

val LocalWrenColors = staticCompositionLocalOf { DarkColors }
