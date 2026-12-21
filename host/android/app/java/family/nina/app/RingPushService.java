package family.nina.app;

import android.content.*;
import org.json.JSONObject;
import org.unifiedpush.android.connector.FailedReason;
import org.unifiedpush.android.connector.PushService;
import org.unifiedpush.android.connector.UnifiedPush;
import org.unifiedpush.android.connector.data.PushEndpoint;
import org.unifiedpush.android.connector.data.PushMessage;

// Push wake for calls through UnifiedPush. The distributor is the user's own
// (ntfy or a self-hosted server) when one is installed, else the embedded FCM
// distributor, which asks Google Play services for a Web Push endpoint. Either
// way the keeper sends RFC 8030 Web Push, encrypted to this app's keys and
// signed with the keeper's VAPID key.
//
// The page registers the endpoint with the keeper as this device's signed
// `push.<device>` object, so the endpoint waits here until the page asks.
// r[impl push.reg.android]
public final class RingPushService extends PushService {
    static final String INSTANCE = "operator";
    private static final String PREFS = "nina-push";

    static SharedPreferences prefs(Context ctx) {
        return ctx.getSharedPreferences(PREFS, Context.MODE_PRIVATE);
    }

    /**
     * Register with the saved distributor for the keeper's VAPID key. The
     * page asks each time the Operator starts and each time an endpoint
     * comes, so skip the call when this key already has an endpoint: a new
     * registration gives a new endpoint, and that would ask again.
     */
    static void register(Context ctx, String vapid, boolean again) {
        if (vapid == null || vapid.isEmpty()) return;
        SharedPreferences p = prefs(ctx);
        if (!again && haveEndpoint(vapid, p.getString("vapid", ""), p.getString("endpoint", ""),
                p.getString("distributor", ""), UnifiedPush.getAckDistributor(ctx))) return;
        p.edit().putString("vapid", vapid).apply();
        if (UnifiedPush.getAckDistributor(ctx) == null && UnifiedPush.getSavedDistributor(ctx) == null) return;
        try { UnifiedPush.register(ctx, INSTANCE, "Operator calls", vapid); }
        catch (Exception bad) { android.util.Log.w("Memex", "push register failed", bad); }
    }

    /**
     * Whether the saved endpoint already serves this key: the same key, and
     * the distributor that gave the endpoint is still the one in use. When
     * the user removes ntfy, the embedded distributor takes over and the old
     * endpoint is dead.
     */
    static boolean haveEndpoint(String vapid, String savedVapid, String endpoint,
            String savedDistributor, String distributor) {
        return vapid.equals(savedVapid) && !endpoint.isEmpty()
            && distributor != null && distributor.equals(savedDistributor);
    }

    /** After a reboot or an update: register again with the saved key. */
    static void renew(Context ctx) {
        register(ctx, prefs(ctx).getString("vapid", ""), true);
    }

    /** The endpoint and keys the page signs into `push.<device>`, or null. */
    static JSONObject endpoint(Context ctx) {
        SharedPreferences p = prefs(ctx);
        String url = p.getString("endpoint", "");
        if (url.isEmpty()) return null;
        try {
            return new JSONObject().put("endpoint", url)
                .put("p256dh", p.getString("p256dh", "")).put("auth", p.getString("auth", ""));
        } catch (Exception bad) {
            return null;
        }
    }

    @Override public void onNewEndpoint(PushEndpoint endpoint, String instance) {
        if (endpoint.getPubKeySet() == null) return;
        prefs(this).edit()
            .putString("endpoint", endpoint.getUrl())
            .putString("p256dh", endpoint.getPubKeySet().getPubKey())
            .putString("auth", endpoint.getPubKeySet().getAuth())
            .putString("distributor", String.valueOf(UnifiedPush.getAckDistributor(this)))
            .apply();
        MainActivity.pushEndpointChanged();
    }

    @Override public void onMessage(PushMessage message, String instance) {
        if (!message.getDecrypted()) return;
        long now = System.currentTimeMillis();
        String number = PushRing.freshRing(message.getContent(), now);
        if (number != null) {
            if (MainActivity.inFront()) return;
            if (!MainActivity.deviceGrant(this).allowsNetwork()) return;
            PushRing.show(this, number);
            return;
        }
        String needsYouJson = PushRing.needsYouPayload(message.getContent(), now);
        if (needsYouJson == null) return;
        if (!MainActivity.deviceGrant(this).allowsNetwork()) return;
        PushRing.showNeedsYou(this, needsYouJson);
    }

    @Override public void onRegistrationFailed(FailedReason reason, String instance) {
        android.util.Log.w("Memex", "push registration failed: " + reason);
    }

    @Override public void onUnregistered(String instance) {
        prefs(this).edit().remove("endpoint").remove("p256dh").remove("auth").remove("distributor").apply();
        MainActivity.pushEndpointChanged();
    }

    /** Register again after a reboot or an app update. */
    public static final class Boot extends BroadcastReceiver {
        @Override public void onReceive(Context ctx, Intent intent) {
            String a = intent.getAction();
            if (Intent.ACTION_BOOT_COMPLETED.equals(a) || Intent.ACTION_MY_PACKAGE_REPLACED.equals(a)) renew(ctx);
        }
    }
}
