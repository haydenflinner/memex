package family.nina.app;

import org.junit.Test;
import static org.junit.Assert.*;
import java.util.*;
import java.io.IOException;

public class AndroidHostTest {
    // r[verify host.android.bundle]
    @Test public void isolatedAssets() {
        assertEquals("same-origin", Assets.headers().get("Cross-Origin-Opener-Policy"));
        assertEquals("require-corp", Assets.headers().get("Cross-Origin-Embedder-Policy"));
        assertEquals("application/wasm", Assets.mime("/module.wasm?v=2"));
        assertEquals("https://relay.vannevar.tech?key=1",
            Assets.relay("https://relay.vannevar.tech", "https://app.vannevar.tech?key=1"));
    }

    @Test public void traversal() {
        assertTrue(Assets.safePath("/assets/a.wasm"));
        assertFalse(Assets.safePath("/share-inbox/../private"));
        assertFalse(Assets.safePath("/a/.."));
        assertFalse(Assets.safePath("/a\\..\\b"));
    }

    // r[verify host.android.projectfs]
    @Test public void onlyIndexedPaths() {
        for (String path : new String[]{"../x", "x/../y", "/x", "x//y", "x\\y", ".git/x", "a/.hidden", "target/x"})
            assertFalse(path, ProjectFiles.allowed(path));
        assertTrue(ProjectFiles.allowed("book/a.memex"));
    }

    @Test public void ignoreRules() {
        List<String> rules = Arrays.asList("*.memex", "!keep.memex", "/a/skip?.lina");
        assertTrue(ProjectFiles.ignored("a/b.memex", rules));
        assertFalse(ProjectFiles.ignored("a/keep.memex", rules));
        assertTrue(ProjectFiles.ignored("a/skip1.lina", rules));
        assertFalse(ProjectFiles.ignored("b/skip1.lina", rules));
    }

    @Test public void restoreAfterFailedInstall() {
        List<String> names = new ArrayList<>();
        assertThrows(IOException.class, () -> ProjectFiles.replace(names::add, n -> false, "p.memex"));
        assertTrue(names.get(0).startsWith(".backup-"));
        assertEquals("p.memex", names.get(1));
    }

    @Test public void stageBeforeInstall() throws Exception {
        List<String> names = new ArrayList<>();
        ProjectFiles.replace(names::add, names::add, "p.memex");
        assertEquals(2, names.size());
        assertEquals("p.memex", names.get(1));
    }

    // r[verify host.android.files]
    @Test public void links() {
        assertEquals("#/dial/0", Links.route("memex", "dial", "/0", null));
        assertEquals("#/alice%2Fbook", Links.route("https", "app.vannevar.tech", "/~alice/book", null));
        assertEquals("#t=abc", Links.route("memex", "open", "", "t=abc"));
        assertEquals("", Links.route("https", "other.example", "/", "t=abc"));
        assertTrue(Links.document("content", "Notes.memex"));
        assertFalse(Links.document("file", "Notes.memex"));
        assertFalse(Links.document("content", "Notes.txt"));
    }

    // r[verify host.android.ring]
    @Test public void oneAnswerOnly() {
        OperatorState state = new OperatorState();
        assertTrue(state.start("a"));
        String token = state.token();
        assertFalse(state.start("a"));
        assertFalse(state.respond("answer", "wrong"));
        assertTrue(state.respond("answer", token));
        assertFalse(state.respond("decline", token));
        assertTrue(state.start("b"));
        assertFalse(state.respond("answer", token));
        assertTrue(state.respond("decline", state.token()));
    }

    @Test public void cancelDoesNotDisarmStandby() {
        OperatorState state = new OperatorState();
        assertFalse(state.standby);
        state.standby = true;
        assertTrue(state.start("a"));
        assertFalse(state.stop("b"));
        assertTrue(state.stop("a"));
        assertFalse(state.stop("a"));
        assertTrue(state.standby);
    }
}
