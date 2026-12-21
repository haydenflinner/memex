package family.nina.app;

import org.junit.Test;
import static org.junit.Assert.*;
import java.nio.charset.StandardCharsets;

public class PushRingTest {
    private static byte[] ring(String ext, long at) {
        return ("{\"t\":\"ring\",\"ext\":\"" + ext + "\",\"at\":" + at
            + ",\"title\":\"Operator 0\",\"body\":\"Incoming call\",\"url\":\"/#/dial/" + ext + "\",\"tag\":\"ring-" + ext + "\"}")
            .getBytes(StandardCharsets.UTF_8);
    }

    // r[verify push.ring.android]
    @Test public void onlyAFreshRingRings() {
        long now = 1_800_000_000_000L;
        assertEquals("0", PushRing.freshRing(ring("0", now - 1000), now));
        assertEquals("42", PushRing.freshRing(ring("42", now), now));
        assertNull("a missed call", PushRing.freshRing(ring("0", now - PushRing.FRESH_MS - 1), now));
        assertNull("a clock far ahead", PushRing.freshRing(ring("0", now + PushRing.FRESH_MS + 1), now));
        assertNull("not a number", PushRing.freshRing(ring("0;x", now), now));
        assertNull("not a ring", PushRing.freshRing("{\"t\":\"page\",\"ext\":\"0\"}".getBytes(StandardCharsets.UTF_8), now));
        assertNull("not JSON", PushRing.freshRing("ring".getBytes(StandardCharsets.UTF_8), now));
    }

    // r[verify push.reg.android]
    @Test public void anEndpointServesOnlyItsKeyAndDistributor() {
        String ntfy = "io.heckel.ntfy", own = "tech.vannevar.app";
        assertTrue(RingPushService.haveEndpoint("k", "k", "https://e/1", ntfy, ntfy));
        assertFalse("a new keeper key", RingPushService.haveEndpoint("k2", "k", "https://e/1", ntfy, ntfy));
        assertFalse("no endpoint yet", RingPushService.haveEndpoint("k", "k", "", ntfy, ntfy));
        assertFalse("ntfy removed, the embedded one took over", RingPushService.haveEndpoint("k", "k", "https://e/1", ntfy, own));
        assertFalse("no distributor", RingPushService.haveEndpoint("k", "k", "https://e/1", ntfy, null));
    }

    // r[verify android.iroh.needs-you-push]
    @Test public void needsYouPushFiresOnlyOnHighSignalEvents() {
        long now = 1_800_000_000_000L;
        byte[] ask = ("{\"kind\":\"needs_you\",\"at\":" + (now - 1000) + ",\"payload\":{\"item_id\":7,\"title\":\"Approve\"}}")
            .getBytes(StandardCharsets.UTF_8);
        byte[] highEsc = ("{\"kind\":\"escalation\",\"at\":" + now + ",\"payload\":{\"title\":\"[HIGH] Stuck\"}}")
            .getBytes(StandardCharsets.UTF_8);
        byte[] lowEsc = ("{\"kind\":\"escalation\",\"at\":" + now + ",\"payload\":{\"severity\":\"low\",\"title\":\"Retry\"}}")
            .getBytes(StandardCharsets.UTF_8);
        byte[] direct = ("{\"kind\":\"direct_reply\",\"at\":" + now + ",\"payload\":{\"title\":\"Bot\",\"body\":\"Done\"}}")
            .getBytes(StandardCharsets.UTF_8);
        byte[] chatter = ("{\"kind\":\"text_delta\",\"at\":" + now + ",\"payload\":{\"text\":\"token\"}}")
            .getBytes(StandardCharsets.UTF_8);
        byte[] stale = ("{\"kind\":\"needs_you\",\"at\":" + (now - PushRing.NEEDS_YOU_FRESH_MS - 1) + ",\"payload\":{\"title\":\"Old\"}}")
            .getBytes(StandardCharsets.UTF_8);

        assertNotNull(PushRing.needsYouPayload(ask, now));
        assertNotNull(PushRing.needsYouPayload(highEsc, now));
        assertNotNull(PushRing.needsYouPayload(direct, now));
        assertNull("low escalation muted", PushRing.needsYouPayload(lowEsc, now));
        assertNull("background chatter muted", PushRing.needsYouPayload(chatter, now));
        assertNull("stale needs-you dropped", PushRing.needsYouPayload(stale, now));
    }
}
