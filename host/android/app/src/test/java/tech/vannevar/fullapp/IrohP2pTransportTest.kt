package tech.vannevar.fullapp

import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.util.Base64

// r[verify android.iroh.qr-pairing]
// r[verify android.iroh.p2p-transport]
class IrohP2pTransportTest {
    private val nowMs = 1_780_000_000_000L
    private val deviceIdHex = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"

    private fun buildTicket(
        expiresAtMs: Long = nowMs + 60_000L,
        issuedAtMs: Long = nowMs,
        relayUrl: String = "https://relay.vannevar.tech",
        hostId: String = "mac-studio",
        pairingSecret: String = "pair-test-secret-0123456789abcdef",
        sigByte: Byte = 0x5A,
        asWebLink: Boolean = false,
    ): Pair<String, String> {
        val payloadJson = JSONObject()
            .put("v", 1)
            .put("protocol", PairingTicketCodec.PROTOCOL)
            .put("ticket_id", "pair-junit-1")
            .put("host_id", hostId)
            .put("device_id", deviceIdHex)
            .put("peer_ticket", deviceIdHex)
            .put("relay_url", relayUrl)
            .put("daemon_alpn", "lit/page-sync/1")
            .put("pairing_secret", pairingSecret)
            .put("issued_at_ms", issuedAtMs)
            .put("expires_at_ms", expiresAtMs)
            .toString()
        val payloadB64u = Base64.getUrlEncoder().withoutPadding()
            .encodeToString(payloadJson.toByteArray(StandardCharsets.UTF_8))
        val sigBytes = ByteArray(64) { sigByte }
        val sigB64u = Base64.getUrlEncoder().withoutPadding().encodeToString(sigBytes)
        val uri = if (asWebLink) {
            "https://app.vannevar.tech/#t=pair.$payloadB64u.$sigB64u"
        } else {
            "${PairingTicketCodec.URI_PREFIX}$payloadB64u.$sigB64u"
        }
        return uri to sigB64u
    }

    @Test
    fun parsesAndVerifiesBothDirectAndWebPairingLinks() {
        val (directUri, expectedSig) = buildTicket(asWebLink = false)
        val (webUri, _) = buildTicket(asWebLink = true)
        val verifier = PairingSignatureVerifier { dev, _, sig -> dev == deviceIdHex && sig == expectedSig }

        val r1 = PairingTicketCodec.parseAndVerify(directUri, nowMs + 1_000L, verifier)
        val r2 = PairingTicketCodec.parseAndVerify(webUri, nowMs + 1_000L, verifier)

        assertTrue(r1 is PairingParseOutcome.Verified)
        assertTrue(r2 is PairingParseOutcome.Verified)
        val t1 = (r1 as PairingParseOutcome.Verified).ticket
        val t2 = (r2 as PairingParseOutcome.Verified).ticket
        assertEquals("mac-studio", t1.hostId)
        assertEquals(deviceIdHex, t1.peerTicket)
        assertEquals(t1.rawUri, t2.rawUri)
    }

    @Test
    fun rejectsTamperedExpiredFutureAndInsecureRelayTickets() {
        val (validUri, expectedSig) = buildTicket()
        val strictVerifier = PairingSignatureVerifier { _, _, sig -> sig == expectedSig }

        // Expired ticket fails closed.
        val expired = PairingTicketCodec.parseAndVerify(validUri, nowMs + 120_000L, strictVerifier)
        assertTrue(expired is PairingParseOutcome.Rejected)
        assertEquals("expired_ticket", (expired as PairingParseOutcome.Rejected).code)

        // Future-dated ticket fails closed.
        val (futureUri, futureSig) = buildTicket(issuedAtMs = nowMs + 300_000L, expiresAtMs = nowMs + 600_000L)
        val future = PairingTicketCodec.parseAndVerify(
            futureUri,
            nowMs,
            PairingSignatureVerifier { _, _, sig -> sig == futureSig },
        )
        assertTrue(future is PairingParseOutcome.Rejected)
        assertEquals("not_yet_valid", (future as PairingParseOutcome.Rejected).code)

        // Tampered signature fails closed.
        val (badSigUri, _) = buildTicket(sigByte = 0x22)
        val tampered = PairingTicketCodec.parseAndVerify(badSigUri, nowMs + 1_000L, strictVerifier)
        assertTrue(tampered is PairingParseOutcome.Rejected)
        assertEquals("tampered_signature", (tampered as PairingParseOutcome.Rejected).code)

        // Plain HTTP non-loopback relay fails closed.
        val (badRelayUri, badRelaySig) = buildTicket(relayUrl = "http://relay.example.com")
        val badRelay = PairingTicketCodec.parseAndVerify(
            badRelayUri,
            nowMs + 1_000L,
            PairingSignatureVerifier { _, _, sig -> sig == badRelaySig },
        )
        assertTrue(badRelay is PairingParseOutcome.Rejected)
        assertEquals("invalid_relay_url", (badRelay as PairingParseOutcome.Rejected).code)
    }

    @Test
    fun vaultPersistsAndClearsPairingSecretsCleanly() {
        val vault = InMemorySecretVault()
        assertNull(vault.loadPairing())

        val record = PersistedPairingRecord(
            rawUri = "memex-pair://v1#abc.def",
            hostId = "mac-studio",
            deviceId = deviceIdHex,
            peerTicket = deviceIdHex,
            relayUrl = "https://relay.vannevar.tech",
            pairingSecret = "pair-test-secret-0123456789abcdef",
            clientSecretHex = "deadbeef",
        )
        vault.savePairing(record)
        val loaded = vault.loadPairing()
        assertNotNull(loaded)
        assertEquals(record, loaded)

        vault.clearPairing()
        assertNull(vault.loadPairing())
    }

    @Test
    fun p2pWireFramingAndSseChunkRoundTrip() {
        val frame = P2pWireFrameCodec.encodeRequestFrame(
            P2pFramedRequest(
                requestId = "req-9",
                method = "POST",
                path = "/v1/ext/items/7/reply",
                headers = mapOf("content-type" to "application/json"),
                body = """{"id":7,"expected_version":1,"comment":"ok"}""",
                pairingSecret = "pair-test-secret-0123456789abcdef",
            ),
        )
        val bodyLen = ByteBuffer.wrap(frame, 0, 4).int
        assertEquals(frame.size - 4, bodyLen)
        val decodedReq = JSONObject(String(frame, 4, bodyLen, StandardCharsets.UTF_8))
        assertEquals(P2pWireFrameCodec.PROTOCOL, decodedReq.getString("protocol"))
        assertEquals("/v1/ext/items/7/reply", decodedReq.getString("path"))

        // Build framed response and verify decode + truncation rejection.
        val respJson = JSONObject()
            .put("protocol", P2pWireFrameCodec.PROTOCOL)
            .put("request_id", "req-9")
            .put("status_code", 200)
            .put("headers", JSONObject().put("content-type", "application/json"))
            .put("body", """{"ok":true}""")
            .put("transport_path", "relay:https://relay.vannevar.tech")
            .toString()
            .toByteArray(StandardCharsets.UTF_8)
        val respFrame = ByteArrayOutputStream().apply {
            write(ByteBuffer.allocate(4).putInt(respJson.size).array())
            write(respJson)
        }.toByteArray()

        val decoded = P2pWireFrameCodec.decodeResponseFrame(respFrame)
        assertTrue(decoded is P2pTransportResult.Ok)
        assertEquals(200, (decoded as P2pTransportResult.Ok).data.statusCode)

        val truncated = P2pWireFrameCodec.decodeResponseFrame(respFrame.copyOf(respFrame.size - 3))
        assertTrue(truncated is P2pTransportResult.Err)
        assertEquals("framing_error", (truncated as P2pTransportResult.Err).code)

        // SSE chunk parsing skips keepalive comments and preserves sequence numbers.
        val sseEvents = P2pWireFrameCodec.parseSseChunk(
            ": keepalive\n\ndata: {\"seq\":11,\"kind\":\"needs_you\",\"entity_id\":\"item-11\",\"ts_ms\":500,\"payload\":{\"title\":\"Approve\"}}\n\n",
        )
        assertEquals(1, sseEvents.size)
        assertEquals(11L, sseEvents.first().seq)
        assertEquals("needs_you", sseEvents.first().kind)
    }

    @Test
    fun irohTransportReportsHonestConnectedAndDisconnectedBadges() {
        val (uri, expectedSig) = buildTicket()
        val vault = InMemorySecretVault()
        var peerOnline = true
        val fakeBackend = object : IrohP2pBackend {
            override fun connectPeer(
                rawTicket: String,
                clientSecretHex: String,
                nowMs: Long,
            ): P2pTransportResult<ConnectedIrohPeer> {
                if (!peerOnline) return P2pTransportResult.Err("peer_offline", "peer unreachable")
                return P2pTransportResult.Ok(
                    ConnectedIrohPeer(
                        sessionId = "iroh-sess-1",
                        hostId = "mac-studio",
                        deviceId = deviceIdHex,
                        remoteId = deviceIdHex,
                        relayUrl = "https://relay.vannevar.tech",
                        badgeLabel = ConnectionStatus.CONNECTED_IROH.badgeLabel,
                        transportPath = "direct:udp",
                        clientSecretHex = "abcd1234",
                    ),
                )
            }

            override fun request(
                sessionId: String,
                method: String,
                path: String,
                body: String,
            ): P2pTransportResult<P2pFramedResponse> {
                if (!peerOnline) return P2pTransportResult.Err("peer_offline", "peer dropped")
                return P2pTransportResult.Ok(
                    P2pFramedResponse(
                        requestId = "req-1",
                        statusCode = 200,
                        body = """{"ok":true,"protocol":"memex.ext_adapter.v1","adapter_kind":"memex-agentsd","online":true,"detail":"iroh","checked_at_ms":100}""",
                    ),
                )
            }

            override fun pollSse(sessionId: String, afterSeq: Long): P2pTransportResult<List<DaemonStreamEvent>> =
                if (!peerOnline) P2pTransportResult.Err("peer_offline", "peer dropped") else P2pTransportResult.Ok(emptyList())

            override fun disconnect(sessionId: String): P2pTransportResult<Unit> = P2pTransportResult.Ok(Unit)
        }

        val transport = IrohP2pDaemonTransport(
            vault = vault,
            backend = fakeBackend,
            signatureVerifier = PairingSignatureVerifier { _, _, sig -> sig == expectedSig },
        )
        assertEquals(ConnectionStatus.DISCONNECTED, transport.currentStatus())

        val paired = transport.pairAndConnect(uri, nowMs + 1_000L)
        assertTrue(paired is P2pTransportResult.Ok)
        assertEquals(ConnectionStatus.CONNECTED_IROH, transport.currentStatus())
        assertEquals("CONNECTED (iroh)", transport.currentStatus().badgeLabel)
        assertNotNull(vault.loadPairing())

        val client = ExternalDaemonClient(baseUrl = "", tokenProvider = { null }, p2pTransport = transport)
        assertEquals(TransportMode.IROH_P2P, client.transportMode())
        val health = runBlocking { client.fetchHealth() }
        assertTrue(health.isSuccess)
        assertEquals(ConnectionStatus.CONNECTED_IROH, client.connectionStatus.value)

        // When peer drops offline, transport and client fail closed to DISCONNECTED.
        peerOnline = false
        val failedHealth = runBlocking { client.fetchHealth() }
        assertFalse(failedHealth.isSuccess)
        assertEquals(ConnectionStatus.DISCONNECTED, client.connectionStatus.value)
        assertEquals(ConnectionStatus.DISCONNECTED, transport.currentStatus())
    }
}
