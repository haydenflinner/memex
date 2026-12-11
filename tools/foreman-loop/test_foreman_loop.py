"""Crash tests for the foreman loop (spec `durable.recover.test`).

Each test runs the real loop as a subprocess against a fake thin bridge
(an HTTP server in this process) and a fake Orca CLI (a script that
delivers each `--retry-request` key once and replays it after, as Orca
does). The loop is killed with SIGKILL, or exits at a named crash point,
and then starts again from its files alone. The tests check the person's
words: none lost, none mailed twice.

Run: python3 -B -m unittest discover -s tools/foreman-loop -p 'test_*.py'
"""
import json
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

HERE = os.path.dirname(os.path.abspath(__file__))
LOOP = os.path.join(HERE, "foreman_loop.py")
LOCAL = "p-test-local"

FAKE_ORCA = r'''#!/usr/bin/env python3
import json, os, sys, time
d = os.environ["FAKE_ORCA_DIR"]
a = sys.argv[1:]
def flag(n):
    return a[a.index(n) + 1] if n in a else None
if os.path.exists(os.path.join(d, "down")):
    print(json.dumps({"ok": False, "error": {"code": "runtime_unavailable"}})); sys.exit(1)
key = flag("--retry-request")
store = os.path.join(d, "requests.json")
seen = json.load(open(store)) if os.path.exists(store) else {}
if key in seen:
    with open(os.path.join(d, "replays.jsonl"), "a") as f:
        f.write(json.dumps({"key": key}) + "\n")
    print(json.dumps(seen[key])); sys.exit(0)
mid = "msg-%d" % (len(seen) + 1)
receipt = {"ok": True, "result": {"messageId": mid}}
seen[key] = receipt
tmp = store + ".tmp"
json.dump(seen, open(tmp, "w")); os.replace(tmp, store)
with open(os.path.join(d, "delivered.jsonl"), "a") as f:
    f.write(json.dumps({"key": key, "to": flag("--to"), "body": flag("--body")}) + "\n")
if os.path.exists(os.path.join(d, "hang")):
    time.sleep(60)
print(json.dumps(receipt))
'''


class Bridge:
    """The thin's /agent surface, enough for the loop."""

    def __init__(self):
        self.lock = threading.Lock()
        self.cards = {}
        self.deleted = set()
        self.keys = {}
        self.events = []
        self.n = 0
        bridge = self

        class H(BaseHTTPRequestHandler):
            def log_message(self, *a):
                pass

            def reply(self, obj):
                body = json.dumps(obj).encode()
                try:
                    self.send_response(200)
                    self.send_header("content-type", "application/json")
                    self.send_header("content-length", str(len(body)))
                    self.end_headers()
                    self.wfile.write(body)
                except (BrokenPipeError, ConnectionResetError):
                    pass  # the loop was killed mid-request

            def do_GET(self):
                u = urlparse(self.path)
                q = parse_qs(u.query)
                after = int(q.get("after", ["0"])[0])
                ms = int(q.get("ms", ["0"])[0])
                end = time.time() + min(ms, 300) / 1000
                while True:
                    with bridge.lock:
                        evs = [e for e in bridge.events if e["n"] > after]
                        cur = bridge.n
                    if evs or time.time() >= end:
                        break
                    time.sleep(0.02)
                self.reply({"cursor": cur, "events": evs})

            def do_POST(self):
                body = json.loads(self.rfile.read(int(self.headers["content-length"])))
                self.reply(bridge.issue(body["op"], body["args"]))

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), H)
        self.port = self.server.server_address[1]
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def emit(self):
        self.n += 1
        self.events.append({"n": self.n, "type": "doc", "page": LOCAL})

    def type(self, cid, text):
        """The person writes on the foreman page."""
        with self.lock:
            self.cards[cid] = text
            self.emit()

    def delete(self, cid):
        with self.lock:
            self.cards.pop(cid, None)
            self.emit()

    def issue(self, op, a):
        with self.lock:
            if op == "readpage":
                cards = [{"id": c, "text": t} for c, t in self.cards.items()]
                return {"ok": True, "result": {"ok": True, "cards": cards}}
            if op == "write":
                if a["card"] not in self.cards:
                    return {"ok": False, "error": f"no card '{a['card']}'"}
                self.cards[a["card"]] = a["text"]
                self.emit()
                return {"ok": True, "result": {"ok": True, "id": a["card"]}}
            if op == "insert_once":
                key = a["idempotency_key"]
                if key in self.keys:
                    return {"ok": True, "result": {"ok": True, "id": self.keys[key], "replayed": True}}
                cid = "status-%d" % (len(self.keys) + 1)
                self.keys[key] = cid
                self.cards[cid] = a["text"]
                self.emit()
                return {"ok": True, "result": {"ok": True, "id": cid, "replayed": False}}
            return {"ok": False, "error": f"unknown op {op}"}

    def status_cards(self):
        with self.lock:
            return [c for c, t in self.cards.items() if t.startswith("⟡")]


def wait_for(pred, timeout=15, what="condition"):
    end = time.time() + timeout
    while time.time() < end:
        v = pred()
        if v:
            return v
        time.sleep(0.05)
    raise AssertionError(f"timed out waiting for {what}")


class LoopCase(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = self.tmp.name
        self.home = os.path.join(self.dir, "home")
        self.orca_dir = os.path.join(self.dir, "orca")
        os.makedirs(self.home)
        os.makedirs(self.orca_dir)
        self.orca = os.path.join(self.dir, "fake-orca")
        with open(self.orca, "w") as f:
            f.write(FAKE_ORCA)
        os.chmod(self.orca, 0o755)
        self.token = os.path.join(self.dir, "token")
        with open(self.token, "w") as f:
            f.write("t")
        self.bridge = Bridge()
        self.procs = []
        self.logf = open(os.path.join(self.dir, "loop.log"), "a")
        # The page before the loop's first run: one old card, not speech.
        self.bridge.type("old-card", "already here before the loop")

    def tearDown(self):
        for p in self.procs:
            if p.poll() is None:
                os.killpg(p.pid, signal.SIGKILL)
                p.wait()
        self.bridge.server.shutdown()
        self.bridge.server.server_close()
        self.logf.close()
        self.tmp.cleanup()

    def start(self, crash_at="", **extra):
        env = dict(os.environ)
        env.update({
            "FOREMAN_PORT": str(self.bridge.port), "FOREMAN_HOME": self.home,
            "FOREMAN_TOKEN_FILE": self.token, "FOREMAN_ORCA": self.orca,
            "FOREMAN_TARGET": "run:run_test", "FOREMAN_LOCAL": LOCAL, "FOREMAN_ROSTER": "r-test",
            "FOREMAN_QUIET": "0.6", "FOREMAN_HEARTBEAT": "0.3", "FOREMAN_RETRY": "0.3",
            "FOREMAN_WATCH_MS": "150", "FOREMAN_TICK": "0.05", "FOREMAN_CRASH_AT": crash_at,
            "FAKE_ORCA_DIR": self.orca_dir,
        })
        env.update(extra)
        p = subprocess.Popen([sys.executable, "-B", LOOP], env=env, stdout=self.logf, stderr=self.logf,
                             start_new_session=True)
        self.procs.append(p)
        return p

    def kill(self, p):
        """SIGKILL the loop and its children (an Orca call in flight)."""
        os.killpg(p.pid, signal.SIGKILL)
        p.wait()

    def lines(self, name):
        path = os.path.join(self.orca_dir, name)
        if not os.path.exists(path):
            return []
        with open(path) as f:
            return [json.loads(l) for l in f if l.strip()]

    def intents(self, kind=None):
        path = os.path.join(self.home, "intents.jsonl")
        if not os.path.exists(path):
            return []
        out = []
        with open(path) as f:
            for l in f:
                try:
                    r = json.loads(l)
                except ValueError:
                    continue
                if kind is None or r["k"] == kind:
                    out.append(r)
        return out

    def started(self):
        wait_for(lambda: self.intents("start"), what="loop start")

    def assert_delivered_once(self, *texts):
        got = self.lines("delivered.jsonl")
        bodies = "\n".join(d["body"] for d in got)
        for t in texts:
            self.assertEqual(bodies.count(t), 1, f"{t!r} in {got}")
        return got


class TestCrashes(LoopCase):
    # r[verify durable.recover.test]
    # r[verify durable.commit.doubt]
    def test_kill_mid_mail_then_restart_delivers_once(self):
        """Orca delivered the mail, the loop died before it saw the
        receipt. The restart resends with the same key, Orca replays."""
        p = self.start()
        self.started()
        open(os.path.join(self.orca_dir, "hang"), "w").close()
        self.bridge.type("c1", "please look at the market board")
        wait_for(lambda: self.lines("delivered.jsonl"), what="first delivery")
        self.kill(p)
        self.assertEqual(len(self.intents("mail")), 1)
        self.assertEqual(self.intents("mailed"), [], "the loop never saw the receipt")
        os.remove(os.path.join(self.orca_dir, "hang"))
        self.start()
        wait_for(lambda: self.intents("mailed"), what="mailed after restart")
        self.assert_delivered_once("please look at the market board")
        self.assertEqual(len(self.lines("replays.jsonl")), 1, "the resend was a replay")
        self.assertEqual(self.intents("mailed")[0]["message_id"], "msg-1")

    def test_kill_during_quiet_keeps_the_words(self):
        """The old loop held speech in memory for QUIET seconds after
        marking the card heard; a kill then lost it."""
        p = self.start(FOREMAN_QUIET="30")
        self.started()
        self.bridge.type("c1", "words typed just before a crash")
        wait_for(lambda: self.intents("heard"), what="heard")
        self.kill(p)
        self.assertEqual(self.lines("delivered.jsonl"), [])
        self.start()
        wait_for(lambda: self.lines("delivered.jsonl"), what="delivery after restart", timeout=45)
        self.assert_delivered_once("words typed just before a crash")
        self.assertEqual(len(self.intents("heard")), 1, "heard once, not again on restart")

    def test_crash_points_each_end_in_one_delivery(self):
        for point in ["after-heard", "before-mail", "after-mail"]:
            with self.subTest(point=point):
                self.tearDown()
                self.setUp()
                p = self.start(crash_at=point)
                self.started()
                self.bridge.type("c1", f"crash at {point}")
                wait_for(lambda: p.poll() is not None, what=f"crash at {point}")
                self.assertEqual(p.returncode, 137)
                self.start()
                wait_for(lambda: self.intents("mailed"), what="mailed after restart")
                time.sleep(0.5)
                self.assert_delivered_once(f"crash at {point}")
                self.assertEqual(len(self.intents("heard")), 1)
                self.assertEqual(len(self.intents("mail")), 1)

    def test_orca_down_keeps_the_mail_open_and_retries_with_one_key(self):
        open(os.path.join(self.orca_dir, "down"), "w").close()
        p = self.start()
        self.started()
        self.bridge.type("c1", "sent while orca is down")
        wait_for(lambda: len(self.intents("mail-failed")) >= 2, what="two failed tries")
        self.kill(p)
        os.remove(os.path.join(self.orca_dir, "down"))
        self.start()
        wait_for(lambda: self.intents("mailed"), what="mailed")
        self.assert_delivered_once("sent while orca is down")
        keys = {r["key"] for r in self.intents("mail-failed") + self.intents("mailed")}
        self.assertEqual(len(keys), 1, "every try carried the same key")

    def test_a_stream_of_edits_is_one_mail_of_the_last_text(self):
        self.start(FOREMAN_QUIET="1.0")
        self.started()
        for t in ["hel", "hello fore", "hello foreman, one thing"]:
            self.bridge.type("c1", t)
            time.sleep(0.2)
        wait_for(lambda: self.intents("mailed"), what="mailed")
        time.sleep(0.5)
        got = self.assert_delivered_once("hello foreman, one thing")
        self.assertEqual(len(got), 1)

    def test_same_text_heard_twice_is_two_mails(self):
        self.start()
        self.started()
        self.bridge.type("c1", "yes")
        wait_for(lambda: self.intents("mailed"), what="first")
        self.bridge.type("c1", "no")
        wait_for(lambda: len(self.intents("mailed")) == 2, what="second")
        self.bridge.type("c1", "yes")
        wait_for(lambda: len(self.intents("mailed")) == 3, what="third")
        self.assertEqual(len(self.lines("delivered.jsonl")), 3)

    def test_old_content_is_not_mailed(self):
        self.start()
        self.started()
        wait_for(lambda: self.bridge.status_cards(), what="status card")
        time.sleep(0.5)
        self.assertEqual(self.lines("delivered.jsonl"), [])


class TestStatusCard(LoopCase):
    # r[verify durable.key.stable]
    def test_restarts_keep_one_status_card(self):
        for _ in range(3):
            p = self.start()
            wait_for(lambda: self.bridge.status_cards(), what="status card")
            time.sleep(0.4)
            self.kill(p)
        self.assertEqual(len(self.bridge.status_cards()), 1, self.bridge.cards)

    def test_a_deleted_status_card_is_replaced_once(self):
        p = self.start()
        first = wait_for(lambda: self.bridge.status_cards(), what="status card")[0]
        self.bridge.delete(first)
        wait_for(lambda: [c for c in self.bridge.status_cards() if c != first], what="replacement")
        time.sleep(0.6)
        self.kill(p)
        self.start()
        time.sleep(0.8)
        self.assertEqual(len(self.bridge.status_cards()), 1, self.bridge.cards)


class TestSwitchover(LoopCase):
    def test_takes_over_the_old_loops_files(self):
        """The old loop's state.json (cursor, known hashes, status card)
        and journal.jsonl. It heard c-lost (hash saved, `change`
        journaled) and died before `mailed`: the new loop mails it."""
        import hashlib
        h = lambda t: hashlib.sha256(t.encode()).hexdigest()[:12]
        self.bridge.type("c-done", "mailed by the old loop")
        self.bridge.type("c-lost-0123456789", "lost by the old loop")
        self.bridge.type("legacy-status", "⟡ loop status: heartbeat 19:00:00")
        with open(os.path.join(self.home, "state.json"), "w") as f:
            json.dump({"after": self.bridge.n, "last_hb": 0, "status_card": "legacy-status",
                       "cards": {"old-card": h("already here before the loop"),
                                 "c-done": h("mailed by the old loop"),
                                 "c-lost-0123456789": h("lost by the old loop")}}, f)
        with open(os.path.join(self.home, "journal.jsonl"), "w") as f:
            for r in [{"kind": "start"}, {"kind": "change", "card": "c-done"[:8]}, {"kind": "mailed"},
                      {"kind": "change", "card": "c-lost-0123456789"[:8]}]:
                f.write(json.dumps(r) + "\n")
        p = self.start()
        wait_for(lambda: self.intents("mailed"), what="recovered mail")
        time.sleep(0.6)
        got = self.assert_delivered_once("lost by the old loop")
        self.assertEqual(len(got), 1, "nothing else is mailed")
        self.assertEqual(self.bridge.status_cards(), ["legacy-status"], "the old status card is kept")
        self.kill(p)
        self.start()
        time.sleep(0.8)
        self.assertEqual(len(self.lines("delivered.jsonl")), 1, "migration runs once")


class TestIntentLog(unittest.TestCase):
    def test_a_torn_last_line_is_skipped_and_the_next_append_is_clean(self):
        sys.path.insert(0, HERE)
        import foreman_loop as fl
        with tempfile.TemporaryDirectory() as d:
            path = os.path.join(d, "intents.jsonl")
            with open(path, "w") as f:
                f.write(json.dumps({"k": "heard", "seq": 1, "card": "c", "hash": "h", "text": "x", "t": 0}) + "\n")
                f.write('{"k": "mail", "seq": 2, "ke')
            log = fl.IntentLog(path)
            self.assertEqual(len(log.records), 1)
            self.assertEqual(log.torn, 1)
            log.append("start")
            again = fl.IntentLog(path)
            self.assertEqual([r["k"] for r in again.records], ["heard", "start"])
            self.assertEqual(fl.fold(again.records)["pending"]["c"]["text"], "x")


if __name__ == "__main__":
    unittest.main()
