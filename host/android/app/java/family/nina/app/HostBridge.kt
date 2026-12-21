package family.nina.app

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.BatteryManager
import android.os.VibrationEffect
import android.os.VibratorManager
import org.json.JSONArray
import org.json.JSONObject

// r[impl host.window.cap-manifest]
// r[impl host.window.home-landing]
// r[impl host.window.origin-gate]
/**
 * Uniform `memex.host.v1` thin-host bridge for Android phones.
 * Always invoked behind `AndroidHost`'s `isMainFrame`, origin allowlist,
 * device-grant, and unlock gates.
 */
class HostBridge(private val host: MainActivity) {
    companion object {
        const val PROTOCOL = "memex.host.v1"
        private const val PREFS_NAME = "nina"
        private const val KEY_HOME = "memex.window.home"

        fun isOriginAllowed(origin: String, isMainFrame: Boolean): Boolean =
            isMainFrame && origin == MainActivity.ORIGIN

        val SUPPORTED_CAP_INVOKE_NAMES: Set<String> = setOf(
            "window.state",
            "window.set_home",
            "clipboard",
            "share.sheet",
            "haptics",
            "battery.standby",
        )

        fun capabilities(): JSONArray {
            val arr = JSONArray()
            arr.put(cap("window.state", "window", "{}", "Read current page, viewport, and focus state.", available = true))
            arr.put(cap("window.set_home", "window", "{\"page\":\"str\",\"x\":\"f64\",\"y\":\"f64\",\"zoom\":\"f64\",\"mode\":\"str\"}", "Persist durable landing frame in SharedPreferences.", available = true))
            arr.put(cap("clipboard", "clipboard", "{\"op\":\"read|write\",\"text\":\"str?\"}", "Read or write Android ClipboardManager.", available = true))
            arr.put(cap("share.sheet", "share", "{\"url\":\"str\"}", "Open Android Intent.ACTION_SEND chooser.", available = true))
            arr.put(cap("haptics", "haptics", "{\"style\":\"str\"}", "Trigger VibrationEffect haptic pulse.", available = true))
            arr.put(cap("notify", "notify", "{\"title\":\"str\",\"body\":\"str\"}", "Post an Android notification (not yet wired in HostBridge).", available = false))
            arr.put(cap("camera", "camera", "{}", "Capture a frame with Android camera (not yet wired in HostBridge).", available = false))
            arr.put(cap("battery.standby", "power", "{}", "Read battery level and standby status.", available = true))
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
        val prefs = host.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
        val raw = prefs.getString(KEY_HOME, null)
        if (!raw.isNullOrBlank()) {
            runCatching { return JSONObject(raw) }
        }
        return JSONObject()
            .put("page", "today")
            .put("x", 0.0)
            .put("y", 0.0)
            .put("zoom", 1.0)
            .put("mode", "read")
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
            .put("mode", raw.optString("mode", "read").ifBlank { "read" })
        raw.optJSONObject("bounds")?.let { next.put("bounds", it) }
        host.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)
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
        .put("host_kind", "android")
        .put("window_id", "win-android")
        .put("label", "Phone")
        .put("visible", true)
        .put("focused", true)
        .put("home", readHome())

    fun handle(args: JSONObject): JSONObject {
        return when (val op = args.optString("op")) {
            "manifest" -> JSONObject()
                .put("protocol", PROTOCOL)
                .put("host_kind", "android")
                .put("window_id", "win-android")
                .put("label", "Phone")
                .put("caps", capabilities())

            "window.state" -> windowStateJson()

            "window.get_home" -> JSONObject()
                .put("ok", true)
                .put("home", readHome())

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
                dispatchCap(cap, args.optString("args_json", "{}"), reqId)
            }

            else -> throw IllegalArgumentException("Unknown memexHost op: $op")
        }
    }

    private fun dispatchCap(cap: String, argsJson: String, reqId: String): JSONObject {
        val params = runCatching { JSONObject(argsJson) }.getOrElse { JSONObject() }
        return when (cap) {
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

            "clipboard" -> {
                val cm = host.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                if (params.optString("op") == "write") {
                    val text = params.optString("text", "")
                    cm?.setPrimaryClip(ClipData.newPlainText("memex", text))
                    JSONObject().put("ok", true).put("cap", cap).put("req_id", reqId)
                } else {
                    val text = cm?.primaryClip?.getItemAt(0)?.coerceToText(host)?.toString() ?: ""
                    JSONObject().put("ok", true).put("cap", cap).put("req_id", reqId).put("text", text)
                }
            }

            "share.sheet" -> {
                val url = params.optString("url")
                if ("https" != Uri.parse(url).scheme) {
                    return JSONObject()
                        .put("ok", false)
                        .put("code", "invalid_url")
                        .put("error", "share.sheet requires an https URL.")
                        .put("cap", cap)
                        .put("req_id", reqId)
                }
                host.runOnUiThread {
                    host.startActivity(
                        Intent.createChooser(
                            Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, url),
                            null,
                        ),
                    )
                }
                JSONObject().put("ok", true).put("cap", cap).put("req_id", reqId)
            }

            "haptics" -> {
                val vm = host.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
                if (vm == null) {
                    return JSONObject()
                        .put("ok", false)
                        .put("code", "haptics_unavailable")
                        .put("cap", cap)
                        .put("req_id", reqId)
                }
                vm.defaultVibrator.vibrate(
                    VibrationEffect.createOneShot(25, VibrationEffect.DEFAULT_AMPLITUDE),
                )
                JSONObject().put("ok", true).put("cap", cap).put("req_id", reqId)
            }

            "battery.standby" -> {
                val bm = host.getSystemService(Context.BATTERY_SERVICE) as? BatteryManager
                val level = bm?.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY) ?: -1
                JSONObject()
                    .put("ok", true)
                    .put("cap", cap)
                    .put("req_id", reqId)
                    .put("battery_pct", level)
            }

            else -> JSONObject()
                .put("ok", false)
                .put("code", "unsupported_capability")
                .put("cap", cap)
                .put("req_id", reqId)
                .put("platform", "android")
        }
    }
}
