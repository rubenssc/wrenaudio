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
    hairline = Color.White.copy(alpha = 0.09f),
    textPrimary = Color(0xFFF4F4F5),
    textSecondary = Color(0xFFA6A6B0),
    textTertiary = Color(0xFF84848F),
    onInverse = Color(0xFF0C0C0E),
    live = Color(0xFF3EE0A1),
    liveSoft = Color(0xFF3EE0A1).copy(alpha = 0.14f),
    danger = Color(0xFFFF6666),
    dangerSoft = Color(0xFFFF6666).copy(alpha = 0.15f),
    attention = Color(0xFFF5B53F),
    attentionSoft = Color(0xFFF5B53F).copy(alpha = 0.14f),
    isDark = true,
)

internal val LightColors = WrenColors(
    background = Color(0xFFF6F6F4),
    surface = Color.White,
    surfaceRaised = Color(0xFFEEEEEB),
    hairline = Color.Black.copy(alpha = 0.08f),
    textPrimary = Color(0xFF111113),
    textSecondary = Color(0xFF52525B),
    textTertiary = Color(0xFF66666F),
    onInverse = Color.White,
    live = Color(0xFF0A7A54),
    liveSoft = Color(0xFF0A7A54).copy(alpha = 0.12f),
    danger = Color(0xFFC42525),
    dangerSoft = Color(0xFFC42525).copy(alpha = 0.11f),
    attention = Color(0xFF945E0E),
    attentionSoft = Color(0xFF945E0E).copy(alpha = 0.12f),
    isDark = false,
)

val LocalWrenColors = staticCompositionLocalOf { DarkColors }
