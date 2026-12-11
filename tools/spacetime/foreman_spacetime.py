#!/usr/bin/env python3
"""The foreman loop's spacetime: one real cycle, replayed, and every crash
history of it enumerated.

The foreman loop (tools/foreman-loop/foreman_loop.py) is deterministic
once its peers are: given the same page and the same Orca answers, it
writes the same intent records with the same keys (a mail key is a UUIDv5
of card, text hash and heard seq). So it can be replayed, and its crash
histories can be listed, using the real program:

1. Record. Run the real loop against the test suite's fake thin bridge
   and fake Orca. The person types one card; the loop hears it, mails it
   and writes the status card. Every intent record, page edit and Orca
   delivery is a trace event.
2. Replay. Run the same cycle again and compare the two runs' digests
   over everything but the clock. Equal digests are the replay check.
3. Enumerate. The intent log is the only thing that crosses a crash. For
   every prefix of the recorded log (a crash after record k), with and
   without a torn half of record k+1, and, after a `mail` record, with
   Orca having delivered or not (the in-doubt commit point), build the
   files that crash leaves, start the real loop on them, and count
   deliveries. Each crash history is a branch in the trace; it passes
   when the person's words reach Orca exactly once.

Writes a spacetime trace (tools/spacetime/trace.js format) to stdout or
--out. --check reruns and compares against a trace written before.

  python3 -B tools/spacetime/foreman_spacetime.py --out tools/spacetime/corpus/foreman-crash-histories.trace.jsonl
"""
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
FL = os.path.join(os.path.dirname(HERE), "foreman-loop")
sys.path.insert(0, FL)
import test_foreman_loop as T  # noqa: E402  (the fake bridge and fake Orca)
import foreman_loop as F  # noqa: E402  (text_hash, fold, mail_key)

WORDS = "please look at the market board"
CARD = "c1"
# The fake Orca of the test suite, with a clock on each delivery.
FAKE_ORCA = T.FAKE_ORCA.replace('json.dumps({"key": key}) + "\\n"', 'json.dumps({"key": key, "t": time.time()}) + "\\n"') \
    .replace('json.dumps({"key": key, "to": flag("--to"), "body": flag("--body")})',
             'json.dumps({"key": key, "to": flag("--to"), "body": flag("--body"), "t": time.time()})')
assert FAKE_ORCA.count('"t": time.time()') == 2, "the fake Orca changed shape"


class World:
    """One run's files: the loop's home, the fake Orca's dir, a bridge."""

    def __init__(self):
        self.tmp = tempfile.mkdtemp(prefix="foreman-st-")
        self.home = os.path.join(self.tmp, "home")
        self.orca_dir = os.path.join(self.tmp, "orca")
        os.makedirs(self.home)
        os.makedirs(self.orca_dir)
        self.orca = os.path.join(self.tmp, "fake-orca")
        with open(self.orca, "w") as f:
            f.write(FAKE_ORCA)
        os.chmod(self.orca, 0o755)
        self.token = os.path.join(self.tmp, "token")
        with open(self.token, "w") as f:
            f.write("t")
        self.bridge = T.Bridge()
        self.bridge.type("old-card", "already here before the loop")
        self.log = open(os.path.join(self.tmp, "loop.log"), "a")
        self.proc = None

    def start(self):
        env = dict(os.environ)
        env.update({
            "FOREMAN_PORT": str(self.bridge.port), "FOREMAN_HOME": self.home,
            "FOREMAN_TOKEN_FILE": self.token, "FOREMAN_ORCA": self.orca,
            "FOREMAN_TARGET": "run:run_test", "FOREMAN_LOCAL": T.LOCAL, "FOREMAN_ROSTER": "r-test",
            # The first heartbeat inserts the status card at once; a far
            # second one keeps later heartbeats out of the cycle.
            "FOREMAN_QUIET": "0.5", "FOREMAN_HEARTBEAT": "999", "FOREMAN_RETRY": "0.3",
            "FOREMAN_WATCH_MS": "150", "FOREMAN_TICK": "0.05", "FAKE_ORCA_DIR": self.orca_dir,
        })
        self.proc = subprocess.Popen([sys.executable, "-B", T.LOOP], env=env, stdout=self.log,
                                     stderr=self.log, start_new_session=True)

    def stop(self):
        if self.proc and self.proc.poll() is None:
            os.killpg(self.proc.pid, 9)
            self.proc.wait()

    def close(self):
        self.stop()
        self.bridge.server.shutdown()
        self.bridge.server.server_close()
        self.log.close()
        shutil.rmtree(self.tmp, ignore_errors=True)

    def intents(self):
        out = []
        p = os.path.join(self.home, "intents.jsonl")
        if os.path.exists(p):
            for line in open(p, "rb").read().split(b"\n"):
                try:
                    out.append(json.loads(line))
                except ValueError:
                    pass
        return out

    def orca_lines(self, name):
        p = os.path.join(self.orca_dir, name)
        return [json.loads(l) for l in open(p)] if os.path.exists(p) else []

    def settled(self):
        """No open mail, nothing pending, a mail sent and a status card."""
        recs = self.intents()
        f = F.fold(recs)
        kinds = [r["k"] for r in recs]
        return not f["open_mail"] and not f["pending"] and "mailed" in kinds and "status" in kinds


def shape(rec):
    """A record without its clock: what a replay must reproduce."""
    return {k: v for k, v in rec.items() if k not in ("t", "body")}


def record_cycle():
    """Run one real cycle; return (records, page edits, deliveries, t0)."""
    w = World()
    try:
        t0 = time.time()
        w.start()
        # The person writes after the status card is up, so every run
        # writes the same records in the same order.
        T.wait_for(lambda: [r for r in w.intents() if r["k"] == "status"], what="status card")
        typed = time.time()
        w.bridge.type(CARD, WORDS)
        T.wait_for(w.settled, timeout=20, what="a settled cycle")
        time.sleep(0.3)
        return w.intents(), [{"t": typed, "card": CARD}], w.orca_lines("delivered.jsonl"), t0
    finally:
        w.close()


# r[impl spacetime.crash.enumerate]
def crash_state(records, k, torn, delivered):
    """Run the real loop from the files a crash after record k leaves."""
    w = World()
    try:
        prefix = records[:k]
        lines = [json.dumps(r, ensure_ascii=False) + "\n" for r in prefix]
        raw = "".join(lines)
        if torn and k < len(records):
            nxt = json.dumps(records[k], ensure_ascii=False)
            raw += nxt[: len(nxt) // 2]  # a crash mid-append
        with open(os.path.join(w.home, "intents.jsonl"), "w") as f:
            f.write(raw)
        # The page as the crash left it: the person's card is on it, and the
        # status card if its insert was recorded.
        w.bridge.type(CARD, WORDS)
        for r in prefix:
            if r["k"] == "status":
                w.bridge.keys[r["key"]] = r["id"]
                w.bridge.cards[r["id"]] = "⟡ loop status: heartbeat 00:00:00"
        # The state cache never runs ahead of the log: it knows the old
        # card and every hash the prefix heard.
        start = next((r for r in prefix if r["k"] == "start"), None)
        cards = {"old-card": F.text_hash("already here before the loop")}
        for r in prefix:
            if r["k"] == "heard":
                cards[r["card"]] = r["hash"]
        with open(os.path.join(w.home, "state.json"), "w") as f:
            json.dump({"after": start["cursor"] if start else 1, "cards": cards, "last_hb": 0}, f)
        # Orca's side of the crash: a mail the prefix records as mailed was
        # delivered (that happened); an open one was delivered only in the
        # in-doubt branch.
        if delivered or any(r["k"] == "mailed" for r in prefix):
            mail = [r for r in prefix if r["k"] == "mail"][-1]
            with open(os.path.join(w.orca_dir, "requests.json"), "w") as f:
                json.dump({mail["key"]: {"ok": True, "result": {"messageId": "msg-1"}}}, f)
            with open(os.path.join(w.orca_dir, "delivered.jsonl"), "w") as f:
                f.write(json.dumps({"key": mail["key"], "to": "run:run_test", "body": mail["body"], "t": 0}) + "\n")
        before = len(w.intents())
        t0 = time.time()
        w.start()
        try:
            T.wait_for(w.settled, timeout=15, what="a settled restart")
        except AssertionError:
            pass
        time.sleep(0.3)
        recs = w.intents()
        got = w.orca_lines("delivered.jsonl")
        return {
            "after": recs[before:],
            "delivered": sum(1 for d in got if WORDS in (d.get("body") or "")),
            "fresh": [d for d in got if d.get("t")],
            "replays": w.orca_lines("replays.jsonl"),
            "t0": t0,
        }
    finally:
        w.close()


# r[impl spacetime.replay.digest]
def digest(recs):
    h = hashlib.sha256()
    for r in recs:
        h.update(json.dumps(shape(r), sort_keys=True).encode() + b"\n")
    return h.hexdigest()


def build(check_against=None):
    records, typed, deliveries, t0 = record_cycle()
    replay, _, _, _ = record_cycle()
    d1, d2 = digest(records), digest(replay)
    ev = []
    worldlines = [
        {"id": "person", "label": "the person", "kind": "person"},
        {"id": "loop", "label": "foreman loop (recorded run)", "kind": "process"},
        {"id": "log", "label": "intents.jsonl", "kind": "service"},
        {"id": "orca", "label": "Orca (fake, keyed)", "kind": "service"},
    ]
    n = [0]

    def add(t, w, kind, parents=(), **kw):
        n[0] += 1
        e = {"id": f"e{n[0]}", "t": t, "w": w, "kind": kind, "parents": [p for p in parents if p]}
        e.update({k: v for k, v in kw.items() if v is not None})
        ev.append(e)
        return e["id"]

    # The recorded cycle on a logical clock: one tick per record, the
    # person's edit and Orca's delivery at the tick they fall in.
    log_id = {}
    last_loop = None
    typed_id = None
    step = 0
    for r in records:
        step += 1
        if r["k"] == "heard" and typed_id is None:
            typed_id = add(step - 0.5, "person", "types", entity="foreman:c1", mark="accept",
                           label="the person writes on the foreman page", data={"chars": len(WORDS), "class": "foreman voice → Orca, crash harness", "wall": typed[0]["t"] - t0})
        parents = [typed_id] if r["k"] == "heard" else []
        if r["k"] == "mailed":
            parents.append(deliver_id)
        last_loop = add(step, "loop", r["k"], parents, entity="foreman:c1" if r["k"] in ("heard", "mail", "mailed") else None,
                        label=f"#{r['seq']} {r['k']}" + (f" key {r['key'][:8]}" if r.get("key") else ""),
                        data={"record": shape(r), "wall": round(r["t"] - t0, 3)})
        log_id[r["seq"]] = add(step + 0.1, "log", "append", [last_loop], label=f"record #{r['seq']} durable ({r['k']})",
                               data={"seq": r["seq"]})
        if r["k"] == "mail":
            d = deliveries[0]
            deliver_id = add(step + 0.5, "orca", "deliver", [log_id[r["seq"]]], entity="foreman:c1", mark="evidence",
                             label=f"delivered once under key {r['key'][:8]}", data={"key": r["key"], "wall": round(d["t"] - t0, 3)})

    # The crash histories.
    results = []
    N = len(records)
    cases = []
    for k in range(1, N + 1):
        kinds = [r["k"] for r in records[:k]]
        open_mail = kinds.count("mail") > kinds.count("mailed")
        cases.append((k, False, False))
        if k < N:
            cases.append((k, True, False))
        if open_mail:
            cases.append((k, False, True))
    for (k, torn, delivered) in cases:
        res = crash_state(records, k, torn, delivered)
        ok = res["delivered"] == 1
        name = f"crash after #{k}" + (" (torn #%d)" % (k + 1) if torn else "") + (" · Orca had delivered" if delivered else "")
        wid = f"b{k}{'t' if torn else ''}{'d' if delivered else ''}"
        worldlines.append({"id": wid, "label": name, "kind": "branch"})
        base = records[k - 1]["seq"]
        at = k + 0.2
        cid = add(at, wid, "crash", [log_id[base]], mark="crash", entity="foreman:c1",
                  label=name, data={"k": k, "torn": torn, "orca_had_delivered": delivered,
                                    "survives": [shape(r) for r in records[:k]][-1]})
        prev = cid
        tick = at
        for r in res["after"]:
            tick += 1
            parents = [prev]
            prev = add(tick, wid, r["k"], parents, entity="foreman:c1" if r["k"] in ("heard", "mail", "mailed") else None,
                       mark="replay" if r["k"] == "start" else None,
                       label=f"#{r['seq']} {r['k']}" + (f" key {r['key'][:8]}" if r.get("key") else ""),
                       data={"record": shape(r)})
        tick += 1
        verdict = "exactly once" if ok else f"{res['delivered']} deliveries"
        how = ("Orca replayed the first delivery" if res["replays"] else "delivered after the restart") if ok else "the words were lost" if res["delivered"] == 0 else "the words were mailed twice"
        add(tick, wid, "outcome", [prev], entity="foreman:c1", mark="evidence" if ok else "fail",
            label=f"{verdict}: {how}", data={"deliveries": res["delivered"], "replays": len(res["replays"]), "digest": digest(res["after"])})
        results.append({"case": name, "deliveries": res["delivered"], "replays": len(res["replays"]), "ok": ok, "digest": digest(res["after"])})

    header = {
        "spacetime": 1, "trace": "foreman-crash-histories",
        "title": "The foreman loop: one cycle, replayed, and every crash history of it",
        "clock": "logical", "determinism": "replayable",
        "source": {"kind": "foreman-loop", "code": "tools/foreman-loop/foreman_loop.py",
                   "harness": "tools/spacetime/foreman_spacetime.py", "peers": "tools/foreman-loop/test_foreman_loop.py Bridge + fake Orca"},
        "replay": {"digest": d1, "replay_digest": d2, "equal": d1 == d2, "records": len(records)},
        "enumeration": {"histories": len(results), "exactly_once": sum(r["ok"] for r in results), "cases": results},
        "worldlines": worldlines,
    }
    if check_against:
        old = json.loads(open(check_against).readline())
        mism = [c["case"] for c, o in zip(results, old["enumeration"]["cases"]) if c["digest"] != o["digest"] or c["case"] != o["case"]]
        header["check"] = {"against": os.path.basename(check_against), "same_record_digest": old["replay"]["digest"] == d1, "branches_differ": mism}
    return header, ev


def main():
    args = sys.argv[1:]
    out = args[args.index("--out") + 1] if "--out" in args else None
    check = args[args.index("--check") + 1] if "--check" in args else None
    header, ev = build(check)
    text = "\n".join(json.dumps(r, ensure_ascii=False) for r in [header] + ev) + "\n"
    if out:
        with open(out, "w") as f:
            f.write(text)
    else:
        sys.stdout.write(text)
    e = header["enumeration"]
    print(f"replay: digests {'equal' if header['replay']['equal'] else 'DIFFER'}; "
          f"{e['exactly_once']}/{e['histories']} crash histories deliver exactly once", file=sys.stderr)
    if "check" in header:
        print(f"check: {json.dumps(header['check'])}", file=sys.stderr)
    bad = not header["replay"]["equal"] or e["exactly_once"] != e["histories"]
    if "check" in header:
        bad = bad or not header["check"]["same_record_digest"] or header["check"]["branches_differ"]
    sys.exit(1 if bad else 0)


if __name__ == "__main__":
    main()
