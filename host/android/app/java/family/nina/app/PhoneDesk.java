package family.nina.app;

import android.content.ComponentName;
import android.content.Context;
import android.net.Uri;
import android.os.Bundle;
import android.telecom.PhoneAccount;
import android.telecom.PhoneAccountHandle;
import android.telecom.TelecomManager;

/**
 * Registers Nina as a self-managed phone account and keeps the one-line
 * desk: place calls, accept incoming ones, and mirror call state to the
 * WebView as window.__ninaPhoneEvent JSON so the page can render the
 * call log card it already knows how to write.
 */
final class PhoneDesk {
    interface Listener { void onState(String json); }

    private static PhoneAccountHandle handle;
    private static Listener listener;

    static void setListener(Listener l) { listener = l; }

    static void event(String json) {
        Listener l = listener;
        if (l != null) l.onState(json);
    }

    static void state(NinaConnectionService.NinaConnection c, String state) {
        event("{\"state\":\"" + state + "\",\"number\":\"" + esc(c == null ? "" : c.number()) + "\"}");
    }

    private static String esc(String s) {
        return s.replace("\\", "\\\\").replace("\"", "\\\"");
    }

    static PhoneAccountHandle handle(Context ctx) {
        if (handle == null) {
            handle = new PhoneAccountHandle(
                new ComponentName(ctx, NinaConnectionService.class), "nina");
        }
        return handle;
    }

    /** Idempotent: the account survives reboots, registration is cheap. */
    static void register(Context ctx) {
        TelecomManager tm = ctx.getSystemService(TelecomManager.class);
        String appName = ctx.getString(R.string.app_name);
        PhoneAccount account = PhoneAccount.builder(handle(ctx), appName)
            .setCapabilities(PhoneAccount.CAPABILITY_SELF_MANAGED)
            .setShortDescription(appName + " desk calls")
            .build();
        tm.registerPhoneAccount(account);
    }

    /** true once a call leg exists; the emulator proves this end to end. */
    static boolean place(Context ctx, String number) {
        if (!MainActivity.deviceGrant(ctx).allowsNetwork()) return false;
        register(ctx);
        Bundle extras = new Bundle();
        extras.putParcelable(TelecomManager.EXTRA_PHONE_ACCOUNT_HANDLE, handle(ctx));
        try {
            ctx.getSystemService(TelecomManager.class)
                .placeCall(Uri.fromParts("tel", number, null), extras);
            return true;
        } catch (Exception e) {
            Native.log("placeCall: " + e);
            return false;
        }
    }

    /** Ring our own app: a Nina ring the page received. The leg is
     *  routed: answering joins the page's call, not a native capture. */
    static void ring(Context ctx, String caller) {
        if (!MainActivity.deviceGrant(ctx).allowsNetwork()) return;
        register(ctx);
        Bundle extras = new Bundle();
        extras.putString("nina.caller", caller);
        extras.putBoolean("nina.routed", true);
        try {
            ctx.getSystemService(TelecomManager.class)
                .addNewIncomingCall(handle(ctx), extras);
        } catch (Exception e) {
            Native.log("addNewIncomingCall: " + e);
        }
    }

    /** The page claims the dialing leg for `number`: it routes it. */
    static boolean route(String number) {
        NinaConnectionService.NinaConnection c = NinaConnectionService.live;
        if (c == null || !c.number().equals(number)) return false;
        c.routed = true;
        return true;
    }

    /** The far side joined: the routed leg goes active. */
    static void connected() {
        NinaConnectionService.NinaConnection c = NinaConnectionService.live;
        if (c != null && c.routed && c.getState() == android.telecom.Connection.STATE_DIALING) c.onAnswer();
    }

    static String stateJson() {
        NinaConnectionService.NinaConnection c = NinaConnectionService.live;
        if (c == null) return "{\"state\":\"idle\"}";
        return "{\"state\":\"live\",\"number\":\"" + esc(c.number()) + "\",\"routed\":" + c.routed + ",\"pcmBytes\":" + c.pcmBytes() + "}";
    }
}
