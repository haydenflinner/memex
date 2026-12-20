package tech.vannevar.fullapp

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.WebSettings
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.runtime.mutableStateOf
import androidx.compose.ui.Modifier
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch

// r[impl android.native-app.full-app-zero-chrome]
// r[impl android.native-app.chat-voice-composer]
// r[impl android.native-app.needs-you-deck]
/**
 * Edge-to-edge full-app Jetpack Compose host activity. Runs at 100% viewport
 * with zero reader-view chrome and hands off `.memex` document routes to the
 * existing WebView viewer via the `memex://` intent scheme.
 */
class FullAppActivity : ComponentActivity() {
    private val destinationState = mutableStateOf(FullAppDestination.CHAT)
    private val webViewBenchMode = mutableStateOf(false)
    private val chatState = mutableStateOf(AgentChatUiState())
    private val needsYouItems = mutableStateOf<List<NeedsYouItem>>(emptyList())
    private val conflictBanner = mutableStateOf<String?>(null)
    private lateinit var voiceController: VoiceCaptureController
    private val activityScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var daemonClient: ExternalDaemonClient? = null
    private var activeEndpoint: String = ""
    private var frameBench: FrameMetricsLatencyBench? = null
    private var benchReported: Boolean = false

    private val micPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        voiceController.onMicPermissionResult(granted)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.parseColor("#0F1012")),
            navigationBarStyle = SystemBarStyle.dark(Color.parseColor("#0F1012")),
        )

        voiceController = VoiceCaptureController(
            context = this,
            onStateChanged = { voiceState ->
                chatState.value = chatState.value.copy(voice = voiceState)
            },
            onTranscriptCommitted = { merged ->
                chatState.value = chatState.value.copy(draftText = merged)
            },
            onRequestMicPermission = {
                micPermissionLauncher.launch(Manifest.permission.RECORD_AUDIO)
            },
        )

        applyIntent(intent)

        setContent {
            FullAppTheme {
                if (webViewBenchMode.value) {
                    WebViewBenchHost(
                        modifier = Modifier
                            .fillMaxSize()
                            .background(FullAppColors.Background)
                            .statusBarsPadding()
                            .navigationBarsPadding()
                            .imePadding(),
                    )
                } else {
                    FullAppNavigation(
                        initialDestination = destinationState.value,
                        chatState = chatState.value,
                        needsYouItems = needsYouItems.value,
                        conflictBanner = conflictBanner.value,
                        onBackToPages = ::openMemexPages,
                        onDraftChange = { draft ->
                            // Direct state update: 0ms debounce.
                            chatState.value = chatState.value.copy(draftText = draft)
                        },
                        onSendText = ::handleSendText,
                        onStartVoice = { voiceController.start(chatState.value.draftText) },
                        onStopVoice = { voiceController.stopAndKeepDraft() },
                        onCancelVoice = { voiceController.cancel() },
                        onAttachClick = {
                            chatState.value = chatState.value.copy(
                                errorBanner = "Attach a file once connected to an adapter.",
                            )
                        },
                        onStatusChange = ::handleStatusChange,
                        onSubmitDecision = ::handleSubmitDecision,
                        onDismissConflict = { conflictBanner.value = null },
                    )
                }
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        applyIntent(intent)
    }

    override fun onDestroy() {
        flushBenchIfNeeded()
        frameBench?.detach()
        daemonClient?.stopEventStream()
        activityScope.cancel()
        voiceController.release()
        super.onDestroy()
    }

    private fun applyIntent(intent: Intent?) {
        destinationState.value = resolveDestination(intent)
        val benchWebView = intent?.getBooleanExtra("bench_webview", false) == true
        webViewBenchMode.value = benchWebView
        attachDaemonAndBench(intent, benchWebView)
    }

    private fun attachDaemonAndBench(intent: Intent?, benchWebView: Boolean) {
        val endpoint = intent?.getStringExtra("adapter_url")?.trim().orEmpty()
        if (endpoint.isNotEmpty() && ExternalDaemonContract.isAllowedEndpointUrl(endpoint) && endpoint != activeEndpoint) {
            daemonClient?.stopEventStream()
            activeEndpoint = endpoint
            val tokenStore = DaemonTokenStore(this)
            val client = ExternalDaemonClient(
                baseUrl = endpoint,
                tokenProvider = { tokenStore.loadToken() },
                onEvent = { refreshDaemonSnapshot() },
            )
            daemonClient = client
            activityScope.launch {
                client.connectionStatus.collectLatest { status ->
                    chatState.value = chatState.value.copy(connectionStatus = status)
                }
            }
            client.startEventStream(activityScope)
            refreshDaemonSnapshot()
        } else if (daemonClient != null && !benchWebView) {
            refreshDaemonSnapshot()
        }

        if (intent?.getBooleanExtra("bench_framemetrics", false) == true || benchWebView) {
            frameBench?.detach()
            benchReported = false
            val defaultLabel = if (benchWebView) "webview-chat" else "native-compose"
            val label = intent?.getStringExtra("bench_label")?.takeIf { it.isNotBlank() } ?: defaultLabel
            val samples = intent?.getIntExtra("bench_samples", 180)?.coerceIn(10, 2_000) ?: 180
            val budgetMs = intent?.getDoubleExtra("bench_budget_ms", 16.667) ?: 16.667
            val bench = FrameMetricsLatencyBench(
                label = label,
                targetSamples = samples,
                frameBudgetMs = budgetMs,
                onComplete = { report ->
                    benchReported = true
                    recordBenchReport(report)
                },
            )
            frameBench = bench
            bench.attach(window)
        }
    }

    private fun recordBenchReport(report: FrameLatencyReport) {
        runCatching { FrameMetricsLatencyBench.writeReportFiles(filesDir, report) }
        FrameMetricsLatencyBench.emitLogcat(report)
    }

    private fun flushBenchIfNeeded() {
        val bench = frameBench ?: return
        if (benchReported) return
        val partial = bench.snapshot()
        if (partial.sampleCount > 0) {
            benchReported = true
            recordBenchReport(partial)
        }
    }

    private fun refreshDaemonSnapshot() {
        val client = daemonClient ?: return
        activityScope.launch {
            client.fetchChats().onSuccess { chats ->
                val primary = chats.firstOrNull { it.isHome } ?: chats.firstOrNull()
                if (primary != null) {
                    chatState.value = chatState.value.copy(
                        chatId = primary.id,
                        chatTitle = primary.title.ifBlank { "Home" },
                        botName = primary.botName.ifBlank { "Workspace" },
                        activitySubtitle = "Working",
                    )
                    client.fetchTimeline(primary.id).onSuccess { timeline ->
                        if (timeline.isNotEmpty()) {
                            chatState.value = chatState.value.copy(timeline = timeline)
                        }
                    }
                    client.fetchTasks(primary.id).onSuccess { tasks ->
                        chatState.value = chatState.value.copy(tasks = tasks)
                    }
                }
            }
            client.fetchItems(needsYouOnly = true).onSuccess { items ->
                needsYouItems.value = items
            }
            client.fetchWorkers().onSuccess { workers ->
                chatState.value = chatState.value.copy(workers = workers)
            }
        }
    }

    private fun resolveDestination(intent: Intent?): FullAppDestination {
        val host = intent?.data?.host.orEmpty()
        return if (host.equals("needs-you", ignoreCase = true)) {
            FullAppDestination.NEEDS_YOU_DECK
        } else {
            FullAppDestination.CHAT
        }
    }

    private fun handleSendText(text: String) {
        val trimmed = text.trim()
        if (trimmed.isEmpty()) return
        val clientMsgId = "local-${System.currentTimeMillis()}"
        // Optimistic local echo immediately on send.
        chatState.value = chatState.value.copy(
            draftText = "",
            errorBanner = null,
            timeline = chatState.value.timeline + TimelineEntry.UserMessage(
                stableKey = clientMsgId,
                text = trimmed,
            ),
        )
        val client = daemonClient ?: return
        val chatId = chatState.value.chatId.ifBlank { "home" }
        chatState.value = chatState.value.copy(sending = true)
        activityScope.launch {
            val result = client.sendMessage(chatId = chatId, text = trimmed, clientMsgId = clientMsgId)
            chatState.value = chatState.value.copy(
                sending = false,
                errorBanner = result.exceptionOrNull()?.let {
                    "Saved locally — adapter unreachable."
                },
            )
            if (result.isSuccess) {
                refreshDaemonSnapshot()
            }
        }
    }

    private fun handleStatusChange(item: NeedsYouItem, status: ItemLifecycleStatus) {
        val previous = needsYouItems.value
        needsYouItems.value = previous.map {
            if (it.id == item.id) it.copy(status = status) else it
        }
        val client = daemonClient ?: return
        val payload = ItemUpdatePayload(
            id = item.id,
            expectedVersion = item.version,
            status = status,
            waitingNote = if (status == ItemLifecycleStatus.WAITING) "Waiting from mobile" else null,
            cancelReason = if (status == ItemLifecycleStatus.CANCELED) "Canceled from mobile" else null,
        )
        activityScope.launch {
            applyReplyOutcome(item, previous, client.replyItem(payload))
        }
    }

    private fun handleSubmitDecision(item: NeedsYouItem, selectedOptions: List<String>) {
        val previous = needsYouItems.value
        needsYouItems.value = previous.filterNot { it.id == item.id }
        val client = daemonClient ?: return
        val payload = ItemUpdatePayload(
            id = item.id,
            expectedVersion = item.version,
            status = ItemLifecycleStatus.IN_PROGRESS,
            selectedOptions = selectedOptions,
        )
        activityScope.launch {
            applyReplyOutcome(item, previous, client.replyItem(payload))
        }
    }

    private fun applyReplyOutcome(
        item: NeedsYouItem,
        previous: List<NeedsYouItem>,
        outcome: DaemonReplyOutcome,
    ) {
        when (outcome) {
            is DaemonReplyOutcome.Accepted -> {
                conflictBanner.value = null
                val updated = outcome.item
                if (updated != null) {
                    needsYouItems.value = DaemonJsonCodec.sortNeedsYouQueue(
                        needsYouItems.value.map { if (it.id == updated.id) updated else it },
                    )
                }
                refreshDaemonSnapshot()
            }

            is DaemonReplyOutcome.VersionConflict -> {
                needsYouItems.value = previous
                conflictBanner.value =
                    "Version conflict on #${item.id} (expected v${outcome.expected}, server v${outcome.actual}) — refreshed."
                refreshDaemonSnapshot()
            }

            is DaemonReplyOutcome.Unauthorized -> {
                needsYouItems.value = previous
                conflictBanner.value = outcome.message
            }

            is DaemonReplyOutcome.ValidationFailed -> {
                needsYouItems.value = previous
                conflictBanner.value = outcome.message
            }

            is DaemonReplyOutcome.Offline -> {
                // Keep optimistic local change as clean offline fallback.
                conflictBanner.value = "Offline — update kept locally (${outcome.message})."
            }
        }
    }

    private fun openMemexPages() {
        val pagesIntent = Intent(Intent.ACTION_VIEW, Uri.parse("memex://pages"))
            .setPackage(packageName)
        runCatching { startActivity(pagesIntent) }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@androidx.compose.runtime.Composable
private fun WebViewBenchHost(modifier: Modifier = Modifier) {
    AndroidView(
        modifier = modifier,
        factory = { ctx ->
            WebView(ctx).apply {
                layoutParams = ViewGroup.LayoutParams(
                    ViewGroup.LayoutParams.MATCH_PARENT,
                    ViewGroup.LayoutParams.MATCH_PARENT,
                )
                setBackgroundColor(Color.parseColor("#0F1012"))
                settings.javaScriptEnabled = true
                settings.domStorageEnabled = true
                settings.cacheMode = WebSettings.LOAD_NO_CACHE
                loadDataWithBaseURL("https://app.vannevar.tech/", buildWebViewBenchHtml(), "text/html", "UTF-8", null)
            }
        },
    )
}

private fun buildWebViewBenchHtml(): String {
    val rows = buildString {
        for (i in 1..48) {
            append(
                """
                <div class="ev">
                  <div class="meta">Moved</div>
                  <div class="pill"><span class="dot"></span>Native GPU frame bench item #$i</div>
                  <div class="meta">to In progress</div>
                </div>
                <div class="msg">
                  Verified frame timing stage #$i with inline chip <code>FrameMetrics</code> and direct surface draw.
                </div>
                """.trimIndent(),
            )
        }
    }
    return """
        <!doctype html>
        <html>
        <head>
          <meta name="viewport" content="width=device-width,initial-scale=1,maximum-scale=1"/>
          <style>
            * { box-sizing: border-box; }
            html, body {
              margin: 0; padding: 0; height: 100%; background: #0F1012; color: #F3F4F6;
              font-family: -apple-system, Roboto, sans-serif; display: flex; flex-direction: column;
            }
            header {
              height: 56px; display: flex; align-items: center; justify-content: space-between;
              padding: 0 12px; border-bottom: 1px solid #23262C; flex-shrink: 0;
            }
            .btn {
              width: 36px; height: 36px; border-radius: 18px; background: #1F2227;
              display: flex; align-items: center; justify-content: center; font-size: 14px;
            }
            .title { text-align: center; }
            .title b { display: block; font-size: 16px; }
            .title span { font-size: 11.5px; color: #9CA3AF; }
            main {
              flex: 1; overflow-y: auto; -webkit-overflow-scrolling: touch;
              padding: 12px 16px; display: flex; flex-direction: column; gap: 10px;
            }
            .ev { display: flex; flex-direction: column; gap: 4px; }
            .meta { font-size: 13px; color: #9CA3AF; }
            .pill {
              display: inline-flex; align-items: center; gap: 7px; padding: 6px 10px;
              border-radius: 10px; background: #1F2227; color: #9CA3AF; font-size: 12.5px;
            }
            .dot { width: 7px; height: 7px; border-radius: 50%; background: #F59E0B; display: inline-block; }
            .msg { font-size: 15px; line-height: 22px; padding: 2px 0; }
            code {
              background: #24272D; border-radius: 6px; padding: 2px 6px; font-size: 13px;
              font-family: monospace;
            }
            .strips { padding: 6px 12px; display: flex; flex-direction: column; gap: 8px; flex-shrink: 0; }
            .strip {
              height: 42px; border-radius: 24px; background: #17191C; border: 1px solid #23262C;
              display: flex; align-items: center; justify-content: space-between; padding: 0 16px; font-size: 14px;
            }
            footer { padding: 8px 12px 12px; flex-shrink: 0; }
            .composer {
              height: 52px; border-radius: 28px; background: #17191C; border: 1px solid #2D3138;
              display: flex; align-items: center; padding: 0 8px; gap: 8px;
            }
            input {
              flex: 1; background: transparent; border: 0; outline: none; color: #F3F4F6; font-size: 15.5px;
            }
          </style>
        </head>
        <body>
          <header>
            <div class="btn">&lt;</div>
            <div class="title"><b>Home</b><span>workspace &middot; Working</span></div>
            <div class="btn">12</div>
          </header>
          <main id="timeline">$rows</main>
          <div class="strips">
            <div class="strip"><span>Tasks</span><span>3/3</span></div>
            <div class="strip"><span>3 workers</span><span>&gt;</span></div>
          </div>
          <footer>
            <div class="composer">
              <div class="btn">+</div>
              <input id="draft" placeholder="Ask anything" />
              <div class="btn">M</div>
            </div>
          </footer>
        </body>
        </html>
    """.trimIndent()
}
