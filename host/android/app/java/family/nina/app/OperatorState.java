package family.nina.app;

// r[impl host.android.ring]
final class OperatorState {
    private String call;
    private RingActions actions;
    boolean standby;

    boolean start(String id) {
        if (id == null || id.isEmpty() || call != null) return false;
        call = id;
        actions = new RingActions();
        return true;
    }

    boolean ringing() { return call != null; }

    boolean matches(String token) { return actions != null && actions.token.equals(token); }
    String token() { return actions.token; }

    boolean stop(String id) {
        if (call == null || !call.equals(id)) return false;
        actions = null;
        call = null;
        return true;
    }

    boolean respond(String command, String token) {
        return actions != null && actions.authenticate(command, token) != null && stop(call);
    }
}
