package tech.vannevar.fullapp

/**
 * Immutable UI state models shared across the full-app native Compose views.
 * Zero WebView or reader-view dependencies.
 */
enum class FullAppDestination {
    CHAT,
    NEEDS_YOU_DECK,
}

enum class ConnectionStatus(val badgeLabel: String) {
    CONNECTED("Connected"),
    RECONNECTING("Reconnecting"),
    DISCONNECTED("DISCONNECTED"),
}

enum class ItemLifecycleStatus(val wireValue: String, val displayLabel: String) {
    NEEDS_YOU("needs-you", "Needs you"),
    IN_PROGRESS("in-progress", "In progress"),
    WAITING("waiting", "Waiting"),
    PLANNED("planned", "Planned"),
    DONE("done", "Done"),
    CANCELED("canceled", "Canceled");

    companion object {
        fun fromWire(value: String): ItemLifecycleStatus =
            entries.firstOrNull { it.wireValue.equals(value, ignoreCase = true) } ?: PLANNED
    }
}

sealed interface TimelineEntry {
    val stableKey: String

    data class CommentedEvent(
        override val stableKey: String,
        val targetLabel: String,
        val itemId: Long? = null,
    ) : TimelineEntry

    data class MovedEvent(
        override val stableKey: String,
        val targetLabel: String,
        val toStatus: String,
        val itemId: Long? = null,
    ) : TimelineEntry

    data class StartedEvent(
        override val stableKey: String,
        val title: String,
        val timeLabel: String,
        val itemId: Long? = null,
    ) : TimelineEntry

    data class MemoryUpdatedEvent(
        override val stableKey: String,
        val summary: String,
    ) : TimelineEntry

    data class WorkedSummary(
        override val stableKey: String,
        val durationLabel: String,
        val detail: String = "",
    ) : TimelineEntry

    data class UserMessage(
        override val stableKey: String,
        val text: String,
        val timeLabel: String = "",
    ) : TimelineEntry

    data class AssistantMessage(
        override val stableKey: String,
        val markdown: String,
        val streaming: Boolean = false,
        val timeLabel: String = "",
    ) : TimelineEntry
}

data class ChatTaskItem(
    val id: String,
    val title: String,
    val done: Boolean,
)

data class WorkerSummary(
    val id: String,
    val label: String,
    val host: String,
    val state: String,
)

data class AskOptionItem(
    val label: String,
    val detail: String = "",
    val recommended: Boolean = false,
)

data class AskQuestionItem(
    val id: String,
    val prompt: String,
    val options: List<AskOptionItem>,
    val multiSelect: Boolean = false,
)

data class NeedsYouItem(
    val id: Long,
    val version: Long,
    val botName: String,
    val chatId: String?,
    val chatTitle: String,
    val title: String,
    val description: String,
    val status: ItemLifecycleStatus,
    val updatedAtMs: Long,
    val questions: List<AskQuestionItem>,
)

data class VoiceComposerState(
    val mode: VoiceMode = VoiceMode.IDLE,
    val settledText: String = "",
    val interimText: String = "",
    val elapsedMs: Long = 0L,
    val amplitudeLevels: List<Float> = DEFAULT_WAVEFORM,
    val statusNote: String = "",
) {
    companion object {
        val DEFAULT_WAVEFORM = List(12) { 0.18f }
    }
}

enum class VoiceMode {
    IDLE,
    RECORDING,
    PERMISSION_DENIED,
    UNAVAILABLE,
}

data class AgentChatUiState(
    val chatId: String = "",
    val chatTitle: String = "Home",
    val botName: String = "",
    val activitySubtitle: String = "Idle",
    val connectionStatus: ConnectionStatus = ConnectionStatus.DISCONNECTED,
    val timeline: List<TimelineEntry> = emptyList(),
    val tasks: List<ChatTaskItem> = emptyList(),
    val workers: List<WorkerSummary> = emptyList(),
    val needsYouCount: Int = 0,
    val draftText: String = "",
    val voice: VoiceComposerState = VoiceComposerState(),
    val sending: Boolean = false,
    val errorBanner: String? = null,
)
