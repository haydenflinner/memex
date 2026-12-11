#!/usr/bin/env python3
"""Security audit 2026-12-04: probe a LOCAL keeper's --http listener.

Run it only against a keeper you started yourself, for example:

    KEEPER_ADMIN_TOKEN=... literate-keeper --dir /tmp/k --no-relay \
        --http 127.0.0.1:18471
    python3 -I host/keeper/probe/http_probe.py 127.0.0.1:18471

Each probe prints PASS (the defence held), FAIL (the attack worked) or
INFO. Exit status is the number of FAILs. Never point this at
nina.family or any host you do not run.
"""
import json
import socket
import sys
import time

HOST, PORT = sys.argv[1].split(":") if len(sys.argv) > 1 else ("127.0.0.1", "18471")
PORT = int(PORT)
if HOST not in ("127.0.0.1", "localhost", "::1"):
    sys.exit("refusing: this probe only talks to a loopback keeper")

fails = 0


def report(ok, name, detail=""):
    global fails
    if ok is None:
        tag = "INFO"
    elif ok:
        tag = "PASS"
    else:
        tag = "FAIL"
        fails += 1
    print(f"{tag:4}  {name}  {detail}")


def raw(req: bytes, timeout=15.0, read=True):
    s = socket.create_connection((HOST, PORT), timeout=timeout)
    s.sendall(req)
    if not read:
        return s
    buf = b""
    try:
        while True:
            b = s.recv(65536)
            if not b:
                break
            buf += b
    except socket.timeout:
        pass
    s.close()
    return buf


def status(resp: bytes) -> int:
    try:
        return int(resp.split(b" ", 2)[1])
    except Exception:
        return -1


def http(method, path, body=b"", headers=None):
    h = {"Host": f"{HOST}:{PORT}", "Content-Length": str(len(body)), "Connection": "close"}
    h.update(headers or {})
    head = f"{method} {path} HTTP/1.1\r\n" + "".join(f"{k}: {v}\r\n" for k, v in h.items()) + "\r\n"
    return raw(head.encode() + body)


# 1. Unknown and admin paths look the same without the token.
unknown = http("POST", "/__nothing", b"{}")
seize_none = http("POST", "/__admin/seize", b'{"name":"x"}')
seize_bad = http("POST", "/__admin/seize", b'{"name":"x"}', {"x-admin-token": "guess"})
mint_bad = http("POST", "/__admin/mint", b'{"person":"x","amount":1}', {"x-admin-token": "guess"})
report(status(seize_none) == status(unknown) == status(seize_bad) == status(mint_bad) == 404,
       "admin routes 404 without the right token",
       f"unknown={status(unknown)} none={status(seize_none)} bad={status(seize_bad)} mint={status(mint_bad)}")

# 2. A huge Content-Length is refused before any body byte is read.
t = time.time()
r = raw(b"POST /__feedback HTTP/1.1\r\nHost: x\r\nContent-Length: 100000000\r\n\r\n", timeout=5)
report(status(r) in (400, 413) and time.time() - t < 3, "100 MB Content-Length refused at once",
       f"status={status(r)} {time.time() - t:.2f}s")

# 3. Slow loris: half a header block. The listener's READ_TIMEOUT is 10 s.
t = time.time()
s = raw(b"POST /__feedback HTTP/1.1\r\nHost: x\r\n", read=False, timeout=30)
try:
    s.settimeout(30)
    s.recv(1)
except Exception:
    pass
held = time.time() - t
s.close()
report(held <= 12, "a half-sent request is dropped within the read timeout", f"held {held:.1f}s")

# 4. Many parked connections: is there a connection ceiling? (INFO: the
# listener sits behind Caddy in production, which bounds this.)
socks = []
for _ in range(400):
    try:
        socks.append(raw(b"GET /__keytrans/head HTTP/1.1\r\n", read=False, timeout=5))
    except OSError:
        break
r = http("GET", "/__keytrans/head")
report(None, "400 parked connections, then a real request", f"parked={len(socks)} real-status={status(r)}")
for s in socks:
    s.close()

# 5. Feedback rate limit: 10 a window per client.
codes = [status(http("POST", "/__feedback", b'{"probe":1}')) for _ in range(12)]
report(codes[:10].count(200) == 10 and codes[10] != 200, "feedback rate limit holds at 10", str(codes))

# 6. Non-JSON feedback is refused.
report(status(http("POST", "/__feedback", b"not json", {"X-Forwarded-For": "203.0.113.77"})) == 400,
       "non-JSON feedback refused")

# 7. Push subscribe with no capability is refused.
sub = {"page": "p", "subscription": {"endpoint": "http://127.0.0.1:2019/stop",
       "keys": {"p256dh": "AA", "auth": "AA"}}, "capability": ""}
r = http("POST", "/__push/subscribe", json.dumps(sub).encode())
body = r.split(b"\r\n\r\n", 1)[-1]
report(b'"ok":false' in body or status(r) >= 400, "push subscribe without a capability refused", body[:120].decode(errors="replace"))

# 8. MLS key packages: anyone may take one for any person (no requester
# auth). Here the person has none, so this shows the route answers a
# stranger at all. INFO, because Caddy does not route /__mls today.
r = http("POST", "/__mls/keypackage/fetch", json.dumps({"person": "a" * 64}).encode())
report(None, "MLS key package fetch answers an unauthenticated caller", r.split(b"\r\n\r\n", 1)[-1][:100].decode(errors="replace"))

# 9. MLS handshake append with a self-declared person.
hs = {"person": "b" * 64, "group": "AAAAAAAAAAAAAAAAAAAAAA==", "epoch": 0, "body": "AAAAAAAAAAAAAAAAAAAAAA=="}
r = http("POST", "/__mls/handshake", json.dumps(hs).encode())
report(None, "MLS handshake append takes a self-declared person", r.split(b"\r\n\r\n", 1)[-1][:120].decode(errors="replace"))

# 10. Odd paths: traversal and a long multibyte path do not crash the task.
for p in ["/p/../../etc/passwd", "/p/" + "é" * 3000, "/.well-known/site.standard.publication/p/%00"]:
    r = http("GET", p.encode("utf-8").decode("latin-1"))
    report(status(r) in (200, 400, 404, 414, 431), f"odd path answered sanely", f"{p[:30]!r} -> {status(r)}")
r = http("GET", "/__keytrans/head")
report(status(r) == 200, "listener still alive after the probes", f"status={status(r)}")

sys.exit(fails)
