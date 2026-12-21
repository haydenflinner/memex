package tech.vannevar.fullapp

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

// r[verify android.rendertree.compose-interpreter]
// r[verify android.rendertree.nested-scroll-image-expand]
// r[verify android.rendertree.thin-shell-wiring]
class RenderTreeComposeTest {
    @Test
    fun parsesCoreRenderTreeNodesAndSanitizesDataAttrs() {
        val raw = """
            {
              "el": "vstack",
              "gap": 10,
              "local": true,
              "attrs": {
                "data-route": "chat",
                "onclick": "alert(1)",
                "href": "javascript:void(0)"
              },
              "kids": [
                {"el": "heading", "text": "Fleet"},
                {"el": "badge", "text": "needs-you"},
                {"el": "button", "text": "Send", "action": "ui:0/2", "cls": "primary"},
                {"el": "input", "field": "ui:0/3", "value": "draft", "placeholder": "Ask anything"},
                {"el": "input", "field": "ui:0/4", "area": true, "rows": 4, "value": "body"},
                {"el": "checkbox", "field": "ui:0/5", "text": "Show done", "value": true},
                {"el": "select", "field": "ui:0/6", "value": "neon", "options": ["neon", {"value": "opus", "label": "Opus"}]},
                {"el": "codeblock", "text": "fn add(a: int) -> int { a + 1 }", "value": "lina"},
                {"el": "table", "head": ["Key", "Value"], "rows": [["Mode", "Native"]]},
                {"el": "details", "summary": "Tasks", "open": true, "kids": [{"el": "text", "text": "Done"}]},
                {"el": "progress", "value": 0.75},
                {"el": "alert", "text": "Offline"}
              ]
            }
        """.trimIndent()

        val result = RenderTreeJsonCodec.parseNode(raw)
        assertTrue(result is RenderBridgeResult.Ok)
        val root = (result as RenderBridgeResult.Ok).data
        assertEquals("vstack", root.el)
        assertTrue(root.local)
        assertEquals(mapOf("data-route" to "chat"), root.attrs)
        assertEquals(12, root.kids.size)
        assertEquals("lina", root.kids[7].language)
        assertEquals(listOf("Key", "Value"), root.kids[8].tableHead)
        assertEquals("Native", root.kids[8].tableRows[0][1].text)
        assertEquals(2, root.kids[6].options.size)
        assertEquals("Opus", root.kids[6].options[1].label)
        assertEquals(0.75f, root.kids[10].value.asFloatOrNull() ?: 0f, 0.001f)
    }

    @Test
    fun encodesAllGenericUiFaceEventsAndParsesSealedBridgeResponses() {
        val events = listOf(
            RtUiEvent.Click("c1", "ui:0/0", "ok"),
            RtUiEvent.Input("c1", "ui:0/1", "hello", commit = false),
            RtUiEvent.Select("c1", "ui:0/2", "claude-opus"),
            RtUiEvent.Checkbox("c1", "ui:0/3", true),
            RtUiEvent.Toggle("c1", "ui:0/4", false),
            RtUiEvent.DataAction("c1", "ui:0/5", "item:42", "item:42"),
            RtUiEvent.Scroll("c1", "ui:0/6", 120.5, 400.0),
            RtUiEvent.Expand("c1", "ui:0/7", true),
        )
        val encodedTypes = events.map { RenderTreeJsonCodec.encodeEvent(it).getString("type") }
        assertEquals(
            listOf("click", "input", "select", "checkbox", "toggle", "action", "scroll", "expand"),
            encodedTypes,
        )

        val errEnvelope = """
            {"status":"err","error":{"code":"session_not_found","message":"rt-99 missing"}}
        """.trimIndent()
        val parsedErr = RenderTreeJsonCodec.parseSnapshotResponse(errEnvelope)
        assertTrue(parsedErr is RenderBridgeResult.Err)
        val err = parsedErr as RenderBridgeResult.Err
        assertEquals("session_not_found", err.code)
        assertEquals("rt-99 missing", err.message)

        val okEnvelope = """
            {
              "status": "ok",
              "data": {
                "session_id": "rt-1",
                "page_id": "agents/fleet",
                "viewer_id": "android-phone",
                "trees": {"c1": {"el": "vstack", "local": true, "kids": [{"el": "text", "text": "Live"}]}},
                "kinds": ["agentsfactory"],
                "local_state": {"c1": {"ui.FleetPage": "{\"route\":\"chat\"}"}},
                "shared_write_count": 0,
                "local_write_count": 1,
                "handled": "__widget0"
              }
            }
        """.trimIndent()
        val parsedOk = RenderTreeJsonCodec.parseSnapshotResponse(okEnvelope)
        assertTrue(parsedOk is RenderBridgeResult.Ok)
        val snap = (parsedOk as RenderBridgeResult.Ok).data
        assertEquals("rt-1", snap.sessionId)
        assertEquals(0, snap.sharedWriteCount)
        assertEquals(1, snap.localWriteCount)
        assertEquals("Live", snap.trees["c1"]?.kids?.first()?.text)
    }

    @Test
    fun linaSyntaxHighlighterTokenizesKeywordsStringsNumbersCommentsAndAttributes() {
        val sample = """
            // Lina face
            struct Counter @card(demo) { n: int }
            fn bump(c: Counter) -> Counter { let s = f"count={c.n + 1}"; Counter { n = c.n + 1 } }
        """.trimIndent()
        val tokens = LinaSyntaxHighlighter.tokenize(sample)
        assertTrue(tokens.any { it.kind == SyntaxTokenKind.COMMENT })
        assertTrue(tokens.any { it.kind == SyntaxTokenKind.ATTRIBUTE })
        assertTrue(tokens.any { it.kind == SyntaxTokenKind.KEYWORD })
        assertTrue(tokens.any { it.kind == SyntaxTokenKind.TYPE })
        assertTrue(tokens.any { it.kind == SyntaxTokenKind.STRING })
        assertTrue(tokens.any { it.kind == SyntaxTokenKind.NUMBER })
    }

    @Test
    fun svgLiteParserSanitizesScriptsAndResolvesDataActionHits() {
        val raw = """
            <svg viewBox="0 0 100 50">
              <script>alert('xss')</script>
              <rect x="10" y="10" width="30" height="20" fill="#60A5FA" onclick="evil()" data-action="item:407" />
              <circle cx="75" cy="25" r="10" fill="#34D399" data-hit="node:7" />
            </svg>
        """.trimIndent()
        val sanitized = SvgLiteParser.sanitize(raw)
        assertFalse(sanitized.contains("<script", ignoreCase = true))
        assertFalse(sanitized.contains("onclick", ignoreCase = true))

        val doc = SvgLiteParser.parse(raw)
        assertEquals(100f, doc.viewBoxWidth, 0.01f)
        assertEquals(50f, doc.viewBoxHeight, 0.01f)
        assertEquals("item:407", doc.hitTest(20f, 18f))
        assertEquals("node:7", doc.hitTest(75f, 25f))
        assertNull(doc.hitTest(2f, 2f))
    }

    @Test
    fun nestedScrollContainImageAspectAndExpandablePortalMetadataParseCleanly() {
        val raw = """
            {
              "el": "vstack",
              "kids": [
                {"el": "scroll", "field": "ui:0/0", "max_height": 280, "overscroll": "contain", "kids": []},
                {"el": "image", "src": "data:image/png;base64,aGVsbG8=", "aspect_ratio": 2.0, "alt": "Chart"},
                {"el": "expandable", "field": "ui:0/2", "summary": "Diff", "expanded": true, "kids": []}
              ]
            }
        """.trimIndent()
        val root = (RenderTreeJsonCodec.parseNode(raw) as RenderBridgeResult.Ok).data

        val scrollNode = root.kids[0]
        assertEquals(280f, scrollNode.maxHeight)
        assertEquals(OverscrollBehavior.CONTAIN, scrollNode.overscroll)
        assertEquals(42f, OverscrollContainMath.consumedResidualScroll(OverscrollBehavior.CONTAIN, 42f), 0.001f)
        assertEquals(300f, OverscrollContainMath.consumedResidualVelocity(OverscrollBehavior.CONTAIN, 300f), 0.001f)
        assertEquals(0f, OverscrollContainMath.consumedResidualScroll(OverscrollBehavior.AUTO, 42f), 0.001f)

        val imageNode = root.kids[1]
        assertEquals(2.0f, ImageAspectMath.resolveAspectRatio(imageNode.aspectRatio), 0.001f)
        assertEquals(ImageAspectMath.MIN_ASPECT_RATIO, ImageAspectMath.resolveAspectRatio(0.05f), 0.001f)
        assertEquals(ImageAspectMath.MAX_ASPECT_RATIO, ImageAspectMath.resolveAspectRatio(12.0f), 0.001f)
        val decoded = ImageAspectMath.decodeBase64DataUri(imageNode.src)
        assertNotNull(decoded)
        assertEquals("hello", String(decoded!!))

        val expandNode = root.kids[2]
        assertEquals("expandable", expandNode.el)
        assertEquals("Diff", expandNode.summary)
        assertEquals(true, expandNode.expanded)
    }

    @Test
    fun sessionControllerDrivesFleetAndDailyNoteWithoutHardcodedScreens() {
        val fakeBackend = object : RenderTreeBackend {
            var lastEvent: RtUiEvent? = null
            var lastLocals: List<RtLocalWrite> = emptyList()

            override fun loadPage(
                pageId: String,
                viewerId: String,
                memexText: String,
                kits: Map<String, String>,
                initialLocals: Map<String, Map<String, String>>,
            ): RenderBridgeResult<RenderTreeSnapshotModel> = RenderBridgeResult.Ok(
                RenderTreeSnapshotModel(
                    sessionId = "rt-test",
                    pageId = pageId,
                    viewerId = viewerId,
                    trees = mapOf("c1" to RtNode(el = "vstack", local = true)),
                    kinds = listOf("agentsfactory"),
                    localState = initialLocals,
                    sharedWriteCount = 0,
                    localWriteCount = 0,
                    handled = null,
                ),
            )

            override fun snapshot(sessionId: String, viewerId: String): RenderBridgeResult<RenderTreeSnapshotModel> =
                RenderBridgeResult.Err("unused", "unused")

            override fun dispatch(
                sessionId: String,
                event: RtUiEvent,
                viewerId: String?,
            ): RenderBridgeResult<RenderTreeSnapshotModel> {
                lastEvent = event
                return RenderBridgeResult.Ok(
                    RenderTreeSnapshotModel(
                        sessionId = sessionId,
                        pageId = "agents/fleet",
                        viewerId = viewerId ?: "android-local",
                        trees = mapOf("c1" to RtNode(el = "vstack", local = true)),
                        kinds = listOf("agentsfactory"),
                        localState = emptyMap(),
                        sharedWriteCount = 0,
                        localWriteCount = 1,
                        handled = "__widget0",
                    ),
                )
            }

            override fun updateLocals(
                sessionId: String,
                writes: List<RtLocalWrite>,
                viewerId: String?,
            ): RenderBridgeResult<RenderTreeSnapshotModel> {
                lastLocals = writes
                return RenderBridgeResult.Ok(
                    RenderTreeSnapshotModel(
                        sessionId = sessionId,
                        pageId = "agents/fleet",
                        viewerId = viewerId ?: "android-local",
                        trees = mapOf("c1" to RtNode(el = "vstack", local = true)),
                        kinds = listOf("agentsfactory"),
                        localState = mapOf("c1" to mapOf("ui.FleetPage" to writes.first().value)),
                        sharedWriteCount = 0,
                        localWriteCount = writes.size,
                        handled = null,
                    ),
                )
            }

            override fun close(sessionId: String): RenderBridgeResult<Unit> = RenderBridgeResult.Ok(Unit)
        }

        val controller = RenderTreeSessionController(backend = fakeBackend, viewerId = "phone")
        val loaded = controller.openPage("agents/fleet", RenderTreePageCatalog.FLEET_MOBILE_MEMEX)
        assertTrue(loaded is RenderSessionUiState.Ready)
        assertTrue(RenderTreePageCatalog.FLEET_MOBILE_MEMEX.contains("@card(agentsfactory)"))
        assertTrue(RenderTreePageCatalog.DAILY_NOTE_MOBILE_MEMEX.contains("@card(dailynote)"))

        val afterClick = controller.dispatch(RtUiEvent.Click("c1", "ui:0/0/3"))
        assertTrue(afterClick is RenderSessionUiState.Ready)
        assertEquals("ui:0/0/3", (fakeBackend.lastEvent as RtUiEvent.Click).action)

        val localJson = JSONObject().put("conn_status", "Connected").toString()
        val afterLocal = controller.updateLocals(listOf(RtLocalWrite("c1", "ui.FleetPage", localJson)))
        assertTrue(afterLocal is RenderSessionUiState.Ready)
        assertEquals(0, (afterLocal as RenderSessionUiState.Ready).snapshot.sharedWriteCount)
        assertEquals(1, fakeBackend.lastLocals.size)

        controller.close()
        assertTrue(controller.state is RenderSessionUiState.Idle)
    }
}
