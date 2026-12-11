package family.nina.app;

/** The capabilities the shell may start for this installation. The Android
 * preferences that hold the grant are writable only through an authenticated
 * native guardian screen; neither WebView content nor an intent can change it. */
enum DeviceGrant {
    FULL, DRAWING_ONLY;

    static final String PREF = "guardian.drawing-only";

    static DeviceGrant fromRestriction(boolean restricted) {
        return restricted ? DRAWING_ONLY : FULL;
    }

    boolean allowsNetwork() {
        return this == FULL;
    }

    String launchQuery(boolean ordinaryLaunch, boolean tablet) {
        return this == FULL && ordinaryLaunch && tablet ? "?mode=draw" : "";
    }

    boolean opensKeypad(boolean ordinaryLaunch, boolean tablet) {
        return allowsNetwork() && ordinaryLaunch && !tablet;
    }

    static boolean keypadReady(boolean pending, boolean onboardingLocked, boolean pinUnlocked, boolean pinOverlay) {
        return pending && !onboardingLocked && pinUnlocked && !pinOverlay;
    }
}
