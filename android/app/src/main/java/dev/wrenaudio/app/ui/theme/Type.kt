package dev.wrenaudio.app.ui.theme

import androidx.compose.material3.Typography
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.sp

object WrenType {
    val display = style(34, 40, FontWeight.Bold, -1f)
    val status = style(30, 36, FontWeight.SemiBold, -0.6f)
    val title = style(17, 22, FontWeight.SemiBold, -0.2f)
    val body = style(15, 21, FontWeight.Normal)
    val caption = style(13, 18, FontWeight.Medium)
    val telemetry = style(13, 18, FontWeight.Medium)
    val button = style(16, 20, FontWeight.SemiBold)

    private fun style(size: Int, line: Int, weight: FontWeight, tracking: Float = 0f) = TextStyle(
        fontFamily = FontFamily.Default,
        fontSize = size.sp,
        lineHeight = line.sp,
        fontWeight = weight,
        letterSpacing = tracking.sp,
        fontFeatureSettings = "tnum",
    )
}

internal val WrenTypography = Typography(
    displayLarge = WrenType.display,
    displayMedium = WrenType.display,
    displaySmall = WrenType.display,
    headlineLarge = WrenType.status,
    headlineMedium = WrenType.status,
    headlineSmall = WrenType.title,
    titleLarge = WrenType.title,
    titleMedium = WrenType.title,
    titleSmall = WrenType.title,
    bodyLarge = WrenType.body,
    bodyMedium = WrenType.body,
    bodySmall = WrenType.caption,
    labelLarge = WrenType.button,
    labelMedium = WrenType.caption,
    labelSmall = WrenType.caption,
)
