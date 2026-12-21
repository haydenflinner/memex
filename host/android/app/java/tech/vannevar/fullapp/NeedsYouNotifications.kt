package tech.vannevar.fullapp

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.RemoteInput
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.graphics.drawable.Icon
import android.net.Uri
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import org.json.JSONObject

// r[impl android.iroh.needs-you-push]

/** High-signal alert categories permitted to interrupt the user on Android. */
enum class NeedsYouAlertKind(val wireKind: String) {
    NEEDS_YOU_ASK("needs_you"),
    HIGH_ESCALATION("high_escalation"),
    DIRECT_REPLY("direct_reply"),
}

data class NeedsYouAlert(
    val notificationId: Int,
    val dedupKey: String,
    val kind: NeedsYouAlertKind,
    val title: String,
    val body: String,
    val itemId: Long?,
    val expectedVersion: Long,
    val deepLinkUri: String,
)

/** Explicit sealed filter outcome so background chatter is deterministically muted. */
sealed interface NeedsYouPushDecision {
    data class Deliver(val alert: NeedsYouAlert) : NeedsYouPushDecision
    data class Muted(val reason: String) : NeedsYouPushDecision
    data class Rejected(val code: String, val message: String) : NeedsYouPushDecision
}

/**
 * Pure-JVM strict Needs-You push notification filter.
 *
 * Fires ONLY on:
 * - `needs_you` / `needs-you` / `ask` / `approval` asks
 * - `[HIGH]` escalations (`severity == "high"` or `[HIGH]` tag)
 * - `direct_reply` messages
 *
 * All background chatter (`text_delta`, `tool_call`, `tool_call_updated`,
 * `heartbeat`, `state`, `quota`, `worker_progress`, non-high escalations) is
 * strictly muted.
 */
object NeedsYouNotificationFilter {
    const val CHANNEL_ID = "memex_needs_you"
    const val CHANNEL_NAME = "Needs You Alerts"
    const val DEEP_LINK_BASE = "memex-app://needs-you"
    const val KEY_QUICK_REPLY = "memex_needs_you_reply_text"
    const val ACTION_QUICK_REPLY = "tech.vannevar.fullapp.ACTION_NEEDS_YOU_QUICK_REPLY"
    const val EXTRA_ITEM_ID = "memex.needs_you.item_id"
    const val EXTRA_ITEM_VERSION = "memex.needs_you.item_version"
    const val EXTRA_NOTIFICATION_ID = "memex.needs_you.notification_id"
    const val FRESH_PUSH_MS = 300_000L

    private val secretMarkers = listOf("sk-ant-", "sk-proj-", "ghp_", "cog_", "WINDSURF_API_KEY=", "GEMINI_API_KEY=")

    fun buildDeepLink(itemId: Long?): String =
        if (itemId != null && itemId > 0L) "$DEEP_LINK_BASE?item_id=$itemId" else DEEP_LINK_BASE

    fun scrubText(raw: String, maxChars: Int): String {
        val trimmed = raw.trim()
        if (trimmed.isEmpty()) return ""
        val safe = if (secretMarkers.any { trimmed.contains(it) }) {
            "[REDACTED — open Memex to inspect securely]"
        } else {
            trimmed
        }
        return if (safe.length > maxChars) safe.take(maxChars) + "…" else safe
    }

    fun classifyPushPayload(rawJson: String, nowMs: Long = System.currentTimeMillis()): NeedsYouPushDecision {
        val obj = runCatching { JSONObject(rawJson) }.getOrNull()
            ?: return NeedsYouPushDecision.Rejected("malformed_json", "Push payload is not valid JSON.")

        val atMs = obj.optLong("at", 0L)
        if (atMs > 0L && (nowMs - atMs > FRESH_PUSH_MS || atMs - nowMs > FRESH_PUSH_MS)) {
            return NeedsYouPushDecision.Rejected("stale_push", "Push alert timestamp outside freshness window.")
        }

        val kindRaw = obj.optString("kind", obj.optString("t", "")).trim().lowercase()
        val payload = obj.optJSONObject("payload") ?: obj
        val titleRaw = payload.optString("title", payload.optString("subject", obj.optString("title", "")))
        val bodyRaw = payload.optString(
            "body",
            payload.optString("prompt", payload.optString("summary", payload.optString("text", obj.optString("body", "")))),
        )
        val severity = payload.optString("severity", obj.optString("severity", "")).trim().lowercase()

        val kind = when (kindRaw) {
            "needs_you", "needs-you", "ask" -> NeedsYouAlertKind.NEEDS_YOU_ASK
            "approval" -> {
                if (!payload.has("request")) {
                    return NeedsYouPushDecision.Muted("approval resolution muted")
                }
                NeedsYouAlertKind.NEEDS_YOU_ASK
            }
            "escalation" -> {
                val isHigh = severity == "high" || titleRaw.contains("[HIGH]") || bodyRaw.contains("[HIGH]")
                if (!isHigh) {
                    return NeedsYouPushDecision.Muted("non-HIGH escalation muted")
                }
                NeedsYouAlertKind.HIGH_ESCALATION
            }
            "direct_reply", "direct-reply" -> NeedsYouAlertKind.DIRECT_REPLY
            "ring" -> return NeedsYouPushDecision.Muted("voice call ring handled by PushRing")
            "" -> return NeedsYouPushDecision.Rejected("missing_kind", "Push payload missing kind.")
            else -> return NeedsYouPushDecision.Muted("background chatter '$kindRaw' muted")
        }

        val itemIdRaw = payload.optLong("item_id", obj.optLong("item_id", -1L))
        val itemId = if (itemIdRaw > 0L) itemIdRaw else null
        val version = payload.optLong("version", obj.optLong("version", 1L)).coerceAtLeast(1L)

        val defaultTitle = when (kind) {
            NeedsYouAlertKind.NEEDS_YOU_ASK -> "Needs You"
            NeedsYouAlertKind.HIGH_ESCALATION -> "[HIGH] Escalation"
            NeedsYouAlertKind.DIRECT_REPLY -> "Direct Reply"
        }
        val title = scrubText(titleRaw, 80).ifEmpty { defaultTitle }
        val body = scrubText(bodyRaw, 180).ifEmpty { "Tap to respond in Memex." }
        val dedupKey = payload.optString("ask_id", payload.optString("mail_id", ""))
            .ifBlank { obj.optString("tag", "") }
            .ifBlank {
                val seq = obj.optLong("seq", -1L)
                if (seq >= 0L) "seq:$seq" else "${kind.wireKind}:$itemId:$title"
            }
        val notifId = 4100 + (dedupKey.hashCode() and 0x0FFF)

        return NeedsYouPushDecision.Deliver(
            NeedsYouAlert(
                notificationId = notifId,
                dedupKey = dedupKey,
                kind = kind,
                title = title,
                body = body,
                itemId = itemId,
                expectedVersion = version,
                deepLinkUri = buildDeepLink(itemId),
            ),
        )
    }

    fun classifyStreamEvent(event: DaemonStreamEvent): NeedsYouPushDecision {
        val payloadObj = runCatching { JSONObject(event.payloadJson) }.getOrElse { JSONObject() }
        val envelope = JSONObject()
            .put("seq", event.seq)
            .put("kind", event.kind)
            .put("entity_id", event.entityId)
            .put("payload", payloadObj)
        return classifyPushPayload(envelope.toString(), nowMs = event.tsMs.takeIf { it > 0L } ?: System.currentTimeMillis())
    }

    fun buildQuickReplyUpdate(itemId: Long, expectedVersion: Long, replyText: String): ItemUpdatePayload? {
        val trimmed = replyText.trim()
        if (itemId <= 0L || expectedVersion < 1L || trimmed.isEmpty()) return null
        return ItemUpdatePayload(
            id = itemId,
            expectedVersion = expectedVersion,
            status = ItemLifecycleStatus.IN_PROGRESS,
            comment = trimmed,
        )
    }
}

/**
 * Android OS notification channel + Quick-Reply + `memex-app://needs-you`
 * deep-link manager for Needs-You alerts.
 */
object NeedsYouNotificationManager {
    private val seenKeys = linkedSetOf<String>()

    fun ensureChannel(context: Context): NotificationManager {
        val manager = context.getSystemService(NotificationManager::class.java)
        val existing = manager.getNotificationChannel(NeedsYouNotificationFilter.CHANNEL_ID)
        if (existing == null) {
            val channel = NotificationChannel(
                NeedsYouNotificationFilter.CHANNEL_ID,
                NeedsYouNotificationFilter.CHANNEL_NAME,
                NotificationManager.IMPORTANCE_HIGH,
            ).apply {
                description = "High-signal Needs-You asks, [HIGH] escalations, and direct replies."
                enableVibration(true)
                setShowBadge(true)
            }
            manager.createNotificationChannel(channel)
        }
        return manager
    }

    /** Called by `family.nina.app.PushRing` when a UnifiedPush Needs-You payload arrives. */
    @JvmStatic
    fun showFromPush(context: Context, payloadJson: String): Boolean {
        return when (val decision = NeedsYouNotificationFilter.classifyPushPayload(payloadJson)) {
            is NeedsYouPushDecision.Deliver -> showAlert(context, decision.alert)
            is NeedsYouPushDecision.Muted, is NeedsYouPushDecision.Rejected -> false
        }
    }

    fun maybeNotifyFromStreamEvent(
        context: Context,
        event: DaemonStreamEvent,
        isAppInForeground: Boolean,
    ): Boolean {
        if (isAppInForeground) return false
        return when (val decision = NeedsYouNotificationFilter.classifyStreamEvent(event)) {
            is NeedsYouPushDecision.Deliver -> showAlert(context, decision.alert)
            is NeedsYouPushDecision.Muted, is NeedsYouPushDecision.Rejected -> false
        }
    }

    fun showAlert(context: Context, alert: NeedsYouAlert): Boolean {
        synchronized(seenKeys) {
            if (!seenKeys.add(alert.dedupKey)) return false
            if (seenKeys.size > 256) {
                val iter = seenKeys.iterator()
                if (iter.hasNext()) {
                    iter.next()
                    iter.remove()
                }
            }
        }
        val manager = ensureChannel(context)
        val deepLinkIntent = Intent(Intent.ACTION_VIEW, Uri.parse(alert.deepLinkUri))
            .setClass(context, FullAppActivity::class.java)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        val contentPending = PendingIntent.getActivity(
            context,
            alert.notificationId,
            deepLinkIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

        val builder = Notification.Builder(context, NeedsYouNotificationFilter.CHANNEL_ID)
            .setSmallIcon(android.R.drawable.ic_dialog_info)
            .setContentTitle(alert.title)
            .setContentText(alert.body)
            .setStyle(Notification.BigTextStyle().bigText(alert.body))
            .setAutoCancel(true)
            .setCategory(Notification.CATEGORY_MESSAGE)
            .setContentIntent(contentPending)

        if (alert.itemId != null && alert.itemId > 0L) {
            val remoteInput = RemoteInput.Builder(NeedsYouNotificationFilter.KEY_QUICK_REPLY)
                .setLabel("Reply to item #${alert.itemId}")
                .build()
            val replyIntent = Intent(context, NeedsYouQuickReplyReceiver::class.java)
                .setAction(NeedsYouNotificationFilter.ACTION_QUICK_REPLY)
                .putExtra(NeedsYouNotificationFilter.EXTRA_ITEM_ID, alert.itemId)
                .putExtra(NeedsYouNotificationFilter.EXTRA_ITEM_VERSION, alert.expectedVersion)
                .putExtra(NeedsYouNotificationFilter.EXTRA_NOTIFICATION_ID, alert.notificationId)
            val replyPending = PendingIntent.getBroadcast(
                context,
                alert.notificationId + 10_000,
                replyIntent,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_MUTABLE,
            )
            val replyAction = Notification.Action.Builder(
                Icon.createWithResource(context, android.R.drawable.ic_menu_send),
                "Quick Reply",
                replyPending,
            )
                .addRemoteInput(remoteInput)
                .build()
            builder.addAction(replyAction)
        }

        manager.notify(alert.notificationId, builder.build())
        return true
    }
}

/**
 * Handles inline Android `RemoteInput` Quick-Reply submissions from a Needs-You
 * notification without opening the full UI unless the daemon is unreachable.
 */
class NeedsYouQuickReplyReceiver : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
        if (intent.action != NeedsYouNotificationFilter.ACTION_QUICK_REPLY) return
        val results = RemoteInput.getResultsFromIntent(intent) ?: return
        val replyText = results.getCharSequence(NeedsYouNotificationFilter.KEY_QUICK_REPLY)?.toString().orEmpty()
        val itemId = intent.getLongExtra(NeedsYouNotificationFilter.EXTRA_ITEM_ID, -1L)
        val version = intent.getLongExtra(NeedsYouNotificationFilter.EXTRA_ITEM_VERSION, 1L)
        val notifId = intent.getIntExtra(NeedsYouNotificationFilter.EXTRA_NOTIFICATION_ID, 0)
        val update = NeedsYouNotificationFilter.buildQuickReplyUpdate(itemId, version, replyText) ?: return

        val pendingResult = goAsync()
        val appCtx = context.applicationContext
        CoroutineScope(Dispatchers.IO).launch {
            try {
                val delivered = submitQuickReply(appCtx, update)
                val manager = appCtx.getSystemService(NotificationManager::class.java)
                if (delivered && notifId != 0) {
                    manager.cancel(notifId)
                } else {
                    val openIntent = Intent(Intent.ACTION_VIEW, Uri.parse(NeedsYouNotificationFilter.buildDeepLink(itemId)))
                        .setClass(appCtx, FullAppActivity::class.java)
                        .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
                        .putExtra("quick_reply_draft", update.comment.orEmpty())
                    runCatching { appCtx.startActivity(openIntent) }
                }
            } finally {
                pendingResult.finish()
            }
        }
    }

    private suspend fun submitQuickReply(context: Context, update: ItemUpdatePayload): Boolean {
        val vault = AndroidKeyStorePairingVault(context)
        if (vault.loadPairing() != null) {
            val transport = IrohP2pDaemonTransport(vault = vault, backend = NativeIrohP2pBackend)
            if (transport.reconnectPersisted() is P2pTransportResult.Ok) {
                val client = ExternalDaemonClient(baseUrl = "", tokenProvider = { null }, p2pTransport = transport)
                val outcome = client.replyItem(update)
                transport.disconnect(clearSavedPairing = false)
                if (outcome is DaemonReplyOutcome.Accepted) return true
            }
        }
        val prefs = context.getSharedPreferences("fullapp_daemon_prefs", Context.MODE_PRIVATE)
        val url = prefs.getString("adapter_url", "")?.trim().orEmpty()
        if (url.isNotEmpty() && ExternalDaemonContract.isAllowedEndpointUrl(url)) {
            val tokenStore = DaemonTokenStore(context)
            val client = ExternalDaemonClient(baseUrl = url, tokenProvider = { tokenStore.loadToken() })
            return client.replyItem(update) is DaemonReplyOutcome.Accepted
        }
        return false
    }
}
