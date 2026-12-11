package family.nina.app;

import java.io.File;
import java.io.FileOutputStream;
import java.io.IOException;
import java.nio.file.Files;
import java.util.List;
import java.util.Properties;
import java.util.Random;

/**
 * The capture journal's contract, on a desktop JVM. Run with
 * `host/android/test-journal.sh`. Each case is one claim from
 * VoiceJournal's doc comment: written before the mic opens, checkpointed
 * while speaking, kept until acknowledged, replayed with backoff,
 * recovered after a kill, never deleted when unreadable.
 */
public final class VoiceJournalTest {
    private static int passed;

    public static void main(String[] args) throws Exception {
        beginWritesBeforeAnythingElse();
        checkpointSurvivesAKill();
        finishQueuesAndAckRemoves();
        emptyCaptureLeavesNothing();
        replayBacksOffUntilAck();
        repeatedAckIsHarmless();
        recoveredEntryKeepsTranscriptDropsAudio();
        recoveredEmptyEntryIsRemoved();
        currentSessionRecordingIsNotDelivered();
        corruptFileIsMovedAsideNotDeleted();
        keysAreV7AndSortByTime();
        unsafeKeysNeverNameFiles();
        transcriptRoundTripsUnicodeAndNewlines();
        shareIsOneReadyCaptureWithItsFiles();
        attachWhileRecordingJoinsTheCapture();
        attachAfterStopIsRefused();
        filesAloneAreACapture();
        recoveryKeepsAttachments();
        ackRemovesAttachments();
        namesAndExtensionsAreSafe();
        staleStagedFilesAreSwept();
        System.out.println("VoiceJournalTest: " + passed + " cases passed");
    }

    private static File fresh() throws IOException {
        return Files.createTempDirectory("voice-journal").toFile();
    }

    private static VoiceJournal journal(File dir, String session) {
        return new VoiceJournal(dir, session, new Random(7));
    }

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
    }

    private static void pass(String name) {
        passed++;
        System.out.println("ok " + name);
    }

    // r[verify durable.intent.first]
    static void beginWritesBeforeAnythingElse() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        check(new File(dir, e.key + ".properties").isFile(), "entry file exists after begin");
        check(VoiceJournal.RECORDING.equals(j.get(e.key).state), "state is recording");
        check(j.get(e.key).journalWrittenMs > 0, "journal write is stamped");
        check(j.pending() == 1, "one pending");
        pass("beginWritesBeforeAnythingElse");
    }

    static void checkpointSurvivesAKill() throws Exception {
        File dir = fresh();
        VoiceJournal a = journal(dir, "s1");
        VoiceJournal.Entry e = a.begin(1_000);
        a.checkpoint(e.key, "buy milk and", true);
        // a new process reads the same directory
        VoiceJournal b = journal(dir, "s2");
        check("buy milk and".equals(b.get(e.key).transcript), "checkpointed transcript on disk");
        check(b.get(e.key).partial, "partial flag kept");
        pass("checkpointSurvivesAKill");
    }

    static void finishQueuesAndAckRemoves() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        try (FileOutputStream out = new FileOutputStream(j.audioFile(e.key))) {
            out.write(new byte[]{1, 2, 3});
        }
        VoiceJournal.Entry done = j.finish(e.key, " buy milk ", false, "on-device", "", 2_000, true, 3_000);
        check(done != null && VoiceJournal.READY.equals(done.state), "ready after finish");
        check("buy milk".equals(done.transcript), "transcript trimmed");
        check(done.audio.equals(e.key + ".m4a"), "audio named");
        List<VoiceJournal.Entry> due = j.due(3_000);
        check(due.size() == 1 && due.get(0).key.equals(e.key), "due right away");
        check(j.ack(e.key, "{\"note\":\"abc\"}", 4_000), "ack accepted");
        check(j.pending() == 0, "nothing pending after ack");
        check(!j.audioFile(e.key).exists(), "audio removed after ack");
        Properties last = j.lastDelivered();
        check(last != null && e.key.equals(last.getProperty("key")), "last receipt kept");
        check("2".equals(last.getProperty("words")), "receipt counts words, not text");
        check(!last.containsKey("transcript"), "receipt is metadata only");
        pass("finishQueuesAndAckRemoves");
    }

    static void emptyCaptureLeavesNothing() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        check(j.finish(e.key, "  ", false, "on-device", "no speech heard", 900, false, 2_000) == null, "empty capture answers null");
        check(j.pending() == 0, "empty capture removed");
        pass("emptyCaptureLeavesNothing");
    }

    static void replayBacksOffUntilAck() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        j.finish(e.key, "hello", false, "system", "", 500, false, 2_000);
        j.handed(e.key, 2_000);
        check(j.due(2_500).isEmpty(), "not due inside the first 2 s");
        check(j.due(4_000).size() == 1, "due again after 2 s");
        j.handed(e.key, 4_000);
        check(j.due(7_999).isEmpty(), "second wait is 4 s");
        check(j.due(8_000).size() == 1, "due after 4 s");
        check(VoiceJournal.nextAttemptAt(20, 0) == VoiceJournal.BACKOFF_MAX_MS, "backoff caps at a minute");
        check(VoiceJournal.nextAttemptAt(0, 99) == 0, "never handed is due now");
        // a restart keeps the attempt count
        VoiceJournal again = journal(dir, "s2");
        check(again.get(e.key).attempts == 2, "attempts survive a restart");
        pass("replayBacksOffUntilAck");
    }

    static void repeatedAckIsHarmless() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        j.finish(e.key, "once", false, "system", "", 500, false, 2_000);
        check(j.ack(e.key, "{}", 3_000), "first ack");
        check(!j.ack(e.key, "{}", 3_100), "second ack answers false");
        check(!j.ack("../../etc", "{}", 3_200), "a bad key is refused");
        pass("repeatedAckIsHarmless");
    }

    // r[verify durable.recover.first]
    static void recoveredEntryKeepsTranscriptDropsAudio() throws Exception {
        File dir = fresh();
        VoiceJournal killed = journal(dir, "old");
        VoiceJournal.Entry e = killed.begin(1_000);
        killed.checkpoint(e.key, "the part I said before the crash", true);
        try (FileOutputStream out = new FileOutputStream(killed.audioFile(e.key))) {
            out.write(new byte[]{9, 9, 9});
        }
        VoiceJournal next = journal(dir, "new");
        List<VoiceJournal.Entry> due = next.due(50_000);
        check(due.size() == 1, "recovered entry is due");
        VoiceJournal.Entry r = due.get(0);
        check(VoiceJournal.READY.equals(r.state), "recovered entry is ready");
        check(r.transcript.startsWith("the part I said"), "transcript kept");
        check(r.audio.isEmpty() && !next.audioFile(e.key).exists(), "unfinalized audio dropped");
        check(r.note.contains("recovered"), "note says it was recovered");
        pass("recoveredEntryKeepsTranscriptDropsAudio");
    }

    static void recoveredEmptyEntryIsRemoved() throws Exception {
        File dir = fresh();
        VoiceJournal killed = journal(dir, "old");
        killed.begin(1_000);
        VoiceJournal next = journal(dir, "new");
        check(next.due(5_000).isEmpty(), "nothing to deliver");
        check(next.pending() == 0, "empty orphan removed");
        pass("recoveredEmptyEntryIsRemoved");
    }

    static void currentSessionRecordingIsNotDelivered() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        j.checkpoint(e.key, "still talking", true);
        check(j.due(99_000).isEmpty(), "a live recording is not sent");
        check(j.pending() == 1, "but it is pending");
        pass("currentSessionRecordingIsNotDelivered");
    }

    // r[verify durable.intent.keep]
    static void corruptFileIsMovedAsideNotDeleted() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        File bad = new File(dir, "0190a0b0-0000-7000-8000-000000000000.properties");
        try (FileOutputStream out = new FileOutputStream(bad)) {
            out.write("key=someone-else\ncreatedMs=notanumber\n".getBytes("UTF-8"));
        }
        check(j.all().isEmpty(), "corrupt entry is not delivered");
        check(!bad.exists(), "corrupt entry left its name");
        File[] aside = dir.listFiles((d, n) -> n.contains(".corrupt-"));
        check(aside != null && aside.length == 1, "corrupt entry moved aside");
        pass("corruptFileIsMovedAsideNotDeleted");
    }

    // r[verify durable.recover.order]
    static void keysAreV7AndSortByTime() throws Exception {
        Random r = new Random(1);
        String a = VoiceJournal.uuidV7(1_733_350_000_000L, r);
        String b = VoiceJournal.uuidV7(1_733_350_000_001L, r);
        check(a.length() == 36 && a.charAt(14) == '7', "version nibble is 7: " + a);
        char variant = a.charAt(19);
        check(variant == '8' || variant == '9' || variant == 'a' || variant == 'b', "RFC variant: " + a);
        check(a.compareTo(b) < 0, "later key sorts after");
        check(Long.parseLong(a.substring(0, 8) + a.substring(9, 13), 16) == 1_733_350_000_000L, "time prefix is the ms clock");
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry late = j.begin(2_000);
        VoiceJournal.Entry early = j.begin(1_000);
        j.finish(late.key, "late", false, "", "", 1, false, 3_000);
        j.finish(early.key, "early", false, "", "", 1, false, 3_000);
        List<VoiceJournal.Entry> due = j.due(4_000);
        check(due.get(0).key.equals(early.key), "oldest capture goes first");
        pass("keysAreV7AndSortByTime");
    }

    static void unsafeKeysNeverNameFiles() {
        check(!VoiceJournal.safeKey("../x"), "dots refused");
        check(!VoiceJournal.safeKey("A"), "uppercase refused");
        check(!VoiceJournal.safeKey(""), "empty refused");
        check(VoiceJournal.safeKey("0190a0b0-0000-7000-8000-000000000000"), "uuid accepted");
        pass("unsafeKeysNeverNameFiles");
    }

    private static File staged(VoiceJournal j, String body) throws IOException {
        return j.stage(new java.io.ByteArrayInputStream(body.getBytes("UTF-8")));
    }

    private static <T> List<T> list(T... xs) {
        return java.util.Arrays.asList(xs);
    }

    static void shareIsOneReadyCaptureWithItsFiles() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.capture(5_000, "look at this", list(staged(j, "JPEGDATA"), staged(j, "%PDF")),
            list("image/jpeg", "application/pdf"), list("IMG_1.jpg", "lease.pdf"), "share");
        check(e != null && VoiceJournal.READY.equals(e.state), "share is ready at once");
        VoiceJournal.Entry back = journal(dir, "s2").get(e.key);
        check(back.attachments.size() == 2, "two attachments on disk");
        check(back.attachments.get(0).file.equals(e.key + ".a0.jpg"), "first file named by key: " + back.attachments.get(0).file);
        check(back.attachments.get(1).name.equals("lease.pdf") && back.attachments.get(1).bytes == 4, "name and size kept");
        check(j.attachmentFile(back.attachments.get(0)).isFile(), "bytes in the journal dir");
        check("look at this".equals(back.transcript) && "share".equals(back.engine), "text and source kept");
        File[] leftovers = dir.listFiles((d, n) -> n.startsWith("incoming-"));
        check(leftovers != null && leftovers.length == 0, "no staged file left behind");
        pass("shareIsOneReadyCaptureWithItsFiles");
    }

    static void attachWhileRecordingJoinsTheCapture() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        check(j.attach(e.key, staged(j, "PNG"), "image/png", "shot.png"), "attach accepted while recording");
        VoiceJournal.Entry done = j.finish(e.key, "this is the receipt", false, "on-device", "", 3_000, false, 4_000);
        check(done.attachments.size() == 1 && done.attachments.get(0).mime.equals("image/png"), "file travels with the words");
        pass("attachWhileRecordingJoinsTheCapture");
    }

    static void attachAfterStopIsRefused() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        j.finish(e.key, "done talking", false, "", "", 1, false, 2_000);
        File f = staged(j, "late");
        check(!j.attach(e.key, f, "text/plain", "late.txt"), "a stopped capture takes no more files");
        check(f.isFile(), "the refused file is still staged for its own capture");
        pass("attachAfterStopIsRefused");
    }

    static void filesAloneAreACapture() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.capture(1_000, "", list(staged(j, "x")), list("application/zip"), list("a.zip"), "attach");
        check(e != null && j.due(1_000).size() == 1, "a file with no words is still sent");
        check(j.capture(1_000, "  ", new java.util.ArrayList<File>(), new java.util.ArrayList<String>(), new java.util.ArrayList<String>(), "share") == null, "nothing at all is no capture");
        check(j.pending() == 1, "the empty one left nothing");
        pass("filesAloneAreACapture");
    }

    static void recoveryKeepsAttachments() throws Exception {
        File dir = fresh();
        VoiceJournal killed = journal(dir, "old");
        VoiceJournal.Entry e = killed.begin(1_000);
        killed.attach(e.key, staged(killed, "IMG"), "image/jpeg", "p.jpg");
        List<VoiceJournal.Entry> due = journal(dir, "new").due(9_000);
        check(due.size() == 1 && due.get(0).attachments.size() == 1, "a killed capture with a file is sent with it");
        check(due.get(0).note.contains("attachments kept"), "note says so");
        pass("recoveryKeepsAttachments");
    }

    static void ackRemovesAttachments() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.capture(1_000, "", list(staged(j, "a"), staged(j, "b")), list("text/plain", "text/plain"), list("a.txt", "b.txt"), "share");
        check(j.ack(e.key, "{}", 2_000), "ack");
        File[] left = dir.listFiles((d, n) -> n.startsWith(e.key));
        check(left != null && left.length == 0, "no file of the capture is left");
        check("2".equals(j.lastDelivered().getProperty("attachments")), "receipt counts attachments");
        pass("ackRemovesAttachments");
    }

    static void namesAndExtensionsAreSafe() {
        check(VoiceJournal.cleanName("../../etc/passwd", "text/plain", 0).equals(".._.._etc_passwd"), "slashes replaced: " + VoiceJournal.cleanName("../../etc/passwd", "text/plain", 0));
        check(VoiceJournal.cleanName("", "image/jpeg", 2).equals("attachment-3.jpg"), "made-up name");
        check(VoiceJournal.extension("Report.PDF", "application/pdf").equals("pdf"), "extension from name");
        check(VoiceJournal.extension("noext", "image/svg+xml").equals("svg"), "extension from mime");
        check(VoiceJournal.extension("x.tar.gz;rm", "application/weird-thing").equals("bin"), "unsafe extension falls back");
        pass("namesAndExtensionsAreSafe");
    }

    static void staleStagedFilesAreSwept() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        File old = staged(j, "orphan");
        check(old.setLastModified(1_000), "backdate");
        File young = staged(j, "in flight");
        j.due(System.currentTimeMillis());
        check(!old.exists(), "an hour-old staged file is swept");
        check(young.exists(), "a fresh staged file is kept");
        pass("staleStagedFilesAreSwept");
    }

    static void transcriptRoundTripsUnicodeAndNewlines() throws Exception {
        File dir = fresh();
        VoiceJournal j = journal(dir, "s1");
        VoiceJournal.Entry e = j.begin(1_000);
        String text = "café — naïve\nsecond line = with equals: and colon \\ backslash 🎤";
        j.finish(e.key, text, false, "", "", 1, false, 2_000);
        check(text.equals(journal(dir, "s2").get(e.key).transcript), "transcript round trips exactly");
        pass("transcriptRoundTripsUnicodeAndNewlines");
    }
}
