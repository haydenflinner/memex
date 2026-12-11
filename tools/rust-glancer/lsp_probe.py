#!/usr/bin/env python3
"""Minimal LSP client: launch `rust-glancer lsp` against a root, probe it.

Usage: lsp_probe.py <root> <file>:<line>:<col> [<file>:<line>:<col> ...]
Prints definition + references results for each position, plus
documentSymbol counts and the server's peak RSS (macOS ps).
"""
import json, os, subprocess, sys, threading, time

root = os.path.abspath(sys.argv[1])
positions = []
for spec in sys.argv[2:]:
    f, l, c = spec.rsplit(":", 2)
    positions.append((os.path.abspath(f), int(l) - 1, int(c) - 1))  # -> 0-based

proc = subprocess.Popen(
    ["rust-glancer", "lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
    stderr=open("/tmp/lsp_stderr.log","w"), cwd=root)

_id = [0]
pending = {}
notifications = []
lock = threading.Lock()

def send(msg):
    body = json.dumps(msg).encode()
    proc.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
    proc.stdin.flush()

def request(method, params=None):
    _id[0] += 1
    req = {"jsonrpc": "2.0", "id": _id[0], "method": method}
    if params is not None:
        req["params"] = params
    ev = threading.Event()
    with lock:
        pending[_id[0]] = ev
    send(req)
    ev.wait(300)
    with lock:
        return pending.pop(_id[0], None), getattr(ev, "result", None)

def reader():
    buf = proc.stdout
    while True:
        headers = {}
        while True:
            line = buf.readline()
            if not line:
                return
            line = line.strip()
            if not line:
                break
            k, _, v = line.partition(b":")
            headers[k.strip().lower()] = v.strip()
        n = int(headers.get(b"content-length", 0))
        if not n:
            continue
        msg = json.loads(buf.read(n))
        if "id" in msg and "method" not in msg:
            with lock:
                ev = pending.get(msg["id"])
            if ev:
                ev.result = msg
                ev.set()
        elif "method" in msg and "id" not in msg:
            notifications.append(msg["method"])
            if msg["method"] == "$/progress":
                v = msg.get("params", {}).get("value", {})
                if v.get("kind") in ("begin", "end"):
                    print("  progress:", v.get("title", ""), v.get("message", ""), flush=True)
        elif "method" in msg and "id" in msg:
            # server->client request; answer null/empty
            resp = {"jsonrpc": "2.0", "id": msg["id"], "result": None}
            if msg["method"] in ("workspace/configuration",):
                resp["result"] = [None] * len(msg.get("params", {}).get("items", []))
            send(resp)

threading.Thread(target=reader, daemon=True).start()

def rss():
    try:
        out = subprocess.check_output(
            ["ps", "-o", "rss=", "-p", str(proc.pid)]).strip()
        return int(out) // 1024
    except Exception:
        return -1

t0 = time.time()
_, resp = request("initialize", {
    "processId": os.getpid(),
    "rootUri": "file://" + root,
    "capabilities": {
        "textDocument": {"publishDiagnostics": {}},
        "workspace": {"configuration": True},
    },
    "initializationOptions": {"indexing": {"packageScope": "workspace-only"}},
})
print("initialized in %.1fs, rss=%dMB" % (time.time() - t0, rss()))
if resp and resp.get("result"):
    caps = resp["result"].get("capabilities", {})
    print("server caps:", sorted(k for k in caps if not k.startswith("textDocumentSync"))[:15])

send({"jsonrpc": "2.0", "method": "initialized", "params": {}})

# Open the document first: this server indexes lazily, then poll the
# definition request until deferred indexing catches up (or deadline).
deadline = time.time() + 600
for f, l, c in positions:
    uri = "file://" + f
    text = open(f).read()
    send({"jsonrpc": "2.0", "method": "textDocument/didOpen", "params": {
        "textDocument": {"uri": uri, "languageId": "rust",
                         "version": 1, "text": text}}})
    pos = {"textDocument": {"uri": uri}, "position": {"line": l, "character": c}}
    while True:
        _, dr = request("textDocument/definition", pos)
        defs = (dr or {}).get("result")
        n = len(defs) if isinstance(defs, list) else (1 if defs else 0)
        if n or time.time() > deadline:
            break
        print("  definition pending (t=%.0fs)" % (time.time() - t0), flush=True)
        time.sleep(15)
    loc = ""
    if isinstance(defs, list) and defs:
        d = defs[0]
        loc = " -> %s:%d" % (d["uri"].split("/")[-1],
                             d["range"]["start"]["line"] + 1)
    elif defs:
        loc = " -> %s:%d" % (defs["uri"].split("/")[-1],
                             defs["range"]["start"]["line"] + 1)
    _, rr = request("textDocument/references", {**pos,
        "context": {"includeDeclaration": True}})
    refs = (rr or {}).get("result") or []
    print("%s:%d:%d  defs=%d%s  refs=%d" % (
        os.path.basename(f), l + 1, c + 1, n, loc, len(refs)))

_, _ = request("shutdown")
send({"jsonrpc": "2.0", "method": "exit"})
print("final rss=%dMB  total=%.1fs" % (rss(), time.time() - t0))
