package family.nina.app;

import java.io.IOException;

/** The library fetch race: fast freshness wins, slow freshness falls back
 *  on time but still lands in the cache. */
public final class LibraryFetchTest {
    private static int passed;

    private static final class Saved {
        String url;
        String body;
        int count;
    }

    private static void check(boolean ok, String what) {
        if (!ok) throw new AssertionError(what);
        passed++;
    }

    private static void pause(long ms) throws IOException {
        try {
            Thread.sleep(ms);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new IOException("test sleep interrupted", e);
        }
    }

    private static void fastFreshnessWins() {
        Saved saved = new Saved();
        LibraryFetch fetch = LibraryFetch.start("https://library.test/library.json", (url) -> {
            pause(5);
            return "fresh";
        }, (url, body) -> {
            saved.url = url;
            saved.body = body;
            saved.count++;
        });
        String body = fetch.bodyAfter(200);
        check("fresh".equals(body), "fast fetch answers fresh inside the budget");
        check("fresh".equals(saved.body) && saved.count == 1, "fast fetch is saved once");
    }

    private static void slowFreshnessFallsBackButIsSaved() throws Exception {
        Saved saved = new Saved();
        LibraryFetch fetch = LibraryFetch.start("https://library.test/library.json", (url) -> {
            pause(240);
            return "slow-fresh";
        }, (url, body) -> {
            saved.url = url;
            saved.body = body;
            saved.count++;
        });
        long t0 = System.nanoTime();
        String body = fetch.bodyAfter(40);
        long elapsed = (System.nanoTime() - t0) / 1_000_000;
        check(body == null, "slow fetch misses the short budget");
        check(elapsed < 180, "the caller does not wait for the slow network: " + elapsed + " ms");
        for (int i = 0; i < 30 && !fetch.done(); i++) Thread.sleep(30);
        check(fetch.done(), "the background fetch finishes");
        check("slow-fresh".equals(saved.body) && saved.count == 1, "the late answer reaches the cache");
    }

    private static void failureIsVisible() {
        LibraryFetch fetch = LibraryFetch.start("https://library.test/library.json", (url) -> {
            throw new IOException("dns failed");
        }, (url, body) -> {
        });
        check(fetch.bodyAfter(200) == null, "failure has no body");
        check(fetch.error() != null && String.valueOf(fetch.error()).contains("dns failed"), "failure is visible to the caller");
    }

    public static void main(String[] args) throws Exception {
        fastFreshnessWins();
        slowFreshnessFallsBackButIsSaved();
        failureIsVisible();
        System.out.println("LibraryFetchTest: " + passed + " checks passed");
    }
}
