package family.nina.app;

import java.io.IOException;

/**
 * One library fetch on its own thread. The caller may use the answer inside
 * a short UX budget; when the network misses that budget the fetch still
 * finishes and its saver keeps the answer for the next boot.
 *
 * This class uses only the JDK so host/android/test-journal.sh can pin the
 * timing contract on a desktop JVM.
 */
final class LibraryFetch implements Runnable {
    interface Fetcher {
        String fetch(String url) throws IOException;
    }

    interface Saver {
        void save(String url, String body);
    }

    private final String url;
    private final Fetcher fetcher;
    private final Saver saver;
    private final Thread thread;
    private volatile boolean done;
    private volatile String body;
    private volatile IOException error;

    private LibraryFetch(String url, Fetcher fetcher, Saver saver) {
        this.url = url;
        this.fetcher = fetcher;
        this.saver = saver;
        this.thread = new Thread(this, "nina-library-fetch");
        this.thread.setDaemon(true);
    }

    static LibraryFetch start(String url, Fetcher fetcher, Saver saver) {
        LibraryFetch fetch = new LibraryFetch(url, fetcher, saver);
        fetch.thread.start();
        return fetch;
    }

    @Override
    public void run() {
        try {
            String got = fetcher.fetch(url);
            body = got;
            saver.save(url, got);
        } catch (IOException e) {
            error = e;
        } finally {
            done = true;
        }
    }

    /** The fetched body when it is ready within {@code ms}, else null. */
    String bodyAfter(long ms) {
        long end = System.currentTimeMillis() + ms;
        while (!done) {
            long left = end - System.currentTimeMillis();
            if (left <= 0) break;
            try {
                thread.join(left);
            } catch (InterruptedException e) {
                Thread.currentThread().interrupt();
                break;
            }
        }
        return body;
    }

    IOException error() {
        return error;
    }

    boolean done() {
        return done;
    }
}
