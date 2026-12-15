package family.nina.app;

import android.app.*;
import android.content.*;
import android.media.*;
import android.os.*;
import org.json.JSONObject;
import java.util.UUID;

// A ring that arrives by push while the app is closed. It shows the same
// full-screen call screen as a live ring, without the WebView. Answer opens
// the app on the dial page. The page then reads the ring from the keeper,
// and the native ring it asks for is answered at once (`takeAnswer`).
//
// The push carries only the number and the time of the ring: no caller,
// no page and no key.
// r[impl push.ring.android]
final class PushRing {
    /** A ring push older than this is a missed call, not a call to answer. */
    static final long FRESH_MS = 30000;
    /** An answer from the push screen holds for the ring the page reads next. */
    static final long ANSWER_MS = 60000;
    static final String EXTRA = "operator.push";

    private static String token;
    private static String ext = "0";
    private static long answeredAt;
    private static PowerManager.WakeLock wake;

    /** The ring push payload's number, if it is a fresh ring. */
    static String freshRing(byte[] content, long now) {
        try {
            JSONObject o = new JSONObject(new String(content, java.nio.charset.StandardCharsets.UTF_8));
            if (!"ring".equals(o.optString("t"))) return null;
            String n = o.optString("ext");
            if (!n.matches("[0-9]{1,15}")) return null;
            long at = o.optLong("at", 0);
            if (at <= 0 || now - at > FRESH_MS || at - now > FRESH_MS) return null;
            return n;
        } catch (Exception bad) {
            return null;
        }
    }

    static synchronized boolean matches(String candidate) {
        return token != null && token.equals(candidate);
    }

    static synchronized void show(Context ctx, String number) {
        if (OperatorCalls.state.ringing()) return;
        token = UUID.randomUUID().toString();
        ext = number;
        NotificationManager manager = ctx.getSystemService(NotificationManager.class);
        OperatorCalls.channel(manager);
        if (wake == null) {
            wake = ctx.getSystemService(PowerManager.class).newWakeLock(
                PowerManager.PARTIAL_WAKE_LOCK, ctx.getPackageName() + ":push-ring");
            wake.setReferenceCounted(false);
        }
        wake.acquire(OperatorCalls.RING_MS + 5000);
        String title = "0".equals(number) ? "Operator 0" : "Call to #" + number;
        manager.notify(OperatorCalls.ID, OperatorCalls.ringNotification(ctx, manager, title, "Incoming voice call",
            screen(ctx, "show"), screen(ctx, "decline"), screen(ctx, "answer")));
        String mine = token;
        Context app = ctx.getApplicationContext();
        new Handler(Looper.getMainLooper()).postDelayed(() -> {
            synchronized (PushRing.class) { if (mine.equals(token)) end(app); }
        }, OperatorCalls.RING_MS);
    }

    private static PendingIntent screen(Context ctx, String command) {
        Intent intent = new Intent(ctx, IncomingActivity.class)
            .putExtra(OperatorCalls.TOKEN, token).putExtra(OperatorCalls.ACTION, command).putExtra(EXTRA, true)
            .setAction("push." + token + "." + command);
        return PendingIntent.getActivity(ctx, 0, intent, PendingIntent.FLAG_IMMUTABLE);
    }

    /** The push screen's Answer: open the app on the dial page. */
    static synchronized void answer(Context ctx, String candidate) {
        if (!matches(candidate)) return;
        String number = ext;
        end(ctx);
        answeredAt = SystemClock.elapsedRealtime();
        ctx.startActivity(new Intent(ctx, MainActivity.class)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            .putExtra("hash", "/dial/" + number));
    }

    static synchronized void decline(Context ctx, String candidate) {
        if (matches(candidate)) end(ctx);
    }

    /** Take back the ring screen: the ring timed out, or a live ring took over. */
    static synchronized void end(Context ctx) {
        if (token == null) return;
        token = null;
        ctx.getSystemService(NotificationManager.class).cancel(OperatorCalls.ID);
        if (wake != null && wake.isHeld()) wake.release();
        IncomingActivity.closeScreen();
    }

    /** Whether the owner answered a push ring just now. Consumed once. */
    static synchronized boolean takeAnswer() {
        boolean fresh = answeredAt != 0 && SystemClock.elapsedRealtime() - answeredAt < ANSWER_MS;
        answeredAt = 0;
        return fresh;
    }
}
