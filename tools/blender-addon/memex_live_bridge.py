"""Standalone Blender 5.0+ companion add-on for one-way Memex live GLB reload.

GPLv3 boundary: this add-on runs strictly inside Blender's Python process and
never links Blender or ``bpy`` into Memex. It communicates with the pure-Lina
loopback receiver (``tools/memex-blender/bridge.lina``) over loopback HTTP on
``127.0.0.1`` / ``localhost`` / ``::1`` authenticated by an owner-only
(``0600``) bearer token file, posting raw binary ``model/gltf-binary`` ``.glb``
payloads directly with ``X-Memex-Blender-*`` metadata headers.

Headless CLI usage (for deterministic testing and video recording):

    /Applications/Blender.app/Contents/MacOS/Blender \\
        --background scene.blend \\
        --python tools/blender-addon/memex_live_bridge.py -- \\
        --push-once \\
        --url http://127.0.0.1:4799 \\
        --token-file ~/.memex/blender-bridge.token \\
        --card-id hero-kart \\
        --object HeroKart
"""

from __future__ import annotations

import argparse
import hashlib
import ipaddress
import json
import os
import stat
import struct
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

bl_info = {
    "name": "Memex Live Reload Bridge",
    "author": "Vannevar / Memex",
    "version": (1, 0, 0),
    "blender": (5, 0, 0),
    "location": "View3D > Sidebar > Memex",
    "description": "One-way GLB live push and review-note reader for local Memex receiver",
    "category": "Import-Export",
}

PROTO_VERSION = "memex.blender.v1"
GLB_MAGIC = 0x46546C67  # b"glTF" little-endian
GLB_VERSION = 2
GLB_HEADER_BYTES = 12
DEBOUNCE_SEC = 0.25
DEFAULT_URL = "http://127.0.0.1:4799"
DEFAULT_TOKEN_FILE = "~/.memex/blender-bridge.token"
DEFAULT_CARD_ID = "hero-kart"
MAX_GLB_BYTES = 64 * 1024 * 1024

try:
    import bpy  # type: ignore
    from bpy.app.handlers import persistent  # type: ignore

    HAS_BPY = True
except ImportError:
    bpy = None  # type: ignore

    def persistent(fn):  # type: ignore
        return fn

    HAS_BPY = False


class _NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    """Refuse HTTP redirects so the loopback bearer token can never leak."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):  # type: ignore
        raise urllib.error.HTTPError(
            req.full_url,
            code,
            f"refusing redirect from loopback receiver to {newurl}",
            headers,
            fp,
        )


_OPENER = urllib.request.build_opener(_NoRedirectHandler)
_DEBOUNCE_TIMER: threading.Timer | None = None
_LAST_GENERATION: int = 0
_LAST_STATUS: str = "idle"
_REVIEW_NOTES: list[dict[str, Any]] = []


def is_loopback_url(raw_url: str) -> bool:
    """Allow strictly http:// loopback URLs with no userinfo or wildcards."""
    u = (raw_url or "").strip()
    if not u or any(ord(ch) <= 32 or ord(ch) == 127 for ch in u):
        return False
    if "\\" in u:
        return False
    parsed = urllib.parse.urlsplit(u)
    if parsed.scheme != "http":
        return False
    if parsed.username is not None or parsed.password is not None:
        return False
    host = parsed.hostname
    if not host:
        return False
    host_l = host.lower()
    if host_l == "localhost":
        is_ok = True
    else:
        try:
            addr = ipaddress.ip_address(host_l)
            is_ok = addr == ipaddress.ip_address("127.0.0.1") or addr == ipaddress.ip_address("::1")
        except ValueError:
            is_ok = False
    if not is_ok:
        return False
    try:
        port = parsed.port
    except ValueError:
        return False
    if port is not None and not (1 <= port <= 65535):
        return False
    return True


def validate_glb_bytes(data: bytes, max_bytes: int = MAX_GLB_BYTES) -> dict[str, int]:
    """Verify glTF 2.0 binary magic, version, total byte length, and chunk bounds."""
    n = len(data)
    if n < GLB_HEADER_BYTES:
        raise ValueError(f"glb too short: {n} bytes (minimum {GLB_HEADER_BYTES})")
    if n > max_bytes:
        raise ValueError(f"glb exceeds cap: {n} > {max_bytes} bytes")
    magic, version, total_len = struct.unpack_from("<III", data, 0)
    if magic != GLB_MAGIC:
        raise ValueError(f"invalid glb magic: 0x{magic:08X}")
    if version != GLB_VERSION:
        raise ValueError(f"unsupported glb version: {version}")
    if total_len != n:
        raise ValueError(f"glb length mismatch: header={total_len}, actual={n}")
    off = GLB_HEADER_BYTES
    chunk_count = 0
    while off < n:
        if off + 8 > n:
            raise ValueError(f"truncated glb chunk header at offset {off}")
        clen, ctype = struct.unpack_from("<II", data, off)
        if off + 8 + clen > n:
            raise ValueError(f"glb chunk out of bounds at offset {off}")
        if chunk_count == 0 and ctype != 0x4E4F534A:
            raise ValueError(f"first glb chunk must be JSON, got 0x{ctype:08X}")
        off += 8 + clen
        chunk_count += 1
    return {"magic": magic, "version": version, "total_len": total_len, "chunk_count": chunk_count}


def read_bearer_token(token_file: str) -> str:
    """Read owner-only bearer token from disk."""
    path = Path(os.path.expanduser(token_file))
    if not path.is_file():
        raise FileNotFoundError(f"bridge token file not found: {path}")
    if os.name == "posix":
        mode = stat.S_IMODE(path.stat().st_mode)
        if mode & 0o077:
            raise PermissionError(
                f"bridge token file {path} is too permissive (mode {oct(mode)}); run chmod 600"
            )
    token = path.read_text(encoding="utf-8").strip()
    if len(token) < 16:
        raise ValueError(f"bridge token in {path} is unexpectedly short")
    return token


def _http_json(
    base_url: str,
    route: str,
    method: str = "GET",
    token: str | None = None,
    payload: dict[str, Any] | None = None,
    timeout: float = 10.0,
) -> tuple[int, dict[str, Any]]:
    url = base_url.rstrip("/") + route
    if not is_loopback_url(url):
        raise ValueError(f"refusing non-loopback Memex URL: {url}")
    headers: dict[str, str] = {"Accept": "application/json"}
    if token:
        headers["Authorization"] = f"Bearer {token}"
    body_bytes: bytes | None = None
    if payload is not None:
        body_bytes = json.dumps(payload, separators=(",", ":")).encode("utf-8")
        headers["Content-Type"] = "application/json"
    req = urllib.request.Request(url, data=body_bytes, headers=headers, method=method)
    try:
        with _OPENER.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8")
            return resp.status, json.loads(raw) if raw else {}
    except urllib.error.HTTPError as err:
        raw = err.read().decode("utf-8", errors="replace")
        try:
            data = json.loads(raw)
        except json.JSONDecodeError:
            data = {"ok": False, "error": raw or str(err)}
        return err.code, data


def fetch_latest_generation(base_url: str, token: str) -> int:
    status, data = _http_json(base_url, "/v1/blender/latest", method="GET", token=token)
    if status == 200 and isinstance(data.get("generation"), int):
        return int(data["generation"])
    return 0


def fetch_review_notes(base_url: str, token: str) -> list[dict[str, Any]]:
    status, data = _http_json(base_url, "/v1/blender/notes", method="GET", token=token)
    if status != 200:
        raise RuntimeError(f"failed to fetch notes (HTTP {status}): {data}")
    notes = data.get("notes")
    return notes if isinstance(notes, list) else []


def export_glb_bytes(
    object_name: str | None = None,
    use_selection: bool = True,
    save_copy: str | None = None,
) -> tuple[str, bytes]:
    """Export the active selection (or named object) as glTF 2.0 binary `.glb`."""
    if not HAS_BPY:
        raise RuntimeError("export_glb_bytes must run inside Blender (bpy unavailable)")
    chosen_name = object_name or ""
    if object_name:
        obj = bpy.data.objects.get(object_name)
        if obj is None:
            raise ValueError(f"Blender object not found: {object_name}")
        bpy.ops.object.select_all(action="DESELECT")
        obj.select_set(True)
        for child in getattr(obj, "children_recursive", ()):
            child.select_set(True)
        bpy.context.view_layer.objects.active = obj
        use_selection = True
        chosen_name = obj.name
    elif use_selection and bpy.context.selected_objects:
        chosen_name = (
            bpy.context.active_object.name
            if bpy.context.active_object is not None
            else bpy.context.selected_objects[0].name
        )
    elif bpy.data.objects:
        chosen_name = bpy.context.objects[0].name if hasattr(bpy.context, "objects") else bpy.data.objects[0].name
        use_selection = False
    else:
        raise ValueError("scene contains no objects to export")

    with tempfile.TemporaryDirectory(prefix="memex-blender-") as tmp:
        out_path = os.path.join(tmp, "model.glb")
        bpy.ops.export_scene.gltf(
            filepath=out_path,
            export_format="GLB",
            use_selection=use_selection,
            export_apply=True,
        )
        data = Path(out_path).read_bytes()
    validate_glb_bytes(data)
    if save_copy:
        Path(os.path.expanduser(save_copy)).write_bytes(data)
    return chosen_name, data


def _sanitize_header_value(name: str, value: str) -> str:
    clean = value.strip()
    if any(ch in clean for ch in ("\r", "\n")):
        raise ValueError(f"invalid control character in header {name}")
    return clean


def build_push_request(
    base_url: str,
    token: str,
    card_id: str,
    object_name: str,
    glb_bytes: bytes,
    generation: int,
    digest: str,
    ts_ms: int,
) -> urllib.request.Request:
    """Build a direct raw binary `model/gltf-binary` HTTP push request."""
    url = base_url.rstrip("/") + "/v1/blender/push"
    if not is_loopback_url(url):
        raise ValueError(f"refusing non-loopback Memex URL: {url}")
    headers = {
        "Accept": "application/json",
        "Authorization": f"Bearer {_sanitize_header_value('Authorization', token)}",
        "Content-Type": "model/gltf-binary",
        "Content-Length": str(len(glb_bytes)),
        "X-Memex-Blender-Protocol": PROTO_VERSION,
        "X-Memex-Blender-Card-Id": _sanitize_header_value("X-Memex-Blender-Card-Id", card_id),
        "X-Memex-Blender-Object": _sanitize_header_value("X-Memex-Blender-Object", object_name),
        "X-Memex-Blender-Generation": str(int(generation)),
        "X-Memex-Blender-Byte-Len": str(len(glb_bytes)),
        "X-Memex-Blender-Sha256": _sanitize_header_value("X-Memex-Blender-Sha256", digest.lower()),
        "X-Memex-Blender-Ts-Ms": str(int(ts_ms)),
    }
    return urllib.request.Request(url, data=glb_bytes, headers=headers, method="POST")


def _http_binary_push(
    req: urllib.request.Request,
    timeout: float = 10.0,
) -> tuple[int, dict[str, Any]]:
    try:
        with _OPENER.open(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8")
            return resp.status, json.loads(raw) if raw else {}
    except urllib.error.HTTPError as err:
        raw = err.read().decode("utf-8", errors="replace")
        try:
            data = json.loads(raw)
        except json.JSONDecodeError:
            data = {"ok": False, "error": raw or str(err)}
        return err.code, data


def push_glb_bytes(
    base_url: str,
    token_file: str,
    card_id: str,
    object_name: str,
    glb_bytes: bytes,
    generation: int | None = None,
) -> dict[str, Any]:
    """Validate and push raw binary `.glb` bytes with metadata headers to the loopback receiver."""
    global _LAST_GENERATION, _LAST_STATUS
    if not is_loopback_url(base_url):
        raise ValueError(f"refusing non-loopback URL: {base_url}")
    validate_glb_bytes(glb_bytes)
    token = read_bearer_token(token_file)
    if generation is None or generation <= 0:
        server_gen = fetch_latest_generation(base_url, token)
        generation = max(_LAST_GENERATION, server_gen) + 1
    digest = hashlib.sha256(glb_bytes).hexdigest()
    ts_ms = int(time.time() * 1000)
    req = build_push_request(
        base_url=base_url,
        token=token,
        card_id=card_id,
        object_name=object_name,
        glb_bytes=glb_bytes,
        generation=int(generation),
        digest=digest,
        ts_ms=ts_ms,
    )
    status, resp = _http_binary_push(req)
    if status == 200 and resp.get("accepted"):
        _LAST_GENERATION = max(_LAST_GENERATION, int(generation))
        _LAST_STATUS = f"ok gen={generation} bytes={len(glb_bytes)} sha={digest[:12]}"
        return {"ok": True, "status": status, "response": resp, "generation": generation, "sha256": digest}
    _LAST_STATUS = f"error http={status} reason={resp.get('reason', 'rejected')}"
    return {"ok": False, "status": status, "response": resp, "generation": generation, "sha256": digest}


def _run_scene_push(scene: Any) -> dict[str, Any]:
    props = getattr(scene, "memex_bridge", None)
    if props is None:
        raise RuntimeError("memex_bridge scene properties not registered")
    obj_name = props.object_name.strip() or None
    chosen, data = export_glb_bytes(object_name=obj_name, use_selection=props.use_selection)
    result = push_glb_bytes(
        base_url=props.loopback_url,
        token_file=props.token_file,
        card_id=props.card_id,
        object_name=chosen,
        glb_bytes=data,
    )
    props.last_status = _LAST_STATUS
    if result["ok"]:
        props.last_generation = int(result["generation"])
    return result


def _debounced_save_push() -> None:
    if not HAS_BPY:
        return
    scene = bpy.context.scene if bpy.context else None
    if scene is None:
        return
    props = getattr(scene, "memex_bridge", None)
    if props is None or not props.auto_push_on_save:
        return
    try:
        _run_scene_push(scene)
    except Exception as exc:  # noqa: BLE001
        props.last_status = f"error: {exc}"


@persistent
def _on_save_post(_dummy: Any) -> None:
    global _DEBOUNCE_TIMER
    if not HAS_BPY:
        return
    scene = bpy.context.scene if bpy.context else None
    if scene is None:
        return
    props = getattr(scene, "memex_bridge", None)
    if props is None or not props.auto_push_on_save:
        return
    if _DEBOUNCE_TIMER is not None:
        _DEBOUNCE_TIMER.cancel()
    _DEBOUNCE_TIMER = threading.Timer(DEBOUNCE_SEC, lambda: bpy.app.timers.register(lambda: (_debounced_save_push(), None)[1], first_interval=0.0))
    _DEBOUNCE_TIMER.daemon = True
    _DEBOUNCE_TIMER.start()


if HAS_BPY:

    class MemexReviewNoteItem(bpy.types.PropertyGroup):
        note_id: bpy.props.StringProperty(name="ID", default="")  # type: ignore
        frame_ms: bpy.props.IntProperty(name="Frame (ms)", default=0)  # type: ignore
        author: bpy.props.StringProperty(name="Author", default="")  # type: ignore
        note: bpy.props.StringProperty(name="Note", default="")  # type: ignore
        resolved: bpy.props.BoolProperty(name="Resolved", default=False)  # type: ignore

    class MemexBridgeSettings(bpy.types.PropertyGroup):
        loopback_url: bpy.props.StringProperty(  # type: ignore
            name="Loopback URL",
            description="Local Memex receiver URL (127.0.0.1 / localhost / ::1 only)",
            default=DEFAULT_URL,
        )
        token_file: bpy.props.StringProperty(  # type: ignore
            name="Token File",
            description="Owner-only (0600) bearer token file",
            subtype="FILE_PATH",
            default=DEFAULT_TOKEN_FILE,
        )
        card_id: bpy.props.StringProperty(  # type: ignore
            name="Model Card ID",
            description="Target Memex Model Card identifier",
            default=DEFAULT_CARD_ID,
        )
        object_name: bpy.props.StringProperty(  # type: ignore
            name="Object (optional)",
            description="Export a specific named object instead of active selection",
            default="",
        )
        use_selection: bpy.props.BoolProperty(  # type: ignore
            name="Selected Only",
            default=True,
        )
        auto_push_on_save: bpy.props.BoolProperty(  # type: ignore
            name="Auto-Push on Save",
            description="Export and push GLB whenever the .blend file is saved",
            default=True,
        )
        last_generation: bpy.props.IntProperty(name="Generation", default=0)  # type: ignore
        last_status: bpy.props.StringProperty(name="Status", default="idle")  # type: ignore
        review_notes: bpy.props.CollectionProperty(type=MemexReviewNoteItem)  # type: ignore

    class MEMEX_OT_push_model(bpy.types.Operator):
        bl_idname = "memex.push_model"
        bl_label = "Push Now"
        bl_description = "Export active mesh/object as GLB and push to Memex loopback receiver"

        def execute(self, context: Any) -> set[str]:
            try:
                res = _run_scene_push(context.scene)
            except Exception as exc:  # noqa: BLE001
                context.scene.memex_bridge.last_status = f"error: {exc}"
                self.report({"ERROR"}, str(exc))
                return {"CANCELLED"}
            if res["ok"]:
                self.report({"INFO"}, f"Pushed gen {res['generation']} ({res['sha256'][:12]})")
                return {"FINISHED"}
            self.report({"WARNING"}, f"Push rejected (HTTP {res['status']}): {res['response']}")
            return {"CANCELLED"}

    class MEMEX_OT_refresh_notes(bpy.types.Operator):
        bl_idname = "memex.refresh_notes"
        bl_label = "Refresh Notes"
        bl_description = "Fetch read-only ink-over-render review notes from Memex"

        def execute(self, context: Any) -> set[str]:
            props = context.scene.memex_bridge
            try:
                token = read_bearer_token(props.token_file)
                notes = fetch_review_notes(props.loopback_url, token)
            except Exception as exc:  # noqa: BLE001
                props.last_status = f"notes error: {exc}"
                self.report({"ERROR"}, str(exc))
                return {"CANCELLED"}
            props.review_notes.clear()
            for item in notes:
                row = props.review_notes.add()
                row.note_id = str(item.get("id", ""))
                row.frame_ms = int(item.get("frame_ms", 0))
                row.author = str(item.get("author", ""))
                row.note = str(item.get("note", ""))
                row.resolved = bool(item.get("resolved", False))
            global _REVIEW_NOTES
            _REVIEW_NOTES = notes
            self.report({"INFO"}, f"Loaded {len(notes)} review note(s)")
            return {"FINISHED"}

    class MEMEX_PT_live_bridge(bpy.types.Panel):
        bl_label = "Memex Live"
        bl_idname = "MEMEX_PT_live_bridge"
        bl_space_type = "VIEW_3D"
        bl_region_type = "UI"
        bl_category = "Memex"

        def draw(self, context: Any) -> None:
            layout = self.layout
            props = context.scene.memex_bridge
            layout.prop(props, "loopback_url")
            layout.prop(props, "token_file")
            layout.prop(props, "card_id")
            layout.prop(props, "object_name")
            layout.prop(props, "use_selection")
            layout.prop(props, "auto_push_on_save")
            row = layout.row(align=True)
            row.operator("memex.push_model", icon="EXPORT")
            row.operator("memex.refresh_notes", icon="FILE_REFRESH")
            box = layout.box()
            box.label(text=f"Gen: {props.last_generation}")
            box.label(text=f"Status: {props.last_status}")
            notes_box = layout.box()
            notes_box.label(text=f"Review Notes ({len(props.review_notes)})")
            for item in props.review_notes:
                mark = "[done]" if item.resolved else "[open]"
                notes_box.label(text=f"{mark} {item.frame_ms}ms {item.author}: {item.note}")

    _CLASSES = (
        MemexReviewNoteItem,
        MemexBridgeSettings,
        MEMEX_OT_push_model,
        MEMEX_OT_refresh_notes,
        MEMEX_PT_live_bridge,
    )

    def register() -> None:
        for cls in _CLASSES:
            bpy.utils.register_class(cls)
        bpy.types.Scene.memex_bridge = bpy.props.PointerProperty(type=MemexBridgeSettings)
        if _on_save_post not in bpy.app.handlers.save_post:
            bpy.app.handlers.save_post.append(_on_save_post)

    def unregister() -> None:
        if _on_save_post in bpy.app.handlers.save_post:
            bpy.app.handlers.save_post.remove(_on_save_post)
        if hasattr(bpy.types.Scene, "memex_bridge"):
            del bpy.types.Scene.memex_bridge
        for cls in reversed(_CLASSES):
            bpy.utils.unregister_class(cls)


def _cli_argv() -> list[str]:
    if "--" in sys.argv:
        return sys.argv[sys.argv.index("--") + 1 :]
    return sys.argv[1:]


def main_cli(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Memex Blender live GLB bridge helper")
    parser.add_argument("--push-once", action="store_true", help="Export and push once to loopback receiver")
    parser.add_argument("--export-only", action="store_true", help="Export GLB without network push")
    parser.add_argument("--fetch-notes", action="store_true", help="Fetch review notes JSON and print to stdout")
    parser.add_argument("--url", default=DEFAULT_URL, help="Loopback receiver URL")
    parser.add_argument("--token-file", default=DEFAULT_TOKEN_FILE, help="0600 bearer token file path")
    parser.add_argument("--card-id", default=DEFAULT_CARD_ID, help="Target Memex Model Card ID")
    parser.add_argument("--object", dest="object_name", default="", help="Optional object name to export")
    parser.add_argument("--save-glb", default="", help="Optional path to keep a copy of the exported .glb")
    parser.add_argument("--generation", type=int, default=0, help="Optional explicit positive generation")
    args = parser.parse_args(argv if argv is not None else _cli_argv())

    if args.fetch_notes:
        if not is_loopback_url(args.url):
            print(json.dumps({"ok": False, "error": "non-loopback url"}), file=sys.stderr)
            return 2
        token = read_bearer_token(args.token_file)
        notes = fetch_review_notes(args.url, token)
        print(json.dumps({"ok": True, "notes": notes}))
        return 0

    if args.export_only:
        chosen, data = export_glb_bytes(
            object_name=args.object_name or None,
            use_selection=bool(args.object_name),
            save_copy=args.save_glb or None,
        )
        print(
            json.dumps(
                {
                    "ok": True,
                    "object_name": chosen,
                    "byte_len": len(data),
                    "sha256": hashlib.sha256(data).hexdigest(),
                }
            )
        )
        return 0

    if args.push_once:
        chosen, data = export_glb_bytes(
            object_name=args.object_name or None,
            use_selection=bool(args.object_name),
            save_copy=args.save_glb or None,
        )
        res = push_glb_bytes(
            base_url=args.url,
            token_file=args.token_file,
            card_id=args.card_id,
            object_name=chosen,
            glb_bytes=data,
            generation=args.generation if args.generation > 0 else None,
        )
        print(json.dumps(res))
        return 0 if res["ok"] else 1

    print("No CLI action specified. Use --push-once, --export-only, or --fetch-notes.")
    return 0


if __name__ == "__main__":
    if HAS_BPY and "--" not in sys.argv:
        register()
    elif "--" in sys.argv or any(f in sys.argv for f in ("--push-once", "--export-only", "--fetch-notes", "--help", "-h")):
        raise SystemExit(main_cli())
