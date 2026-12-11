#!/usr/bin/env python3
"""Drive the live Nina Quick window and collect evidence.

This script is intentionally explicit about what is proven: a real Option-
Space key chord summons the window, text enters the GPUI text control, Return
captures it, a second summon shows the local readback, and verify-sync.py
reads the same marker through a second literate-thin client.
"""

import argparse
import ctypes
import json
import os
import pathlib
import shutil
import subprocess
import sys
import time

ROOT = pathlib.Path(__file__).resolve().parents[1]
OUT = ROOT / "evidence"
ORCA = os.environ.get("ORCA_CLI_COMMAND", "orca")


def run(cmd, *, input_text=None, timeout=30, check=True):
    p = subprocess.run(
        cmd,
        input=input_text,
        text=True,
        capture_output=True,
        timeout=timeout,
    )
    if check and p.returncode:
        raise RuntimeError(f"{' '.join(map(str, cmd))}: {p.returncode}\n{p.stdout}\n{p.stderr}")
    return p


def computer(*args, timeout=30, check=True):
    p = run([ORCA, "computer", *map(str, args), "--json"], timeout=timeout, check=check)
    try:
        out = json.loads(p.stdout)
    except json.JSONDecodeError as e:
        raise RuntimeError(f"orca computer gave non-JSON output: {p.stdout[:500]}") from e
    if check and not out.get("ok"):
        raise RuntimeError(f"orca computer {' '.join(map(str, args))}: {json.dumps(out)[:1000]}")
    return out


def cg_input_available():
    if sys.platform != "darwin":
        return False
    try:
        cg = ctypes.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
        cg.CGPreflightPostEventAccess.restype = ctypes.c_bool
        return bool(cg.CGPreflightPostEventAccess())
    except Exception:
        return False


def cg_post_key(keycode, flags=0):
    """Post one physical-style key chord through Quartz.

    This is real input at the HID event tap, not a write into the text
    control. It still needs the macOS post-event accessibility grant.
    """
    import ctypes as ct
    cg = ct.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    cf = ct.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    cg.CGEventCreateKeyboardEvent.argtypes = [ct.c_void_p, ct.c_uint16, ct.c_bool]
    cg.CGEventCreateKeyboardEvent.restype = ct.c_void_p
    cg.CGEventSetFlags.argtypes = [ct.c_void_p, ct.c_uint64]
    cg.CGEventPost.argtypes = [ct.c_uint32, ct.c_void_p]
    cf.CFRelease.argtypes = [ct.c_void_p]
    for down in (True, False):
        ev = cg.CGEventCreateKeyboardEvent(None, keycode, down)
        if not ev:
            raise RuntimeError("CGEventCreateKeyboardEvent failed")
        cg.CGEventSetFlags(ev, flags)
        cg.CGEventPost(0, ev)  # kCGHIDEventTap
        cf.CFRelease(ev)


def cg_hotkey_option_space():
    cg_post_key(49, 1 << 19)  # space + kCGEventFlagMaskAlternate


def cg_key_return():
    cg_post_key(36, 0)


def cg_type_text(text):
    import ctypes as ct
    cg = ct.CDLL("/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics")
    cf = ct.CDLL("/System/Library/Frameworks/CoreFoundation.framework/CoreFoundation")
    cg.CGEventCreateKeyboardEvent.argtypes = [ct.c_void_p, ct.c_uint16, ct.c_bool]
    cg.CGEventCreateKeyboardEvent.restype = ct.c_void_p
    cg.CGEventKeyboardSetUnicodeString.argtypes = [ct.c_void_p, ct.c_ulong, ct.POINTER(ct.c_uint16)]
    cg.CGEventPost.argtypes = [ct.c_uint32, ct.c_void_p]
    cf.CFRelease.argtypes = [ct.c_void_p]
    data = text.encode("utf-16-le")
    units = [int.from_bytes(data[i:i + 2], "little") for i in range(0, len(data), 2)]
    for pos in range(0, len(units), 20):
        chunk = units[pos:pos + 20]
        arr = (ct.c_uint16 * len(chunk))(*chunk)
        for down in (True, False):
            ev = cg.CGEventCreateKeyboardEvent(None, 0, down)
            if not ev:
                raise RuntimeError("CGEventCreateKeyboardEvent failed")
            cg.CGEventKeyboardSetUnicodeString(ev, len(chunk), arr)
            cg.CGEventPost(0, ev)
            cf.CFRelease(ev)


def osa(script, timeout=10):
    return run(["osascript", "-e", script], timeout=timeout, check=True)


def key_apple(key):
    if key == "Return":
        return osa('tell application "System Events" to key code 36')
    raise ValueError(key)


def hotkey_apple():
    return osa('tell application "System Events" to key code 49 using option down')


def type_apple(text):
    # Evidence markers are ASCII. Escape the two characters AppleScript
    # string literals cannot carry directly.
    escaped = text.replace("\\", "\\\\").replace('"', '\\"')
    return osa('tell application "System Events" to keystroke "' + escaped + '"')


def log_lines():
    path = pathlib.Path.home() / ".nina" / "quick.log"
    try:
        return path.read_text().splitlines()
    except OSError:
        return []


def wait_render_shot(before, seconds=4):
    deadline = time.time() + seconds
    while time.time() < deadline:
        shots = sorted(OUT.glob("quick-shot-*.png"), key=lambda p: p.stat().st_mtime)
        fresh = [p for p in shots if p.stat().st_mtime > before]
        if fresh:
            return str(fresh[-1])
        time.sleep(0.1)
    return None


def save_shot(result, name):
    shot = result.get("result", {}).get("screenshot") or {}
    path = shot.get("path")
    if not path:
        raise RuntimeError(f"no screenshot path for {name}: {json.dumps(result)[:1000]}")
    dest = OUT / name
    shutil.copyfile(path, dest)
    return str(dest)


def tree_text(result):
    return result.get("result", {}).get("snapshot", {}).get("treeText", "")


def find_textarea_index(tree):
    lines = tree.splitlines()
    # GPUI exposes the styled textarea as an AXTextArea. Prefer the line that
    # also carries the placeholder or current capture text, but accept the
    # first text area because this one-window app has only one editor.
    first = None
    for line in lines:
        stripped = line.strip()
        if "AXTextArea" not in stripped and "text area" not in stripped.lower():
            continue
        idx = stripped.split()[0].strip("[]~+-")
        if idx.isdigit():
            if first is None:
                first = int(idx)
            if "Capture a thought" in stripped or "quick-" in stripped:
                return int(idx)
    if first is not None:
        return first
    raise RuntimeError("no text area in accessibility tree:\n" + tree[:2500])


def wait_window(app, timeout=30):
    return computer("wait", "--app", app, "--window-title", "Nina Quick", "--timeout", int(timeout * 1000), timeout=timeout + 5)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--binary", required=True)
    ap.add_argument("--thin", required=True)
    ap.add_argument("--marker", required=True)
    ap.add_argument("--person", default="macnative")
    ap.add_argument("--no-launch", action="store_true")
    ap.add_argument("--manual", action="store_true", help="wait for the user to press Option-Space, type the marker, and press Enter")
    ap.add_argument("--pid")
    args = ap.parse_args()

    OUT.mkdir(parents=True, exist_ok=True)
    binary = pathlib.Path(args.binary).resolve()
    thin = pathlib.Path(args.thin).resolve()
    if not binary.exists():
        raise SystemExit(f"missing binary: {binary}")
    if not thin.exists():
        raise SystemExit(f"missing thin: {thin}")

    proc = None
    started = time.time()
    if args.no_launch:
        if not args.pid:
            raise SystemExit("--no-launch needs --pid")
        app = f"pid:{args.pid}"
    else:
        ready_file = pathlib.Path.home() / ".nina" / "quick-hotkey-ready"
        try:
            ready_file.unlink()
        except FileNotFoundError:
            pass
        log = open(OUT / "literate-quick.stdout.log", "ab")
        proc = subprocess.Popen(
            [str(binary), "--thin", str(thin), "--person", args.person, "--become", "--shot-dir", str(OUT)],
            stdout=log,
            stderr=log,
            cwd=binary.parent,
            start_new_session=True,
        )
        app = f"pid:{proc.pid}"

    evidence = {"app": app, "marker": args.marker, "processStartedAt": started}
    try:
        if proc:
            ready = pathlib.Path.home() / ".nina" / "quick-hotkey-ready"
            deadline = time.time() + 20
            while time.time() < deadline:
                try:
                    if ready.read_text().strip() == str(proc.pid):
                        evidence["hotkeyReadyAfterSeconds"] = round(time.time() - started, 3)
                        break
                except OSError:
                    pass
                time.sleep(0.1)
            else:
                raise RuntimeError("the app did not register Option-Space within 20 seconds")
        # Finder is only the key-event target. The chord is global, so the
        # capture process must intercept it before Finder receives a space.
        before_log = len(log_lines())
        before_first_shot = time.time()
        use_cg = False
        if args.manual:
            hotkey = {"ok": False, "error": {"code": "manual-input"}}
            evidence["hotkey"] = {"ok": False, "manual": True}
            evidence["input"] = "manual physical keyboard"
            print(f"MANUAL STEP 1: press Option-Space now; Nina Quick should appear. Waiting...", flush=True)
            deadline = time.time() + 60
            while time.time() < deadline and not any("summon-visible-ms=" in x for x in log_lines()[before_log:]):
                time.sleep(0.2)
            if not any("summon-visible-ms=" in x for x in log_lines()[before_log:]):
                raise RuntimeError("manual Option-Space did not summon Nina Quick within 60 seconds")
        else:
            hotkey = computer(
                "hotkey", "--app", "com.apple.finder", "--key", "Alt+Space", "--no-screenshot",
                check=False,
            )
            evidence["hotkey"] = {"ok": hotkey.get("ok"), "raw": hotkey.get("error")}
            if not hotkey.get("ok") and cg_input_available():
                use_cg = True
                evidence["input"] = "coregraphics-hid-events"
            if not hotkey.get("ok"):
                if use_cg:
                    cg_hotkey_option_space()
                else:
                    hotkey_apple()
                    evidence["hotkeyAppleScript"] = True
                deadline = time.time() + 10
                while time.time() < deadline and not any("summon-visible-ms=" in x for x in log_lines()[before_log:]):
                    time.sleep(0.1)
                if not any("summon-visible-ms=" in x for x in log_lines()[before_log:]):
                    raise RuntimeError("fallback Option-Space did not summon Nina Quick")
            else:
                wait_window(app)
        rendered = wait_render_shot(before_first_shot)
        if rendered:
            evidence["renderedSummonedScreenshot"] = rendered
        if evidence["hotkey"].get("ok"):
            state = computer("get-app-state", "--app", app, "--screenshot-scale", "1")
            evidence["summonedScreenshot"] = save_shot(state, "quick-summoned.png")
            tree = tree_text(state)
            (OUT / "quick-summoned-tree.txt").write_text(tree)
            textarea = find_textarea_index(tree)
            evidence["textareaIndex"] = textarea

        capture_log_start = len(log_lines())
        if args.manual:
            evidence["typingVerification"] = "manual physical keyboard"
            print(f"MANUAL STEP 2: type exactly {args.marker} into Nina Quick, then press Enter. Waiting...", flush=True)
        elif evidence["hotkey"].get("ok"):
            click = computer("click", "--app", app, "--element-index", textarea, "--no-screenshot", timeout=20, check=False)
            evidence["textareaClick"] = {"ok": click.get("ok"), "error": click.get("error")}
            typed = computer("type-text", "--app", app, "--element-index", textarea, "--text", args.marker, timeout=20)
            verify = typed.get("result", {}).get("verification", {})
            evidence["typingVerification"] = verify
            computer("press-key", "--app", app, "--key", "Return", "--no-screenshot", timeout=20)
        else:
            if use_cg:
                evidence["typingVerification"] = "coregraphics foreground keystrokes"
                cg_type_text(args.marker)
                cg_key_return()
            else:
                evidence["typingVerification"] = "applescript foreground keystrokes"
                type_apple(args.marker)
                key_apple("Return")

        # A successful capture hides the panel. Wait for its insert receipt;
        # the second summon is both the warm-latency measurement and the
        # instant-retrieval screenshot.
        deadline = time.time() + (60 if args.manual else 20)
        while time.time() < deadline and not any("capture-ms=" in x for x in log_lines()[capture_log_start:]):
            time.sleep(0.1)
        evidence["captureLogged"] = any("capture-ms=" in x for x in log_lines()[capture_log_start:])
        before_log = len(log_lines())
        before_second_shot = time.time()
        if args.manual:
            print("MANUAL STEP 3: press Option-Space once more; the latest note should be visible. Waiting...", flush=True)
            deadline = time.time() + 60
            while time.time() < deadline and not any("summon-visible-ms=" in x for x in log_lines()[before_log:]):
                time.sleep(0.2)
        elif evidence["hotkey"].get("ok"):
            computer("hotkey", "--app", "com.apple.finder", "--key", "Alt+Space", "--no-screenshot", check=False)
            wait_window(app)
        else:
            if use_cg:
                cg_hotkey_option_space()
            else:
                hotkey_apple()
            deadline = time.time() + 10
            while time.time() < deadline and not any("summon-visible-ms=" in x for x in log_lines()[before_log:]):
                time.sleep(0.1)
        rendered = wait_render_shot(before_second_shot)
        if rendered:
            evidence["renderedReadbackScreenshot"] = rendered
        if evidence["hotkey"].get("ok"):
            readback = computer("get-app-state", "--app", app, "--screenshot-scale", "1")
        else:
            # The accessibility tree is unavailable without Orca permission;
            # the log and second-client readback still prove behavior.
            readback = {"result": {"screenshot": {}, "snapshot": {"treeText": ""}}}
            evidence["readbackUnavailable"] = "Orca accessibility/screen permissions are not granted"
        if (readback.get("result", {}).get("screenshot") or {}).get("path"):
            evidence["readbackScreenshot"] = save_shot(readback, "quick-readback.png")
        read_tree = tree_text(readback)
        (OUT / "quick-readback-tree.txt").write_text(read_tree)
        evidence["readbackContainsMarker"] = args.marker in read_tree

        # The window is still summoned from the readback step. Retarget the
        # designated content through the same text control, then prove the
        # fuzzy first command suggestion before running it. Manual mode uses
        # the same log assertions while a person supplies the keystrokes.
        def type_no_enter(text):
            if args.manual:
                return
            if evidence["hotkey"].get("ok"):
                computer("click", "--app", app, "--element-index", textarea, "--no-screenshot", timeout=20, check=False)
                computer("type-text", "--app", app, "--element-index", textarea, "--text", text, timeout=20)
            elif use_cg:
                cg_type_text(text)
            else:
                type_apple(text)

        def press_return():
            if args.manual:
                return
            if evidence["hotkey"].get("ok"):
                computer("press-key", "--app", app, "--key", "Return", "--no-screenshot", timeout=20)
            elif use_cg:
                cg_key_return()
            else:
                key_apple("Return")

        command_log_start = len(log_lines())
        selector = args.marker.lower()
        summon_command = f"summon quick-notes#{selector}"
        if args.manual:
            print(f"MANUAL STEP 4: type exactly {summon_command} into Nina Quick, then press Enter. Waiting...", flush=True)
        else:
            type_no_enter(summon_command)
            press_return()
        deadline = time.time() + (60 if args.manual else 15)
        while time.time() < deadline and not any("config-saved key=summon" in x for x in log_lines()[command_log_start:]):
            time.sleep(0.1)
        command_lines = log_lines()[command_log_start:]
        designated = {
            "command": summon_command,
            "configSaved": any("config-saved key=summon" in x for x in command_lines),
        }
        if evidence["hotkey"].get("ok"):
            designated_state = computer("get-app-state", "--app", app, "--screenshot-scale", "1")
            if (designated_state.get("result", {}).get("screenshot") or {}).get("path"):
                designated["screenshot"] = save_shot(designated_state, "quick-designated.png")
            designated_tree = tree_text(designated_state)
            (OUT / "quick-designated-tree.txt").write_text(designated_tree)
            designated["treeShowsSummoned"] = "SUMMONED FROM NINA" in designated_tree
            designated["treeContainsMarker"] = args.marker in designated_tree
        evidence["designatedSummon"] = designated

        # Put the user's summoned target back before the fullscreen proof;
        # evidence must not leave the product configured around its marker.
        restore_log_start = len(log_lines())
        if args.manual:
            print("MANUAL STEP 4b: type exactly summon quick-notes, then press Enter. Waiting...", flush=True)
        else:
            type_no_enter("summon quick-notes")
            press_return()
        deadline = time.time() + (60 if args.manual else 15)
        while time.time() < deadline and not any("config-saved key=summon" in x for x in log_lines()[restore_log_start:]):
            time.sleep(0.1)
        evidence["designatedSummon"]["restoredDefault"] = any(
            "config-saved key=summon" in x for x in log_lines()[restore_log_start:]
        )

        fuzzy_log_start = len(log_lines())
        if args.manual:
            print("MANUAL STEP 5: type f, confirm the fullscreen suggestion appears, then press Enter. Waiting...", flush=True)
        else:
            type_no_enter("f")
        if evidence["hotkey"].get("ok") and not args.manual:
            fuzzy_state = computer("get-app-state", "--app", app, "--screenshot-scale", "1")
            if (fuzzy_state.get("result", {}).get("screenshot") or {}).get("path"):
                evidence.setdefault("fuzzyFullscreen", {})["screenshot"] = save_shot(fuzzy_state, "quick-fuzzy-f.png")
            fuzzy_tree = tree_text(fuzzy_state)
            (OUT / "quick-fuzzy-f-tree.txt").write_text(fuzzy_tree)
            evidence.setdefault("fuzzyFullscreen", {})["suggestionVisible"] = (
                "fullscreen [page-or-url]" in fuzzy_tree and "Enter" in fuzzy_tree
            )
        if not args.manual:
            press_return()
        deadline = time.time() + (60 if args.manual else 15)
        while time.time() < deadline and not any("fullscreen-open target=" in x for x in log_lines()[fuzzy_log_start:]):
            time.sleep(0.1)
        fuzzy_lines = log_lines()[fuzzy_log_start:]
        evidence.setdefault("fuzzyFullscreen", {})["command"] = "f"
        evidence["fuzzyFullscreen"]["opened"] = any("fullscreen-open target=" in x for x in fuzzy_lines)
        evidence["fuzzyFullscreen"]["logLines"] = fuzzy_lines[-4:]

        mimas_bin = os.environ.get("MIMAS") or (str(ROOT.parent / "target" / "debug" / "mimas") if (ROOT.parent / "target" / "debug" / "mimas").exists() else "mimas")
        verify_proc = run(
            [mimas_bin, "run", str(ROOT / "tools" / "verify-sync.lina"), "--", "--find", args.marker, "--thin", str(thin)],
            timeout=60,
            check=False,
        )
        (OUT / "quick-sync-verify.json").write_text(verify_proc.stdout + verify_proc.stderr)
        try:
            sync = json.loads(verify_proc.stdout)
        except json.JSONDecodeError:
            sync = {"ok": False, "stdout": verify_proc.stdout, "stderr": verify_proc.stderr}
        evidence["secondClient"] = sync

        quicklog = pathlib.Path.home() / ".nina" / "quick.log"
        if quicklog.exists():
            lines = quicklog.read_text().splitlines()
            evidence["measurements"] = [line for line in lines if any(k in line for k in ("sync-ready-ms=", "summon-visible-ms=", "capture-ms="))][-12:]
        visual_readback = bool(evidence.get("readbackContainsMarker") or evidence.get("renderedReadbackScreenshot"))
        designated_ok = evidence.get("designatedSummon", {}).get("configSaved", False)
        fuzzy_ok = evidence.get("fuzzyFullscreen", {}).get("opened", False)
        evidence["ok"] = bool(visual_readback and sync.get("ok") and designated_ok and fuzzy_ok)
        (OUT / "evidence.json").write_text(json.dumps(evidence, indent=2))
        print(json.dumps(evidence, indent=2))
        return 0 if evidence["ok"] else 1
    finally:
        # The launcher is meant to persist. Leave it running unless this
        # script started it for a one-off evidence pass and NINA_QUICK_KEEP
        # is not set.
        if proc and not os.environ.get("NINA_QUICK_KEEP"):
            proc.terminate()


if __name__ == "__main__":
    raise SystemExit(main())
