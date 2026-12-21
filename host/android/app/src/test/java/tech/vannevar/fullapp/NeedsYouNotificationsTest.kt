package tech.vannevar.fullapp

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

// r[verify android.iroh.needs-you-push]
class NeedsYouNotificationsTest {
    private val nowMs = 1_780_000_000_000L

    @Test
    fun firesOnNeedsYouAskHighEscalationAndDirectReplyOnly() {
        val askDecision = NeedsYouNotificationFilter.classifyPushPayload(
            """{"kind":"needs_you","at":$nowMs,"payload":{"item_id":42,"version":3,"title":"Approve cutover","body":"Ship release candidate?"}}""",
            nowMs = nowMs + 1_000L,
        )
        assertTrue(askDecision is NeedsYouPushDecision.Deliver)
        val askAlert = (askDecision as NeedsYouPushDecision.Deliver).alert
        assertEquals(NeedsYouAlertKind.NEEDS_YOU_ASK, askAlert.kind)
        assertEquals(42L, askAlert.itemId)
        assertEquals(3L, askAlert.expectedVersion)
        assertEquals("memex-app://needs-you?item_id=42", askAlert.deepLinkUri)

        val highEsc = NeedsYouNotificationFilter.classifyPushPayload(
            """{"kind":"escalation","at":$nowMs,"payload":{"title":"[HIGH] Worker stuck","body":"No progress for 10m"}}""",
            nowMs = nowMs + 500L,
        )
        assertTrue(highEsc is NeedsYouPushDecision.Deliver)
        assertEquals(NeedsYouAlertKind.HIGH_ESCALATION, (highEsc as NeedsYouPushDecision.Deliver).alert.kind)

        val lowEsc = NeedsYouNotificationFilter.classifyPushPayload(
            """{"kind":"escalation","at":$nowMs,"payload":{"severity":"low","title":"Retry notice","body":"Retrying lint"}}""",
            nowMs = nowMs + 500L,
        )
        assertTrue(lowEsc is NeedsYouPushDecision.Muted)

        val directReply = NeedsYouNotificationFilter.classifyPushPayload(
            """{"kind":"direct_reply","at":$nowMs,"payload":{"title":"Coordinator","body":"PR checks passed."}}""",
            nowMs = nowMs + 500L,
        )
        assertTrue(directReply is NeedsYouPushDecision.Deliver)
        assertEquals(NeedsYouAlertKind.DIRECT_REPLY, (directReply as NeedsYouPushDecision.Deliver).alert.kind)
    }

    @Test
    fun mutesAllBackgroundChatterAndRejectsStaleOrMalformedPayloads() {
        val noisyKinds = listOf(
            "text_delta",
            "tool_call",
            "tool_call_updated",
            "heartbeat",
            "state",
            "quota",
            "worker_progress",
            "turn_started",
            "turn_completed",
        )
        for (kind in noisyKinds) {
            val ev = DaemonStreamEvent(
                seq = 12L,
                kind = kind,
                entityId = "ag-1",
                tsMs = nowMs,
                payloadJson = """{"text":"chatter"}""",
            )
            val dec = NeedsYouNotificationFilter.classifyStreamEvent(ev)
            assertTrue("Expected $kind to be muted", dec is NeedsYouPushDecision.Muted)
        }

        val stale = NeedsYouNotificationFilter.classifyPushPayload(
            """{"kind":"needs_you","at":${nowMs - NeedsYouNotificationFilter.FRESH_PUSH_MS - 5_000L},"payload":{"title":"Old"}}""",
            nowMs = nowMs,
        )
        assertTrue(stale is NeedsYouPushDecision.Rejected)
        assertEquals("stale_push", (stale as NeedsYouPushDecision.Rejected).code)

        val badJson = NeedsYouNotificationFilter.classifyPushPayload("not-json", nowMs = nowMs)
        assertTrue(badJson is NeedsYouPushDecision.Rejected)
    }

    @Test
    fun scrubsSecretsAndBuildsValidQuickReplyUpdates() {
        val secretBody = "Key is " + "sk-ant-" + "1234567890abcdef"
        val dec = NeedsYouNotificationFilter.classifyPushPayload(
            """{"kind":"needs_you","payload":{"item_id":9,"title":"Auth","body":"$secretBody"}}""",
            nowMs = nowMs,
        )
        assertTrue(dec is NeedsYouPushDecision.Deliver)
        val alert = (dec as NeedsYouPushDecision.Deliver).alert
        assertTrue(alert.body.contains("REDACTED"))

        assertNull(NeedsYouNotificationFilter.buildQuickReplyUpdate(0L, 1L, "ok"))
        assertNull(NeedsYouNotificationFilter.buildQuickReplyUpdate(9L, 0L, "ok"))
        assertNull(NeedsYouNotificationFilter.buildQuickReplyUpdate(9L, 1L, "   "))

        val valid = NeedsYouNotificationFilter.buildQuickReplyUpdate(9L, 2L, "Ship it")
        assertNotNull(valid)
        assertEquals(9L, valid?.id)
        assertEquals(2L, valid?.expectedVersion)
        assertEquals(ItemLifecycleStatus.IN_PROGRESS, valid?.status)
        assertEquals("Ship it", valid?.comment)
    }
}
