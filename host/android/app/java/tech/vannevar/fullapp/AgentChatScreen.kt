package tech.vannevar.fullapp

import android.content.ClipData
import android.content.ClipboardManager
import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.rememberModalBottomSheetState
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.StrokeCap
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

/**
 * View 1: 100%-viewport native Compose agent chat with collapsible timeline
 * rows, sticky Tasks / Workers pill strips, and a 0ms-debounce voice-first
 * composer. Zero WebView or reader-view chrome.
 */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun AgentChatScreen(
    state: AgentChatUiState,
    onBack: () -> Unit,
    onOpenNeedsYou: () -> Unit,
    onOpenMemexPages: () -> Unit,
    onDraftChange: (String) -> Unit,
    onSendText: (String) -> Unit,
    onStartVoice: () -> Unit,
    onStopVoice: () -> Unit,
    onCancelVoice: () -> Unit,
    onAttachClick: () -> Unit,
    onOpenItem: (Long) -> Unit,
) {
    var showTasksSheet by remember { mutableStateOf(false) }
    var showWorkersSheet by remember { mutableStateOf(false) }
    val listState = rememberLazyListState()

    LaunchedEffect(state.timeline.size) {
        if (state.timeline.isNotEmpty()) {
            listState.scrollToItem(state.timeline.size)
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(FullAppColors.Background)
            .statusBarsPadding()
            .navigationBarsPadding()
            .imePadding(),
    ) {
        ChatTopBar(
            title = state.chatTitle,
            subtitle = buildSubtitle(state),
            isDisconnected = state.connectionStatus == ConnectionStatus.DISCONNECTED,
            needsYouCount = state.needsYouCount,
            onBack = onBack,
            onOpenTasks = { showTasksSheet = true },
            onOpenNeedsYou = onOpenNeedsYou,
            onLongHeaderPages = onOpenMemexPages,
        )

        if (state.connectionStatus == ConnectionStatus.DISCONNECTED) {
            StatusStrip(
                text = "DISCONNECTED — waiting for local adapter",
                tint = FullAppColors.Offline,
                bg = FullAppColors.DangerBg,
            )
        } else if (state.connectionStatus == ConnectionStatus.RECONNECTING) {
            StatusStrip(
                text = "Reconnecting stream...",
                tint = FullAppColors.Working,
                bg = FullAppColors.NeedsYouBg,
            )
        }
        state.errorBanner?.let { banner ->
            StatusStrip(
                text = banner,
                tint = FullAppColors.Offline,
                bg = FullAppColors.DangerBg,
            )
        }

        LazyColumn(
            state = listState,
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth(),
            contentPadding = PaddingValues(horizontal = FullAppSpacing.ScreenHorizontal, vertical = 10.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            if (state.timeline.isEmpty()) {
                item(key = "empty-chat") {
                    EmptyChatPlaceholder(onOpenMemexPages = onOpenMemexPages)
                }
            } else {
                items(items = state.timeline, key = { it.stableKey }) { entry ->
                    TimelineRow(entry = entry, onOpenItem = onOpenItem)
                }
                item(key = "timeline-bottom-anchor") {
                    Spacer(Modifier.height(4.dp))
                }
            }
        }

        StickyPillStrips(
            tasks = state.tasks,
            workers = state.workers,
            onOpenTasks = { showTasksSheet = true },
            onOpenWorkers = { showWorkersSheet = true },
        )

        if (state.voice.statusNote.isNotBlank() && state.voice.mode != VoiceMode.RECORDING) {
            Text(
                text = state.voice.statusNote,
                color = FullAppColors.NeedsYou,
                fontSize = 12.sp,
                modifier = Modifier.padding(horizontal = 18.dp, vertical = 4.dp),
            )
        }

        if (state.voice.mode == VoiceMode.RECORDING) {
            ActiveVoiceComposerCard(
                voice = state.voice,
                onCancel = onCancelVoice,
                onStop = onStopVoice,
                onSend = {
                    val merged = VoiceStateMachine.combinedTranscript(
                        state.voice.settledText,
                        state.voice.interimText,
                    )
                    if (merged.isNotBlank()) {
                        onStopVoice()
                        onSendText(merged)
                    } else {
                        onStopVoice()
                    }
                },
            )
        } else {
            RestingComposerBar(
                draft = state.draftText,
                sending = state.sending,
                onDraftChange = onDraftChange,
                onAttach = onAttachClick,
                onStartVoice = onStartVoice,
                onSend = {
                    val text = state.draftText.trim()
                    if (text.isNotEmpty()) onSendText(text)
                },
            )
        }
    }

    if (showTasksSheet) {
        ModalBottomSheet(
            onDismissRequest = { showTasksSheet = false },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = FullAppColors.SurfaceElevated,
        ) {
            TasksSheetContent(tasks = state.tasks)
        }
    }

    if (showWorkersSheet) {
        ModalBottomSheet(
            onDismissRequest = { showWorkersSheet = false },
            sheetState = rememberModalBottomSheetState(skipPartiallyExpanded = true),
            containerColor = FullAppColors.SurfaceElevated,
        ) {
            WorkersSheetContent(workers = state.workers)
        }
    }
}

private fun buildSubtitle(state: AgentChatUiState): String {
    if (state.connectionStatus == ConnectionStatus.DISCONNECTED) return "DISCONNECTED"
    val bot = state.botName.ifBlank { "Workspace" }
    val activity = state.activitySubtitle.ifBlank { "Ready" }
    return "$bot · $activity"
}

@Composable
private fun ChatTopBar(
    title: String,
    subtitle: String,
    isDisconnected: Boolean,
    needsYouCount: Int,
    onBack: () -> Unit,
    onOpenTasks: () -> Unit,
    onOpenNeedsYou: () -> Unit,
    onLongHeaderPages: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(FullAppSpacing.TopBarHeight + 8.dp)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircularIconButton(onClick = onBack) {
            FullAppIcons.BackChevron()
        }

        Column(
            modifier = Modifier
                .weight(1f)
                .clickable(onClick = onLongHeaderPages)
                .padding(horizontal = 8.dp),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                FullAppIcons.BotGlyph(modifier = Modifier.size(16.dp))
                Spacer(Modifier.width(6.dp))
                Text(
                    text = title,
                    color = FullAppColors.TextPrimary,
                    fontSize = 16.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
            Text(
                text = subtitle,
                color = if (isDisconnected) FullAppColors.Offline else FullAppColors.TextSecondary,
                fontSize = 11.5.sp,
                fontWeight = if (isDisconnected) FontWeight.SemiBold else FontWeight.Normal,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }

        CircularIconButton(onClick = onOpenTasks) {
            FullAppIcons.TasksChecklist()
        }
        Spacer(Modifier.width(8.dp))
        Box(
            modifier = Modifier
                .height(34.dp)
                .clip(RoundedCornerShape(10.dp))
                .background(FullAppColors.SurfaceElevated)
                .border(1.dp, FullAppColors.Border, RoundedCornerShape(10.dp))
                .clickable(onClick = onOpenNeedsYou)
                .padding(horizontal = 10.dp),
            contentAlignment = Alignment.Center,
        ) {
            Text(
                text = needsYouCount.toString(),
                color = if (needsYouCount > 0) FullAppColors.TextPrimary else FullAppColors.TextSecondary,
                fontSize = 13.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }
    }
}

@Composable
private fun CircularIconButton(
    onClick: () -> Unit,
    containerColor: Color = FullAppColors.SurfaceElevated,
    content: @Composable () -> Unit,
) {
    Box(
        modifier = Modifier
            .size(36.dp)
            .clip(CircleShape)
            .background(containerColor)
            .clickable(onClick = onClick),
        contentAlignment = Alignment.Center,
    ) {
        content()
    }
}

@Composable
private fun StatusStrip(text: String, tint: Color, bg: Color) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .background(bg)
            .padding(horizontal = 16.dp, vertical = 6.dp),
    ) {
        Text(
            text = text,
            color = tint,
            fontSize = 12.sp,
            fontWeight = FontWeight.Medium,
        )
    }
}

@Composable
private fun EmptyChatPlaceholder(onOpenMemexPages: () -> Unit) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(vertical = 48.dp, horizontal = 20.dp),
        horizontalAlignment = Alignment.CenterHorizontally,
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        FullAppIcons.BotGlyph(modifier = Modifier.size(32.dp))
        Text(
            text = "Ready for a message or voice note",
            color = FullAppColors.TextPrimary,
            fontSize = 16.sp,
            fontWeight = FontWeight.Medium,
        )
        Text(
            text = "Tap the mic to dictate directly or tap Pages to open documents.",
            color = FullAppColors.TextSecondary,
            fontSize = 13.sp,
            textAlign = TextAlign.Center,
        )
        Spacer(Modifier.height(6.dp))
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(14.dp))
                .background(FullAppColors.SurfaceElevated)
                .border(1.dp, FullAppColors.Border, RoundedCornerShape(14.dp))
                .clickable(onClick = onOpenMemexPages)
                .padding(horizontal = 14.dp, vertical = 8.dp),
        ) {
            Text(
                text = "Open .memex Pages",
                color = FullAppColors.TextPrimary,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
            )
        }
    }
}

@Composable
private fun TimelineRow(entry: TimelineEntry, onOpenItem: (Long) -> Unit) {
    when (entry) {
        is TimelineEntry.CommentedEvent -> {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Commented on", color = FullAppColors.TextSecondary, fontSize = 13.sp)
                TimelinePill(
                    label = entry.targetLabel,
                    dotColor = FullAppColors.NeedsYou,
                    onClick = { entry.itemId?.let(onOpenItem) },
                )
            }
        }

        is TimelineEntry.MovedEvent -> {
            Column(verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Text("Moved", color = FullAppColors.TextSecondary, fontSize = 13.sp)
                TimelinePill(
                    label = entry.targetLabel,
                    dotColor = FullAppColors.TextSecondary,
                    onClick = { entry.itemId?.let(onOpenItem) },
                )
                Text("to ${entry.toStatus}", color = FullAppColors.TextSecondary, fontSize = 13.sp)
            }
        }

        is TimelineEntry.StartedEvent -> {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .clickable { entry.itemId?.let(onOpenItem) }
                    .padding(vertical = 2.dp),
                verticalAlignment = Alignment.Top,
            ) {
                FullAppIcons.BotGlyph(modifier = Modifier.padding(top = 2.dp).size(16.dp))
                Spacer(Modifier.width(8.dp))
                Text(
                    text = entry.title,
                    color = FullAppColors.TextPrimary,
                    fontSize = 14.sp,
                    maxLines = 2,
                    overflow = TextOverflow.Ellipsis,
                    modifier = Modifier.weight(1f),
                )
                Spacer(Modifier.width(6.dp))
                FullAppIcons.ArrowUpRight(modifier = Modifier.size(13.dp))
                Spacer(Modifier.width(4.dp))
                FullAppIcons.ChevronRight(modifier = Modifier.size(13.dp))
                Spacer(Modifier.width(6.dp))
                Text(entry.timeLabel, color = FullAppColors.TextSecondary, fontSize = 12.sp)
            }
        }

        is TimelineEntry.MemoryUpdatedEvent -> {
            Row(
                verticalAlignment = Alignment.CenterVertically,
                modifier = Modifier.padding(vertical = 2.dp),
            ) {
                Text(
                    text = "Memory updated · ${entry.summary}",
                    color = FullAppColors.TextSecondary,
                    fontSize = 13.sp,
                )
                Spacer(Modifier.width(6.dp))
                FullAppIcons.ChevronRight(modifier = Modifier.size(13.dp))
            }
        }

        is TimelineEntry.WorkedSummary -> {
            var expanded by remember(entry.stableKey) { mutableStateOf(false) }
            Column {
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    modifier = Modifier
                        .clickable(enabled = entry.detail.isNotBlank()) { expanded = !expanded }
                        .padding(vertical = 2.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .size(22.dp)
                            .clip(CircleShape)
                            .background(FullAppColors.NeedsYouBg),
                        contentAlignment = Alignment.Center,
                    ) {
                        FullAppIcons.BotGlyph(modifier = Modifier.size(13.dp))
                    }
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = "Worked for ${entry.durationLabel}",
                        color = FullAppColors.TextSecondary,
                        fontSize = 13.sp,
                    )
                    Spacer(Modifier.width(4.dp))
                    if (expanded) {
                        FullAppIcons.ChevronDown(modifier = Modifier.size(13.dp))
                    } else {
                        FullAppIcons.ChevronRight(modifier = Modifier.size(13.dp))
                    }
                }
                if (expanded && entry.detail.isNotBlank()) {
                    Text(
                        text = entry.detail,
                        color = FullAppColors.TextTertiary,
                        fontSize = 12.sp,
                        modifier = Modifier.padding(start = 30.dp, top = 4.dp),
                    )
                }
            }
        }

        is TimelineEntry.UserMessage -> {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
            ) {
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(16.dp))
                        .background(FullAppColors.SurfaceElevated)
                        .border(1.dp, FullAppColors.Border, RoundedCornerShape(16.dp))
                        .padding(horizontal = 14.dp, vertical = 10.dp),
                ) {
                    Text(
                        text = entry.text,
                        color = FullAppColors.TextPrimary,
                        fontSize = 15.sp,
                        lineHeight = 21.sp,
                    )
                }
            }
        }

        is TimelineEntry.AssistantMessage -> {
            val context = LocalContext.current
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(vertical = 2.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Text(
                    text = formatInlineCode(entry.markdown),
                    color = FullAppColors.TextPrimary,
                    fontSize = 15.sp,
                    lineHeight = 23.sp,
                )
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(14.dp),
                ) {
                    Box(
                        modifier = Modifier
                            .clickable {
                                val cm = context.getSystemService(ClipboardManager::class.java)
                                cm?.setPrimaryClip(ClipData.newPlainText("message", entry.markdown))
                            }
                            .padding(4.dp),
                    ) {
                        FullAppIcons.Copy()
                    }
                    Box(modifier = Modifier.padding(4.dp)) {
                        FullAppIcons.MoreDots()
                    }
                    if (entry.streaming) {
                        Text("Streaming...", color = FullAppColors.Working, fontSize = 11.sp)
                    }
                }
            }
        }
    }
}

private fun formatInlineCode(markdown: String): AnnotatedString = buildAnnotatedString {
    var index = 0
    while (index < markdown.length) {
        val open = markdown.indexOf('`', index)
        if (open < 0) {
            append(markdown.substring(index))
            break
        }
        val close = markdown.indexOf('`', open + 1)
        if (close < 0) {
            append(markdown.substring(index))
            break
        }
        append(markdown.substring(index, open))
        pushStyle(
            SpanStyle(
                fontFamily = FontFamily.Monospace,
                fontSize = 13.5.sp,
                background = FullAppColors.SurfaceChip,
                color = FullAppColors.TextPrimary,
            ),
        )
        append(" ${markdown.substring(open + 1, close)} ")
        pop()
        index = close + 1
    }
}

@Composable
private fun TimelinePill(
    label: String,
    dotColor: Color,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .clip(RoundedCornerShape(10.dp))
            .background(FullAppColors.SurfaceElevated)
            .clickable(onClick = onClick)
            .padding(horizontal = 10.dp, vertical = 5.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(7.dp)
                .clip(CircleShape)
                .background(dotColor),
        )
        Spacer(Modifier.width(7.dp))
        Text(
            text = label,
            color = FullAppColors.TextSecondary,
            fontSize = 12.5.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
        )
    }
}

@Composable
private fun StickyPillStrips(
    tasks: List<ChatTaskItem>,
    workers: List<WorkerSummary>,
    onOpenTasks: () -> Unit,
    onOpenWorkers: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 6.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (tasks.isNotEmpty()) {
            val doneCount = tasks.count { it.done }
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(42.dp)
                    .clip(RoundedCornerShape(FullAppSpacing.PillRadius))
                    .background(FullAppColors.Surface)
                    .border(1.dp, FullAppColors.BorderSubtle, RoundedCornerShape(FullAppSpacing.PillRadius))
                    .clickable(onClick = onOpenTasks)
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                FullAppIcons.TasksChecklist(modifier = Modifier.size(16.dp), color = FullAppColors.TextSecondary)
                Spacer(Modifier.width(10.dp))
                Text(
                    text = "Tasks",
                    color = FullAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = "$doneCount/${tasks.size}",
                    color = FullAppColors.TextSecondary,
                    fontSize = 13.sp,
                )
                Spacer(Modifier.width(6.dp))
                FullAppIcons.ChevronUp(modifier = Modifier.size(14.dp))
            }
        }

        if (workers.isNotEmpty()) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .height(42.dp)
                    .clip(RoundedCornerShape(FullAppSpacing.PillRadius))
                    .background(FullAppColors.Surface)
                    .border(1.dp, FullAppColors.BorderSubtle, RoundedCornerShape(FullAppSpacing.PillRadius))
                    .clickable(onClick = onOpenWorkers)
                    .padding(horizontal = 16.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                SpinningArcIndicator(color = FullAppColors.Working)
                Spacer(Modifier.width(10.dp))
                val word = if (workers.size == 1) "worker" else "workers"
                Text(
                    text = "${workers.size} $word",
                    color = FullAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.Medium,
                    modifier = Modifier.weight(1f),
                )
                FullAppIcons.ChevronRight(modifier = Modifier.size(14.dp))
            }
        }
    }
}

@Composable
private fun SpinningArcIndicator(color: Color) {
    val transition = rememberInfiniteTransition(label = "worker-spin")
    val angle by transition.animateFloat(
        initialValue = 0f,
        targetValue = 360f,
        animationSpec = infiniteRepeatable(
            animation = tween(durationMillis = 1100, easing = LinearEasing),
            repeatMode = RepeatMode.Restart,
        ),
        label = "worker-angle",
    )
    Canvas(modifier = Modifier.size(13.dp)) {
        drawArc(
            color = color,
            startAngle = angle,
            sweepAngle = 220f,
            useCenter = false,
            style = Stroke(width = 2.dp.toPx(), cap = StrokeCap.Round),
        )
    }
}

@Composable
private fun RestingComposerBar(
    draft: String,
    sending: Boolean,
    onDraftChange: (String) -> Unit,
    onAttach: () -> Unit,
    onStartVoice: () -> Unit,
    onSend: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .heightIn(min = 52.dp)
            .clip(RoundedCornerShape(28.dp))
            .background(FullAppColors.Surface)
            .border(1.dp, FullAppColors.Border, RoundedCornerShape(28.dp))
            .padding(horizontal = 8.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        CircularIconButton(
            onClick = onAttach,
            containerColor = FullAppColors.SurfaceElevated,
        ) {
            FullAppIcons.Plus(modifier = Modifier.size(18.dp))
        }

        Box(
            modifier = Modifier
                .weight(1f)
                .padding(horizontal = 12.dp, vertical = 6.dp),
            contentAlignment = Alignment.CenterStart,
        ) {
            if (draft.isEmpty()) {
                Text(
                    text = "Ask anything",
                    color = FullAppColors.TextSecondary,
                    fontSize = 15.5.sp,
                )
            }
            // Direct Compose state binding: 0ms debounce, zero WebView indirection.
            BasicTextField(
                value = draft,
                onValueChange = onDraftChange,
                textStyle = TextStyle(
                    color = FullAppColors.TextPrimary,
                    fontSize = 15.5.sp,
                    lineHeight = 22.sp,
                ),
                cursorBrush = SolidColor(FullAppColors.TextPrimary),
                maxLines = 6,
                modifier = Modifier.fillMaxWidth(),
            )
        }

        if (draft.isBlank()) {
            CircularIconButton(
                onClick = onStartVoice,
                containerColor = FullAppColors.SurfaceElevated,
            ) {
                FullAppIcons.Mic(modifier = Modifier.size(18.dp))
            }
        } else {
            CircularIconButton(
                onClick = { if (!sending) onSend() },
                containerColor = FullAppColors.TextPrimary,
            ) {
                FullAppIcons.SendArrow(
                    modifier = Modifier.size(18.dp),
                    color = FullAppColors.Background,
                )
            }
        }
    }
}

@Composable
private fun ActiveVoiceComposerCard(
    voice: VoiceComposerState,
    onCancel: () -> Unit,
    onStop: () -> Unit,
    onSend: () -> Unit,
) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 10.dp)
            .clip(RoundedCornerShape(24.dp))
            .background(FullAppColors.SurfaceElevated)
            .border(1.dp, FullAppColors.Border, RoundedCornerShape(24.dp))
            .padding(14.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        val transcript = buildAnnotatedString {
            if (voice.settledText.isNotEmpty()) {
                append(voice.settledText)
            }
            if (voice.interimText.isNotEmpty()) {
                if (voice.settledText.isNotEmpty()) append(" ")
                pushStyle(SpanStyle(color = FullAppColors.TextSecondary))
                append(voice.interimText)
                pop()
            }
            if (voice.settledText.isEmpty() && voice.interimText.isEmpty()) {
                pushStyle(SpanStyle(color = FullAppColors.TextSecondary))
                append("Listening...")
                pop()
            }
        }
        Text(
            text = transcript,
            color = FullAppColors.TextPrimary,
            fontSize = 15.5.sp,
            lineHeight = 22.sp,
            modifier = Modifier
                .fillMaxWidth()
                .heightIn(min = 56.dp, max = 210.dp)
                .verticalScroll(rememberScrollState()),
        )

        Row(
            modifier = Modifier.fillMaxWidth(),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            CircularIconButton(
                onClick = onCancel,
                containerColor = FullAppColors.SurfacePressed,
            ) {
                FullAppIcons.CloseX(modifier = Modifier.size(15.dp))
            }

            Spacer(Modifier.width(12.dp))
            AmplitudeWaveformStrip(levels = voice.amplitudeLevels)
            Spacer(Modifier.width(10.dp))
            Text(
                text = VoiceStateMachine.formatElapsedMmSs(voice.elapsedMs),
                color = FullAppColors.TextSecondary,
                fontSize = 13.sp,
                fontFamily = FontFamily.Monospace,
            )
            Spacer(Modifier.width(8.dp))
            FullAppIcons.DeviceMini(color = FullAppColors.TextSecondary)

            Spacer(Modifier.weight(1f))

            CircularIconButton(
                onClick = onStop,
                containerColor = FullAppColors.SurfacePressed,
            ) {
                FullAppIcons.StopSquare(sizeDp = 12.dp, color = FullAppColors.Danger)
            }
            Spacer(Modifier.width(10.dp))
            CircularIconButton(
                onClick = onSend,
                containerColor = FullAppColors.SurfacePressed,
            ) {
                FullAppIcons.SendArrow(
                    modifier = Modifier.size(17.dp),
                    color = FullAppColors.TextPrimary,
                )
            }
        }
    }
}

@Composable
private fun AmplitudeWaveformStrip(levels: List<Float>) {
    Row(
        horizontalArrangement = Arrangement.spacedBy(3.dp),
        verticalAlignment = Alignment.CenterVertically,
        modifier = Modifier.height(18.dp),
    ) {
        levels.forEach { level ->
            val h = (4f + level.coerceIn(0.15f, 1.0f) * 14f).dp
            Box(
                modifier = Modifier
                    .width(3.dp)
                    .height(h)
                    .clip(CircleShape)
                    .background(FullAppColors.TextSecondary.copy(alpha = 0.78f)),
            )
        }
    }
}

@Composable
private fun TasksSheetContent(tasks: List<ChatTaskItem>) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp)
            .padding(bottom = 28.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("Tasks", color = FullAppColors.TextPrimary, fontSize = 18.sp, fontWeight = FontWeight.SemiBold)
        if (tasks.isEmpty()) {
            Text("No active tasks.", color = FullAppColors.TextSecondary, fontSize = 14.sp)
        } else {
            tasks.forEachIndexed { idx, task ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Box(
                        modifier = Modifier
                            .size(10.dp)
                            .clip(CircleShape)
                            .background(if (task.done) FullAppColors.Recommended else FullAppColors.Working),
                    )
                    Spacer(Modifier.width(10.dp))
                    Text(
                        text = task.title,
                        color = if (task.done) FullAppColors.TextSecondary else FullAppColors.TextPrimary,
                        fontSize = 14.sp,
                    )
                }
                if (idx < tasks.lastIndex) {
                    HorizontalDivider(color = FullAppColors.BorderSubtle)
                }
            }
        }
    }
}

@Composable
private fun WorkersSheetContent(workers: List<WorkerSummary>) {
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 20.dp)
            .padding(bottom = 28.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Text("Active workers", color = FullAppColors.TextPrimary, fontSize = 18.sp, fontWeight = FontWeight.SemiBold)
        if (workers.isEmpty()) {
            Text("No active workers.", color = FullAppColors.TextSecondary, fontSize = 14.sp)
        } else {
            workers.forEachIndexed { idx, worker ->
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    SpinningArcIndicator(color = FullAppColors.Working)
                    Spacer(Modifier.width(10.dp))
                    Column(modifier = Modifier.weight(1f)) {
                        Text(worker.label, color = FullAppColors.TextPrimary, fontSize = 14.sp, fontWeight = FontWeight.Medium)
                        Text("${worker.host} · ${worker.state}", color = FullAppColors.TextSecondary, fontSize = 12.sp)
                    }
                }
                if (idx < workers.lastIndex) {
                    HorizontalDivider(color = FullAppColors.BorderSubtle)
                }
            }
        }
    }
}
