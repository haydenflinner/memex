package tech.vannevar.fullapp

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Base64
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.BufferedReader
import java.io.InputStreamReader
import java.net.HttpURLConnection
import java.net.URI
import java.net.URL
import java.nio.charset.StandardCharsets
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

// r[impl android.native-app.ext-daemon-client]
/**
 * Generic loopback / HTTPS / private-mesh client speaking the normalized
 * `memex.ext_adapter.v1` contract. Zero coupling to any specific external
 * daemon name or hardcoded host address.
 */
object ExternalDaemonContract {
    const val PROTOCOL = "memex.ext_adapter.v1"
    const val MAX_WAIT_NOTE_CHARS = 200
    const val MAX_ASK_QUESTION_CHARS = 140
    const val MAX_BACKOFF_MS = 15_000L

    /** Exponential backoff sequence: 1s -> 2s -> 4s -> 8s -> 15s (capped). */
    fun reconnectBackoffMs(attempt: Int): Long {
        val clamped = attempt.coerceIn(0, 10)
        val raw = 1_000L shl clamped.coerceAtMost(5)
        return raw.coerceAtMost(MAX_BACKOFF_MS)
    }

    /**
     * Permit HTTPS for any host, and permit plain HTTP strictly for loopback
     * or RFC 6598 CGNAT addresses used by private encrypted mesh tunnels.
     */
    fun isAllowedEndpointUrl(rawUrl: String): Boolean {
        val trimmed = rawUrl.trim()
        if (trimmed.isEmpty()) return false
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return false
        val scheme = uri.scheme?.lowercase() ?: return false
        val host = uri.host?.lowercase() ?: return false
        if (host.isEmpty()) return false
        return when (scheme) {
            "https" -> true
            "http" -> isLoopbackOrPrivateMeshHost(host)
            else -> false
        }
    }

    private fun isLoopbackOrPrivateMeshHost(host: String): Boolean {
        val bare = host.removePrefix("[").removeSuffix("]")
        if (bare == "localhost" || bare == "127.0.0.1" || bare == "::1" || bare == "10.0.2.2") {
            return true
        }
        val parts = bare.split('.')
        if (parts.size != 4) return false
        val octets = parts.map { it.toIntOrNull() ?: return false }
        if (octets.any { it !in 0..255 }) return false
        return octets[0] == 100 && octets[1] in 64..127
    }
}

sealed interface DaemonReplyOutcome {
    data class Accepted(val item: NeedsYouItem?) : DaemonReplyOutcome
    data class VersionConflict(val expected: Long, val actual: Long, val message: String) : DaemonReplyOutcome
    data class Unauthorized(val message: String) : DaemonReplyOutcome
    data class ValidationFailed(val message: String) : DaemonReplyOutcome
    data class Offline(val message: String) : DaemonReplyOutcome
}

data class DaemonHealthDto(
    val ok: Boolean,
    val protocol: String,
    val adapterKind: String,
    val online: Boolean,
    val detail: String,
    val checkedAtMs: Long,
)

data class DaemonStreamEvent(
    val seq: Long,
    val kind: String,
    val entityId: String,
    val tsMs: Long,
    val payloadJson: String,
)

data class DaemonChatDto(
    val id: String,
    val botName: String,
    val title: String,
    val isHome: Boolean,
    val lastActivityMs: Long,
    val lastSaid: String,
    val latestSeq: Long,
)

data class ItemUpdatePayload(
    val id: Long,
    val expectedVersion: Long,
    val status: ItemLifecycleStatus? = null,
    val comment: String? = null,
    val waitingNote: String? = null,
    val cancelReason: String? = null,
    val selectedOptions: List<String> = emptyList(),
)

/**
 * Pure JVM-testable JSON codec and validation logic for the generic daemon
 * adapter contract.
 */
object DaemonJsonCodec {
    fun validateItemUpdate(req: ItemUpdatePayload): String? {
        if (req.expectedVersion < 1L) {
            return "expected_version must be >= 1"
        }
        if (req.status == ItemLifecycleStatus.WAITING) {
            val note = req.waitingNote?.trim().orEmpty()
            if (note.isEmpty()) {
                return "waiting status requires a note"
            }
            if (note.length > ExternalDaemonContract.MAX_WAIT_NOTE_CHARS) {
                return "waiting note exceeds ${ExternalDaemonContract.MAX_WAIT_NOTE_CHARS} characters"
            }
        }
        if (req.status == ItemLifecycleStatus.CANCELED) {
            val reason = req.cancelReason?.trim().orEmpty()
            if (reason.isEmpty()) {
                return "canceled status requires a reason"
            }
        }
        return null
    }

    fun encodeItemUpdate(req: ItemUpdatePayload): String {
        val obj = JSONObject()
            .put("id", req.id)
            .put("expected_version", req.expectedVersion)
        req.status?.let { obj.put("status", it.wireValue) }
        req.comment?.let { obj.put("comment", it) }
        req.waitingNote?.let { obj.put("waiting_note", it) }
        req.cancelReason?.let { obj.put("cancel_reason", it) }
        val options = JSONArray()
        req.selectedOptions.forEach { options.put(it) }
        obj.put("selected_options", options)
        obj.put("attachments", JSONArray())
        return obj.toString()
    }

    fun encodeSendMessage(
        chatId: String,
        text: String,
        clientMsgId: String,
        attachments: List<String> = emptyList(),
    ): String {
        val arr = JSONArray()
        attachments.forEach { arr.put(it) }
        return JSONObject()
            .put("chat_id", chatId)
            .put("text", text)
            .put("client_msg_id", clientMsgId)
            .put("attachments", arr)
            .toString()
    }

    fun parseHealth(json: String): DaemonHealthDto {
        val obj = JSONObject(json)
        return DaemonHealthDto(
            ok = obj.optBoolean("ok", false),
            protocol = obj.optString("protocol", ""),
            adapterKind = obj.optString("adapter_kind", ""),
            online = obj.optBoolean("online", false),
            detail = obj.optString("detail", ""),
            checkedAtMs = obj.optLong("checked_at_ms", 0L),
        )
    }

    fun parseChats(json: String): List<DaemonChatDto> {
        val arr = extractArray(json, "chats")
        val out = mutableListOf<DaemonChatDto>()
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            out += DaemonChatDto(
                id = obj.optString("id", ""),
                botName = obj.optString("bot_name", ""),
                title = obj.optString("title", "Chat"),
                isHome = obj.optBoolean("is_home", false),
                lastActivityMs = obj.optLong("last_activity_ms", 0L),
                lastSaid = obj.optString("last_said", ""),
                latestSeq = obj.optLong("latest_seq", 0L),
            )
        }
        return out
    }

    fun parseWorkers(json: String): List<WorkerSummary> {
        val arr = extractArray(json, "workers")
        val out = mutableListOf<WorkerSummary>()
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            out += WorkerSummary(
                id = obj.optString("id", "w-$i"),
                label = obj.optString("label", obj.optString("id", "Worker")),
                host = obj.optString("host", "local"),
                state = obj.optString("state", "working"),
            )
        }
        return out
    }

    fun parseTasks(json: String): List<ChatTaskItem> {
        val arr = extractArray(json, "tasks")
        val out = mutableListOf<ChatTaskItem>()
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            out += ChatTaskItem(
                id = obj.optString("id", "t-$i"),
                title = obj.optString("title", ""),
                done = obj.optBoolean("done", false),
            )
        }
        return out
    }

    fun parseTimeline(json: String): List<TimelineEntry> {
        val arr = extractArray(json, "messages")
        val out = mutableListOf<TimelineEntry>()
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            val key = obj.optString("id", "msg-$i")
            val itemId = if (obj.has("item_id") && !obj.isNull("item_id")) obj.optLong("item_id") else null
            val entry: TimelineEntry = when (obj.optString("kind", "assistant").lowercase()) {
                "commented" -> TimelineEntry.CommentedEvent(
                    stableKey = key,
                    targetLabel = obj.optString("target_label", obj.optString("text", "")),
                    itemId = itemId,
                )

                "moved" -> TimelineEntry.MovedEvent(
                    stableKey = key,
                    targetLabel = obj.optString("target_label", ""),
                    toStatus = obj.optString("to_status", "In progress"),
                    itemId = itemId,
                )

                "started" -> TimelineEntry.StartedEvent(
                    stableKey = key,
                    title = obj.optString("title", obj.optString("text", "")),
                    timeLabel = obj.optString("time_label", ""),
                    itemId = itemId,
                )

                "memory_updated" -> TimelineEntry.MemoryUpdatedEvent(
                    stableKey = key,
                    summary = obj.optString("summary", obj.optString("text", "1 added")),
                )

                "worked" -> TimelineEntry.WorkedSummary(
                    stableKey = key,
                    durationLabel = obj.optString("duration_label", "10s"),
                    detail = obj.optString("detail", ""),
                )

                "user" -> TimelineEntry.UserMessage(
                    stableKey = key,
                    text = obj.optString("text", ""),
                    timeLabel = obj.optString("time_label", ""),
                )

                else -> TimelineEntry.AssistantMessage(
                    stableKey = key,
                    markdown = obj.optString("markdown", obj.optString("text", "")),
                    streaming = obj.optBoolean("streaming", false),
                    timeLabel = obj.optString("time_label", ""),
                )
            }
            out += entry
        }
        return out
    }

    fun parseItem(obj: JSONObject): NeedsYouItem {
        val questionsArr = obj.optJSONArray("pending_asks") ?: JSONArray()
        val questions = mutableListOf<AskQuestionItem>()
        for (q in 0 until questionsArr.length()) {
            val qObj = questionsArr.optJSONObject(q) ?: continue
            val recommendedIndex = if (qObj.has("recommended_index") && !qObj.isNull("recommended_index")) {
                qObj.optInt("recommended_index", -1)
            } else {
                -1
            }
            val optionsArr = qObj.optJSONArray("options") ?: JSONArray()
            val options = mutableListOf<AskOptionItem>()
            for (o in 0 until optionsArr.length()) {
                val oObj = optionsArr.optJSONObject(o) ?: continue
                options += AskOptionItem(
                    label = oObj.optString("label", ""),
                    detail = if (oObj.isNull("detail")) "" else oObj.optString("detail", ""),
                    recommended = o == recommendedIndex,
                )
            }
            questions += AskQuestionItem(
                id = qObj.optString("id", "q-$q"),
                prompt = qObj.optString("prompt", ""),
                options = options,
                multiSelect = qObj.optBoolean("multi_select", false),
            )
        }
        val chatIdRaw = if (obj.isNull("chat_id")) null else obj.optString("chat_id", "").ifBlank { null }
        return NeedsYouItem(
            id = obj.optLong("id", 0L),
            version = obj.optLong("version", 1L),
            botName = obj.optString("bot_name", ""),
            chatId = chatIdRaw,
            chatTitle = obj.optString("chat_title", "Home Chat"),
            title = obj.optString("title", ""),
            description = obj.optString("description", ""),
            status = ItemLifecycleStatus.fromWire(obj.optString("status", "needs-you")),
            updatedAtMs = obj.optLong("updated_at_ms", 0L),
            questions = questions,
        )
    }

    fun parseItems(json: String): List<NeedsYouItem> {
        val arr = extractArray(json, "items")
        val out = mutableListOf<NeedsYouItem>()
        for (i in 0 until arr.length()) {
            val obj = arr.optJSONObject(i) ?: continue
            out += parseItem(obj)
        }
        return sortNeedsYouQueue(out)
    }

    /**
     * Deterministically prioritize `NEEDS_YOU` items first, then most recently
     * updated, then ascending item ID so queue navigation never flickers.
     */
    fun sortNeedsYouQueue(items: List<NeedsYouItem>): List<NeedsYouItem> =
        items.sortedWith(
            compareBy<NeedsYouItem>(
                { if (it.status == ItemLifecycleStatus.NEEDS_YOU) 0 else 1 },
                { -it.updatedAtMs },
                { it.id },
            ),
        )

    fun parseStreamEvent(json: String): DaemonStreamEvent? {
        val obj = runCatching { JSONObject(json) }.getOrNull() ?: return null
        val seq = obj.optLong("seq", -1L)
        if (seq < 0L) return null
        return DaemonStreamEvent(
            seq = seq,
            kind = obj.optString("kind", "heartbeat"),
            entityId = obj.optString("entity_id", ""),
            tsMs = obj.optLong("ts_ms", 0L),
            payloadJson = obj.optJSONObject("payload")?.toString() ?: "{}",
        )
    }

    fun parseReplyOutcome(httpCode: Int, body: String): DaemonReplyOutcome {
        if (httpCode in 200..299) {
            val item = runCatching {
                val obj = JSONObject(body)
                if (obj.has("item")) parseItem(obj.getJSONObject("item")) else parseItem(obj)
            }.getOrNull()
            return DaemonReplyOutcome.Accepted(item)
        }
        if (httpCode == 401 || httpCode == 403) {
            return DaemonReplyOutcome.Unauthorized("Adapter rejected authorization token.")
        }
        val errObj = runCatching { JSONObject(body) }.getOrNull()
        val code = errObj?.optString("code", "").orEmpty()
        val message = errObj?.optString("message", body.ifBlank { "HTTP $httpCode" }).orEmpty()
        if (httpCode == 409 || code == "version_conflict") {
            val expected = errObj?.optLong("expected", 0L) ?: 0L
            val actual = errObj?.optLong("actual", 0L) ?: 0L
            return DaemonReplyOutcome.VersionConflict(
                expected = expected,
                actual = actual,
                message = message.ifBlank { "Version conflict: expected $expected, actual $actual" },
            )
        }
        if (httpCode in 400..499) {
            return DaemonReplyOutcome.ValidationFailed(message)
        }
        return DaemonReplyOutcome.Offline(message)
    }

    private fun extractArray(json: String, field: String): JSONArray {
        val trimmed = json.trim()
        if (trimmed.startsWith("[")) return JSONArray(trimmed)
        val obj = JSONObject(trimmed)
        return obj.optJSONArray(field) ?: JSONArray()
    }
}

/**
 * Stores the optional bearer token encrypted with a hardware-backed
 * AndroidKeyStore AES-GCM key so no extra crypto dependency is required.
 */
class DaemonTokenStore(context: Context) {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    fun saveToken(token: String) {
        val trimmed = token.trim()
        if (trimmed.isEmpty()) {
            clear()
            return
        }
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = Base64.encodeToString(cipher.iv, Base64.NO_WRAP)
        val ct = Base64.encodeToString(
            cipher.doFinal(trimmed.toByteArray(StandardCharsets.UTF_8)),
            Base64.NO_WRAP,
        )
        prefs.edit().putString(KEY_IV, iv).putString(KEY_CT, ct).apply()
    }

    fun loadToken(): String? {
        val ivRaw = prefs.getString(KEY_IV, null) ?: return null
        val ctRaw = prefs.getString(KEY_CT, null) ?: return null
        return runCatching {
            val iv = Base64.decode(ivRaw, Base64.NO_WRAP)
            val ct = Base64.decode(ctRaw, Base64.NO_WRAP)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(128, iv))
            String(cipher.doFinal(ct), StandardCharsets.UTF_8)
        }.getOrNull()
    }

    fun clear() {
        prefs.edit().remove(KEY_IV).remove(KEY_CT).apply()
    }

    private fun getOrCreateKey(): SecretKey {
        val store = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        val existing = store.getKey(KEY_ALIAS, null)
        if (existing is SecretKey) return existing
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    companion object {
        private const val PREFS_NAME = "fullapp_daemon_prefs"
        private const val KEY_IV = "token_iv"
        private const val KEY_CT = "token_ct"
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "fullapp_ext_daemon_key"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
    }
}

/**
 * Pure-Kotlin HTTP + SSE client over `HttpURLConnection` and coroutines.
 */
class ExternalDaemonClient(
    baseUrl: String,
    private val tokenProvider: () -> String?,
    private val onEvent: (DaemonStreamEvent) -> Unit = {},
    private val p2pTransport: IrohP2pDaemonTransport? = null,
) {
    private val normalizedBaseUrl = baseUrl.trim().trimEnd('/')
    private val _connectionStatus = MutableStateFlow(
        if (p2pTransport?.activeSession() != null) ConnectionStatus.CONNECTED_IROH else ConnectionStatus.DISCONNECTED,
    )
    val connectionStatus: StateFlow<ConnectionStatus> = _connectionStatus.asStateFlow()

    @Volatile
    private var lastSeq: Long = 0L
    private var streamJob: Job? = null

    fun transportMode(): TransportMode =
        if (p2pTransport != null) TransportMode.IROH_P2P else TransportMode.HTTP

    fun isConfigured(): Boolean =
        if (p2pTransport != null) {
            p2pTransport.activeSession() != null
        } else {
            ExternalDaemonContract.isAllowedEndpointUrl(normalizedBaseUrl)
        }

    suspend fun fetchHealth(): Result<DaemonHealthDto> = getJson("/v1/ext/health").mapCatching {
        DaemonJsonCodec.parseHealth(it)
    }

    suspend fun fetchChats(botName: String? = null): Result<List<DaemonChatDto>> {
        val query = if (botName.isNullOrBlank()) "" else "?bot=${java.net.URLEncoder.encode(botName, "UTF-8")}"
        return getJson("/v1/ext/chats$query").mapCatching { DaemonJsonCodec.parseChats(it) }
    }

    suspend fun fetchItems(needsYouOnly: Boolean = false): Result<List<NeedsYouItem>> {
        val query = if (needsYouOnly) "?status=needs-you" else ""
        return getJson("/v1/ext/items$query").mapCatching { DaemonJsonCodec.parseItems(it) }
    }

    suspend fun fetchWorkers(): Result<List<WorkerSummary>> =
        getJson("/v1/ext/workers").mapCatching { DaemonJsonCodec.parseWorkers(it) }

    suspend fun fetchTimeline(chatId: String): Result<List<TimelineEntry>> {
        val encoded = java.net.URLEncoder.encode(chatId.ifBlank { "home" }, "UTF-8")
        return getJson("/v1/ext/chats/$encoded/messages").mapCatching { DaemonJsonCodec.parseTimeline(it) }
    }

    suspend fun fetchTasks(chatId: String): Result<List<ChatTaskItem>> {
        val encoded = java.net.URLEncoder.encode(chatId.ifBlank { "home" }, "UTF-8")
        return getJson("/v1/ext/chats/$encoded/tasks").mapCatching { DaemonJsonCodec.parseTasks(it) }
    }

    suspend fun sendMessage(
        chatId: String,
        text: String,
        clientMsgId: String,
    ): Result<String> {
        val body = DaemonJsonCodec.encodeSendMessage(chatId, text, clientMsgId)
        return postRaw("/v1/ext/messages", body).map { it.second }
    }

    suspend fun replyItem(payload: ItemUpdatePayload): DaemonReplyOutcome {
        val validationError = DaemonJsonCodec.validateItemUpdate(payload)
        if (validationError != null) {
            return DaemonReplyOutcome.ValidationFailed(validationError)
        }
        val body = DaemonJsonCodec.encodeItemUpdate(payload)
        val result = postRaw("/v1/ext/items/${payload.id}/reply", body)
        return result.fold(
            onSuccess = { (code, responseBody) -> DaemonJsonCodec.parseReplyOutcome(code, responseBody) },
            onFailure = { err -> DaemonReplyOutcome.Offline(err.message ?: "Adapter unreachable") },
        )
    }

    fun startEventStream(scope: CoroutineScope, initialAfterSeq: Long = 0L) {
        stopEventStream()
        val p2p = p2pTransport
        if (p2p != null) {
            lastSeq = initialAfterSeq
            streamJob = scope.launch(Dispatchers.IO) {
                var attempt = 0
                while (isActive) {
                    if (p2p.activeSession() == null) {
                        _connectionStatus.value = ConnectionStatus.RECONNECTING
                        val recon = p2p.reconnectPersisted()
                        if (recon is P2pTransportResult.Err) {
                            attempt += 1
                            _connectionStatus.value = ConnectionStatus.DISCONNECTED
                            delay(ExternalDaemonContract.reconnectBackoffMs(attempt))
                            continue
                        }
                    }
                    when (val polled = p2p.pollSse(lastSeq)) {
                        is P2pTransportResult.Ok -> {
                            attempt = 0
                            _connectionStatus.value = ConnectionStatus.CONNECTED_IROH
                            polled.data.forEach { ev ->
                                if (ev.seq > lastSeq) lastSeq = ev.seq
                                onEvent(ev)
                            }
                            delay(1_000L)
                        }
                        is P2pTransportResult.Err -> {
                            attempt += 1
                            _connectionStatus.value = ConnectionStatus.DISCONNECTED
                            delay(ExternalDaemonContract.reconnectBackoffMs(attempt))
                        }
                    }
                }
            }
            return
        }
        if (!isConfigured()) {
            _connectionStatus.value = ConnectionStatus.DISCONNECTED
            return
        }
        lastSeq = initialAfterSeq
        streamJob = scope.launch(Dispatchers.IO) {
            var attempt = 0
            while (isActive) {
                _connectionStatus.value = if (attempt == 0) {
                    ConnectionStatus.RECONNECTING
                } else {
                    ConnectionStatus.DISCONNECTED
                }
                val connected = runCatching { openSseLoop() }.isSuccess
                if (!isActive) break
                attempt = if (connected) 0 else attempt + 1
                _connectionStatus.value = ConnectionStatus.DISCONNECTED
                delay(ExternalDaemonContract.reconnectBackoffMs(attempt))
            }
        }
    }

    fun stopEventStream() {
        streamJob?.cancel()
        streamJob = null
        _connectionStatus.value = ConnectionStatus.DISCONNECTED
    }

    private fun openSseLoop() {
        val url = URL("$normalizedBaseUrl/v1/ext/stream?after_seq=$lastSeq")
        val conn = (url.openConnection() as HttpURLConnection).apply {
            requestMethod = "GET"
            connectTimeout = 5_000
            readTimeout = 30_000
            setRequestProperty("Accept", "text/event-stream")
            tokenProvider()?.takeIf { it.isNotBlank() }?.let {
                setRequestProperty("Authorization", "Bearer $it")
            }
        }
        try {
            if (conn.responseCode !in 200..299) {
                throw IllegalStateException("SSE HTTP ${conn.responseCode}")
            }
            _connectionStatus.value = ConnectionStatus.CONNECTED
            BufferedReader(InputStreamReader(conn.inputStream, StandardCharsets.UTF_8)).use { reader ->
                val dataBuffer = StringBuilder()
                while (true) {
                    val line = reader.readLine() ?: break
                    when {
                        line.startsWith("data:") -> {
                            dataBuffer.append(line.removePrefix("data:").trim())
                        }

                        line.isEmpty() && dataBuffer.isNotEmpty() -> {
                            val event = DaemonJsonCodec.parseStreamEvent(dataBuffer.toString())
                            dataBuffer.clear()
                            if (event != null) {
                                if (event.seq > lastSeq) lastSeq = event.seq
                                onEvent(event)
                            }
                        }
                    }
                }
            }
        } finally {
            conn.disconnect()
        }
    }

    private suspend fun getJson(path: String): Result<String> = withContext(Dispatchers.IO) {
        val p2p = p2pTransport
        if (p2p != null) {
            return@withContext when (val res = p2p.request("GET", path)) {
                is P2pTransportResult.Ok -> {
                    if (res.data.statusCode !in 200..299) {
                        _connectionStatus.value = ConnectionStatus.DISCONNECTED
                        Result.failure(IllegalStateException("P2P HTTP ${res.data.statusCode}: ${res.data.body}"))
                    } else {
                        _connectionStatus.value = ConnectionStatus.CONNECTED_IROH
                        Result.success(res.data.body)
                    }
                }
                is P2pTransportResult.Err -> {
                    _connectionStatus.value = ConnectionStatus.DISCONNECTED
                    Result.failure(IllegalStateException("${res.code}: ${res.message}"))
                }
            }
        }
        if (!isConfigured()) {
            return@withContext Result.failure(IllegalStateException("Adapter endpoint not configured."))
        }
        runCatching {
            val conn = (URL("$normalizedBaseUrl$path").openConnection() as HttpURLConnection).apply {
                requestMethod = "GET"
                connectTimeout = 4_000
                readTimeout = 6_000
                setRequestProperty("Accept", "application/json")
                tokenProvider()?.takeIf { it.isNotBlank() }?.let {
                    setRequestProperty("Authorization", "Bearer $it")
                }
            }
            try {
                val code = conn.responseCode
                val stream = if (code in 200..299) conn.inputStream else conn.errorStream
                val body = stream?.bufferedReader(StandardCharsets.UTF_8)?.use { it.readText() }.orEmpty()
                if (code !in 200..299) {
                    _connectionStatus.value = ConnectionStatus.DISCONNECTED
                    throw IllegalStateException("HTTP $code: $body")
                }
                _connectionStatus.value = ConnectionStatus.CONNECTED
                body
            } finally {
                conn.disconnect()
            }
        }
    }

    private suspend fun postRaw(path: String, jsonBody: String): Result<Pair<Int, String>> =
        withContext(Dispatchers.IO) {
            val p2p = p2pTransport
            if (p2p != null) {
                return@withContext when (val res = p2p.request("POST", path, jsonBody)) {
                    is P2pTransportResult.Ok -> {
                        if (res.data.statusCode in 200..299) {
                            _connectionStatus.value = ConnectionStatus.CONNECTED_IROH
                        }
                        Result.success(res.data.statusCode to res.data.body)
                    }
                    is P2pTransportResult.Err -> {
                        _connectionStatus.value = ConnectionStatus.DISCONNECTED
                        Result.failure(IllegalStateException("${res.code}: ${res.message}"))
                    }
                }
            }
            if (!isConfigured()) {
                return@withContext Result.failure(IllegalStateException("Adapter endpoint not configured."))
            }
            runCatching {
                val conn = (URL("$normalizedBaseUrl$path").openConnection() as HttpURLConnection).apply {
                    requestMethod = "POST"
                    doOutput = true
                    connectTimeout = 4_000
                    readTimeout = 8_000
                    setRequestProperty("Content-Type", "application/json")
                    setRequestProperty("Accept", "application/json")
                    tokenProvider()?.takeIf { it.isNotBlank() }?.let {
                        setRequestProperty("Authorization", "Bearer $it")
                    }
                }
                try {
                    conn.outputStream.use { out ->
                        out.write(jsonBody.toByteArray(StandardCharsets.UTF_8))
                    }
                    val code = conn.responseCode
                    val stream = if (code in 200..299) conn.inputStream else conn.errorStream
                    val body = stream?.bufferedReader(StandardCharsets.UTF_8)?.use { it.readText() }.orEmpty()
                    code to body
                } finally {
                    conn.disconnect()
                }
            }
        }
}
