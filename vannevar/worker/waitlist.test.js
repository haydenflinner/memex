import { test } from 'node:test';
import assert from 'node:assert/strict';
import { DatabaseSync } from 'node:sqlite';
import { readFileSync, readdirSync } from 'node:fs';
import worker from './index.js';
import { submission, notification, field, waitlistForm } from './form.js';

function fixture(send = async () => ({ messageId: 'mock-only' })) {
    const db = new DatabaseSync(':memory:');
    for (const f of readdirSync(new URL('../migrations/', import.meta.url)).sort()) db.exec(readFileSync(new URL(`../migrations/${f}`, import.meta.url), 'utf8'));
    const DB = {
        prepare(sql) {
            let args = [];
            const statement = {
                bind(...values) { args = values; return statement; },
                async first(column) {
                    const row = db.prepare(sql).get(...args);
                    return column ? row?.[column] ?? null : row ?? null;
                },
                async run() { return db.prepare(sql).run(...args); },
            };
            return statement;
        },
        async batch(statements) {
            db.exec('BEGIN');
            try {
                const result = [];
                for (const s of statements) result.push(await s.run());
                db.exec('COMMIT');
                return result;
            } catch (e) { db.exec('ROLLBACK'); throw e; }
        },
    };
    const messages = [];
    const env = { DB, SALT: 'local-test-only', FORM_TO: 'owner@example.test', FORM_FROM: 'forms@example.test', FORM_EMAIL: { async send(message) { messages.push(message); return send(message); } } };
    const post = (values = {}, headers = {}) => worker.fetch(new Request('https://local.example/api/waitlist', {
        method: 'POST', headers, body: new URLSearchParams({ email: 'person@example.test', ...values }),
    }), env);
    const state = () => db.prepare('SELECT state FROM waitlist_notifications').get()?.state;
    return { db, env, post, state, messages };
}
const anchor = (response) => { assert.equal(response.status, 303); return new URL(response.headers.get('location')).hash; };

test('shared artifact matches the ejected Nina source tables', () => {
    const book = JSON.parse(readFileSync(new URL('../src/data/book.json', import.meta.url), 'utf8'));
    const table = (name) => book.pages.vannevar.cards.find((c) => c.kind === 'data' && c.name === name).rows;
    assert.deepEqual(waitlistForm.fields, table('waitlist_fields').map((r) => ({ ...r, required: r.required === 'true', max: Number(r.max) })));
    assert.deepEqual(waitlistForm.personas, table('waitlist_personas'));
});

test('shared definition validates and normalizes the narrow form', () => {
    const parse = (values) => submission(new URLSearchParams(values));
    assert.equal(parse({ email: '  PERSON@example.test ' }).email, 'person@example.test');
    for (const email of ['', 'no', 'a@b.test\r\nBcc:bad@b.test', '<x>@example.test', 'a'.repeat(255) + '@b.test']) assert.equal(parse({ email }), null);
    assert.equal(parse({ email: 'a@b.test', wants: 'x'.repeat(field('wants').max + 1) }), null);
    assert.equal(parse({ email: 'a@b.test', persona: 'unknown' }), null);
    assert.equal(parse({ email: 'a@b.test', persona: 'writer', wants: '  A book  ' }).wants, 'A book');
    const data = new FormData();
    data.set('email', new Blob(['not an address']), 'email.txt');
    assert.equal(submission(data), null);
});

test('message has fixed destination and subject, reply-to, plain text, no request metadata', () => {
    const message = notification({ email: 'person@example.test', persona: 'writer', wants: '<b>My book</b>\nA second line' }, { FORM_TO: 'owner@example.test', FORM_FROM: 'forms@example.test' });
    assert.equal(message.replyTo, 'person@example.test');
    assert.equal(message.to, 'owner@example.test');
    assert.equal(message.from, 'forms@example.test');
    assert.equal(message.subject, 'Vannevar Memex newsletter');
    assert.match(message.text, /<b>My book<\/b>\nA second line/);
    assert.deepEqual(Object.keys(message).sort(), ['from', 'replyTo', 'subject', 'text', 'to']);
});

test('D1 commits before email and repeated submissions send only once', async () => {
    const f = fixture(async () => {
        assert.equal(f.db.prepare('SELECT count(*) AS n FROM waitlist').get().n, 1);
        assert.equal(f.state(), 'sending');
    });
    assert.equal(anchor(await f.post({ persona: 'writer', wants: 'A book' })), '#waitlist-joined');
    assert.equal(anchor(await f.post({ wants: 'A revised book' })), '#waitlist-joined');
    assert.equal(f.messages.length, 1);
    assert.equal(f.state(), 'sent');
    assert.equal(f.db.prepare('SELECT wants FROM waitlist').get().wants, 'A revised book');
    assert.equal(f.db.prepare('SELECT source FROM waitlist').get().source, '/');
});

test('overlapping double submit cannot claim the notification twice', async () => {
    let release;
    const paused = new Promise((resolve) => { release = resolve; });
    let started;
    const sending = new Promise((resolve) => { started = resolve; });
    const f = fixture(async () => { started(); await paused; });
    const first = f.post();
    await sending;
    assert.equal(anchor(await f.post()), '#waitlist-saved');
    release();
    assert.equal(anchor(await first), '#waitlist-joined');
    assert.equal(f.messages.length, 1);
});

test('email rejection preserves answers and does not automatically retry an ambiguous send', async () => {
    const f = fixture(async () => { throw new Error('mock send failure'); });
    assert.equal(anchor(await f.post()), '#waitlist-saved');
    assert.equal(f.state(), 'failed');
    assert.equal(anchor(await f.post()), '#waitlist-saved');
    assert.equal(f.messages.length, 1);
    assert.equal(f.db.prepare('SELECT count(*) AS n FROM waitlist').get().n, 1);
});

test('missing configuration queues without sending; later submission can claim it', async () => {
    const f = fixture();
    delete f.env.FORM_TO;
    assert.equal(anchor(await f.post()), '#waitlist-saved');
    assert.equal(f.state(), 'queued');
    assert.equal(f.messages.length, 0);
    f.env.FORM_TO = 'owner@example.test';
    assert.equal(anchor(await f.post()), '#waitlist-joined');
});

test('state write failure after acceptance stays saved and cannot resend', async () => {
    const f = fixture();
    f.db.exec("CREATE TRIGGER fail_sent BEFORE UPDATE ON waitlist_notifications WHEN NEW.state = 'sent' BEGIN SELECT RAISE(FAIL, 'mock'); END;");
    assert.equal(anchor(await f.post()), '#waitlist-saved');
    assert.equal(f.state(), 'sending');
    assert.equal(anchor(await f.post()), '#waitlist-saved');
    assert.equal(f.messages.length, 1);
});

test('no-script redirects for invalid, honeypot, busy, and storage failure', async () => {
    const f = fixture();
    assert.equal(anchor(await f.post({ email: 'invalid' })), '#waitlist-invalid');
    assert.equal(anchor(await f.post({ website: 'bot' })), '#waitlist-joined');
    assert.equal(f.db.prepare('SELECT count(*) AS n FROM waitlist').get().n, 0);
    for (let i = 0; i < 5; i++) await f.post();
    assert.equal(anchor(await f.post()), '#waitlist-busy');
    const broken = fixture();
    broken.db.exec('DROP TABLE waitlist_notifications');
    assert.equal(anchor(await broken.post()), '#waitlist-error');
    assert.equal(broken.db.prepare('SELECT count(*) AS n FROM waitlist').get().n, 0);
    assert.equal(broken.messages.length, 0);
});

test('request metadata and secrets never enter answers or mail', async () => {
    const f = fixture();
    await f.post({ source: 'https://untrusted.example/' }, { 'cf-connecting-ip': '192.0.2.42', 'user-agent': 'private-test-agent' });
    const first = f.db.prepare('SELECT * FROM waitlist').get();
    await f.post();
    assert.equal(f.db.prepare('SELECT created_at FROM waitlist').get().created_at, first.created_at);
    const stored = JSON.stringify({ answers: first, mail: f.messages, hits: f.db.prepare('SELECT * FROM hits').all() });
    for (const privateValue of ['192.0.2.42', 'private-test-agent', f.env.SALT, 'https://untrusted.example/']) assert.ok(!stored.includes(privateValue));
    assert.equal(first.source, '/');
});

test('missing salt fails closed before writing or sending', async () => {
    const f = fixture();
    delete f.env.SALT;
    assert.equal(anchor(await f.post()), '#waitlist-error');
    assert.equal(f.messages.length, 0);
    assert.equal(f.db.prepare('SELECT count(*) AS n FROM waitlist').get().n, 0);
});

test('method and content type boundaries', async () => {
    assert.equal((await worker.fetch(new Request('https://local.example/api/waitlist'), {})).status, 405);
    assert.equal((await worker.fetch(new Request('https://local.example/api/waitlist', { method: 'POST', body: 'x' }), {})).status, 415);
    assert.equal((await worker.fetch(new Request('https://local.example/api/no'), {})).status, 404);
});
