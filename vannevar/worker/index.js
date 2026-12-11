// The vannevar.tech worker. Cloudflare serves the static site; this
// script runs only for /api/* (wrangler.jsonc `run_worker_first`).
//
// POST /api/waitlist takes one email address from the form on the home
// page and stores it in D1. It answers with a redirect to an anchor on
// the page, so the form works with no script: the anchor's element
// shows the result through CSS `:target`.

import { submission, notification, waitlistForm, validEmail } from './form.js';
// sign-ups one client may make in a day
const DAILY = 5;
// the form's persona choices; anything else is stored as ''
const PERSONAS = new Set(waitlistForm.personas.map((r) => r.value));
// what a person may write about what they want to make
const WANTS_MAX = waitlistForm.fields.find((f) => f.name === 'wants').max;

async function hash(text) {
    const d = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
    return [...new Uint8Array(d)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

function back(url, state) {
    // `source` is a path on this site, never another origin
    return Response.redirect(new URL(`/#waitlist-${state}`, url).toString(), 303);
}

async function waitlist(req, env, url) {
    if (req.method !== 'POST') {
        return new Response('Use POST.\n', { status: 405, headers: { Allow: 'POST' } });
    }
    const type = req.headers.get('content-type') || '';
    if (!type.startsWith('application/x-www-form-urlencoded') && !type.startsWith('multipart/form-data')) {
        return new Response('Send the form.\n', { status: 415 });
    }
    const form = await req.formData();
    // the honeypot: a field people do not see and bots fill in
    if (String(form.get('website') || '') !== '') return back(url, 'joined');
    const data = submission(form);
    if (!data) return back(url, 'invalid');
    const { email, source } = data;
    const p = String(form.get('persona') || '');
    const persona = PERSONAS.has(p) ? p : '';
    const wants = String(form.get('wants') || '').trim().slice(0, WANTS_MAX);

    const day = new Date().toISOString().slice(0, 10);
    if (!env.SALT) throw new Error('Missing rate-limit configuration');
    const who = await hash(`${day}\n${req.headers.get('cf-connecting-ip') || ''}\n${env.SALT}`);
    const seen = await env.DB.prepare('SELECT count(*) AS n FROM hits WHERE who = ?1').bind(who).first('n');
    if (seen >= DAILY) return back(url, 'busy');

    await env.DB.batch([
        env.DB.prepare('DELETE FROM hits WHERE day < ?1').bind(day),
        env.DB.prepare('INSERT INTO hits (who, day) VALUES (?1, ?2)').bind(who, day),
        // a second sign-up with the same address keeps the first time and
        // fills in what it adds
        env.DB.prepare(`INSERT INTO waitlist (email, created_at, source, persona, wants) VALUES (?1, ?2, ?3, ?4, ?5)
            ON CONFLICT(email) DO UPDATE SET
              persona = CASE WHEN excluded.persona != '' THEN excluded.persona ELSE waitlist.persona END,
              wants = CASE WHEN excluded.wants != '' THEN excluded.wants ELSE waitlist.wants END`)
            .bind(email, Date.now(), source, persona, wants),
        env.DB.prepare("INSERT INTO waitlist_notifications (email, state, updated_at) VALUES (?1, 'queued', ?2) ON CONFLICT(email) DO NOTHING")
            .bind(email, Date.now()),
    ]);
    try {
        if (!env.FORM_EMAIL || !validEmail(env.FORM_TO) || !validEmail(env.FORM_FROM)) return back(url, 'saved');
        const claimed = await env.DB.prepare("UPDATE waitlist_notifications SET state = 'sending', updated_at = ?2 WHERE email = ?1 AND state = 'queued' RETURNING email")
            .bind(email, Date.now()).first();
        if (claimed) {
            const row = await env.DB.prepare('SELECT email, persona, wants FROM waitlist WHERE email = ?1').bind(email).first();
            try {
                await env.FORM_EMAIL.send(notification(row, env));
            } catch {
                await env.DB.prepare("UPDATE waitlist_notifications SET state = 'failed', updated_at = ?2 WHERE email = ?1").bind(email, Date.now()).run();
                return back(url, 'saved');
            }
            await env.DB.prepare("UPDATE waitlist_notifications SET state = 'sent', updated_at = ?2 WHERE email = ?1").bind(email, Date.now()).run();
        }
        const state = await env.DB.prepare('SELECT state FROM waitlist_notifications WHERE email = ?1').bind(email).first('state');
        return back(url, state === 'sent' ? 'joined' : 'saved');
    } catch {
        console.error('waitlist notification state unavailable');
        return back(url, 'saved');
    }
}

export default {
    async fetch(req, env) {
        const url = new URL(req.url);
        if (url.pathname === '/api/waitlist') {
            try {
                return await waitlist(req, env, url);
            } catch {
                console.error('waitlist storage or request failure');
                return back(url, 'error');
            }
        }
        if (url.pathname.startsWith('/api/')) return new Response('Not found.\n', { status: 404 });
        return env.ASSETS.fetch(req);
    },
};
