package family.nina.glassesbridge

import android.content.Context
import android.net.Uri
import org.json.JSONArray
import org.json.JSONObject

// r[impl host.window.cap-manifest]
// r[impl host.window.home-landing]
// r[impl host.window.origin-gate]
/**
 * Uniform `memex.host.v1` thin-host bridge for the smart-glasses Android host.
 * Uses zero extra Gradle dependencies beyond Android SDK + `org.json`.
 */
class HostBridge(
    private val context: Context,
    private val onHudDisplay: (text: String, ttlMs: Int) -> Unit = { _, _ -> },
    private val onVoiceCapture: (active: Boolean) -> Unit = {},
    private val onCameraSnap: () -> Unit = {},
) {
    companion object {
        const val PROTOCOL = "memex.host.v1"
        private const val PREFS_NAME = "nina"
        private const val KEY_HOME = "memex.glasses.window.home"

        fun isOriginAllowed(url: String?, isMainFrame: Boolean): Boolean {
            if (!isMainFrame || url.isNullOrBlank()) return false
            val parsed = Uri.parse(url)
            val scheme = parsed.scheme ?: return false
            val host = parsed.host ?: return false
            return (scheme == "https" && host == "app.vannevar.tech") ||
                (scheme == "http" && (host == "localhost" || host == "127.0.0.1"))
        }

        val SUPPORTED_CAP_INVOKE_NAMES: Set<String> = setOf(
            "window.state",
            "window.set_home",
            "hud.display",
            "voice.capture",
            "camera.snap",
        )

        fun capabilities(): JSONArray {
            val arr = JSONArray()
            arr.put(cap("window.state", "window", "{}", "Read current glasses HUD page and session state.", available = true))
            arr.put(cap("window.set_home", "window", "{\"page\":\"str\",\"x\":\"f64\",\"y\":\"f64\",\"zoom\":\"f64\",\"mode\":\"str\"}", "Persist durable glasses landing frame.", available = true))
            arr.put(cap("hud.display", "hud", "{\"text\":\"str\",\"ttl_ms\":\"int?\"}", "Display a short card or caption on the HUD.", available = true))
            arr.put(cap("voice.capture", "audio", "{\"active\":\"bool\"}", "Start or stop glasses microphone capture.", available = true))
            arr.put(cap("camera.snap", "camera", "{}", "Capture one low-latency glance frame.", available = true))
            arr.put(cap("touchpad.events", "input", "{}", "Temple touchpad events (no listener attached on this host).", available = false))
            return arr
        }

        private fun cap(
            name: String,
            scope: String,
            schema: String,
            description: String,
            available: Boolean,
        ): JSONObject =
            JSONObject()
                .put("name", name)
                .put("scope", scope)
                .put("params_schema", schema)
                .put("description", description)
                .put("available", available)
    }

    private fun readHome(): JSONObject {
        val raw = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .getString(KEY_HOME, null)
        if (!raw.isNullOrBlank()) {
            runCatching { return JSONObject(raw) }
        }
        return JSONObject()
            .put("page", "hud")
            .put("x", 0.0)
            .put("y", 0.0)
            .put("zoom", 1.0)
            .put("mode", "hud")
    }

    private fun saveHome(raw: JSONObject): JSONObject {
        val page = raw.optString("page", "").trim()
        require(page.isNotEmpty()) { "Invalid WindowHome payload." }
        val zoom = raw.optDouble("zoom", 1.0).coerceIn(0.25, 4.0)
        val next = JSONObject()
            .put("page", page)
            .put("x", raw.optDouble("x", 0.0))
            .put("y", raw.optDouble("y", 0.0))
            .put("zoom", zoom)
            .put("mode", raw.optString("mode", "hud").ifBlank { "hud" })
        raw.optJSONObject("bounds")?.let { next.put("bounds", it) }
        context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
            .edit()
            .putString(KEY_HOME, next.toString())
            .apply()
        return next
    }

    private fun hasCapability(name: String): Boolean {
        val list = capabilities()
        for (i in 0 until list.length()) {
            val entry = list.getJSONObject(i)
            if (entry.optString("name") == name) {
                return entry.optBoolean("available", false)
            }
        }
        return false
    }

    private fun windowStateJson(): JSONObject = JSONObject()
        .put("protocol", PROTOCOL)
        .put("host_kind", "glasses")
        .put("window_id", "win-glasses")
        .put("label", "Glasses")
        .put("visible", true)
        .put("focused", true)
        .put("home", readHome())

    /** Handle one JSON RPC message after verifying caller frame & origin. */
    fun handleGated(originUrl: String?, isMainFrame: Boolean, rawMessage: String): JSONObject {
        if (!isOriginAllowed(originUrl, isMainFrame)) {
            return JSONObject()
                .put("ok", false)
                .put("code", "origin_denied")
                .put("error", "Unavailable outside allowed editor origin.")
        }
        val args = runCatching { JSONObject(rawMessage) }.getOrElse {
            return JSONObject().put("ok", false).put("code", "bad_json")
        }
        return handle(args)
    }

    fun handle(args: JSONObject): JSONObject {
        return when (val op = args.optString("op")) {
            "manifest" -> JSONObject()
                .put("protocol", PROTOCOL)
                .put("host_kind", "glasses")
                .put("window_id", "win-glasses")
                .put("label", "Glasses")
                .put("caps", capabilities())

            "window.state" -> windowStateJson()

            "window.get_home" -> JSONObject().put("ok", true).put("home", readHome())

            "window.set_home" -> {
                val payload = args.optJSONObject("home") ?: args
                JSONObject().put("ok", true).put("home", saveHome(payload))
            }

            "cap.invoke" -> {
                val cap = args.optString("cap")
                val reqId = args.optString("req_id")
                if (!hasCapability(cap)) {
                    return JSONObject()
                        .put("ok", false)
                        .put("code", "cap_unavailable")
                        .put("cap", cap)
                        .put("req_id", reqId)
                }
                val params = runCatching { JSONObject(args.optString("args_json", "{}")) }
                    .getOrElse { JSONObject() }
                when (cap) {
                    "window.state" -> windowStateJson()
                        .put("ok", true)
                        .put("cap", cap)
                        .put("req_id", reqId)

                    "window.set_home" -> {
                        val payload = params.optJSONObject("home") ?: params
                        val saved = runCatching { saveHome(payload) }.getOrElse { err ->
                            return JSONObject()
                                .put("ok", false)
                                .put("code", "invalid_home")
                                .put("error", err.message ?: "Invalid WindowHome payload.")
                                .put("cap", cap)
                                .put("req_id", reqId)
                        }
                        JSONObject()
                            .put("ok", true)
                            .put("cap", cap)
                            .put("req_id", reqId)
                            .put("home", saved)
                    }

                    "hud.display" -> {
                        val text = params.optString("text", "").trim()
                        if (text.isEmpty()) {
                            return JSONObject()
                                .put("ok", false)
                                .put("code", "empty_text")
                                .put("error", "hud.display requires non-empty text.")
                                .put("cap", cap)
                                .put("req_id", reqId)
                        }
                        val ttlMs = params.optInt("ttl_ms", 4000).coerceIn(500, 30_000)
                        onHudDisplay(text, ttlMs)
                        JSONObject()
                            .put("ok", true)
                            .put("cap", cap)
                            .put("req_id", reqId)
                            .put("ttl_ms", ttlMs)
                    }

                    "voice.capture" -> {
                        val active = params.optBoolean("active", true)
                        onVoiceCapture(active)
                        JSONObject()
                            .put("ok", true)
                            .put("cap", cap)
                            .put("req_id", reqId)
                            .put("active", active)
                    }

                    "camera.snap" -> {
                        onCameraSnap()
                        JSONObject()
                            .put("ok", true)
                            .put("cap", cap)
                            .put("req_id", reqId)
                    }

                    else -> JSONObject()
                        .put("ok", false)
                        .put("code", "unsupported_capability")
                        .put("cap", cap)
                        .put("req_id", reqId)
                        .put("platform", "glasses-android")
                }
            }

            else -> JSONObject()
                .put("ok", false)
                .put("code", "unknown_op")
                .put("error", "Unknown memexHost op: $op")
        }
    }
}
