package family.nina.app;

public final class RingActionsTest {
    public static void main(String[] args) {
        RingActions previous = new RingActions();
        RingActions current = new RingActions();
        assert current.authenticate("answer", null) == null : "missing token";
        assert current.authenticate("decline", "") == null : "invalid token";
        assert current.authenticate("answer", previous.token) == null : "stale token";
        assert current.authenticate("answer", current.token) == RingActions.Command.ANSWER : "notification answer";
        assert current.authenticate("decline", current.token) == RingActions.Command.DECLINE : "notification decline";
        assert current.authenticate("show", current.token) == null : "opening is not a ring action";
        System.out.println("RingActionsTest: 6 checks passed");
    }
}
