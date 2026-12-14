package family.nina.app;

import android.content.Context;
import android.content.Intent;
import android.net.Uri;
import androidx.documentfile.provider.DocumentFile;
import org.json.JSONArray;
import org.json.JSONObject;
import java.io.*;
import java.nio.charset.StandardCharsets;
import java.util.*;
import java.util.regex.Pattern;

// r[impl host.android.projectfs]
// Confine provider calls and revision changes to one executor. Only the
// picker and incoming file intents can supply a URI.
final class ProjectFiles {
    private final Context context;
    private DocumentFile pending, root;
    private Map<String, DocumentFile> files = new TreeMap<>();
    private String session, page, revision, open;
    private byte[] original;
    private int generation;
    private long next;

    ProjectFiles(Context context) { this.context = context; }

    void restore() {
        String tree = context.getSharedPreferences("nina", 0).getString("tree", null);
        if (tree != null) {
            try { pending = DocumentFile.fromTreeUri(context, Uri.parse(tree)); }
            catch (RuntimeException revoked) { forget(); }
        }
    }

    void select(Uri uri, boolean tree) throws IOException {
        if (!"content".equals(uri.getScheme())) throw new IOException("Choose a document.");
        if (tree) {
            context.getContentResolver().takePersistableUriPermission(uri,
                Intent.FLAG_GRANT_READ_URI_PERMISSION | Intent.FLAG_GRANT_WRITE_URI_PERMISSION);
            pending = DocumentFile.fromTreeUri(context, uri);
        } else {
            DocumentFile file = DocumentFile.fromSingleUri(context, uri);
            if (file != null && Links.document(uri.getScheme(), file.getName())) pending = file;
            else throw new IOException("Choose a .memex file.");
        }
    }

    private void forget() {
        context.getSharedPreferences("nina", 0).edit().remove("tree").apply();
    }

    static boolean allowed(String path) {
        for (String part : path.split("/", -1)) {
            if (part.isEmpty() || part.startsWith(".") || part.contains("\\") || part.indexOf(0) >= 0
                    || part.equals("target") || part.equals("node_modules") || part.equals("dist")) return false;
        }
        return true;
    }

    static boolean ignored(String path, List<String> rules) {
        boolean skip = false;
        for (String line : rules) {
            boolean include = line.startsWith("!");
            String glob = include ? line.substring(1) : line;
            String regex = Pattern.quote(glob).replace("**", "\0").replace("*", "\\E[^/]*\\Q")
                .replace("\0", "\\E.*\\Q").replace("?", "\\E[^/]\\Q");
            if ((glob.contains("/") ? "/" + path : path.substring(path.lastIndexOf('/') + 1)).matches(regex))
                skip = !include;
        }
        return skip;
    }

    private void scan(DocumentFile dir, String prefix, List<String> inherited, Map<String, DocumentFile> index) throws Exception {
        if (prefix.split("/").length > 64) throw new IOException("Folder nesting is too deep.");
        List<String> rules = new ArrayList<>(inherited);
        DocumentFile[] children = dir.listFiles();
        for (DocumentFile child : children) {
            if (!".gitignore".equals(child.getName())) continue;
            for (String raw : text(bytes(child)).split("\n")) {
                String pattern = raw.trim();
                if (pattern.startsWith("#") || pattern.isEmpty()) continue;
                boolean include = pattern.startsWith("!");
                if (include) pattern = pattern.substring(1);
                pattern = pattern.replaceFirst("/+$", "");
                if (pattern.contains("/")) pattern = "/" + prefix + pattern.replaceFirst("^/", "");
                rules.add((include ? "!" : "") + pattern);
            }
        }
        for (DocumentFile child : children) {
            String name = child.getName();
            if (name == null || name.contains("/") || !allowed(name)) continue;
            String path = prefix + name;
            if (ignored(path, rules)) continue;
            if (child.isDirectory()) scan(child, path + "/", rules, index);
            else if (name.endsWith(".memex") || name.endsWith(".lina")) {
                if (index.put(path, child) != null) throw new IOException("Duplicate project path.");
            }
        }
    }

    private byte[] bytes(DocumentFile file) throws IOException {
        try (InputStream in = context.getContentResolver().openInputStream(file.getUri())) {
            if (in == null) throw new IOException("File unavailable.");
            ByteArrayOutputStream out = new ByteArrayOutputStream();
            byte[] block = new byte[32768];
            int n;
            while ((n = in.read(block)) != -1) {
                if (out.size() + n > 16 * 1024 * 1024) throw new IOException("File exceeds 16 MiB.");
                out.write(block, 0, n);
            }
            return out.toByteArray();
        }
    }

    private static String text(byte[] bytes) throws IOException {
        return StandardCharsets.UTF_8.newDecoder().decode(java.nio.ByteBuffer.wrap(bytes)).toString();
    }

    private static String token() { return UUID.randomUUID().toString(); }

    private void refresh() throws Exception {
        Map<String, DocumentFile> index = new TreeMap<>();
        if (root.isDirectory()) scan(root, "", Collections.emptyList(), index);
        else {
            String name = root.getName();
            if (!Links.document("content", name) || !allowed(name)) throw new IOException("File unavailable.");
            index.put(name, root);
        }
        if (!index.keySet().equals(files.keySet()) || generation == 0) generation++;
        files = index;
        next = android.os.SystemClock.elapsedRealtime() + 8000;
    }

    Object request(JSONObject args) throws Exception {
        String op = args.getString("op");
        switch (op) {
            case "userEvent": return event(args);
            case "cancel": pending = null; return null;
            case "close": root = pending = null; files.clear(); original = null; forget(); return null;
            case "activate":
                if (pending == null) throw new IOException("Choose a folder.");
                root = pending;
                pending = null;
                session = token();
                generation = 0;
                page = revision = open = null;
                original = null;
                refresh();
                if (root.isDirectory()) context.getSharedPreferences("nina", 0).edit()
                    .putString("tree", root.getUri().toString()).apply();
                else { forget(); open = root.getName(); }
                return null;
            case "poll":
            case "watch":
            case "list":
                if (pending != null || root == null) return new JSONObject().put("pending", pending != null);
                if (android.os.SystemClock.elapsedRealtime() >= next || op.equals("list")) refresh();
                JSONObject result = new JSONObject().put("session", session).put("generation", generation)
                    .put("label", root.getName()).put("open", open);
                open = null;
                if (!session.equals(args.optString("session")) || args.optInt("generation") != generation || op.equals("list")) {
                    JSONArray paths = new JSONArray();
                    for (String name : files.keySet()) if (name.endsWith(".memex")) paths.put(name);
                    result.put("paths", paths);
                }
                if (page != null) {
                    DocumentFile current = files.get(page);
                    byte[] now = null;
                    try { if (current != null) now = bytes(current); }
                    catch (IOException | SecurityException gone) { next = 0; }
                    result.put("changed", !Arrays.equals(now, original)).put("gone", now == null);
                }
                return result;
        }
        if (root == null || !session.equals(args.optString("session"))) throw new IOException("Project changed.");
        String path = args.getString("path");
        if (!allowed(path)) throw new IOException("Invalid path.");
        DocumentFile file = files.get(path);
        if (op.equals("module")) return file == null ? null : text(bytes(file));
        if (file == null || !path.endsWith(".memex")) throw new IOException("Choose an indexed page.");
        if (op.equals("read")) {
            original = bytes(file);
            page = path;
            revision = token();
            return new JSONObject().put("text", text(original)).put("revision", revision);
        }
        if (!path.equals(page) || !revision.equals(args.optString("revision"))) throw new IOException("Reopen the page.");
        if (op.equals("delete")) {
            unchanged(file);
            if (!file.delete()) throw new IOException("Delete failed.");
            files.remove(path);
            generation++;
            page = revision = null;
            return null;
        }
        if (!(op.equals("save") || op.equals("write"))) throw new IOException("Unknown operation.");
        byte[] data = args.getString("text").getBytes(StandardCharsets.UTF_8);
        DocumentFile parent = file.getParentFile();
        if (parent == null) throw new IOException("Open the containing folder to save safely.");
        String name = path.substring(path.lastIndexOf('/') + 1);
        DocumentFile temp = parent.createFile("application/octet-stream", ".memex-" + token());
        if (temp == null) throw new IOException("Cannot create a temporary file.");
        boolean committed = false;
        try {
            try (OutputStream out = context.getContentResolver().openOutputStream(temp.getUri(), "wt")) {
                if (out == null) throw new IOException("Cannot write.");
                out.write(data);
            }
            if (!Arrays.equals(data, bytes(temp))) throw new IOException("Incomplete write.");
            DocumentFile current = parent.findFile(name);
            if (current == null || !current.getUri().equals(file.getUri())) throw new IOException("File moved.");
            unchanged(file);
            replace(file::renameTo, n -> temp.renameTo(n) && n.equals(temp.getName()), name);
            committed = true;
            files.put(path, temp);
            original = data;
            revision = token();
            file.delete();
            return new JSONObject().put("revision", revision);
        } finally {
            if (!committed) temp.delete();
        }
    }

    private void unchanged(DocumentFile file) throws IOException {
        if (!Arrays.equals(original, bytes(file))) throw new IOException("File changed. Copy edits before reloading.");
    }

    interface Rename { boolean to(String name); }

    // SAF has no cross-provider replace primitive. Keep the previous bytes
    // under a recovery name until the staged document takes the page name.
    static void replace(Rename old, Rename staged, String name) throws IOException {
        String backup = ".backup-" + token();
        if (!old.to(backup)) throw new IOException("Provider cannot rename this file.");
        boolean installed = false;
        try {
            installed = staged.to(name);
            if (!installed) throw new IOException("Cannot install the new page.");
        } finally {
            if (!installed && !old.to(name)) throw new IOException("Recover the previous page from " + backup);
        }
    }

    private String event(JSONObject args) throws Exception {
        String name = "user-event.jsonl";
        JSONObject event = args.optJSONObject("event");
        if (event != null) {
            if (!event.getString("id").matches("[a-zA-Z0-9_-]{1,128}")
                    || !event.getString("kind").matches("ask|ack|status|done|error")) throw new IOException("Invalid event.");
            try (FileOutputStream out = context.openFileOutput(name, Context.MODE_PRIVATE | Context.MODE_APPEND)) {
                android.system.Os.fchmod(out.getFD(), 0600);
                out.write((event + "\n").getBytes(StandardCharsets.UTF_8));
            }
            return "";
        }
        File file = context.getFileStreamPath(name);
        if (!file.exists()) return "";
        try (RandomAccessFile in = new RandomAccessFile(file, "r")) {
            in.seek(Math.max(0, Math.min(in.length(), args.optLong("offset"))));
            byte[] data = new byte[(int) Math.min(8 * 1024 * 1024, in.length() - in.getFilePointer())];
            in.readFully(data);
            int end = data.length;
            while (end > 0 && data[end - 1] != '\n') end--;
            return new String(data, 0, end, StandardCharsets.UTF_8);
        }
    }
}
