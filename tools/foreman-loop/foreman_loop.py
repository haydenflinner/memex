#!/usr/bin/env python3
"""foreman-loop: the bridge between the foreman page and the foreman.

It watches the `foreman` page on the local thin bridge. A card that does
not begin with ◆ (foreman speech) or ⟡ (loop telemetry) is the person's
voice. A message is mailed only after QUIET seconds with no change,
because a person who types makes a stream, not a series of messages.

The loop is a durable action (spec chapter "Durable action"):

- Intent first. When the loop hears a change, it appends a `heard` record
  with the text to the intent log (`intents.jsonl`, fsynced) before it
  marks the card's hash as known. Before it mails, it appends a `mail`
  record with the key, the subject and the body.
- Keys from identity. A mail's key is a UUIDv5 of the (card, text hash,
  heard seq) triples it carries. Orca takes it as `--retry-request`, so a resend of
  the same mail replays the first result. The status card's
  `insert_once` key is the page name and a generation number, never the
  clock.
- Recovery reads commitments. At start the loop folds the intent log:
  every `mail` with no `mailed` is sent again with its key, and every
  `heard` that no mail covers goes back into the queue.

State files, all in FOREMAN_HOME (default ~/.nina/foreman):
  intents.jsonl  the intent log, append-only, the source of truth
  state.json     a cache: the watch cursor and the known card hashes
  journal.jsonl  the old loop's telemetry; read once to migrate
"""
import hashlib
import json
import os
import subprocess
import sys
import time
import urllib.request
import uuid

ENV = os.environ
PORT = ENV.get("FOREMAN_PORT", "4464")
PAGE = ENV.get("FOREMAN_PAGE", "foreman")
ROSTER = ENV.get("FOREMAN_ROSTER", "01d731de07045697ac78090632af53abd3085469da51226afbdc4b8918a5c442")
LOCAL = ENV.get("FOREMAN_LOCAL", "p-f182bb91cd55499f")
QUIET = float(ENV.get("FOREMAN_QUIET", "6.0"))
HEARTBEAT_S = float(ENV.get("FOREMAN_HEARTBEAT", "60.0"))
RETRY_S = float(ENV.get("FOREMAN_RETRY", "30.0"))
WATCH_MS = int(ENV.get("FOREMAN_WATCH_MS", "2500"))
TICK = float(ENV.get("FOREMAN_TICK", "0.4"))
ORCA = ENV.get("FOREMAN_ORCA", "/Users/wow/Applications/Orca-branch.app/Contents/Resources/bin/orca")
TARGET = ENV.get("FOREMAN_TARGET", "run:run_54fe1d95ad4c")
HOME = os.path.expanduser(ENV.get("FOREMAN_HOME", "~/.nina/foreman"))
TOKEN_FILE = os.path.expanduser(ENV.get("FOREMAN_TOKEN_FILE", f"~/.nina/bridge/{PORT}.token"))
# Test hook: exit at a named point, as a killed process would.
CRASH_AT = ENV.get("FOREMAN_CRASH_AT", "")

STATE_F = os.path.join(HOME, "state.json")
INTENTS = os.path.join(HOME, "intents.jsonl")
OLD_JOURNAL = os.path.join(HOME, "journal.jsonl")
# Mail keys are UUIDv5 names in this namespace (Orca requires a UUID).
KEY_NS = uuid.UUID("6f0c2f4e-3b1d-5a7e-9c2b-f04e3a1d0b17")
SUBJECT = "foreman page: your voice"


def crash(point):
    if CRASH_AT == point:
        print(f"foreman-loop: test crash at {point}", flush=True)
        os._exit(137)


def text_hash(text):
    return hashlib.sha256(text.encode()).hexdigest()[:12]


# r[impl durable.key.stable]
def mail_key(parts):
    # The heard record's seq is part of the identity: the same text heard
    # twice (a card edited back) is two mails, and a retry of one intent
    # always carries the same seq.
    name = "foreman-voice\n" + "\n".join(sorted(f"{p['card']}:{p['hash']}:{p['seq']}" for p in parts))
    return str(uuid.uuid5(KEY_NS, name))


def status_key(gen):
    return f"foreman-status:{PAGE}:g{gen}"


# ── the intent log ───────────────────────────────────────────────


class IntentLog:
    """Append-only JSONL. Each append is flushed and fsynced before it
    returns, so a record the loop acted on is never lost. A torn last
    line (a crash mid-append) is skipped; a newline is added first so
    the next record starts clean."""

    def __init__(self, path):
        self.path = path
        self.records = []
        self.torn = 0
        if os.path.exists(path):
            with open(path, "rb") as f:
                raw = f.read()
            for line in raw.split(b"\n"):
                if not line.strip():
                    continue
                try:
                    self.records.append(json.loads(line))
                except ValueError:
                    self.torn += 1
            if raw and not raw.endswith(b"\n"):
                with open(path, "ab") as f:
                    f.write(b"\n")
                    f.flush()
                    os.fsync(f.fileno())
        self.seq = max([r.get("seq", 0) for r in self.records] + [0])

    def append(self, kind, **kw):
        self.seq += 1
        rec = {"k": kind, "seq": self.seq, "t": time.time(), **kw}
        line = (json.dumps(rec, ensure_ascii=False) + "\n").encode()
        fd = os.open(self.path, os.O_WRONLY | os.O_APPEND | os.O_CREAT, 0o600)
        try:
            os.write(fd, line)
            os.fsync(fd)
        finally:
            os.close(fd)
        self.records.append(rec)
        return rec


# r[impl durable.recover.first]
def fold(records):
    """What the log commits the loop to: open mails, uncovered speech,
    known hashes and the current status card."""
    open_mail = {}
    covered = {}
    latest_heard = {}
    known = {}
    status = None
    gen = 0
    for r in records:
        k = r.get("k")
        if k == "heard":
            latest_heard[r["card"]] = r
            known[r["card"]] = r["hash"]
        elif k == "mail":
            open_mail[r["key"]] = r
            for p in r["parts"]:
                covered[p["card"]] = max(covered.get(p["card"], 0), p["seq"])
        elif k == "mailed":
            open_mail.pop(r["key"], None)
        elif k == "status":
            status = r["id"]
        elif k == "status-retired":
            gen += 1
            if status == r.get("id"):
                status = None
    pending = {c: r for c, r in latest_heard.items() if r["seq"] > covered.get(c, 0)}
    return {
        "open_mail": sorted(open_mail.values(), key=lambda r: r["seq"]),
        "pending": pending,
        "known": known,
        "status": status,
        "gen": gen,
    }


# ── the bridge and Orca ──────────────────────────────────────────


def token():
    with open(TOKEN_FILE) as f:
        return f.read().strip()


TOK = None


def http(path, body=None, timeout=10):
    url = f"http://127.0.0.1:{PORT}{path}"
    data = json.dumps(body).encode() if body is not None else None
    req = urllib.request.Request(url, data=data, method="POST" if data else "GET")
    req.add_header("x-nina-bridge-token", TOK)
    if data:
        req.add_header("content-type", "application/json")
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read())


def issue(op, args):
    return http("/agent/issue", {"op": op, "args": args})


def ok(r):
    return bool(r.get("ok") or (isinstance(r.get("result"), dict) and r["result"].get("ok")))


def result(r):
    res = r.get("result", r)
    return res if isinstance(res, dict) else {}


def read_cards():
    r = issue("readpage", {"page": PAGE})
    if not ok(r):
        return None
    res = result(r)
    cards = res.get("cards") or res.get("result", {}).get("cards") or []
    out = {}
    for c in cards:
        cid = c.get("id") or c.get("card")
        text = c.get("text") or c.get("md") or ""
        if cid:
            out[cid] = text
    return out


def send_mail(rec):
    """One Orca send with the intent's key. Returns (message id, None)
    or (None, error). A timeout or a missing receipt is not an outcome:
    the intent stays open and is sent again with the same key."""
    args = [ORCA, "orchestration", "send", "--to", TARGET, "--subject", rec["subject"],
            "--body", rec["body"], "--retry-request", rec["key"], "--json"]
    try:
        p = subprocess.run(args, capture_output=True, text=True, timeout=60)
    except (OSError, subprocess.TimeoutExpired) as e:
        return None, f"orca: {e}"
    try:
        receipt = json.loads(p.stdout or p.stderr)
    except ValueError:
        return None, f"orca exit {p.returncode}, no JSON receipt"
    if p.returncode != 0 or receipt.get("ok") is False:
        err = receipt.get("error")
        code = err.get("code") if isinstance(err, dict) else err
        return None, f"orca {code or 'send_failed'}"
    res = receipt.get("result") or {}
    mid = res.get("messageId") or (res.get("message") or {}).get("id") or (res.get("relay") or {}).get("messageId")
    if not mid:
        return None, "orca accepted no identifiable message"
    return mid, None


# ── state cache ──────────────────────────────────────────────────


def load_state():
    try:
        with open(STATE_F) as f:
            st = json.load(f)
    except Exception:
        st = {}
    st.setdefault("after", 0)
    st.setdefault("cards", {})
    st.setdefault("last_hb", 0)
    return st


def save_state(st):
    tmp = STATE_F + ".tmp"
    with open(tmp, "w") as f:
        json.dump(st, f)
        f.flush()
        os.fsync(f.fileno())
    os.replace(tmp, STATE_F)


def old_journal_pending():
    """Card id prefixes the old loop heard and never mailed. It journaled
    `change` before the mail and `mailed` after, and kept the text in
    memory only, so a `change` with no later `mailed` is speech it lost."""
    pending = []
    try:
        with open(OLD_JOURNAL) as f:
            for line in f:
                try:
                    r = json.loads(line)
                except ValueError:
                    continue
                if r.get("kind") == "change":
                    pending.append(r.get("card", ""))
                elif r.get("kind") == "mailed":
                    pending = []
    except OSError:
        return []
    return [p for p in pending if p]


# ── the loop ─────────────────────────────────────────────────────


class Loop:
    def __init__(self):
        os.makedirs(HOME, exist_ok=True)
        self.log = IntentLog(INTENTS)
        self.st = load_state()
        f = fold(self.log.records)
        # The log wins over the cache: a hash heard but not yet saved in
        # state.json is still known, so it is not heard twice.
        self.st["cards"].update(f["known"])
        self.pending = {c: (r["text"], r["t"], r["seq"]) for c, r in f["pending"].items()}
        self.open_mail = f["open_mail"]
        self.status_card = f["status"]
        self.gen = f["gen"]
        self.next_retry = 0.0
        self.migrated = any(r.get("k") == "migrated" for r in self.log.records)

    # Intent first: the heard record is durable before the hash is known.
    # r[impl durable.intent.first]
    def hear(self, cid, text):
        h = text_hash(text)
        rec = self.log.append("heard", card=cid, hash=h, text=text)
        crash("after-heard")
        self.st["cards"][cid] = h
        self.pending[cid] = (text, time.time(), rec["seq"])

    def migrate(self, cards):
        """Adopt the old loop's state once: its status card, and any card
        it heard and lost before mailing."""
        if self.migrated:
            return
        if not self.status_card and self.st.get("status_card"):
            self.status_card = self.st["status_card"]
            self.log.append("status", key="legacy", id=self.status_card)
        lost = old_journal_pending()
        for prefix in lost:
            for cid, text in cards.items():
                if cid.startswith(prefix) and text.strip() and cid not in self.pending \
                        and not text.startswith(("◆", "⟡")):
                    self.hear(cid, text)
        self.log.append("migrated", lost=lost)
        self.migrated = True

    def scan(self, cards):
        for cid, text in cards.items():
            h = text_hash(text)
            if text.startswith("◆") or text.startswith("⟡"):
                self.st["cards"][cid] = h
                continue
            if self.st["cards"].get(cid) != h:
                if text.strip():
                    self.hear(cid, text)
                else:
                    self.st["cards"][cid] = h

    # r[impl durable.recover.order]
    # r[impl durable.intent.outcome]
    def flush(self, now):
        """Turn quiet speech into one mail intent, then send open mails
        oldest first. A new mail waits while an older one is open."""
        ready = sorted((seq, cid, t) for cid, (t, ts, seq) in self.pending.items() if now - ts >= QUIET)
        if ready and not self.open_mail:
            parts = [{"card": cid, "hash": text_hash(t), "seq": seq} for seq, cid, t in ready]
            heard = time.strftime("%H:%M:%S")
            body = f"[via the foreman page, heard {heard}]\n\n" + "\n\n---\n\n".join(t for _, _, t in ready)
            rec = self.log.append("mail", key=mail_key(parts), parts=parts, subject=SUBJECT, body=body)
            for _, cid, _ in ready:
                del self.pending[cid]
            self.open_mail.append(rec)
            self.next_retry = 0.0
        sent = None
        while self.open_mail and now >= self.next_retry:
            rec = self.open_mail[0]
            crash("before-mail")
            mid, err = send_mail(rec)
            crash("after-mail")
            if mid:
                self.log.append("mailed", key=rec["key"], message_id=mid)
                self.open_mail.pop(0)
                sent = f"mailed ok {time.strftime('%H:%M:%S')}"
            else:
                self.log.append("mail-failed", key=rec["key"], error=err)
                self.next_retry = now + RETRY_S
                sent = f"mail FAILED ({err}); retry in {int(RETRY_S)} s"
                break
        return sent

    def update_status(self, note):
        """Rewrite the one telemetry card. Its insert_once key is the page
        and a generation, so a restart finds the same card. A card that a
        person deleted is retired and the next generation replaces it."""
        text = (f"⟡ loop status: heartbeat {time.strftime('%H:%M:%S')}\n\n{note}"
                f"\n\nintent log: {self.log.seq} records")
        for _ in range(2):
            if self.status_card:
                try:
                    r = issue("write", {"page": PAGE, "card": self.status_card, "text": text})
                except Exception:
                    return False
                if ok(r):
                    return True
                if "no card" not in json.dumps(r):
                    return False  # a refusal that is not "gone" keeps the card
                self.log.append("status-retired", id=self.status_card)
                self.status_card = None
                self.gen += 1
            try:
                r = issue("insert_once", {"idempotency_key": status_key(self.gen),
                                          "page": PAGE, "kind": "md", "text": text})
            except Exception:
                return False
            cid = result(r).get("id")
            if not cid:
                return False
            self.log.append("status", key=status_key(self.gen), id=cid)
            self.status_card = cid
            if not result(r).get("replayed"):
                return True
        return False

    def run(self):
        global TOK
        TOK = token()
        st = self.st
        if st["after"] == 0:
            try:
                ev0 = http("/agent/watch?after=0&ms=500")
                cur = ev0.get("cursor", 0) if isinstance(ev0, dict) else 0
                evs = ev0.get("events", []) if isinstance(ev0, dict) else []
                st["after"] = max([cur] + [e.get("n", 0) for e in evs])
                if not self.log.records:
                    # A first run seeds the known cards, so the page's
                    # existing content is not mailed as new speech.
                    for cid, text in (read_cards() or {}).items():
                        st["cards"].setdefault(cid, text_hash(text))
                save_state(st)
                print(f"foreman-loop: first run, cursor initialised to {st['after']}", flush=True)
            except Exception as e:
                print(f"cursor init failed: {e}", flush=True)
        self.log.append("start", cursor=st["after"], open_mail=len(self.open_mail), pending=len(self.pending))
        print(f"foreman-loop: watching {PAGE} on :{PORT}, cursor {st['after']}, "
              f"recovered {len(self.open_mail)} open mail(s) and {len(self.pending)} pending card(s)", flush=True)
        # Changes made while the loop was down are heard now.
        try:
            cards = read_cards()
        except Exception as e:
            print(f"readpage error: {e}", flush=True)
            cards = None
        if cards is not None:
            self.migrate(cards)
            self.scan(cards)
            save_state(st)
        while True:
            try:
                ev = http(f"/agent/watch?after={st['after']}&ms={WATCH_MS}", timeout=WATCH_MS / 1000 + 10)
            except Exception as e:
                print(f"watch error: {e}", flush=True)
                ev = None
            events = []
            if ev is not None:
                events = ev if isinstance(ev, list) else ev.get("events", ev.get("result", []))
                if isinstance(events, dict):
                    events = events.get("events", [])
            touched = False
            maxn = st["after"]
            for e in events if isinstance(events, list) else []:
                maxn = max(maxn, e.get("n", 0))
                txt = json.dumps(e)
                if ROSTER in txt or LOCAL in txt:
                    touched = True
            now = time.time()
            if touched:
                try:
                    cards = read_cards()
                except Exception as e:
                    print(f"readpage error: {e}", flush=True)
                    cards = None
                if cards is not None:
                    self.scan(cards)
            # The cursor moves only after the heard records are durable.
            if maxn > st["after"]:
                st["after"] = maxn
            save_state(st)
            note = self.flush(now)
            if note:
                self.update_status(note)
            elif now - st.get("last_hb", 0) >= HEARTBEAT_S:
                st["last_hb"] = now
                extra = f" · composing ({len(self.pending)})" if self.pending else ""
                extra += f" · {len(self.open_mail)} mail(s) waiting" if self.open_mail else ""
                self.update_status(f"listening{extra}")
                save_state(st)
            if ev is None:
                time.sleep(3)
            time.sleep(TICK)


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "status":
        f = fold(IntentLog(INTENTS).records)
        print(json.dumps({"open_mail": [r["key"] for r in f["open_mail"]],
                          "pending": sorted(f["pending"]), "status_card": f["status"],
                          "status_gen": f["gen"]}, indent=1))
        return
    Loop().run()


if __name__ == "__main__":
    main()
