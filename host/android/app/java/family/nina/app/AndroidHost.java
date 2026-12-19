package family.nina.app;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.webkit.WebView;
import android.widget.Toast;
import androidx.webkit.*;
import org.json.JSONObject;
import java.util.Collections;
import java.util.concurrent.*;

// Unlike addJavascriptInterface, this port checks both the frame and origin.
final class AndroidHost {
    static final int PICK = 751;
    private final MainActivity host;
    private final ProjectFiles files;
    private final HostBridge hostBridge;
    private final ExecutorService io = Executors.newSingleThreadExecutor();
    final OperatorCalls calls;
    private Reply picker;

    AndroidHost(MainActivity host) {
        this.host = host;
        files = new ProjectFiles(host);
        hostBridge = new HostBridge(host);
        calls = new OperatorCalls(host);
        io.execute(files::restore);
    }

    private class Reply {
        final JavaScriptReplyProxy port;
        final String id;
        Reply(JavaScriptReplyProxy port, String id) { this.port = port; this.id = id; }
        void send(Object result, String error) {
            host.runOnUiThread(() -> {
                try {
                    port.postMessage(new JSONObject().put("id", id).put("error", error)
                        .put("result", result == null ? JSONObject.NULL : result).toString());
                } catch (Exception gone) { android.util.Log.w("Memex", "Reply unavailable", gone); }
            });
        }
    }

    void install(WebView web) {
        if (!WebViewFeature.isFeatureSupported(WebViewFeature.WEB_MESSAGE_LISTENER)) {
            Toast.makeText(host, "Update Android System WebView for files and calls.", Toast.LENGTH_LONG).show();
            return;
        }
        WebViewCompat.addWebMessageListener(web, "MemexAndroid", Collections.singleton(MainActivity.ORIGIN),
            (view, message, origin, main, proxy) -> {
                if (!main || !MainActivity.deviceGrant(host).allowsNetwork()) return;
                JSONObject args;
                try { args = new JSONObject(message.getData()); }
                catch (Exception invalid) { return; }
                Reply reply = new Reply(proxy, args.optString("id"));
                String op = args.optString("op");
                try {
                    if (op.equals("ring")) {
                        calls.ring(args.getString("call"), args.getString("caller"), result -> reply.send(result, null));
                        return;
                    }
                    if (op.equals("stopRing")) {
                        calls.stop(args.getString("call"));
                    } else if (!host.unlocked()) {
                        throw new IllegalStateException("Unlock the app first.");
                    } else if (op.equals("pushRegister")) {
                        // Pick the user's distributor (or the embedded FCM one) and
                        // register for the keeper's VAPID key. The endpoint may come
                        // later: the page hears `nina-push-endpoint` and asks again.
                        // r[impl push.reg.android]
                        String vapid = args.getString("vapid");
                        org.unifiedpush.android.connector.UnifiedPush.tryUseCurrentOrDefaultDistributor(host, ok -> {
                            if (ok) RingPushService.register(host, vapid, false);
                            return kotlin.Unit.INSTANCE;
                        });
                        JSONObject at = RingPushService.endpoint(host);
                        reply.send(at == null ? null : at.toString(), null);
                        return;
                    } else if (op.equals("share")) {
                        String url = args.getString("url");
                        if (!"https".equals(Uri.parse(url).getScheme())) throw new IllegalArgumentException("Invalid link.");
                        host.startActivity(Intent.createChooser(new Intent(Intent.ACTION_SEND)
                            .setType("text/plain").putExtra(Intent.EXTRA_TEXT, url), null));
                    } else if (op.equals("pick") || op.equals("openProject")) {
                        if (picker != null) throw new IllegalStateException("Picker already open.");
                        host.startActivityForResult(new Intent(Intent.ACTION_OPEN_DOCUMENT_TREE)
                            .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION
                                | Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION | Intent.FLAG_GRANT_PREFIX_URI_PERMISSION), PICK);
                        picker = reply;
                        return;
                    } else {
                        io.execute(() -> {
                            try { reply.send(files.request(args), null); }
                            catch (Exception e) { reply.send(null, e.toString()); }
                        });
                        return;
                    }
                    reply.send(null, null);
                } catch (Exception e) { reply.send(null, e.toString()); }
            });
        // r[impl host.window.origin-gate]
        // r[impl host.window.cap-manifest]
        WebViewCompat.addWebMessageListener(web, "MemexHost", Collections.singleton(MainActivity.ORIGIN),
            (view, message, origin, main, proxy) -> {
                if (!HostBridge.Companion.isOriginAllowed(origin.toString(), main)
                    || !MainActivity.deviceGrant(host).allowsNetwork()) return;
                JSONObject args;
                try { args = new JSONObject(message.getData()); }
                catch (Exception invalid) { return; }
                Reply reply = new Reply(proxy, args.optString("id"));
                try {
                    if (!host.unlocked()) throw new IllegalStateException("Unlock the app first.");
                    reply.send(hostBridge.handle(args), null);
                } catch (Exception e) { reply.send(null, e.toString()); }
            });
    }

    void picked(int result, Intent data) {
        Reply reply = picker;
        picker = null;
        if (reply == null) return;
        if (result != Activity.RESULT_OK || data == null) reply.send(null, null);
        else io.execute(() -> {
            try { files.select(data.getData(), true); reply.send(null, null); }
            catch (Exception e) { reply.send(null, e.toString()); }
        });
    }

    void view(Intent intent) {
        if (!Intent.ACTION_VIEW.equals(intent.getAction()) || !"content".equals(intent.getScheme())) return;
        Uri uri = intent.getData();
        io.execute(() -> {
            try { files.select(uri, false); }
            catch (Exception e) {
                host.runOnUiThread(() -> Toast.makeText(host, "Cannot open this page.", Toast.LENGTH_LONG).show());
            }
        });
    }

    void close() {
        calls.close();
        io.shutdownNow();
    }
}
