#!/usr/bin/env python3
"""Swap the running foreman loop for this directory's foreman_loop.py.

  python3 tools/foreman-loop/switchover.py [--dry-run]

Steps:
1. Find the running loop (`pgrep -f foreman-loop.py`) and read its exact
   environment through sysctl KERN_PROCARGS2. The new loop runs with
   the same environment, so Orca sees the same caller. Orca keeps its
   `--retry-request` receipts per caller, so this matters for replay.
2. Copy the old script to foreman-loop.v1.py the first time, then
   install the new one: write a temp file, then rename it over
   foreman-loop.py.
3. Stop the old loop with SIGTERM and wait for it to exit.
4. Start the new loop detached (new session, output appended to
   loop.log) and wait for its `start` record in intents.jsonl.

No speech is lost in the gap. On its first start the new loop reads
the old loop's journal.jsonl and mails each `change` that no `mailed`
followed. It also compares every card on the page with the hashes in
state.json, so it hears an edit made while no loop ran.

Rollback: stop the new loop and run foreman-loop.v1.py with the same
environment. The old loop ignores intents.jsonl.
"""
import ctypes
import json
import os
import shutil
import signal
import subprocess
import sys
import time

HOME = os.path.expanduser(os.environ.get("FOREMAN_HOME", "~/.nina/foreman"))
LIVE = os.path.join(HOME, "foreman-loop.py")
V1 = os.path.join(HOME, "foreman-loop.v1.py")
SRC = os.path.join(os.path.dirname(os.path.abspath(__file__)), "foreman_loop.py")


def proc_env(pid):
    """argv and environ of `pid`, read from sysctl KERN_PROCARGS2."""
    libc = ctypes.CDLL("libc.dylib", use_errno=True)
    CTL_KERN, KERN_ARGMAX, KERN_PROCARGS2 = 1, 8, 49
    argmax = ctypes.c_int()
    size = ctypes.c_size_t(ctypes.sizeof(argmax))
    mib = (ctypes.c_int * 2)(CTL_KERN, KERN_ARGMAX)
    if libc.sysctl(mib, 2, ctypes.byref(argmax), ctypes.byref(size), None, 0) != 0:
        raise OSError(ctypes.get_errno(), "sysctl KERN_ARGMAX")
    buf = ctypes.create_string_buffer(argmax.value)
    size = ctypes.c_size_t(argmax.value)
    mib = (ctypes.c_int * 3)(CTL_KERN, KERN_PROCARGS2, pid)
    if libc.sysctl(mib, 3, buf, ctypes.byref(size), None, 0) != 0:
        raise OSError(ctypes.get_errno(), f"sysctl KERN_PROCARGS2 {pid}")
    raw = buf.raw[: size.value]
    argc = int.from_bytes(raw[:4], sys.byteorder)
    rest = raw[4:]
    # exec path, then NUL padding, then argv[argc], then environ
    end = rest.index(b"\0")
    rest = rest[end:].lstrip(b"\0")
    fields = rest.split(b"\0")
    argv = [f.decode() for f in fields[:argc]]
    env = {}
    for f in fields[argc:]:
        if not f:
            break
        k, _, v = f.decode(errors="replace").partition("=")
        env[k] = v
    return argv, env


def running():
    out = subprocess.run(["pgrep", "-f", "foreman-loop.py"], capture_output=True, text=True).stdout
    return [int(p) for p in out.split() if int(p) != os.getpid()]


def starts():
    try:
        with open(os.path.join(HOME, "intents.jsonl")) as f:
            return sum(1 for l in f if '"k": "start"' in l)
    except OSError:
        return 0


def main():
    dry = "--dry-run" in sys.argv
    pids = running()
    if len(pids) != 1:
        sys.exit(f"want exactly one running foreman loop, found {pids}")
    pid = pids[0]
    argv, env = proc_env(pid)
    print(f"old loop pid {pid}: {' '.join(argv)}")
    print("orca identity:", {k: env[k] for k in ("ORCA_AGENT_SESSION_ID", "ORCA_TERMINAL_HANDLE") if k in env})
    if dry:
        return
    if not os.path.exists(V1):
        shutil.copy2(LIVE, V1)
        print(f"kept the old script as {V1}")
    tmp = LIVE + ".new"
    shutil.copy2(SRC, tmp)
    os.chmod(tmp, 0o755)
    os.replace(tmp, LIVE)
    before = starts()
    os.kill(pid, signal.SIGTERM)
    for _ in range(100):
        try:
            os.kill(pid, 0)
        except ProcessLookupError:
            break
        time.sleep(0.05)
    else:
        sys.exit(f"old loop {pid} did not exit on SIGTERM; the new script is installed but not started")
    print(f"stopped {pid}")
    log = open(os.path.join(HOME, "loop.log"), "a")
    p = subprocess.Popen([argv[0] if os.path.exists(argv[0]) else sys.executable, LIVE],
                         env=env, cwd=env.get("PWD", HOME), stdin=subprocess.DEVNULL,
                         stdout=log, stderr=log, start_new_session=True)
    for _ in range(200):
        if starts() > before:
            break
        if p.poll() is not None:
            sys.exit(f"new loop exited with {p.returncode}; see {HOME}/loop.log")
        time.sleep(0.05)
    else:
        sys.exit("new loop wrote no start record in 10 s; see loop.log")
    print(f"new loop pid {p.pid} started; intents.jsonl has its start record")


if __name__ == "__main__":
    main()
