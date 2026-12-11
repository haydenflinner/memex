package family.nina.app;

import android.Manifest;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.media.MediaRecorder;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.speech.RecognitionListener;
import android.speech.RecognizerIntent;
import android.speech.SpeechRecognizer;

import org.json.JSONObject;

import java.io.File;
import java.util.ArrayList;

/**
 * One-tap voice capture. SpeechRecognizer supplies dictation where
 * the device has a recognizer; MediaRecorder tries to keep the sound too.
 * Some devices give the mic to only one of those clients, so each half
 * starts independently and the payload says which halves really arrived.
 *
 * Every capture is a VoiceJournal entry before the microphone opens. The
 * transcript is checkpointed into it while the person speaks, the audio
 * file lives beside it, and stopping queues it. MainActivity's outbox
 * hands queued entries to the page until the page acknowledges a saved
 * card, so a capture is sent even when the page or the network is not
 * ready when the person stops talking.
 */
final class VoiceCapture implements RecognitionListener {
    interface Listener {
        void voiceState(String json);

        /** A capture was queued in the journal: try to deliver it. */
        void voiceQueued();
    }

    /** How often a partial transcript is checkpointed while speaking. */
    private static final long CHECKPOINT_MS = 1500;

    private final MainActivity activity;
    private final Handler ui;
    private final Listener listener;
    private final Object lock = new Object();
    private final VoiceJournal journal;

    private SpeechRecognizer recognizer;
    private MediaRecorder recorder;
    private File audioFile;
    private boolean audioOk;
    private boolean recording;
    private boolean finishing;
    private boolean finishQueued;
    private boolean awaitingPermission;
    private boolean partialUsed;
    private int recognitionFailures;
    private String state = "idle";
    private String engine = "unknown";
    private String note = "";
    private String transcript = "";
    private String partial = "";
    private long startedAt;
    private String captureKey = "";
    private long lastCheckpoint;

    VoiceCapture(MainActivity activity, Handler ui, Listener listener, VoiceJournal journal) {
        this.activity = activity;
        this.ui = ui;
        this.listener = listener;
        this.journal = journal;
    }

    String toggle() {
        synchronized (lock) {
            if (recording || finishing) {
                stop();
                return "{\"state\":\"stopping\"}";
            }
            start();
            return "{\"state\":\"starting\"}";
        }
    }

    void start() {
        ui.post(this::startUi);
    }

    void stop() {
        ui.post(this::stopUi);
    }

    void permissionResult(boolean granted) {
        ui.post(() -> {
            if (!awaitingPermission) return;
            awaitingPermission = false;
            if (granted) startUi();
            else {
                synchronized (lock) {
                    state = "error";
                    note = "microphone permission denied";
                }
                emit();
            }
        });
    }

    /** The key of the capture now recording, or "" when none is. */
    String currentKey() {
        synchronized (lock) {
            return recording && !finishing ? captureKey : "";
        }
    }

    String stateJson() {
        synchronized (lock) {
            try {
                JSONObject o = new JSONObject();
                o.put("state", state);
                o.put("engine", engine);
                o.put("note", note);
                o.put("transcript", joinTranscript(transcript, partial));
                o.put("recording", recording);
                o.put("recognitionAvailable", SpeechRecognizer.isRecognitionAvailable(activity));
                o.put("onDeviceRecognition", Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(activity));
                o.put("key", captureKey);
                o.put("pending", journal.pending());
                java.util.Properties last = journal.lastDelivered();
                if (last != null) {
                    JSONObject d = new JSONObject();
                    d.put("key", last.getProperty("key", ""));
                    d.put("ackedMs", Long.parseLong(last.getProperty("ackedMs", "0")));
                    d.put("words", Integer.parseInt(last.getProperty("words", "0")));
                    d.put("audio", Boolean.parseBoolean(last.getProperty("audio", "false")));
                    d.put("files", Integer.parseInt(last.getProperty("attachments", "0")));
                    o.put("lastDelivered", d);
                }
                return o.toString();
            } catch (org.json.JSONException | RuntimeException e) {
                return "{\"state\":\"error\",\"note\":\"state json failed\"}";
            }
        }
    }

    private void startUi() {
        synchronized (lock) {
            if (recording || finishing) return;
        }
        if (!activity.micPermission()) {
            synchronized (lock) {
                awaitingPermission = true;
                state = "permission";
                note = "Android is asking for the microphone";
            }
            emit();
            activity.requestMicPermission();
            return;
        }

        VoiceJournal.Entry entry;
        try {
            entry = journal.begin(System.currentTimeMillis());
        } catch (Exception e) {
            // No journal, no promise: refuse to record rather than hold
            // words that a crash would lose.
            synchronized (lock) {
                state = "error";
                note = "the phone could not write the capture journal: " + shortError(e);
            }
            emit();
            return;
        }
        synchronized (lock) {
            captureKey = entry.key;
            lastCheckpoint = 0;
            transcript = "";
            partial = "";
            partialUsed = false;
            note = "";
            engine = "unknown";
            recognitionFailures = 0;
            audioOk = false;
            audioFile = null;
            finishing = false;
            finishQueued = false;
            startedAt = System.currentTimeMillis();
        }

        boolean recognizerStarted = startRecognitionSession();
        boolean audioStarted = startAudio();
        synchronized (lock) {
            if (!recognizerStarted && !audioStarted) {
                state = "error";
                note = joinNote(note, "neither speech recognition nor audio recording started");
                recording = false;
            } else {
                recording = true;
                state = "recording";
                if (!recognizerStarted) note = joinNote(note, "speech recognition unavailable — audio only");
                if (!audioStarted) note = joinNote(note, "audio recorder unavailable — transcript only");
            }
        }
        emit();
        if (!recognizerStarted && !audioStarted) {
            cleanupInput();
            finishJournal("", false, "", 0, false);
        }
    }

    private void stopUi() {
        synchronized (lock) {
            if (!recording || finishing) return;
            finishing = true;
            state = "processing";
        }
        emit();
        try {
            if (recognizer != null) recognizer.stopListening();
        } catch (Exception e) {
            note(joinNote(currentNote(), "recognizer stop: " + shortError(e)));
        }
        queueFinish(750);
    }

    private boolean startRecognitionSession() {
        try {
            if (!SpeechRecognizer.isRecognitionAvailable(activity)) {
                synchronized (lock) {
                    engine = "unavailable";
                }
                return false;
            }
            destroyRecognizer();
            if (Build.VERSION.SDK_INT >= 31 && SpeechRecognizer.isOnDeviceRecognitionAvailable(activity)) {
                recognizer = SpeechRecognizer.createOnDeviceSpeechRecognizer(activity);
                synchronized (lock) {
                    engine = "on-device";
                }
            } else {
                recognizer = SpeechRecognizer.createSpeechRecognizer(activity);
                synchronized (lock) {
                    engine = "system";
                }
            }
            recognizer.setRecognitionListener(this);
            Intent intent = new Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH);
            intent.putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM);
            intent.putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, true);
            intent.putExtra(RecognizerIntent.EXTRA_PREFER_OFFLINE, true);
            intent.putExtra(RecognizerIntent.EXTRA_MAX_RESULTS, 1);
            recognizer.startListening(intent);
            return true;
        } catch (Exception e) {
            note(joinNote(currentNote(), "recognizer start: " + shortError(e)));
            destroyRecognizer();
            return false;
        }
    }

    private boolean startAudio() {
        MediaRecorder r = null;
        File f = null;
        try {
            String key;
            synchronized (lock) {
                key = captureKey;
            }
            f = journal.audioFile(key);
            File dir = f.getParentFile();
            if (dir != null && !dir.isDirectory() && !dir.mkdirs()) throw new java.io.IOException("mkdir failed");
            r = Build.VERSION.SDK_INT >= 31 ? new MediaRecorder(activity) : new MediaRecorder();
            r.setAudioSource(MediaRecorder.AudioSource.MIC);
            r.setOutputFormat(MediaRecorder.OutputFormat.MPEG_4);
            r.setAudioEncoder(MediaRecorder.AudioEncoder.AAC);
            r.setAudioEncodingBitRate(96000);
            r.setAudioSamplingRate(44100);
            r.setOutputFile(f.getAbsolutePath());
            r.prepare();
            r.start();
            synchronized (lock) {
                recorder = r;
                audioFile = f;
                audioOk = true;
            }
            return true;
        } catch (Exception e) {
            if (r != null) {
                try {
                    r.release();
                } catch (Exception releaseError) {
                    Native.log("voice recorder release: " + releaseError);
                }
            }
            if (f != null && f.isFile() && !f.delete()) Native.log("voice memo cache delete failed: " + f);
            note(joinNote(currentNote(), "audio start: " + shortError(e)));
            return false;
        }
    }

    private void restartRecognitionSoon() {
        ui.postDelayed(() -> {
            synchronized (lock) {
                if (!recording || finishing) return;
            }
            startRecognitionSession();
        }, 220);
    }

    private void queueFinish(long ms) {
        synchronized (lock) {
            if (finishQueued) return;
            finishQueued = true;
        }
        ui.postDelayed(this::finishUi, ms);
    }

    private void finishUi() {
        synchronized (lock) {
            finishQueued = false;
            if (!recording && !finishing) return;
            recording = false;
            finishing = false;
        }
        destroyRecognizer();
        boolean hasAudio = stopAudio();
        String text;
        String engineNow;
        String noteNow;
        long duration;
        synchronized (lock) {
            text = joinTranscript(transcript, partial);
            engineNow = engine;
            noteNow = note;
            duration = Math.max(0, System.currentTimeMillis() - startedAt);
            state = text.isEmpty() && !hasAudio ? "error" : "idle";
            if (text.isEmpty() && !hasAudio) note = joinNote(note, "the memo had no transcript and no audio");
        }
        emit();
        finishJournal(text, partialUsedNow(), engineNow, noteNow, duration, hasAudio);
    }

    private boolean partialUsedNow() {
        synchronized (lock) {
            return partialUsed;
        }
    }

    private void finishJournal(String text, boolean partialFlag, String engineNow, long duration, boolean hasAudio) {
        finishJournal(text, partialFlag, engineNow, currentNote(), duration, hasAudio);
    }

    /** Stop the journal entry: queue it, or drop it when nothing was caught. */
    private void finishJournal(String text, boolean partialFlag, String engineNow, String noteNow, long duration, boolean hasAudio) {
        String key;
        synchronized (lock) {
            key = captureKey;
            captureKey = "";
        }
        if (key.isEmpty()) return;
        try {
            VoiceJournal.Entry e = journal.finish(key, text, partialFlag, engineNow, noteNow, duration, hasAudio, System.currentTimeMillis());
            if (e != null) Native.log("voice capture queued " + key + " words=" + VoiceJournal.words(e.transcript) + " audio=" + !e.audio.isEmpty());
        } catch (Exception ex) {
            Native.log("voice journal finish " + key + ": " + ex);
            note(joinNote(currentNote(), "journal finish failed — the capture stays queued for recovery"));
        }
        emit();
        listener.voiceQueued();
    }

    /** Checkpoint the words so far; `force` skips the partial throttle. */
    private void checkpoint(boolean force) {
        String key;
        String text;
        boolean partialFlag;
        long now = System.currentTimeMillis();
        synchronized (lock) {
            if (captureKey.isEmpty() || (!force && now - lastCheckpoint < CHECKPOINT_MS)) return;
            lastCheckpoint = now;
            key = captureKey;
            text = joinTranscript(transcript, partial);
            partialFlag = partialUsed;
        }
        try {
            journal.checkpoint(key, text, partialFlag);
        } catch (Exception e) {
            Native.log("voice checkpoint " + key + ": " + e);
        }
    }

    private boolean stopAudio() {
        File f;
        boolean ok;
        synchronized (lock) {
            f = audioFile;
            ok = audioOk;
            audioOk = false;
        }
        if (!ok || f == null) {
            releaseRecorder(true);
            return false;
        }
        boolean good = false;
        try {
            if (recorder != null) {
                recorder.stop();
                good = f.isFile() && f.length() > 0;
            }
        } catch (Exception e) {
            note(joinNote(currentNote(), "audio stop: " + shortError(e)));
        } finally {
            releaseRecorder(false);
        }
        if (!good) {
            if (!f.delete()) Native.log("voice memo cache delete failed: " + f);
            return false;
        }
        return true;
    }

    private void cleanupInput() {
        destroyRecognizer();
        releaseRecorder(true);
    }

    private void destroyRecognizer() {
        SpeechRecognizer r = recognizer;
        recognizer = null;
        if (r != null) {
            try {
                r.destroy();
            } catch (Exception e) {
                Native.log("speech recognizer destroy: " + e);
            }
        }
    }

    private void releaseRecorder(boolean delete) {
        MediaRecorder r = recorder;
        recorder = null;
        if (r != null) {
            try {
                r.release();
            } catch (Exception e) {
                Native.log("voice recorder release: " + e);
            }
        }
        if (delete) {
            File f;
            synchronized (lock) {
                f = audioFile;
                audioFile = null;
                audioOk = false;
            }
            if (f != null && f.isFile() && !f.delete()) Native.log("voice memo cache delete failed: " + f);
        }
    }

    private void note(String s) {
        synchronized (lock) {
            note = s;
        }
    }

    private String currentNote() {
        synchronized (lock) {
            return note;
        }
    }

    private void emit() {
        listener.voiceState(stateJson());
    }

    private void appendFinal(String text) {
        synchronized (lock) {
            if (!text.trim().isEmpty()) {
                transcript = transcript.isEmpty() ? text.trim() : transcript + " " + text.trim();
                partial = "";
            }
        }
    }

    private static String joinTranscript(String done, String part) {
        String a = done == null ? "" : done.trim();
        String b = part == null ? "" : part.trim();
        return b.isEmpty() ? a : a.isEmpty() ? b : a + " " + b;
    }

    private static String joinNote(String a, String b) {
        if (a == null || a.isEmpty()) return b == null ? "" : b;
        if (b == null || b.isEmpty()) return a;
        return a + "; " + b;
    }

    private static String shortError(Exception e) {
        String s = e.getMessage();
        if (s == null || s.isEmpty()) s = e.getClass().getSimpleName();
        return s.replace('\n', ' ').substring(0, Math.min(90, s.length()));
    }

    private static boolean restartable(int error) {
        return error == SpeechRecognizer.ERROR_NO_MATCH
            || error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT
            || error == SpeechRecognizer.ERROR_RECOGNIZER_BUSY
            || error == SpeechRecognizer.ERROR_NETWORK_TIMEOUT
            || error == SpeechRecognizer.ERROR_NETWORK;
    }

    private static String errorName(int error) {
        switch (error) {
            case SpeechRecognizer.ERROR_AUDIO: return "audio recording error";
            case SpeechRecognizer.ERROR_CLIENT: return "recognizer client error";
            case SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS: return "microphone permission missing";
            case SpeechRecognizer.ERROR_NETWORK: return "recognizer network error";
            case SpeechRecognizer.ERROR_NETWORK_TIMEOUT: return "recognizer network timeout";
            case SpeechRecognizer.ERROR_NO_MATCH: return "no speech matched";
            case SpeechRecognizer.ERROR_RECOGNIZER_BUSY: return "recognizer busy";
            case SpeechRecognizer.ERROR_SERVER: return "recognizer service error";
            case SpeechRecognizer.ERROR_SPEECH_TIMEOUT: return "no speech heard";
            default: return "recognizer error " + error;
        }
    }

    @Override public void onReadyForSpeech(Bundle params) {
        recognitionFailures = 0;
    }

    @Override public void onBeginningOfSpeech() {
        recognitionFailures = 0;
    }

    @Override public void onRmsChanged(float rmsdB) {}

    @Override public void onBufferReceived(byte[] buffer) {}

    @Override public void onEndOfSpeech() {}

    @Override public void onError(int error) {
        synchronized (lock) {
            note = joinNote(note, errorName(error));
            recognitionFailures += 1;
        }
        emit();
        synchronized (lock) {
            if (!recording) {
                queueFinish(80);
                return;
            }
            if (finishing) {
                queueFinish(160);
                return;
            }
            if (restartable(error) && recognitionFailures <= 6) {
                restartRecognitionSoon();
            } else {
                note = joinNote(note, "transcription stopped — audio continues");
            }
        }
        emit();
    }

    @Override public void onResults(Bundle results) {
        ArrayList<String> texts = results.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
        if (texts != null && !texts.isEmpty()) appendFinal(texts.get(0));
        checkpoint(true);
        emit();
        recognitionFailures = 0;
        synchronized (lock) {
            if (recording && !finishing) restartRecognitionSoon();
            else queueFinish(140);
        }
    }

    @Override public void onPartialResults(Bundle partialResults) {
        ArrayList<String> texts = partialResults.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION);
        if (texts == null || texts.isEmpty()) return;
        synchronized (lock) {
            partial = texts.get(0);
            partialUsed = true;
        }
        checkpoint(false);
        emit();
    }

    @Override public void onEvent(int eventType, Bundle params) {}
}
