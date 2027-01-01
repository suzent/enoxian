package com.enoxian.app

import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Shapes
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.unit.dp

// The web app's palette (frontend/src/styles/globals.css): ink on near-white,
// and colour only where it says something.
private val light = lightColorScheme(
    primary = Color(0xFF131316),
    onPrimary = Color.White,
    primaryContainer = Color(0xFFE7E7EA),
    onPrimaryContainer = Color(0xFF131316),
    secondary = Color(0xFF6C6C76),
    secondaryContainer = Color(0xFFF1F1F3),
    onSecondaryContainer = Color(0xFF131316),
    tertiary = Color(0xFF2F8A4C),
    background = Color(0xFFF7F7F7),
    onBackground = Color(0xFF131316),
    surface = Color(0xFFF7F7F7),
    onSurface = Color(0xFF131316),
    surfaceVariant = Color(0xFFF1F1F3),
    onSurfaceVariant = Color(0xFF6C6C76),
    surfaceContainerLowest = Color.White,
    surfaceContainerLow = Color.White,
    surfaceContainer = Color.White,
    surfaceContainerHigh = Color.White,
    surfaceContainerHighest = Color(0xFFF1F1F3),
    outline = Color(0xFFD9D9DE),
    outlineVariant = Color(0xFFE7E7EA),
    error = Color(0xFFC93A32),
)

private val dark = darkColorScheme(
    primary = Color(0xFFEDEDF0),
    onPrimary = Color(0xFF131316),
    primaryContainer = Color(0xFF2E2E34),
    onPrimaryContainer = Color(0xFFEDEDF0),
    secondary = Color(0xFF9D9DA8),
    secondaryContainer = Color(0xFF26262B),
    onSecondaryContainer = Color(0xFFEDEDF0),
    tertiary = Color(0xFF58C07A),
    background = Color(0xFF0E0E10),
    onBackground = Color(0xFFEDEDF0),
    surface = Color(0xFF0E0E10),
    onSurface = Color(0xFFEDEDF0),
    surfaceVariant = Color(0xFF26262B),
    onSurfaceVariant = Color(0xFF9D9DA8),
    surfaceContainerLowest = Color(0xFF17171A),
    surfaceContainerLow = Color(0xFF17171A),
    surfaceContainer = Color(0xFF17171A),
    surfaceContainerHigh = Color(0xFF1D1D21),
    surfaceContainerHighest = Color(0xFF26262B),
    outline = Color(0xFF38383F),
    outlineVariant = Color(0xFF29292E),
    error = Color(0xFFE2574E),
)

@Composable
fun EnoxianTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = if (isSystemInDarkTheme()) dark else light,
        shapes = Shapes(
            small = RoundedCornerShape(8.dp),
            medium = RoundedCornerShape(12.dp),
            large = RoundedCornerShape(16.dp),
        ),
        content = content,
    )
}
