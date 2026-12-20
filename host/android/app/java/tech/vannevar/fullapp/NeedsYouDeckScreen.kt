package tech.vannevar.fullapp

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.derivedStateOf
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.launch

/**
 * View 2: Full-screen Needs You decision deck. Mirrors the crisp dark
 * card layout with Prev/Next navigation, collapsible description, grouped
 * Status/Chat metadata card, and a docked multi-step radio decision sheet.
 */
@Composable
fun NeedsYouDeckScreen(
    items: List<NeedsYouItem>,
    initialIndex: Int,
    conflictBanner: String?,
    onBack: () -> Unit,
    onJumpToChat: (String?) -> Unit,
    onStatusChange: (NeedsYouItem, ItemLifecycleStatus) -> Unit,
    onSubmitDecision: (NeedsYouItem, List<String>) -> Unit,
    onDismissConflict: () -> Unit,
) {
    var currentIndex by remember(items.size, initialIndex) {
        mutableIntStateOf(initialIndex.coerceIn(0, (items.size - 1).coerceAtLeast(0)))
    }
    val item = items.getOrNull(currentIndex)

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(FullAppColors.Background)
            .statusBarsPadding()
            .navigationBarsPadding()
            .imePadding(),
    ) {
        DeckTopBar(
            itemNumber = item?.id,
            index = if (items.isEmpty()) 0 else currentIndex + 1,
            total = items.size,
            canPrev = currentIndex > 0,
            canNext = currentIndex < items.lastIndex,
            onBack = onBack,
            onPrev = { if (currentIndex > 0) currentIndex -= 1 },
            onNext = { if (currentIndex < items.lastIndex) currentIndex += 1 },
        )

        if (conflictBanner != null) {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(FullAppColors.DangerBg)
                    .padding(horizontal = 16.dp, vertical = 8.dp),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = conflictBanner,
                    color = FullAppColors.Offline,
                    fontSize = 12.sp,
                    modifier = Modifier.weight(1f),
                )
                Text(
                    text = "Dismiss",
                    color = FullAppColors.TextPrimary,
                    fontSize = 12.sp,
                    fontWeight = FontWeight.SemiBold,
                    modifier = Modifier.clickable(onClick = onDismissConflict),
                )
            }
        }

        if (item == null) {
            Box(
                modifier = Modifier.fillMaxSize(),
                contentAlignment = Alignment.Center,
            ) {
                Column(horizontalAlignment = Alignment.CenterHorizontally) {
                    Text(
                        text = "Queue clear",
                        color = FullAppColors.TextPrimary,
                        fontSize = 18.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Spacer(Modifier.height(6.dp))
                    Text(
                        text = "No items currently need your decision.",
                        color = FullAppColors.TextSecondary,
                        fontSize = 14.sp,
                    )
                }
            }
            return@Column
        }

        val scrollState = rememberScrollState()
        val scope = rememberCoroutineScope()
        val showScrollDown by remember {
            derivedStateOf { scrollState.maxValue > 0 && scrollState.value < scrollState.maxValue - 80 }
        }
        var descExpanded by remember(item.id) { mutableStateOf(false) }

        Box(modifier = Modifier.weight(1f)) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .verticalScroll(scrollState)
                    .padding(horizontal = FullAppSpacing.ScreenHorizontal, vertical = 12.dp),
                verticalArrangement = Arrangement.spacedBy(16.dp),
            ) {
                Text(
                    text = item.title,
                    color = FullAppColors.TextPrimary,
                    fontSize = 23.sp,
                    lineHeight = 29.sp,
                    fontWeight = FontWeight.SemiBold,
                    letterSpacing = (-0.3).sp,
                )

                if (item.description.isNotBlank()) {
                    Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                        Text(
                            text = item.description,
                            color = FullAppColors.TextSecondary,
                            fontSize = 14.5.sp,
                            lineHeight = 21.sp,
                            maxLines = if (descExpanded) Int.MAX_VALUE else 3,
                            overflow = TextOverflow.Ellipsis,
                        )
                        Text(
                            text = if (descExpanded) "Show less" else "Show more",
                            color = FullAppColors.TextPrimary,
                            fontSize = 13.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.clickable { descExpanded = !descExpanded },
                        )
                    }
                }

                ItemMetaCard(
                    item = item,
                    onStatusChange = { status -> onStatusChange(item, status) },
                    onJumpToChat = { onJumpToChat(item.chatId) },
                )

                Spacer(Modifier.height(12.dp))
            }

            if (showScrollDown) {
                Box(
                    modifier = Modifier
                        .align(Alignment.BottomEnd)
                        .padding(end = 16.dp, bottom = 12.dp)
                        .size(40.dp)
                        .clip(CircleShape)
                        .background(FullAppColors.SurfaceElevated)
                        .border(1.dp, FullAppColors.Border, CircleShape)
                        .clickable {
                            scope.launch { scrollState.animateScrollTo(scrollState.maxValue) }
                        },
                    contentAlignment = Alignment.Center,
                ) {
                    FullAppIcons.ArrowDown(modifier = Modifier.size(18.dp))
                }
            }
        }

        if (item.questions.isNotEmpty()) {
            DecisionSheet(
                item = item,
                onNotNow = {
                    if (currentIndex < items.lastIndex) currentIndex += 1 else onBack()
                },
                onSubmit = { answers ->
                    onSubmitDecision(item, answers)
                    if (currentIndex < items.lastIndex) currentIndex += 1
                },
            )
        }
    }
}

@Composable
private fun DeckTopBar(
    itemNumber: Long?,
    index: Int,
    total: Int,
    canPrev: Boolean,
    canNext: Boolean,
    onBack: () -> Unit,
    onPrev: () -> Unit,
    onNext: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .height(FullAppSpacing.TopBarHeight + 8.dp)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Box(
            modifier = Modifier
                .size(36.dp)
                .clip(CircleShape)
                .background(FullAppColors.SurfaceElevated)
                .clickable(onClick = onBack),
            contentAlignment = Alignment.Center,
        ) {
            FullAppIcons.BackChevron()
        }

        Column(
            modifier = Modifier.weight(1f),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                text = if (itemNumber != null) "#$itemNumber" else "Needs you",
                color = FullAppColors.TextPrimary,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Text(
                text = if (total > 0) "$index of $total · Needs you" else "0 pending",
                color = FullAppColors.TextSecondary,
                fontSize = 11.5.sp,
            )
        }

        Box(
            modifier = Modifier
                .size(36.dp)
                .clip(CircleShape)
                .background(FullAppColors.SurfaceElevated)
                .clickable(enabled = canPrev, onClick = onPrev),
            contentAlignment = Alignment.Center,
        ) {
            FullAppIcons.ChevronUp(
                color = if (canPrev) FullAppColors.TextPrimary else FullAppColors.TextTertiary,
            )
        }
        Spacer(Modifier.width(8.dp))
        Box(
            modifier = Modifier
                .size(36.dp)
                .clip(CircleShape)
                .background(FullAppColors.SurfaceElevated)
                .clickable(enabled = canNext, onClick = onNext),
            contentAlignment = Alignment.Center,
        ) {
            FullAppIcons.ChevronDown(
                color = if (canNext) FullAppColors.TextPrimary else FullAppColors.TextTertiary,
            )
        }
    }
}

@Composable
private fun ItemMetaCard(
    item: NeedsYouItem,
    onStatusChange: (ItemLifecycleStatus) -> Unit,
    onJumpToChat: () -> Unit,
) {
    var statusMenuOpen by remember { mutableStateOf(false) }

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(FullAppSpacing.CardRadius))
            .background(FullAppColors.Surface)
            .border(1.dp, FullAppColors.BorderSubtle, RoundedCornerShape(FullAppSpacing.CardRadius)),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(50.dp)
                .clickable { statusMenuOpen = true }
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "Status",
                color = FullAppColors.TextSecondary,
                fontSize = 15.sp,
                modifier = Modifier.weight(1f),
            )
            Box {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(
                        modifier = Modifier
                            .size(9.dp)
                            .clip(CircleShape)
                            .background(statusDotColor(item.status)),
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = item.status.displayLabel,
                        color = FullAppColors.TextPrimary,
                        fontSize = 15.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Spacer(Modifier.width(6.dp))
                    FullAppIcons.ChevronUpDown()
                }
                DropdownMenu(
                    expanded = statusMenuOpen,
                    onDismissRequest = { statusMenuOpen = false },
                ) {
                    ItemLifecycleStatus.entries.forEach { option ->
                        DropdownMenuItem(
                            text = { Text(option.displayLabel) },
                            onClick = {
                                statusMenuOpen = false
                                onStatusChange(option)
                            },
                        )
                    }
                }
            }
        }

        HorizontalDivider(
            color = FullAppColors.BorderSubtle,
            modifier = Modifier.padding(horizontal = 16.dp),
        )

        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(50.dp)
                .clickable(onClick = onJumpToChat)
                .padding(horizontal = 16.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "Chat",
                color = FullAppColors.TextSecondary,
                fontSize = 15.sp,
                modifier = Modifier.weight(1f),
            )
            FullAppIcons.HomeMini(color = FullAppColors.TextSecondary)
            Spacer(Modifier.width(6.dp))
            Text(
                text = item.chatTitle.ifBlank { "Home Chat" },
                color = FullAppColors.TextPrimary,
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                maxLines = 1,
                overflow = TextOverflow.Ellipsis,
            )
        }
    }
}

private fun statusDotColor(status: ItemLifecycleStatus): Color = when (status) {
    ItemLifecycleStatus.NEEDS_YOU -> FullAppColors.NeedsYou
    ItemLifecycleStatus.IN_PROGRESS -> FullAppColors.Working
    ItemLifecycleStatus.WAITING -> FullAppColors.TextSecondary
    ItemLifecycleStatus.PLANNED -> FullAppColors.Accent
    ItemLifecycleStatus.DONE -> FullAppColors.Recommended
    ItemLifecycleStatus.CANCELED -> FullAppColors.Offline
}

@Composable
private fun DecisionSheet(
    item: NeedsYouItem,
    onNotNow: () -> Unit,
    onSubmit: (List<String>) -> Unit,
) {
    var stepIndex by remember(item.id) { mutableIntStateOf(0) }
    val selectedOption = remember(item.id) { mutableStateMapOf<Int, String>() }
    val otherText = remember(item.id) { mutableStateMapOf<Int, String>() }
    val safeStep = stepIndex.coerceIn(0, item.questions.lastIndex)
    val question = item.questions[safeStep]
    val chosen = selectedOption[safeStep]
    val otherSelected = chosen == OTHER_KEY

    Column(
        modifier = Modifier
            .fillMaxWidth()
            .padding(horizontal = 12.dp, vertical = 8.dp)
            .clip(RoundedCornerShape(FullAppSpacing.SheetRadius))
            .background(FullAppColors.Surface)
            .border(1.dp, FullAppColors.Border, RoundedCornerShape(FullAppSpacing.SheetRadius)),
    ) {
        // Multi-step tab bar
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(20.dp),
        ) {
            item.questions.forEachIndexed { idx, _ ->
                val active = idx == safeStep
                Column(
                    horizontalAlignment = Alignment.CenterHorizontally,
                    modifier = Modifier
                        .clickable { stepIndex = idx }
                        .padding(top = 10.dp),
                ) {
                    Text(
                        text = "Step ${idx + 1}",
                        color = if (active) FullAppColors.TextPrimary else FullAppColors.TextSecondary,
                        fontSize = 14.sp,
                        fontWeight = if (active) FontWeight.SemiBold else FontWeight.Normal,
                    )
                    Spacer(Modifier.height(8.dp))
                    Box(
                        modifier = Modifier
                            .width(44.dp)
                            .height(2.dp)
                            .background(if (active) FullAppColors.TextPrimary else Color.Transparent),
                    )
                }
            }
        }
        HorizontalDivider(color = FullAppColors.BorderSubtle)

        // Prompt header
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalAlignment = Alignment.Top,
        ) {
            FullAppIcons.QuestionCircle(modifier = Modifier.padding(top = 2.dp).size(20.dp))
            Spacer(Modifier.width(12.dp))
            Text(
                text = question.prompt,
                color = FullAppColors.TextPrimary,
                fontSize = 16.sp,
                lineHeight = 22.sp,
                fontWeight = FontWeight.SemiBold,
            )
        }

        // Full-width tappable radio cards container (internally scrollable so footer stays pinned)
        val optionsScroll = rememberScrollState()
        Column(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 14.dp)
                .heightIn(max = 260.dp)
                .clip(RoundedCornerShape(16.dp))
                .background(FullAppColors.SurfaceElevated)
                .border(1.dp, FullAppColors.BorderSubtle, RoundedCornerShape(16.dp))
                .verticalScroll(optionsScroll),
        ) {
            question.options.forEach { option ->
                val isSelected = chosen == option.label
                RadioOptionRow(
                    label = option.label,
                    recommended = option.recommended,
                    selected = isSelected,
                    onClick = { selectedOption[safeStep] = option.label },
                )
                HorizontalDivider(
                    color = FullAppColors.BorderSubtle,
                    modifier = Modifier.padding(horizontal = 14.dp),
                )
            }

            RadioOptionRow(
                label = "Other",
                recommended = false,
                selected = otherSelected,
                onClick = { selectedOption[safeStep] = OTHER_KEY },
            )
            if (otherSelected) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(start = 46.dp, end = 14.dp, bottom = 12.dp)
                        .clip(RoundedCornerShape(10.dp))
                        .background(FullAppColors.Background)
                        .border(1.dp, FullAppColors.Border, RoundedCornerShape(10.dp))
                        .padding(horizontal = 12.dp, vertical = 10.dp),
                ) {
                    val value = otherText[safeStep].orEmpty()
                    if (value.isEmpty()) {
                        Text(
                            text = "Type your answer...",
                            color = FullAppColors.TextTertiary,
                            fontSize = 14.sp,
                        )
                    }
                    BasicTextField(
                        value = value,
                        onValueChange = { otherText[safeStep] = it },
                        textStyle = TextStyle(color = FullAppColors.TextPrimary, fontSize = 14.sp),
                        cursorBrush = SolidColor(FullAppColors.TextPrimary),
                        modifier = Modifier.fillMaxWidth(),
                    )
                }
            }
        }

        // Bottom action bar: Not now | 1/N | Skip / Submit
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "Not now",
                color = FullAppColors.TextPrimary,
                fontSize = 14.5.sp,
                fontWeight = FontWeight.Medium,
                modifier = Modifier
                    .clickable(onClick = onNotNow)
                    .padding(horizontal = 6.dp, vertical = 8.dp),
            )

            Box(
                modifier = Modifier.weight(1f),
                contentAlignment = Alignment.Center,
            ) {
                Text(
                    text = "${safeStep + 1}/${item.questions.size}",
                    color = FullAppColors.TextSecondary,
                    fontSize = 13.sp,
                )
            }

            val hasAnswer = !chosen.isNullOrBlank() && (!otherSelected || !otherText[safeStep].isNullOrBlank())
            val isLastStep = safeStep >= item.questions.lastIndex
            val ctaLabel = when {
                !hasAnswer -> "Skip"
                isLastStep -> "Submit"
                else -> "Next"
            }

            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(18.dp))
                    .background(if (hasAnswer) FullAppColors.TextPrimary else FullAppColors.SurfaceElevated)
                    .border(
                        width = 1.dp,
                        color = if (hasAnswer) FullAppColors.TextPrimary else FullAppColors.Border,
                        shape = RoundedCornerShape(18.dp),
                    )
                    .clickable {
                        if (!isLastStep) {
                            stepIndex = safeStep + 1
                        } else {
                            val collected = item.questions.indices.mapNotNull { idx ->
                                val pick = selectedOption[idx]
                                if (pick == OTHER_KEY) {
                                    otherText[idx]?.trim()?.takeIf { it.isNotEmpty() }
                                } else {
                                    pick?.takeIf { it.isNotBlank() }
                                }
                            }
                            onSubmit(collected)
                        }
                    }
                    .padding(horizontal = 18.dp, vertical = 9.dp),
            ) {
                Text(
                    text = ctaLabel,
                    color = if (hasAnswer) FullAppColors.Background else FullAppColors.TextPrimary,
                    fontSize = 14.sp,
                    fontWeight = FontWeight.SemiBold,
                )
            }
        }
    }
}

@Composable
private fun RadioOptionRow(
    label: String,
    recommended: Boolean,
    selected: Boolean,
    onClick: () -> Unit,
) {
    Row(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(onClick = onClick)
            .padding(horizontal = 14.dp, vertical = 14.dp),
        verticalAlignment = Alignment.Top,
    ) {
        Box(
            modifier = Modifier
                .padding(top = 2.dp)
                .size(20.dp)
                .clip(CircleShape)
                .border(
                    width = 1.7.dp,
                    color = if (selected) FullAppColors.TextPrimary else FullAppColors.TextSecondary,
                    shape = CircleShape,
                ),
            contentAlignment = Alignment.Center,
        ) {
            if (selected) {
                Box(
                    modifier = Modifier
                        .size(10.dp)
                        .clip(CircleShape)
                        .background(FullAppColors.TextPrimary),
                )
            }
        }
        Spacer(Modifier.width(12.dp))
        Column(modifier = Modifier.weight(1f)) {
            Text(
                text = label,
                color = FullAppColors.TextPrimary,
                fontSize = 15.sp,
                lineHeight = 20.sp,
                fontWeight = if (selected) FontWeight.Medium else FontWeight.Normal,
            )
            if (recommended) {
                Spacer(Modifier.height(6.dp))
                Box(
                    modifier = Modifier
                        .clip(RoundedCornerShape(8.dp))
                        .background(FullAppColors.RecommendedBg)
                        .padding(horizontal = 8.dp, vertical = 3.dp),
                ) {
                    Text(
                        text = "Recommended",
                        color = FullAppColors.Recommended,
                        fontSize = 11.5.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
            }
        }
    }
}

private const val OTHER_KEY = "__other__"
