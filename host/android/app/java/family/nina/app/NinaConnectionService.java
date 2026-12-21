package family.nina.app;

import android.content.Intent;
import android.media.AudioFormat;
import android.media.AudioManager;
import android.media.AudioRecord;
import android.media.MediaRecorder;
import android.net.Uri;
import android.os.Bundle;
import android.telecom.Connection;
import android.telecom.ConnectionRequest;
import android.telecom.ConnectionService;
import android.telecom.DisconnectCause;
import android.telecom.PhoneAccountHandle;
import android.telecom.TelecomManager;

import java.io.File;
import java.io.FileOutputStream;

/**
 * Nina's own phone line: a self-managed ConnectionService. Android does
 * not put it on the cellular network — it exists so a call the app
 * places or answers is a real system call: it owns audio focus in
 * MODE_IN_COMMUNICATION, shows in the system call UI, and — the
 * CallVault trick — its AudioRecord is a call recording, not a mic
 * snoop, so both the dialer's own capture and any future transcription
 * are legal first-party audio.
 *
 * Today a dialed number becomes a Nina voice leg: the connection runs,
 * the shell captures the uplink, and the page hears state events on
 * window.__ninaPhoneEvent. The number still has to reach somewhere —
 * a Nina friend over iroh, or a dial-plan card on the desk page — which
 * is the part the keypad hands to the page.
 */
public final class NinaConnectionService extends ConnectionService {

    static NinaConnection live; // single-call desk for now

    private static final int FG_ID = 77;

    @Override
    public Connection onCreateOutgoingConnection(PhoneAccountHandle handle, ConnectionRequest request) {
        if (!MainActivity.deviceGrant(this).allowsNetwork())
            return Connection.createFailedConnection(new DisconnectCause(DisconnectCause.RESTRICTED));
        Uri address = request.getAddress();
        NinaConnection c = new NinaConnection(this, address == null ? "" : address.getSchemeSpecificPart());
        foreground(true);
        c.setDialing();
        live = c;
        PhoneDesk.state(c, "dialing");
        // A number the page's dial plan routes is claimed within this window
        // (PhoneDesk.route): that leg waits for the far side to join
        // (PhoneDesk.connected). An unclaimed number has no far end — fail
        // closed instead of auto-answering into an unread local recording.
        new android.os.Handler(android.os.Looper.getMainLooper()).postDelayed(() -> {
            if (live == c && !c.routed && c.getState() == Connection.STATE_DIALING) {
                PhoneDesk.state(c, "unrouted");
                c.end(DisconnectCause.ERROR);
            }
        }, 2500);
        return c;
    }

    @Override
    public void onCreateOutgoingConnectionFailed(PhoneAccountHandle handle, ConnectionRequest request) {
        PhoneDesk.event("{\"state\":\"failed\"}");
    }

    @Override
    public Connection onCreateIncomingConnection(PhoneAccountHandle handle, ConnectionRequest request) {
        if (!MainActivity.deviceGrant(this).allowsNetwork())
            return Connection.createFailedConnection(new DisconnectCause(DisconnectCause.RESTRICTED));
        Bundle extras = request.getExtras();
        String name = extras == null ? "" : extras.getString("nina.caller", "");
        NinaConnection c = new NinaConnection(this, name);
        c.routed = extras != null && extras.getBoolean("nina.routed", false);
        foreground(true);
        c.setRinging();
        live = c;
        PhoneDesk.state(c, "ringing");
        return c;
    }

    /**
     * A live call is a foreground service of type phoneCall: the desk
     * must survive the activity pausing and ordinary memory pressure,
     * the same rule every self-managed dialer plays by.
     */
    private void foreground(boolean on) {
        if (!on) {
            stopForeground(STOP_FOREGROUND_REMOVE);
            return;
        }
        String chan = "nina-call";
        String appName = getString(R.string.app_name);
        android.app.NotificationManager nm = getSystemService(android.app.NotificationManager.class);
        nm.createNotificationChannel(new android.app.NotificationChannel(chan, appName + " calls", android.app.NotificationManager.IMPORTANCE_LOW));
        android.app.Notification n = new android.app.Notification.Builder(this, chan)
            .setContentTitle(appName + " call")
            .setContentText("the desk is on a call")
            .setSmallIcon(android.R.drawable.stat_sys_phone_call)
            .build();
        startForeground(FG_ID, n, android.content.pm.ServiceInfo.FOREGROUND_SERVICE_TYPE_PHONE_CALL);
    }

    static final int RING_ID = 78;

    /**
     * A self-managed line draws its own incoming UI: a call-category
     * notification with a full-screen intent (the lock screen shows it)
     * and Answer / Decline actions that land in MainActivity.
     */
    private void showRing(NinaConnection call) {
        String caller = call.number();
        String chan = "nina-ring";
        String appName = getString(R.string.app_name);
        android.app.NotificationManager nm = getSystemService(android.app.NotificationManager.class);
        android.app.NotificationChannel ch = new android.app.NotificationChannel(chan, appName + " rings", android.app.NotificationManager.IMPORTANCE_HIGH);
        ch.setSound(null, null);
        nm.createNotificationChannel(ch);
        android.app.Notification n = new android.app.Notification.Builder(this, chan)
            .setContentTitle(caller.isEmpty() ? appName + " call" : caller)
            .setContentText(appName + " call")
            .setSmallIcon(android.R.drawable.stat_sys_phone_call)
            .setCategory(android.app.Notification.CATEGORY_CALL)
            .setOngoing(true)
            .setFullScreenIntent(phoneIntent(null, 1, null), true)
            .setContentIntent(phoneIntent(null, 1, null))
            .addAction(new android.app.Notification.Action.Builder(null, "Answer", phoneIntent("answer", 2, call.ringActions)).build())
            .addAction(new android.app.Notification.Action.Builder(null, "Decline", phoneIntent("decline", 3, call.ringActions)).build())
            .build();
        try {
            nm.notify(RING_ID, n);
        } catch (SecurityException e) {
            Native.log("ring notification: " + e);
        }
    }

    void clearRing() {
        getSystemService(android.app.NotificationManager.class).cancel(RING_ID);
    }

    private android.app.PendingIntent phoneIntent(String what, int code, RingActions actions) {
        Intent i = new Intent(this, MainActivity.class)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_SINGLE_TOP);
        int flags = android.app.PendingIntent.FLAG_IMMUTABLE;
        if (actions != null) {
            i.putExtra(RingActions.ACTION_EXTRA, what).putExtra(RingActions.TOKEN_EXTRA, actions.token);
            flags |= android.app.PendingIntent.FLAG_CANCEL_CURRENT;
        }
        return android.app.PendingIntent.getActivity(this, code, i, flags);
    }

    @Override
    public void onCreateIncomingConnectionFailed(PhoneAccountHandle handle, ConnectionRequest request) {
        PhoneDesk.event("{\"state\":\"failed\"}");
    }

    /** One Nina call: its own uplink capture and lifecycle. */
    static final class NinaConnection extends Connection {
        private final NinaConnectionService service;
        private final String number;
        final RingActions ringActions = new RingActions();
        private AudioRecord rec;
        private Thread cap;
        private File pcmFile;
        private long pcmBytes;
        /** A Nina leg the page carries: no native capture, the page's
         *  call owns the microphone, and the far side answers it. */
        volatile boolean routed;

        NinaConnection(NinaConnectionService service, String number) {
            this.service = service;
            this.number = number;
            setConnectionCapabilities(CAPABILITY_HOLD | CAPABILITY_MUTE);
            setAudioModeIsVoip(true);
        }

        String number() { return number; }
        File pcmFile() { return pcmFile; }
        long pcmBytes() { return pcmBytes; }

        @Override
        public void onAnswer() {
            service.clearRing();
            setActive();
            PhoneDesk.state(this, "active");
        }

        @Override
        public void onShowIncomingCallUi() {
            service.showRing(this);
        }

        @Override
        public void onReject() {
            end(DisconnectCause.REJECTED);
        }

        @Override
        public void onDisconnect() {
            end(DisconnectCause.LOCAL);
        }

        @Override
        public void onStateChanged(int state) {
            if (state == STATE_ACTIVE && cap == null && !routed) startCapture();
            if (state == STATE_DISCONNECTED) stopCapture();
        }

        void end(int cause) {
            service.clearRing();
            setDisconnected(new DisconnectCause(cause));
            destroy();
            stopCapture();
            if (live == this) live = null;
            service.foreground(false);
            PhoneDesk.state(this, "ended");
        }

        /**
         * The reason this service exists: while the connection is active
         * and the app holds RECORD_AUDIO, a self-managed call's uplink is
         * recordable audio. VOICE_COMMUNICATION gives us echo-cancelled
         * mono PCM — the same uplink a PSTN leg would carry. Written raw
         * to the cache dir; the desk drains it to the page next.
         */
        private void startCapture() {
            int rate = 16000;
            int min = AudioRecord.getMinBufferSize(rate, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT);
            try {
                rec = new AudioRecord(
                    MediaRecorder.AudioSource.VOICE_COMMUNICATION,
                    rate, AudioFormat.CHANNEL_IN_MONO,
                    AudioFormat.ENCODING_PCM_16BIT,
                    Math.max(min, rate / 5) /* 200 ms */);
                // Self-managed calls route their own audio; nothing plays
                // back yet, so declare the comms route through the manager.
                service.getSystemService(AudioManager.class).setMode(AudioManager.MODE_IN_COMMUNICATION);
                pcmFile = new File(service.getCacheDir(), "call-" + System.currentTimeMillis() + ".pcm");
                rec.startRecording();
            } catch (Exception e) {
                Native.log("call capture: " + e);
                return;
            }
            cap = new Thread(() -> {
                byte[] buf = new byte[rate / 5 * 2];
                try (FileOutputStream out = new FileOutputStream(pcmFile)) {
                    while (rec != null) {
                        int n = rec.read(buf, 0, buf.length);
                        if (n <= 0) break;
                        out.write(buf, 0, n);
                        pcmBytes += n;
                    }
                } catch (Exception e) {
                    Native.log("call capture write: " + e);
                }
            }, "nina-call-cap");
            cap.setDaemon(true);
            cap.start();
        }

        private void stopCapture() {
            AudioRecord r = rec;
            rec = null;
            if (r == null) return;
            try { r.stop(); } catch (Exception ignored) {}
            r.release();
            service.getSystemService(AudioManager.class).setMode(AudioManager.MODE_NORMAL);
        }
    }
}
