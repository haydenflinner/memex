package tech.vannevar.fullapp

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

// r[verify android.native-app.ext-daemon-client]
// r[verify android.native-app.needs-you-deck]
class ExternalDaemonClientTest {
    @Test
    fun backoffMatchesOneTwoFourEightFifteenSeconds() {
        assertEquals(1_000L, ExternalDaemonContract.reconnectBackoffMs(0))
        assertEquals(2_000L, ExternalDaemonContract.reconnectBackoffMs(1))
        assertEquals(4_000L, ExternalDaemonContract.reconnectBackoffMs(2))
        assertEquals(8_000L, ExternalDaemonContract.reconnectBackoffMs(3))
        assertEquals(15_000L, ExternalDaemonContract.reconnectBackoffMs(4))
        assertEquals(15_000L, ExternalDaemonContract.reconnectBackoffMs(9))
    }

    @Test
    fun endpointValidationAllowsHttpsLoopbackAndCgnatOnly() {
        assertTrue(ExternalDaemonContract.isAllowedEndpointUrl("https://adapter.example.com"))
        assertTrue(ExternalDaemonContract.isAllowedEndpointUrl("http://127.0.0.1:8793"))
        assertTrue(ExternalDaemonContract.isAllowedEndpointUrl("http://localhost:8793"))
        assertTrue(ExternalDaemonContract.isAllowedEndpointUrl("http://10.0.2.2:8793"))
        val cgnatSampleHost = listOf(100, 64, 0, 1).joinToString(".")
        assertTrue(ExternalDaemonContract.isAllowedEndpointUrl("http://$cgnatSampleHost:8793"))
        assertFalse(ExternalDaemonContract.isAllowedEndpointUrl("http://example.com:8793"))
        assertFalse(ExternalDaemonContract.isAllowedEndpointUrl("ftp://127.0.0.1:8793"))
        assertFalse(ExternalDaemonContract.isAllowedEndpointUrl(""))
    }

    @Test
    fun parseItemsSortsNeedsYouFirstThenNewestThenId() {
        val raw = """
            {
              "items": [
                {"id": 10, "version": 2, "bot_name": "alpha", "title": "Planned item", "status": "planned", "updated_at_ms": 900},
                {"id": 7, "version": 3, "bot_name": "alpha", "title": "Older urgent", "status": "needs-you", "updated_at_ms": 500},
                {"id": 4, "version": 1, "bot_name": "alpha", "title": "Newest urgent", "status": "needs-you", "updated_at_ms": 800,
                  "pending_asks": [{"id": "q1", "prompt": "Ship it?", "recommended_index": 0, "options": [{"label": "Approve"}]}]}
              ]
            }
        """.trimIndent()

        val items = DaemonJsonCodec.parseItems(raw)
        assertEquals(listOf(4L, 7L, 10L), items.map { it.id })
        assertTrue(items.first().questions.first().options.first().recommended)
    }

    @Test
    fun parseReplyOutcomeDetectsVersionConflict() {
        val outcome = DaemonJsonCodec.parseReplyOutcome(
            httpCode = 409,
            body = """{"code":"version_conflict","expected":2,"actual":5,"message":"stale item"}""",
        )
        assertTrue(outcome is DaemonReplyOutcome.VersionConflict)
        val conflict = outcome as DaemonReplyOutcome.VersionConflict
        assertEquals(2L, conflict.expected)
        assertEquals(5L, conflict.actual)
    }

    @Test
    fun itemUpdateValidationEnforcesVersionAndNotes() {
        assertNotNull(DaemonJsonCodec.validateItemUpdate(ItemUpdatePayload(id = 1, expectedVersion = 0)))
        assertNotNull(
            DaemonJsonCodec.validateItemUpdate(
                ItemUpdatePayload(id = 1, expectedVersion = 1, status = ItemLifecycleStatus.WAITING, waitingNote = ""),
            ),
        )
        assertNotNull(
            DaemonJsonCodec.validateItemUpdate(
                ItemUpdatePayload(id = 1, expectedVersion = 1, status = ItemLifecycleStatus.CANCELED, cancelReason = " "),
            ),
        )
        assertNull(
            DaemonJsonCodec.validateItemUpdate(
                ItemUpdatePayload(id = 1, expectedVersion = 2, status = ItemLifecycleStatus.WAITING, waitingNote = "Awaiting build"),
            ),
        )
    }

    @Test
    fun parsesHealthChatsWorkersAndStreamEvents() {
        val health = DaemonJsonCodec.parseHealth(
            """{"ok":true,"protocol":"memex.ext_adapter.v1","adapter_kind":"local","online":true,"detail":"ready","checked_at_ms":42}""",
        )
        assertTrue(health.ok)
        assertEquals(ExternalDaemonContract.PROTOCOL, health.protocol)

        val chats = DaemonJsonCodec.parseChats(
            """{"chats":[{"id":"c1","bot_name":"beta","title":"Home","is_home":true,"last_activity_ms":10,"last_said":"hi","latest_seq":3}]}""",
        )
        assertEquals(1, chats.size)
        assertTrue(chats.first().isHome)

        val workers = DaemonJsonCodec.parseWorkers(
            """{"workers":[{"id":"w1","label":"Builder","host":"local","state":"working"}]}""",
        )
        assertEquals("Builder", workers.first().label)

        val event = DaemonJsonCodec.parseStreamEvent(
            """{"seq":9,"kind":"text_delta","entity_id":"c1","ts_ms":123,"payload":{"text":"hello"}}""",
        )
        assertNotNull(event)
        assertEquals(9L, event?.seq)

        val tasks = DaemonJsonCodec.parseTasks(
            """{"tasks":[{"id":"t1","title":"Build APK","done":true},{"id":"t2","title":"Run bench","done":false}]}""",
        )
        assertEquals(2, tasks.size)
        assertTrue(tasks[0].done)
        assertFalse(tasks[1].done)

        val timeline = DaemonJsonCodec.parseTimeline(
            """
            {
              "messages": [
                {"id": "m1", "kind": "commented", "target_label": "Item 384", "item_id": 384},
                {"id": "m2", "kind": "moved", "target_label": "Item 384", "to_status": "In progress", "item_id": 384},
                {"id": "m3", "kind": "started", "title": "Native Compose shell", "time_label": "9:03 PM", "item_id": 384},
                {"id": "m4", "kind": "worked", "duration_label": "20s", "detail": "Compiled cleanly"},
                {"id": "m5", "kind": "assistant", "markdown": "Ready with `FrameMetrics` output."}
              ]
            }
            """.trimIndent(),
        )
        assertEquals(5, timeline.size)
        assertTrue(timeline[0] is TimelineEntry.CommentedEvent)
        assertTrue(timeline[4] is TimelineEntry.AssistantMessage)
    }
}
