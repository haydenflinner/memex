package family.nina.app;

final class DeviceGrantTest {
    public static void main(String[] args) {
        DeviceGrant full = DeviceGrant.fromRestriction(false);
        assert full.allowsNetwork();
        assert full.opensKeypad(true, false);
        assert !full.opensKeypad(true, true);
        assert !full.opensKeypad(false, false) : "don't displace an incoming intent";
        assert full.launchQuery(true, true).equals("?mode=draw");
        assert full.launchQuery(false, true).isEmpty();

        assert !DeviceGrant.keypadReady(true, true, true, false) : "a saved PIN does not finish onboarding";
        assert !DeviceGrant.keypadReady(true, false, false, false);
        assert !DeviceGrant.keypadReady(true, false, true, true);
        assert !DeviceGrant.keypadReady(false, false, true, false);
        assert DeviceGrant.keypadReady(true, false, true, false);

        DeviceGrant child = DeviceGrant.fromRestriction(true);
        assert !child.allowsNetwork();
        for (boolean ordinary : new boolean[]{true, false}) {
            for (boolean tablet : new boolean[]{true, false}) {
                assert !child.opensKeypad(ordinary, tablet);
                assert child.launchQuery(ordinary, tablet).isEmpty();
            }
        }
        System.out.println("DeviceGrantTest: OK");
    }
}
