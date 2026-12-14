package family.nina.app;

import java.io.ByteArrayOutputStream;
import java.nio.ByteBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.CodingErrorAction;
import java.nio.charset.StandardCharsets;
import java.util.Locale;

/**
 * Nina links: shared ticket text and incoming Android intent URLs. Plain
 * JDK, so the tests run on a desktop JVM (`host/android/test-journal.sh`).
 */
final class Links {
    private static final char[] HEX = "0123456789ABCDEF".toCharArray();

    private Links() {}

    // r[impl host.android.files]
    static boolean document(String scheme, String name) {
        return "content".equals(scheme) && name != null && name.endsWith(".memex") && !name.contains("/");
    }

    static String route(String scheme, String host, String path, String fragment) {
        if ("memex".equals(scheme)) {
            if ("dial".equals(host) && path != null && path.matches("/[0-9]+")) return "#/dial" + path;
            if (host != null && !host.isEmpty()) {
                String page = host + (path == null ? "" : path);
                if (host.startsWith("~")) path = "/" + page;
                else if (fragment == null) {
                    String decoded = decodeComponent(page);
                    return decoded == null ? "" : "#/" + encodeComponent(decoded);
                }
            }
        } else if (!"https".equals(scheme) || !("app.vannevar.tech".equals(host) || "nina.family".equals(host))) {
            return "";
        }
        if (path != null && path.matches("/dial/[0-9]+")) return "#" + path;
        return requestFragment(null, path, fragment);
    }

    /**
     * `#t=…` when `text` is exactly one Nina link carrying a ticket (a
     * pairing, keycard or page-share link), else null. Any host: the
     * person's library may live somewhere other than nina.family, and the
     * ticket alone is the secret. A share from Chrome is the way a browser
     * session hands its person to the app, so a ticket is opened, never
     * filed as a note in a synced page.
     */
    static String ticketFragment(String text) {
        String t = text == null ? "" : text.trim();
        if (t.isEmpty() || t.contains(" ") || t.contains("\n")) return null;
        if (!(t.startsWith("https://") || t.startsWith("http://"))) return null;
        int at = t.indexOf("#t=");
        if (at < 0) return null;
        String frag = t.substring(at);
        return frag.matches("#t=[A-Za-z0-9_.~%+/=-]+") ? frag : null;
    }

    /**
     * Request fragment (`#/page…`, `#/~handle`, `#t=…`, `#dial=…`, or `""`)
     * for an incoming Android intent's `hash` extra and data URI path/fragment.
     *
     * Mirrors `requestOf` in `host/web/src/addr.ts`: tilde-path page links
     * (`/~nina/games/pong`, `/~nina/games/pong#@1,2,1`, `/~alice`) become
     * `#/nina%2Fgames%2Fpong…` or `#/~alice` so the WebView (served from
     * `/index.html`) opens the named page or handle.
     */
    static String requestFragment(String hashExtra, String encodedPath, String encodedFragment) {
        if (hashExtra != null && !hashExtra.isEmpty()) {
            return hashExtra.startsWith("#") ? hashExtra : "#" + hashExtra;
        }
        String hash = (encodedFragment == null || encodedFragment.isEmpty()) ? "" : "#" + encodedFragment;
        if (hash.startsWith("#/") || hash.startsWith("#t=")
            || hash.equals("#calls") || hash.startsWith("#dial=")
            || hash.toLowerCase(Locale.ROOT).startsWith("#claim=")) {
            return hash;
        }
        String name = nameOfPath(encodedPath);
        if (name.isEmpty()) return hash;
        String rest = "";
        if (hash.length() > 1) {
            char c = hash.charAt(1);
            if (c == '@' || c == '!' || c == '~' || c == '?') rest = hash.substring(1);
        }
        return "#/" + encodeComponent(name) + rest;
    }

    private static String nameOfPath(String encodedPath) {
        if (encodedPath == null || !encodedPath.startsWith("/")) return "";
        int end = encodedPath.length();
        while (end > 1 && encodedPath.charAt(end - 1) == '/') end--;
        String rel = encodedPath.substring(1, end);
        if (rel.isEmpty() || rel.equals("index.html")) return "";
        String[] rawParts = rel.split("/", -1);
        String[] parts = new String[rawParts.length];
        for (int i = 0; i < rawParts.length; i++) {
            String decoded = decodeComponent(rawParts[i]);
            if (decoded == null) return "";
            parts[i] = decoded;
        }
        String handle;
        if (parts[0].startsWith("~")) {
            handle = parts[0].substring(1).toLowerCase(Locale.ROOT);
        } else {
            // Narrow legacy owner-prefixed links from before the /~<handle>
            // cutover, matching Caddy's @legacy_nina and @legacy_vannevar.
            String low = parts[0].toLowerCase(Locale.ROOT);
            if (!low.equals("nina") && !low.equals("vannevar")) return "";
            handle = low;
        }
        if (parts.length == 1) {
            String bare = "~" + handle;
            return pathable(bare) ? bare : "";
        }
        StringBuilder name = new StringBuilder(handle);
        for (int i = 1; i < parts.length; i++) {
            name.append('/').append(parts[i]);
        }
        String out = name.toString();
        return pathable(out) ? out : "";
    }

    private static boolean handleOk(String h) {
        if (h.isEmpty() || h.length() > 48) return false;
        int first = h.codePointAt(0);
        if (!Character.isLetterOrDigit(first)) return false;
        for (int i = 0; i < h.length(); i++) {
            char c = h.charAt(i);
            if (Character.isWhitespace(c) || c == '@' || c == '!' || c == '~' || c == '?' || c == '#' || c == '%' || c == '\\' || c == '/') {
                return false;
            }
        }
        return true;
    }

    private static boolean pathable(String name) {
        if (name.isEmpty() || name.length() > 512) return false;
        if (name.startsWith("~")) {
            return handleOk(name.substring(1));
        }
        for (int i = 0; i < name.length(); i++) {
            char c = name.charAt(i);
            if (c == '@' || c == '!' || c == '~' || c == '?' || c == '#' || c == '%' || c == '\\') return false;
        }
        String[] parts = name.split("/", -1);
        if (parts.length < 2 || !handleOk(parts[0])) return false;
        for (int i = 1; i < parts.length; i++) {
            String p = parts[i];
            if (p.isEmpty() || p.equals(".") || p.equals("..")) return false;
            if (Character.isWhitespace(p.charAt(0)) || Character.isWhitespace(p.charAt(p.length() - 1))) return false;
        }
        return !parts[parts.length - 1].contains(".");
    }

    private static String decodeComponent(String s) {
        ByteArrayOutputStream out = new ByteArrayOutputStream(s.length());
        for (int i = 0; i < s.length(); i++) {
            char c = s.charAt(i);
            if (c == '%') {
                if (i + 2 >= s.length()) return null;
                int hi = Character.digit(s.charAt(i + 1), 16);
                int lo = Character.digit(s.charAt(i + 2), 16);
                if (hi < 0 || lo < 0) return null;
                out.write((hi << 4) | lo);
                i += 2;
            } else if (c < 0x80) {
                out.write(c);
            } else {
                int end = i + 1;
                if (Character.isHighSurrogate(c) && end < s.length() && Character.isLowSurrogate(s.charAt(end))) {
                    end++;
                }
                byte[] utf8 = s.substring(i, end).getBytes(StandardCharsets.UTF_8);
                out.write(utf8, 0, utf8.length);
                i = end - 1;
            }
        }
        try {
            return StandardCharsets.UTF_8.newDecoder()
                .onMalformedInput(CodingErrorAction.REPORT)
                .onUnmappableCharacter(CodingErrorAction.REPORT)
                .decode(ByteBuffer.wrap(out.toByteArray()))
                .toString();
        } catch (CharacterCodingException e) {
            return null;
        }
    }

    private static String encodeComponent(String s) {
        byte[] bytes = s.getBytes(StandardCharsets.UTF_8);
        StringBuilder out = new StringBuilder(bytes.length);
        for (byte b : bytes) {
            int v = b & 0xFF;
            if ((v >= 'A' && v <= 'Z') || (v >= 'a' && v <= 'z') || (v >= '0' && v <= '9')
                || v == '-' || v == '_' || v == '.' || v == '!' || v == '~'
                || v == '*' || v == '\'' || v == '(' || v == ')') {
                out.append((char) v);
            } else {
                out.append('%').append(HEX[v >>> 4]).append(HEX[v & 0x0F]);
            }
        }
        return out.toString();
    }
}
