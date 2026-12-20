package tech.vannevar.fullapp

import androidx.compose.foundation.Canvas
import androidx.compose.foundation.layout.size
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp

/**
 * Lightweight vector icons drawn with Compose Canvas so the full-app shell
 * matches the crisp dark mobile iconography without adding icon-pack bloat.
 */
object FullAppIcons {
    @Composable
    fun BackChevron(
        modifier: Modifier = Modifier.size(18.dp),
        color: Color = FullAppColors.TextPrimary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val path = Path().apply {
                moveTo(w * 0.65f, h * 0.2f)
                lineTo(w * 0.35f, h * 0.5f)
                lineTo(w * 0.65f, h * 0.8f)
            }
            drawPath(
                path = path,
                color = color,
                style = Stroke(width = w * 0.11f, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
        }
    }

    @Composable
    fun ChevronUp(
        modifier: Modifier = Modifier.size(16.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val path = Path().apply {
                moveTo(w * 0.22f, h * 0.64f)
                lineTo(w * 0.5f, h * 0.36f)
                lineTo(w * 0.78f, h * 0.64f)
            }
            drawPath(
                path = path,
                color = color,
                style = Stroke(width = w * 0.11f, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
        }
    }

    @Composable
    fun ChevronDown(
        modifier: Modifier = Modifier.size(16.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val path = Path().apply {
                moveTo(w * 0.22f, h * 0.36f)
                lineTo(w * 0.5f, h * 0.64f)
                lineTo(w * 0.78f, h * 0.36f)
            }
            drawPath(
                path = path,
                color = color,
                style = Stroke(width = w * 0.11f, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
        }
    }

    @Composable
    fun ChevronRight(
        modifier: Modifier = Modifier.size(16.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val path = Path().apply {
                moveTo(w * 0.38f, h * 0.22f)
                lineTo(w * 0.66f, h * 0.5f)
                lineTo(w * 0.38f, h * 0.78f)
            }
            drawPath(
                path = path,
                color = color,
                style = Stroke(width = w * 0.11f, cap = StrokeCap.Round, join = StrokeJoin.Round),
            )
        }
    }

    @Composable
    fun TasksChecklist(
        modifier: Modifier = Modifier.size(18.dp),
        color: Color = FullAppColors.TextPrimary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val stroke = Stroke(width = w * 0.095f, cap = StrokeCap.Round, join = StrokeJoin.Round)
            val check1 = Path().apply {
                moveTo(w * 0.14f, h * 0.29f)
                lineTo(w * 0.24f, h * 0.39f)
                lineTo(w * 0.4f, h * 0.2f)
            }
            drawPath(check1, color, style = stroke)
            drawLine(color, Offset(w * 0.52f, h * 0.3f), Offset(w * 0.86f, h * 0.3f), stroke.width, StrokeCap.Round)

            val check2 = Path().apply {
                moveTo(w * 0.14f, h * 0.69f)
                lineTo(w * 0.24f, h * 0.79f)
                lineTo(w * 0.4f, h * 0.6f)
            }
            drawPath(check2, color, style = stroke)
            drawLine(color, Offset(w * 0.52f, h * 0.7f), Offset(w * 0.86f, h * 0.7f), stroke.width, StrokeCap.Round)
        }
    }

    @Composable
    fun Plus(
        modifier: Modifier = Modifier.size(18.dp),
        color: Color = FullAppColors.TextPrimary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.1f
            drawLine(color, Offset(w * 0.5f, h * 0.2f), Offset(w * 0.5f, h * 0.8f), sw, StrokeCap.Round)
            drawLine(color, Offset(w * 0.2f, h * 0.5f), Offset(w * 0.8f, h * 0.5f), sw, StrokeCap.Round)
        }
    }

    @Composable
    fun CloseX(
        modifier: Modifier = Modifier.size(16.dp),
        color: Color = FullAppColors.TextPrimary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.11f
            drawLine(color, Offset(w * 0.24f, h * 0.24f), Offset(w * 0.76f, h * 0.76f), sw, StrokeCap.Round)
            drawLine(color, Offset(w * 0.76f, h * 0.24f), Offset(w * 0.24f, h * 0.76f), sw, StrokeCap.Round)
        }
    }

    @Composable
    fun Mic(
        modifier: Modifier = Modifier.size(18.dp),
        color: Color = FullAppColors.TextPrimary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.095f
            drawRoundRect(
                color = color,
                topLeft = Offset(w * 0.34f, h * 0.12f),
                size = Size(w * 0.32f, h * 0.46f),
                cornerRadius = CornerRadius(w * 0.16f, w * 0.16f),
                style = Stroke(width = sw),
            )
            val arcPath = Path().apply {
                moveTo(w * 0.22f, h * 0.48f)
                cubicTo(w * 0.22f, h * 0.74f, w * 0.78f, h * 0.74f, w * 0.78f, h * 0.48f)
            }
            drawPath(arcPath, color, style = Stroke(width = sw, cap = StrokeCap.Round))
            drawLine(color, Offset(w * 0.5f, h * 0.68f), Offset(w * 0.5f, h * 0.87f), sw, StrokeCap.Round)
            drawLine(color, Offset(w * 0.34f, h * 0.87f), Offset(w * 0.66f, h * 0.87f), sw, StrokeCap.Round)
        }
    }

    @Composable
    fun SendArrow(
        modifier: Modifier = Modifier.size(18.dp),
        color: Color = FullAppColors.Background,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.12f
            drawLine(color, Offset(w * 0.5f, h * 0.78f), Offset(w * 0.5f, h * 0.22f), sw, StrokeCap.Round)
            val head = Path().apply {
                moveTo(w * 0.26f, h * 0.44f)
                lineTo(w * 0.5f, h * 0.2f)
                lineTo(w * 0.74f, h * 0.44f)
            }
            drawPath(head, color, style = Stroke(width = sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }

    @Composable
    fun StopSquare(
        sizeDp: Dp = 12.dp,
        color: Color = FullAppColors.Danger,
    ) {
        Canvas(Modifier.size(sizeDp)) {
            drawRoundRect(
                color = color,
                topLeft = Offset.Zero,
                size = size,
                cornerRadius = CornerRadius(size.width * 0.2f, size.height * 0.2f),
            )
        }
    }

    @Composable
    fun Copy(
        modifier: Modifier = Modifier.size(15.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.09f
            drawRoundRect(
                color = color,
                topLeft = Offset(w * 0.34f, h * 0.34f),
                size = Size(w * 0.5f, h * 0.5f),
                cornerRadius = CornerRadius(w * 0.1f, w * 0.1f),
                style = Stroke(width = sw),
            )
            drawRoundRect(
                color = color,
                topLeft = Offset(w * 0.16f, h * 0.16f),
                size = Size(w * 0.5f, h * 0.5f),
                cornerRadius = CornerRadius(w * 0.1f, w * 0.1f),
                style = Stroke(width = sw),
            )
        }
    }

    @Composable
    fun MoreDots(
        modifier: Modifier = Modifier.size(16.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val r = size.minDimension * 0.09f
            val cy = size.height * 0.5f
            drawCircle(color, r, Offset(size.width * 0.22f, cy))
            drawCircle(color, r, Offset(size.width * 0.5f, cy))
            drawCircle(color, r, Offset(size.width * 0.78f, cy))
        }
    }

    @Composable
    fun QuestionCircle(
        modifier: Modifier = Modifier.size(20.dp),
        color: Color = FullAppColors.NeedsYou,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.095f
            drawCircle(color = color, style = Stroke(width = sw))
            val q = Path().apply {
                moveTo(w * 0.37f, h * 0.36f)
                cubicTo(w * 0.37f, h * 0.21f, w * 0.63f, h * 0.21f, w * 0.63f, h * 0.36f)
                cubicTo(w * 0.63f, h * 0.48f, w * 0.5f, h * 0.48f, w * 0.5f, h * 0.6f)
            }
            drawPath(q, color, style = Stroke(width = sw, cap = StrokeCap.Round))
            drawCircle(color, w * 0.055f, Offset(w * 0.5f, h * 0.74f))
        }
    }

    @Composable
    fun HomeMini(
        modifier: Modifier = Modifier.size(15.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.1f
            val path = Path().apply {
                moveTo(w * 0.16f, h * 0.48f)
                lineTo(w * 0.5f, h * 0.18f)
                lineTo(w * 0.84f, h * 0.48f)
                moveTo(w * 0.26f, h * 0.43f)
                lineTo(w * 0.26f, h * 0.82f)
                lineTo(w * 0.74f, h * 0.82f)
                lineTo(w * 0.74f, h * 0.43f)
            }
            drawPath(path, color, style = Stroke(width = sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }

    @Composable
    fun ChevronUpDown(
        modifier: Modifier = Modifier.size(14.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.11f
            val up = Path().apply {
                moveTo(w * 0.28f, h * 0.38f)
                lineTo(w * 0.5f, h * 0.18f)
                lineTo(w * 0.72f, h * 0.38f)
            }
            val down = Path().apply {
                moveTo(w * 0.28f, h * 0.62f)
                lineTo(w * 0.5f, h * 0.82f)
                lineTo(w * 0.72f, h * 0.62f)
            }
            drawPath(up, color, style = Stroke(width = sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
            drawPath(down, color, style = Stroke(width = sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }

    @Composable
    fun ArrowUpRight(
        modifier: Modifier = Modifier.size(13.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.11f
            drawLine(color, Offset(w * 0.24f, h * 0.76f), Offset(w * 0.76f, h * 0.24f), sw, StrokeCap.Round)
            val head = Path().apply {
                moveTo(w * 0.4f, h * 0.24f)
                lineTo(w * 0.76f, h * 0.24f)
                lineTo(w * 0.76f, h * 0.6f)
            }
            drawPath(head, color, style = Stroke(width = sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }

    @Composable
    fun BotGlyph(
        modifier: Modifier = Modifier.size(18.dp),
        color: Color = FullAppColors.Accent,
        accent: Color = FullAppColors.NeedsYou,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.14f
            val path = Path().apply {
                moveTo(w * 0.18f, h * 0.82f)
                lineTo(w * 0.5f, h * 0.18f)
                lineTo(w * 0.82f, h * 0.82f)
            }
            drawPath(path, color, style = Stroke(width = sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
            drawCircle(accent, w * 0.11f, Offset(w * 0.5f, h * 0.72f))
        }
    }

    @Composable
    fun DeviceMini(
        modifier: Modifier = Modifier.size(14.dp),
        color: Color = FullAppColors.TextSecondary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.1f
            drawRoundRect(
                color = color,
                topLeft = Offset(w * 0.18f, h * 0.22f),
                size = Size(w * 0.64f, h * 0.44f),
                cornerRadius = CornerRadius(w * 0.08f, w * 0.08f),
                style = Stroke(width = sw),
            )
            drawLine(color, Offset(w * 0.1f, h * 0.78f), Offset(w * 0.9f, h * 0.78f), sw, StrokeCap.Round)
        }
    }

    @Composable
    fun ArrowDown(
        modifier: Modifier = Modifier.size(18.dp),
        color: Color = FullAppColors.TextPrimary,
    ) {
        Canvas(modifier) {
            val w = size.width
            val h = size.height
            val sw = w * 0.11f
            drawLine(color, Offset(w * 0.5f, h * 0.2f), Offset(w * 0.5f, h * 0.78f), sw, StrokeCap.Round)
            val head = Path().apply {
                moveTo(w * 0.26f, h * 0.55f)
                lineTo(w * 0.5f, h * 0.79f)
                lineTo(w * 0.74f, h * 0.55f)
            }
            drawPath(head, color, style = Stroke(width = sw, cap = StrokeCap.Round, join = StrokeJoin.Round))
        }
    }
}
