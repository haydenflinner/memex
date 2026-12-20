package tech.vannevar.fullapp

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer
import kotlin.math.max
import kotlin.math.min

/**
 * Pure JVM-testable state transitions and formatting helpers for the native
 * voice-first composer. No Android framework dependency in this object.
 */
object VoiceStateMachine {
    const val WAVEFORM_BARS = 12

    fun formatElapsedMmSs(elapsedMs: Long): String {
        val totalSeconds = max(0L, elapsedMs / 1000L)
        val minutes = totalSeconds / 60L
        val seconds = totalSeconds % 60L
        val secStr = if (seconds < 10L) "0$seconds" else seconds.toString()
        return "$minutes:$secStr"
    }

    /** Map SpeechRecognizer RMS dB (typically -2..10 dB) into [0.15, 1.0]. */
    fun normalizeRmsDb(rmsDb: Float): Float {
        if (!rmsDb.isFinite()) return 0.15f
        val clamped = max(-2f, min(10f, rmsDb))
        val normalized = (clamped + 2f) / 12f
        return 0.15f + normalized * 0.85f
    }

    fun pushAmplitudeSample(current: List<Float>, sample: Float): List<Float> {
        val bounded = sample.coerceIn(0.15f, 1.0f)
        val base = if (current.size == WAVEFORM_BARS) current else List(WAVEFORM_BARS) { 0.18f }
        return base.drop(1) + bounded
    }

    fun combinedTranscript(settled: String, interim: String): String {
        val a = settled.trim()
        val b = interim.trim()
        return when {
            a.isEmpty() -> b
            b.isEmpty() -> a
            else -> "$a $b"
        }
    }

    fun begin(previousDraft: String): VoiceComposerState = VoiceComposerState(
        mode = VoiceMode.RECORDING,
        settledText = previousDraft.trim(),
        interimText = "",
        elapsedMs = 0L,
        amplitudeLevels = List(WAVEFORM_BARS) { 0.18f },
        statusNote = "",
    )

    fun tick(state: VoiceComposerState, elapsedMs: Long): VoiceComposerState {
        if (state.mode != VoiceMode.RECORDING) return state
        return state.copy(elapsedMs = max(0L, elapsedMs))
    }

    fun withAmplitude(state: VoiceComposerState, rmsDb: Float): VoiceComposerState {
        if (state.mode != VoiceMode.RECORDING) return state
        return state.copy(
            amplitudeLevels = pushAmplitudeSample(state.amplitudeLevels, normalizeRmsDb(rmsDb)),
        )
    }

    fun withPartial(state: VoiceComposerState, partial: String): VoiceComposerState {
        if (state.mode != VoiceMode.RECORDING) return state
        return state.copy(interimText = partial.trim())
    }

    fun withFinal(state: VoiceComposerState, segment: String): VoiceComposerState {
        if (state.mode != VoiceMode.RECORDING) return state
        val nextSettled = combinedTranscript(state.settledText, segment)
        return state.copy(settledText = nextSettled, interimText = "")
    }

    fun stop(state: VoiceComposerState): Pair<VoiceComposerState, String> {
        val merged = combinedTranscript(state.settledText, state.interimText)
        return VoiceComposerState(mode = VoiceMode.IDLE) to merged
    }

    fun cancel(): VoiceComposerState = VoiceComposerState(mode = VoiceMode.IDLE)

    fun permissionDenied(): VoiceComposerState = VoiceComposerState(
        mode = VoiceMode.PERMISSION_DENIED,
        statusNote = "Microphone permission is off. Type below or enable mic access in Settings.",
    )

    fun unavailable(reason: String): VoiceComposerState = VoiceComposerState(
        mode = VoiceMode.UNAVAILABLE,
        statusNote = reason,
    )
}

/**
 * Runtime-permission-gated native SpeechRecognizer controller with live
 * amplitude samples and 250ms timer updates. Gracefully falls back when
 * microphone permission is denied or no recognizer service is installed.
 */
class VoiceCaptureController(
    private val context: Context,
    private val onStateChanged: (VoiceComposerState) -> Unit,
    private val onTranscriptCommitted: (String) -> Unit,
    private val onRequestMicPermission: () -> Unit,
) : RecognitionListener {
    private val mainHandler = Handler(Looper.getMainLooper())
    private var recognizer: SpeechRecognizer? = null
    private var state: VoiceComposerState = VoiceComposerState()
    private var startedAtMs: Long = 0L
    private var active: Boolean = false
    private var awaitingPermissionDraft: String? = null
    private var restartCount: Int = 0

    private val tickRunnable = object : Runnable {
        override fun run() {
            if (!active) return
            val elapsed = System.currentTimeMillis() - startedAtMs
            updateState(VoiceStateMachine.tick(state, elapsed))
            mainHandler.postDelayed(this, 250L)
        }
    }

    fun hasMicPermission(): Boolean =
        context.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED

    fun start(initialDraft: String) {
        if (active) return
        if (!hasMicPermission()) {
            awaitingPermissionDraft = initialDraft
            onRequestMicPermission()
            return
        }
        startAuthorized(initialDraft)
    }

    fun onMicPermissionResult(granted: Boolean) {
        val pendingDraft = awaitingPermissionDraft ?: ""
        awaitingPermissionDraft = null
        if (granted) {
            startAuthorized(pendingDraft)
        } else {
            active = false
            updateState(VoiceStateMachine.permissionDenied())
        }
    }

    private fun startAuthorized(initialDraft: String) {
        if (!SpeechRecognizer.isRecognitionAvailable(context)) {
            active = false
            updateState(VoiceStateMachine.unavailable("Speech recognition is unavailable on this device."))
            return
        }
        active = true
        restartCount = 0
        startedAtMs = System.currentTimeMillis()
        updateState(VoiceStateMachine.begin(initialDraft))
        mainHandler.removeCallbacks(tickRunnable)
        mainHandler.postDelayed(tickRunnable, 250L)
        startRecognizerSession()
    }

    private fun startRecognizerSession() {
        destroyRecognizer()
        val sr = runCatching {
            if (Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(context)) {
                SpeechRecognizer.createOnDeviceSpeechRecognizer(context)
            } else {
                SpeechRecognizer.createSpeechRecognizer(context)
            }
        }.getOrElse {
            active = false
            mainHandler.removeCallbacks(tickRunnable)
            updateState(VoiceStateMachine.unavailable("Could not start speech recognizer."))
            return
        }
        recognizer = sr
        sr.setRecognitionListener(this)
        val intent = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true)
            putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true)
            putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1)
        }
        runCatching { sr.startListening(intent) }.onFailure {
            active = false
            mainHandler.removeCallbacks(tickRunnable)
            destroyRecognizer()
            updateState(VoiceStateMachine.unavailable("Microphone could not open right now."))
        }
    }

    fun stopAndKeepDraft(): String {
        active = false
        mainHandler.removeCallbacks(tickRunnable)
        runCatching { recognizer?.stopListening() }
        destroyRecognizer()
        val (next, merged) = VoiceStateMachine.stop(state)
        updateState(next)
        if (merged.isNotEmpty()) {
            onTranscriptCommitted(merged)
        }
        return merged
    }

    fun cancel() {
        active = false
        mainHandler.removeCallbacks(tickRunnable)
        runCatching { recognizer?.cancel() }
        destroyRecognizer()
        updateState(VoiceStateMachine.cancel())
    }

    fun release() {
        active = false
        mainHandler.removeCallbacks(tickRunnable)
        destroyRecognizer()
    }

    private fun destroyRecognizer() {
        val current = recognizer
        recognizer = null
        if (current != null) {
            runCatching { current.destroy() }
        }
    }

    private fun updateState(next: VoiceComposerState) {
        state = next
        onStateChanged(next)
    }

    private fun restartSoon() {
        mainHandler.postDelayed({
            if (active) startRecognizerSession()
        }, 200L)
    }

    override fun onReadyForSpeech(params: Bundle?) {
        restartCount = 0
    }

    override fun onBeginningOfSpeech() {
        restartCount = 0
    }

    override fun onRmsChanged(rmsdB: Float) {
        if (active) {
            updateState(VoiceStateMachine.withAmplitude(state, rmsdB))
        }
    }

    override fun onBufferReceived(buffer: ByteArray?) = Unit

    override fun onEndOfSpeech() = Unit

    override fun onError(error: Int) {
        if (!active) return
        val retryable = error == SpeechRecognizer.ERROR_NO_MATCH ||
            error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT ||
            error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY
        if (retryable && restartCount < 6) {
            restartCount += 1
            restartSoon()
        } else if (error == SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS) {
            active = false
            mainHandler.removeCallbacks(tickRunnable)
            destroyRecognizer()
            updateState(VoiceStateMachine.permissionDenied())
        } else {
            val (next, merged) = VoiceStateMachine.stop(state)
            active = false
            mainHandler.removeCallbacks(tickRunnable)
            destroyRecognizer()
            updateState(next.copy(statusNote = "Voice capture paused."))
            if (merged.isNotEmpty()) onTranscriptCommitted(merged)
        }
    }

    override fun onResults(results: Bundle?) {
        val matches = results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
        val first = matches?.firstOrNull().orEmpty()
        if (first.isNotBlank()) {
            updateState(VoiceStateMachine.withFinal(state, first))
        }
        if (active) {
            restartSoon()
        }
    }

    override fun onPartialResults(partialResults: Bundle?) {
        val matches = partialResults?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
        val first = matches?.firstOrNull().orEmpty()
        if (active && first.isNotBlank()) {
            updateState(VoiceStateMachine.withPartial(state, first))
        }
    }

    override fun onEvent(eventType: Int, params: Bundle?) = Unit
}
