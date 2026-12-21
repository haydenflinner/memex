"""Blender 5.0+ PBR showcase kart generator for Memex Shokado live GLB reload.

GPLv3 boundary: this script runs strictly inside Blender's Python process when
``bpy`` is present, or in pure-Python ``--self-test`` / ``--build-standalone``
mode without ``bpy`` for deterministic CI verification. Never links Blender into
Memex.

Generates three showcase kart variants exported as glTF 2.0 binary ``.glb``:
  - ``kart_v1``: stock pearlescent sapphire/teal clearcoat kart, matte carbon
    trim, glossy dark-visor helmet, rubber tires with 6-spoke chrome alloy rims
    as distinct named child nodes ``Wheel_FL``, ``Wheel_FR``, ``Wheel_RL``,
    ``Wheel_RR``.
  - ``kart_v2``: adds gloss anodized crimson aero rear spoiler and front
    splitter (``Coat Weight = 1.0``).
  - ``kart_v3``: adds brushed gold/titanium widebody sidepods, roll hoop, and
    emissive orange-amber glowing twin turbo exhaust tips feeding Kawase bloom.

Headless Blender 5.0.1 CLI usage:

    /Applications/Blender.app/Contents/MacOS/Blender \\
        --background --factory-startup \\
        --python tools/blender-addon/demo_kart_pbr.py -- \\
        --all --out-dir /tmp/shokado-karts

Offline pure-Python verification (zero Blender/bpy required):

    python3 tools/blender-addon/demo_kart_pbr.py --self-test
"""

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
import struct
import sys
from pathlib import Path
from typing import Any

try:
    import bpy  # type: ignore
    import bmesh  # type: ignore

    HAS_BPY = True
except ImportError:
    bpy = None  # type: ignore
    bmesh = None  # type: ignore
    HAS_BPY = False


VARIANTS = ("kart_v1", "kart_v2", "kart_v3")
WHEEL_NAMES = ("Wheel_FL", "Wheel_FR", "Wheel_RL", "Wheel_RR")
WHEEL_MOUNTS = {
    "Wheel_FL": (-0.82, 0.34, -1.08),
    "Wheel_FR": (0.82, 0.34, -1.08),
    "Wheel_RL": (-0.86, 0.36, 1.04),
    "Wheel_RR": (0.86, 0.36, 1.04),
}
SPOKES_PER_WHEEL = 6

# Canonical Blender 5.0+ Principled BSDF & glTF 2.0 material descriptors.
MATERIAL_SPECS: dict[str, dict[str, Any]] = {
    "KartPaintSapphire": {
        "base_color": (0.016, 0.16, 0.48, 1.0),
        "metallic": 0.85,
        "roughness": 0.16,
        "coat_weight": 1.0,
        "coat_roughness": 0.05,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "CarbonWeaveTrim": {
        "base_color": (0.05, 0.06, 0.075, 1.0),
        "metallic": 0.12,
        "roughness": 0.62,
        "coat_weight": 0.0,
        "coat_roughness": 0.20,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "AnodizedCrimsonAero": {
        "base_color": (0.58, 0.018, 0.038, 1.0),
        "metallic": 0.78,
        "roughness": 0.18,
        "coat_weight": 1.0,
        "coat_roughness": 0.05,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "BrushedGoldWidebody": {
        "base_color": (0.74, 0.48, 0.08, 1.0),
        "metallic": 0.92,
        "roughness": 0.24,
        "coat_weight": 0.35,
        "coat_roughness": 0.08,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "ExhaustAmberGlow": {
        "base_color": (0.18, 0.14, 0.12, 1.0),
        "metallic": 0.75,
        "roughness": 0.25,
        "coat_weight": 0.0,
        "coat_roughness": 0.10,
        "emissive": (1.0, 0.42, 0.06),
        "emissive_strength": 4.5,
    },
    "RubberTire": {
        "base_color": (0.04, 0.042, 0.048, 1.0),
        "metallic": 0.02,
        "roughness": 0.88,
        "coat_weight": 0.0,
        "coat_roughness": 0.25,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "ChromeAlloyRim": {
        "base_color": (0.86, 0.89, 0.94, 1.0),
        "metallic": 0.96,
        "roughness": 0.12,
        "coat_weight": 0.40,
        "coat_roughness": 0.04,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "HelmetShellPearl": {
        "base_color": (0.90, 0.93, 0.97, 1.0),
        "metallic": 0.25,
        "roughness": 0.12,
        "coat_weight": 1.0,
        "coat_roughness": 0.04,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "HelmetDarkVisor": {
        "base_color": (0.04, 0.06, 0.12, 1.0),
        "metallic": 0.65,
        "roughness": 0.05,
        "coat_weight": 1.0,
        "coat_roughness": 0.03,
        "emissive": (0.0, 0.0, 0.0),
        "emissive_strength": 0.0,
    },
    "HeadlightBeam": {
        "base_color": (1.0, 0.96, 0.86, 1.0),
        "metallic": 0.10,
        "roughness": 0.12,
        "coat_weight": 0.60,
        "coat_roughness": 0.04,
        "emissive": (1.0, 0.92, 0.72),
        "emissive_strength": 3.5,
    },
    "BrakeLightCrimson": {
        "base_color": (0.88, 0.06, 0.06, 1.0),
        "metallic": 0.10,
        "roughness": 0.16,
        "coat_weight": 0.80,
        "coat_roughness": 0.04,
        "emissive": (1.0, 0.10, 0.08),
        "emissive_strength": 3.2,
    },
}


def variant_parts_spec(variant: str) -> dict[str, Any]:
    """Return structured part and material manifest for ``kart_v1``..``kart_v3``."""
    if variant not in VARIANTS:
        raise ValueError(f"unknown kart variant {variant!r}; expected one of {VARIANTS}")
    has_aero = variant in ("kart_v2", "kart_v3")
    has_widebody = variant == "kart_v3"
    mats = [
        "KartPaintSapphire",
        "CarbonWeaveTrim",
        "RubberTire",
        "ChromeAlloyRim",
        "HelmetShellPearl",
        "HelmetDarkVisor",
        "HeadlightBeam",
        "BrakeLightCrimson",
    ]
    if has_aero:
        mats.append("AnodizedCrimsonAero")
    if has_widebody:
        mats.extend(["BrushedGoldWidebody", "ExhaustAmberGlow"])
    return {
        "variant": variant,
        "root_name": "HeroKart",
        "wheel_names": list(WHEEL_NAMES),
        "spokes_per_wheel": SPOKES_PER_WHEEL,
        "has_aero": has_aero,
        "has_widebody": has_widebody,
        "has_twin_exhausts": has_widebody,
        "materials": mats,
    }


# ---------------------------------------------------------------- Pure-Python GLB builder


def _box_mesh(cx: float, cy: float, cz: float, sx: float, sy: float, sz: float) -> tuple[list[float], list[float], list[int]]:
    hx, hy, hz = sx * 0.5, sy * 0.5, sz * 0.5
    faces = [
        ((0, 0, 1), [(-hx, -hy, hz), (hx, -hy, hz), (hx, hy, hz), (-hx, hy, hz)]),
        ((0, 0, -1), [(hx, -hy, -hz), (-hx, -hy, -hz), (-hx, hy, -hz), (hx, hy, -hz)]),
        ((0, 1, 0), [(-hx, hy, hz), (hx, hy, hz), (hx, hy, -hz), (-hx, hy, -hz)]),
        ((0, -1, 0), [(-hx, -hy, -hz), (hx, -hy, -hz), (hx, -hy, hz), (-hx, -hy, hz)]),
        ((1, 0, 0), [(hx, -hy, hz), (hx, -hy, -hz), (hx, hy, -hz), (hx, hy, hz)]),
        ((-1, 0, 0), [(-hx, -hy, -hz), (-hx, -hy, hz), (-hx, hy, hz), (-hx, hy, -hz)]),
    ]
    pos: list[float] = []
    norm: list[float] = []
    idx: list[int] = []
    for n, corners in faces:
        base = len(pos) // 3
        for x, y, z in corners:
            pos.extend((cx + x, cy + y, cz + z))
            norm.extend((float(n[0]), float(n[1]), float(n[2])))
        idx.extend((base, base + 1, base + 2, base, base + 2, base + 3))
    return pos, norm, idx


def _cylinder_x_mesh(radius: float, width: float, segments: int = 20) -> tuple[list[float], list[float], list[int]]:
    """Cylinder centered at origin with axle along +X (wheel roll axis)."""
    hx = width * 0.5
    pos: list[float] = []
    norm: list[float] = []
    idx: list[int] = []
    for i in range(segments + 1):
        a = (i / segments) * math.tau
        ca, sa = math.cos(a), math.sin(a)
        pos.extend((-hx, ca * radius, sa * radius, hx, ca * radius, sa * radius))
        norm.extend((0.0, ca, sa, 0.0, ca, sa))
    for i in range(segments):
        b = i * 2
        idx.extend((b, b + 1, b + 3, b, b + 3, b + 2))
    # +X and -X side caps
    for side in (1.0, -1.0):
        c_idx = len(pos) // 3
        pos.extend((side * hx, 0.0, 0.0))
        norm.extend((side, 0.0, 0.0))
        for i in range(segments + 1):
            a = (i / segments) * math.tau
            pos.extend((side * hx, math.cos(a) * radius, math.sin(a) * radius))
            norm.extend((side, 0.0, 0.0))
        for i in range(segments):
            if side > 0:
                idx.extend((c_idx, c_idx + 1 + i, c_idx + 1 + i + 1))
            else:
                idx.extend((c_idx, c_idx + 1 + i + 1, c_idx + 1 + i))
    return pos, norm, idx


def _rotated_spoke_box(radius: float, width: float, angle: float) -> tuple[list[float], list[float], list[int]]:
    """Single radial alloy spoke bar rotated about the +X wheel axle."""
    raw_pos, raw_norm, idx = _box_mesh(0.0, 0.0, 0.0, width, radius * 1.16, 0.05)
    ca, sa = math.cos(angle), math.sin(angle)
    pos: list[float] = []
    norm: list[float] = []
    for i in range(0, len(raw_pos), 3):
        x, y, z = raw_pos[i], raw_pos[i + 1], raw_pos[i + 2]
        pos.extend((x, y * ca - z * sa, y * sa + z * ca))
        nx, ny, nz = raw_norm[i], raw_norm[i + 1], raw_norm[i + 2]
        norm.extend((nx, ny * ca - nz * sa, ny * sa + nz * ca))
    return pos, norm, idx


def _merge_meshes(parts: list[tuple[list[float], list[float], list[int]]]) -> tuple[list[float], list[float], list[int]]:
    pos: list[float] = []
    norm: list[float] = []
    idx: list[int] = []
    for p, n, ii in parts:
        base = len(pos) // 3
        pos.extend(p)
        norm.extend(n)
        idx.extend(v + base for v in ii)
    return pos, norm, idx


def build_standalone_kart_glb(variant: str) -> bytes:
    """Build a valid glTF 2.0 binary ``.glb`` for ``variant`` in pure Python.

    Includes ``KHR_materials_clearcoat``, ``KHR_materials_emissive_strength``,
    and distinct child nodes ``Wheel_FL``, ``Wheel_FR``, ``Wheel_RL``,
    ``Wheel_RR`` each holding rubber tire + 6-spoke chrome alloy rim geometry.
    """
    spec = variant_parts_spec(variant)
    mat_names: list[str] = spec["materials"]
    mat_index = {name: i for i, name in enumerate(mat_names)}

    gltf_materials: list[dict[str, Any]] = []
    used_exts: set[str] = set()
    for mname in mat_names:
        ms = MATERIAL_SPECS[mname]
        entry: dict[str, Any] = {
            "name": mname,
            "pbrMetallicRoughness": {
                "baseColorFactor": list(ms["base_color"]),
                "metallicFactor": float(ms["metallic"]),
                "roughnessFactor": float(ms["roughness"]),
            },
        }
        exts: dict[str, Any] = {}
        if float(ms["coat_weight"]) > 0.0:
            exts["KHR_materials_clearcoat"] = {
                "clearcoatFactor": float(ms["coat_weight"]),
                "clearcoatRoughnessFactor": float(ms["coat_roughness"]),
            }
            used_exts.add("KHR_materials_clearcoat")
        if float(ms["emissive_strength"]) > 0.0:
            entry["emissiveFactor"] = list(ms["emissive"])
            exts["KHR_materials_emissive_strength"] = {
                "emissiveStrength": float(ms["emissive_strength"]),
            }
            used_exts.add("KHR_materials_emissive_strength")
        if exts:
            entry["extensions"] = exts
        gltf_materials.append(entry)

    bin_chunks: list[bytes] = []
    bin_offset = 0
    buffer_views: list[dict[str, Any]] = []
    accessors: list[dict[str, Any]] = []

    def push_view(raw: bytes, target: int) -> int:
        nonlocal bin_offset
        pad = (4 - (len(raw) % 4)) % 4
        bv_idx = len(buffer_views)
        buffer_views.append(
            {"buffer": 0, "byteOffset": bin_offset, "byteLength": len(raw), "target": target}
        )
        bin_chunks.append(raw + (b"\x00" * pad))
        bin_offset += len(raw) + pad
        return bv_idx

    def add_prim(pos: list[float], norm: list[float], idx: list[int], mat_name: str) -> dict[str, Any]:
        p_bytes = struct.pack(f"<{len(pos)}f", *pos)
        n_bytes = struct.pack(f"<{len(norm)}f", *norm)
        i_bytes = struct.pack(f"<{len(idx)}I", *idx)
        bv_p = push_view(p_bytes, 34962)
        bv_n = push_view(n_bytes, 34962)
        bv_i = push_view(i_bytes, 34963)
        vcount = len(pos) // 3
        xs = pos[0::3]
        ys = pos[1::3]
        zs = pos[2::3]
        acc_p = len(accessors)
        accessors.append(
            {
                "bufferView": bv_p,
                "componentType": 5126,
                "count": vcount,
                "type": "VEC3",
                "min": [min(xs), min(ys), min(zs)],
                "max": [max(xs), max(ys), max(zs)],
            }
        )
        acc_n = len(accessors)
        accessors.append({"bufferView": bv_n, "componentType": 5126, "count": vcount, "type": "VEC3"})
        acc_i = len(accessors)
        accessors.append({"bufferView": bv_i, "componentType": 5125, "count": len(idx), "type": "SCALAR"})
        return {
            "attributes": {"POSITION": acc_p, "NORMAL": acc_n},
            "indices": acc_i,
            "material": mat_index[mat_name],
        }

    # Chassis primitives (root body + variant aero + widebody + lights + helmet).
    chassis_prims: list[dict[str, Any]] = []
    paint_boxes = [
        _box_mesh(0.0, 0.44, 0.0, 1.32, 0.34, 2.55),
        _box_mesh(0.0, 0.56, -0.78, 0.94, 0.24, 0.86),
        _box_mesh(0.0, 0.60, 0.72, 1.18, 0.30, 0.88),
    ]
    chassis_prims.append(add_prim(*_merge_meshes(paint_boxes), "KartPaintSapphire"))

    trim_boxes = [
        _box_mesh(0.0, 0.24, 0.0, 1.40, 0.10, 2.66),
        _box_mesh(0.0, 0.58, 0.04, 0.76, 0.14, 0.90),
    ]
    chassis_prims.append(add_prim(*_merge_meshes(trim_boxes), "CarbonWeaveTrim"))

    chassis_prims.append(add_prim(*_box_mesh(0.0, 1.02, 0.14, 0.36, 0.34, 0.38), "HelmetShellPearl"))
    chassis_prims.append(add_prim(*_box_mesh(0.0, 1.04, -0.05, 0.32, 0.13, 0.06), "HelmetDarkVisor"))

    hl = _merge_meshes(
        [_box_mesh(-0.44, 0.48, -1.29, 0.22, 0.11, 0.06), _box_mesh(0.44, 0.48, -1.29, 0.22, 0.11, 0.06)]
    )
    chassis_prims.append(add_prim(*hl, "HeadlightBeam"))
    tl = _merge_meshes(
        [_box_mesh(-0.46, 0.52, 1.29, 0.26, 0.10, 0.06), _box_mesh(0.46, 0.52, 1.29, 0.26, 0.10, 0.06)]
    )
    chassis_prims.append(add_prim(*tl, "BrakeLightCrimson"))

    if spec["has_aero"]:
        aero_parts = [
            _box_mesh(0.0, 1.04, 1.18, 1.56, 0.08, 0.36),  # rear wing blade
            _box_mesh(-0.78, 1.00, 1.18, 0.06, 0.30, 0.44),  # left endplate
            _box_mesh(0.78, 1.00, 1.18, 0.06, 0.30, 0.44),  # right endplate
            _box_mesh(-0.42, 0.80, 1.14, 0.06, 0.40, 0.16),  # left pylon
            _box_mesh(0.42, 0.80, 1.14, 0.06, 0.40, 0.16),  # right pylon
            _box_mesh(0.0, 0.22, -1.42, 1.54, 0.07, 0.36),  # front splitter
        ]
        chassis_prims.append(add_prim(*_merge_meshes(aero_parts), "AnodizedCrimsonAero"))

    if spec["has_widebody"]:
        wide_parts = [
            _box_mesh(-0.84, 0.44, 0.02, 0.36, 0.30, 1.46),  # left widebody sidepod
            _box_mesh(0.84, 0.44, 0.02, 0.36, 0.30, 1.46),  # right widebody sidepod
            _box_mesh(0.0, 1.12, 0.42, 0.82, 0.08, 0.10),  # roll hoop top
            _box_mesh(-0.38, 0.88, 0.42, 0.08, 0.48, 0.10),  # roll hoop left
            _box_mesh(0.38, 0.88, 0.42, 0.08, 0.48, 0.10),  # roll hoop right
        ]
        chassis_prims.append(add_prim(*_merge_meshes(wide_parts), "BrushedGoldWidebody"))
        ex_parts = [
            _box_mesh(-0.26, 0.42, 1.42, 0.14, 0.14, 0.32),
            _box_mesh(0.26, 0.42, 1.42, 0.14, 0.14, 0.32),
        ]
        chassis_prims.append(add_prim(*_merge_meshes(ex_parts), "ExhaustAmberGlow"))

    # Wheel meshes: rubber tire + 6-spoke chrome alloy rim centered at (0,0,0).
    meshes: list[dict[str, Any]] = [{"name": f"{variant}_Chassis", "primitives": chassis_prims}]
    nodes: list[dict[str, Any]] = [
        {"name": "HeroKart", "mesh": 0, "children": [1, 2, 3, 4], "extras": {"variant": variant}}
    ]
    for wname in WHEEL_NAMES:
        mx, my, mz = WHEEL_MOUNTS[wname]
        w_rad = 0.34 if "_F" in wname else 0.36
        w_wid = 0.26 if "_F" in wname else 0.30
        tire_geom = _cylinder_x_mesh(w_rad, w_wid, 20)
        rotor_geom = _cylinder_x_mesh(w_rad * 0.64, w_wid + 0.014, 16)
        lug_cap = _cylinder_x_mesh(w_rad * 0.18, w_wid + 0.044, 14)
        spoke_bars = [
            _rotated_spoke_box(w_rad * 1.06, w_wid + 0.042, k * (math.pi / (SPOKES_PER_WHEEL / 2)))
            for k in range(SPOKES_PER_WHEEL // 2)
        ]
        rim_geom = _merge_meshes([lug_cap, *spoke_bars])
        mesh_idx = len(meshes)
        meshes.append(
            {
                "name": f"{wname}_Mesh",
                "primitives": [
                    add_prim(*tire_geom, "RubberTire"),
                    add_prim(*rotor_geom, "CarbonWeaveTrim"),
                    add_prim(*rim_geom, "ChromeAlloyRim"),
                ],
            }
        )
        nodes.append({"name": wname, "mesh": mesh_idx, "translation": [mx, my, mz]})

    bin_blob = b"".join(bin_chunks)
    gltf_doc: dict[str, Any] = {
        "asset": {"version": "2.0", "generator": "Memex demo_kart_pbr.py"},
        "scene": 0,
        "scenes": [{"name": variant, "nodes": [0]}],
        "nodes": nodes,
        "meshes": meshes,
        "materials": gltf_materials,
        "bufferViews": buffer_views,
        "accessors": accessors,
        "buffers": [{"byteLength": len(bin_blob)}],
        "extras": {"variant": variant, "wheels": list(WHEEL_NAMES), "spokes_per_wheel": SPOKES_PER_WHEEL},
    }
    if used_exts:
        gltf_doc["extensionsUsed"] = sorted(used_exts)

    json_bytes = json.dumps(gltf_doc, separators=(",", ":")).encode("utf-8")
    json_pad = (4 - (len(json_bytes) % 4)) % 4
    json_bytes += b" " * json_pad
    bin_pad = (4 - (len(bin_blob) % 4)) % 4
    bin_blob += b"\x00" * bin_pad

    total_len = 12 + 8 + len(json_bytes) + 8 + len(bin_blob)
    header = struct.pack("<III", 0x46546C67, 2, total_len)
    c_json = struct.pack("<II", len(json_bytes), 0x4E4F534A) + json_bytes
    c_bin = struct.pack("<II", len(bin_blob), 0x004E4942) + bin_blob
    return header + c_json + c_bin


# ---------------------------------------------------------------- Blender 5.0+ scene builder


def _set_bsdf_input(bsdf: Any, names: tuple[str, ...], value: Any) -> None:
    for nm in names:
        sock = bsdf.inputs.get(nm)
        if sock is not None:
            sock.default_value = value
            return


def _make_blender_material(name: str, spec: dict[str, Any]) -> Any:
    mat = bpy.data.materials.new(name=name)
    if getattr(mat, "node_tree", None) is None:
        mat.use_nodes = True
    nt = mat.node_tree
    bsdf = next((n for n in nt.nodes if n.type == "BSDF_PRINCIPLED"), None)
    if bsdf is None:
        bsdf = nt.nodes.new("ShaderNodeBsdfPrincipled")
    _set_bsdf_input(bsdf, ("Base Color",), spec["base_color"])
    _set_bsdf_input(bsdf, ("Metallic",), float(spec["metallic"]))
    _set_bsdf_input(bsdf, ("Roughness",), float(spec["roughness"]))
    _set_bsdf_input(bsdf, ("Coat Weight", "Clearcoat"), float(spec["coat_weight"]))
    _set_bsdf_input(bsdf, ("Coat Roughness", "Clearcoat Roughness"), float(spec["coat_roughness"]))
    em = spec["emissive"]
    em_str = float(spec["emissive_strength"])
    if em_str > 0.0:
        _set_bsdf_input(bsdf, ("Emission Color", "Emission"), (em[0], em[1], em[2], 1.0))
        _set_bsdf_input(bsdf, ("Emission Strength",), em_str)
    return mat


def _add_bpy_box(name: str, loc: tuple[float, float, float], dims: tuple[float, float, float], mat: Any, parent: Any, bevel: float = 0.03) -> Any:
    bpy.ops.mesh.primitive_cube_add(size=1.0, location=loc)
    obj = bpy.context.active_object
    obj.name = name
    obj.scale = dims
    bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
    if bevel > 0.0:
        mod = obj.modifiers.new(name="Bevel", type="BEVEL")
        mod.width = bevel
        mod.segments = 2
        bpy.ops.object.modifier_apply(modifier=mod.name)
    obj.data.materials.append(mat)
    obj.parent = parent
    return obj


def _build_bpy_wheel(wname: str, mount: tuple[float, float, float], tire_mat: Any, rotor_mat: Any, rim_mat: Any, parent: Any) -> Any:
    """Create a distinct wheel child object with identity rotation, rubber tire, dark recessed rotor, and 6-spoke chrome alloy rim."""
    is_front = "_F" in wname
    radius = 0.34 if is_front else 0.36
    width = 0.26 if is_front else 0.30
    # Blender uses Z-up; convert glTF (x, y, z) -> Blender (x, -z, y) so glTF exporter maps back cleanly.
    bx, by, bz = mount[0], -mount[2], mount[1]
    # Root wheel node sits at exact hub center with identity rotation so +X is the roll axis.
    bpy.ops.mesh.primitive_cylinder_add(vertices=28, radius=radius, depth=width, location=(0.0, 0.0, 0.0), rotation=(0.0, math.pi * 0.5, 0.0))
    wheel = bpy.context.active_object
    wheel.name = wname
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    wheel.location = (bx, by, bz)
    wheel.data.materials.append(tire_mat)
    wheel.parent = parent

    # Dark recessed brake rotor barrel behind gleaming chrome spokes for crisp spoke contrast.
    bpy.ops.mesh.primitive_cylinder_add(vertices=20, radius=radius * 0.64, depth=width + 0.014, location=(0.0, 0.0, 0.0), rotation=(0.0, math.pi * 0.5, 0.0))
    rotor = bpy.context.active_object
    rotor.name = f"{wname}_Rotor"
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    rotor.data.materials.append(rotor_mat)
    rotor.parent = wheel

    # Bright chrome center lug cap.
    bpy.ops.mesh.primitive_cylinder_add(vertices=16, radius=radius * 0.18, depth=width + 0.044, location=(0.0, 0.0, 0.0), rotation=(0.0, math.pi * 0.5, 0.0))
    cap = bpy.context.active_object
    cap.name = f"{wname}_Cap"
    bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
    cap.data.materials.append(rim_mat)
    cap.parent = wheel

    # 6 visible gleaming radial spokes (3 diametric bars) aligned in wheel-local YZ plane around +X axle.
    for k in range(SPOKES_PER_WHEEL // 2):
        ang = k * (math.pi / (SPOKES_PER_WHEEL / 2))
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=(0.0, 0.0, 0.0), rotation=(ang, 0.0, 0.0))
        sp = bpy.context.active_object
        sp.name = f"{wname}_Spoke{k}"
        sp.scale = (width + 0.044, 0.068, radius * 1.26)
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        sp.data.materials.append(rim_mat)
        sp.parent = wheel
    return wheel


def build_blender_kart_scene(variant: str) -> Any:
    """Construct the full Blender 5.0+ PBR kart scene for ``variant``."""
    if not HAS_BPY:
        raise RuntimeError("build_blender_kart_scene requires Blender (bpy)")
    spec = variant_parts_spec(variant)
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mats = {m: _make_blender_material(m, MATERIAL_SPECS[m]) for m in spec["materials"]}

    root = bpy.data.objects.new("HeroKart", None)
    bpy.context.collection.objects.link(root)

    # Coordinate mapping: glTF (x, y_up, z_back) -> Blender (x, -z_back, y_up).
    _add_bpy_box("ChassisBody", (0.0, 0.0, 0.44), (1.32, 2.55, 0.34), mats["KartPaintSapphire"], root, bevel=0.05)
    _add_bpy_box("NoseCone", (0.0, 0.78, 0.56), (0.94, 0.86, 0.24), mats["KartPaintSapphire"], root, bevel=0.04)
    _add_bpy_box("RearCowling", (0.0, -0.72, 0.60), (1.18, 0.88, 0.30), mats["KartPaintSapphire"], root, bevel=0.04)
    _add_bpy_box("CarbonFloor", (0.0, 0.0, 0.24), (1.40, 2.66, 0.10), mats["CarbonWeaveTrim"], root, bevel=0.02)
    _add_bpy_box("CockpitTrim", (0.0, -0.04, 0.58), (0.76, 0.90, 0.14), mats["CarbonWeaveTrim"], root, bevel=0.02)

    # Driver helmet with glossy pearl shell + dark iridium visor.
    bpy.ops.mesh.primitive_uv_sphere_add(segments=24, ring_count=16, radius=0.20, location=(0.0, -0.14, 1.02))
    helmet = bpy.context.active_object
    helmet.name = "DriverHelmet"
    helmet.data.materials.append(mats["HelmetShellPearl"])
    helmet.parent = root
    _add_bpy_box("HelmetVisor", (0.0, 0.05, 1.04), (0.30, 0.08, 0.12), mats["HelmetDarkVisor"], root, bevel=0.02)

    # Emissive headlights and brake lights.
    _add_bpy_box("Headlight_L", (-0.44, 1.29, 0.48), (0.22, 0.06, 0.11), mats["HeadlightBeam"], root, bevel=0.01)
    _add_bpy_box("Headlight_R", (0.44, 1.29, 0.48), (0.22, 0.06, 0.11), mats["HeadlightBeam"], root, bevel=0.01)
    _add_bpy_box("BrakeLight_L", (-0.46, -1.29, 0.52), (0.26, 0.06, 0.10), mats["BrakeLightCrimson"], root, bevel=0.01)
    _add_bpy_box("BrakeLight_R", (0.46, -1.29, 0.52), (0.26, 0.06, 0.10), mats["BrakeLightCrimson"], root, bevel=0.01)

    if spec["has_aero"]:
        _add_bpy_box("AeroSpoilerBlade", (0.0, -1.18, 1.04), (1.56, 0.36, 0.08), mats["AnodizedCrimsonAero"], root, bevel=0.02)
        _add_bpy_box("AeroEndplate_L", (-0.78, -1.18, 1.00), (0.06, 0.44, 0.30), mats["AnodizedCrimsonAero"], root, bevel=0.01)
        _add_bpy_box("AeroEndplate_R", (0.78, -1.18, 1.00), (0.06, 0.44, 0.30), mats["AnodizedCrimsonAero"], root, bevel=0.01)
        _add_bpy_box("AeroPylon_L", (-0.42, -1.14, 0.80), (0.06, 0.16, 0.40), mats["AnodizedCrimsonAero"], root, bevel=0.01)
        _add_bpy_box("AeroPylon_R", (0.42, -1.14, 0.80), (0.06, 0.16, 0.40), mats["AnodizedCrimsonAero"], root, bevel=0.01)
        _add_bpy_box("FrontSplitter", (0.0, 1.42, 0.22), (1.54, 0.36, 0.07), mats["AnodizedCrimsonAero"], root, bevel=0.015)

    if spec["has_widebody"]:
        _add_bpy_box("WideSidepod_L", (-0.84, -0.02, 0.44), (0.36, 1.46, 0.30), mats["BrushedGoldWidebody"], root, bevel=0.04)
        _add_bpy_box("WideSidepod_R", (0.84, -0.02, 0.44), (0.36, 1.46, 0.30), mats["BrushedGoldWidebody"], root, bevel=0.04)
        _add_bpy_box("RollHoopTop", (0.0, -0.42, 1.12), (0.82, 0.10, 0.08), mats["BrushedGoldWidebody"], root, bevel=0.02)
        _add_bpy_box("RollHoop_L", (-0.38, -0.42, 0.88), (0.08, 0.10, 0.48), mats["BrushedGoldWidebody"], root, bevel=0.02)
        _add_bpy_box("RollHoop_R", (0.38, -0.42, 0.88), (0.08, 0.10, 0.48), mats["BrushedGoldWidebody"], root, bevel=0.02)
        _add_bpy_box("ExhaustTip_L", (-0.26, -1.42, 0.42), (0.14, 0.32, 0.14), mats["ExhaustAmberGlow"], root, bevel=0.02)
        _add_bpy_box("ExhaustTip_R", (0.26, -1.42, 0.42), (0.14, 0.32, 0.14), mats["ExhaustAmberGlow"], root, bevel=0.02)

    for wname in WHEEL_NAMES:
        _build_bpy_wheel(wname, WHEEL_MOUNTS[wname], mats["RubberTire"], mats["CarbonWeaveTrim"], mats["ChromeAlloyRim"], root)

    return root


def export_kart_glb(variant: str, out_path: str) -> dict[str, Any]:
    """Export ``variant`` to ``out_path`` using Blender when present, else pure-Python GLB."""
    dest = Path(os.path.expanduser(out_path))
    dest.parent.mkdir(parents=True, exist_ok=True)
    if HAS_BPY:
        build_blender_kart_scene(variant)
        bpy.ops.export_scene.gltf(
            filepath=str(dest),
            export_format="GLB",
            export_materials="EXPORT",
            export_apply=False,
        )
        data = dest.read_bytes()
    else:
        data = build_standalone_kart_glb(variant)
        dest.write_bytes(data)
    return {
        "variant": variant,
        "path": str(dest),
        "byte_len": len(data),
        "sha256": hashlib.sha256(data).hexdigest(),
        "used_bpy": HAS_BPY,
    }


def run_self_test() -> dict[str, Any]:
    """Verify all three PBR kart specs, GLB headers, materials, and named wheel children."""
    results: list[dict[str, Any]] = []
    for variant in VARIANTS:
        spec = variant_parts_spec(variant)
        assert spec["wheel_names"] == list(WHEEL_NAMES), f"wheel names mismatch for {variant}"
        assert spec["spokes_per_wheel"] == 6, "expected 6 spokes per wheel"
        glb = build_standalone_kart_glb(variant)
        assert len(glb) >= 12, "glb shorter than header"
        magic, version, total_len = struct.unpack_from("<III", glb, 0)
        assert magic == 0x46546C67, f"bad magic {magic:#x}"
        assert version == 2, f"bad version {version}"
        assert total_len == len(glb), f"length mismatch {total_len} != {len(glb)}"
        jlen, jtype = struct.unpack_from("<II", glb, 12)
        assert jtype == 0x4E4F534A, "first chunk must be JSON"
        doc = json.loads(glb[20 : 20 + jlen].decode("utf-8"))
        node_names = {n["name"] for n in doc["nodes"]}
        for wn in WHEEL_NAMES:
            assert wn in node_names, f"missing wheel node {wn} in {variant}"
        mat_map = {m["name"]: m for m in doc["materials"]}
        paint = mat_map["KartPaintSapphire"]
        assert abs(paint["pbrMetallicRoughness"]["metallicFactor"] - 0.85) < 1e-6
        assert abs(paint["pbrMetallicRoughness"]["roughnessFactor"] - 0.16) < 1e-6
        assert abs(paint["extensions"]["KHR_materials_clearcoat"]["clearcoatFactor"] - 1.0) < 1e-6
        assert abs(paint["extensions"]["KHR_materials_clearcoat"]["clearcoatRoughnessFactor"] - 0.05) < 1e-6
        if variant in ("kart_v2", "kart_v3"):
            aero = mat_map["AnodizedCrimsonAero"]
            assert abs(aero["extensions"]["KHR_materials_clearcoat"]["clearcoatFactor"] - 1.0) < 1e-6
        if variant == "kart_v3":
            ex = mat_map["ExhaustAmberGlow"]
            assert ex["extensions"]["KHR_materials_emissive_strength"]["emissiveStrength"] >= 4.0
        results.append(
            {
                "variant": variant,
                "byte_len": len(glb),
                "nodes": len(doc["nodes"]),
                "materials": len(doc["materials"]),
                "sha256": hashlib.sha256(glb).hexdigest()[:12],
            }
        )
    return {"ok": True, "variants": results}


def _cli_argv() -> list[str]:
    if "--" in sys.argv:
        return sys.argv[sys.argv.index("--") + 1 :]
    return sys.argv[1:]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate Blender 5.0+ PBR showcase karts (.glb)")
    parser.add_argument("--variant", choices=VARIANTS, default="kart_v1", help="Single variant to export")
    parser.add_argument("--all", action="store_true", help="Export kart_v1, kart_v2, and kart_v3")
    parser.add_argument("--out", default="", help="Output .glb file path for --variant")
    parser.add_argument("--out-dir", default="/tmp/memex-karts", help="Output directory for --all")
    parser.add_argument("--self-test", action="store_true", help="Run pure-Python verification checks")
    args = parser.parse_args(argv if argv is not None else _cli_argv())

    if args.self_test:
        res = run_self_test()
        print(json.dumps(res))
        return 0

    if args.all:
        out_dir = Path(os.path.expanduser(args.out_dir))
        out_dir.mkdir(parents=True, exist_ok=True)
        exported = [export_kart_glb(v, str(out_dir / f"{v}.glb")) for v in VARIANTS]
        print(json.dumps({"ok": True, "exported": exported}))
        return 0

    target = args.out or str(Path(os.path.expanduser(args.out_dir)) / f"{args.variant}.glb")
    info = export_kart_glb(args.variant, target)
    print(json.dumps({"ok": True, **info}))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
