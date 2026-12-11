package family.nina.glassesbridge

import android.util.Base64
import android.util.Log
import java.io.OutputStreamWriter
import java.net.HttpURLConnection
import java.net.URL
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.launch
import org.json.JSONObject

/** Crude local relay client. The phone POSTs Nina contract-shaped JSON;
 * the browser ingests it and the Nina mesh carries it from there. */
class RelayClient(
    private val scope: CoroutineScope,
    private val endpoint: String,
    private val log: (String) -> Unit,
    private val playAudioOut: (ByteArray, Int, Int) -> Unit,
    private val runCommand: (String, Long) -> Unit = { _, _ -> },
) {
    private val queue = Channel<String>(capacity = 256)
    private var started = false
    private var repliesSince = 0L
    private var replyCursorInitialized = false
    @Volatile var posted = 0
        private set
    @Volatile var failed = 0
        private set

    fun start() {
        if (started || endpoint.isBlank()) return
        started = true
        scope.launch(Dispatchers.IO) {
            for (body in queue) post(body)
        }
        scope.launch(Dispatchers.IO) {
            while (true) {
                pollReplies()
                kotlinx.coroutines.delay(500)
            }
        }
        log("relay posts to $endpoint")
    }

    fun video(
        deviceId: String,
        seq: Int,
        atUs: Long,
        width: Int,
        height: Int,
        codecConfig: Boolean,
        bytes: ByteArray,
        codec: String = "hevc",
        compressed: Boolean = codec == "hevc",
    ) {
        val obj = JSONObject()
            .put("type", "video")
            .put("frame", JSONObject()
                .put("deviceId", deviceId)
                .put("seq", seq)
                .put("atUs", atUs)
                .put("width", width)
                .put("height", height)
                .put("codec", codec)
                .put("compressed", compressed)
                .put("codecConfig", codecConfig)
                .put("bytes", Base64.encodeToString(bytes, Base64.NO_WRAP)))
        offer(obj.toString())
    }

    fun audio(deviceId: String, seq: Int, atUs: Long, sampleRate: Int, bytes: ByteArray) {
        val obj = JSONObject()
            .put("type", "audio")
            .put("frame", JSONObject()
                .put("deviceId", deviceId)
                .put("seq", seq)
                .put("atUs", atUs)
                .put("codec", "pcm-s16le")
                .put("sampleRate", sampleRate)
                .put("channels", 1)
                .put("bytes", Base64.encodeToString(bytes, Base64.NO_WRAP)))
        offer(obj.toString())
    }

    fun session(type: String, deviceId: String = "meta-glasses", reason: String? = null) {
        val event = JSONObject()
            .put("type", type)
            .put("deviceId", deviceId)
            .put("atMs", System.currentTimeMillis())
        if (reason != null) event.put("reason", reason)
        if (type == "available") {
            event.remove("deviceId")
            event.put("device", JSONObject()
                .put("id", deviceId)
                .put("model", "Meta glasses")
                .put("name", "Meta glasses")
                .put("adapter", "meta"))
        }
        offer(JSONObject().put("type", "session").put("event", event).toString())
    }

    fun metric(name: String, value: Long, unit: String) {
        val obj = JSONObject()
            .put("type", "metric")
            .put("metric", JSONObject()
                .put("name", name)
                .put("value", value)
                .put("unit", unit)
                .put("atMs", System.currentTimeMillis()))
        offer(obj.toString())
    }

    fun telemetry(name: String, fields: JSONObject) {
        val obj = JSONObject()
            .put("type", "telemetry")
            .put("telemetry", JSONObject()
                .put("name", name)
                .put("atMs", System.currentTimeMillis())
                .put("fields", fields))
        offer(obj.toString())
    }

    private fun offer(body: String) {
        if (endpoint.isBlank()) return
        if (!started) start()
        if (!queue.trySend(body).isSuccess) failed++
    }

    private fun post(body: String) {
        try {
            val conn = URL(endpoint).openConnection() as HttpURLConnection
            conn.connectTimeout = 1200
            conn.readTimeout = 1200
            conn.doOutput = true
            conn.requestMethod = "POST"
            conn.setRequestProperty("content-type", "application/json")
            OutputStreamWriter(conn.outputStream).use { it.write(body) }
            val code = conn.responseCode
            conn.disconnect()
            if (code in 200..299) posted++ else failed++
        } catch (e: Exception) {
            failed++
            if (failed == 1 || failed % 100 == 0) {
                Log.w(TAG, "relay post failed: $e")
                log("relay post failed (${failed}x): ${e.message ?: e}")
            }
        }
    }


    private fun repliesEndpoint(): String =
        if (endpoint.endsWith("/ingest")) endpoint.removeSuffix("/ingest") + "/replies" else "$endpoint/replies"

    private fun pollReplies() {
        try {
            val sep = if (repliesEndpoint().contains('?')) '&' else '?'
            val conn = URL("${repliesEndpoint()}$sep since=$repliesSince".replace(" ", "")).openConnection() as HttpURLConnection
            conn.connectTimeout = 1000
            conn.readTimeout = 1000
            conn.requestMethod = "GET"
            val code = conn.responseCode
            if (code !in 200..299) {
                conn.disconnect()
                return
            }
            val text = String(conn.inputStream.readBytes())
            conn.disconnect()
            val obj = JSONObject(text)
            if (!replyCursorInitialized) {
                repliesSince = obj.optLong("now", 0)
                replyCursorInitialized = true
                return
            }
            val commands = obj.optJSONArray("commands")
            if (commands != null) {
                for (i in 0 until commands.length()) {
                    val cmd = commands.getJSONObject(i)
                    repliesSince = maxOf(repliesSince, cmd.optLong("id", repliesSince))
                    val action = cmd.optString("action")
                    if (action.isNotBlank()) {
                        log("relay command $action #${cmd.optLong("id")}")
                        runCommand(action, cmd.optLong("atMs", 0))
                    }
                }
            }
            val messages = obj.optJSONArray("messages") ?: return
            for (i in 0 until messages.length()) {
                val msg = messages.getJSONObject(i)
                repliesSince = maxOf(repliesSince, msg.optLong("id", repliesSince))
                if (msg.optString("codec") != "pcm-s16le") continue
                val bytes = Base64.decode(msg.optString("bytes"), Base64.DEFAULT)
                if (bytes.isEmpty()) continue
                val rate = msg.optInt("sampleRate", 16000)
                val channels = msg.optInt("channels", 1)
                log("playing PCM reply #${msg.optLong("id")} (${bytes.size} bytes)")
                playAudioOut(bytes, rate, channels)
            }
        } catch (_: Exception) {
            // The relay is best-effort LAN plumbing; the DAT session is not.
        }
    }

    companion object { private const val TAG = "NinaGlassesRelay" }
}
