package tech.vannevar.fullapp

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import org.json.JSONArray
import org.json.JSONObject
import java.io.ByteArrayOutputStream
import java.net.URI
import java.nio.ByteBuffer
import java.nio.charset.StandardCharsets
import java.security.KeyStore
import java.util.Base64
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

// r[impl android.iroh.qr-pairing]
// r[impl android.iroh.p2p-transport]

/**
 * JNI bridge to `host/android/core/src/p2p.rs` inside `libnina.so`.
 * Uses an explicit [LoadState] so pure-JVM unit tests run without loading
 * native Android `.so` libraries.
 */
object IrohP2pNative {
    sealed interface LoadState {
        data object Loaded : LoadState
        data class Unavailable(val reason: String) : LoadState
    }

    val loadState: LoadState by lazy {
        runCatching {
            System.loadLibrary("nina")
            LoadState.Loaded
        }.getOrElse { err ->
            LoadState.Unavailable(err.message ?: err.javaClass.simpleName)
        }
    }

    @JvmStatic
    external fun nativeVerifyPairingTicket(rawTicket: String, nowMs: Long): String

    @JvmStatic
    external fun nativeConnectPeer(requestJson: String): String

    @JvmStatic
    external fun nativeRequest(requestJson: String): String

    @JvmStatic
    external fun nativePollSse(requestJson: String): String

    @JvmStatic
    external fun nativeDisconnect(sessionId: String): String
}

/** Explicit sealed outcome for QR pairing ticket verification (zero sentinels). */
sealed interface PairingParseOutcome {
    data class Verified(val ticket: VerifiedPairingTicketModel) : PairingParseOutcome
    data class Rejected(val code: String, val message: String) : PairingParseOutcome
}

/** Explicit sealed outcome for encrypted `iroh` P2P transport calls. */
sealed interface P2pTransportResult<out T> {
    data class Ok<T>(val data: T) : P2pTransportResult<T>
    data class Err(val code: String, val message: String) : P2pTransportResult<Nothing>
}

data class VerifiedPairingTicketModel(
    val ticketId: String,
    val hostId: String,
    val deviceId: String,
    val peerTicket: String,
    val relayUrl: String,
    val daemonAlpn: String,
    val pairingSecret: String,
    val issuedAtMs: Long,
    val expiresAtMs: Long,
    val rawUri: String,
    val signatureB64u: String,
)

data class PersistedPairingRecord(
    val rawUri: String,
    val hostId: String,
    val deviceId: String,
    val peerTicket: String,
    val relayUrl: String,
    val pairingSecret: String,
    val clientSecretHex: String = "",
)

data class ConnectedIrohPeer(
    val sessionId: String,
    val hostId: String,
    val deviceId: String,
    val remoteId: String,
    val relayUrl: String,
    val badgeLabel: String,
    val transportPath: String,
    val clientSecretHex: String,
)

data class P2pFramedRequest(
    val requestId: String,
    val method: String,
    val path: String,
    val headers: Map<String, String> = emptyMap(),
    val body: String = "",
    val pairingSecret: String = "",
)

data class P2pFramedResponse(
    val requestId: String,
    val statusCode: Int,
    val headers: Map<String, String> = emptyMap(),
    val body: String = "",
    val transportPath: String = "iroh",
)

/**
 * Pure-JVM signature verification callback so unit tests can supply a
 * deterministic verifier while Android production calls `IrohP2pNative`
 * (Ed25519 via `literate-seal`).
 */
fun interface PairingSignatureVerifier {
    fun verify(deviceId: String, payloadB64u: String, signatureB64u: String): Boolean
}

/**
 * Pure-JVM QR pairing ticket parser and validator matching `memex.pair.v1`.
 * Fails closed on empty, malformed, tampered, expired, future-dated, or
 * insecure-relay tickets.
 */
object PairingTicketCodec {
    const val PROTOCOL = "memex.pair.v1"
    const val URI_PREFIX = "memex-pair://v1#"
    const val FRAGMENT_MARKER = "#t=pair."
    const val MAX_CLOCK_SKEW_MS = 60_000L

    fun isPairingUri(raw: String): Boolean {
        val t = raw.trim()
        return t.startsWith(URI_PREFIX) ||
            t.contains(FRAGMENT_MARKER) ||
            t.startsWith("pair.")
    }

    fun isAllowedRelayUrl(rawUrl: String): Boolean {
        val trimmed = rawUrl.trim()
        if (trimmed.isEmpty()) return true
        if (trimmed.any { it.isWhitespace() }) return false
        val uri = runCatching { URI(trimmed) }.getOrNull() ?: return false
        val scheme = uri.scheme?.lowercase() ?: return false
        val host = uri.host?.lowercase()?.removePrefix("[")?.removeSuffix("]") ?: return false
        if (host.isEmpty()) return false
        return when (scheme) {
            "https" -> true
            "http" -> host == "127.0.0.1" || host == "localhost" || host == "::1" || host == "10.0.2.2"
            else -> false
        }
    }

    /**
     * Parse and verify a `memex.pair.v1` QR ticket.
     *
     * When [signatureVerifier] is null, calls `IrohP2pNative.nativeVerifyPairingTicket`
     * so Ed25519 verification is enforced in Rust (`literate-seal`); if the
     * native library is unavailable and no verifier is injected, fails closed.
     */
    fun parseAndVerify(
        rawInput: String,
        nowMs: Long = System.currentTimeMillis(),
        signatureVerifier: PairingSignatureVerifier? = null,
    ): PairingParseOutcome {
        val trimmed = rawInput.trim()
        if (trimmed.isEmpty()) {
            return PairingParseOutcome.Rejected("empty_ticket", "QR pairing ticket is empty.")
        }
        if (trimmed.any { it.isWhitespace() }) {
            return PairingParseOutcome.Rejected("invalid_format", "QR pairing ticket must not contain whitespace.")
        }
        val body = when {
            trimmed.startsWith(URI_PREFIX) -> trimmed.removePrefix(URI_PREFIX)
            trimmed.contains(FRAGMENT_MARKER) -> {
                val idx = trimmed.indexOf(FRAGMENT_MARKER)
                val prefix = trimmed.substring(0, idx)
                if (!prefix.startsWith("https://") && !prefix.startsWith("http://")) {
                    return PairingParseOutcome.Rejected("invalid_format", "Pairing link must start with https:// or http://.")
                }
                trimmed.substring(idx + FRAGMENT_MARKER.length)
            }
            trimmed.startsWith("pair.") -> trimmed.removePrefix("pair.")
            else -> return PairingParseOutcome.Rejected("invalid_format", "Expected memex-pair://v1# or #t=pair. ticket.")
        }

        val dotIdx = body.indexOf('.')
        if (dotIdx <= 0 || dotIdx == body.lastIndex || body.indexOf('.', dotIdx + 1) >= 0) {
            return PairingParseOutcome.Rejected("invalid_format", "Malformed signed pairing ticket envelope.")
        }
        val payloadB64u = body.substring(0, dotIdx)
        val sigB64u = body.substring(dotIdx + 1)

        val payloadBytes = runCatching { Base64.getUrlDecoder().decode(payloadB64u) }.getOrNull()
            ?: return PairingParseOutcome.Rejected("invalid_encoding", "Ticket payload is not valid base64url.")
        val sigBytes = runCatching { Base64.getUrlDecoder().decode(sigB64u) }.getOrNull()
            ?: return PairingParseOutcome.Rejected("invalid_encoding", "Ticket signature is not valid base64url.")
        if (sigBytes.size != 64) {
            return PairingParseOutcome.Rejected("tampered_signature", "Ed25519 signature must be 64 bytes.")
        }

        val obj = runCatching { JSONObject(String(payloadBytes, StandardCharsets.UTF_8)) }.getOrNull()
            ?: return PairingParseOutcome.Rejected("invalid_encoding", "Ticket payload is not valid JSON.")

        val version = obj.optInt("v", -1)
        val protocol = obj.optString("protocol", "")
        if (version != 1 || protocol != PROTOCOL) {
            return PairingParseOutcome.Rejected("unsupported_version", "Unsupported pairing ticket v=$version protocol=$protocol.")
        }

        val ticketId = obj.optString("ticket_id", "").trim()
        val hostId = obj.optString("host_id", "").trim()
        val deviceId = obj.optString("device_id", "").trim()
        val peerTicket = obj.optString("peer_ticket", "").trim()
        val relayUrl = obj.optString("relay_url", "").trim()
        val daemonAlpn = obj.optString("daemon_alpn", "lit/page-sync/1").trim()
        val pairingSecret = obj.optString("pairing_secret", "").trim()
        val issuedAtMs = obj.optLong("issued_at_ms", 0L)
        val expiresAtMs = obj.optLong("expires_at_ms", 0L)

        if (ticketId.isEmpty() || deviceId.length != 64 || peerTicket.isEmpty()) {
            return PairingParseOutcome.Rejected("invalid_ticket", "Ticket is missing required peer identity fields.")
        }
        if (pairingSecret.length < 16) {
            return PairingParseOutcome.Rejected("empty_pairing_secret", "Pairing secret is missing or too short.")
        }
        if (!isAllowedRelayUrl(relayUrl)) {
            return PairingParseOutcome.Rejected("invalid_relay_url", "Relay URL must use https:// or loopback http://.")
        }
        if (nowMs > expiresAtMs) {
            return PairingParseOutcome.Rejected("expired_ticket", "QR pairing ticket expired.")
        }
        if (issuedAtMs > nowMs + MAX_CLOCK_SKEW_MS) {
            return PairingParseOutcome.Rejected("not_yet_valid", "QR pairing ticket timestamp is in the future.")
        }

        val sigOk = if (signatureVerifier != null) {
            signatureVerifier.verify(deviceId, payloadB64u, sigB64u)
        } else {
            verifySignatureViaNative(trimmed, nowMs)
        }
        if (!sigOk) {
            return PairingParseOutcome.Rejected("tampered_signature", "Pairing ticket signature verification failed.")
        }

        return PairingParseOutcome.Verified(
            VerifiedPairingTicketModel(
                ticketId = ticketId,
                hostId = hostId.ifEmpty { "local-host" },
                deviceId = deviceId,
                peerTicket = peerTicket,
                relayUrl = relayUrl,
                daemonAlpn = daemonAlpn.ifEmpty { "lit/page-sync/1" },
                pairingSecret = pairingSecret,
                issuedAtMs = issuedAtMs,
                expiresAtMs = expiresAtMs,
                rawUri = "$URI_PREFIX$payloadB64u.$sigB64u",
                signatureB64u = sigB64u,
            ),
        )
    }

    private fun verifySignatureViaNative(rawTicket: String, nowMs: Long): Boolean {
        if (IrohP2pNative.loadState !is IrohP2pNative.LoadState.Loaded) {
            return false
        }
        val rawResp = runCatching { IrohP2pNative.nativeVerifyPairingTicket(rawTicket, nowMs) }.getOrNull()
            ?: return false
        val obj = runCatching { JSONObject(rawResp) }.getOrNull() ?: return false
        return obj.optString("status") == "ok"
    }
}

/**
 * Pure-JVM 4-byte length-prefixed JSON wire frame + SSE chunk codec matching
 * `host/android/core/src/p2p.rs` (`memex.iroh.rpc.v1`).
 */
object P2pWireFrameCodec {
    const val PROTOCOL = "memex.iroh.rpc.v1"
    const val MAX_FRAME_BYTES = 4 * 1024 * 1024

    fun encodeRequestFrame(req: P2pFramedRequest): ByteArray {
        val headersObj = JSONObject()
        req.headers.forEach { (k, v) -> headersObj.put(k, v) }
        val payload = JSONObject()
            .put("protocol", PROTOCOL)
            .put("request_id", req.requestId)
            .put("method", req.method)
            .put("path", req.path)
            .put("headers", headersObj)
            .put("body", req.body)
            .put("pairing_secret", req.pairingSecret)
            .toString()
            .toByteArray(StandardCharsets.UTF_8)
        require(payload.size <= MAX_FRAME_BYTES) { "P2P request frame exceeds $MAX_FRAME_BYTES bytes" }
        val out = ByteArrayOutputStream(4 + payload.size)
        out.write(ByteBuffer.allocate(4).putInt(payload.size).array())
        out.write(payload)
        return out.toByteArray()
    }

    fun decodeResponseFrame(frame: ByteArray): P2pTransportResult<P2pFramedResponse> {
        if (frame.size < 4) {
            return P2pTransportResult.Err("framing_error", "P2P response header truncated.")
        }
        val len = ByteBuffer.wrap(frame, 0, 4).int
        if (len <= 0 || len > MAX_FRAME_BYTES || frame.size != 4 + len) {
            return P2pTransportResult.Err("framing_error", "P2P response length mismatch: header=$len actual=${frame.size - 4}.")
        }
        val obj = runCatching {
            JSONObject(String(frame, 4, len, StandardCharsets.UTF_8))
        }.getOrNull() ?: return P2pTransportResult.Err("framing_error", "P2P response JSON malformed.")
        if (obj.optString("protocol") != PROTOCOL) {
            return P2pTransportResult.Err("framing_error", "Unexpected P2P response protocol '${obj.optString("protocol")}'.")
        }
        val headers = mutableMapOf<String, String>()
        obj.optJSONObject("headers")?.let { hObj ->
            val keys = hObj.keys()
            while (keys.hasNext()) {
                val k = keys.next()
                headers[k] = hObj.optString(k, "")
            }
        }
        return P2pTransportResult.Ok(
            P2pFramedResponse(
                requestId = obj.optString("request_id", ""),
                statusCode = obj.optInt("status_code", 0),
                headers = headers,
                body = obj.optString("body", ""),
                transportPath = obj.optString("transport_path", "iroh"),
            ),
        )
    }

    fun parseSseChunk(rawChunk: String): List<DaemonStreamEvent> {
        val out = mutableListOf<DaemonStreamEvent>()
        val dataBuf = StringBuilder()
        for (rawLine in rawChunk.lines() + listOf("")) {
            val line = rawLine.trimEnd('\r')
            when {
                line.startsWith(":") -> continue
                line.startsWith("data:") -> {
                    if (dataBuf.isNotEmpty()) dataBuf.append('\n')
                    dataBuf.append(line.removePrefix("data:").trim())
                }
                line.isEmpty() && dataBuf.isNotEmpty() -> {
                    val ev = DaemonJsonCodec.parseStreamEvent(dataBuf.toString())
                    dataBuf.clear()
                    if (ev != null) out += ev
                }
            }
        }
        return out
    }
}

/**
 * Abstraction for encrypted persistence of the paired `iroh` daemon ticket
 * and pairing secret. Production uses [AndroidKeyStorePairingVault]; pure-JVM
 * unit tests use [InMemorySecretVault].
 */
interface SecretVault {
    fun savePairing(record: PersistedPairingRecord)
    fun loadPairing(): PersistedPairingRecord?
    fun clearPairing()
}

/** Pure-JVM deterministic vault for unit testing persistence & clear behavior. */
class InMemorySecretVault : SecretVault {
    private var stored: String? = null

    override fun savePairing(record: PersistedPairingRecord) {
        stored = encodePairingRecord(record)
    }

    override fun loadPairing(): PersistedPairingRecord? =
        stored?.let { decodePairingRecord(it) }

    override fun clearPairing() {
        stored = null
    }
}

private fun encodePairingRecord(record: PersistedPairingRecord): String =
    JSONObject()
        .put("raw_uri", record.rawUri)
        .put("host_id", record.hostId)
        .put("device_id", record.deviceId)
        .put("peer_ticket", record.peerTicket)
        .put("relay_url", record.relayUrl)
        .put("pairing_secret", record.pairingSecret)
        .put("client_secret_hex", record.clientSecretHex)
        .toString()

private fun decodePairingRecord(json: String): PersistedPairingRecord? = runCatching {
    val obj = JSONObject(json)
    val secret = obj.optString("pairing_secret", "").trim()
    val peerTicket = obj.optString("peer_ticket", "").trim()
    if (secret.isEmpty() || peerTicket.isEmpty()) return null
    PersistedPairingRecord(
        rawUri = obj.optString("raw_uri", ""),
        hostId = obj.optString("host_id", "local-host"),
        deviceId = obj.optString("device_id", ""),
        peerTicket = peerTicket,
        relayUrl = obj.optString("relay_url", ""),
        pairingSecret = secret,
        clientSecretHex = obj.optString("client_secret_hex", ""),
    )
}.getOrNull()

/**
 * Hardware-backed AndroidKeyStore AES-256-GCM vault storing the paired `iroh`
 * daemon ticket, pairing secret, and local client key seed.
 */
class AndroidKeyStorePairingVault(context: Context) : SecretVault {
    private val prefs = context.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    override fun savePairing(record: PersistedPairingRecord) {
        val plaintext = encodePairingRecord(record).toByteArray(StandardCharsets.UTF_8)
        val cipher = Cipher.getInstance(TRANSFORMATION)
        cipher.init(Cipher.ENCRYPT_MODE, getOrCreateKey())
        val iv = android.util.Base64.encodeToString(cipher.iv, android.util.Base64.NO_WRAP)
        val ct = android.util.Base64.encodeToString(cipher.doFinal(plaintext), android.util.Base64.NO_WRAP)
        prefs.edit().putString(KEY_IV, iv).putString(KEY_CT, ct).apply()
    }

    override fun loadPairing(): PersistedPairingRecord? {
        val ivRaw = prefs.getString(KEY_IV, null) ?: return null
        val ctRaw = prefs.getString(KEY_CT, null) ?: return null
        return runCatching {
            val iv = android.util.Base64.decode(ivRaw, android.util.Base64.NO_WRAP)
            val ct = android.util.Base64.decode(ctRaw, android.util.Base64.NO_WRAP)
            val cipher = Cipher.getInstance(TRANSFORMATION)
            cipher.init(Cipher.DECRYPT_MODE, getOrCreateKey(), GCMParameterSpec(128, iv))
            val json = String(cipher.doFinal(ct), StandardCharsets.UTF_8)
            decodePairingRecord(json)
        }.getOrNull()
    }

    override fun clearPairing() {
        prefs.edit().remove(KEY_IV).remove(KEY_CT).apply()
    }

    private fun getOrCreateKey(): SecretKey {
        val store = KeyStore.getInstance(ANDROID_KEYSTORE).apply { load(null) }
        val existing = store.getKey(KEY_ALIAS, null)
        if (existing is SecretKey) return existing
        val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, ANDROID_KEYSTORE)
        val spec = KeyGenParameterSpec.Builder(
            KEY_ALIAS,
            KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT,
        )
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .build()
        generator.init(spec)
        return generator.generateKey()
    }

    companion object {
        private const val PREFS_NAME = "fullapp_iroh_pairing_prefs"
        private const val KEY_IV = "pair_iv"
        private const val KEY_CT = "pair_ct"
        private const val ANDROID_KEYSTORE = "AndroidKeyStore"
        private const val KEY_ALIAS = "fullapp_iroh_pairing_key"
        private const val TRANSFORMATION = "AES/GCM/NoPadding"
    }
}

/** Injectable backend for `IrohP2pDaemonTransport` (native JNI or JVM test double). */
interface IrohP2pBackend {
    fun connectPeer(rawTicket: String, clientSecretHex: String, nowMs: Long): P2pTransportResult<ConnectedIrohPeer>
    fun request(sessionId: String, method: String, path: String, body: String): P2pTransportResult<P2pFramedResponse>
    fun pollSse(sessionId: String, afterSeq: Long): P2pTransportResult<List<DaemonStreamEvent>>
    fun disconnect(sessionId: String): P2pTransportResult<Unit>
}

object NativeIrohP2pBackend : IrohP2pBackend {
    override fun connectPeer(
        rawTicket: String,
        clientSecretHex: String,
        nowMs: Long,
    ): P2pTransportResult<ConnectedIrohPeer> {
        if (IrohP2pNative.loadState !is IrohP2pNative.LoadState.Loaded) {
            return P2pTransportResult.Err("native_unavailable", "Native iroh library (libnina.so) is not loaded.")
        }
        val req = JSONObject()
            .put("raw_ticket", rawTicket)
            .put("client_secret_hex", clientSecretHex)
            .put("now_ms", nowMs)
            .toString()
        val raw = runCatching { IrohP2pNative.nativeConnectPeer(req) }.getOrElse { err ->
            return P2pTransportResult.Err("jni_exception", err.message ?: "nativeConnectPeer failed")
        }
        return parseEnvelope(raw) { data ->
            ConnectedIrohPeer(
                sessionId = data.getString("session_id"),
                hostId = data.optString("host_id", "local-host"),
                deviceId = data.optString("device_id", ""),
                remoteId = data.optString("remote_id", ""),
                relayUrl = data.optString("relay_url", ""),
                badgeLabel = data.optString("badge_label", ConnectionStatus.CONNECTED_IROH.badgeLabel),
                transportPath = data.optString("transport_path", "iroh"),
                clientSecretHex = data.optString("client_secret_hex", clientSecretHex),
            )
        }
    }

    override fun request(
        sessionId: String,
        method: String,
        path: String,
        body: String,
    ): P2pTransportResult<P2pFramedResponse> {
        if (IrohP2pNative.loadState !is IrohP2pNative.LoadState.Loaded) {
            return P2pTransportResult.Err("native_unavailable", "Native iroh library (libnina.so) is not loaded.")
        }
        val req = JSONObject()
            .put("session_id", sessionId)
            .put("method", method)
            .put("path", path)
            .put("body", body)
            .toString()
        val raw = runCatching { IrohP2pNative.nativeRequest(req) }.getOrElse { err ->
            return P2pTransportResult.Err("jni_exception", err.message ?: "nativeRequest failed")
        }
        return parseEnvelope(raw) { data ->
            P2pFramedResponse(
                requestId = data.optString("request_id", ""),
                statusCode = data.optInt("status_code", 0),
                body = data.optString("body", ""),
                transportPath = data.optString("transport_path", "iroh"),
            )
        }
    }

    override fun pollSse(sessionId: String, afterSeq: Long): P2pTransportResult<List<DaemonStreamEvent>> {
        if (IrohP2pNative.loadState !is IrohP2pNative.LoadState.Loaded) {
            return P2pTransportResult.Err("native_unavailable", "Native iroh library (libnina.so) is not loaded.")
        }
        val req = JSONObject()
            .put("session_id", sessionId)
            .put("after_seq", afterSeq)
            .toString()
        val raw = runCatching { IrohP2pNative.nativePollSse(req) }.getOrElse { err ->
            return P2pTransportResult.Err("jni_exception", err.message ?: "nativePollSse failed")
        }
        return parseEnvelope(raw) { data ->
            val arr = data.optJSONArray("frames") ?: JSONArray()
            val events = mutableListOf<DaemonStreamEvent>()
            for (i in 0 until arr.length()) {
                val frameObj = arr.optJSONObject(i) ?: continue
                val ev = DaemonJsonCodec.parseStreamEvent(frameObj.optString("data", ""))
                if (ev != null) events += ev
            }
            events
        }
    }

    override fun disconnect(sessionId: String): P2pTransportResult<Unit> {
        if (IrohP2pNative.loadState !is IrohP2pNative.LoadState.Loaded) {
            return P2pTransportResult.Err("native_unavailable", "Native iroh library (libnina.so) is not loaded.")
        }
        val raw = runCatching { IrohP2pNative.nativeDisconnect(sessionId) }.getOrElse { err ->
            return P2pTransportResult.Err("jni_exception", err.message ?: "nativeDisconnect failed")
        }
        return parseEnvelope(raw) { Unit }
    }

    private fun <T> parseEnvelope(raw: String, decode: (JSONObject) -> T): P2pTransportResult<T> {
        val obj = runCatching { JSONObject(raw) }.getOrNull()
            ?: return P2pTransportResult.Err("bad_json", "Invalid JSON from native iroh bridge.")
        return when (obj.optString("status")) {
            "ok" -> runCatching { decode(obj.getJSONObject("data")) }.fold(
                onSuccess = { P2pTransportResult.Ok(it) },
                onFailure = { P2pTransportResult.Err("decode_error", it.message ?: "decode failed") },
            )
            else -> {
                val err = obj.optJSONObject("error")
                P2pTransportResult.Err(
                    code = err?.optString("code", "p2p_error").orEmpty().ifEmpty { "p2p_error" },
                    message = err?.optString("message", "P2P bridge error").orEmpty().ifEmpty { "P2P bridge error" },
                )
            }
        }
    }
}

/**
 * Stateful encrypted `iroh` P2P transport session that verifies QR tickets,
 * persists secrets in [SecretVault], dials the remote daemon peer, and fails
 * closed to [ConnectionStatus.DISCONNECTED] whenever the peer is offline.
 */
class IrohP2pDaemonTransport(
    private val vault: SecretVault,
    private val backend: IrohP2pBackend = NativeIrohP2pBackend,
    private val signatureVerifier: PairingSignatureVerifier? = null,
) {
    @Volatile
    private var activePeer: ConnectedIrohPeer? = null

    fun activeSession(): ConnectedIrohPeer? = activePeer

    fun currentStatus(): ConnectionStatus =
        if (activePeer != null) ConnectionStatus.CONNECTED_IROH else ConnectionStatus.DISCONNECTED

    /**
     * Verify a scanned/pasted QR ticket, connect over encrypted `iroh`, and
     * persist the pairing secret in [SecretVault] ONLY after verification passes.
     */
    fun pairAndConnect(
        rawQrTicket: String,
        nowMs: Long = System.currentTimeMillis(),
    ): P2pTransportResult<ConnectedIrohPeer> {
        val parsed = PairingTicketCodec.parseAndVerify(rawQrTicket, nowMs, signatureVerifier)
        if (parsed is PairingParseOutcome.Rejected) {
            activePeer = null
            return P2pTransportResult.Err(parsed.code, parsed.message)
        }
        val verified = (parsed as PairingParseOutcome.Verified).ticket
        val existingClientSecret = vault.loadPairing()?.clientSecretHex.orEmpty()
        return when (val conn = backend.connectPeer(verified.rawUri, existingClientSecret, nowMs)) {
            is P2pTransportResult.Ok -> {
                activePeer = conn.data
                vault.savePairing(
                    PersistedPairingRecord(
                        rawUri = verified.rawUri,
                        hostId = verified.hostId,
                        deviceId = verified.deviceId,
                        peerTicket = verified.peerTicket,
                        relayUrl = verified.relayUrl,
                        pairingSecret = verified.pairingSecret,
                        clientSecretHex = conn.data.clientSecretHex,
                    ),
                )
                conn
            }
            is P2pTransportResult.Err -> {
                activePeer = null
                conn
            }
        }
    }

    /** Reconnect using a previously Keystore-persisted pairing record. */
    fun reconnectPersisted(nowMs: Long = System.currentTimeMillis()): P2pTransportResult<ConnectedIrohPeer> {
        val saved = vault.loadPairing()
            ?: return P2pTransportResult.Err("not_paired", "No persisted iroh pairing record found.")
        return when (val conn = backend.connectPeer(saved.rawUri, saved.clientSecretHex, nowMs)) {
            is P2pTransportResult.Ok -> {
                activePeer = conn.data
                conn
            }
            is P2pTransportResult.Err -> {
                activePeer = null
                conn
            }
        }
    }

    fun request(method: String, path: String, body: String = ""): P2pTransportResult<P2pFramedResponse> {
        val peer = activePeer
            ?: return P2pTransportResult.Err("peer_offline", "iroh P2P peer is DISCONNECTED.")
        val res = backend.request(peer.sessionId, method, path, body)
        if (res is P2pTransportResult.Err && (res.code == "peer_offline" || res.code == "session_not_found")) {
            activePeer = null
        }
        return res
    }

    fun pollSse(afterSeq: Long): P2pTransportResult<List<DaemonStreamEvent>> {
        val peer = activePeer
            ?: return P2pTransportResult.Err("peer_offline", "iroh P2P peer is DISCONNECTED.")
        val res = backend.pollSse(peer.sessionId, afterSeq)
        if (res is P2pTransportResult.Err && (res.code == "peer_offline" || res.code == "session_not_found")) {
            activePeer = null
        }
        return res
    }

    fun disconnect(clearSavedPairing: Boolean = false) {
        val peer = activePeer
        activePeer = null
        if (peer != null) {
            backend.disconnect(peer.sessionId)
        }
        if (clearSavedPairing) {
            vault.clearPairing()
        }
    }
}
