package tech.vannevar.fullapp

import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Typography
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * Dark, high-contrast full-app design tokens tuned for OLED readability
 * and 100%-viewport chat and decision flows with zero reader-view chrome.
 */
object FullAppColors {
    val Background = Color(0xFF0F1012)
    val Surface = Color(0xFF17191C)
    val SurfaceElevated = Color(0xFF1F2227)
    val SurfacePressed = Color(0xFF282C33)
    val SurfaceChip = Color(0xFF24272D)
    val Border = Color(0xFF2D3138)
    val BorderSubtle = Color(0xFF23262C)

    val TextPrimary = Color(0xFFF3F4F6)
    val TextSecondary = Color(0xFF9CA3AF)
    val TextTertiary = Color(0xFF6B7280)

    val Accent = Color(0xFF60A5FA)
    val NeedsYou = Color(0xFFF59E0B)
    val NeedsYouBg = Color(0xFF2E2210)
    val Recommended = Color(0xFF34D399)
    val RecommendedBg = Color(0xFF102A20)
    val Danger = Color(0xFFEF4444)
    val DangerBg = Color(0xFF321618)
    val Working = Color(0xFFFBBF24)
    val Offline = Color(0xFFF87171)
}

object FullAppSpacing {
    val TopBarHeight = 48.dp
    val ScreenHorizontal = 16.dp
    val CardRadius = 18.dp
    val PillRadius = 24.dp
    val SheetRadius = 22.dp
    val ChipRadius = 10.dp
    val Hairline = 1.dp
}

private val FullAppColorScheme = darkColorScheme(
    primary = FullAppColors.Accent,
    onPrimary = FullAppColors.Background,
    secondary = FullAppColors.Recommended,
    onSecondary = FullAppColors.Background,
    background = FullAppColors.Background,
    onBackground = FullAppColors.TextPrimary,
    surface = FullAppColors.Surface,
    onSurface = FullAppColors.TextPrimary,
    surfaceVariant = FullAppColors.SurfaceElevated,
    onSurfaceVariant = FullAppColors.TextSecondary,
    outline = FullAppColors.Border,
    error = FullAppColors.Danger,
    onError = Color.White,
)

private val FullAppTypography = Typography(
    titleLarge = TextStyle(
        fontSize = 22.sp,
        lineHeight = 28.sp,
        fontWeight = FontWeight.SemiBold,
        letterSpacing = (-0.3).sp,
        color = FullAppColors.TextPrimary,
    ),
    titleMedium = TextStyle(
        fontSize = 16.sp,
        lineHeight = 21.sp,
        fontWeight = FontWeight.SemiBold,
        color = FullAppColors.TextPrimary,
    ),
    titleSmall = TextStyle(
        fontSize = 14.sp,
        lineHeight = 19.sp,
        fontWeight = FontWeight.Medium,
        color = FullAppColors.TextPrimary,
    ),
    bodyLarge = TextStyle(
        fontSize = 15.sp,
        lineHeight = 22.sp,
        fontWeight = FontWeight.Normal,
        color = FullAppColors.TextPrimary,
    ),
    bodyMedium = TextStyle(
        fontSize = 14.sp,
        lineHeight = 20.sp,
        fontWeight = FontWeight.Normal,
        color = FullAppColors.TextSecondary,
    ),
    bodySmall = TextStyle(
        fontSize = 12.sp,
        lineHeight = 16.sp,
        fontWeight = FontWeight.Normal,
        color = FullAppColors.TextSecondary,
    ),
    labelLarge = TextStyle(
        fontSize = 14.sp,
        lineHeight = 18.sp,
        fontWeight = FontWeight.SemiBold,
        color = FullAppColors.TextPrimary,
    ),
    labelMedium = TextStyle(
        fontSize = 12.sp,
        lineHeight = 15.sp,
        fontWeight = FontWeight.Medium,
        color = FullAppColors.TextPrimary,
    ),
    labelSmall = TextStyle(
        fontSize = 11.sp,
        lineHeight = 13.sp,
        fontWeight = FontWeight.Medium,
        color = FullAppColors.TextSecondary,
        fontFamily = FontFamily.SansSerif,
    ),
)

@Composable
fun FullAppTheme(content: @Composable () -> Unit) {
    MaterialTheme(
        colorScheme = FullAppColorScheme,
        typography = FullAppTypography,
        content = content,
    )
}
