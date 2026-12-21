package tech.vannevar.fullapp

import android.Manifest
import android.annotation.SuppressLint
import android.content.Intent
import android.content.pm.PackageManager
import android.graphics.Color
import android.net.Uri
import android.os.Bundle
import android.view.ViewGroup
import android.webkit.WebSettings
import android.webkit.WebView
import androidx.activity.ComponentActivity
import androidx.activity.OnBackPressedCallback
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.navigationBarsPadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.viewinterop.AndroidView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.launch
import org.json.JSONObject

// r[impl android.native-app.full-app-zero-chrome]
// r[impl android.native-app.chat-voice-composer]
// r[impl android.native-app.needs-you-deck]
// r[impl android.rendertree.thin-shell-wiring]
/**
 * Thin edge-to-edge Android OS host activity.
 *
 * Kotlin owns ONLY the OS edge: window insets, IME, `SpeechRecognizer` voice
 * capture, system back gesture, `FrameMetricsLatencyBench`, Vulkan surface
 * hand-off, `ExternalDaemonClient` transport, and `memex://` intent dispatch.
 * Every feature screen (`fleet.memex` Agent Chat, Needs-You Deck, Daily Note)
 * is driven from Lina through the single generic [RenderTreeCompose]
 * interpreter.
 */
class FullAppActivity : ComponentActivity() {
    private val routeState = mutableStateOf(FullAppPageRoute.FLEET_CHAT)
    private val webViewBenchMode = mutableStateOf(false)
    private val renderState = mutableStateOf<RenderSessionUiState>(RenderSessionUiState.Idle)
    private val voiceState = mutableStateOf(VoiceComposerState())
    private val connectionState = mutableStateOf(ConnectionStatus.DISCONNECTED)
    private val adapterUrlState = mutableStateOf("")
    private val adapterErrorState = mutableStateOf("")
    private val pairedHostLabelState = mutableStateOf("")
    private val qrScannerNoteState = mutableStateOf("")
    private val sessionController = RenderTreeSessionController(
        backend = NativeRenderTreeBackend,
        viewerId = "android-phone",
    )

    private lateinit var voiceController: VoiceCaptureController
    private lateinit var irohTransport: IrohP2pDaemonTransport
    private val activityScope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private var daemonClient: ExternalDaemonClient? = null
    private var activeEndpoint: String = ""
    private var isActivityForeground: Boolean = false
    private var frameBench: FrameMetricsLatencyBench? = null
    private var benchReported: Boolean = false

    private val micPermissionLauncher = registerForActivityResult(
        ActivityResultContracts.RequestPermission(),
    ) { granted ->
        voiceController.onMicPermissionResult(granted)
    }

    private val qrScanLauncher = registerForActivityResult(
        ActivityResultContracts.StartActivityForResult(),
    ) { result ->
        val scanned = result.data?.getStringExtra("SCAN_RESULT")
            ?: result.data?.dataString
            ?: ""
        if (scanned.isNotBlank()) {
            pairWithQrTicket(scanned)
        } else {
            qrScannerNoteState.value = "Scan canceled; paste a memex-pair://v1# ticket below."
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(
            statusBarStyle = SystemBarStyle.dark(Color.parseColor("#0F1012")),
            navigationBarStyle = SystemBarStyle.dark(Color.parseColor("#0F1012")),
        )

        onBackPressedDispatcher.addCallback(
            this,
            object : OnBackPressedCallback(true) {
                override fun handleOnBackPressed() {
                    if (routeState.value != FullAppPageRoute.FLEET_CHAT) {
                        openRoute(FullAppPageRoute.FLEET_CHAT)
                    } else {
                        isEnabled = false
                        onBackPressedDispatcher.onBackPressed()
                    }
                }
            },
        )

        irohTransport = IrohP2pDaemonTransport(
            vault = AndroidKeyStorePairingVault(this),
            backend = NativeIrohP2pBackend,
        )

        voiceController = VoiceCaptureController(
            context = this,
            onStateChanged = { nextVoice ->
                voiceState.value = nextVoice
            },
            onTranscriptCommitted = { merged ->
                commitVoiceTranscriptToFace(merged)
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
                    RenderTreeShellHost(
                        state = renderState.value,
                        voice = voiceState.value,
                        connectionStatus = connectionState.value,
                        configuredUrl = adapterUrlState.value,
                        pairedHostLabel = pairedHostLabelState.value,
                        adapterError = adapterErrorState.value,
                        qrScannerNote = qrScannerNoteState.value,
                        onConfigureAdapter = ::configureAdapterEndpoint,
                        onPairQrTicket = ::pairWithQrTicket,
                        onRequestQrScan = ::launchQrCameraScanner,
                        onUnpairIroh = ::unpairIrohPeer,
                        onEvent = ::dispatchFaceEvent,
                        onHostEdgeAction = ::handleHostEdgeAction,
                        onLinkClick = ::handleLinkClick,
                        onStopVoice = { voiceController.stopAndKeepDraft() },
                        onCancelVoice = { voiceController.cancel() },
                        onRetry = { openRoute(routeState.value) },
                    )
                }
            }
        }
    }

    override fun onResume() {
        super.onResume()
        isActivityForeground = true
    }

    override fun onPause() {
        isActivityForeground = false
        super.onPause()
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
        if (::irohTransport.isInitialized) {
            irohTransport.disconnect(clearSavedPairing = false)
        }
        sessionController.close()
        activityScope.cancel()
        voiceController.release()
        super.onDestroy()
    }

    private fun applyIntent(intent: Intent?) {
        val rawData = intent?.dataString?.trim().orEmpty()
        val pairExtra = intent?.getStringExtra("pair_ticket")?.trim().orEmpty()
        val incomingPair = when {
            pairExtra.isNotEmpty() -> pairExtra
            PairingTicketCodec.isPairingUri(rawData) -> rawData
            intent?.data?.host.equals("pair", ignoreCase = true) ->
                intent?.data?.getQueryParameter("ticket")?.trim().orEmpty()
            else -> ""
        }
        val nextRoute = resolveRoute(intent)
        val benchWebView = intent?.getBooleanExtra("bench_webview", false) == true
        webViewBenchMode.value = benchWebView
        if (!benchWebView) {
            openRoute(nextRoute)
        }
        attachDaemonAndBench(intent, benchWebView)
        if (incomingPair.isNotEmpty()) {
            pairWithQrTicket(incomingPair)
        }
    }

    private fun openRoute(route: FullAppPageRoute) {
        routeState.value = route
        val existingSnap = sessionController.currentSnapshot()
        if (existingSnap != null && existingSnap.pageId == "agents/fleet" &&
            (route == FullAppPageRoute.FLEET_CHAT || route == FullAppPageRoute.FLEET_NEEDS_YOU)
        ) {
            val navAction = if (route == FullAppPageRoute.FLEET_NEEDS_YOU) "ui:0/0/3" else "ui:0/0/0"
            dispatchFaceEvent(RtUiEvent.Click(target = "c1", action = navAction))
            return
        }
        val (pageId, memexText) = RenderTreePageCatalog.loadPageSource(this, route)
        activityScope.launch {
            val nextState = kotlinx.coroutines.withContext(Dispatchers.Default) {
                val loaded = sessionController.openPage(
                    pageId = pageId,
                    memexText = memexText,
                )
                if (route == FullAppPageRoute.FLEET_NEEDS_YOU && loaded is RenderSessionUiState.Ready) {
                    sessionController.dispatch(RtUiEvent.Click(target = "c1", action = "ui:0/0/3"))
                } else {
                    loaded
                }
            }
            renderState.value = nextState
        }
    }

    private fun dispatchFaceEvent(event: RtUiEvent) {
        activityScope.launch {
            val nextState = kotlinx.coroutines.withContext(Dispatchers.Default) {
                sessionController.dispatch(event)
            }
            renderState.value = nextState
        }
    }

    private fun handleHostEdgeAction(action: String): Boolean = when (action) {
        "os:open-pages" -> {
            openMemexPages()
            true
        }

        "os:daily-note" -> {
            openRoute(FullAppPageRoute.DAILY_NOTE)
            true
        }

        "os:fleet-chat" -> {
            openRoute(FullAppPageRoute.FLEET_CHAT)
            true
        }

        "os:voice-toggle" -> {
            if (voiceState.value.mode == VoiceMode.RECORDING) {
                voiceController.stopAndKeepDraft()
            } else {
                voiceController.start("")
            }
            true
        }

        else -> false
    }

    private fun handleLinkClick(href: String) {
        if (href.startsWith("memex://") || href.startsWith("https://")) {
            val viewIntent = Intent(Intent.ACTION_VIEW, Uri.parse(href))
            runCatching { startActivity(viewIntent) }
        }
    }

    private fun commitVoiceTranscriptToFace(merged: String) {
        val snap = sessionController.currentSnapshot() ?: return
        val firstCard = snap.trees.entries.firstOrNull() ?: return
        val inputField = findFirstInputField(firstCard.value) ?: return
        dispatchFaceEvent(
            RtUiEvent.Input(
                target = firstCard.key,
                field = inputField,
                value = merged,
                commit = false,
            ),
        )
    }

    private fun findFirstInputField(node: RtNode): String? {
        if ((node.el == "input" || node.el == "textarea") && node.options.isEmpty() && !node.field.isNullOrBlank()) {
            return node.field
        }
        for (kid in node.kids) {
            val found = findFirstInputField(kid)
            if (found != null) return found
        }
        return null
    }

    private fun configureAdapterEndpoint(rawUrl: String, rawToken: String) {
        val trimmedUrl = rawUrl.trim()
        val prefs = getSharedPreferences("fullapp_daemon_prefs", MODE_PRIVATE)
        val tokenStore = DaemonTokenStore(this)
        if (trimmedUrl.isEmpty()) {
            daemonClient?.stopEventStream()
            daemonClient = null
            activeEndpoint = ""
            adapterUrlState.value = ""
            adapterErrorState.value = ""
            connectionState.value = ConnectionStatus.DISCONNECTED
            prefs.edit().remove("adapter_url").apply()
            tokenStore.clear()
            syncDaemonConnectionToFace()
            return
        }
        if (!ExternalDaemonContract.isAllowedEndpointUrl(trimmedUrl)) {
            adapterErrorState.value = "Adapter URL must use https:// or loopback/mesh http://."
            return
        }
        adapterErrorState.value = ""
        prefs.edit().putString("adapter_url", trimmedUrl).apply()
        if (rawToken.isNotBlank()) {
            tokenStore.saveToken(rawToken)
        }
        connectAdapterEndpoint(trimmedUrl)
    }

    private fun connectAdapterEndpoint(endpoint: String) {
        if (endpoint == activeEndpoint && daemonClient != null) return
        daemonClient?.stopEventStream()
        activeEndpoint = endpoint
        adapterUrlState.value = endpoint
        val tokenStore = DaemonTokenStore(this)
        val client = ExternalDaemonClient(
            baseUrl = endpoint,
            tokenProvider = { tokenStore.loadToken() },
            onEvent = { ev ->
                NeedsYouNotificationManager.maybeNotifyFromStreamEvent(
                    context = this,
                    event = ev,
                    isAppInForeground = isActivityForeground,
                )
                syncDaemonConnectionToFace()
            },
        )
        daemonClient = client
        activityScope.launch {
            client.connectionStatus.collectLatest { status ->
                connectionState.value = status
                syncDaemonConnectionToFace()
            }
        }
        client.startEventStream(activityScope)
        syncDaemonConnectionToFace()
    }

    // r[impl android.iroh.qr-pairing]
    private fun pairWithQrTicket(rawTicket: String) {
        val trimmed = rawTicket.trim()
        if (trimmed.isEmpty()) {
            adapterErrorState.value = "Paste or scan a memex-pair://v1# QR ticket."
            return
        }
        adapterErrorState.value = ""
        qrScannerNoteState.value = ""
        activityScope.launch {
            connectionState.value = ConnectionStatus.RECONNECTING
            val outcome = kotlinx.coroutines.withContext(Dispatchers.IO) {
                irohTransport.pairAndConnect(trimmed)
            }
            when (outcome) {
                is P2pTransportResult.Ok -> {
                    pairedHostLabelState.value = outcome.data.hostId
                    attachIrohDaemonClient()
                }
                is P2pTransportResult.Err -> {
                    connectionState.value = ConnectionStatus.DISCONNECTED
                    adapterErrorState.value = "Pairing rejected (${outcome.code}): ${outcome.message}"
                    syncDaemonConnectionToFace()
                }
            }
        }
    }

    private fun launchQrCameraScanner() {
        if (!packageManager.hasSystemFeature(PackageManager.FEATURE_CAMERA_ANY)) {
            qrScannerNoteState.value = "No camera on this device; paste a memex-pair://v1# ticket below."
            return
        }
        val scanIntent = Intent("com.google.zxing.client.android.SCAN")
            .putExtra("SCAN_MODE", "QR_CODE_MODE")
        if (scanIntent.resolveActivity(packageManager) != null) {
            qrScanLauncher.launch(scanIntent)
        } else {
            qrScannerNoteState.value = "Camera scanner app unavailable; paste a memex-pair://v1# ticket below."
        }
    }

    private fun unpairIrohPeer() {
        daemonClient?.stopEventStream()
        daemonClient = null
        irohTransport.disconnect(clearSavedPairing = true)
        pairedHostLabelState.value = ""
        adapterErrorState.value = ""
        connectionState.value = ConnectionStatus.DISCONNECTED
        syncDaemonConnectionToFace()
    }

    private fun attachIrohDaemonClient() {
        daemonClient?.stopEventStream()
        activeEndpoint = ""
        val client = ExternalDaemonClient(
            baseUrl = "",
            tokenProvider = { null },
            onEvent = { ev ->
                NeedsYouNotificationManager.maybeNotifyFromStreamEvent(
                    context = this,
                    event = ev,
                    isAppInForeground = isActivityForeground,
                )
                syncDaemonConnectionToFace()
            },
            p2pTransport = irohTransport,
        )
        daemonClient = client
        activityScope.launch {
            client.connectionStatus.collectLatest { status ->
                connectionState.value = status
                syncDaemonConnectionToFace()
            }
        }
        client.startEventStream(activityScope)
        syncDaemonConnectionToFace()
    }

    private fun attachDaemonAndBench(intent: Intent?, benchWebView: Boolean) {
        val prefs = getSharedPreferences("fullapp_daemon_prefs", MODE_PRIVATE)
        val intentEndpoint = intent?.getStringExtra("adapter_url")?.trim().orEmpty()
        val savedEndpoint = prefs.getString("adapter_url", "")?.trim().orEmpty()
        val endpoint = intentEndpoint.ifEmpty { savedEndpoint }
        val savedPairing = AndroidKeyStorePairingVault(this).loadPairing()
        if (savedPairing != null && intentEndpoint.isEmpty()) {
            pairedHostLabelState.value = savedPairing.hostId
            activityScope.launch {
                val res = kotlinx.coroutines.withContext(Dispatchers.IO) {
                    irohTransport.reconnectPersisted()
                }
                when (res) {
                    is P2pTransportResult.Ok -> attachIrohDaemonClient()
                    is P2pTransportResult.Err -> {
                        connectionState.value = ConnectionStatus.DISCONNECTED
                        adapterErrorState.value = "iroh peer offline (${res.code}): ${res.message}"
                        syncDaemonConnectionToFace()
                    }
                }
            }
        } else if (endpoint.isNotEmpty() && ExternalDaemonContract.isAllowedEndpointUrl(endpoint)) {
            if (intentEndpoint.isNotEmpty()) {
                prefs.edit().putString("adapter_url", intentEndpoint).apply()
            }
            connectAdapterEndpoint(endpoint)
        } else if (daemonClient != null && !benchWebView) {
            syncDaemonConnectionToFace()
        }

        if (intent?.getBooleanExtra("bench_framemetrics", false) == true || benchWebView) {
            frameBench?.detach()
            benchReported = false
            val defaultLabel = if (benchWebView) "webview-chat" else "native-rendertree-compose"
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

    private fun syncDaemonConnectionToFace() {
        val snap = sessionController.currentSnapshot() ?: return
        if (snap.pageId != "agents/fleet") return
        val existing = snap.localState["c1"]?.get("ui.FleetPage")
        if (existing.isNullOrBlank()) return
        val seat = runCatching { JSONObject(existing) }.getOrNull() ?: return
        seat.put("conn_status", connectionState.value.badgeLabel)
        activityScope.launch {
            val nextState = kotlinx.coroutines.withContext(Dispatchers.Default) {
                // Viewer-local update: 0 CRDT writes.
                sessionController.updateLocals(
                    listOf(RtLocalWrite(card = "c1", key = "ui.FleetPage", value = seat.toString())),
                )
            }
            renderState.value = nextState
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

    private fun resolveRoute(intent: Intent?): FullAppPageRoute {
        val host = intent?.data?.host.orEmpty()
        return when {
            host.equals("needs-you", ignoreCase = true) -> FullAppPageRoute.FLEET_NEEDS_YOU
            host.equals("daily-note", ignoreCase = true) -> FullAppPageRoute.DAILY_NOTE
            else -> FullAppPageRoute.FLEET_CHAT
        }
    }

    private fun openMemexPages() {
        val pagesIntent = Intent(Intent.ACTION_VIEW, Uri.parse("memex://pages"))
            .setPackage(packageName)
        runCatching { startActivity(pagesIntent) }
    }
}

@Composable
private fun RenderTreeShellHost(
    state: RenderSessionUiState,
    voice: VoiceComposerState,
    connectionStatus: ConnectionStatus,
    configuredUrl: String,
    pairedHostLabel: String,
    adapterError: String,
    qrScannerNote: String,
    onConfigureAdapter: (url: String, token: String) -> Unit,
    onPairQrTicket: (rawTicket: String) -> Unit,
    onRequestQrScan: () -> Unit,
    onUnpairIroh: () -> Unit,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    onStopVoice: () -> Unit,
    onCancelVoice: () -> Unit,
    onRetry: () -> Unit,
) {
    var showAdapterConfig by remember { mutableStateOf(false) }
    var draftUrl by remember(configuredUrl) { mutableStateOf(configuredUrl) }
    var draftToken by remember { mutableStateOf("") }
    var draftQrTicket by remember { mutableStateOf("") }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(FullAppColors.Background)
            .statusBarsPadding()
            .navigationBarsPadding()
            .imePadding()
            .padding(horizontal = 14.dp, vertical = 10.dp),
        verticalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        if (connectionStatus != ConnectionStatus.CONNECTED) {
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(FullAppColors.SurfaceElevated)
                    .border(FullAppSpacing.Hairline, FullAppColors.Border, RoundedCornerShape(12.dp))
                    .padding(horizontal = 12.dp, vertical = 8.dp),
                verticalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = when {
                            connectionStatus == ConnectionStatus.CONNECTED_IROH ->
                                "${connectionStatus.badgeLabel} · ${pairedHostLabel.ifBlank { "peer" }}"
                            pairedHostLabel.isNotBlank() ->
                                "${connectionStatus.badgeLabel} · iroh ($pairedHostLabel)"
                            configuredUrl.isBlank() ->
                                "DISCONNECTED · Pair via QR or set adapter URL"
                            else ->
                                "${connectionStatus.badgeLabel} · $configuredUrl"
                        },
                        color = if (connectionStatus == ConnectionStatus.CONNECTED_IROH) {
                            FullAppColors.Accent
                        } else {
                            FullAppColors.NeedsYou
                        },
                        fontSize = 12.sp,
                        fontWeight = FontWeight.Medium,
                    )
                    Text(
                        text = if (showAdapterConfig) "Close" else if (connectionStatus == ConnectionStatus.CONNECTED_IROH) "Pairing" else "Connect",
                        color = FullAppColors.Accent,
                        fontSize = 12.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.clickable { showAdapterConfig = !showAdapterConfig },
                    )
                }
                if (showAdapterConfig) {
                    BasicTextField(
                        value = draftQrTicket,
                        onValueChange = { draftQrTicket = it },
                        singleLine = true,
                        textStyle = TextStyle(color = FullAppColors.TextPrimary, fontSize = 13.sp),
                        cursorBrush = SolidColor(FullAppColors.Accent),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(FullAppColors.Background)
                            .border(FullAppSpacing.Hairline, FullAppColors.Border, RoundedCornerShape(8.dp))
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        decorationBox = { inner ->
                            if (draftQrTicket.isEmpty()) {
                                Text(
                                    text = "QR Pairing Ticket (memex-pair://v1#... or #t=pair...)",
                                    color = FullAppColors.TextSecondary,
                                    fontSize = 12.sp,
                                )
                            }
                            inner()
                        },
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = "Scan QR",
                            color = FullAppColors.Accent,
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.clickable(onClick = onRequestQrScan),
                        )
                        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                            if (pairedHostLabel.isNotBlank()) {
                                Text(
                                    text = "Unpair",
                                    color = FullAppColors.Offline,
                                    fontSize = 12.5.sp,
                                    fontWeight = FontWeight.SemiBold,
                                    modifier = Modifier.clickable {
                                        onUnpairIroh()
                                        draftQrTicket = ""
                                    },
                                )
                            }
                            Text(
                                text = "Pair via iroh",
                                color = FullAppColors.Accent,
                                fontSize = 12.5.sp,
                                fontWeight = FontWeight.SemiBold,
                                modifier = Modifier.clickable {
                                    onPairQrTicket(draftQrTicket)
                                    draftQrTicket = ""
                                },
                            )
                        }
                    }
                    if (qrScannerNote.isNotBlank()) {
                        Text(text = qrScannerNote, color = FullAppColors.TextSecondary, fontSize = 11.5.sp)
                    }
                    BasicTextField(
                        value = draftUrl,
                        onValueChange = { draftUrl = it },
                        singleLine = true,
                        textStyle = TextStyle(color = FullAppColors.TextPrimary, fontSize = 13.sp),
                        cursorBrush = SolidColor(FullAppColors.Accent),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(FullAppColors.Background)
                            .border(FullAppSpacing.Hairline, FullAppColors.Border, RoundedCornerShape(8.dp))
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        decorationBox = { inner ->
                            if (draftUrl.isEmpty()) {
                                Text(
                                    text = "Adapter URL (e.g. https://... or http://127.0.0.1:8793)",
                                    color = FullAppColors.TextSecondary,
                                    fontSize = 12.sp,
                                )
                            }
                            inner()
                        },
                    )
                    BasicTextField(
                        value = draftToken,
                        onValueChange = { draftToken = it },
                        singleLine = true,
                        textStyle = TextStyle(color = FullAppColors.TextPrimary, fontSize = 13.sp),
                        cursorBrush = SolidColor(FullAppColors.Accent),
                        modifier = Modifier
                            .fillMaxWidth()
                            .clip(RoundedCornerShape(8.dp))
                            .background(FullAppColors.Background)
                            .border(FullAppSpacing.Hairline, FullAppColors.Border, RoundedCornerShape(8.dp))
                            .padding(horizontal = 10.dp, vertical = 8.dp),
                        decorationBox = { inner ->
                            if (draftToken.isEmpty()) {
                                Text(
                                    text = "Bearer token (optional, stored in Android Keystore)",
                                    color = FullAppColors.TextSecondary,
                                    fontSize = 12.sp,
                                )
                            }
                            inner()
                        },
                    )
                    if (adapterError.isNotBlank()) {
                        Text(text = adapterError, color = FullAppColors.Offline, fontSize = 12.sp)
                    }
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.End,
                    ) {
                        Text(
                            text = "Save & Connect",
                            color = FullAppColors.Accent,
                            fontSize = 13.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.clickable {
                                onConfigureAdapter(draftUrl, draftToken)
                                draftToken = ""
                                if (ExternalDaemonContract.isAllowedEndpointUrl(draftUrl)) {
                                    showAdapterConfig = false
                                }
                            },
                        )
                    }
                }
            }
        }
        when (state) {
            RenderSessionUiState.Idle -> {
                Box(modifier = Modifier.weight(1f).fillMaxWidth(), contentAlignment = Alignment.Center) {
                    Text(text = "Loading Lina page…", color = FullAppColors.TextSecondary, fontSize = 14.sp)
                }
            }

            is RenderSessionUiState.Fault -> {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .clip(RoundedCornerShape(12.dp))
                        .background(FullAppColors.DangerBg)
                        .padding(12.dp),
                    verticalArrangement = Arrangement.spacedBy(6.dp),
                ) {
                    Text(
                        text = "RenderTree error (${state.code})",
                        color = FullAppColors.Offline,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(text = state.message, color = FullAppColors.TextPrimary, fontSize = 12.5.sp)
                    Text(
                        text = "Reload page",
                        color = FullAppColors.Accent,
                        fontSize = 12.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.clickable(onClick = onRetry),
                    )
                }
                val fallback = state.lastSnapshot
                if (fallback != null) {
                    RenderSnapshotTrees(
                        snapshot = fallback,
                        onEvent = onEvent,
                        onHostEdgeAction = onHostEdgeAction,
                        onLinkClick = onLinkClick,
                        modifier = Modifier.weight(1f),
                    )
                }
            }

            is RenderSessionUiState.Ready -> {
                RenderSnapshotTrees(
                    snapshot = state.snapshot,
                    onEvent = onEvent,
                    onHostEdgeAction = onHostEdgeAction,
                    onLinkClick = onLinkClick,
                    modifier = Modifier.weight(1f),
                )
            }
        }

        if (voice.mode != VoiceMode.IDLE) {
            OsVoiceCaptureStrip(
                voice = voice,
                onStop = onStopVoice,
                onCancel = onCancelVoice,
            )
        }
    }
}

@Composable
private fun RenderSnapshotTrees(
    snapshot: RenderTreeSnapshotModel,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    Column(
        modifier = modifier
            .fillMaxWidth()
            .verticalScroll(rememberScrollState()),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        snapshot.trees.forEach { (cardId, tree) ->
            RenderTreeCompose(
                cardId = cardId,
                root = tree,
                onEvent = onEvent,
                onHostEdgeAction = onHostEdgeAction,
                onLinkClick = onLinkClick,
            )
        }
    }
}

/**
 * Thin OS edge overlay for active `SpeechRecognizer` voice capture (live
 * waveform bars + `mm:ss` timer + permission/unavailable fallback note).
 */
@Composable
private fun OsVoiceCaptureStrip(
    voice: VoiceComposerState,
    onStop: () -> Unit,
    onCancel: () -> Unit,
) {
    val shape = RoundedCornerShape(16.dp)
    Column(
        modifier = Modifier
            .fillMaxWidth()
            .clip(shape)
            .background(FullAppColors.SurfaceElevated)
            .border(FullAppSpacing.Hairline, FullAppColors.Border, shape)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        if (voice.mode == VoiceMode.RECORDING) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Row(
                    horizontalArrangement = Arrangement.spacedBy(3.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    voice.amplitudeLevels.forEach { amp ->
                        Box(
                            modifier = Modifier
                                .width(3.dp)
                                .height((amp * 20f).coerceIn(4f, 20f).dp)
                                .clip(RoundedCornerShape(2.dp))
                                .background(FullAppColors.Accent),
                        )
                    }
                }
                Text(
                    text = VoiceStateMachine.formatElapsedMmSs(voice.elapsedMs),
                    color = FullAppColors.TextSecondary,
                    fontSize = 12.sp,
                )
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    Text(
                        text = "Cancel",
                        color = FullAppColors.TextSecondary,
                        fontSize = 13.sp,
                        modifier = Modifier.clickable(onClick = onCancel),
                    )
                    Text(
                        text = "Use",
                        color = FullAppColors.Accent,
                        fontSize = 13.sp,
                        fontWeight = FontWeight.SemiBold,
                        modifier = Modifier.clickable(onClick = onStop),
                    )
                }
            }
            val liveText = VoiceStateMachine.combinedTranscript(voice.settledText, voice.interimText)
            if (liveText.isNotEmpty()) {
                Text(text = liveText, color = FullAppColors.TextPrimary, fontSize = 13.5.sp)
            }
        } else if (voice.statusNote.isNotBlank()) {
            Text(text = voice.statusNote, color = FullAppColors.NeedsYou, fontSize = 12.5.sp)
        }
    }
}

@SuppressLint("SetJavaScriptEnabled")
@Composable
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
          </style>
        </head>
        <body>
          <header><b>Home</b><span>WebView Baseline</span></header>
          <main id="timeline">$rows</main>
        </body>
        </html>
    """.trimIndent()
}
