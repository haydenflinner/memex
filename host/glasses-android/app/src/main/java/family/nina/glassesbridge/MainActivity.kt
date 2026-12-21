package family.nina.glassesbridge

import android.Manifest.permission.BLUETOOTH_CONNECT
import android.Manifest.permission.RECORD_AUDIO
import android.content.pm.PackageManager
import android.graphics.Color
import android.graphics.Typeface
import android.media.AudioDeviceInfo
import android.media.AudioFormat
import android.media.AudioManager
import android.media.AudioRecord
import android.media.MediaRecorder
import android.os.Bundle
import android.util.Base64
import android.util.Log
import android.webkit.JavascriptInterface
import android.webkit.WebView
import android.webkit.WebViewClient
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.Button
import android.widget.LinearLayout
import android.widget.TextView
import androidx.activity.ComponentActivity
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import com.meta.wearable.dat.camera.Camera
import com.meta.wearable.dat.camera.addCamera
import com.meta.wearable.dat.camera.types.AudioCodec
import com.meta.wearable.dat.camera.types.AudioSampleRate
import com.meta.wearable.dat.camera.types.StreamConfiguration
import com.meta.wearable.dat.camera.types.StreamState
import com.meta.wearable.dat.camera.types.VideoQuality
import com.meta.wearable.dat.core.Wearables
import com.meta.wearable.dat.core.selectors.AutoDeviceSelector
import com.meta.wearable.dat.core.session.DeviceSession
import com.meta.wearable.dat.core.session.DeviceSessionState
import com.meta.wearable.dat.core.types.Permission
import com.meta.wearable.dat.core.types.PermissionStatus
import java.io.ByteArrayOutputStream
import java.io.File
import org.json.JSONArray
import org.json.JSONObject
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch

/** The glasses face inside the Nina Android app.
 *
 *  This is deliberately a host, not a debug console. The activity owns the
 *  session choreography it can own, tells the person what is happening in
 *  human language, and reserves buttons for intentions rather than states. */
class MainActivity : ComponentActivity() {
    companion object {
        private const val TAG = "NinaGlasses"
        private val ANDROID_PERMISSIONS = arrayOf(BLUETOOTH_CONNECT, RECORD_AUDIO)
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)

    private lateinit var titleView: TextView
    private lateinit var statusView: TextView
    private lateinit var detailView: TextView
    private lateinit var connectButton: Button
    private lateinit var lookButton: Button
    private lateinit var voiceButton: Button
    private lateinit var whisperButton: Button
    private lateinit var restButton: Button

    private var wearablesReady = false
    private var deviceCount = 0
    private var session: DeviceSession? = null
    private var sessionStartInFlight = false
    private var lookWanted = false
    private var glanceRequestedAtMs = 0L
    private var glanceCommandReceivedAtMs = 0L
    private var glanceFramePending = false
    private var wearablePermissionInFlight = false
    private var manuallyResting = false

    private var camera: Camera? = null
    private var videoJob: Job? = null
    private var audioJob: Job? = null
    private var streamStateJob: Job? = null
    private var ambientJob: Job? = null
    private var voiceProbeJob: Job? = null
    private var hudClearJob: Job? = null
    private var deviceTelemetryJob: Job? = null

    private var videoFrames = 0
    private var audioFrames = 0
    private var videoBytes = 0L
    private var audioBytes = 0L
    private var relayAudioSeq = 0
    private var ambientSeq = 0

    private var reflexWeb: WebView? = null
    private var reflexReady = false
    private var reflexInFlight = false
    private val reflexSentAtMs = mutableMapOf<Int, Long>()
    private var lastReflexBeepAtMs = 0L

    // r[impl host.window.cap-manifest]
    private val memexHostBridge by lazy {
        HostBridge(
            context = this,
            onHudDisplay = { text, ttlMs ->
                if (text.isNotBlank()) {
                    hudClearJob?.cancel()
                    say(text, "hud.display (${ttlMs}ms)")
                    hudClearJob = scope.launch {
                        delay(ttlMs.coerceIn(500, 30_000).toLong())
                        if (!manuallyResting) {
                            say("I am listening.", "hud cleared")
                        }
                    }
                }
            },
            onVoiceCapture = { active ->
                if (active) startAmbientListening() else stopAmbientListening()
            },
            onCameraSnap = {
                requestGlance(System.currentTimeMillis())
            },
        )
    }

    private fun buildConfigRelayUrl(): String {
        for (className in listOf("family.nina.app.BuildConfig", "family.nina.glassesbridge.BuildConfig")) {
            val value = runCatching {
                Class.forName(className).getField("NINA_RELAY_URL").get(null) as? String
            }.getOrNull()
            if (value != null) return value
        }
        return ""
    }

    private val relay by lazy {
        RelayClient(
            scope,
            buildConfigRelayUrl(),
            ::detail,
            { bytes, rate, channels -> PcmDing.playPcm(bytes, rate, channels) },
            { action, atMs ->
                scope.launch(Dispatchers.Main) {
                    when (action) {
                        "look" -> requestGlance(atMs)
                        "rest" -> restEyes("Nina asked my eyes to rest")
                        else -> detail("unknown relay command: $action")
                    }
                }
            },
        )
    }

    private val androidPermissions =
        registerForActivityResult(RequestMultiplePermissions()) { grants ->
            if (grants.values.all { it }) initializeWearables()
            else say("I need nearby-device and microphone permission before I can listen through the glasses.", "Android permission denied")
        }

    private val wearableCameraPermission =
        registerForActivityResult(Wearables.RequestPermissionContract()) { result ->
            wearablePermissionInFlight = false
            val status = result.getOrDefault(PermissionStatus.Denied)
            detail("wearable camera permission: $status")
            if (status == PermissionStatus.Granted) {
                wearableMicPermission.launch(Permission.MICROPHONE)
            } else {
                lookWanted = false
                say("The glasses did not let me use their camera.", "camera permission: $status")
            }
        }

    private val wearableMicPermission =
        registerForActivityResult(Wearables.RequestPermissionContract()) { result ->
            val status = result.getOrDefault(PermissionStatus.Denied)
            detail("wearable microphone permission: $status")
            if (status == PermissionStatus.Granted) beginGlance()
            else {
                lookWanted = false
                say("The glasses did not let me use their microphone.", "microphone permission: $status")
            }
        }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (privateDrawingActive()) {
            finish()
            return
        }
        buildUi()
        say("Waking up…", "bridge booted")
        if (androidPermissionsGranted()) initializeWearables()
        else androidPermissions.launch(ANDROID_PERMISSIONS)
    }

    override fun onResume() {
        super.onResume()
        if (privateDrawingActive()) {
            finish()
            return
        }
        if (wearablesReady && !manuallyResting) {
            ensureSession()
            startAmbientListening()
        }
    }

    private fun privateDrawingActive() =
        getSharedPreferences("nina", MODE_PRIVATE).getBoolean("guardian.drawing-only", false)

    override fun onPause() {
        stopAmbientListening()
        super.onPause()
    }

    /** The DAT session and every coroutine belong to this screen instance.
     * Leaving them alive strands the SDK session: the next activity instance
     * then hears "a session already exists" but has no handle it can stop or
     * reuse. Background ambient listening needs a real foreground service;
     * until that exists, destruction means rest. */
    override fun onDestroy() {
        manuallyResting = true
        lookWanted = false
        hudClearJob?.cancel()
        hudClearJob = null
        voiceProbeJob?.cancel()
        voiceProbeJob = null
        stopAmbientListening()
        stopAll("glasses screen closing")
        markPresence(connected = false)
        reflexWeb?.destroy()
        reflexWeb = null
        scope.cancel()
        super.onDestroy()
    }

    /** The shell reads these sticky facts to decide whether its contextual
     * Glasses target exists. `present` means the bridge has ever seen a DAT
     * device; `connected` means a device session is currently started. */
    private fun markPresence(present: Boolean? = null, connected: Boolean? = null) {
        val edit = getSharedPreferences("nina", MODE_PRIVATE).edit()
        if (present != null) edit.putBoolean("glasses.present", present)
        if (connected != null) edit.putBoolean("glasses.connected", connected)
        edit.apply()
    }

    private fun buildUi() {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.rgb(9, 13, 18))
            setPadding(36, 42, 36, 30)
        }
        titleView = TextView(this).apply {
            text = "Nina"
            textSize = 30f
            typeface = Typeface.DEFAULT_BOLD
            setTextColor(Color.WHITE)
        }
        root.addView(titleView, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))

        statusView = TextView(this).apply {
            text = "Waking up…"
            textSize = 22f
            setTextColor(Color.rgb(235, 241, 235))
            setPadding(0, 34, 0, 14)
        }
        root.addView(statusView, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))

        detailView = TextView(this).apply {
            text = "I will take care of the connection."
            textSize = 15f
            setTextColor(Color.rgb(156, 178, 165))
            setPadding(0, 0, 0, 30)
        }
        root.addView(detailView, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))

        fun button(label: String): Button = Button(this).apply {
            text = label
            textSize = 17f
        }
        connectButton = button("Connect my glasses")
        lookButton = button("Look with me")
        voiceButton = button("Test my voice")
        whisperButton = button("Test the whisper")
        restButton = button("Rest everything")
        for (b in listOf(connectButton, lookButton, voiceButton, whisperButton, restButton)) {
            root.addView(b, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        }

        connectButton.setOnClickListener {
            if (!wearablesReady) return@setOnClickListener say("I am still waking up.", "DAT not ready")
            say("Meta AI needs one confirmation from you.", "opening registration")
            Wearables.startRegistration(this)
        }
        lookButton.setOnClickListener {
            if (camera != null || lookWanted) restEyes("eyes resting")
            else requestGlance(System.currentTimeMillis())
        }
        voiceButton.setOnClickListener { recordVoiceProbe() }
        whisperButton.setOnClickListener {
            detail("playing PCM whisper test")
            PcmDing.play()
        }
        restButton.setOnClickListener {
            manuallyResting = true
            lookWanted = false
            stopAmbientListening()
            stopAll("person asked for rest")
            say("I am resting. Open me again when you want company.", "resting")
        }

        val note = TextView(this).apply {
            text = "I listen over ordinary Bluetooth when resting. When you ask me to look, the glasses camera wakes for a deliberate glance."
            textSize = 14f
            setTextColor(Color.rgb(111, 137, 124))
            gravity = Gravity.CENTER_HORIZONTAL
            setPadding(0, 28, 0, 0)
        }
        root.addView(note, LinearLayout.LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        setContentView(root)
    }

    private fun androidPermissionsGranted(): Boolean =
        ANDROID_PERMISSIONS.all { checkSelfPermission(it) == PackageManager.PERMISSION_GRANTED }

    private fun initializeWearables() {
        if (wearablesReady) return
        Wearables.initialize(this)
        wearablesReady = true
        relay.start()
        setupReflexDetector()
        startDeviceTelemetry()
        detail("DAT SDK initialized")
        scope.launch {
            Wearables.registrationState.collect { state ->
                detail("registration state: $state")
                if (state.toString() == "REGISTERED") {
                    connectButton.visibility = View.GONE
                    if (!manuallyResting) ensureSession()
                } else {
                    connectButton.visibility = View.VISIBLE
                    say("I need one Meta AI confirmation before I can reach your glasses.", "registration: $state")
                }
            }
        }
        scope.launch {
            Wearables.devices.collect { devices ->
                deviceCount = devices.size
                if (devices.isNotEmpty()) markPresence(present = true)
                detail("devices: ${devices.size} ${devices.joinToString { it.toString() }}")
                if (devices.isEmpty()) say("I do not see your glasses yet. Put them on or wake them.", "no DAT devices")
                else if (!manuallyResting) ensureSession()
            }
        }
        startAmbientListening()
    }


    private fun setupReflexDetector() {
        if (reflexWeb != null) return
        val web = WebView(this)
        reflexWeb = web
        web.settings.javaScriptEnabled = true
        web.addJavascriptInterface(ReflexBridge(), "AndroidReflex")
        web.webViewClient = object : WebViewClient() {
            override fun onPageFinished(view: WebView, url: String) {
                view.evaluateJavascript("window.__ninaArucoLoaded === true") { result ->
                    reflexReady = result == "true"
                    detail("on-device fiducial detector " + if (reflexReady) "ready" else "failed to load")
                }
            }
        }
        web.loadDataWithBaseURL(
            "file:///android_asset/",
            "<html><head><script src='reflex/aruco.js'></script></head><body></body></html>",
            "text/html",
            "utf-8",
            null,
        )
    }

    private fun startDeviceTelemetry() {
        if (deviceTelemetryJob != null) return
        deviceTelemetryJob = scope.launch(Dispatchers.Default) {
            val lastLines = mutableMapOf<String, String>()
            while (isActive) {
                for ((identifier, state) in Wearables.devicesMetadata) {
                    val device = runCatching { state.value }.getOrNull() ?: continue
                    val key = identifier.toString()
                    val line = "glasses ${device.name}: battery=${device.batteryLevel}% charging=${device.chargingState} thermal=${device.thermalLevel} don=${device.donState} hinge=${device.hingeState} link=${device.linkState} firmware=${device.firmwareInfo}"
                    if (lastLines[key] != line) {
                        lastLines[key] = line
                        detail(line)
                    }
                    relay.telemetry("glasses-device", JSONObject()
                        .put("identifier", key)
                        .put("name", device.name)
                        .put("batteryLevel", device.batteryLevel)
                        .put("chargingState", device.chargingState.toString())
                        .put("thermalLevel", device.thermalLevel.toString())
                        .put("donState", device.donState.toString())
                        .put("hingeState", device.hingeState.toString())
                        .put("linkState", device.linkState.toString())
                        .put("deviceType", device.deviceType.toString())
                        .put("firmwareInfo", device.firmwareInfo))
                }
                delay(5000)
            }
        }
    }

    private fun audioDeviceTypeName(type: Int): String = when (type) {
        AudioDeviceInfo.TYPE_BLUETOOTH_SCO -> "bluetooth-sco"
        AudioDeviceInfo.TYPE_BLUETOOTH_A2DP -> "bluetooth-a2dp"
        AudioDeviceInfo.TYPE_BUILTIN_MIC -> "builtin-mic"
        AudioDeviceInfo.TYPE_BUILTIN_SPEAKER -> "builtin-speaker"
        AudioDeviceInfo.TYPE_WIRED_HEADSET -> "wired-headset"
        AudioDeviceInfo.TYPE_WIRED_HEADPHONES -> "wired-headphones"
        AudioDeviceInfo.TYPE_USB_DEVICE -> "usb-device"
        AudioDeviceInfo.TYPE_USB_HEADSET -> "usb-headset"
        else -> "type-$type"
    }

    private fun audioRouteTelemetry(phase: String, input: AudioDeviceInfo?): JSONObject {
        val am = getSystemService(AudioManager::class.java)
        val outputs = am?.getDevices(AudioManager.GET_DEVICES_OUTPUTS) ?: emptyArray()
        val btOutputs = outputs
            .filter { it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO || it.type == AudioDeviceInfo.TYPE_BLUETOOTH_A2DP }
            .joinToString { "${it.productName}:${audioDeviceTypeName(it.type)}" }
        val inputs = am?.getDevices(AudioManager.GET_DEVICES_INPUTS) ?: emptyArray()
        val btInputs = inputs
            .filter { it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO }
            .joinToString { "${it.productName}:${audioDeviceTypeName(it.type)}" }
        return JSONObject()
            .put("phase", phase)
            .put("selectedInput", input?.productName?.toString() ?: "Android default")
            .put("selectedInputType", input?.let { audioDeviceTypeName(it.type) } ?: "default")
            .put("bluetoothInputs", btInputs.ifBlank { "none" })
            .put("bluetoothOutputs", btOutputs.ifBlank { "none" })
            .put("communicationDevice", am?.communicationDevice?.productName?.toString() ?: "none")
            .put("scoOn", am?.isBluetoothScoOn == true)
            .put("audioMode", am?.mode ?: -1)
    }

    private fun submitReflexFrame(seq: Int, width: Int, height: Int, bytes: ByteArray) {
        val web = reflexWeb ?: return
        val pixels = width * height
        if (!reflexReady || reflexInFlight || bytes.size < pixels) return
        reflexInFlight = true
        val sentAt = System.currentTimeMillis()
        reflexSentAtMs[seq] = sentAt
        val y = Base64.encodeToString(bytes, 0, pixels, Base64.NO_WRAP)
        scope.launch(Dispatchers.Main) {
            web.evaluateJavascript("window.ninaDetectYuv('$y',$width,$height,$seq)") {
                if (reflexSentAtMs[seq] == null) reflexInFlight = false
            }
        }
    }

    // r[impl host.window.origin-gate]
    /** Dispatch one `memex.host.v1` request from an explicitly verified origin. */
    fun handleMemexHostRequest(originUrl: String?, isMainFrame: Boolean, rawMessage: String): JSONObject =
        memexHostBridge.handleGated(originUrl, isMainFrame, rawMessage)

    inner class ReflexBridge {
        @JavascriptInterface
        fun onMarkers(seq: Int, json: String, detectMs: Double) {
            val sentAt = reflexSentAtMs.remove(seq)
            reflexInFlight = false
            val markers = JSONArray(json)
            val latency = if (sentAt != null) System.currentTimeMillis() - sentAt else -1L
            if (markers.length() > 0) {
                val now = System.currentTimeMillis()
                detail("on-device fiducial: $json detect=${detectMs}ms receive-to-detect=${latency}ms")
                if (latency >= 0) relay.metric("reflex.receive-to-detect", latency, "ms")
                if (now - lastReflexBeepAtMs > 3000) {
                    lastReflexBeepAtMs = now
                    scope.launch(Dispatchers.Main) {
                        val beepInvokeStartedAtMs = System.currentTimeMillis()
                        PcmDing.play()
                        val beepStartedAtMs = System.currentTimeMillis()
                        relay.metric("reflex.beep-invoke", beepStartedAtMs - beepInvokeStartedAtMs, "ms")
                        if (sentAt != null) relay.metric("reflex.receive-to-beep-start", beepStartedAtMs - sentAt, "ms")
                        delay(650)
                        PcmDing.play()
                    }
                }
            }
        }

        @JavascriptInterface
        fun onError(seq: Int, error: String) {
            reflexSentAtMs.remove(seq)
            reflexInFlight = false
            detail("on-device fiducial detector error: $error")
        }

        @JavascriptInterface
        fun postHostMessage(rawMessage: String): String {
            var currentUrl: String? = null
            val latch = java.util.concurrent.CountDownLatch(1)
            runOnUiThread {
                currentUrl = reflexWeb?.url
                latch.countDown()
            }
            runCatching { latch.await(500, java.util.concurrent.TimeUnit.MILLISECONDS) }
            return handleMemexHostRequest(currentUrl, isMainFrame = true, rawMessage = rawMessage).toString()
        }
    }

    private fun ensureSession() {
        if (!wearablesReady || manuallyResting || deviceCount == 0) return
        if (session != null || sessionStartInFlight) return
        sessionStartInFlight = true
        relay.session("available")
        detail("creating DAT session")
        Wearables.createSession(AutoDeviceSelector())
            .onSuccess { created ->
                sessionStartInFlight = false
                session = created
                observeSession(created)
                detail("session created; start sent")
                created.start()
            }
            .onFailure { error, cause ->
                sessionStartInFlight = false
                say("I could not open the glasses yet. I will try again when they wake.", error.description + (cause?.let { " / $it" } ?: ""))
            }
    }

    private fun observeSession(s: DeviceSession) {
        scope.launch {
            s.state.collect { state ->
                detail("session state: $state")
                when (state) {
                    DeviceSessionState.STARTED -> {
                        markPresence(present = true, connected = true)
                        relay.session("started")
                        if (!lookWanted) say("I am listening.", "glasses connected")
                        continueGlanceIfReady()
                    }
                    DeviceSessionState.STOPPED -> {
                        markPresence(connected = false)
                        relay.session("stopped", reason = "Meta session stopped")
                        clearStream()
                        session = null
                        if (!manuallyResting) {
                            scope.launch {
                                delay(1000)
                                ensureSession()
                                continueGlanceIfReady()
                            }
                        }
                    }
                    else -> Unit
                }
            }
        }
        scope.launch {
            s.errors.collect { error ->
                val text = error.description
                detail("session error: $text")
                if (text.contains("update", ignoreCase = true)) {
                    say("Your glasses need a small Meta-side update before I can look.", text)
                    Wearables.openDATGlassesAppUpdate(this@MainActivity)
                }
            }
        }
    }


    private fun requestGlance(requestedAtMs: Long) {
        manuallyResting = false
        lookWanted = true
        glanceCommandReceivedAtMs = System.currentTimeMillis()
        glanceRequestedAtMs = if (requestedAtMs > 0) requestedAtMs else glanceCommandReceivedAtMs
        glanceFramePending = true
        say("I am getting my eyes ready…", "glance requested")
        ensureSession()
        continueGlanceIfReady()
    }

    private fun restEyes(why: String) {
        lookWanted = false
        glanceFramePending = false
        camera?.stop()
        clearStream()
        lookButton.text = "Look with me"
        say("I am listening.", why)
        startAmbientListening()
    }

    private fun continueGlanceIfReady() {
        if (!lookWanted || camera != null || wearablePermissionInFlight) return
        val s = session ?: return
        if (s.state.value != DeviceSessionState.STARTED) return
        stopAmbientListening()
        detail("requesting wearable camera permission")
        wearablePermissionInFlight = true
        wearableCameraPermission.launch(Permission.CAMERA)
    }

    private fun beginGlance() {
        val s = session ?: return
        detail("attaching LOW/7fps uncompressed YUV + PCM 16 kHz mono")
        s.addCamera(
            StreamConfiguration(
                audioCodec = AudioCodec.PCM(AudioSampleRate.RATE_16000, 1),
                videoQuality = VideoQuality.LOW,
                frameRate = 7,
                compressVideo = false,
            ),
        ).onSuccess { added ->
            camera = added
            observeStream(added)
            added.stream.start().onFailure { error, cause ->
                say("I could not start the camera stream.", error.description + (cause?.let { " / $it" } ?: ""))
            }
        }.onFailure { error, cause ->
            say("I could not attach the glasses camera.", error.description + (cause?.let { " / $it" } ?: ""))
        }
    }

    private fun observeStream(cam: Camera) {
        val stream = cam.stream
        videoJob?.cancel()
        audioJob?.cancel()
        streamStateJob?.cancel()
        videoJob = scope.launch(Dispatchers.Default) {
            stream.videoStream.collect { frame ->
                val buf = frame.buffer.duplicate()
                val n = buf.remaining()
                val bytes = ByteArray(n)
                buf.get(bytes)
                videoFrames++
                videoBytes += n
                relay.video("meta-glasses", videoFrames, frame.presentationTimeUs, frame.width, frame.height, frame.isCodecConfig, bytes, if (frame.isCompressed) "hevc" else "yuv420", frame.isCompressed)
                if (!frame.isCompressed) submitReflexFrame(videoFrames, frame.width, frame.height, bytes)
                if (!frame.isCodecConfig && glanceFramePending) {
                    glanceFramePending = false
                    val nowMs = System.currentTimeMillis()
                    val latency = nowMs - glanceRequestedAtMs
                    val phoneLatency = nowMs - glanceCommandReceivedAtMs
                    detail("glance request-to-first-frame: ${latency}ms (phone receive ${phoneLatency}ms)")
                    relay.metric("glance.request-to-first-frame", latency, "ms")
                    relay.metric("glance.phone-receive-to-first-frame", phoneLatency, "ms")
                }
                if (!frame.isCodecConfig && videoFrames == 1) {
                    runCatching { File(cacheDir, "first-frame.hevc").writeBytes(bytes) }
                }
                if (videoFrames % 10 == 1) Log.i(TAG, "video frame #$videoFrames ${frame.width}x${frame.height} bytes=$n config=${frame.isCodecConfig}")
            }
        }
        audioJob = scope.launch(Dispatchers.Default) {
            var pendingAtUs = 0L
            val pending = ByteArrayOutputStream()
            stream.audioStream.collect { frame ->
                val buf = frame.buffer.duplicate()
                val n = buf.remaining()
                val bytes = ByteArray(n)
                buf.get(bytes)
                if (pending.size() == 0) pendingAtUs = frame.presentationTimeUs
                pending.write(bytes)
                audioFrames++
                audioBytes += n
                if (pending.size() >= 3200) {
                    relayAudioSeq++
                    relay.audio("meta-glasses", relayAudioSeq, pendingAtUs, 16000, pending.toByteArray())
                    pending.reset()
                }
            }
        }
        streamStateJob = scope.launch {
            stream.state.collect { state ->
                detail("stream state: $state")
                if (state == StreamState.STREAMING) {
                    lookButton.text = "Rest your eyes"
                    say("I am looking with you now.", "camera streaming")
                }
                if (state == StreamState.STOPPED || state == StreamState.CLOSED) {
                    clearStream()
                    lookButton.text = "Look with me"
                    if (!manuallyResting) startAmbientListening()
                }
            }
        }
        scope.launch {
            stream.errorStream.collect { error -> detail("stream error: ${error.description} (${error})") }
        }
    }

    private fun startAmbientListening() {
        if (ambientJob != null || camera != null || manuallyResting) return
        if (checkSelfPermission(RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) return
        ambientJob = scope.launch(Dispatchers.IO) {
            val rate = 16000
            val min = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            val rec = AudioRecord(MediaRecorder.AudioSource.VOICE_COMMUNICATION, rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT, maxOf(min, 4096))
            val am = getSystemService(AudioManager::class.java)
            try {
                relay.telemetry("audio-route", audioRouteTelemetry("before-sco", null))
                am?.startBluetoothSco()
                am?.isBluetoothScoOn = true
                val input = am?.getDevices(AudioManager.GET_DEVICES_INPUTS)?.firstOrNull { it.type == AudioDeviceInfo.TYPE_BLUETOOTH_SCO }
                if (input != null) rec.preferredDevice = input
                detail("ambient Bluetooth input: ${input?.productName ?: "Android default"}")
                relay.telemetry("audio-route", audioRouteTelemetry("after-sco", input))
                rec.startRecording()
                val buf = ByteArray(3200)
                while (isActive) {
                    val n = rec.read(buf, 0, buf.size)
                    if (n > 0) {
                        ambientSeq++
                        relay.audio("bluetooth-hfp", ambientSeq, System.nanoTime() / 1000, rate, buf.copyOf(n))
                    }
                }
            } catch (e: Exception) {
                detail("ambient listening failed: ${e.message}")
            } finally {
                runCatching { rec.stop() }
                rec.release()
                am?.isBluetoothScoOn = false
                am?.stopBluetoothSco()
            }
        }
    }

    private fun stopAmbientListening() {
        ambientJob?.cancel()
        ambientJob = null
    }

    private fun writeWav16Mono(dest: File, sampleRate: Int, pcm: ByteArray) {
        val totalDataLen = pcm.size + 36
        val byteRate = sampleRate * 2
        val header = ByteArray(44)
        fun putLe32(off: Int, v: Int) {
            header[off] = (v and 0xff).toByte()
            header[off + 1] = ((v ushr 8) and 0xff).toByte()
            header[off + 2] = ((v ushr 16) and 0xff).toByte()
            header[off + 3] = ((v ushr 24) and 0xff).toByte()
        }
        fun putLe16(off: Int, v: Int) {
            header[off] = (v and 0xff).toByte()
            header[off + 1] = ((v ushr 8) and 0xff).toByte()
        }
        "RIFF".toByteArray().copyInto(header, 0)
        putLe32(4, totalDataLen)
        "WAVE".toByteArray().copyInto(header, 8)
        "fmt ".toByteArray().copyInto(header, 12)
        putLe32(16, 16)
        putLe16(20, 1)
        putLe16(22, 1)
        putLe32(24, sampleRate)
        putLe32(28, byteRate)
        putLe16(32, 2)
        putLe16(34, 16)
        "data".toByteArray().copyInto(header, 36)
        putLe32(40, pcm.size)
        dest.outputStream().use { out ->
            out.write(header)
            out.write(pcm)
        }
    }

    private fun recordVoiceProbe() {
        if (voiceProbeJob != null) return detail("voice probe already running")
        if (checkSelfPermission(RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            say(
                "Microphone permission is required before recording a voice test.",
                "voice probe denied: RECORD_AUDIO not granted",
            )
            return
        }
        val wasListening = ambientJob != null
        stopAmbientListening()
        say("Recording a 5-second voice test…", "voice probe started")
        voiceProbeJob = scope.launch(Dispatchers.IO) {
            val rate = 16000
            val targetBytes = rate * 2 * 5
            val minBuf = AudioRecord.getMinBufferSize(
                rate,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
            )
            if (minBuf <= 0) {
                say("Could not initialize microphone for voice test.", "AudioRecord minBuf=$minBuf")
                voiceProbeJob = null
                return@launch
            }
            val rec = AudioRecord(
                MediaRecorder.AudioSource.VOICE_COMMUNICATION,
                rate,
                AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT,
                maxOf(minBuf, 4096),
            )
            if (rec.state != AudioRecord.STATE_INITIALIZED) {
                rec.release()
                say("Microphone hardware is unavailable right now.", "AudioRecord uninitialized")
                voiceProbeJob = null
                return@launch
            }
            val captured = ByteArrayOutputStream(targetBytes)
            val chunk = ByteArray(3200)
            try {
                rec.startRecording()
                while (isActive && captured.size() < targetBytes) {
                    val n = rec.read(chunk, 0, chunk.size)
                    if (n < 0) {
                        throw IllegalStateException("AudioRecord.read returned $n")
                    }
                    if (n > 0) {
                        captured.write(chunk, 0, n)
                    }
                }
                val pcm = captured.toByteArray()
                val outFile = File(cacheDir, "voice-probe-${System.currentTimeMillis()}.wav")
                writeWav16Mono(outFile, rate, pcm)
                val secs = pcm.size.toDouble() / (rate * 2.0)
                say(
                    "Voice test saved (${String.format("%.1f", secs)}s, ${pcm.size} bytes).",
                    "saved ${outFile.name}",
                )
            } catch (e: Exception) {
                say(
                    "Voice test failed: ${e.message ?: "microphone error"}",
                    "voice probe error: ${e.message}",
                )
            } finally {
                runCatching { rec.stop() }
                rec.release()
                voiceProbeJob = null
                if (wasListening && !manuallyResting) {
                    startAmbientListening()
                }
            }
        }
    }

    private fun clearStream() {
        videoJob?.cancel()
        audioJob?.cancel()
        streamStateJob?.cancel()
        videoJob = null
        audioJob = null
        streamStateJob = null
        camera = null
    }

    private fun stopAll(why: String) {
        detail("stopping: $why")
        camera?.stop()
        clearStream()
        session?.stop()
        session = null
    }

    private fun say(status: String, detailText: String) {
        runOnUiThread {
            statusView.text = status
            detailView.text = detailText
        }
        detail("$status — $detailText")
    }

    private fun detail(line: String) {
        Log.i(TAG, line)
        runOnUiThread {
            if (::detailView.isInitialized && detailView.text.length < 240) detailView.text = line
        }
    }

}
