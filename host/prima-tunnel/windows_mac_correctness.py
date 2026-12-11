import argparse
import concurrent.futures
import hashlib
import json
import math
import os
from pathlib import Path
import subprocess
import tempfile
import time

from compare_logits import compare, read_logits


parser = argparse.ArgumentParser(description="Check first-token logits on the recorded Mac/Windows Qwen2.5-7B test rig. The head binary must support PRIMA_LOGITS_PATH.")
parser.add_argument("--head-delay", type=float, default=0, help="Start the worker this many seconds before the head. Four seconds reproduces the old warm-up bug.")
parser.add_argument("--repeat", type=int, default=1)
parser.add_argument("--cuda-control", action="store_true", help="Run both ranks on Windows instead of using the Mac worker.")
parser.add_argument("--multi-window", action="store_true", help="Use 14,6 layer windows to test multiple turns through the ring. Offload all owned layers.")
parser.add_argument("--known-hosts", type=Path, default=Path("/tmp/devin-windows-verified-known-host"))
parser.add_argument("--reference", type=Path, default=Path(__file__).with_name("evidence") / "prima-logits-cuda_solo.bin.gz")
parser.add_argument("--max-kl", type=float, default=0.01, help="Diagnostic KL limit in nats for this fixed prompt, not a general quality threshold.")
args = parser.parse_args()
if args.repeat < 1 or not math.isfinite(args.head_delay) or args.head_delay < 0:
    parser.error("--repeat must be positive. --head-delay must be finite and nonnegative.")
if not math.isfinite(args.max_kl) or args.max_kl < 0:
    parser.error("--max-kl must be finite and nonnegative.")
if not args.known_hosts.is_file():
    parser.error("--known-hosts must name the previously verified Windows host-key file.")

options = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=10", "-o", "StrictHostKeyChecking=yes", "-o", "HostKeyAlgorithms=ecdsa-sha2-nistp256", "-o", "UserKnownHostsFile=" + str(args.known_hosts)]
ssh = ["ssh"] + options
host = "haydu@100.94.92.123"
ctemp = "/mnt/c/Users/haydu/AppData/Local/Temp/"
remote = "/opt/prima.cpp/build-linux-cuda/bin/llama-cli -m /opt/prima-models/Qwen2.5-7B-Instruct-Q4_K_M.gguf -c 2048 --data-port 19000 --signal-port 20000 --world 2 "
windows = "14,6" if args.multi_window else "14,14"
gpu_layers = "99" if args.multi_window else "14"
worker = ["/Users/wow/code/prima.cpp/build-cmake/bin/llama-cli", "-m", "/Users/wow/code/prima-models/Qwen2.5-7B-Instruct-Q4_K_M.gguf", "-c", "2048", "--data-port", "19000", "--signal-port", "20000", "--world", "2", "--rank", "1", "--master", "127.0.0.1", "--next", "127.0.0.1", "-ngl", gpu_layers]
clear_trace = "env -u PRIMA_TRACE_PATH -u PRIMA_PREFILL_TRACE_PATH -u PRIMA_LOGITS_PATH "
_, reference = read_logits(args.reference)
output = Path(tempfile.mkdtemp(prefix="prima-ring-check-"))
print(json.dumps({"output_directory": str(output), "reference": str(args.reference), "max_kl_nats": args.max_kl}), flush=True)

for index in range(args.repeat):
    name = f"{output.name}-{index}.bin"
    head = f"wsl -d Vannevar-Prima -u root -- {clear_trace}PRIMA_LOGITS_PATH={ctemp}{name} timeout 150 {remote} --rank 0 -lw {windows} -ngl {gpu_layers} -n 1 --temp 0 --seed 42 --ignore-eos --keep-out-in-cuda -f {ctemp}vannevar-prima-bench-prompt.txt "
    head += "--master 127.0.0.1 --next 127.0.0.1" if args.cuda_control else "--master 172.31.115.58 --next 100.127.159.22"
    commands = [ssh + [host, head], worker]
    worker_env = dict(os.environ)
    for key in ("PRIMA_TRACE_PATH", "PRIMA_PREFILL_TRACE_PATH", "PRIMA_LOGITS_PATH"):
        worker_env.pop(key, None)
    if args.cuda_control:
        commands[1] = ssh + [host, f"wsl -d Vannevar-Prima -u root -- {clear_trace}timeout 150 {remote} --rank 1 --master 127.0.0.1 --next 127.0.0.1 -ngl {gpu_layers}"]
    tunnel = None
    processes = []
    try:
        if not args.cuda_control:
            tunnel = subprocess.Popen(ssh + ["-o", "ExitOnForwardFailure=yes", "-N", "-L", "127.0.0.1:19000:172.31.115.58:19000", "-L", "127.0.0.1:20000:172.31.115.58:20000", host])
            time.sleep(1)
            if tunnel.poll() is not None:
                raise RuntimeError("SSH forwarding failed.")
        processes.append(subprocess.Popen(commands[1], env=worker_env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True))
        time.sleep(args.head_delay)
        processes.insert(0, subprocess.Popen(commands[0], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True))
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            futures = [pool.submit(process.communicate, timeout=160) for process in processes]
            for rank, future in enumerate(futures):
                text, _ = future.result()
                (output / f"{index}-rank{rank}.log").write_text(text)
                if processes[rank].returncode:
                    for process in processes:
                        if process.poll() is None:
                            process.terminate()
                    raise RuntimeError(f"Rank {rank} exited with code {processes[rank].returncode}.")
    finally:
        for process in processes:
            if process.poll() is None:
                process.terminate()
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.kill()
                    process.wait()
        if tunnel is not None:
            tunnel.terminate()
            tunnel.wait(timeout=10)
    target = output / name
    subprocess.run(["scp"] + options + [host + ":C:/Users/haydu/AppData/Local/Temp/" + name, str(target)], check=True, timeout=30)
    raw, candidate = read_logits(target)
    metrics = compare(reference, candidate)
    passed = metrics["kl_reference_to_candidate_nats"] <= args.max_kl
    print(json.dumps({"run": index, "head_delay_seconds": args.head_delay, "cuda_control": args.cuda_control, "layer_windows": [int(value) for value in windows.split(",")], "sha256": hashlib.sha256(raw).hexdigest(), **metrics, "within_kl_limit": passed}, allow_nan=False), flush=True)
    if not passed:
        raise SystemExit(1)
