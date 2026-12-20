package tech.vannevar.fullapp

import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue

/**
 * Minimal Compose destination switcher connecting the two primary 100%-viewport
 * native views while preserving the existing WebView `.memex` viewer as a
 * separate destination.
 */
@Composable
fun FullAppNavigation(
    initialDestination: FullAppDestination,
    chatState: AgentChatUiState,
    needsYouItems: List<NeedsYouItem>,
    conflictBanner: String?,
    onBackToPages: () -> Unit,
    onDraftChange: (String) -> Unit,
    onSendText: (String) -> Unit,
    onStartVoice: () -> Unit,
    onStopVoice: () -> Unit,
    onCancelVoice: () -> Unit,
    onAttachClick: () -> Unit,
    onStatusChange: (NeedsYouItem, ItemLifecycleStatus) -> Unit,
    onSubmitDecision: (NeedsYouItem, List<String>) -> Unit,
    onDismissConflict: () -> Unit,
) {
    var destination by remember(initialDestination) { mutableStateOf(initialDestination) }
    var selectedItemIndex by remember { mutableIntStateOf(0) }

    when (destination) {
        FullAppDestination.CHAT -> {
            AgentChatScreen(
                state = chatState.copy(needsYouCount = needsYouItems.size),
                onBack = onBackToPages,
                onOpenNeedsYou = {
                    selectedItemIndex = 0
                    destination = FullAppDestination.NEEDS_YOU_DECK
                },
                onOpenMemexPages = onBackToPages,
                onDraftChange = onDraftChange,
                onSendText = onSendText,
                onStartVoice = onStartVoice,
                onStopVoice = onStopVoice,
                onCancelVoice = onCancelVoice,
                onAttachClick = onAttachClick,
                onOpenItem = { itemId ->
                    val idx = needsYouItems.indexOfFirst { it.id == itemId }
                    selectedItemIndex = if (idx >= 0) idx else 0
                    destination = FullAppDestination.NEEDS_YOU_DECK
                },
            )
        }

        FullAppDestination.NEEDS_YOU_DECK -> {
            NeedsYouDeckScreen(
                items = needsYouItems,
                initialIndex = selectedItemIndex,
                conflictBanner = conflictBanner,
                onBack = { destination = FullAppDestination.CHAT },
                onJumpToChat = { destination = FullAppDestination.CHAT },
                onStatusChange = onStatusChange,
                onSubmitDecision = onSubmitDecision,
                onDismissConflict = onDismissConflict,
            )
        }
    }
}
