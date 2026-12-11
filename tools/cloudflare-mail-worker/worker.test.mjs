import assert from "node:assert/strict";
import worker, {
  computeInboundKey,
  handleInboundEmail,
  signPayload,
  verifySignature,
} from "./worker.ts";

function makeMemoryKv() {
  const store = new Map();
  return {
    store,
    async get(key) {
      return store.has(key) ? store.get(key) : null;
    },
    async put(key, value) {
      store.set(key, value);
    },
  };
}

function makeMockEnv(overrides = {}) {
  const sentMessages = [];
  const postedEvents = [];
  const kv = makeMemoryKv();

  const env = {
    SWITCHBOARD_URL: "https://switchboard.test/inbound/mail",
    SWITCHBOARD_HMAC_SECRET: "test-hmac-secret-32-bytes-minimum",
    OUTBOUND_BEARER_TOKEN: "test-bearer-token-xyz",
    DEFAULT_FROM: "nina@nina.test",
    NOW_SEC: () => 1_765_000_000,
    IDEMPOTENCY_KV: kv,
    SEND_EMAIL: {
      async send(msg) {
        sentMessages.push(msg);
        return { messageId: `<cf-${sentMessages.length}@nina.test>` };
      },
    },
    FETCH: async (url, init) => {
      postedEvents.push({ url, init });
      return new Response(JSON.stringify({ ok: true }), { status: 200 });
    },
    ...overrides,
  };

  return { env, sentMessages, postedEvents, kv };
}

async function testHmacSigningAndVerification() {
  const secret = "super-secret-key";
  const body = JSON.stringify({ hello: "nina", count: 3 });

  const sig = await signPayload(secret, body);
  assert.match(sig, /^sha256=[0-9a-f]{64}$/);
  assert.equal(await verifySignature(secret, body, sig), true);
  assert.equal(await verifySignature(secret, body + " ", sig), false);
  assert.equal(await verifySignature("wrong-secret", body, sig), false);
  assert.equal(await verifySignature(secret, body, sig.replace("sha256=", "")), false);
  assert.equal(await verifySignature(secret, body, null), false);
}

async function testInboundEmailRoutingAndStampHeader() {
  const { env, postedEvents } = makeMockEnv();

  const headers = new Headers({
    Subject: "Urgent build check",
    "Message-ID": "<msg-42@partner.org>",
    "X-Nina-Stamp": "stamp-linear-1",
  });

  const msg = {
    from: "alice@partner.org",
    to: "inbox@nina.test",
    headers,
    rawSize: 512,
  };

  const result1 = await handleInboundEmail(msg, env);
  assert.equal(result1.status, 200);
  assert.equal(postedEvents.length, 1);

  const post = postedEvents[0];
  assert.equal(post.url, env.SWITCHBOARD_URL);
  assert.equal(post.init.method, "POST");

  const postedBody = String(post.init.body);
  const sigHeader = post.init.headers["x-nina-signature"];
  assert.equal(
    await verifySignature(env.SWITCHBOARD_HMAC_SECRET, postedBody, sigHeader),
    true,
  );

  const evt = JSON.parse(postedBody);
  assert.equal(evt.kind, "nina-switchboard-mail-inbound");
  assert.equal(evt.line, "mail");
  assert.equal(evt.from, "alice@partner.org");
  assert.equal(evt.to, "inbox@nina.test");
  assert.equal(evt.subject, "Urgent build check");
  assert.equal(evt.message_id, "<msg-42@partner.org>");
  assert.equal(evt.stamp_id, "stamp-linear-1");
  assert.equal(evt.received_sec, 1_765_000_000);
  assert.match(evt.key, /^mail:in:[0-9a-f]{64}$/);

  // Deterministic key across carrier retry
  const retryKey = await computeInboundKey({
    from: "alice@partner.org",
    to: "inbox@nina.test",
    subject: "Urgent build check",
    messageId: "<msg-42@partner.org>",
    rawSize: 512,
  });
  assert.equal(evt.key, retryKey);

  // Missing X-Nina-Stamp maps cleanly to null via default export `worker.email`
  await worker.email(
    {
      from: "cold@stranger.example",
      to: "inbox@nina.test",
      headers: new Headers({ Subject: "Cold outreach" }),
      rawSize: 120,
    },
    env,
  );
  assert.equal(postedEvents.length, 2);
  const coldEvt = JSON.parse(String(postedEvents[1].init.body));
  assert.equal(coldEvt.stamp_id, null);

  // Switchboard non-2xx calls setReject and throws
  let rejectedReason = "";
  const failingEnv = {
    ...env,
    FETCH: async () => new Response("nope", { status: 503 }),
  };
  await assert.rejects(
    () =>
      handleInboundEmail(
        {
          from: "a@b.test",
          to: "inbox@nina.test",
          headers: new Headers({ Subject: "Fail" }),
          setReject(reason) {
            rejectedReason = reason;
          },
        },
        failingEnv,
      ),
    /switchboard rejected inbound mail \(503\)/,
  );
  assert.match(rejectedReason, /503/);
}

async function testOutboundAuthAndIdempotency() {
  const { env, sentMessages, kv } = makeMockEnv();

  const payload = JSON.stringify({
    idempotency_key: "send:abc123",
    to: "ops@partner.org",
    subject: "Build green",
    body: "All checks passed.",
    from_page: "lessons/device-pool",
    stamp_id: "send-linear-1",
  });
  const goodSig = await signPayload(env.SWITCHBOARD_HMAC_SECRET, payload);

  // 1. Health endpoint works
  const healthRes = await worker.fetch(
    new Request("https://worker.test/health", { method: "GET" }),
    env,
  );
  assert.equal(healthRes.status, 200);

  // 2. Non-POST rejected with 405
  const methodRes = await worker.fetch(
    new Request("https://worker.test/send", { method: "PUT" }),
    env,
  );
  assert.equal(methodRes.status, 405);

  // 3. Wrong Bearer token rejected with 401
  const badAuthRes = await worker.fetch(
    new Request("https://worker.test/send", {
      method: "POST",
      headers: {
        authorization: "Bearer wrong-token",
        "x-nina-signature": goodSig,
      },
      body: payload,
    }),
    env,
  );
  assert.equal(badAuthRes.status, 401);

  // 4. Bad HMAC signature rejected with 401
  const badSigRes = await worker.fetch(
    new Request("https://worker.test/send", {
      method: "POST",
      headers: {
        authorization: `Bearer ${env.OUTBOUND_BEARER_TOKEN}`,
        "x-nina-signature": "sha256=" + "0".repeat(64),
      },
      body: payload,
    }),
    env,
  );
  assert.equal(badSigRes.status, 401);

  // 5. Missing idempotency_key rejected with 400
  const missingKeyBody = JSON.stringify({ to: "ops@partner.org", subject: "x", body: "y" });
  const missingKeySig = await signPayload(env.SWITCHBOARD_HMAC_SECRET, missingKeyBody);
  const badBodyRes = await worker.fetch(
    new Request("https://worker.test/send", {
      method: "POST",
      headers: {
        authorization: `Bearer ${env.OUTBOUND_BEARER_TOKEN}`,
        "x-nina-signature": missingKeySig,
      },
      body: missingKeyBody,
    }),
    env,
  );
  assert.equal(badBodyRes.status, 400);

  // 6. Valid outbound request dispatches once via SEND_EMAIL and persists receipt in KV
  const okRes = await worker.fetch(
    new Request("https://worker.test/send", {
      method: "POST",
      headers: {
        authorization: `Bearer ${env.OUTBOUND_BEARER_TOKEN}`,
        "x-nina-signature": goodSig,
        "content-type": "application/json",
      },
      body: payload,
    }),
    env,
  );
  assert.equal(okRes.status, 200);
  const receipt1 = await okRes.json();
  assert.equal(receipt1.ok, true);
  assert.equal(receipt1.deduplicated, false);
  assert.equal(receipt1.idempotency_key, "send:abc123");
  assert.equal(receipt1.message_id, "<cf-1@nina.test>");
  assert.equal(receipt1.from, "nina@nina.test");
  assert.equal(receipt1.to, "ops@partner.org");
  assert.equal(receipt1.stamp_id, "send-linear-1");
  assert.equal(sentMessages.length, 1);
  assert.equal(sentMessages[0].headers["X-Nina-Idempotency-Key"], "send:abc123");
  assert.equal(sentMessages[0].headers["X-Nina-Stamp"], "send-linear-1");
  assert.equal(sentMessages[0].headers["X-Nina-Page"], "lessons/device-pool");
  assert.equal(kv.store.has("send:send:abc123"), true);

  // 7. Retrying the exact same idempotency_key returns cached receipt without re-sending
  const dupRes = await worker.fetch(
    new Request("https://worker.test/send", {
      method: "POST",
      headers: {
        authorization: `Bearer ${env.OUTBOUND_BEARER_TOKEN}`,
        "x-nina-signature": goodSig,
        "content-type": "application/json",
      },
      body: payload,
    }),
    env,
  );
  assert.equal(dupRes.status, 200);
  const receipt2 = await dupRes.json();
  assert.equal(receipt2.ok, true);
  assert.equal(receipt2.deduplicated, true);
  assert.equal(receipt2.message_id, receipt1.message_id);
  assert.equal(sentMessages.length, 1);

  // 8. Fallback cache deduplicates even when IDEMPOTENCY_KV is unbound
  const { env: noKvEnv, sentMessages: noKvSent } = makeMockEnv({
    IDEMPOTENCY_KV: undefined,
  });
  const firstNoKv = await worker.fetch(
    new Request("https://worker.test/send", {
      method: "POST",
      headers: {
        authorization: `Bearer ${noKvEnv.OUTBOUND_BEARER_TOKEN}`,
        "x-nina-signature": goodSig,
      },
      body: payload,
    }),
    noKvEnv,
  );
  assert.equal((await firstNoKv.json()).deduplicated, false);
  const secondNoKv = await worker.fetch(
    new Request("https://worker.test/send", {
      method: "POST",
      headers: {
        authorization: `Bearer ${noKvEnv.OUTBOUND_BEARER_TOKEN}`,
        "x-nina-signature": goodSig,
      },
      body: payload,
    }),
    noKvEnv,
  );
  assert.equal((await secondNoKv.json()).deduplicated, true);
  assert.equal(noKvSent.length, 1);
}

const tests = [
  ["HMAC signing and verification", testHmacSigningAndVerification],
  ["Inbound email routing & X-Nina-Stamp extraction", testInboundEmailRoutingAndStampHeader],
  ["Outbound auth, HMAC, and idempotency dedup", testOutboundAuthAndIdempotency],
];

for (const [name, fn] of tests) {
  await fn();
  console.log(`ok - ${name}`);
}
console.log(`\n${tests.length}/${tests.length} worker tests passed`);
