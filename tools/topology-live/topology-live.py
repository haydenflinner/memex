#!/usr/bin/env python3
"""topology-live — projects live machine truth onto the Nina page `network`.

Every TICK seconds it probes the bridges, daemons, hub, vite, memory and
disk, renders one text per map node, and rewrites a card only when its
rendered text differs from what the page holds now. The rewrite is a
minimal `splice` (common prefix and suffix kept), so a change of "up" to
"down" edits a few characters, not the whole card. It never inserts a card
per heartbeat: cards are found by the ids of the hand-drawn v1 map, and a
node whose card is gone is reported in the log, not re-created.

Honesty: a fact a probe proves (a health answer, a listening socket, a
fresh heartbeat file) is written plain. A fact that is only inferred (a
process exists, so it probably works) carries `~`. A node whose probe
fails DOWN_AFTER ticks in a row is struck through and names its last-seen
and down-since times. The legend carries the projector's own witness: a
"map checked" time that moves every WITNESS_MIN minutes, so a frozen map
is visible as a stale time.

  topology-live.py            run forever (TICK s)
  topology-live.py --once     one pass, print what would change, write it
  topology-live.py --dry      one pass, print the rendered texts, write nothing

Env: TOPO_PORT (bridge, default 4464), TOPO_PAGE (default network),
TOPO_TICK (default 20), TOPO_STATE (default ~/.nina/topology/state.json).
Token files are read, never printed.
"""
import json, os, re, sys, time, socket, subprocess, urllib.request, urllib.error

PORT = int(os.environ.get("TOPO_PORT", "4464"))
PAGE = os.environ.get("TOPO_PAGE", "network")
TICK = float(os.environ.get("TOPO_TICK", "20"))
DOWN_AFTER = 2          # failed probes in a row before a node is drawn down
WITNESS_MIN = 5         # the legend's "map checked" moves in 5-minute steps
HB_FRESH_S = 150        # foreman heartbeat older than this is stale
HOME = os.path.expanduser("~")
BRIDGE_DIR = os.path.join(HOME, ".nina", "bridge")
STATE = os.environ.get("TOPO_STATE", os.path.join(HOME, ".nina", "topology", "state.json"))

# v1 card ids (hand-drawn by the foreman, 2026-12-04). Prefixes resolve
# on the bridge when exactly one card matches.
CARD = {
    "legend": "24b321d525",
    "mac": "eccf4dc32a",
    "memory": "c2d989050a",
    "bridge": "58484557a4",
    "ear": "9d6bf31e12",
    "eye": "1bb5d272d2",
    "rw_arrow": "e64ba380ad",
    "mail_arrow": "972b5f3aa6",
    "clip_arrow": "f60f703f9a",
    "window": "4c1c897b8c",
    "pages_arrow": "ab0627af00",
    "voice": "4e53eaeabb",
    "supervisor": "fd372f1bf5",
    "workers": "41c2bacc78",
    "orders_arrow": "b7bfec8356",
    "spawn_arrow": "a6edc85c6c",
    "hb_arrow": "8d180826c3",
    "leftovers": "cd27628264",
}

LEGEND_HEAD = (
    "◆ **the map** · how your data moves\n\n"
    "🧑 you · 💻 this mac · 🧠 memory · 🌉 bridge · 👂 ear · 👁 eye · 🗣 voice-path · "
    "🪟 window · 🎛 supervisor · ⚙ workers · ☁️ far away\n\n"
    "arrows say what flows. `~` means: we think so, not proven."
)


def log(*a):
    print(time.strftime("%H:%M:%S"), *a, flush=True)


def hm(t):
    return time.strftime("%H:%M", time.localtime(t))


def hms(t):
    return time.strftime("%H:%M:%S", time.localtime(t))


# ---------------------------------------------------------------- bridge

def token(port):
    try:
        with open(os.path.join(BRIDGE_DIR, f"{port}.token")) as f:
            return f.read().strip()
    except OSError:
        return ""


def issue(op, args, port=PORT, timeout=15):
    data = json.dumps({"op": op, "args": args}).encode()
    req = urllib.request.Request(f"http://127.0.0.1:{port}/agent/issue", data=data, method="POST")
    req.add_header("x-nina-bridge-token", token(port))
    req.add_header("content-type", "application/json")
    with urllib.request.urlopen(req, timeout=timeout) as r:
        return json.loads(r.read())


def health(port, timeout=1.5):
    try:
        with urllib.request.urlopen(f"http://127.0.0.1:{port}/agent/health", timeout=timeout) as r:
            return json.loads(r.read())
    except (OSError, ValueError, urllib.error.URLError):
        return None


# ---------------------------------------------------------------- probes

def processes():
    """[(pid, start_epoch, argv0_basename, argv)] — argv is the command
    split on spaces (enough for these daemons; none has a spaced path)."""
    out = subprocess.run(["ps", "-axww", "-o", "pid=,lstart=,command="],
                         capture_output=True, text=True).stdout
    procs = []
    for line in out.splitlines():
        parts = line.split()
        if len(parts) < 7:
            continue
        pid = int(parts[0])
        try:
            start = time.mktime(time.strptime(" ".join(parts[1:6]), "%a %b %d %H:%M:%S %Y"))
        except ValueError:
            start = 0
        argv = parts[6:]
        procs.append((pid, start, os.path.basename(argv[0]), argv))
    return procs


def find(procs, exe, arg=None):
    """Processes whose executable basename is `exe` (or starts with
    `python` when exe is a .py name in argv[1]) and, when given, with
    `arg` among the arguments. Matching argv0 keeps agent sessions whose
    long prompts mention a daemon's name out of the count."""
    hits = []
    for p in procs:
        pid, start, base, argv = p
        if exe.endswith(".py"):
            ok = base.lower().startswith("python") and any(os.path.basename(a) == exe for a in argv[1:3])
        else:
            ok = base == exe
        if ok and (arg is None or arg in argv[1:]):
            hits.append(p)
    return hits


def listening(port, host="127.0.0.1", timeout=0.5):
    try:
        with socket.create_connection((host, port), timeout=timeout):
            return True
    except OSError:
        return False


def http_answers(url, timeout=1.5):
    try:
        urllib.request.urlopen(url, timeout=timeout)
        return True
    except urllib.error.HTTPError:
        return True  # any HTTP status is an answer
    except (OSError, urllib.error.URLError):
        return False


def listen_ports(pid):
    out = subprocess.run(["lsof", "-nP", "-a", "-p", str(pid), "-iTCP", "-sTCP:LISTEN", "-Fn"],
                         capture_output=True, text=True).stdout
    ports = set()
    for l in out.splitlines():
        if l.startswith("n"):
            m = re.search(r":(\d+)$", l)
            if m:
                ports.add(int(m.group(1)))
    return sorted(ports)


def cwd_of(pid):
    out = subprocess.run(["lsof", "-a", "-p", str(pid), "-d", "cwd", "-Fn"], capture_output=True, text=True).stdout
    for l in out.splitlines():
        if l.startswith("n"):
            return l[1:]
    return ""


def memory():
    """(level, free_pct) from memory_pressure; level from earlyoom's last
    line when it is there (it is the one that kills)."""
    free = None
    try:
        out = subprocess.run(["memory_pressure", "-Q"], capture_output=True, text=True, timeout=10).stdout
        m = re.search(r"free percentage: (\d+)%", out)
        free = int(m.group(1)) if m else None
    except (OSError, subprocess.TimeoutExpired):
        pass
    level = None
    try:
        with open(os.path.join(HOME, "Library/Logs/earlyoom.out.log"), "rb") as f:
            f.seek(0, 2)
            f.seek(max(0, f.tell() - 600))
            last = f.read().decode(errors="replace").strip().splitlines()[-1]
        m = re.search(r"pressure:\s*(\w+)", last)
        level = m.group(1) if m else None
    except (OSError, IndexError):
        pass
    return level, free


def disk_free_gb():
    st = os.statvfs(HOME)
    return st.f_bavail * st.f_frsize / 1e9


def probe():
    now = time.time()
    procs = processes()
    f = {"now": now}

    def proc_fact(hits):
        if not hits:
            return {"up": False}
        return {"up": True, "since": min(p[1] for p in hits), "pids": [p[0] for p in hits]}

    f["foreman"] = proc_fact(find(procs, "foreman-loop.py"))
    try:
        hb = json.load(open(os.path.join(HOME, ".nina/foreman/state.json"))).get("last_hb")
    except (OSError, ValueError):
        hb = None
    f["foreman"]["hb"] = hb
    f["foreman"]["hb_fresh"] = bool(hb) and now - hb < HB_FRESH_S
    f["clipwatch"] = proc_fact(find(procs, "clipwatch"))
    f["cliploop"] = proc_fact(find(procs, "clipboard-loop.py"))
    f["router"] = proc_fact(find(procs, "literate-quick", "--orca-router"))
    f["quick"] = proc_fact(find(procs, "literate-quick", "--thin"))
    f["orca"] = proc_fact(find(procs, "Orca"))
    agents = [p for p in procs if p[2] in ("claude", "codex", "devin")]
    f["agents"] = len(agents)

    # bridges: every token file names a port; health is the proof
    bridges = {}
    stale = 0
    for name in sorted(os.listdir(BRIDGE_DIR)) if os.path.isdir(BRIDGE_DIR) else []:
        m = re.fullmatch(r"(\d+)\.token", name)
        if not m:
            continue
        port = int(m.group(1))
        h = health(port)
        if h and h.get("ok"):
            since = None
            pid = h.get("pid")
            for p in procs:
                if p[0] == pid:
                    since = p[1]
            bridges[port] = {"page": h.get("page"), "link": h.get("link"), "since": since,
                             "connected": h.get("connected")}
        else:
            stale += 1
    f["bridges"], f["stale_tokens"] = bridges, stale

    # the hub: hub.json names the pair; a listening relay and an answering
    # keeper http are the proof
    try:
        hub = json.load(open(os.path.join(HOME, ".devnet-hub/hub.json")))
    except (OSError, ValueError):
        hub = {}
    pids = {p[0]: p for p in procs}
    kp, rp = hub.get("keeperPid"), hub.get("relayPid")
    relay_port = hub.get("port", 3340)
    kh = hub.get("keeperHttp", "127.0.0.1:3341")
    f["hub"] = {
        "keeper_alive": kp in pids, "relay_alive": rp in pids,
        "keeper_since": pids[kp][1] if kp in pids else None,
        "relay_port": relay_port, "relay_listen": listening(relay_port),
        "keeper_http": kh, "keeper_answers": http_answers(f"http://{kh}/"),
    }

    # leftovers: test keepers and relays run from a temp dir
    tk = [p for p in procs if p[2] == "literate-keeper" and any("/lit-keeper-" in a for a in p[3])]
    tr = [p for p in procs if p[2] == "iroh-relay" and any("/lit-relay-" in a for a in p[3])]
    trees = set()
    for p in tk + tr:
        m = re.search(r"/workspaces/dsa/([^/]+)/", p[3][0])
        trees.add(m.group(1) if m else "?")
    f["leftovers"] = {"keepers": len(tk), "relays": len(tr), "trees": sorted(trees)}

    # vite: the dev servers that listen, and where they serve from
    vites = []
    for p in procs:
        if p[2] == "node" and any(a.endswith("vite.js") or a.endswith("/vite") for a in p[3][1:3]):
            for port in listen_ports(p[0]):
                vites.append((port, cwd_of(p[0]), p[1]))
    f["vite"] = sorted(vites)

    f["mem_level"], f["mem_free"] = memory()
    f["disk_gb"] = disk_free_gb()
    return f


# ---------------------------------------------------------------- render

class Track:
    """Hysteresis and last-seen for one node: up at once, down only after
    DOWN_AFTER failed probes in a row. Persisted in the state file so a
    projector restart keeps the times."""

    def __init__(self, st, key):
        self.d = st.setdefault("nodes", {}).setdefault(key, {})

    def feed(self, up, now):
        d = self.d
        if up:
            d["fails"] = 0
            d["last_seen"] = now
            d.pop("down_since", None)
        else:
            d["fails"] = d.get("fails", 0) + 1
            if d["fails"] >= DOWN_AFTER and "down_since" not in d:
                d["down_since"] = now
        return self.up

    @property
    def up(self):
        return self.d.get("fails", 0) < DOWN_AFTER

    def down_line(self):
        ls = self.d.get("last_seen")
        seen = f"last seen {hms(ls)}" if ls else "never seen by this projector"
        return f"{seen} · down since {hms(self.d['down_since'])}"


def node(title, up, track, lines_up, lines_down=None):
    """Up: title + lines. Down: struck title, DOWN, the last-seen line."""
    if up:
        if track.d.get("fails", 0):
            # one probe failed, not yet DOWN_AFTER: say so rather than
            # quietly drop the facts the failed probe could not give
            lines_up = lines_up + ["`~` missed the last probe — checking again"]
        return title + "\n\n" + "\n".join(lines_up)
    body = [track.down_line()] + (lines_down or [])
    return f"◌ ~~{title}~~ · **down**\n\n" + "\n".join(body)


def arrow(text, up, what="stopped"):
    return text if up else f"{text.split(' ', 1)[0]} ~~{text.split(' ', 1)[1]}~~ · {what}"


def sticky(st, key, value, step=10, margin=3):
    """A value shown in steps of `step` that moves to a new step only
    when the value leaves the shown step by `margin`, so a reading that
    sits on a boundary does not rewrite the card every tick."""
    if value is None:
        return st.get(key)
    shown = st.get(key)
    if shown is None or value < shown - margin or value >= shown + step + margin:
        shown = int(value // step * step)
        st[key] = shown
    return shown


def render(f, st):
    now = f["now"]
    T = {}

    def tracked(key, up):
        t = Track(st, key)
        t.feed(up, now)
        return t

    # legend: the projector's own witness, in WITNESS_MIN steps
    step = int(now // (WITNESS_MIN * 60)) * WITNESS_MIN * 60
    T["legend"] = (LEGEND_HEAD + "\n\n" +
                   f"live: `tools/topology-live` redraws this map from probes every {int(TICK)} s · "
                   f"map checked {hm(step)}\nif that time is over 10 min old, the projector is down "
                   "and nothing here is current. ◌ ~~struck~~ = down, with its last-seen time.")

    # this mac: memory and disk, bucketed so small moves do not rewrite
    lvl, free = f["mem_level"], f["mem_free"]
    mb = sticky(st, "mem_bucket", free)
    db = sticky(st, "disk_bucket", f["disk_gb"])
    mem = f"memory {lvl or '?'}" + (f", {mb}%+ free" if mb is not None else "")
    disk = f"disk {db} GB+ free"
    T["mac"] = f"💻 **this mac** — everything below lives inside it\n{mem} · {disk}"

    # memory: hub keeper + relay
    h = f["hub"]
    hub_up = h["keeper_alive"] and h["relay_listen"]
    t = tracked("memory", hub_up)
    since = f"since {hm(h['keeper_since'])}" if h["keeper_since"] else ""
    T["memory"] = node(
        "🧠 **the memory**", t.up, t,
        ["keeper + local hub · your pages live here",
         f"relay :{h['relay_port']} " + ("listening" if h["relay_listen"] else "**not listening**") +
         " · keeper " + ("answers" if h["keeper_answers"] else "**silent**") +
         (f" · {since}" if since else "")],
        [f"keeper pid {'alive' if h['keeper_alive'] else 'gone'} · relay :{h['relay_port']} "
         f"{'listening' if h['relay_listen'] else 'closed'}"])

    # bridge: the user's thin, and the others counted
    b = f["bridges"].get(PORT)
    t = tracked("bridge", b is not None)
    others = sorted(p for p in f["bridges"] if p != PORT)
    other = (f"+{len(others)} bridge{'s' if len(others) != 1 else ''} " +
             " ".join(f":{p}" for p in others)) if others else "no other bridges"
    if b:
        link = "sync link up" if b["link"] == "up" else f"sync link **{b['link']}**"
        T["bridge"] = node(f"🌉 **the bridge** · thin :{PORT}", True, t,
                           ["how programs read + write your pages",
                            (f"since {hm(b['since'])} · " if b["since"] else "") + f"{link} · {other}"])
    else:
        T["bridge"] = node(f"🌉 **the bridge** · thin :{PORT}", t.up, t,
                           ["how programs read + write your pages",
                            "`~` health did not answer once — retrying"], [other])
    T["rw_arrow"] = arrow("⬌ reads + writes", t.up)

    # ear: quick panel + orca router
    r, q = f["router"], f["quick"]
    t = tracked("ear", r["up"])
    T["ear"] = node("👂 **the ear** · quick + router", t.up, t,
                    ["hears keystrokes, mails them to the foreman",
                     (f"router since {hm(r['since'])}" if r["up"] else "router `~` restarting") + " · " +
                     (f"panel since {hm(q['since'])}" if q["up"] else "panel **not running**") +
                     " · `~` delivery unwitnessed"],
                    ["the router is not running — keystrokes are not mailed"])
    T["mail_arrow"] = arrow("⬌ mails", t.up)

    # eye: clipwatch | clipboard-loop
    cw, cl = f["clipwatch"], f["cliploop"]
    t = tracked("eye", cw["up"] and cl["up"])
    T["eye"] = node("👁 **the eye** · clipwatch", t.up, t,
                    ["every copy lands on the clipboard page",
                     f"watching since {hm(min(cw['since'], cl['since']))} · "
                     "`~` alive, but no heartbeat proves it reads" if cw["up"] and cl["up"] else ""],
                    [("clipwatch gone" if not cw["up"] else "clipwatch alive") + " · " +
                     ("clipboard-loop gone" if not cl["up"] else "clipboard-loop alive"),
                     "copies are not reaching the clipboard page"])
    T["clip_arrow"] = arrow("⬌ clips", t.up)

    # window: vite devnet
    v = f["vite"]
    t = tracked("window", bool(v))
    if v:
        where = " · ".join(f":{p} in {short(c)}" for p, c, _ in v[:3])
        title = f"🪟 **the window** · devnet :{v[0][0]}"
        T["window"] = node(title, True, t, ["the workbench Nina runs in",
                                            f"vite {where} · since {hm(min(x[2] for x in v))}"])
    else:
        T["window"] = node("🪟 **the window** · devnet", t.up, t,
                           ["the workbench Nina runs in", "`~` vite not seen once — retrying"],
                           ["no vite dev server listening"])
    T["pages_arrow"] = arrow("⬍ the pages", t.up)

    # voice-path: foreman loop + its heartbeat file (the witness)
    fm = f["foreman"]
    t = tracked("voice", fm["up"])
    if fm["hb_fresh"]:
        hb = "heartbeat fresh (≤ 2½ min old)"
    elif fm["hb"]:
        hb = f"heartbeat **stale** since {hm(fm['hb'])} `~` wedged?"
    else:
        hb = "no heartbeat file"
    T["voice"] = node("🗣 **the voice-path** · foreman loop", t.up, t,
                      ["page → 6s quiet → mail → foreman",
                       f"since {hm(fm['since'])} · {hb}" if fm["up"] else hb],
                      [hb])
    T["hb_arrow"] = arrow("⬍ heartbeat ⟡", t.up and fm["hb_fresh"], "silent")

    # supervisor: Orca
    o = f["orca"]
    t = tracked("supervisor", o["up"])
    T["supervisor"] = node("🎛 **the supervisor** · Orca", t.up, t,
                           ["spawns workers, carries mail",
                            "out-of-band on purpose" + (f" · since {hm(o['since'])}" if o["up"] else "")],
                           ["no Orca process — no new workers, no mail"])
    T["orders_arrow"] = arrow("⬌ work orders", t.up)
    T["spawn_arrow"] = arrow("⬌ spawn", t.up)

    # workers: agent sessions, inferred
    n = f["agents"]
    T["workers"] = ("⚙ **the workers** · lanes\n\nreceipts · witness · notary\n"
                    f"`~` {n} agent session{'s' if n != 1 else ''} running (claude · codex · devin)")

    # leftovers
    lo = f["leftovers"]
    if lo["keepers"] or lo["relays"]:
        T["leftovers"] = ("🧹 **leftovers**\n\n"
                          f"{lo['keepers']} test keepers + {lo['relays']} relays still running\n"
                          f"from {', '.join(lo['trees'])}\n"
                          f"{f['stale_tokens']} stale bridge tokens — the pruning list")
    else:
        T["leftovers"] = ("🧹 **leftovers**\n\nno test keepers or relays running\n"
                          f"{f['stale_tokens']} stale bridge tokens")

    return {k: drop_blank(v) for k, v in T.items()}


def short(path):
    """/Users/wow/code/dsa/host/web -> code/dsa: the checkout, not the subdir."""
    parts = path.replace(HOME + "/", "").split("/")
    if "host" in parts:
        parts = parts[:parts.index("host")]
    return "/".join(parts[-2:]) or path


def drop_blank(text):
    """Drop empty body lines a missing fact left behind; keep paragraph breaks."""
    out = []
    for para in text.split("\n\n"):
        lines = [l for l in para.split("\n") if l.strip()]
        if lines:
            out.append("\n".join(lines))
    return "\n\n".join(out)


# ---------------------------------------------------------------- write

def u16(s):
    return len(s.encode("utf-16-le")) // 2


def splice_args(old, new):
    """Minimal splice: (pos, len, text) in utf16 units over the common
    prefix and suffix, so the CRDT sees only the changed run."""
    a, b = old, new
    i = 0
    while i < len(a) and i < len(b) and a[i] == b[i]:
        i += 1
    j = 0
    while j < len(a) - i and j < len(b) - i and a[-1 - j] == b[-1 - j]:
        j += 1
    return u16(a[:i]), u16(a[i:len(a) - j]), b[i:len(b) - j]


def page_cards():
    r = issue("readpage", {"page": PAGE})
    if not r.get("ok"):
        raise RuntimeError(r.get("error"))
    return r["result"]["cards"]


def apply(texts, dry=False):
    cards = page_cards()
    by_prefix = {}
    for key, pref in CARD.items():
        hits = [c for c in cards if c["id"].startswith(pref)]
        by_prefix[key] = hits[0] if len(hits) == 1 else None
    changed = []
    for key, text in texts.items():
        c = by_prefix.get(key)
        if c is None:
            log(f"card for {key} ({CARD[key]}) is gone; not re-creating it")
            continue
        if c["text"] == text:
            continue
        changed.append(key)
        if dry:
            log(f"would rewrite {key}:\n{text}\n")
            continue
        pos, ln, ins = splice_args(c["text"], text)
        r = issue("splice", {"page": PAGE, "card": c["id"], "pos": pos, "len": ln, "text": ins})
        if not r.get("ok"):
            log(f"splice {key} refused ({r.get('error')}); writing whole card")
            r = issue("write", {"page": PAGE, "card": c["id"], "text": text})
        log(f"rewrote {key} (+{u16(ins)}/-{ln} utf16)" + ("" if r.get("ok") else f" FAILED {r.get('error')}"))
    return changed


def load_state():
    try:
        return json.load(open(STATE))
    except (OSError, ValueError):
        return {}


def save_state(st):
    os.makedirs(os.path.dirname(STATE), exist_ok=True)
    tmp = STATE + ".tmp"
    with open(tmp, "w") as fh:
        json.dump(st, fh)
    os.replace(tmp, STATE)


def main():
    dry = "--dry" in sys.argv
    once = dry or "--once" in sys.argv
    st = load_state()
    while True:
        t0 = time.time()
        try:
            f = probe()
            texts = render(f, st)
            if dry:
                for k, v in texts.items():
                    print(f"--- {k}\n{v}")
            apply(texts, dry=dry)
            st["last_tick"] = t0
            if not dry:
                save_state(st)
        except Exception as e:  # keep running; the legend's witness goes stale if this repeats
            log("tick failed:", type(e).__name__, e)
        if once:
            return
        time.sleep(max(1.0, TICK - (time.time() - t0)))


if __name__ == "__main__":
    main()
