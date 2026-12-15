package family.nina.app;

import android.app.*;
import android.content.*;
import android.media.*;
import android.os.*;
import android.widget.Toast;
import androidx.core.app.NotificationCompat;
import java.util.function.Consumer;

// r[impl host.android.ring]
// The opaque notification token belongs to one WebView request. Never put
// page URLs, peer IDs or credentials into the notification.
final class OperatorCalls {
    static final OperatorState state = new OperatorState();
    static final String TOKEN = "operator.token";
    static final String ACTION = "operator.action";
    static final int ID = 7002;
    private static final String CHANNEL = "operator-ring";
    private final MainActivity host;
    private final NotificationManager manager;
    private final Handler handler = new Handler(Looper.getMainLooper());
    /** Held while a call rings, with a timeout, so the CPU stays up for the answer. */
    private PowerManager.WakeLock ringWake;
    static final long RING_MS = 30000;
    private Consumer<String> reply;
    private static java.lang.ref.WeakReference<OperatorCalls> active = new java.lang.ref.WeakReference<>(null);

    static void decline(String token) {
        OperatorCalls current = active.get();
        if (current != null) current.respond("decline", token);
    }
    private String call;
    private AlertDialog prompt;
    private String answerAfterUnlock;

    OperatorCalls(MainActivity host) {
        this.host = host;
        manager = host.getSystemService(NotificationManager.class);
        NotificationChannel channel = new NotificationChannel(CHANNEL, "Operator calls", NotificationManager.IMPORTANCE_HIGH);
        channel.enableVibration(true);
        channel.setSound(RingtoneManager.getDefaultUri(RingtoneManager.TYPE_RINGTONE),
            new AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_NOTIFICATION_RINGTONE).build());
        manager.createNotificationChannel(channel);
    }

    boolean notifications() {
        return manager.areNotificationsEnabled() && manager.getNotificationChannel(CHANNEL).getImportance() > 0;
    }

    void standby(boolean enabled) {
        state.standby = enabled;
        Intent service = new Intent(host, OperatorStandby.class);
        if (!enabled) host.stopService(service);
        else {
            try { host.startForegroundService(service); }
            catch (RuntimeException denied) {
                state.standby = false;
                Toast.makeText(host, "Cannot start standby", Toast.LENGTH_LONG).show();
            }
        }
    }

    private PendingIntent action(String command) {
        Intent intent = new Intent(host, command.equals("show") ? IncomingActivity.class : MainActivity.class)
            .putExtra(TOKEN, state.token()).putExtra(ACTION, command)
            .setAction("operator." + state.token() + "." + command);
        return PendingIntent.getActivity(host, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    void ring(String id, String caller, Consumer<String> callback) {
        if (!state.start(id)) { callback.accept("stop"); return; }
        active = new java.lang.ref.WeakReference<>(this);
        call = id;
        reply = callback;
        String token = state.token();
        // r[impl host.android.lean-standby]
        if (ringWake == null) {
            ringWake = host.getSystemService(PowerManager.class).newWakeLock(
                PowerManager.PARTIAL_WAKE_LOCK, host.getPackageName() + ":ring");
            ringWake.setReferenceCounted(false);
        }
        ringWake.acquire(RING_MS + 5000);
        handler.postDelayed(() -> respond("decline", token), RING_MS);
        if (notifications()) {
            PendingIntent show = action("show");
            NotificationCompat.Builder builder = new NotificationCompat.Builder(host, CHANNEL)
                .setSmallIcon(android.R.drawable.sym_call_incoming)
                .setCategory(NotificationCompat.CATEGORY_CALL)
                .setPriority(NotificationCompat.PRIORITY_MAX)
                .setVisibility(NotificationCompat.VISIBILITY_PRIVATE)
                .setContentTitle("Operator 0").setContentText(caller)
                .setContentIntent(show).setOngoing(true).setTimeoutAfter(RING_MS)
                .addAction(0, "Decline", action("decline")).addAction(0, "Answer", action("answer"));
            if (Build.VERSION.SDK_INT < 34 || manager.canUseFullScreenIntent()) builder.setFullScreenIntent(show, true);
            Notification n = builder.build();
            n.flags |= Notification.FLAG_INSISTENT;
            manager.notify(ID, n);
        }
        if (host.hasWindowFocus()) showPrompt();
    }

    void showPrompt() {
        if (reply == null || prompt != null || answerAfterUnlock != null || !host.unlocked()) return;
        String token = state.token();
        prompt = new AlertDialog.Builder(host).setTitle("Operator 0")
            .setMessage("Incoming voice call")
            .setPositiveButton("Answer", (d, i) -> respond("answer", token))
            .setNegativeButton("Decline", (d, i) -> respond("decline", token))
            .setOnCancelListener(d -> respond("decline", token)).show();
    }

    void intent(Intent intent) {
        String token = intent.getStringExtra(TOKEN);
        if (!state.matches(token)) return;
        String command = intent.getStringExtra(ACTION);
        intent.removeExtra(TOKEN);
        if ("answer".equals(command)) {
            answerAfterUnlock = token;
            manager.cancel(ID);
        } else respond(command, token);
    }

    void resume() {
        if (answerAfterUnlock != null && host.unlocked()) respond("answer", answerAfterUnlock);
        else showPrompt();
    }

    private void respond(String command, String token) {
        if (state.respond(command, token)) finish(command);
    }

    void stop(String id) { if (state.stop(id)) finish("stop"); }

    private void finish(String command) {
        manager.cancel(ID);
        if (ringWake != null && ringWake.isHeld()) ringWake.release();
        handler.removeCallbacksAndMessages(null);
        if (prompt != null) prompt.dismiss();
        prompt = null;
        answerAfterUnlock = null;
        IncomingActivity.closeScreen();
        Consumer<String> callback = reply;
        active.clear();
        reply = null;
        call = null;
        callback.accept(command);
    }

    void close() {
        stop(call);
        standby(false);
    }
}
