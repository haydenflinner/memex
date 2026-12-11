package family.nina.app;

import java.io.File;
import java.io.ByteArrayInputStream;
import java.io.ByteArrayOutputStream;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.IOException;
import java.io.InputStream;
import java.security.SecureRandom;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.Properties;
import java.util.Random;
import java.nio.file.Files;

/**
 * The phone's capture journal: Nina Quick's durable queue
 * (`host/quick/src/journal.rs`) for voice. Every capture is written here
 * before the microphone opens. The transcript is checkpointed while the
 * person speaks, and an entry leaves the journal only when the page
 * acknowledges the card it made, after the page saved it to disk. A
 * crash, a dead network or a page that is still booting replays the
 * entry; the page inserts under the entry's key, so a replay answers the
 * first card instead of adding a second one.
 *
 * One entry is one file, `<key>.properties`, replaced atomically
 * (write `.tmp`, fsync, rename). The audio half is `<key>.m4a` beside
 * it. Both live in the app's files dir, never its cache dir: Android may
 * clear a cache under storage pressure, and an unsent memo is not cache.
 * A file that does not parse is moved aside as `.corrupt-<ms>`, never
 * deleted.
 *
 * Plain JDK only (java.io, java.util.Properties), so the journal's unit
 * tests run on a desktop JVM without Android (`host/android/test-journal.sh`).
 */
final class VoiceJournal {
    /** Storage encryption supplied by the Android shell. Desktop tests pass
     * no cipher and keep the legacy plaintext files. Plaintext input must
     * pass through `open` unchanged so upgrades never strand a capture. */
    interface Cipher {
        boolean active();
        boolean sealed(byte[] bytes);
        byte[] seal(byte[] bytes) throws IOException;
        byte[] open(byte[] bytes) throws IOException;
    }

    static final String PAGE = "quick-notes";
    static final String RECORDING = "recording";
    static final String READY = "ready";
    static final long BACKOFF_FIRST_MS = 2_000;
    static final long BACKOFF_MAX_MS = 60_000;

    /** A file that came with a capture: picked, shared or attached. */
    static final class Attachment {
        String file = "";
        String mime = "application/octet-stream";
        String name = "";
        long bytes;
    }

    /** One capture as the journal holds it. */
    static final class Entry {
        String key = "";
        String page = PAGE;
        String state = RECORDING;
        String session = "";
        String transcript = "";
        boolean partial;
        String engine = "";
        String note = "";
        String audio = "";
        long createdMs;
        long journalWrittenMs;
        long stoppedMs;
        long durationMs;
        int attempts;
        long lastAttemptMs;
        final List<Attachment> attachments = new ArrayList<>();

        boolean empty() {
            return transcript.trim().isEmpty() && audio.isEmpty() && attachments.isEmpty();
        }

        long nextAttemptAt() {
            return VoiceJournal.nextAttemptAt(attempts, lastAttemptMs);
        }
    }

    private final File dir;
    private final String session;
    private final Random random;
    private final Cipher cipher;

    /**
     * @param dir     the journal directory, created when absent
     * @param session this process's id; a `recording` entry from another
     *                session was cut off by a crash or a kill
     */
    VoiceJournal(File dir, String session, Random random) {
        this(dir, session, random, null);
    }

    VoiceJournal(File dir, String session, Random random, Cipher cipher) {
        this.dir = dir;
        this.session = session;
        this.random = random;
        this.cipher = cipher;
    }

    VoiceJournal(File dir) {
        this(dir, uuidV7(System.currentTimeMillis(), new SecureRandom()), new SecureRandom());
    }

    VoiceJournal(File dir, Cipher cipher) {
        this(dir, uuidV7(System.currentTimeMillis(), new SecureRandom()), new SecureRandom(), cipher);
    }

    File dir() {
        return dir;
    }

    /** The audio file of capture `key`, beside its entry. */
    File audioFile(String key) {
        return new File(dir, key + ".m4a");
    }

    /** Start a capture: the entry is on disk before this returns. */
    // r[impl durable.intent.first]
    // r[impl durable.key.stable]
    synchronized Entry begin(long now) throws IOException {
        Entry e = new Entry();
        e.key = uuidV7(now, random);
        e.createdMs = now;
        e.session = session;
        e.state = RECORDING;
        save(e);
        e.journalWrittenMs = System.currentTimeMillis();
        save(e);
        return e;
    }

    /** Keep what the recognizer decoded so far, so a crash keeps it too. */
    synchronized void checkpoint(String key, String transcript, boolean partial) throws IOException {
        Entry e = load(key);
        if (e == null || !RECORDING.equals(e.state)) return;
        if (e.transcript.equals(transcript) && e.partial == partial) return;
        e.transcript = transcript == null ? "" : transcript;
        e.partial = partial;
        save(e);
    }

    /**
     * Stop a capture and queue it. A capture with no transcript and no
     * audio is removed and answers null: nothing exists to send.
     */
    synchronized Entry finish(String key, String transcript, boolean partial, String engine,
                              String note, long durationMs, boolean hasAudio, long now) throws IOException {
        Entry e = load(key);
        if (e == null) return null;
        e.transcript = transcript == null ? "" : transcript.trim();
        e.partial = partial;
        e.engine = engine == null ? "" : engine;
        e.note = note == null ? "" : note;
        e.durationMs = durationMs;
        e.stoppedMs = now;
        File audio = audioFile(key);
        if (hasAudio && audio.isFile() && audio.length() > 0) sealFile(audio);
        e.audio = hasAudio && audio.isFile() && audio.length() > 0 ? audio.getName() : "";
        if (!hasAudio && audio.isFile() && !audio.delete()) e.note = join(e.note, "stale audio file kept");
        if (e.empty()) {
            remove(e);
            return null;
        }
        e.state = READY;
        save(e);
        return e;
    }

    /**
     * Copy `in` into the journal directory as a staged file, outside the
     * journal's lock: a large file must not block the recorder. The
     * staged file belongs to no capture until {@link #attach} names it.
     */
    File stage(InputStream in) throws IOException {
        if (!dir.isDirectory() && !dir.mkdirs()) throw new IOException("cannot create " + dir);
        File tmp = new File(dir, "incoming-" + uuidV7(System.currentTimeMillis(), random) + ".tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            byte[] buf = new byte[64 * 1024];
            for (int n; (n = in.read(buf)) > 0; ) out.write(buf, 0, n);
            out.getFD().sync();
        } catch (IOException ex) {
            if (tmp.isFile() && !tmp.delete()) tmp.deleteOnExit();
            throw ex;
        }
        return tmp;
    }

    /**
     * Give a staged file to capture `key` while it is still recording.
     * Answers false when the capture is no longer recording (it was
     * stopped and may already be with the page); the caller then files
     * the file as a capture of its own.
     */
    synchronized boolean attach(String key, File staged, String mime, String name) throws IOException {
        Entry e = load(key);
        if (e == null || !RECORDING.equals(e.state)) return false;
        adopt(e, staged, mime, name);
        save(e);
        return true;
    }

    /**
     * A whole capture at once, ready to send: a share, or files attached
     * while nothing was recording. The entry is written first, as
     * `recording`, so a crash halfway is recovered with the files it
     * already holds.
     */
    synchronized Entry capture(long now, String text, List<File> staged, List<String> mimes,
                               List<String> names, String engine) throws IOException {
        Entry e = begin(now);
        for (int i = 0; i < staged.size(); i++) {
            adopt(e, staged.get(i), mimes.get(i), names.get(i));
            save(e);
        }
        e.transcript = text == null ? "" : text.trim();
        e.engine = engine == null ? "" : engine;
        e.stoppedMs = now;
        if (e.empty()) {
            remove(e);
            return null;
        }
        e.state = READY;
        save(e);
        return e;
    }

    private void adopt(Entry e, File staged, String mime, String name) throws IOException {
        int i = e.attachments.size();
        Attachment a = new Attachment();
        a.mime = mime == null || mime.isEmpty() ? "application/octet-stream" : mime;
        a.name = cleanName(name, a.mime, i);
        a.file = e.key + ".a" + i + "." + extension(a.name, a.mime);
        File to = new File(dir, a.file);
        if (!staged.renameTo(to)) throw new IOException("rename " + staged + " failed");
        sealFile(to);
        a.bytes = to.length();
        e.attachments.add(a);
    }

    File attachmentFile(Attachment a) {
        return new File(dir, a.file);
    }

    /** A display name with no path parts; a made-up one when none came. */
    static String cleanName(String name, String mime, int i) {
        String n = name == null ? "" : name.replaceAll("[\\\\/\\u0000-\\u001f]", "_").trim();
        if (n.isEmpty() || n.equals(".") || n.equals("..")) n = "attachment-" + (i + 1) + "." + extension("", mime);
        return n.length() > 120 ? n.substring(n.length() - 120) : n;
    }

    /** A short lowercase file extension from the name, else the MIME type. */
    static String extension(String name, String mime) {
        int dot = name == null ? -1 : name.lastIndexOf('.');
        if (dot >= 0 && dot < name.length() - 1) {
            String ext = name.substring(dot + 1).toLowerCase(java.util.Locale.ROOT);
            if (ext.matches("[a-z0-9]{1,8}")) return ext;
        }
        String m = mime == null ? "" : mime.toLowerCase(java.util.Locale.ROOT);
        int slash = m.indexOf('/');
        String sub = slash >= 0 ? m.substring(slash + 1) : "";
        int plus = sub.indexOf('+');
        if (plus >= 0) sub = sub.substring(0, plus);
        sub = sub.replace("jpeg", "jpg").replace("plain", "txt").replace("quicktime", "mov");
        return sub.matches("[a-z0-9]{1,8}") ? sub : "bin";
    }

    /**
     * Entries due for delivery now, oldest first. A `recording` entry
     * from another session is recovered first: its checkpointed
     * transcript is queued, and its audio, an MPEG-4 file that never
     * got its index because the recorder never stopped, is dropped with
     * a note saying so.
     */
    // r[impl durable.recover.first]
    // r[impl durable.recover.order]
    synchronized List<Entry> due(long now) {
        sweepStaged(now);
        List<Entry> out = new ArrayList<>();
        for (Entry e : all()) {
            if (RECORDING.equals(e.state)) {
                if (session.equals(e.session)) continue;
                recover(e, now);
                if (!READY.equals(e.state)) continue;
            }
            if (READY.equals(e.state) && e.nextAttemptAt() <= now) out.add(e);
        }
        return out;
    }

    /** The page has the entry; until it acknowledges, back off. */
    synchronized void handed(String key, long now) throws IOException {
        Entry e = load(key);
        if (e == null) return;
        e.attempts += 1;
        e.lastAttemptMs = now;
        save(e);
    }

    /**
     * The page saved the card(s) for `key`. Remove the entry and its
     * audio, and keep a metadata-only receipt of the newest delivery.
     * Answers false for a key the journal does not hold (a repeated ack).
     */
    // r[impl durable.intent.outcome]
    synchronized boolean ack(String key, String receipt, long now) throws IOException {
        Entry e = load(key);
        if (e == null) return false;
        Properties last = new Properties();
        last.setProperty("key", e.key);
        last.setProperty("createdMs", Long.toString(e.createdMs));
        last.setProperty("ackedMs", Long.toString(now));
        last.setProperty("attempts", Long.toString(e.attempts));
        last.setProperty("words", Integer.toString(words(e.transcript)));
        last.setProperty("audio", Boolean.toString(!e.audio.isEmpty()));
        last.setProperty("attachments", Integer.toString(e.attachments.size()));
        last.setProperty("receipt", receipt == null ? "" : receipt);
        write(new File(dir, "last-delivered.properties"), last);
        remove(e);
        return true;
    }

    /** The newest acknowledged delivery's receipt, or null. */
    synchronized Properties lastDelivered() {
        File f = new File(dir, "last-delivered.properties");
        if (!f.isFile()) return null;
        try {
            Properties p = new Properties();
            p.load(new ByteArrayInputStream(openBytes(Files.readAllBytes(f.toPath()))));
            return p;
        } catch (IOException ex) {
            return null;
        }
    }

    /** Captures not yet acknowledged, including one still recording. */
    synchronized int pending() {
        return all().size();
    }

    synchronized Entry get(String key) {
        return load(key);
    }

    /** Every parsable entry, ordered by key (UUIDv7 keys sort by time). */
    synchronized List<Entry> all() {
        List<Entry> out = new ArrayList<>();
        File[] files = dir.listFiles();
        if (files == null) return out;
        for (File f : files) {
            String name = f.getName();
            if (!name.endsWith(".properties") || name.equals("last-delivered.properties")) continue;
            Entry e = read(f);
            if (e != null) out.add(e);
        }
        Collections.sort(out, (a, b) -> a.createdMs != b.createdMs ? Long.compare(a.createdMs, b.createdMs) : a.key.compareTo(b.key));
        return out;
    }

    /** The delivery schedule: now, then 2 s, 4 s, … up to a minute. */
    static long nextAttemptAt(int attempts, long lastAttemptMs) {
        if (attempts <= 0) return 0;
        long wait = BACKOFF_FIRST_MS << Math.min(attempts - 1, 5);
        return lastAttemptMs + Math.min(BACKOFF_MAX_MS, wait);
    }

    /**
     * A UUIDv7: 48 bits of Unix milliseconds, then random bits, with the
     * version and variant set. Keys sort roughly by creation time, the
     * same key shape Nina Quick uses.
     */
    static String uuidV7(long ms, Random r) {
        long hi = (ms & 0xFFFF_FFFF_FFFFL) << 16;
        hi |= 0x7000L | (r.nextInt() & 0x0FFF);
        long lo = (r.nextLong() & 0x3FFF_FFFF_FFFF_FFFFL) | 0x8000_0000_0000_0000L;
        String h = String.format("%016x", hi);
        String l = String.format("%016x", lo);
        return h.substring(0, 8) + "-" + h.substring(8, 12) + "-" + h.substring(12, 16) + "-"
            + l.substring(0, 4) + "-" + l.substring(4, 16);
    }

    static int words(String s) {
        String t = s == null ? "" : s.trim();
        return t.isEmpty() ? 0 : t.split("\\s+").length;
    }

    /** A staged file no capture adopted within an hour was left by a crash. */
    private void sweepStaged(long now) {
        File[] files = dir.listFiles((d, n) -> n.startsWith("incoming-") && n.endsWith(".tmp"));
        if (files == null) return;
        for (File f : files) {
            if (now - f.lastModified() > 3_600_000L && !f.delete()) f.deleteOnExit();
        }
    }

    // ---- storage

    private void recover(Entry e, long now) {
        File audio = audioFile(e.key);
        if (audio.isFile() && !audio.delete()) e.note = join(e.note, "unplayable audio file kept");
        e.audio = "";
        e.note = join(e.note, "recovered: the app stopped while recording; audio lost, transcript kept up to the last checkpoint, attachments kept");
        e.stoppedMs = now;
        try {
            if (e.empty()) {
                remove(e);
                e.state = "gone";
                return;
            }
            e.state = READY;
            save(e);
        } catch (IOException ex) {
            e.state = RECORDING;
        }
    }

    private Entry load(String key) {
        if (!safeKey(key)) return null;
        File f = new File(dir, key + ".properties");
        return f.isFile() ? read(f) : null;
    }

    private Entry read(File f) {
        Properties p = new Properties();
        try {
            p.load(new ByteArrayInputStream(openBytes(Files.readAllBytes(f.toPath()))));
            Entry e = new Entry();
            e.key = p.getProperty("key", "");
            if (!safeKey(e.key) || !f.getName().equals(e.key + ".properties")) throw new IOException("key does not match its file");
            e.page = p.getProperty("page", PAGE);
            e.state = p.getProperty("state", RECORDING);
            e.session = p.getProperty("session", "");
            e.transcript = p.getProperty("transcript", "");
            e.partial = Boolean.parseBoolean(p.getProperty("partial", "false"));
            e.engine = p.getProperty("engine", "");
            e.note = p.getProperty("note", "");
            e.audio = p.getProperty("audio", "");
            e.createdMs = Long.parseLong(p.getProperty("createdMs", "0"));
            e.journalWrittenMs = Long.parseLong(p.getProperty("journalWrittenMs", "0"));
            e.stoppedMs = Long.parseLong(p.getProperty("stoppedMs", "0"));
            e.durationMs = Long.parseLong(p.getProperty("durationMs", "0"));
            e.attempts = Integer.parseInt(p.getProperty("attempts", "0"));
            e.lastAttemptMs = Long.parseLong(p.getProperty("lastAttemptMs", "0"));
            int n = Integer.parseInt(p.getProperty("attachments", "0"));
            for (int i = 0; i < n; i++) {
                Attachment a = new Attachment();
                a.file = p.getProperty("attachment." + i + ".file", "");
                if (!a.file.startsWith(e.key + ".a" + i + ".") || a.file.contains("/")) throw new IOException("attachment file does not belong to its entry");
                a.mime = p.getProperty("attachment." + i + ".mime", a.mime);
                a.name = p.getProperty("attachment." + i + ".name", "");
                a.bytes = Long.parseLong(p.getProperty("attachment." + i + ".bytes", "0"));
                e.attachments.add(a);
            }
            return e;
        } catch (IOException | RuntimeException ex) {
            // r[impl durable.intent.keep]
            File aside = new File(dir, f.getName() + ".corrupt-" + System.currentTimeMillis());
            if (!f.renameTo(aside)) return null;
            return null;
        }
    }

    private void save(Entry e) throws IOException {
        Properties p = new Properties();
        p.setProperty("key", e.key);
        p.setProperty("page", e.page);
        p.setProperty("state", e.state);
        p.setProperty("session", e.session);
        p.setProperty("transcript", e.transcript);
        p.setProperty("partial", Boolean.toString(e.partial));
        p.setProperty("engine", e.engine);
        p.setProperty("note", e.note);
        p.setProperty("audio", e.audio);
        p.setProperty("createdMs", Long.toString(e.createdMs));
        p.setProperty("journalWrittenMs", Long.toString(e.journalWrittenMs));
        p.setProperty("stoppedMs", Long.toString(e.stoppedMs));
        p.setProperty("durationMs", Long.toString(e.durationMs));
        p.setProperty("attempts", Integer.toString(e.attempts));
        p.setProperty("lastAttemptMs", Long.toString(e.lastAttemptMs));
        p.setProperty("attachments", Integer.toString(e.attachments.size()));
        for (int i = 0; i < e.attachments.size(); i++) {
            Attachment a = e.attachments.get(i);
            p.setProperty("attachment." + i + ".file", a.file);
            p.setProperty("attachment." + i + ".mime", a.mime);
            p.setProperty("attachment." + i + ".name", a.name);
            p.setProperty("attachment." + i + ".bytes", Long.toString(a.bytes));
        }
        write(new File(dir, e.key + ".properties"), p);
    }

    private void write(File to, Properties p) throws IOException {
        if (!dir.isDirectory() && !dir.mkdirs()) throw new IOException("cannot create " + dir);
        ByteArrayOutputStream plain = new ByteArrayOutputStream();
        p.store(plain, null);
        byte[] bytes = sealBytes(plain.toByteArray());
        File tmp = new File(dir, to.getName() + ".tmp");
        try (FileOutputStream out = new FileOutputStream(tmp)) {
            out.write(bytes);
            out.getFD().sync();
        }
        if (!tmp.renameTo(to)) throw new IOException("rename " + tmp + " failed");
    }

    private byte[] sealBytes(byte[] bytes) throws IOException {
        return cipher != null && cipher.active() && !cipher.sealed(bytes) ? cipher.seal(bytes) : bytes;
    }

    private byte[] openBytes(byte[] bytes) throws IOException {
        return cipher != null ? cipher.open(bytes) : bytes;
    }

    private void sealFile(File f) throws IOException {
        if (cipher == null || !cipher.active() || !f.isFile()) return;
        byte[] bytes = Files.readAllBytes(f.toPath());
        if (cipher.sealed(bytes)) return;
        Files.write(f.toPath(), cipher.seal(bytes));
    }

    private void remove(Entry e) throws IOException {
        File audio = audioFile(e.key);
        if (audio.isFile() && !audio.delete()) throw new IOException("delete " + audio + " failed");
        File[] parts = dir.listFiles((d, n) -> n.startsWith(e.key + ".a"));
        if (parts != null) {
            for (File part : parts) if (!part.delete()) throw new IOException("delete " + part + " failed");
        }
        File f = new File(dir, e.key + ".properties");
        if (f.isFile() && !f.delete()) throw new IOException("delete " + f + " failed");
    }

    /** Keys name files: hex digits and dashes only, no path parts. */
    static boolean safeKey(String key) {
        if (key == null || key.isEmpty() || key.length() > 64) return false;
        for (int i = 0; i < key.length(); i++) {
            char c = key.charAt(i);
            if (!(c == '-' || (c >= '0' && c <= '9') || (c >= 'a' && c <= 'f'))) return false;
        }
        return true;
    }

    private static String join(String a, String b) {
        if (a == null || a.isEmpty()) return b;
        return a + "; " + b;
    }
}
