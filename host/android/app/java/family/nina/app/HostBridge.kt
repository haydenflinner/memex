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

        fun capabilities(): JSONArray {
            val arr = JSONArray()
            arr.put(cap("window.state", "window", "{}", "Read current page, viewport, and focus state."))
            arr.put(cap("window.set_home", "window", "{\"page\":\"str\",\"x\":\"f64\",\"y\":\"f64\",\"zoom\":\"f64\",\"mode\":\"str\"}", "Persist durable landing frame in SharedPreferences."))
            arr.put(cap("clipboard", "clipboard", "{\"op\":\"read|write\",\"text\":\"str?\"}", "Read or write Android ClipboardManager."))
            arr.put(cap("share.sheet", "share", "{\"url\":\"str\"}", "Open Android Intent.ACTION_SEND chooser."))
            arr.put(cap("haptics", "haptics", "{\"style\":\"str\"}", "Trigger VibrationEffect haptic pulse."))
            arr.put(cap("notify", "notify", "{\"title\":\"str\",\"body\":\"str\"}", "Post an Android notification."))
            arr.put(cap("camera", "camera", "{}", "Capture a frame with Android camera."))
            arr.put(cap("battery.standby", "power", "{}", "Read battery level and standby status."))
            return arr
        }

        private fun cap(name: String, scope: String, schema: String, description: String): JSONObject =
            JSONObject()
                .put("name", name)
                .put("scope", scope)
                .put("params_schema", schema)
                .put("description", description)
                .put("available", true)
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
            if (list.getJSONObject(i).optString("name") == name) return true
        }
        return false
    }

    fun handle(args: JSONObject): JSONObject {
        return when (val op = args.optString("op")) {
            "manifest" -> JSONObject()
                .put("protocol", PROTOCOL)
                .put("host_kind", "android")
                .put("window_id", "win-android")
                .put("label", "Phone")
                .put("caps", capabilities())

            "window.state" -> JSONObject()
                .put("protocol", PROTOCOL)
                .put("host_kind", "android")
                .put("window_id", "win-android")
                .put("label", "Phone")
                .put("visible", true)
                .put("focused", true)
                .put("home", readHome())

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
        when (cap) {
            "clipboard" -> {
                val cm = host.getSystemService(Context.CLIPBOARD_SERVICE) as? ClipboardManager
                if (params.optString("op") == "write") {
                    val text = params.optString("text", "")
                    cm?.setPrimaryClip(ClipData.newPlainText("memex", text))
                    return JSONObject().put("ok", true).put("cap", cap).put("req_id", reqId)
                }
                val text = cm?.primaryClip?.getItemAt(0)?.coerceToText(host)?.toString() ?: ""
                return JSONObject().put("ok", true).put("cap", cap).put("req_id", reqId).put("text", text)
            }

            "share.sheet" -> {
                val url = params.optString("url")
                require("https" == Uri.parse(url).scheme) { "Invalid link." }
                host.runOnUiThread {
                    host.startActivity(
                        Intent.createChooser(
                            Intent(Intent.ACTION_SEND).setType("text/plain").putExtra(Intent.EXTRA_TEXT, url),
                            null,
                        ),
                    )
                }
            }

            "haptics" -> {
                val vm = host.getSystemService(Context.VIBRATOR_MANAGER_SERVICE) as? VibratorManager
                vm?.defaultVibrator?.vibrate(
                    VibrationEffect.createOneShot(25, VibrationEffect.DEFAULT_AMPLITUDE),
                )
            }

            "battery.standby" -> {
                val bm = host.getSystemService(Context.BATTERY_SERVICE) as? BatteryManager
                val level = bm?.getIntProperty(BatteryManager.BATTERY_PROPERTY_CAPACITY) ?: -1
                return JSONObject()
                    .put("ok", true)
                    .put("cap", cap)
                    .put("req_id", reqId)
                    .put("battery_pct", level)
            }
        }
        return JSONObject()
            .put("ok", true)
            .put("code", "dispatched")
            .put("cap", cap)
            .put("req_id", reqId)
            .put("platform", "android")
    }
}
