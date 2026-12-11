#!/usr/bin/env python3
"""Supervise the Mac-side switchboard factory tunnel and poller.

launchd owns restarting this process; this process owns the ssh local
forward and the worker poller as one supervised unit. If either half
dies, both are restarted together so a wake never rides a stale tunnel.
"""
import os, pathlib, signal, subprocess, sys, time

home = pathlib.Path.home()
root = pathlib.Path(os.environ.get("SWFACTORY_SERVICE_ROOT", home / "lib/nina-switchboard-factory"))
inbox = pathlib.Path(os.environ.get("SWITCHBOARD_INBOX", home / "Library/Application Support/nina-switchboard-factory/inbox"))
token = pathlib.Path(os.environ.get("SWITCHBOARD_WORKER_TOKEN_FILE", home / ".config/nina-switchboard/worker-token"))
worktree = os.environ.get("SWFACTORY_WORKTREE", str(home / "orca/workspaces/movsoft/swfactory"))
agent = os.environ.get("SWFACTORY_AGENT", "devin")
dispatcher = os.environ.get("SWFACTORY_DISPATCHER", str(root / "swfactory-direct-dispatch.sh"))
host = os.environ.get("SWITCHBOARD_SSH_HOST", "nina-vps")
port = int(os.environ.get("SWITCHBOARD_EDGE_PORT", "4470"))
python = sys.executable

env = os.environ.copy()
env["PATH"] = str(home / "Applications/Orca-branch.app/Contents/Resources/bin") + ":/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:" + env.get("PATH", "")
env["SWITCHBOARD_WORKER_TOKEN_FILE"] = str(token)
env["SWITCHBOARD_INBOX"] = str(inbox)
env["SWFACTORY_WORKTREE"] = worktree
env["SWFACTORY_AGENT"] = agent

for path, what in [(root / "switchboard-worker.lina", "poller"), (pathlib.Path(dispatcher), "dispatcher"), (token, "worker token")]:
    if not path.exists():
        print(f"switchboard-factory: missing {what}: {path}", file=sys.stderr, flush=True)
        sys.exit(2)
inbox.mkdir(parents=True, exist_ok=True)

ssh_cmd = [
    "ssh", "-N", "-T", "-o", "BatchMode=yes", "-o", "ExitOnForwardFailure=yes",
    "-o", "ConnectTimeout=10", "-o", "ServerAliveInterval=15", "-o", "ServerAliveCountMax=2",
    "-L", f"127.0.0.1:{port}:127.0.0.1:4470", host,
]
poll_cmd = [
    os.environ.get("MIMAS_BIN", "mimas"), "run", str(root / "switchboard-worker.lina"), "--",
    "--edge", f"http://127.0.0.1:{port}", "--token-file", str(token),
    "--inbox", str(inbox), "--dispatcher", dispatcher,
]
print(f"switchboard-factory: starting tunnel {host}:4470 and poller; inbox={inbox}; worktree={worktree}; dispatcher={dispatcher}", flush=True)
children = []
stopping = False

def stop(signum=None, frame=None):
    global stopping
    stopping = True
    for p in children:
        if p.poll() is None:
            p.terminate()

signal.signal(signal.SIGTERM, stop)
signal.signal(signal.SIGINT, stop)
ssh = subprocess.Popen(ssh_cmd, env=env)
poller = subprocess.Popen(poll_cmd, env=env)
children.extend([ssh, poller])
try:
    while not stopping:
        rc_ssh, rc_poll = ssh.poll(), poller.poll()
        if rc_ssh is not None or rc_poll is not None:
            print(f"switchboard-factory: child exited (ssh={rc_ssh}, poller={rc_poll}); restarting both", file=sys.stderr, flush=True)
            stop()
            sys.exit(1)
        time.sleep(2)
finally:
    for p in children:
        if p.poll() is None:
            try: p.wait(timeout=8)
            except subprocess.TimeoutExpired:
                p.kill()
    print("switchboard-factory: stopped", flush=True)
