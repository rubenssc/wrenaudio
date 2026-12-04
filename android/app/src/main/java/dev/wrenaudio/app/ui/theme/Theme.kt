package dev.wrenaudio.app.ui.theme

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.graphics.Color

object WrenTheme {
    val colors: WrenColors
        @Composable get() = LocalWrenColors.current
    val type: WrenType
        @Composable get() = WrenType
}

private fun WrenColors.toScheme() = (if (isDark) darkColorScheme() else lightColorScheme()).copy(
    primary = textPrimary,
    onPrimary = onInverse,
    primaryContainer = surfaceRaised,
    onPrimaryContainer = textPrimary,
    inversePrimary = onInverse,
    secondary = textSecondary,
    onSecondary = onInverse,
    secondaryContainer = surfaceRaised,
    onSecondaryContainer = textPrimary,
    tertiary = textSecondary,
    onTertiary = onInverse,
    tertiaryContainer = surfaceRaised,
    onTertiaryContainer = textPrimary,
    background = background,
    onBackground = textPrimary,
    surface = surface,
    onSurface = textPrimary,
    surfaceVariant = surfaceRaised,
    onSurfaceVariant = textSecondary,
    surfaceTint = Color.Transparent,
    surfaceBright = surface,
    surfaceDim = background,
    surfaceContainerLowest = surfaceRaised,
    surfaceContainerLow = surfaceRaised,
    surfaceContainer = surfaceRaised,
    surfaceContainerHigh = surfaceRaised,
    surfaceContainerHighest = surfaceRaised,
    inverseSurface = textPrimary,
    inverseOnSurface = onInverse,
    outline = hairline,
    outlineVariant = hairline,
    error = danger,
    onError = onInverse,
    errorContainer = dangerSoft,
    onErrorContainer = danger,
)

private val DarkScheme = DarkColors.toScheme()
private val LightScheme = LightColors.toScheme()

@Composable
fun WrenAudioTheme(darkTheme: Boolean = isSystemInDarkTheme(), content: @Composable () -> Unit) {
    CompositionLocalProvider(LocalWrenColors provides if (darkTheme) DarkColors else LightColors) {
        MaterialTheme(
            colorScheme = if (darkTheme) DarkScheme else LightScheme,
            typography = WrenTypography,
            content = content,
        )
    }
}
