/**
 * Cloudflare Worker bridging Cloudflare Email Routing (inbound) and
 * Cloudflare Email Sending (outbound) with Nina's switchboard.
 *
 * Inbound (`email`):
 *   Extracts `from`, `to`, `subject`, `message-id`, and optional `X-Nina-Stamp`,
 *   derives a deterministic idempotency key, signs the canonical JSON body with
 *   HMAC-SHA256 (`X-Nina-Signature: sha256=<hex>`), and POSTs the event to
 *   `env.SWITCHBOARD_URL`.
 *
 * Outbound (`fetch`):
 *   Verifies `Authorization: Bearer <token>` and `X-Nina-Signature`, deduplicates
 *   on `idempotency_key` (via `env.IDEMPOTENCY_KV` when bound), dispatches through
 *   `env.SEND_EMAIL.send(...)`, and returns a JSON delivery receipt.
 */

export interface SendEmailPayload {
  from: string;
  to: string;
  subject: string;
  text: string;
  headers?: Record<string, string>;
}

export interface SendEmailBinding {
  send(message: SendEmailPayload): Promise<{ messageId?: string } | void>;
}

export interface KvNamespaceBinding {
  get(key: string): Promise<string | null>;
  put(
    key: string,
    value: string,
    options?: { expirationTtl?: number },
  ): Promise<void>;
}

export interface InboundEmailMessage {
  readonly from: string;
  readonly to: string;
  readonly headers: Headers;
  readonly raw?: ReadableStream<Uint8Array>;
  readonly rawSize?: number;
  setReject?(reason: string): void;
}

export interface WorkerEnv {
  SWITCHBOARD_URL: string;
  SWITCHBOARD_HMAC_SECRET: string;
  OUTBOUND_BEARER_TOKEN: string;
  DEFAULT_FROM?: string;
  SEND_EMAIL: SendEmailBinding;
  IDEMPOTENCY_KV?: KvNamespaceBinding;
  /** Optional clock override in Unix seconds (for deterministic tests). */
  NOW_SEC?: () => number;
  /** Optional fetch override (for unit tests without network IO). */
  FETCH?: typeof fetch;
}

export interface SwitchboardMailEvent {
  kind: "nina-switchboard-mail-inbound";
  version: 1;
  line: "mail";
  key: string;
  from: string;
  to: string;
  subject: string;
  message_id: string;
  stamp_id: string | null;
  received_sec: number;
}

export interface OutboundSendRequest {
  idempotency_key: string;
  to: string;
  subject: string;
  body: string;
  from?: string;
  from_page?: string;
  stamp_id?: string;
}

export interface OutboundDeliveryReceipt {
  ok: true;
  deduplicated: boolean;
  idempotency_key: string;
  message_id: string;
  from: string;
  to: string;
  subject: string;
  stamp_id: string | null;
  from_page: string | null;
  sent_at_sec: number;
}

const textEncoder = new TextEncoder();
const fallbackIdempotencyCache = new WeakMap<WorkerEnv, Map<string, string>>();
const IDEMPOTENCY_TTL_SEC = 86_400;

function bytesToHex(bytes: Uint8Array): string {
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    out += bytes[i].toString(16).padStart(2, "0");
  }
  return out;
}

function constantTimeEqual(a: string, b: string): boolean {
  const ab = textEncoder.encode(a);
  const bb = textEncoder.encode(b);
  if (ab.length !== bb.length) return false;
  let diff = 0;
  for (let i = 0; i < ab.length; i++) {
    diff |= ab[i] ^ bb[i];
  }
  return diff === 0;
}

async function sha256Hex(input: string): Promise<string> {
  const digest = await crypto.subtle.digest(
    "SHA-256",
    textEncoder.encode(input),
  );
  return bytesToHex(new Uint8Array(digest));
}

async function importHmacKey(secret: string): Promise<CryptoKey> {
  return crypto.subtle.importKey(
    "raw",
    textEncoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
}

/**
 * Compute `sha256=<hex>` HMAC-SHA256 signature for `payload` using `secret`.
 */
export async function signPayload(
  secret: string,
  payload: string,
): Promise<string> {
  if (!secret) {
    throw new Error("HMAC secret must not be empty");
  }
  const key = await importHmacKey(secret);
  const sig = await crypto.subtle.sign("HMAC", key, textEncoder.encode(payload));
  return `sha256=${bytesToHex(new Uint8Array(sig))}`;
}

/**
 * Verify a `sha256=<hex>` HMAC-SHA256 header against `payload` in constant time.
 */
export async function verifySignature(
  secret: string,
  payload: string,
  signatureHeader: string | null,
): Promise<boolean> {
  if (!secret || !signatureHeader || !signatureHeader.startsWith("sha256=")) {
    return false;
  }
  const expected = await signPayload(secret, payload);
  return constantTimeEqual(expected, signatureHeader.trim());
}

/**
 * Derive a deterministic switchboard idempotency key for an inbound email.
 * Uses `message-id` when present so carrier retries map to the exact same key.
 */
export async function computeInboundKey(fields: {
  from: string;
  to: string;
  subject: string;
  messageId: string;
  rawSize?: number;
}): Promise<string> {
  const canonical = fields.messageId
    ? `mid|${fields.messageId.length}:${fields.messageId}|${fields.from.length}:${fields.from}|${fields.to.length}:${fields.to}`
    : `nomid|${fields.from.length}:${fields.from}|${fields.to.length}:${fields.to}|${fields.subject.length}:${fields.subject}|${fields.rawSize ?? 0}`;
  const hex = await sha256Hex(canonical);
  return `mail:in:${hex}`;
}

function getFallbackMap(env: WorkerEnv): Map<string, string> {
  let map = fallbackIdempotencyCache.get(env);
  if (!map) {
    map = new Map<string, string>();
    fallbackIdempotencyCache.set(env, map);
  }
  return map;
}

async function readIdempotencyReceipt(
  env: WorkerEnv,
  idempotencyKey: string,
): Promise<OutboundDeliveryReceipt | null> {
  const storageKey = `send:${idempotencyKey}`;
  const raw = env.IDEMPOTENCY_KV
    ? await env.IDEMPOTENCY_KV.get(storageKey)
    : (getFallbackMap(env).get(storageKey) ?? null);
  if (!raw) return null;
  try {
    return JSON.parse(raw) as OutboundDeliveryReceipt;
  } catch {
    return null;
  }
}

async function writeIdempotencyReceipt(
  env: WorkerEnv,
  idempotencyKey: string,
  receipt: OutboundDeliveryReceipt,
): Promise<void> {
  const storageKey = `send:${idempotencyKey}`;
  const raw = JSON.stringify(receipt);
  if (env.IDEMPOTENCY_KV) {
    await env.IDEMPOTENCY_KV.put(storageKey, raw, {
      expirationTtl: IDEMPOTENCY_TTL_SEC,
    });
  } else {
    getFallbackMap(env).set(storageKey, raw);
  }
}

function jsonResponse(body: unknown, status = 200): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json; charset=utf-8" },
  });
}

function nowSec(env: WorkerEnv): number {
  return env.NOW_SEC ? env.NOW_SEC() : Math.floor(Date.now() / 1000);
}

/**
 * Inbound Cloudflare Email Routing handler.
 */
export async function handleInboundEmail(
  message: InboundEmailMessage,
  env: WorkerEnv,
): Promise<{ event: SwitchboardMailEvent; signature: string; status: number }> {
  const from = (message.from ?? "").trim();
  const to = (message.to ?? "").trim();
  const subject = (message.headers.get("subject") ?? "").trim();
  const messageId = (message.headers.get("message-id") ?? "").trim();
  const rawStamp = message.headers.get("x-nina-stamp");
  const stampId = rawStamp && rawStamp.trim() !== "" ? rawStamp.trim() : null;

  const key = await computeInboundKey({
    from,
    to,
    subject,
    messageId,
    rawSize: message.rawSize,
  });

  const event: SwitchboardMailEvent = {
    kind: "nina-switchboard-mail-inbound",
    version: 1,
    line: "mail",
    key,
    from,
    to,
    subject,
    message_id: messageId,
    stamp_id: stampId,
    received_sec: nowSec(env),
  };

  const rawBody = JSON.stringify(event);
  const signature = await signPayload(env.SWITCHBOARD_HMAC_SECRET, rawBody);
  const fetchFn = env.FETCH ?? globalThis.fetch;

  const res = await fetchFn(env.SWITCHBOARD_URL, {
    method: "POST",
    headers: {
      "content-type": "application/json; charset=utf-8",
      "x-nina-signature": signature,
      "x-nina-key": key,
    },
    body: rawBody,
  });

  if (!res.ok) {
    const reason = `switchboard rejected inbound mail (${res.status})`;
    message.setReject?.(reason);
    throw new Error(reason);
  }

  return { event, signature, status: res.status };
}

/**
 * Outbound Cloudflare Email Sending HTTP handler.
 */
export async function handleOutboundFetch(
  request: Request,
  env: WorkerEnv,
): Promise<Response> {
  const url = new URL(request.url);
  if (request.method === "GET" && url.pathname === "/health") {
    return jsonResponse({ ok: true, service: "nina-mail-worker" }, 200);
  }
  if (request.method !== "POST") {
    return jsonResponse({ ok: false, error: "method not allowed" }, 405);
  }

  const authHeader = request.headers.get("authorization") ?? "";
  const expectedAuth = `Bearer ${env.OUTBOUND_BEARER_TOKEN ?? ""}`;
  if (
    !env.OUTBOUND_BEARER_TOKEN ||
    !constantTimeEqual(authHeader, expectedAuth)
  ) {
    return jsonResponse({ ok: false, error: "unauthorized bearer token" }, 401);
  }

  const rawBody = await request.text();
  const sigHeader = request.headers.get("x-nina-signature");
  const sigOk = await verifySignature(
    env.SWITCHBOARD_HMAC_SECRET,
    rawBody,
    sigHeader,
  );
  if (!sigOk) {
    return jsonResponse({ ok: false, error: "invalid signature" }, 401);
  }

  let parsed: Partial<OutboundSendRequest>;
  try {
    parsed = JSON.parse(rawBody) as Partial<OutboundSendRequest>;
  } catch {
    return jsonResponse({ ok: false, error: "invalid JSON body" }, 400);
  }

  const idempotencyKey =
    typeof parsed.idempotency_key === "string"
      ? parsed.idempotency_key.trim()
      : "";
  const to = typeof parsed.to === "string" ? parsed.to.trim() : "";
  const subject = typeof parsed.subject === "string" ? parsed.subject : "";
  const body = typeof parsed.body === "string" ? parsed.body : "";
  const from = (
    typeof parsed.from === "string" && parsed.from.trim() !== ""
      ? parsed.from
      : (env.DEFAULT_FROM ?? "")
  ).trim();
  const stampId =
    typeof parsed.stamp_id === "string" && parsed.stamp_id.trim() !== ""
      ? parsed.stamp_id.trim()
      : null;
  const fromPage =
    typeof parsed.from_page === "string" && parsed.from_page.trim() !== ""
      ? parsed.from_page.trim()
      : null;

  if (!idempotencyKey) {
    return jsonResponse(
      { ok: false, error: "missing required field: idempotency_key" },
      400,
    );
  }
  if (!to) {
    return jsonResponse(
      { ok: false, error: "missing required field: to" },
      400,
    );
  }
  if (!from) {
    return jsonResponse(
      { ok: false, error: "missing required field: from (or DEFAULT_FROM)" },
      400,
    );
  }

  const cached = await readIdempotencyReceipt(env, idempotencyKey);
  if (cached) {
    return jsonResponse({ ...cached, deduplicated: true }, 200);
  }

  const headers: Record<string, string> = {
    "X-Nina-Idempotency-Key": idempotencyKey,
  };
  if (stampId) headers["X-Nina-Stamp"] = stampId;
  if (fromPage) headers["X-Nina-Page"] = fromPage;

  const sent = await env.SEND_EMAIL.send({
    from,
    to,
    subject,
    text: body,
    headers,
  });

  const messageId =
    sent && typeof sent.messageId === "string" && sent.messageId !== ""
      ? sent.messageId
      : `<${await sha256Hex(`${idempotencyKey}|${to}`)}@nina.mail>`;

  const receipt: OutboundDeliveryReceipt = {
    ok: true,
    deduplicated: false,
    idempotency_key: idempotencyKey,
    message_id: messageId,
    from,
    to,
    subject,
    stamp_id: stampId,
    from_page: fromPage,
    sent_at_sec: nowSec(env),
  };

  await writeIdempotencyReceipt(env, idempotencyKey, receipt);
  return jsonResponse(receipt, 200);
}

export default {
  async email(message: InboundEmailMessage, env: WorkerEnv): Promise<void> {
    await handleInboundEmail(message, env);
  },

  async fetch(request: Request, env: WorkerEnv): Promise<Response> {
    return handleOutboundFetch(request, env);
  },
};
