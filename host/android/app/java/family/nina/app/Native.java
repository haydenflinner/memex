package family.nina.app;

/**
 * The Rust core (libnina.so, host/android/core). See that crate for what
 * each call does; the message format is literate-bridge's.
 */
final class Native {
    static {
        System.loadLibrary("nina");
    }

    private Native() {}

    static native boolean verifyGuardian(String wire, String issuer, String request, long now);

    /** Start the bridge. {@code alias} is the loopback alias or "". */
    static native String init(String alias);

    /** Start an async bridge op. */
    static native void call(String msg);

    /** Run a sync bridge op; returns {"ok": ...} or {"err": ...}. */
    static native String callSync(String msg);

    /** The ready answers as one JSON array, or null after {@code ms}. */
    static native String next(int ms);

    /** A logcat line under the tag "nina". */
    static native void log(String msg);
}
