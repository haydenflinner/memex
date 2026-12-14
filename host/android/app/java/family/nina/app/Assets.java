package family.nina.app;

import android.content.Context;
import android.content.SharedPreferences;
import android.webkit.WebResourceResponse;

import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.FileInputStream;
import java.io.ByteArrayOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.net.HttpURLConnection;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.util.HashMap;
import java.util.Map;

/**
 * Serves the web build from the APK (`assets/web/`) at the app origin,
 * plus `/library.json`, which says which keeper and relay to use.
 *
 * library.json comes from a URL (the `library` pref, else the build's
 * default). The last good copy is kept, so the app boots offline. On
 * the emulator the Rust core maps the devnet's 127.0.0.1 to 10.0.2.2.
 */
final class Assets {
    /** A healthy library answer arrives in tens of milliseconds. A slow or
     * blackholed resolver must not hold first paint hostage when a kept
     * copy exists. */
    private static final long LIBRARY_FRESH_BUDGET_MS = 750;
    /** With no kept copy there is nothing else to boot from; let the
     * fetch's own connect/read timeouts be the bound. */
    private static final long LIBRARY_FIRST_BOOT_BUDGET_MS = 11000;

    private final Context ctx;
    private final SharedPreferences prefs;
    private final String fallbackLibrary;
    private final VoiceJournal.Cipher cipher;

    Assets(Context ctx, SharedPreferences prefs, String defaultLibrary, boolean emulator, VoiceJournal.Cipher cipher) {
        this.ctx = ctx;
        this.prefs = prefs;
        this.fallbackLibrary = defaultLibrary;
        this.cipher = cipher;
    }

    WebResourceResponse serve(String path) {
        if (path == null || path.isEmpty() || path.equals("/")) path = "/index.html";
        if (!safePath(path)) return respond(404, "Not Found", "text/plain", new ByteArrayInputStream(new byte[0]));
        if (path.equals("/library.json")) return libraryJson();
        if (path.equals("/dial.json")) return dialJson();
        // ACTION_SEND and voice-memo intake are byte cache, not bundled
        // assets: the page fetches them as same-origin URLs.
        if (path.startsWith("/share-inbox/") || path.startsWith("/voice-inbox/")) {
            try {
                String inbox = path.startsWith("/share-inbox/") ? "/share-inbox/" : "/voice-inbox/";
                File base = new File(ctx.getCacheDir(), inbox.substring(1, inbox.length() - 1));
                File f = new File(base, path.substring(inbox.length()));
                if (!f.getCanonicalPath().startsWith(base.getCanonicalPath() + File.separator) || !f.isFile()) throw new IOException("bad inbox file");
                return respond(200, "OK", mime(path), new FileInputStream(f));
            } catch (IOException e) {
                return respond(404, "Not Found", "text/plain", new ByteArrayInputStream(new byte[0]));
            }
        }
        // The capture journal's audio and attached files (VoiceJournal).
        // Only those are served; the entries with their transcripts are not.
        if (path.startsWith("/voice-outbox/") && path.substring("/voice-outbox/".length()).matches("[0-9a-f-]{1,64}\\.(m4a|a[0-9]{1,4}\\.[a-z0-9]{1,8})")) {
            try {
                File base = new File(ctx.getFilesDir(), "voice-outbox");
                File f = new File(base, path.substring("/voice-outbox/".length()));
                if (!f.getCanonicalPath().startsWith(base.getCanonicalPath() + File.separator) || !f.isFile()) throw new IOException("bad outbox file");
                byte[] bytes = Files.readAllBytes(f.toPath());
                if (cipher != null) bytes = cipher.open(bytes);
                return respond(200, "OK", path.endsWith(".m4a") ? "audio/mp4" : "application/octet-stream", new ByteArrayInputStream(bytes));
            } catch (IOException e) {
                return respond(404, "Not Found", "text/plain", new ByteArrayInputStream(new byte[0]));
            }
        }
        try {
            InputStream in = ctx.getAssets().open("web" + path);
            return respond(200, "OK", mime(path), in);
        } catch (IOException e) {
            // In-browser routes such as /privacy/ are one SPA page in the
            // bundle, not files of their own. A file asset with a dot still
            // 404s; an application route falls back to the shell.
            if (!path.substring(path.lastIndexOf('/') + 1).contains(".")) {
                try {
                    InputStream in = ctx.getAssets().open("web/index.html");
                    return respond(200, "OK", "text/html", in);
                } catch (IOException missing) {
                    // Fall through to the honest 404 when the bundle itself
                    // is incomplete.
                }
            }
            return respond(404, "Not Found", "text/plain", new ByteArrayInputStream(new byte[0]));
        }
    }

    private WebResourceResponse libraryJson() {
        String url = prefs.getString("library", fallbackLibrary);
        String kept = url.equals(prefs.getString("library.from", "")) ? prefs.getString("library.json", null) : null;
        LibraryFetch fetch = LibraryFetch.start(url, Assets::fetch, (u, body) -> {
            if (u.equals(prefs.getString("library", fallbackLibrary))) {
                prefs.edit().putString("library.json", body).putString("library.from", u).apply();
            }
        });
        long budget = kept == null ? LIBRARY_FIRST_BOOT_BUDGET_MS : LIBRARY_FRESH_BUDGET_MS;
        String body = fetch.bodyAfter(budget);
        if (body == null) {
            IOException error = fetch.error();
            String why = error == null ? "was not ready within " + budget + " ms" : "failed: " + error;
            Native.log("library.json from " + url + " " + why + (kept == null ? "; no kept copy" : "; using the kept copy"));
            body = kept;
        }
        if (body == null) body = "{}";
        if (url.equals("https://app.vannevar.tech/library.json") || url.equals("https://nina.family/library.json")) {
            try {
                org.json.JSONObject config = new org.json.JSONObject(body);
                config.put("relay", relay(BuildConfig.NINA_RELAY_URL, config.optString("relay")));
                body = config.toString();
            } catch (org.json.JSONException malformed) {
                body = "{}";
            }
        }
        return respond(200, "OK", "application/json", new ByteArrayInputStream(body.getBytes(StandardCharsets.UTF_8)));
    }

    /**
     * The network's dial plan (src/dialplan.ts) sits beside library.json
     * on the library's origin. The last good copy answers offline; with
     * none, the page keeps the plan it ships with.
     */
    private WebResourceResponse dialJson() {
        String lib = prefs.getString("library", fallbackLibrary);
        String body = null;
        try {
            String url = new URL(new URL(lib), "/dial.json").toString();
            body = fetch(url);
            prefs.edit().putString("dial.json", body).apply();
        } catch (IOException e) {
            Native.log("dial.json beside " + lib + " failed: " + e + "; using the kept copy");
            body = prefs.getString("dial.json", null);
        }
        if (body == null) return respond(404, "Not Found", "application/json", new ByteArrayInputStream(new byte[0]));
        return respond(200, "OK", "application/json", new ByteArrayInputStream(body.getBytes(StandardCharsets.UTF_8)));
    }

    private static String fetch(String url) throws IOException {
        HttpURLConnection c = (HttpURLConnection) new URL(url).openConnection();
        c.setConnectTimeout(4000);
        c.setReadTimeout(6000);
        c.setUseCaches(false);
        try {
            if (c.getResponseCode() != 200) throw new IOException("HTTP " + c.getResponseCode());
            try (InputStream in = c.getInputStream()) {
                ByteArrayOutputStream out = new ByteArrayOutputStream();
                byte[] buf = new byte[8192];
                for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
                return out.toString("UTF-8");
            }
        } finally {
            c.disconnect();
        }
    }

    // r[impl host.android.bundle]
    static String relay(String base, String original) {
        int query = original.indexOf('?');
        return query < 0 || base.contains("?") ? base : base + original.substring(query);
    }

    // WebResourceRequest.getUrl().getPath() already decoded the path.
    static boolean safePath(String path) {
        return path.startsWith("/") && !path.contains("\\") && !path.contains("\0")
            && !java.util.Arrays.asList(path.split("/")).contains("..");
    }

    static Map<String, String> headers() {
        Map<String, String> h = new HashMap<>();
        h.put("Cross-Origin-Opener-Policy", "same-origin");
        h.put("Cross-Origin-Embedder-Policy", "require-corp");
        h.put("Cache-Control", "no-cache");
        h.put("Access-Control-Allow-Origin", MainActivity.ORIGIN);
        return h;
    }

    private static WebResourceResponse respond(int code, String why, String mime, InputStream in) {
        Map<String, String> h = headers();
        String enc = mime.startsWith("text/") || mime.endsWith("javascript") || mime.endsWith("json") ? "utf-8" : null;
        return new WebResourceResponse(mime, enc, code, why, h, in);
    }

    static String mime(String path) {
        String p = path.toLowerCase();
        int q = p.indexOf('?');
        if (q >= 0) p = p.substring(0, q);
        if (p.endsWith(".html")) return "text/html";
        if (p.endsWith(".js") || p.endsWith(".mjs")) return "text/javascript";
        if (p.endsWith(".css")) return "text/css";
        if (p.endsWith(".json") || p.endsWith(".map")) return "application/json";
        if (p.endsWith(".wasm")) return "application/wasm";
        if (p.endsWith(".gz")) return "application/gzip";
        if (p.endsWith(".svg")) return "image/svg+xml";
        if (p.endsWith(".png")) return "image/png";
        if (p.endsWith(".jpg") || p.endsWith(".jpeg")) return "image/jpeg";
        if (p.endsWith(".webp")) return "image/webp";
        if (p.endsWith(".gif")) return "image/gif";
        if (p.endsWith(".ico")) return "image/x-icon";
        if (p.endsWith(".woff2")) return "font/woff2";
        if (p.endsWith(".woff")) return "font/woff";
        if (p.endsWith(".ttf")) return "font/ttf";
        if (p.endsWith(".otf")) return "font/otf";
        if (p.endsWith(".mp3")) return "audio/mpeg";
        if (p.endsWith(".m4a")) return "audio/mp4";
        if (p.endsWith(".aac")) return "audio/aac";
        if (p.endsWith(".ogg")) return "audio/ogg";
        if (p.endsWith(".wav")) return "audio/wav";
        if (p.endsWith(".mp4")) return "video/mp4";
        if (p.endsWith(".webm")) return "video/webm";
        if (p.endsWith(".txt") || p.endsWith(".md") || p.endsWith(".typ") || p.endsWith(".lina")) return "text/plain";
        return "application/octet-stream";
    }
}
