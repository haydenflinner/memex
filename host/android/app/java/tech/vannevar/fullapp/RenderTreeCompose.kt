package tech.vannevar.fullapp

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.graphics.BitmapFactory
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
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
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Switch
import androidx.compose.material3.SwitchDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.movableContentOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.graphics.drawscope.Fill
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.input.nestedscroll.NestedScrollConnection
import androidx.compose.ui.input.nestedscroll.NestedScrollSource
import androidx.compose.ui.input.nestedscroll.nestedScroll
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.SpanStyle
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.buildAnnotatedString
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextDecoration
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Velocity
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.compose.ui.window.Dialog
import androidx.compose.ui.window.DialogProperties
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.net.HttpURLConnection
import java.net.URL
import java.util.Base64
import kotlin.math.max
import kotlin.math.min

// r[impl android.rendertree.compose-interpreter]
// r[impl android.rendertree.nested-scroll-image-expand]

/**
 * Explicit sealed result type for all native `IRenderTree@1` bridge operations.
 * Zero sentinel error smuggling (never dummy `-1`, `""`, or `null`).
 */
sealed interface RenderBridgeResult<out T> {
    data class Ok<T>(val data: T) : RenderBridgeResult<T>
    data class Err(val code: String, val message: String) : RenderBridgeResult<Nothing>
}

sealed interface RtValue {
    data object Absent : RtValue
    data class Text(val value: String) : RtValue
    data class Flag(val value: Boolean) : RtValue
    data class Number(val value: Double) : RtValue

    fun asText(): String = when (this) {
        Absent -> ""
        is Text -> value
        is Flag -> value.toString()
        is Number -> value.toString()
    }

    fun asBool(): Boolean = when (this) {
        Absent -> false
        is Flag -> value
        is Text -> value.equals("true", ignoreCase = true)
        is Number -> value != 0.0
    }

    fun asFloatOrNull(): Float? = when (this) {
        Absent -> null
        is Number -> value.toFloat()
        is Text -> value.toFloatOrNull()
        is Flag -> if (value) 1f else 0f
    }
}

enum class OverscrollBehavior {
    AUTO,
    CONTAIN,
    NONE;

    companion object {
        fun parse(raw: String?): OverscrollBehavior = when (raw?.trim()?.lowercase()) {
            "contain" -> CONTAIN
            "none" -> NONE
            else -> AUTO
        }
    }
}

data class RtOption(
    val value: String,
    val label: String,
)

data class RtTableCell(
    val text: String,
    val node: RtNode? = null,
)

data class RtNode(
    val el: String,
    val text: String = "",
    val action: String? = null,
    val field: String? = null,
    val value: RtValue = RtValue.Absent,
    val payload: String? = null,
    val cls: String = "",
    val style: List<String> = emptyList(),
    val gap: Float? = null,
    val pad: Float? = null,
    val width: Float? = null,
    val height: Float? = null,
    val maxHeight: Float? = null,
    val overscroll: OverscrollBehavior = OverscrollBehavior.AUTO,
    val grow: Boolean = false,
    val disabled: Boolean = false,
    val pre: Boolean = false,
    val area: Boolean = false,
    val rows: Int? = null,
    val placeholder: String = "",
    val title: String? = null,
    val aria: String? = null,
    val testid: String? = null,
    val theme: String = "",
    val href: String = "",
    val src: String = "",
    val aspectRatio: Float? = null,
    val alt: String = "",
    val summary: String = "",
    val open: Boolean? = null,
    val expanded: Boolean? = null,
    val html: String = "",
    val language: String = "",
    val options: List<RtOption> = emptyList(),
    val tableHead: List<String> = emptyList(),
    val tableRows: List<List<RtTableCell>> = emptyList(),
    val min: Float? = null,
    val max: Float? = null,
    val columns: Int? = null,
    val attrs: Map<String, String> = emptyMap(),
    val local: Boolean = false,
    val kids: List<RtNode> = emptyList(),
) {
    fun hasToken(token: String): Boolean {
        if (style.any { it.equals(token, ignoreCase = true) }) return true
        return cls.split(' ').any { it.equals(token, ignoreCase = true) }
    }
}

sealed interface RtUiEvent {
    val target: String

    data class Click(
        override val target: String,
        val action: String,
        val payload: String? = null,
    ) : RtUiEvent

    data class Input(
        override val target: String,
        val field: String,
        val value: String,
        val commit: Boolean = false,
    ) : RtUiEvent

    data class Select(
        override val target: String,
        val field: String,
        val value: String,
    ) : RtUiEvent

    data class Checkbox(
        override val target: String,
        val field: String,
        val checked: Boolean,
    ) : RtUiEvent

    data class Toggle(
        override val target: String,
        val field: String,
        val checked: Boolean,
    ) : RtUiEvent

    data class DataAction(
        override val target: String,
        val action: String,
        val dataAction: String,
        val payload: String? = null,
    ) : RtUiEvent

    data class Scroll(
        override val target: String,
        val field: String,
        val offsetY: Double,
        val maxOffsetY: Double? = null,
    ) : RtUiEvent

    data class Expand(
        override val target: String,
        val field: String,
        val expanded: Boolean,
    ) : RtUiEvent
}

data class RtLocalWrite(
    val card: String,
    val key: String,
    val value: String,
)

data class RenderTreeSnapshotModel(
    val sessionId: String,
    val pageId: String,
    val viewerId: String,
    val trees: Map<String, RtNode>,
    val kinds: List<String>,
    val localState: Map<String, Map<String, String>>,
    val sharedWriteCount: Int,
    val localWriteCount: Int,
    val handled: String?,
)

/**
 * Pure JVM-testable JSON codec matching `host/android/core/src/rendertree.rs`.
 */
object RenderTreeJsonCodec {
    private val SAFE_DATA_ATTR = Regex("^data-[a-zA-Z0-9_-]+$")

    private fun JSONObject.optStringOrNull(key: String): String? =
        if (!has(key) || isNull(key)) null else optString(key)

    private fun JSONObject.optFloatOrNull(key: String): Float? {
        if (!has(key) || isNull(key)) return null
        val raw = opt(key)
        return when (raw) {
            is Number -> raw.toFloat().takeIf { it.isFinite() }
            is String -> raw.toFloatOrNull()?.takeIf { it.isFinite() }
            else -> null
        }
    }

    private fun JSONObject.optIntOrNull(key: String): Int? {
        if (!has(key) || isNull(key)) return null
        val raw = opt(key)
        return when (raw) {
            is Number -> raw.toInt()
            is String -> raw.toIntOrNull()
            else -> null
        }
    }

    private fun JSONObject.optBoolOrNull(key: String): Boolean? {
        if (!has(key) || isNull(key)) return null
        val raw = opt(key)
        return when (raw) {
            is Boolean -> raw
            is String -> when (raw.lowercase()) {
                "true" -> true
                "false" -> false
                else -> null
            }
            else -> null
        }
    }

    private fun parseValue(obj: JSONObject, key: String): RtValue {
        if (!obj.has(key) || obj.isNull(key)) return RtValue.Absent
        return when (val v = obj.opt(key)) {
            is Boolean -> RtValue.Flag(v)
            is Number -> RtValue.Number(v.toDouble())
            is String -> RtValue.Text(v)
            null -> RtValue.Absent
            else -> RtValue.Text(v.toString())
        }
    }

    fun parseNode(rawJson: String): RenderBridgeResult<RtNode> =
        runCatching { parseNodeObject(JSONObject(rawJson)) }.fold(
            onSuccess = { RenderBridgeResult.Ok(it) },
            onFailure = { RenderBridgeResult.Err("parse_error", it.message ?: "invalid IRenderTree@1 node JSON") },
        )

    fun parseNodeObject(obj: JSONObject): RtNode {
        val el = obj.optStringOrNull("el")?.trim().orEmpty().ifEmpty { "vstack" }
        val attrsMap = linkedMapOf<String, String>()
        val rawAttrs = obj.optJSONObject("attrs")
        if (rawAttrs != null) {
            val keys = rawAttrs.keys()
            while (keys.hasNext()) {
                val k = keys.next()
                if (SAFE_DATA_ATTR.matches(k) && !rawAttrs.isNull(k)) {
                    attrsMap[k] = rawAttrs.optString(k)
                }
            }
        }

        val styleList = mutableListOf<String>()
        val rawStyle = obj.optJSONArray("style")
        if (rawStyle != null) {
            for (i in 0 until rawStyle.length()) {
                val token = rawStyle.optString(i).trim()
                if (token.isNotEmpty()) styleList += token
            }
        }

        val optionList = mutableListOf<RtOption>()
        val rawOptions = obj.optJSONArray("options")
        if (rawOptions != null) {
            for (i in 0 until rawOptions.length()) {
                val entry = rawOptions.opt(i) ?: continue
                if (entry is JSONObject) {
                    val optVal = entry.optStringOrNull("value") ?: entry.optStringOrNull("label").orEmpty()
                    val optLabel = entry.optStringOrNull("label") ?: optVal
                    optionList += RtOption(value = optVal, label = optLabel)
                } else {
                    val s = entry.toString()
                    optionList += RtOption(value = s, label = s)
                }
            }
        }

        val tableHead = mutableListOf<String>()
        val rawHead = obj.optJSONArray("head")
        if (rawHead != null) {
            for (i in 0 until rawHead.length()) {
                tableHead += rawHead.optString(i)
            }
        }

        val tableRows = mutableListOf<List<RtTableCell>>()
        val rawRows = obj.optJSONArray("rows")
        if (rawRows != null) {
            for (r in 0 until rawRows.length()) {
                val rowArr = rawRows.optJSONArray(r) ?: continue
                val cells = mutableListOf<RtTableCell>()
                for (c in 0 until rowArr.length()) {
                    val cell = rowArr.opt(c)
                    if (cell is JSONObject) {
                        cells += RtTableCell(text = cell.optStringOrNull("text").orEmpty(), node = parseNodeObject(cell))
                    } else {
                        cells += RtTableCell(text = cell?.toString().orEmpty(), node = null)
                    }
                }
                tableRows += cells
            }
        }

        val kidsList = mutableListOf<RtNode>()
        val rawKids = obj.optJSONArray("kids")
        if (rawKids != null) {
            for (i in 0 until rawKids.length()) {
                val kidObj = rawKids.optJSONObject(i) ?: continue
                kidsList += parseNodeObject(kidObj)
            }
        }

        val parsedValue = parseValue(obj, "value")
        val width = obj.optFloatOrNull("w") ?: obj.optFloatOrNull("width")
        val height = obj.optFloatOrNull("h") ?: obj.optFloatOrNull("height")
        val maxHeight = obj.optFloatOrNull("max_height")
            ?: obj.optFloatOrNull("maxHeight")
            ?: attrsMap["data-max-height"]?.toFloatOrNull()
            ?: if (el == "scroll") obj.optFloatOrNull("max") ?: height else null

        val overscrollRaw = obj.optStringOrNull("overscroll")
            ?: attrsMap["data-overscroll"]
            ?: if (el == "scroll") parsedValue.asText().takeIf { it.isNotBlank() } else null

        val rawSrc = obj.optStringOrNull("src")
            ?: attrsMap["data-src"]
            ?: if (el == "image") obj.optStringOrNull("href") ?: parsedValue.asText() else ""

        val explicitAspect = obj.optFloatOrNull("aspect_ratio")
            ?: obj.optFloatOrNull("aspectRatio")
            ?: attrsMap["data-aspect-ratio"]?.toFloatOrNull()
            ?: if (width != null && height != null && width > 0f && height > 0f) width / height else null

        val language = obj.optStringOrNull("lang")
            ?: obj.optStringOrNull("language")
            ?: attrsMap["data-code-lang"]
            ?: if (el == "codeblock" || el == "code") parsedValue.asText() else ""

        return RtNode(
            el = el,
            text = obj.optStringOrNull("text").orEmpty(),
            action = obj.optStringOrNull("action"),
            field = obj.optStringOrNull("field"),
            value = parsedValue,
            payload = obj.optStringOrNull("payload"),
            cls = obj.optStringOrNull("cls").orEmpty(),
            style = styleList,
            gap = obj.optFloatOrNull("gap"),
            pad = obj.optFloatOrNull("pad"),
            width = width,
            height = height,
            maxHeight = maxHeight,
            overscroll = OverscrollBehavior.parse(overscrollRaw),
            grow = obj.optBoolOrNull("grow") ?: false,
            disabled = obj.optBoolOrNull("disabled") ?: false,
            pre = obj.optBoolOrNull("pre") ?: false,
            area = obj.optBoolOrNull("area") ?: false,
            rows = if (rawRows == null) obj.optIntOrNull("rows") else null,
            placeholder = obj.optStringOrNull("placeholder").orEmpty(),
            title = obj.optStringOrNull("title"),
            aria = obj.optStringOrNull("aria"),
            testid = obj.optStringOrNull("testid"),
            theme = obj.optStringOrNull("theme").orEmpty(),
            href = obj.optStringOrNull("href").orEmpty(),
            src = rawSrc,
            aspectRatio = explicitAspect,
            alt = obj.optStringOrNull("alt") ?: obj.optStringOrNull("aria") ?: obj.optStringOrNull("text").orEmpty(),
            summary = obj.optStringOrNull("summary").orEmpty(),
            open = obj.optBoolOrNull("open"),
            expanded = obj.optBoolOrNull("expanded") ?: attrsMap["data-expanded"]?.toBooleanStrictOrNull(),
            html = obj.optStringOrNull("html").orEmpty(),
            language = language,
            options = optionList,
            tableHead = tableHead,
            tableRows = tableRows,
            min = obj.optFloatOrNull("min"),
            max = obj.optFloatOrNull("max"),
            columns = obj.optIntOrNull("columns") ?: attrsMap["data-columns"]?.toIntOrNull(),
            attrs = attrsMap,
            local = obj.optBoolOrNull("local") ?: false,
            kids = kidsList,
        )
    }

    fun parseSnapshotResponse(rawJson: String): RenderBridgeResult<RenderTreeSnapshotModel> =
        runCatching {
            val env = JSONObject(rawJson)
            when (env.optString("status", "")) {
                "ok" -> {
                    val data = env.getJSONObject("data")
                    val treesMap = linkedMapOf<String, RtNode>()
                    val treesObj = data.optJSONObject("trees")
                    if (treesObj != null) {
                        val keys = treesObj.keys()
                        while (keys.hasNext()) {
                            val cardId = keys.next()
                            val nodeObj = treesObj.optJSONObject(cardId) ?: continue
                            treesMap[cardId] = parseNodeObject(nodeObj)
                        }
                    }
                    val kinds = mutableListOf<String>()
                    val kindsArr = data.optJSONArray("kinds")
                    if (kindsArr != null) {
                        for (i in 0 until kindsArr.length()) {
                            kinds += kindsArr.optString(i)
                        }
                    }
                    val localState = linkedMapOf<String, Map<String, String>>()
                    val localObj = data.optJSONObject("local_state")
                    if (localObj != null) {
                        val cardKeys = localObj.keys()
                        while (cardKeys.hasNext()) {
                            val cid = cardKeys.next()
                            val inner = localObj.optJSONObject(cid) ?: continue
                            val entryMap = linkedMapOf<String, String>()
                            val entryKeys = inner.keys()
                            while (entryKeys.hasNext()) {
                                val k = entryKeys.next()
                                entryMap[k] = inner.optString(k)
                            }
                            localState[cid] = entryMap
                        }
                    }
                    RenderBridgeResult.Ok(
                        RenderTreeSnapshotModel(
                            sessionId = data.getString("session_id"),
                            pageId = data.getString("page_id"),
                            viewerId = data.getString("viewer_id"),
                            trees = treesMap,
                            kinds = kinds,
                            localState = localState,
                            sharedWriteCount = data.optInt("shared_write_count", 0),
                            localWriteCount = data.optInt("local_write_count", 0),
                            handled = data.optStringOrNull("handled"),
                        ),
                    )
                }

                "err" -> {
                    val err = env.optJSONObject("error")
                    val code = err?.optStringOrNull("code") ?: "bridge_error"
                    val msg = err?.optStringOrNull("message") ?: rawJson
                    RenderBridgeResult.Err(code = code, message = msg)
                }

                else -> RenderBridgeResult.Err("protocol_error", "unexpected envelope status in $rawJson")
            }
        }.getOrElse { err ->
            RenderBridgeResult.Err("parse_error", err.message ?: "failed to parse bridge envelope")
        }

    fun encodeLoadPageRequest(
        pageId: String,
        viewerId: String,
        memexText: String,
        kits: Map<String, String> = emptyMap(),
        initialLocals: Map<String, Map<String, String>> = emptyMap(),
    ): String {
        val kitsObj = JSONObject()
        kits.forEach { (k, v) -> kitsObj.put(k, v) }
        val localsObj = JSONObject()
        initialLocals.forEach { (cardId, vals) ->
            val cardObj = JSONObject()
            vals.forEach { (k, v) -> cardObj.put(k, v) }
            localsObj.put(cardId, cardObj)
        }
        return JSONObject()
            .put("page_id", pageId)
            .put("viewer_id", viewerId)
            .put("memex_text", memexText)
            .put("kits", kitsObj)
            .put("initial_locals", localsObj)
            .toString()
    }

    fun encodeEvent(event: RtUiEvent): JSONObject = when (event) {
        is RtUiEvent.Click -> JSONObject()
            .put("type", "click")
            .put("target", event.target)
            .put("action", event.action)
            .apply { event.payload?.let { put("payload", it) } }

        is RtUiEvent.Input -> JSONObject()
            .put("type", "input")
            .put("target", event.target)
            .put("field", event.field)
            .put("value", event.value)
            .put("phase", if (event.commit) "change" else "input")

        is RtUiEvent.Select -> JSONObject()
            .put("type", "select")
            .put("target", event.target)
            .put("field", event.field)
            .put("value", event.value)

        is RtUiEvent.Checkbox -> JSONObject()
            .put("type", "checkbox")
            .put("target", event.target)
            .put("field", event.field)
            .put("checked", event.checked)

        is RtUiEvent.Toggle -> JSONObject()
            .put("type", "toggle")
            .put("target", event.target)
            .put("field", event.field)
            .put("checked", event.checked)

        is RtUiEvent.DataAction -> JSONObject()
            .put("type", "action")
            .put("target", event.target)
            .put("action", event.action)
            .put("data_action", event.dataAction)
            .apply { event.payload?.let { put("payload", it) } }

        is RtUiEvent.Scroll -> JSONObject()
            .put("type", "scroll")
            .put("target", event.target)
            .put("field", event.field)
            .put("offset_y", event.offsetY)
            .apply { event.maxOffsetY?.let { put("max_offset_y", it) } }

        is RtUiEvent.Expand -> JSONObject()
            .put("type", "expand")
            .put("target", event.target)
            .put("field", event.field)
            .put("expanded", event.expanded)
    }

    fun encodeDispatchEventRequest(
        sessionId: String,
        event: RtUiEvent,
        viewerId: String? = null,
    ): String = JSONObject()
        .put("session_id", sessionId)
        .put("event", encodeEvent(event))
        .apply { viewerId?.takeIf { it.isNotBlank() }?.let { put("viewer_id", it) } }
        .toString()

    fun encodeUpdateLocalsRequest(
        sessionId: String,
        writes: List<RtLocalWrite>,
        viewerId: String? = null,
    ): String {
        val arr = JSONArray()
        writes.forEach { w ->
            arr.put(
                JSONObject()
                    .put("card", w.card)
                    .put("key", w.key)
                    .put("value", w.value),
            )
        }
        return JSONObject()
            .put("session_id", sessionId)
            .put("writes", arr)
            .apply { viewerId?.takeIf { it.isNotBlank() }?.let { put("viewer_id", it) } }
            .toString()
    }
}

/**
 * JNI bridge into `libnina.so` (`host/android/core/src/lib.rs`).
 */
object RenderTreeNative {
    sealed interface LoadState {
        data object Loaded : LoadState
        data class Unavailable(val reason: String) : LoadState
    }

    val loadState: LoadState = runCatching {
        System.loadLibrary("nina")
        LoadState.Loaded
    }.getOrElse { err ->
        LoadState.Unavailable(err.message ?: "libnina.so not loaded")
    }

    @JvmStatic
    external fun nativeLoadPage(requestJson: String): String

    @JvmStatic
    external fun nativeSnapshot(sessionId: String, viewerId: String): String

    @JvmStatic
    external fun nativeDispatchEvent(requestJson: String): String

    @JvmStatic
    external fun nativeUpdateLocals(requestJson: String): String

    @JvmStatic
    external fun nativeCloseSession(sessionId: String): String
}

interface RenderTreeBackend {
    fun loadPage(
        pageId: String,
        viewerId: String,
        memexText: String,
        kits: Map<String, String> = emptyMap(),
        initialLocals: Map<String, Map<String, String>> = emptyMap(),
    ): RenderBridgeResult<RenderTreeSnapshotModel>

    fun snapshot(sessionId: String, viewerId: String = ""): RenderBridgeResult<RenderTreeSnapshotModel>

    fun dispatch(
        sessionId: String,
        event: RtUiEvent,
        viewerId: String? = null,
    ): RenderBridgeResult<RenderTreeSnapshotModel>

    fun updateLocals(
        sessionId: String,
        writes: List<RtLocalWrite>,
        viewerId: String? = null,
    ): RenderBridgeResult<RenderTreeSnapshotModel>

    fun close(sessionId: String): RenderBridgeResult<Unit>
}

object NativeRenderTreeBackend : RenderTreeBackend {
    private fun <T> requireLoaded(block: () -> RenderBridgeResult<T>): RenderBridgeResult<T> =
        when (val st = RenderTreeNative.loadState) {
            RenderTreeNative.LoadState.Loaded -> runCatching(block).getOrElse { err ->
                RenderBridgeResult.Err("jni_exception", err.message ?: "JNI bridge invocation failed")
            }

            is RenderTreeNative.LoadState.Unavailable ->
                RenderBridgeResult.Err("native_unavailable", st.reason)
        }

    override fun loadPage(
        pageId: String,
        viewerId: String,
        memexText: String,
        kits: Map<String, String>,
        initialLocals: Map<String, Map<String, String>>,
    ): RenderBridgeResult<RenderTreeSnapshotModel> = requireLoaded {
        val req = RenderTreeJsonCodec.encodeLoadPageRequest(pageId, viewerId, memexText, kits, initialLocals)
        RenderTreeJsonCodec.parseSnapshotResponse(RenderTreeNative.nativeLoadPage(req))
    }

    override fun snapshot(sessionId: String, viewerId: String): RenderBridgeResult<RenderTreeSnapshotModel> =
        requireLoaded {
            RenderTreeJsonCodec.parseSnapshotResponse(RenderTreeNative.nativeSnapshot(sessionId, viewerId))
        }

    override fun dispatch(
        sessionId: String,
        event: RtUiEvent,
        viewerId: String?,
    ): RenderBridgeResult<RenderTreeSnapshotModel> = requireLoaded {
        val req = RenderTreeJsonCodec.encodeDispatchEventRequest(sessionId, event, viewerId)
        RenderTreeJsonCodec.parseSnapshotResponse(RenderTreeNative.nativeDispatchEvent(req))
    }

    override fun updateLocals(
        sessionId: String,
        writes: List<RtLocalWrite>,
        viewerId: String?,
    ): RenderBridgeResult<RenderTreeSnapshotModel> = requireLoaded {
        val req = RenderTreeJsonCodec.encodeUpdateLocalsRequest(sessionId, writes, viewerId)
        RenderTreeJsonCodec.parseSnapshotResponse(RenderTreeNative.nativeUpdateLocals(req))
    }

    override fun close(sessionId: String): RenderBridgeResult<Unit> = requireLoaded {
        val raw = RenderTreeNative.nativeCloseSession(sessionId)
        runCatching {
            val env = JSONObject(raw)
            if (env.optString("status") == "ok") {
                RenderBridgeResult.Ok(Unit)
            } else {
                val err = env.optJSONObject("error")
                RenderBridgeResult.Err(
                    err?.optString("code") ?: "close_failed",
                    err?.optString("message") ?: raw,
                )
            }
        }.getOrElse { err ->
            RenderBridgeResult.Err("parse_error", err.message ?: "failed to parse close response")
        }
    }
}

/**
 * Pure JVM-testable Lina / multi-language syntax tokenizer for `code` / `codeblock`.
 */
enum class SyntaxTokenKind {
    PLAIN,
    KEYWORD,
    TYPE,
    STRING,
    NUMBER,
    COMMENT,
    ATTRIBUTE,
    PUNCTUATION,
}

data class SyntaxTokenSpan(
    val start: Int,
    val end: Int,
    val kind: SyntaxTokenKind,
)

object LinaSyntaxHighlighter {
    private val LINA_KEYWORDS = setOf(
        "fn", "let", "const", "struct", "enum", "pact", "impl", "for", "in",
        "if", "else", "match", "while", "return", "break", "continue", "use",
        "pub", "check", "module", "type", "true", "false", "null", "try",
        "catch", "absolve", "and", "or", "not", "mod", "inout", "self", "Self",
        "val", "var", "fun", "class", "object", "when", "sealed", "data",
    )

    private val PRIMITIVE_TYPES = setOf(
        "int", "float", "str", "bool", "dec", "px", "rad", "void",
        "i32", "i64", "u32", "u64", "usize", "f32", "f64", "String", "Result", "Option",
    )

    fun tokenize(code: String): List<SyntaxTokenSpan> {
        val spans = mutableListOf<SyntaxTokenSpan>()
        val n = code.length
        var i = 0
        while (i < n) {
            val c = code[i]
            when {
                c == '/' && i + 1 < n && code[i + 1] == '/' -> {
                    val start = i
                    while (i < n && code[i] != '\n') i++
                    spans += SyntaxTokenSpan(start, i, SyntaxTokenKind.COMMENT)
                }

                c == '@' && i + 1 < n && (code[i + 1].isLetter() || code[i + 1] == '_') -> {
                    val start = i
                    i++
                    while (i < n && (code[i].isLetterOrDigit() || code[i] == '_' || code[i] == '-')) i++
                    spans += SyntaxTokenSpan(start, i, SyntaxTokenKind.ATTRIBUTE)
                }

                (c == 'f' && i + 1 < n && code[i + 1] == '"') || c == '"' -> {
                    val start = i
                    if (c == 'f') i++
                    i++
                    while (i < n) {
                        if (code[i] == '\\' && i + 1 < n) {
                            i += 2
                        } else if (code[i] == '"') {
                            i++
                            break
                        } else {
                            i++
                        }
                    }
                    spans += SyntaxTokenSpan(start, i, SyntaxTokenKind.STRING)
                }

                c.isDigit() -> {
                    val start = i
                    while (i < n && (code[i].isDigit() || code[i] == '.' || code[i] == '_')) i++
                    while (i < n && (code[i].isLetter() || code[i] == '↔' || code[i] == '↕' || code[i] == '→' || code[i] == '↓')) i++
                    spans += SyntaxTokenSpan(start, i, SyntaxTokenKind.NUMBER)
                }

                c.isLetter() || c == '_' -> {
                    val start = i
                    while (i < n && (code[i].isLetterOrDigit() || code[i] == '_')) i++
                    val word = code.substring(start, i)
                    val kind = when {
                        word in LINA_KEYWORDS -> SyntaxTokenKind.KEYWORD
                        word in PRIMITIVE_TYPES || word.first().isUpperCase() -> SyntaxTokenKind.TYPE
                        else -> SyntaxTokenKind.PLAIN
                    }
                    spans += SyntaxTokenSpan(start, i, kind)
                }

                c in "{}[]().,:;+-*/=<>!?|&" -> {
                    spans += SyntaxTokenSpan(i, i + 1, SyntaxTokenKind.PUNCTUATION)
                    i++
                }

                else -> i++
            }
        }
        return spans
    }

    fun highlight(code: String): AnnotatedString = buildAnnotatedString {
        append(code)
        for (span in tokenize(code)) {
            val style = when (span.kind) {
                SyntaxTokenKind.KEYWORD -> SpanStyle(color = Color(0xFF93C5FD), fontWeight = FontWeight.SemiBold)
                SyntaxTokenKind.TYPE -> SpanStyle(color = Color(0xFFFCD34D))
                SyntaxTokenKind.STRING -> SpanStyle(color = Color(0xFF6EE7B7))
                SyntaxTokenKind.NUMBER -> SpanStyle(color = Color(0xFFFDA4AF))
                SyntaxTokenKind.COMMENT -> SpanStyle(color = Color(0xFF6B7280))
                SyntaxTokenKind.ATTRIBUTE -> SpanStyle(color = Color(0xFFC4B5FD), fontWeight = FontWeight.Medium)
                SyntaxTokenKind.PUNCTUATION -> SpanStyle(color = Color(0xFF9CA3AF))
                SyntaxTokenKind.PLAIN -> null
            }
            if (style != null) {
                addStyle(style, span.start, span.end)
            }
        }
    }
}

/**
 * Pure JVM-testable bounded nested scroll delta math for `Overscroll::Contain`.
 */
object OverscrollContainMath {
    fun consumedResidualScroll(behavior: OverscrollBehavior, availableDeltaY: Float): Float =
        when (behavior) {
            OverscrollBehavior.CONTAIN, OverscrollBehavior.NONE -> availableDeltaY
            OverscrollBehavior.AUTO -> 0f
        }

    fun consumedResidualVelocity(behavior: OverscrollBehavior, availableVelocityY: Float): Float =
        when (behavior) {
            OverscrollBehavior.CONTAIN, OverscrollBehavior.NONE -> availableVelocityY
            OverscrollBehavior.AUTO -> 0f
        }
}

/**
 * Pure JVM-testable aspect-ratio clamping for `image` nodes.
 */
object ImageAspectMath {
    const val DEFAULT_ASPECT_RATIO = 16f / 9f
    const val MIN_ASPECT_RATIO = 0.25f
    const val MAX_ASPECT_RATIO = 4.5f

    fun resolveAspectRatio(
        explicitRatio: Float?,
        decodedWidth: Int? = null,
        decodedHeight: Int? = null,
    ): Float {
        val raw = when {
            explicitRatio != null && explicitRatio.isFinite() && explicitRatio > 0f -> explicitRatio
            decodedWidth != null && decodedHeight != null && decodedWidth > 0 && decodedHeight > 0 ->
                decodedWidth.toFloat() / decodedHeight.toFloat()
            else -> DEFAULT_ASPECT_RATIO
        }
        return raw.coerceIn(MIN_ASPECT_RATIO, MAX_ASPECT_RATIO)
    }

    fun decodeBase64DataUri(src: String): ByteArray? {
        val trimmed = src.trim()
        if (!trimmed.startsWith("data:image/", ignoreCase = true)) return null
        val marker = ";base64,"
        val idx = trimmed.indexOf(marker, ignoreCase = true)
        if (idx < 0) return null
        val payload = trimmed.substring(idx + marker.length).trim()
        return runCatching { Base64.getDecoder().decode(payload) }.getOrNull()
    }
}

/**
 * Lightweight, safe, pure JVM-testable SVG vector + `[data-action]` hit parser.
 * Strips `<script>`, `on*`, and `javascript:` before parsing primitives.
 */
sealed interface SvgPrimitive {
    val fillHex: String?
    val strokeHex: String?
    val strokeWidth: Float
    val hitAction: String?

    data class RectPrim(
        val x: Float,
        val y: Float,
        val width: Float,
        val height: Float,
        val rx: Float = 0f,
        override val fillHex: String? = null,
        override val strokeHex: String? = null,
        override val strokeWidth: Float = 1f,
        override val hitAction: String? = null,
    ) : SvgPrimitive

    data class CirclePrim(
        val cx: Float,
        val cy: Float,
        val r: Float,
        override val fillHex: String? = null,
        override val strokeHex: String? = null,
        override val strokeWidth: Float = 1f,
        override val hitAction: String? = null,
    ) : SvgPrimitive

    data class LinePrim(
        val x1: Float,
        val y1: Float,
        val x2: Float,
        val y2: Float,
        override val fillHex: String? = null,
        override val strokeHex: String? = null,
        override val strokeWidth: Float = 1.5f,
        override val hitAction: String? = null,
    ) : SvgPrimitive
}

data class ParsedSvgDocument(
    val viewBoxWidth: Float,
    val viewBoxHeight: Float,
    val primitives: List<SvgPrimitive>,
) {
    fun hitTest(x: Float, y: Float): String? {
        for (prim in primitives.asReversed()) {
            val action = prim.hitAction ?: continue
            val hit = when (prim) {
                is SvgPrimitive.RectPrim ->
                    x >= prim.x && x <= prim.x + prim.width && y >= prim.y && y <= prim.y + prim.height
                is SvgPrimitive.CirclePrim -> {
                    val dx = x - prim.cx
                    val dy = y - prim.cy
                    dx * dx + dy * dy <= prim.r * prim.r
                }
                is SvgPrimitive.LinePrim -> {
                    val minX = min(prim.x1, prim.x2) - 4f
                    val maxX = max(prim.x1, prim.x2) + 4f
                    val minY = min(prim.y1, prim.y2) - 4f
                    val maxY = max(prim.y1, prim.y2) + 4f
                    x in minX..maxX && y in minY..maxY
                }
            }
            if (hit) return action
        }
        return null
    }
}

object SvgLiteParser {
    private val SCRIPT_TAG = Regex("<script\\b[^>]*>.*?</script>", setOf(RegexOption.IGNORE_CASE, RegexOption.DOT_MATCHES_ALL))
    private val EVENT_ATTR = Regex("\\bon[a-zA-Z]+\\s*=\\s*(\"[^\"]*\"|'[^']*')", RegexOption.IGNORE_CASE)
    private val JS_HREF = Regex("javascript:", RegexOption.IGNORE_CASE)
    private val TAG_REGEX = Regex("<(svg|rect|circle|line)\\b([^>]*)>", RegexOption.IGNORE_CASE)
    private val ATTR_REGEX = Regex("([a-zA-Z0-9_:-]+)\\s*=\\s*\"([^\"]*)\"")

    fun sanitize(raw: String): String =
        raw.replace(SCRIPT_TAG, "")
            .replace(EVENT_ATTR, "")
            .replace(JS_HREF, "")

    fun parse(raw: String): ParsedSvgDocument {
        val clean = sanitize(raw)
        var vbW = 100f
        var vbH = 100f
        val prims = mutableListOf<SvgPrimitive>()
        for (match in TAG_REGEX.findAll(clean)) {
            val tag = match.groupValues[1].lowercase()
            val attrs = mutableMapOf<String, String>()
            for (am in ATTR_REGEX.findAll(match.groupValues[2])) {
                attrs[am.groupValues[1].lowercase()] = am.groupValues[2]
            }
            val hit = attrs["data-action"]
                ?: attrs["data-hit"]
                ?: attrs["data-ss-node"]?.let { "node:$it" }
                ?: attrs["data-ss-macro"]?.let { "macro:$it" }
            when (tag) {
                "svg" -> {
                    val vb = attrs["viewbox"]?.trim()?.split(Regex("[\\s,]+"))
                    if (vb != null && vb.size >= 4) {
                        vbW = vb[2].toFloatOrNull()?.takeIf { it > 0f } ?: vbW
                        vbH = vb[3].toFloatOrNull()?.takeIf { it > 0f } ?: vbH
                    } else {
                        vbW = attrs["width"]?.removeSuffix("px")?.toFloatOrNull()?.takeIf { it > 0f } ?: vbW
                        vbH = attrs["height"]?.removeSuffix("px")?.toFloatOrNull()?.takeIf { it > 0f } ?: vbH
                    }
                }

                "rect" -> {
                    prims += SvgPrimitive.RectPrim(
                        x = attrs["x"]?.toFloatOrNull() ?: 0f,
                        y = attrs["y"]?.toFloatOrNull() ?: 0f,
                        width = attrs["width"]?.toFloatOrNull() ?: 0f,
                        height = attrs["height"]?.toFloatOrNull() ?: 0f,
                        rx = attrs["rx"]?.toFloatOrNull() ?: 0f,
                        fillHex = attrs["fill"],
                        strokeHex = attrs["stroke"],
                        strokeWidth = attrs["stroke-width"]?.toFloatOrNull() ?: 1f,
                        hitAction = hit,
                    )
                }

                "circle" -> {
                    prims += SvgPrimitive.CirclePrim(
                        cx = attrs["cx"]?.toFloatOrNull() ?: 0f,
                        cy = attrs["cy"]?.toFloatOrNull() ?: 0f,
                        r = attrs["r"]?.toFloatOrNull() ?: 0f,
                        fillHex = attrs["fill"],
                        strokeHex = attrs["stroke"],
                        strokeWidth = attrs["stroke-width"]?.toFloatOrNull() ?: 1f,
                        hitAction = hit,
                    )
                }

                "line" -> {
                    prims += SvgPrimitive.LinePrim(
                        x1 = attrs["x1"]?.toFloatOrNull() ?: 0f,
                        y1 = attrs["y1"]?.toFloatOrNull() ?: 0f,
                        x2 = attrs["x2"]?.toFloatOrNull() ?: 0f,
                        y2 = attrs["y2"]?.toFloatOrNull() ?: 0f,
                        strokeHex = attrs["stroke"],
                        strokeWidth = attrs["stroke-width"]?.toFloatOrNull() ?: 1.5f,
                        hitAction = hit,
                    )
                }
            }
        }
        return ParsedSvgDocument(viewBoxWidth = vbW, viewBoxHeight = vbH, primitives = prims)
    }

    fun parseColorOrNull(raw: String?): Color? {
        val hex = raw?.trim()?.lowercase() ?: return null
        if (hex == "none" || hex == "transparent" || hex.isEmpty()) return null
        if (hex == "currentcolor") return FullAppColors.TextPrimary
        if (hex.startsWith("#")) {
            val digits = hex.substring(1)
            val argb = when (digits.length) {
                6 -> ("FF$digits").toLongOrNull(16)
                8 -> digits.toLongOrNull(16)
                3 -> {
                    val r = digits[0]
                    val g = digits[1]
                    val b = digits[2]
                    ("FF$r$r$g$g$b$b").toLongOrNull(16)
                }
                else -> null
            }
            if (argb != null) return Color(argb)
        }
        return null
    }
}

/**
 * Bundled Lina `.memex` pages evaluated through `literate-eval` via JNI
 * (`RenderTreeNative`), with optional APK asset overrides under `assets/pages/`.
 */
object RenderTreePageCatalog {
    fun loadPageSource(context: Context, route: FullAppPageRoute): Pair<String, String> {
        val (pageId, assetName, fallback) = when (route) {
            FullAppPageRoute.FLEET_CHAT,
            FullAppPageRoute.FLEET_NEEDS_YOU,
            -> Triple("agents/fleet", "pages/fleet.memex", FLEET_MOBILE_MEMEX)

            FullAppPageRoute.DAILY_NOTE ->
                Triple("daily-note", "pages/daily-note.memex", DAILY_NOTE_MOBILE_MEMEX)
        }
        val fromAssets = runCatching {
            context.assets.open(assetName).bufferedReader().use { it.readText() }
        }.getOrNull()?.takeIf { it.isNotBlank() }
        return pageId to (fromAssets ?: fallback)
    }

    val FLEET_MOBILE_MEMEX: String = """
```agentsfactory
Memex Agents Factory
```

```lina
use ui;

struct ChatMsg {
    role: str,
    text: str,
    code_lang: str = "",
    code_body: str = "",
}

struct DeckItem {
    id: int,
    title: str,
    detail: str,
    status: str,
    options: [str],
    recommended: int = 0,
}

struct FleetSeat {
    route: str = "chat",
    draft: str = "",
    selected_model: str = "gemini-neon",
    conn_status: str = "DISCONNECTED",
    item_index: int = 0,
    selected_option: str = "",
    other_text: str = "",
    conflict_note: str = "",
    status_note: str = "",
}

struct FleetPage @card(agentsfactory) {
    messages: [ChatMsg],
    tasks: [str],
    workers: [str],
    items: [DeckItem],
    seat: FleetSeat,
}

impl FleetPage {
    fn from_text(_raw: str) -> FleetPage {
        FleetPage {
            messages = [
                ChatMsg {
                    role = "assistant",
                    text = "Fleet session live via generic IRenderTree@1 and FaceLocal.",
                    code_lang = "lina",
                    code_body = "fn greet(who: str) -> str { f\"hello {who}\" }",
                },
                ChatMsg {
                    role = "user",
                    text = "Confirm local tab switches emit zero CRDT ops.",
                },
                ChatMsg {
                    role = "assistant",
                    text = "Verified: FaceLocal keeps tab, draft, and model strictly viewer-local (0 CRDT writes).",
                },
                ChatMsg {
                    role = "user",
                    text = "Check bounded nested scroll and expandable Dialog portal.",
                },
                ChatMsg {
                    role = "assistant",
                    text = "Bounded scroll absorbs residual delta under Overscroll::Contain; expandable preserves state.",
                },
                ChatMsg {
                    role = "assistant",
                    text = "Ready for FrameMetrics latency verification across 60 native Compose frames.",
                },
            ],
            tasks = ["Verify FrameMetrics p95", "Inspect Needs-You queue"],
            workers = ["android-compose · working"],
            items = [
                DeckItem {
                    id = 407,
                    title = "Route Android shell through RenderTreeCompose",
                    detail = "Replace hardcoded Compose screens with one generic IRenderTree@1 interpreter driven by Lina.",
                    status = "needs-you",
                    options = ["Approve Phase 1", "Hold for bench"],
                    recommended = 0,
                },
            ],
            seat = FleetSeat { },
        }
    }

    fn local(self) -> FleetSeat { self.seat }

    fn with_local(self, mine: FleetSeat) -> FleetPage {
        FleetPage { seat = mine, ..self }
    }
}

fn open_route(p: FleetPage, route: str) -> FleetPage {
    p.seat.route = route;
    p
}

fn edit_draft(p: FleetPage, v: str) -> FleetPage {
    p.seat.draft = v;
    p
}

fn pick_model(p: FleetPage, m: str) -> FleetPage {
    p.seat.selected_model = m;
    p
}

fn send_draft(p: FleetPage) -> FleetPage {
    let trimmed = p.seat.draft.trim();
    if trimmed == "" { return p }
    p.messages.push(ChatMsg { role = "user", text = trimmed });
    p.seat.draft = "";
    p.seat.status_note = "Sent";
    p
}

fn step_item(p: FleetPage, delta: int) -> FleetPage {
    if p.items.len() == 0 { return p }
    let next = (p.seat.item_index + delta).clamp(0, p.items.len() - 1);
    p.seat.item_index = next;
    p.seat.selected_option = "";
    p.seat.other_text = "";
    p
}

fn pick_option(p: FleetPage, label: str) -> FleetPage {
    p.seat.selected_option = label;
    p
}

fn edit_other(p: FleetPage, v: str) -> FleetPage {
    p.seat.other_text = v;
    p
}

fn submit_decision(p: FleetPage) -> FleetPage {
    if p.items.len() == 0 { return p }
    let idx = p.seat.item_index.clamp(0, p.items.len() - 1);
    let choice = if p.seat.other_text.trim() != "" {
        p.seat.other_text.trim()
    } else if p.seat.selected_option != "" {
        p.seat.selected_option
    } else {
        "Approve"
    };
    let cur = p.items[idx];
    p.messages.push(ChatMsg { role = "user", text = f"Decision #{cur.id}: {choice}" });
    p.seat.selected_option = "";
    p.seat.other_text = "";
    p.seat.route = "chat";
    p.seat.status_note = f"Submitted #{cur.id}";
    p
}

fn rt_custom<M>(el: str, text: str, cls: str, value: str, kids: [ui::View<M>]) -> ui::View<M> {
    let base = ui::text(text);
    ui::View { props = ui::Props { el, text, cls, value, ..base.props }, kids, act = null }
}

impl ui::Face for FleetPage {
    fn view(self) -> ui::View<FleetPage> {
        let needs_n = self.items.len();
        let top_bar = ui::hstack([
            ui::with_attr(ui::button("Pages", |p| open_route(p, "chat")), "data-action", "os:open-pages"),
            ui::heading(if self.seat.route == "needs-you" { "Needs you" } else { "Home" }),
            ui::badge(self.seat.conn_status),
            ui::button(f"Deck ({needs_n})", |p| open_route(p, "needs-you"), false, if self.seat.route == "needs-you" { "selected" } else { "" }),
        ]);

        if self.seat.route == "needs-you" {
            if needs_n == 0 {
                return ui::vstack([
                    top_bar,
                    ui::alert("All decisions cleared."),
                    ui::button("Back to Chat", |p| open_route(p, "chat")),
                ]);
            }
            let idx = self.seat.item_index.clamp(0, needs_n - 1);
            let cur = self.items[idx];
            let opt_views: [ui::View<FleetPage>] = [];
            for i in 0..cur.options.len() {
                let opt = cur.options[i];
                let tag = if i == cur.recommended { f"{opt} · Recommended" } else { opt };
                let variant = if self.seat.selected_option == opt { "selected" } else { "" };
                opt_views.push(ui::button(tag, |p| pick_option(p, opt), false, variant));
            }
            return ui::vstack([
                top_bar,
                ui::hstack([
                    ui::button("Prev", |p| step_item(p, -1), idx == 0),
                    ui::badge(f"#{cur.id} · {idx + 1}/{needs_n}"),
                    ui::button("Next", |p| step_item(p, 1), idx >= needs_n - 1),
                    ui::button("Chat", |p| open_route(p, "chat")),
                ]),
                ui::card([
                    ui::heading(cur.title),
                    ui::badge(cur.status),
                    ui::details("Description", [ui::text(cur.detail)]),
                ]),
                ui::card([
                    ui::heading("Decision"),
                    ui::vstack(opt_views),
                    ui::input(self.seat.other_text, edit_other, false, "Other", "Type another option..."),
                    ui::hstack([
                        ui::button("Submit", submit_decision, false, "primary"),
                        ui::button("Skip", |p| step_item(p, 1)),
                    ]),
                ]),
            ]);
        }

        let msg_views: [ui::View<FleetPage>] = [];
        for m in self.messages {
            let block: [ui::View<FleetPage>] = [
                ui::badge(m.role),
                ui::text(m.text),
            ];
            if m.code_body != "" {
                block.push(rt_custom("codeblock", m.code_body, "rt-mono", m.code_lang, []));
            }
            msg_views.push(ui::card(block));
        }

        let task_views = self.tasks.map(|t| ui::text(f"• {t}"));
        let worker_views = self.workers.map(|w| ui::badge(w));

        let scroll_timeline = ui::with_attr(
            rt_custom("scroll", "", "fleet-timeline", "contain", msg_views),
            "data-max-height",
            "460",
        );

        ui::vstack([
            top_bar,
            scroll_timeline,
            ui::details(f"Tasks ({self.tasks.len()})", task_views),
            ui::details(f"Workers ({self.workers.len()})", worker_views),
            ui::card([
                ui::textarea(self.seat.draft, edit_draft, "Ask anything"),
                ui::hstack([
                    ui::select(self.seat.selected_model, ["gemini-neon", "claude-opus", "codex"], pick_model),
                    ui::with_attr(ui::button("Voice", |p| p), "data-action", "os:voice-toggle"),
                    ui::button("Send", send_draft, false, "primary"),
                ]),
            ]),
        ])
    }
}
```
    """.trimIndent()

    val DAILY_NOTE_MOBILE_MEMEX: String = """
```dailynote
Daily Note
```

```lina
use ui;

struct DailyTask {
    label: str,
    done: bool,
}

struct DailySeat {
    draft: str = "",
    show_done: bool = true,
}

struct DailyPage @card(dailynote) {
    title: str,
    tasks: [DailyTask],
    seat: DailySeat,
}

impl DailyPage {
    fn from_text(_raw: str) -> DailyPage {
        DailyPage {
            title = "Daily Note",
            tasks = [
                DailyTask { label = "Review RenderTreeCompose", done = false },
                DailyTask { label = "Check zero CRDT writes on local state", done = true },
            ],
            seat = DailySeat { },
        }
    }

    fn local(self) -> DailySeat { self.seat }

    fn with_local(self, mine: DailySeat) -> DailyPage {
        DailyPage { seat = mine, ..self }
    }
}

fn edit_daily_draft(p: DailyPage, v: str) -> DailyPage {
    p.seat.draft = v;
    p
}

fn toggle_show_done(p: DailyPage, show: bool) -> DailyPage {
    p.seat.show_done = show;
    p
}

fn toggle_task_at(p: DailyPage, idx: int, checked: bool) -> DailyPage {
    if idx < 0 || idx >= p.tasks.len() { return p }
    p.tasks[idx].done = checked;
    p
}

fn add_daily_task(p: DailyPage) -> DailyPage {
    let trimmed = p.seat.draft.trim();
    if trimmed == "" { return p }
    p.tasks.push(DailyTask { label = trimmed, done = false });
    p.seat.draft = "";
    p
}

impl ui::Face for DailyPage {
    fn view(self) -> ui::View<DailyPage> {
        let rows: [ui::View<DailyPage>] = [];
        for i in 0..self.tasks.len() {
            let t = self.tasks[i];
            if self.seat.show_done || !t.done {
                rows.push(ui::checkbox(t.done, t.label, |p, checked| toggle_task_at(p, i, checked)));
            }
        }
        ui::vstack([
            ui::hstack([
                ui::with_attr(ui::button("Pages", |p| p), "data-action", "os:open-pages"),
                ui::heading(self.title),
                ui::badge(f"{self.tasks.len()} items"),
            ]),
            ui::checkbox(self.seat.show_done, "Show completed", toggle_show_done),
            ui::card(rows),
            ui::hstack([
                ui::input(self.seat.draft, edit_daily_draft, false, "Task", "Add a note or task..."),
                ui::button("Add", add_daily_task, false, "primary"),
            ]),
        ])
    }
}
```
    """.trimIndent()
}

/**
 * Generic session controller mediating between `RenderTreeBackend` and
 * `RenderTreeCompose` with explicit sealed state (zero sentinels).
 */
sealed interface RenderSessionUiState {
    data object Idle : RenderSessionUiState
    data class Ready(val snapshot: RenderTreeSnapshotModel) : RenderSessionUiState
    data class Fault(val code: String, val message: String, val lastSnapshot: RenderTreeSnapshotModel? = null) :
        RenderSessionUiState
}

class RenderTreeSessionController(
    private val backend: RenderTreeBackend = NativeRenderTreeBackend,
    private val viewerId: String = "android-local",
) {
    var state: RenderSessionUiState = RenderSessionUiState.Idle
        private set

    fun openPage(
        pageId: String,
        memexText: String,
        kits: Map<String, String> = emptyMap(),
        initialLocals: Map<String, Map<String, String>> = emptyMap(),
    ): RenderSessionUiState {
        currentSessionId()?.let { backend.close(it) }
        state = when (val res = backend.loadPage(pageId, viewerId, memexText, kits, initialLocals)) {
            is RenderBridgeResult.Ok -> RenderSessionUiState.Ready(res.data)
            is RenderBridgeResult.Err -> RenderSessionUiState.Fault(res.code, res.message)
        }
        return state
    }

    fun dispatch(event: RtUiEvent): RenderSessionUiState {
        val current = currentSnapshot()
            ?: return RenderSessionUiState.Fault("no_session", "No active RenderTree session").also { state = it }
        state = when (val res = backend.dispatch(current.sessionId, event, viewerId)) {
            is RenderBridgeResult.Ok -> RenderSessionUiState.Ready(res.data)
            is RenderBridgeResult.Err -> RenderSessionUiState.Fault(res.code, res.message, current)
        }
        return state
    }

    fun updateLocals(writes: List<RtLocalWrite>): RenderSessionUiState {
        val current = currentSnapshot()
            ?: return RenderSessionUiState.Fault("no_session", "No active RenderTree session").also { state = it }
        state = when (val res = backend.updateLocals(current.sessionId, writes, viewerId)) {
            is RenderBridgeResult.Ok -> RenderSessionUiState.Ready(res.data)
            is RenderBridgeResult.Err -> RenderSessionUiState.Fault(res.code, res.message, current)
        }
        return state
    }

    fun close() {
        currentSessionId()?.let { backend.close(it) }
        state = RenderSessionUiState.Idle
    }

    fun currentSnapshot(): RenderTreeSnapshotModel? = when (val s = state) {
        is RenderSessionUiState.Ready -> s.snapshot
        is RenderSessionUiState.Fault -> s.lastSnapshot
        RenderSessionUiState.Idle -> null
    }

    private fun currentSessionId(): String? = currentSnapshot()?.sessionId
}

// ── Generic Jetpack Compose Interpreter ────────────────────────────────

/**
 * Single generic Jetpack Compose interpreter for `IRenderTree@1` / `ui::Face`
 * node trees. Owns zero feature-specific screen logic.
 */
@Composable
fun RenderTreeCompose(
    cardId: String,
    root: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    modifier: Modifier = Modifier,
    onHostEdgeAction: (String) -> Boolean = { false },
    onLinkClick: (String) -> Unit = {},
) {
    RenderTreeNode(
        cardId = cardId,
        node = root,
        onEvent = onEvent,
        onHostEdgeAction = onHostEdgeAction,
        onLinkClick = onLinkClick,
        modifier = modifier,
    )
}

@Composable
private fun RenderTreeNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    if (node.el == "style" || node.hasToken("af-hidden")) {
        return
    }
    var baseMod = modifier
    if (node.pad != null && node.el != "card") {
        baseMod = baseMod.padding(node.pad.dp)
    }
    if (node.width != null && node.width > 0f) {
        baseMod = baseMod.width(node.width.dp)
    }
    if (node.height != null && node.height > 0f && node.el != "scroll") {
        baseMod = baseMod.heightIn(min = node.height.dp)
    }
    if (!node.aria.isNullOrBlank()) {
        baseMod = baseMod.semantics { contentDescription = node.aria }
    }

    when (node.el) {
        "vstack", "section" -> {
            val spacing = (node.gap ?: if (node.el == "section") 10f else 8f).dp
            Column(
                modifier = baseMod.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(spacing),
            ) {
                if (!node.title.isNullOrBlank() && node.el == "section") {
                    Text(
                        text = node.title,
                        color = FullAppColors.TextSecondary,
                        fontSize = 12.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                node.kids.forEach { kid ->
                    RenderTreeNode(
                        cardId = cardId,
                        node = kid,
                        onEvent = onEvent,
                        onHostEdgeAction = onHostEdgeAction,
                        onLinkClick = onLinkClick,
                        modifier = if (kid.grow) Modifier.weight(1f) else Modifier,
                    )
                }
            }
        }

        "hstack", "row" -> {
            val spacing = (node.gap ?: 8f).dp
            Row(
                modifier = baseMod.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(spacing),
                verticalAlignment = Alignment.CenterVertically,
            ) {
                node.kids.forEach { kid ->
                    RenderTreeNode(
                        cardId = cardId,
                        node = kid,
                        onEvent = onEvent,
                        onHostEdgeAction = onHostEdgeAction,
                        onLinkClick = onLinkClick,
                        modifier = if (kid.grow) Modifier.weight(1f) else Modifier,
                    )
                }
            }
        }

        "grid" -> {
            val cols = (node.columns ?: 2).coerceIn(1, 6)
            val spacing = (node.gap ?: 8f).dp
            val rows = node.kids.chunked(cols)
            Column(
                modifier = baseMod.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(spacing),
            ) {
                rows.forEach { chunk ->
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(spacing),
                    ) {
                        chunk.forEach { kid ->
                            Box(modifier = Modifier.weight(1f)) {
                                RenderTreeNode(
                                    cardId = cardId,
                                    node = kid,
                                    onEvent = onEvent,
                                    onHostEdgeAction = onHostEdgeAction,
                                    onLinkClick = onLinkClick,
                                )
                            }
                        }
                        repeat(cols - chunk.size) {
                            Spacer(modifier = Modifier.weight(1f))
                        }
                    }
                }
            }
        }

        "card" -> {
            val pad = (node.pad ?: 12f).dp
            val spacing = (node.gap ?: 8f).dp
            Column(
                modifier = baseMod
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(FullAppSpacing.CardRadius))
                    .background(FullAppColors.Surface)
                    .border(FullAppSpacing.Hairline, FullAppColors.BorderSubtle, RoundedCornerShape(FullAppSpacing.CardRadius))
                    .padding(pad),
                verticalArrangement = Arrangement.spacedBy(spacing),
            ) {
                if (node.text.isNotEmpty()) {
                    Text(text = node.text, color = FullAppColors.TextPrimary, fontSize = 15.sp)
                }
                node.kids.forEach { kid ->
                    RenderTreeNode(
                        cardId = cardId,
                        node = kid,
                        onEvent = onEvent,
                        onHostEdgeAction = onHostEdgeAction,
                        onLinkClick = onLinkClick,
                    )
                }
            }
        }

        "list" -> {
            val spacing = (node.gap ?: 6f).dp
            Column(
                modifier = baseMod.fillMaxWidth(),
                verticalArrangement = Arrangement.spacedBy(spacing),
            ) {
                node.kids.forEach { kid ->
                    RenderTreeNode(
                        cardId = cardId,
                        node = kid,
                        onEvent = onEvent,
                        onHostEdgeAction = onHostEdgeAction,
                        onLinkClick = onLinkClick,
                    )
                }
            }
        }

        "heading" -> {
            val isSub = node.hasToken("h2") || node.hasToken("h3") || node.hasToken("dn-h2") || node.hasToken("dn-h3")
            Text(
                text = node.text,
                color = FullAppColors.TextPrimary,
                fontSize = if (isSub) 16.sp else 20.sp,
                lineHeight = if (isSub) 22.sp else 26.sp,
                fontWeight = FontWeight.SemiBold,
                maxLines = 2,
                overflow = TextOverflow.Ellipsis,
                modifier = baseMod,
            )
        }

        "text", "span", "strong" -> {
            val isMuted = node.hasToken("muted") || node.hasToken("dim") || node.hasToken("af-empty-hint")
            val isBold = node.el == "strong" || node.hasToken("bold") || node.hasToken("rt-bold")
            val isMono = node.pre || node.hasToken("mono") || node.hasToken("rt-mono")
            val fg = if (isMuted) FullAppColors.TextSecondary else FullAppColors.TextPrimary
            if (node.kids.isEmpty()) {
                Text(
                    text = node.text,
                    color = fg,
                    fontSize = if (isMono) 13.sp else 15.sp,
                    lineHeight = if (isMono) 19.sp else 22.sp,
                    fontWeight = if (isBold) FontWeight.SemiBold else FontWeight.Normal,
                    fontFamily = if (isMono) FontFamily.Monospace else FontFamily.SansSerif,
                    modifier = baseMod,
                )
            } else {
                Column(modifier = baseMod, verticalArrangement = Arrangement.spacedBy(4.dp)) {
                    if (node.text.isNotEmpty()) {
                        Text(
                            text = node.text,
                            color = fg,
                            fontSize = 15.sp,
                            fontWeight = if (isBold) FontWeight.SemiBold else FontWeight.Normal,
                        )
                    }
                    node.kids.forEach { kid ->
                        RenderTreeNode(cardId, kid, onEvent, onHostEdgeAction, onLinkClick)
                    }
                }
            }
        }

        "badge" -> {
            val lower = "${node.text} ${node.cls}".lowercase()
            val (bg, fg) = when {
                "disconnected" in lower || "danger" in lower || "error" in lower || "offline" in lower ->
                    FullAppColors.DangerBg to FullAppColors.Offline
                "needs-you" in lower || "working" in lower || "warn" in lower ->
                    FullAppColors.NeedsYouBg to FullAppColors.NeedsYou
                "recommended" in lower || "connected" in lower || "live" in lower || "ok" in lower ->
                    FullAppColors.RecommendedBg to FullAppColors.Recommended
                else -> FullAppColors.SurfaceChip to FullAppColors.TextSecondary
            }
            Box(
                modifier = baseMod
                    .clip(RoundedCornerShape(FullAppSpacing.ChipRadius))
                    .background(bg)
                    .padding(horizontal = 9.dp, vertical = 4.dp),
            ) {
                Text(
                    text = node.text,
                    color = fg,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.SemiBold,
                    maxLines = 1,
                    overflow = TextOverflow.Ellipsis,
                )
            }
        }

        "button", "item" -> {
            val isPrimary = node.hasToken("primary")
            val isDanger = node.hasToken("danger")
            val isSelected = node.hasToken("selected")
            val bg = when {
                node.disabled -> FullAppColors.Surface
                isPrimary -> FullAppColors.Accent
                isDanger -> FullAppColors.DangerBg
                isSelected -> FullAppColors.SurfacePressed
                node.el == "item" -> FullAppColors.Surface
                else -> FullAppColors.SurfaceElevated
            }
            val border = when {
                isSelected -> FullAppColors.Accent
                isDanger -> FullAppColors.Danger
                else -> FullAppColors.Border
            }
            val fg = when {
                node.disabled -> FullAppColors.TextTertiary
                isPrimary -> FullAppColors.Background
                isDanger -> FullAppColors.Offline
                else -> FullAppColors.TextPrimary
            }
            val shape = RoundedCornerShape(if (node.el == "item") 12.dp else 10.dp)
            val dataAction = node.attrs["data-action"]
            Box(
                modifier = baseMod
                    .let { if (node.el == "item") it.fillMaxWidth() else it }
                    .clip(shape)
                    .background(bg)
                    .border(FullAppSpacing.Hairline, border, shape)
                    .clickable(enabled = !node.disabled) {
                        if (dataAction != null && onHostEdgeAction(dataAction)) {
                            return@clickable
                        }
                        val act = node.action
                        if (dataAction != null && !act.isNullOrBlank()) {
                            onEvent(RtUiEvent.DataAction(cardId, act, dataAction, node.payload))
                        } else if (!act.isNullOrBlank()) {
                            onEvent(RtUiEvent.Click(cardId, act, node.payload))
                        }
                    }
                    .padding(horizontal = 12.dp, vertical = 8.dp),
            ) {
                if (node.kids.isEmpty()) {
                    Text(
                        text = node.text,
                        color = fg,
                        fontSize = 13.5.sp,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                    )
                } else {
                    Row(
                        horizontalArrangement = Arrangement.spacedBy(6.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        if (node.text.isNotEmpty()) {
                            Text(text = node.text, color = fg, fontSize = 13.5.sp, fontWeight = FontWeight.SemiBold)
                        }
                        node.kids.forEach { kid ->
                            RenderTreeNode(cardId, kid, onEvent, onHostEdgeAction, onLinkClick)
                        }
                    }
                }
            }
        }

        "select" -> RenderSelectNode(cardId, node, onEvent, baseMod)

        "textarea" -> RenderTextInputNode(cardId, node, multiline = true, onEvent = onEvent, modifier = baseMod)

        "input" -> {
            when {
                node.options.isNotEmpty() -> RenderSelectNode(cardId, node, onEvent, baseMod)
                node.area || (node.rows != null && node.rows > 1) ->
                    RenderTextInputNode(cardId, node, multiline = true, onEvent = onEvent, modifier = baseMod)
                else -> RenderTextInputNode(cardId, node, multiline = false, onEvent = onEvent, modifier = baseMod)
            }
        }

        "checkbox" -> {
            val checked = node.value.asBool()
            Row(
                modifier = baseMod
                    .fillMaxWidth()
                    .clickable(enabled = !node.disabled) {
                        val f = node.field ?: return@clickable
                        onEvent(RtUiEvent.Checkbox(cardId, f, !checked))
                    }
                    .padding(vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Checkbox(
                    checked = checked,
                    enabled = !node.disabled,
                    onCheckedChange = { next ->
                        val f = node.field
                        if (f != null) {
                            onEvent(RtUiEvent.Checkbox(cardId, f, next))
                        }
                    },
                    colors = CheckboxDefaults.colors(
                        checkedColor = FullAppColors.Accent,
                        uncheckedColor = FullAppColors.TextSecondary,
                        checkmarkColor = FullAppColors.Background,
                    ),
                )
                Text(
                    text = node.text,
                    color = FullAppColors.TextPrimary,
                    fontSize = 14.sp,
                )
            }
        }

        "toggle" -> {
            val checked = node.value.asBool()
            Row(
                modifier = baseMod
                    .fillMaxWidth()
                    .clickable(enabled = !node.disabled) {
                        val f = node.field ?: return@clickable
                        onEvent(RtUiEvent.Toggle(cardId, f, !checked))
                    }
                    .padding(vertical = 2.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.SpaceBetween,
            ) {
                Text(
                    text = node.text,
                    color = FullAppColors.TextPrimary,
                    fontSize = 14.sp,
                    modifier = Modifier.weight(1f),
                )
                Switch(
                    checked = checked,
                    enabled = !node.disabled,
                    onCheckedChange = { next ->
                        val f = node.field
                        if (f != null) {
                            onEvent(RtUiEvent.Toggle(cardId, f, next))
                        }
                    },
                    colors = SwitchDefaults.colors(
                        checkedThumbColor = FullAppColors.Background,
                        checkedTrackColor = FullAppColors.Accent,
                        uncheckedThumbColor = FullAppColors.TextSecondary,
                        uncheckedTrackColor = FullAppColors.SurfaceElevated,
                    ),
                )
            }
        }

        "code" -> {
            Box(
                modifier = baseMod
                    .clip(RoundedCornerShape(6.dp))
                    .background(FullAppColors.SurfaceChip)
                    .padding(horizontal = 6.dp, vertical = 2.dp),
            ) {
                Text(
                    text = node.text,
                    color = FullAppColors.TextPrimary,
                    fontSize = 13.sp,
                    fontFamily = FontFamily.Monospace,
                )
            }
        }

        "codeblock" -> RenderCodeBlockNode(node, baseMod)

        "table" -> RenderTableNode(cardId, node, onEvent, onHostEdgeAction, onLinkClick, baseMod)

        "table_box" -> RenderStructuredTableBoxNode(cardId, node, onEvent, onHostEdgeAction, onLinkClick, baseMod)

        "svg" -> RenderSvgNode(cardId, node, onEvent, onHostEdgeAction, baseMod)

        "divider" -> HorizontalDivider(
            modifier = baseMod.fillMaxWidth().padding(vertical = 4.dp),
            thickness = FullAppSpacing.Hairline,
            color = FullAppColors.BorderSubtle,
        )

        "spacer" -> Spacer(
            modifier = if (node.height != null && node.height > 0f) {
                baseMod.height(node.height.dp)
            } else {
                baseMod.height(8.dp)
            },
        )

        "details" -> RenderDetailsNode(cardId, node, onEvent, onHostEdgeAction, onLinkClick, baseMod)

        "progress" -> {
            val progressVal = (node.value.asFloatOrNull() ?: 0f).coerceIn(0f, 1f)
            LinearProgressIndicator(
                progress = { progressVal },
                modifier = baseMod
                    .fillMaxWidth()
                    .height(6.dp)
                    .clip(RoundedCornerShape(3.dp)),
                color = FullAppColors.Accent,
                trackColor = FullAppColors.SurfaceElevated,
            )
        }

        "alert" -> {
            val isDanger = node.hasToken("danger") || node.hasToken("error")
            val bg = if (isDanger) FullAppColors.DangerBg else FullAppColors.NeedsYouBg
            val fg = if (isDanger) FullAppColors.Offline else FullAppColors.NeedsYou
            Column(
                modifier = baseMod
                    .fillMaxWidth()
                    .clip(RoundedCornerShape(12.dp))
                    .background(bg)
                    .padding(horizontal = 12.dp, vertical = 10.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                if (node.text.isNotEmpty()) {
                    Text(text = node.text, color = fg, fontSize = 13.5.sp, fontWeight = FontWeight.Medium)
                }
                node.kids.forEach { kid ->
                    RenderTreeNode(cardId, kid, onEvent, onHostEdgeAction, onLinkClick)
                }
            }
        }

        "link" -> {
            Text(
                text = node.text.ifEmpty { node.href },
                color = FullAppColors.Accent,
                fontSize = 14.sp,
                textDecoration = TextDecoration.Underline,
                modifier = baseMod.clickable {
                    val act = node.action
                    if (!act.isNullOrBlank() && node.href.isEmpty()) {
                        onEvent(RtUiEvent.Click(cardId, act, node.payload))
                    } else if (node.href.isNotEmpty()) {
                        onLinkClick(node.href)
                    }
                },
            )
        }

        // Forward-compatible Path C Phase 1 nodes:
        "scroll" -> RenderBoundedScrollNode(cardId, node, onEvent, onHostEdgeAction, onLinkClick, baseMod)

        "image" -> RenderAsyncImageNode(node, baseMod)

        "expandable" -> RenderExpandablePortalNode(cardId, node, onEvent, onHostEdgeAction, onLinkClick, baseMod)

        else -> {
            Column(modifier = baseMod.fillMaxWidth(), verticalArrangement = Arrangement.spacedBy(6.dp)) {
                if (node.text.isNotEmpty()) {
                    Text(text = node.text, color = FullAppColors.TextPrimary, fontSize = 14.sp)
                }
                node.kids.forEach { kid ->
                    RenderTreeNode(cardId, kid, onEvent, onHostEdgeAction, onLinkClick)
                }
            }
        }
    }
}

@Composable
private fun RenderTextInputNode(
    cardId: String,
    node: RtNode,
    multiline: Boolean,
    onEvent: (RtUiEvent) -> Unit,
    modifier: Modifier = Modifier,
) {
    val modelValue = node.value.asText()
    var localValue by remember(node.field) { mutableStateOf(modelValue) }
    LaunchedEffect(modelValue) {
        if (modelValue != localValue) {
            localValue = modelValue
        }
    }
    val shape = RoundedCornerShape(14.dp)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(FullAppColors.SurfaceElevated)
            .border(FullAppSpacing.Hairline, FullAppColors.Border, shape)
            .padding(horizontal = 12.dp, vertical = 10.dp),
    ) {
        if (localValue.isEmpty() && node.placeholder.isNotEmpty()) {
            Text(
                text = node.placeholder,
                color = FullAppColors.TextTertiary,
                fontSize = 15.sp,
            )
        }
        BasicTextField(
            value = localValue,
            onValueChange = { next ->
                localValue = next
                val f = node.field
                if (f != null) {
                    // Direct 0ms dispatch, zero debounce timer.
                    onEvent(RtUiEvent.Input(cardId, f, next, commit = false))
                }
            },
            enabled = !node.disabled,
            singleLine = !multiline,
            minLines = if (multiline) (node.rows ?: 2).coerceIn(2, 8) else 1,
            maxLines = if (multiline) 8 else 1,
            textStyle = TextStyle(
                color = FullAppColors.TextPrimary,
                fontSize = 15.sp,
                lineHeight = 21.sp,
            ),
            cursorBrush = SolidColor(FullAppColors.Accent),
            modifier = Modifier.fillMaxWidth(),
        )
    }
}

@Composable
private fun RenderSelectNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    modifier: Modifier = Modifier,
) {
    var menuOpen by remember(node.field) { mutableStateOf(false) }
    val currentVal = node.value.asText()
    val currentLabel = node.options.firstOrNull { it.value == currentVal }?.label
        ?: currentVal.ifEmpty { node.options.firstOrNull()?.label ?: "Select" }
    val shape = RoundedCornerShape(10.dp)
    Box(modifier = modifier) {
        Row(
            modifier = Modifier
                .clip(shape)
                .background(FullAppColors.SurfaceElevated)
                .border(FullAppSpacing.Hairline, FullAppColors.Border, shape)
                .clickable(enabled = !node.disabled) { menuOpen = true }
                .padding(horizontal = 12.dp, vertical = 8.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(6.dp),
        ) {
            Text(
                text = currentLabel,
                color = FullAppColors.TextPrimary,
                fontSize = 13.sp,
                fontWeight = FontWeight.Medium,
            )
            FullAppIcons.ChevronDown(modifier = Modifier.size(14.dp), color = FullAppColors.TextSecondary)
        }
        DropdownMenu(
            expanded = menuOpen,
            onDismissRequest = { menuOpen = false },
            modifier = Modifier.background(FullAppColors.SurfaceElevated),
        ) {
            node.options.forEach { opt ->
                DropdownMenuItem(
                    text = {
                        Text(
                            text = opt.label,
                            color = if (opt.value == currentVal) FullAppColors.Accent else FullAppColors.TextPrimary,
                            fontSize = 14.sp,
                        )
                    },
                    onClick = {
                        menuOpen = false
                        val f = node.field
                        if (f != null) {
                            onEvent(RtUiEvent.Select(cardId, f, opt.value))
                        }
                    },
                )
            }
        }
    }
}

@Composable
private fun RenderCodeBlockNode(
    node: RtNode,
    modifier: Modifier = Modifier,
) {
    val context = LocalContext.current
    var copied by remember(node.text) { mutableStateOf(false) }
    val highlighted = remember(node.text) { LinaSyntaxHighlighter.highlight(node.text) }
    val langLabel = node.language.ifBlank { "lina" }
    val shape = RoundedCornerShape(12.dp)

    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(Color(0xFF121418))
            .border(FullAppSpacing.Hairline, FullAppColors.BorderSubtle, shape),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .background(FullAppColors.SurfaceElevated)
                .padding(horizontal = 12.dp, vertical = 6.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = langLabel,
                color = FullAppColors.TextSecondary,
                fontSize = 11.5.sp,
                fontWeight = FontWeight.SemiBold,
                fontFamily = FontFamily.Monospace,
            )
            Row(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(FullAppColors.SurfaceChip)
                    .clickable {
                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                        cm?.setPrimaryClip(ClipData.newPlainText("code", node.text))
                        copied = true
                    }
                    .padding(horizontal = 8.dp, vertical = 4.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(5.dp),
            ) {
                FullAppIcons.Copy(
                    modifier = Modifier.size(13.dp),
                    color = if (copied) FullAppColors.Recommended else FullAppColors.TextSecondary,
                )
                Text(
                    text = if (copied) "Copied" else "Copy",
                    color = if (copied) FullAppColors.Recommended else FullAppColors.TextPrimary,
                    fontSize = 11.5.sp,
                    fontWeight = FontWeight.Medium,
                )
            }
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .horizontalScroll(rememberScrollState())
                .padding(12.dp),
        ) {
            Text(
                text = highlighted,
                color = FullAppColors.TextPrimary,
                fontSize = 13.sp,
                lineHeight = 19.sp,
                fontFamily = FontFamily.Monospace,
            )
        }
    }
}

@Composable
private fun RenderTableNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shape = RoundedCornerShape(10.dp)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(FullAppColors.Surface)
            .border(FullAppSpacing.Hairline, FullAppColors.BorderSubtle, shape)
            .horizontalScroll(rememberScrollState()),
    ) {
        Column {
            if (node.tableHead.isNotEmpty()) {
                Row(
                    modifier = Modifier
                        .background(FullAppColors.SurfaceElevated)
                        .padding(horizontal = 10.dp, vertical = 8.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    node.tableHead.forEach { h ->
                        Text(
                            text = h,
                            color = FullAppColors.TextPrimary,
                            fontSize = 12.5.sp,
                            fontWeight = FontWeight.SemiBold,
                            modifier = Modifier.widthIn(min = 84.dp),
                        )
                    }
                }
                HorizontalDivider(thickness = FullAppSpacing.Hairline, color = FullAppColors.BorderSubtle)
            }
            node.tableRows.forEachIndexed { idx, row ->
                Row(
                    modifier = Modifier.padding(horizontal = 10.dp, vertical = 7.dp),
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    row.forEach { cell ->
                        Box(modifier = Modifier.widthIn(min = 84.dp)) {
                            if (cell.node != null) {
                                RenderTreeNode(cardId, cell.node, onEvent, onHostEdgeAction, onLinkClick)
                            } else {
                                Text(text = cell.text, color = FullAppColors.TextSecondary, fontSize = 13.sp)
                            }
                        }
                    }
                }
                if (idx < node.tableRows.lastIndex) {
                    HorizontalDivider(thickness = FullAppSpacing.Hairline, color = FullAppColors.BorderSubtle)
                }
            }
        }
    }
}

@Composable
private fun RenderStructuredTableBoxNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val shape = RoundedCornerShape(10.dp)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(FullAppColors.Surface)
            .border(FullAppSpacing.Hairline, FullAppColors.BorderSubtle, shape)
            .horizontalScroll(rememberScrollState()),
    ) {
        Column {
            node.kids.forEach { section ->
                val isHead = section.el == "thead"
                val rows = if (section.el == "tr") listOf(section) else section.kids
                rows.forEach { tr ->
                    Row(
                        modifier = Modifier
                            .let { if (isHead) it.background(FullAppColors.SurfaceElevated) else it }
                            .padding(horizontal = 10.dp, vertical = 7.dp),
                        horizontalArrangement = Arrangement.spacedBy(12.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        tr.kids.forEach { cell ->
                            Box(modifier = Modifier.widthIn(min = 84.dp)) {
                                if (cell.kids.isEmpty()) {
                                    Text(
                                        text = cell.text,
                                        color = if (isHead) FullAppColors.TextPrimary else FullAppColors.TextSecondary,
                                        fontSize = 13.sp,
                                        fontWeight = if (isHead) FontWeight.SemiBold else FontWeight.Normal,
                                    )
                                } else {
                                    Row(horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                                        cell.kids.forEach { k ->
                                            RenderTreeNode(cardId, k, onEvent, onHostEdgeAction, onLinkClick)
                                        }
                                    }
                                }
                            }
                        }
                    }
                    HorizontalDivider(thickness = FullAppSpacing.Hairline, color = FullAppColors.BorderSubtle)
                }
            }
        }
    }
}

@Composable
private fun RenderSvgNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    modifier: Modifier = Modifier,
) {
    val parsed = remember(node.html) { SvgLiteParser.parse(node.html) }
    val aspect = (parsed.viewBoxWidth / parsed.viewBoxHeight).coerceIn(0.25f, 4.5f)
    Canvas(
        modifier = modifier
            .fillMaxWidth()
            .aspectRatio(aspect)
            .clip(RoundedCornerShape(10.dp))
            .background(FullAppColors.Surface)
            .pointerInput(parsed, node.action) {
                detectTapGestures { tap ->
                    if (size.width <= 0 || size.height <= 0) return@detectTapGestures
                    val sx = parsed.viewBoxWidth / size.width.toFloat()
                    val sy = parsed.viewBoxHeight / size.height.toFloat()
                    val hit = parsed.hitTest(tap.x * sx, tap.y * sy) ?: return@detectTapGestures
                    if (onHostEdgeAction(hit)) return@detectTapGestures
                    val act = node.action ?: return@detectTapGestures
                    onEvent(RtUiEvent.DataAction(cardId, act, hit, hit))
                }
            },
    ) {
        val sx = size.width / parsed.viewBoxWidth
        val sy = size.height / parsed.viewBoxHeight
        for (prim in parsed.primitives) {
            val fill = SvgLiteParser.parseColorOrNull(prim.fillHex)
            val stroke = SvgLiteParser.parseColorOrNull(prim.strokeHex)
            val sw = (prim.strokeWidth * ((sx + sy) * 0.5f)).coerceAtLeast(1f)
            when (prim) {
                is SvgPrimitive.RectPrim -> {
                    val tl = Offset(prim.x * sx, prim.y * sy)
                    val sz = Size(prim.width * sx, prim.height * sy)
                    val cr = CornerRadius(prim.rx * sx, prim.rx * sy)
                    if (fill != null) drawRoundRect(color = fill, topLeft = tl, size = sz, cornerRadius = cr, style = Fill)
                    if (stroke != null) drawRoundRect(color = stroke, topLeft = tl, size = sz, cornerRadius = cr, style = Stroke(sw))
                }

                is SvgPrimitive.CirclePrim -> {
                    val center = Offset(prim.cx * sx, prim.cy * sy)
                    val radius = prim.r * ((sx + sy) * 0.5f)
                    if (fill != null) drawCircle(color = fill, radius = radius, center = center, style = Fill)
                    if (stroke != null) drawCircle(color = stroke, radius = radius, center = center, style = Stroke(sw))
                }

                is SvgPrimitive.LinePrim -> {
                    if (stroke != null) {
                        drawLine(
                            color = stroke,
                            start = Offset(prim.x1 * sx, prim.y1 * sy),
                            end = Offset(prim.x2 * sx, prim.y2 * sy),
                            strokeWidth = sw,
                        )
                    }
                }
            }
        }
    }
}

@Composable
private fun RenderDetailsNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    var expanded by rememberSaveable(node.field ?: node.summary) { mutableStateOf(node.open ?: false) }
    val shape = RoundedCornerShape(14.dp)
    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(FullAppColors.Surface)
            .border(FullAppSpacing.Hairline, FullAppColors.BorderSubtle, shape),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .clickable { expanded = !expanded }
                .padding(horizontal = 14.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = node.summary.ifEmpty { node.text.ifEmpty { "Details" } },
                color = FullAppColors.TextPrimary,
                fontSize = 14.sp,
                fontWeight = FontWeight.Medium,
            )
            if (expanded) {
                FullAppIcons.ChevronUp(modifier = Modifier.size(16.dp), color = FullAppColors.TextSecondary)
            } else {
                FullAppIcons.ChevronDown(modifier = Modifier.size(16.dp), color = FullAppColors.TextSecondary)
            }
        }
        if (expanded) {
            HorizontalDivider(thickness = FullAppSpacing.Hairline, color = FullAppColors.BorderSubtle)
            Column(
                modifier = Modifier.padding(12.dp),
                verticalArrangement = Arrangement.spacedBy(6.dp),
            ) {
                node.kids.forEach { kid ->
                    RenderTreeNode(cardId, kid, onEvent, onHostEdgeAction, onLinkClick)
                }
            }
        }
    }
}

@Composable
private fun RenderBoundedScrollNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    val maxDp = (node.maxHeight ?: 360f).coerceIn(80f, 1200f).dp
    val scrollState = rememberScrollState()
    val behavior = node.overscroll
    val nestedConnection = remember(behavior) {
        object : NestedScrollConnection {
            override fun onPostScroll(
                consumed: Offset,
                available: Offset,
                source: NestedScrollSource,
            ): Offset {
                val absorbY = OverscrollContainMath.consumedResidualScroll(behavior, available.y)
                return if (absorbY != 0f) Offset(0f, absorbY) else Offset.Zero
            }

            override suspend fun onPostFling(consumed: Velocity, available: Velocity): Velocity {
                val absorbY = OverscrollContainMath.consumedResidualVelocity(behavior, available.y)
                return if (absorbY != 0f) Velocity(0f, absorbY) else Velocity.Zero
            }
        }
    }

    LaunchedEffect(scrollState.value, scrollState.isScrollInProgress) {
        val f = node.field
        if (!scrollState.isScrollInProgress && !f.isNullOrBlank() && scrollState.value > 0) {
            onEvent(
                RtUiEvent.Scroll(
                    target = cardId,
                    field = f,
                    offsetY = scrollState.value.toDouble(),
                    maxOffsetY = scrollState.maxValue.toDouble(),
                ),
            )
        }
    }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .heightIn(max = maxDp)
            .nestedScroll(nestedConnection)
            .verticalScroll(scrollState),
        verticalArrangement = Arrangement.spacedBy((node.gap ?: 8f).dp),
    ) {
        node.kids.forEach { kid ->
            RenderTreeNode(cardId, kid, onEvent, onHostEdgeAction, onLinkClick)
        }
    }
}

private sealed interface AsyncImageState {
    data object Loading : AsyncImageState
    data class Loaded(val bitmap: ImageBitmap, val width: Int, val height: Int) : AsyncImageState
    data class Failed(val reason: String) : AsyncImageState
}

@Composable
private fun RenderAsyncImageNode(
    node: RtNode,
    modifier: Modifier = Modifier,
) {
    var imgState by remember(node.src) { mutableStateOf<AsyncImageState>(AsyncImageState.Loading) }

    LaunchedEffect(node.src) {
        imgState = withContext(Dispatchers.IO) {
            decodeImageAsync(node.src)
        }
    }

    val aspect = when (val st = imgState) {
        is AsyncImageState.Loaded -> ImageAspectMath.resolveAspectRatio(node.aspectRatio, st.width, st.height)
        else -> ImageAspectMath.resolveAspectRatio(node.aspectRatio)
    }

    val shape = RoundedCornerShape(12.dp)
    Box(
        modifier = modifier
            .fillMaxWidth()
            .aspectRatio(aspect)
            .clip(shape)
            .background(FullAppColors.SurfaceElevated)
            .border(FullAppSpacing.Hairline, FullAppColors.BorderSubtle, shape),
        contentAlignment = Alignment.Center,
    ) {
        when (val st = imgState) {
            is AsyncImageState.Loaded -> Image(
                bitmap = st.bitmap,
                contentDescription = node.alt.ifBlank { null },
                contentScale = ContentScale.Fit,
                modifier = Modifier.fillMaxSize(),
            )

            AsyncImageState.Loading -> Text(
                text = "Loading image…",
                color = FullAppColors.TextSecondary,
                fontSize = 12.sp,
            )

            is AsyncImageState.Failed -> Text(
                text = node.alt.ifBlank { st.reason },
                color = FullAppColors.TextSecondary,
                fontSize = 12.sp,
                modifier = Modifier.padding(12.dp),
            )
        }
    }
}

private fun decodeImageAsync(src: String): AsyncImageState {
    val trimmed = src.trim()
    if (trimmed.isEmpty()) return AsyncImageState.Failed("Missing image source")
    return runCatching {
        val bytes = ImageAspectMath.decodeBase64DataUri(trimmed)
            ?: when {
                trimmed.startsWith("file://") -> File(trimmed.removePrefix("file://")).readBytes()
                trimmed.startsWith("https://") || ExternalDaemonContract.isAllowedEndpointUrl(trimmed) -> {
                    val conn = (URL(trimmed).openConnection() as HttpURLConnection).apply {
                        connectTimeout = 4_000
                        readTimeout = 8_000
                    }
                    try {
                        if (conn.responseCode !in 200..299) {
                            return@runCatching AsyncImageState.Failed("Image HTTP ${conn.responseCode}")
                        }
                        conn.inputStream.use { it.readBytes() }
                    } finally {
                        conn.disconnect()
                    }
                }
                else -> return@runCatching AsyncImageState.Failed("Unsupported image URI")
            }
        val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size)
            ?: return@runCatching AsyncImageState.Failed("Could not decode image bytes")
        AsyncImageState.Loaded(bmp.asImageBitmap(), bmp.width, bmp.height)
    }.getOrElse { err ->
        AsyncImageState.Failed(err.message ?: "Image decode failed")
    }
}

@Composable
private fun RenderExpandablePortalNode(
    cardId: String,
    node: RtNode,
    onEvent: (RtUiEvent) -> Unit,
    onHostEdgeAction: (String) -> Boolean,
    onLinkClick: (String) -> Unit,
    modifier: Modifier = Modifier,
) {
    var isExpanded by rememberSaveable(node.field ?: node.summary) {
        mutableStateOf(node.expanded ?: node.open ?: false)
    }
    val shape = RoundedCornerShape(14.dp)

    val portalContent = remember(cardId, node.field, node.summary) {
        movableContentOf { kids: List<RtNode> ->
            kids.forEach { kid ->
                RenderTreeNode(cardId, kid, onEvent, onHostEdgeAction, onLinkClick)
            }
        }
    }

    fun setPortalOpen(open: Boolean) {
        isExpanded = open
        val f = node.field
        if (!f.isNullOrBlank()) {
            onEvent(RtUiEvent.Expand(cardId, f, open))
        }
    }

    Column(
        modifier = modifier
            .fillMaxWidth()
            .clip(shape)
            .background(FullAppColors.Surface)
            .border(FullAppSpacing.Hairline, FullAppColors.BorderSubtle, shape)
            .padding(12.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = node.summary.ifEmpty { node.title ?: "Expanded view" },
                color = FullAppColors.TextPrimary,
                fontSize = 14.sp,
                fontWeight = FontWeight.SemiBold,
            )
            Box(
                modifier = Modifier
                    .clip(RoundedCornerShape(8.dp))
                    .background(FullAppColors.SurfaceElevated)
                    .border(FullAppSpacing.Hairline, FullAppColors.Border, RoundedCornerShape(8.dp))
                    .clickable { setPortalOpen(true) }
                    .padding(horizontal = 10.dp, vertical = 5.dp),
            ) {
                Text(text = "Expand", color = FullAppColors.Accent, fontSize = 12.sp, fontWeight = FontWeight.SemiBold)
            }
        }
        if (!isExpanded) {
            portalContent(node.kids)
        }
    }

    if (isExpanded) {
        Dialog(
            onDismissRequest = { setPortalOpen(false) },
            properties = DialogProperties(
                dismissOnBackPress = true,
                dismissOnClickOutside = false,
                usePlatformDefaultWidth = false,
                decorFitsSystemWindows = false,
            ),
        ) {
            Column(
                modifier = Modifier
                    .fillMaxSize()
                    .background(FullAppColors.Background)
                    .statusBarsPadding()
                    .navigationBarsPadding()
                    .imePadding()
                    .padding(16.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
            ) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text(
                        text = node.summary.ifEmpty { node.title ?: "Expanded view" },
                        color = FullAppColors.TextPrimary,
                        fontSize = 17.sp,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(10.dp))
                            .background(FullAppColors.SurfaceElevated)
                            .clickable { setPortalOpen(false) }
                            .padding(horizontal = 12.dp, vertical = 7.dp),
                    ) {
                        Text(text = "Close", color = FullAppColors.TextPrimary, fontSize = 13.sp, fontWeight = FontWeight.SemiBold)
                    }
                }
                HorizontalDivider(thickness = FullAppSpacing.Hairline, color = FullAppColors.BorderSubtle)
                Column(
                    modifier = Modifier
                        .weight(1f)
                        .verticalScroll(rememberScrollState()),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                ) {
                    portalContent(node.kids)
                }
            }
        }
    }
}
