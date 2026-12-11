"""Draws Nina's and fidget's dual-contouring meshes against the exact solid.

Usage: uv run --with numpy --with matplotlib python tools/meshviz/render.py
Reads the .obj files that tools/meshviz/gen.sh writes to tools/meshviz/out
and writes PNGs to docs/devlog/meshviz/.

The renderer is a plain orthographic projection: each triangle is projected
to 2D, back faces are dropped, and the rest are painted far to near with
matplotlib's PolyCollection. Flat Lambert shading, no smoothing, no
exaggeration: every axis is at true scale, and each zoomed panel states its
width. The exact geometry is computed here from the shape parameters in
gen.sh, not taken from either mesher.
"""

import os
import numpy as np
import matplotlib

matplotlib.use("Agg")
import matplotlib.pyplot as plt
from matplotlib.collections import PolyCollection, LineCollection
from matplotlib.patches import Rectangle, Circle
from matplotlib import cm, colors

HERE = os.path.dirname(os.path.abspath(__file__))
OUT = os.path.join(HERE, "out")
DOCS = os.path.join(HERE, "..", "..", "docs", "devlog", "meshviz")
os.makedirs(DOCS, exist_ok=True)

NINA = "#1b7f5b"
FIDGET = "#c0392b"
EXACT = "#111111"

# ---- shapes (the same parameters as tools/sdfmesh/xcheck.sh) ----
BOX_C = np.array([0.03, 0.02, 0.01])
BOX_H = np.array([0.55, 0.45, 0.35])
CUT_C = np.array([0.5, 0.45, 0.4])
CUT_R = 0.4
TWIN = [(np.array([-0.3, 0.05, 0.02]), 0.45), (np.array([0.35, -0.05, -0.03]), 0.35)]

# exact values from docs/devlog/sdfmesh-2026-12-01.md
NOTCH_VOL = 0.653086
TWIN_VOL = 0.54985
TWIN_AREA = 3.7377


def notch_f(p):
    q = np.abs(p - BOX_C) - BOX_H
    box = np.linalg.norm(np.maximum(q, 0), axis=-1) + np.minimum(q.max(-1), 0)
    ball = np.linalg.norm(p - CUT_C, axis=-1) - CUT_R
    return np.maximum(box, -ball)


def twin_f(p):
    return np.minimum(*[np.linalg.norm(p - c, axis=-1) - r for c, r in TWIN])


def twin_normal(p):
    """Exact outward normal of the union at a point near its surface: the
    normal of whichever ball's surface is nearer."""
    d = [np.linalg.norm(p - c, axis=-1) - r for c, r in TWIN]
    n0 = (p - TWIN[0][0]) / np.linalg.norm(p - TWIN[0][0], axis=-1, keepdims=True)
    n1 = (p - TWIN[1][0]) / np.linalg.norm(p - TWIN[1][0], axis=-1, keepdims=True)
    return np.where((d[0] < d[1])[:, None], n0, n1)


def read_obj(path):
    V, F = [], []
    for line in open(path):
        t = line.split()
        if not t:
            continue
        if t[0] == "v":
            V.append([float(x) for x in t[1:4]])
        elif t[0] == "f":
            F.append([int(x.split("/")[0]) - 1 for x in t[1:4]])
    return np.array(V), np.array(F)


def mesh(name, who, n):
    return read_obj(os.path.join(OUT, f"{name}_{who}{n}.obj"))


def volume(V, F):
    T = V[F]
    return np.einsum("ij,ij->i", T[:, 0], np.cross(T[:, 1], T[:, 2])).sum() / 6


def area(V, F):
    T = V[F]
    return 0.5 * np.linalg.norm(np.cross(T[:, 1] - T[:, 0], T[:, 2] - T[:, 0]), axis=1).sum()


def pct(x, exact):
    return 100 * (x - exact) / exact


# ---- the orthographic painter ----


def camera(view, up):
    """Rows: screen right, screen up, toward the viewer."""
    w = np.asarray(view, float)
    w /= np.linalg.norm(w)
    u = np.cross(up, w)
    u /= np.linalg.norm(u)
    v = np.cross(w, u)
    return np.array([u, v, w])


LIGHT = None


def shade(normals, cam):
    light = cam.T @ np.array([-0.45, 0.6, 0.66])  # upper left, from the viewer side
    light /= np.linalg.norm(light)
    return 0.32 + 0.68 * np.clip(normals @ light, 0, 1)


def draw_mesh(ax, V, F, cam, keep=None, rgb=(0.75, 0.75, 0.75), face_rgb=None, edge=0.25,
              edgecolor=(0, 0, 0, 0.35)):
    """Paints the triangles that face the camera, far to near. `keep` masks
    triangles; `face_rgb` gives one colour per triangle."""
    T = V[F]
    nrm = np.cross(T[:, 1] - T[:, 0], T[:, 2] - T[:, 0])
    nrm /= np.maximum(np.linalg.norm(nrm, axis=1, keepdims=True), 1e-30)
    front = nrm @ cam[2] > 0
    m = front if keep is None else front & keep
    P = T[m] @ cam.T  # screen coordinates and depth
    order = np.argsort(P[:, :, 2].mean(1))
    s = shade(nrm[m], cam)[:, None]
    base = np.tile(np.array(rgb, float), (m.sum(), 1)) if face_rgb is None else face_rgb[m]
    fc = np.clip(base * s, 0, 1)
    pc = PolyCollection(P[order][:, :, :2], facecolors=fc[order], edgecolors=edgecolor,
                        linewidths=edge)
    ax.add_collection(pc)
    return P


def proj(cam, pts):
    return np.asarray(pts) @ cam.T


def set_view(ax, cam, center, half):
    c = proj(cam, center)
    ax.set_xlim(c[0] - half, c[0] + half)
    ax.set_ylim(c[1] - half, c[1] + half)
    ax.set_aspect("equal")
    ax.set_xticks([])
    ax.set_yticks([])


def box_corner(s):
    return BOX_C + BOX_H * np.array(s, float)


def corner_edges(s, length):
    """The three exact box edges that meet at corner s, `length` long."""
    c = box_corner(s)
    return [(c, c - np.eye(3)[k] * s[k] * length) for k in range(3)]


def draw_edges(ax, cam, segs, **kw):
    lc = LineCollection([proj(cam, np.array(sg))[:, :2] for sg in segs], **kw)
    ax.add_collection(lc)


def scalebar(ax, length, label, frac=0.08):
    x0, x1 = ax.get_xlim()
    y0, y1 = ax.get_ylim()
    w = x1 - x0
    xa = x0 + frac * w
    ya = y0 + 0.06 * (y1 - y0)
    ax.plot([xa, xa + length], [ya, ya], color="k", lw=2, solid_capstyle="butt")
    ax.text(xa + length / 2, ya + 0.025 * (y1 - y0), label, ha="center", va="bottom", fontsize=8)


def signed_rgb(fvals, lim):
    """Blue where a triangle's centroid is inside the exact solid (the mesh
    cuts in), red where it is outside, grey on the surface."""
    norm = colors.TwoSlopeNorm(vmin=-lim, vcenter=0, vmax=lim)
    return cm.RdBu_r(norm(fvals))[:, :3], norm


# ---- slicing a mesh with an axis-aligned plane ----


def slice_mesh(V, F, axis, val):
    T = V[F]
    d = T[:, :, axis] - val
    segs = []
    for t, dd in zip(T, d):
        pts = []
        for i in range(3):
            j = (i + 1) % 3
            if (dd[i] < 0) != (dd[j] < 0):
                s = dd[i] / (dd[i] - dd[j])
                pts.append(t[i] + s * (t[j] - t[i]))
        if len(pts) == 2:
            segs.append(pts)
    return np.array(segs)


def point_seg_dist(p, a, b):
    ab = b - a
    t = np.clip(((p - a) * ab).sum(-1) / np.maximum((ab * ab).sum(-1), 1e-30), 0, 1)
    return np.linalg.norm(a + t[:, None] * ab - p, axis=-1)


# =====================================================================
# Figure 1: the notch corner, exact vs Nina vs fidget
# =====================================================================


def corners_in_solid():
    out = []
    for sx in (-1, 1):
        for sy in (-1, 1):
            for sz in (-1, 1):
                s = (sx, sy, sz)
                if notch_f(box_corner(s)[None])[0] <= 1e-9:
                    out.append(s)
    return out


def corner_gap(V, s):
    return np.linalg.norm(V - box_corner(s), axis=1).min()


def corner_view(s):
    s = np.array(s, float)
    # look at the corner from outside, a little off its diagonal so the three
    # faces get three different shades
    view = s + np.array([0.18, 0.31, 0.07]) * s
    up = np.array([0, 0, 1.0]) if abs(view[2]) < 0.9 * np.linalg.norm(view) else np.array([0, 1.0, 0])
    return camera(view, up)


def notch_tri_rgb(V, F, lim):
    cen = V[F].mean(1)
    return signed_rgb(notch_f(cen), lim)


def fig_notch_corner(n, s, half, fname):
    cell = 2 / n
    nv, nf = mesh("notch", "nina", n)
    fv, ff = mesh("notch", "fidget", n)
    cam = corner_view(s)
    c = box_corner(s)
    lim = cell / 2
    fig, axs = plt.subplots(1, 3, figsize=(13.5, 5.2))
    keep = lambda V, F: np.linalg.norm(V[F] - c, axis=2).min(1) < 1.6 * half

    # exact: the three faces that meet at the corner
    ax = axs[0]
    L = 2.2 * half
    faces = []
    sv = np.array(s, float)
    for k in range(3):
        a, b = [j for j in range(3) if j != k]
        ea = -np.eye(3)[a] * sv[a] * L
        eb = -np.eye(3)[b] * sv[b] * L
        faces.append(np.array([c, c + ea, c + ea + eb, c + eb]))
    for q in faces:
        nrm = np.cross(q[1] - q[0], q[3] - q[0])
        nrm /= np.linalg.norm(nrm)
        if nrm @ cam[2] < 0:
            nrm = -nrm
        g = shade(nrm[None], cam)[0]
        ax.add_patch(plt.Polygon(proj(cam, q)[:, :2], closed=True, fc=(0.6 * g, 0.6 * g, 0.6 * g),
                                 ec="none"))
    draw_edges(ax, cam, corner_edges(s, L), colors=EXACT, linewidths=1.6)
    set_view(ax, cam, c, half)
    ax.set_title("exact box corner", fontsize=11)

    rows = [
        ("Nina", nv, nf, NINA),
        ("fidget", fv, ff, FIDGET),
    ]
    for ax, (who, V, F, col) in zip(axs[1:], rows):
        rgb, norm = notch_tri_rgb(V, F, lim)
        draw_mesh(ax, V, F, cam, keep=keep(V, F), face_rgb=rgb, edge=0.5)
        draw_edges(ax, cam, corner_edges(s, L), colors=EXACT, linewidths=1.2, linestyles=(0, (4, 3)))
        set_view(ax, cam, c, half)
        gap = corner_gap(V, s)
        vol = volume(V, F)
        ax.set_title(f"{who}: {len(F)} tris", fontsize=11, color=col)
        ax.text(0.02, 0.98,
                f"nearest vertex to the corner: {gap:.4f}\n({gap / cell:.2f} cell)\n"
                f"whole-solid volume error: {pct(vol, NOTCH_VOL):+.3f}%",
                transform=ax.transAxes, va="top", ha="left", fontsize=9,
                bbox=dict(fc="white", ec="none", alpha=0.85))
        ax.plot(*proj(cam, c)[:2], "o", ms=5, mfc="none", mec=EXACT, mew=1.2)
    for ax in axs:
        scalebar(ax, cell, f"one cell = {cell:g}")
    sm = cm.ScalarMappable(norm=norm, cmap=cm.RdBu_r)
    cb = fig.colorbar(sm, ax=axs[1:], fraction=0.025, pad=0.02)
    cb.set_label("triangle centroid's signed distance\nto the exact surface (blue: inside)",
                 fontsize=8)
    where = ", ".join(f"{x:.2f}" for x in c)
    fig.suptitle(f"notch (box less a ball), n = {n}: the box corner at ({where}), "
                 f"view {2 * half:.3g} wide, true scale. Dashed: the exact edges.", fontsize=11)
    fig.savefig(os.path.join(DOCS, fname), dpi=130, bbox_inches="tight")
    plt.close(fig)


def fig_notch_all_corners(n, half, fname):
    """Every convex corner of the box, both meshers: nothing picked."""
    cell = 2 / n

    def mirrored(who):
        # the mesh of the mirrored solid, mirrored back: V -> -V, and the
        # winding reversed so normals still point out
        V, F = mesh("notchm", who, n)
        return -V, F[:, ::-1]

    meshes = [("Nina", *mesh("notch", "nina", n), NINA),
              ("fidget", *mesh("notch", "fidget", n), FIDGET),
              ("Nina,\nmirror", *mirrored("nina"), NINA),
              ("fidget,\nmirror", *mirrored("fidget"), FIDGET)]
    cs = corners_in_solid()
    fig, axs = plt.subplots(len(meshes), len(cs), figsize=(2.3 * len(cs), 2.6 * len(meshes)))
    for j, s in enumerate(cs):
        cam = corner_view(s)
        c = box_corner(s)
        for i, (who, V, F, col) in enumerate(meshes):
            ax = axs[i, j]
            keep = np.linalg.norm(V[F] - c, axis=2).min(1) < 1.6 * half
            rgb, norm = notch_tri_rgb(V, F, cell / 2)
            draw_mesh(ax, V, F, cam, keep=keep, face_rgb=rgb, edge=0.35)
            draw_edges(ax, cam, corner_edges(s, 2.2 * half), colors=EXACT, linewidths=0.9,
                       linestyles=(0, (3, 2)))
            set_view(ax, cam, c, half)
            gap = corner_gap(V, s)
            ax.set_xlabel(f"gap {gap:.4f}", fontsize=8, color=col)
            if j == 0:
                ax.set_ylabel(who, fontsize=11, color=col)
            if i == 0:
                ax.set_title("(" + ",".join("+" if k > 0 else "−" for k in s) + ")", fontsize=9)
    vols = "; ".join(f"{who.replace(chr(10), ' ')} {volume(V, F):.6f}" for who, V, F, _ in meshes)
    fig.suptitle(f"notch, n = {n}: all {len(cs)} convex box corners (the 8th is cut away by the "
                 f"ball). Each view {2 * half:.3g} wide; gap = nearest mesh vertex to the corner. Blue: triangle centroid inside the exact solid.\n"
                 f"Rows 3-4: the same solid mirrored through the origin, meshed on the same "
                 f"(symmetric) lattice, then mirrored back. Volumes: {vols}.", fontsize=10)
    fig.savefig(os.path.join(DOCS, fname), dpi=120, bbox_inches="tight")
    plt.close(fig)


def volume_budget(V, F, cell):
    """First-order split of the volume error by region: each triangle moves
    the volume by about its area times its centroid's signed distance to the
    exact surface. An estimate, not an exact decomposition."""
    nrm, a = tri_normals(V, F)
    cen = V[F].mean(1)
    fc = notch_f(cen)
    q = np.abs(np.abs(cen - BOX_C) - BOX_H)
    near = (q < cell).sum(1)
    ball = np.abs(np.linalg.norm(cen - CUT_C, axis=1) - CUT_R) < cell
    reg = np.where(ball, 3, np.where(near >= 3, 0, np.where(near == 2, 1, 2)))
    return [(a * fc)[reg == r].sum() for r in range(4)]


BUDGET_REGIONS = ["box corners", "box edges", "flat faces", "ball cut"]


def fig_notch_overview(n, fname):
    cell = 2 / n
    meshes = [("Nina", *mesh("notch", "nina", n), NINA), ("fidget", *mesh("notch", "fidget", n), FIDGET)]
    views = [((1.0, -1.25, 0.8), (0, 0, 1.0)), ((-1.0, 1.1, -0.75), (0, 0, 1.0))]
    fig = plt.figure(figsize=(14, 9.5))
    gs = fig.add_gridspec(2, 3, width_ratios=[1, 1, 0.9])
    for i, (who, V, F, col) in enumerate(meshes):
        rgb, norm = notch_tri_rgb(V, F, cell / 2)
        for j, (view, up) in enumerate(views):
            ax = fig.add_subplot(gs[i, j])
            cam = camera(view, np.array(up))
            draw_mesh(ax, V, F, cam, face_rgb=rgb, edge=0.15, edgecolor=(0, 0, 0, 0.25))
            set_view(ax, cam, BOX_C, 0.85)
            for spine in ax.spines.values():
                spine.set_visible(False)
            if j == 0:
                ax.set_ylabel(f"{who}: volume {volume(V, F):.6f} "
                              f"({pct(volume(V, F), NOTCH_VOL):+.3f}%)", color=col, fontsize=11)
            if i == 0:
                ax.set_title("seen from (" + ", ".join("+" if v > 0 else "−" for v in view) + ")",
                             fontsize=10)
    sm = cm.ScalarMappable(norm=norm, cmap=cm.RdBu_r)
    cb = fig.colorbar(sm, ax=fig.axes, orientation="horizontal", fraction=0.03, pad=0.02, shrink=0.4)
    cb.set_label("triangle centroid's signed distance to the exact surface (blue: inside)",
                 fontsize=9)
    # the budget
    ax = fig.add_subplot(gs[:, 2])
    rc = ["#08306b", "#2171b5", "0.7", "#9e9ac8"]
    rows = []
    for nn in (32, 64):
        for who in ("nina", "fidget"):
            V, F = mesh("notch", who, nn)
            rows.append((f"{'Nina' if who == 'nina' else 'fidget'}, n = {nn}",
                         volume_budget(V, F, 2 / nn), pct(volume(V, F), NOTCH_VOL)))
    for k, (lab, parts, err) in enumerate(rows[::-1]):
        x0 = 0
        for r, v in enumerate(parts):
            w = 100 * v / NOTCH_VOL
            ax.barh(k, w, left=x0, color=rc[r], height=0.6,
                    label=BUDGET_REGIONS[r] if k == 0 else None)
            x0 += w
        ax.text(min(x0, 0) - 0.03, k + 0.38, f"measured {err:+.3f}%", fontsize=8.5, ha="right")
    ax.set_yticks(range(len(rows)), [r[0] for r in rows[::-1]])
    ax.axvline(0, color="k", lw=0.8)
    ax.set_xlim(-1.45, 0.1)
    ax.set_xlabel("volume error, % of exact (first order: Σ area × centroid distance)")
    ax.legend(fontsize=8.5, loc="lower left")
    ax.set_title("where the volume goes, by region\n(within one cell of each feature)", fontsize=10)
    fig.suptitle(f"notch, n = {n}: the whole solid. fidget's blue bands run along the box edges, "
                 f"except the three edges that meet at (−,−,−).", fontsize=11)
    fig.savefig(os.path.join(DOCS, fname), dpi=120, bbox_inches="tight")
    plt.close(fig)


# =====================================================================
# Figure 2: a slice through the box, with zooms on its four corners
# =====================================================================


def fig_notch_slice(n, z, zoom, fname):
    cell = 2 / n
    nv, nf = mesh("notch", "nina", n)
    fv, ff = mesh("notch", "fidget", n)
    Sn = slice_mesh(nv, nf, 2, z)
    Sf = slice_mesh(fv, ff, 2, z)
    lo = BOX_C - BOX_H
    hi = BOX_C + BOX_H
    rect = np.array([[lo[0], lo[1]], [hi[0], lo[1]], [hi[0], hi[1]], [lo[0], hi[1]], [lo[0], lo[1]]])

    def draw(ax, lw):
        ax.plot(rect[:, 0], rect[:, 1], color=EXACT, lw=lw * 1.4, label="exact", zorder=1)
        ax.add_collection(LineCollection(Sf[:, :, :2], colors=FIDGET, linewidths=lw, label="fidget",
                                         zorder=2))
        ax.add_collection(LineCollection(Sn[:, :, :2], colors=NINA, linewidths=lw, label="Nina",
                                         linestyles=(0, (3, 1.5)), zorder=3))

    fig = plt.figure(figsize=(13, 7.4))
    gs = fig.add_gridspec(2, 4, width_ratios=[1, 1, 1, 1], height_ratios=[1, 1])
    big = fig.add_subplot(gs[:, :2])
    draw(big, 1.2)
    big.set_aspect("equal")
    pad = 0.08
    big.set_xlim(lo[0] - pad, hi[0] + pad)
    big.set_ylim(lo[1] - pad, hi[1] + pad)
    big.set_xlabel("x")
    big.set_ylabel("y")
    big.set_title(f"notch sliced at z = {z}, n = {n} (cell {cell:g})", fontsize=11)
    big.legend(handles=[plt.Line2D([], [], color=EXACT, lw=1.6, label="exact"),
                        plt.Line2D([], [], color=NINA, lw=1.2, ls=(0, (3, 1.5)), label="Nina"),
                        plt.Line2D([], [], color=FIDGET, lw=1.2, label="fidget")],
               loc="center", fontsize=9)
    corners = [(-1, 1), (1, 1), (-1, -1), (1, -1)]
    slots = [gs[0, 2], gs[0, 3], gs[1, 2], gs[1, 3]]
    for (sx, sy), slot in zip(corners, slots):
        cx = BOX_C[0] + sx * BOX_H[0]
        cy = BOX_C[1] + sy * BOX_H[1]
        ax = fig.add_subplot(slot)
        draw(ax, 1.6)
        # the lattice, so a reader can see the cell size
        g = np.arange(-1, 1 + 1e-9, cell)
        for t in g:
            ax.axvline(t, color="0.88", lw=0.6, zorder=0)
            ax.axhline(t, color="0.88", lw=0.6, zorder=0)
        ax.set_xlim(cx - zoom * (1.4 if sx > 0 else 0.6), cx + zoom * (0.6 if sx > 0 else 1.4))
        ax.set_ylim(cy - zoom * (1.4 if sy > 0 else 0.6), cy + zoom * (0.6 if sy > 0 else 1.4))
        ax.set_aspect("equal")
        ax.tick_params(labelsize=7)
        p = np.array([cx, cy, z])
        dn = point_seg_dist(p, Sn[:, 0], Sn[:, 1]).min()
        df = point_seg_dist(p, Sf[:, 0], Sf[:, 1]).min()
        ax.set_title(f"corner ({'+' if sx > 0 else '−'}x, {'+' if sy > 0 else '−'}y): "
                     f"exact corner to the slice", fontsize=8.5)
        ax.text(0.97 if sx > 0 else 0.03, 0.97 if sy > 0 else 0.03,
                f"Nina {dn:.4f}\nfidget {df:.4f}\n({df / cell:.2f} cell)",
                transform=ax.transAxes, ha="right" if sx > 0 else "left",
                va="top" if sy > 0 else "bottom", fontsize=8.5,
                bbox=dict(fc="white", ec="none", alpha=0.9))
        big.add_patch(Rectangle(ax.get_xlim()[:1] + ax.get_ylim()[:1], 2 * zoom, 2 * zoom,
                                fill=False, ec="0.4", lw=0.8))
    fig.suptitle("A cross-section through the four vertical box edges. Grey grid in the zooms: "
                 f"the sampling lattice. Zoom width {2 * zoom:g}.", fontsize=10)
    fig.tight_layout()
    fig.savefig(os.path.join(DOCS, fname), dpi=130, bbox_inches="tight")
    plt.close(fig)


# =====================================================================
# Figure 3: volume error at n = 32 and 64
# =====================================================================


def bevel_table(n):
    """Per-edge gap in three slices: the distance from each exact box edge to
    the sliced mesh outline."""
    rows = []
    for who in ("nina", "fidget"):
        V, F = mesh("notch", who, n)
        for axis, val in ((2, -0.2), (0, 0.0), (1, 0.0)):
            S = slice_mesh(V, F, axis, val)
            o = [k for k in range(3) if k != axis]
            for s1 in (-1, 1):
                for s2 in (-1, 1):
                    c = BOX_C.copy()
                    c[axis] = val
                    c[o[0]] += s1 * BOX_H[o[0]]
                    c[o[1]] += s2 * BOX_H[o[1]]
                    if notch_f(c[None])[0] > 1e-9:
                        continue
                    sign = ["", "", ""]
                    sign[o[0]] = "+" if s1 > 0 else "−"
                    sign[o[1]] = "+" if s2 > 0 else "−"
                    label = "edge along " + "xyz"[axis] + " at (" + ",".join(
                        sign[k] + "xyz"[k] if sign[k] else "·" for k in range(3)) + ")"
                    rows.append((who, label, point_seg_dist(c, S[:, 0], S[:, 1]).min()))
    return rows


# =====================================================================
# Figure 4: twin, the pleat
# =====================================================================


def tri_normals(V, F):
    T = V[F]
    nrm = np.cross(T[:, 1] - T[:, 0], T[:, 2] - T[:, 0])
    a = np.linalg.norm(nrm, axis=1)
    return nrm / np.maximum(a[:, None], 1e-30), 0.5 * a


def normal_error_deg(V, F):
    nrm, a = tri_normals(V, F)
    cen = V[F].mean(1)
    ex = twin_normal(cen)
    return np.degrees(np.arccos(np.clip((nrm * ex).sum(1), -1, 1))), a


FOLD_DEG = 135  # a triangle facing more than this far from the exact normal is folded back


def fig_twin(n, fname):
    cell = 2 / n
    meshes = [("Nina", *mesh("twin", "nina", n), NINA), ("fidget", *mesh("twin", "fidget", n), FIDGET)]
    # the patch: on the big ball, facing the camera, away from the seam
    c0, r0 = TWIN[0]
    dirv = np.array([-0.35, -0.75, 0.56])
    dirv /= np.linalg.norm(dirv)
    centre = c0 + r0 * dirv
    cam = camera(dirv, np.array([0, 0, 1.0]))
    half = 4 * cell
    norm = colors.Normalize(0, 20)
    FOLD = "#ff00cc"

    def folds_on_top(ax, V, F, fold, lw):
        P = proj(cam, V[F][fold])
        # only the ones on the camera's side of the ball
        near = (V[F][fold].mean(1) - (TWIN[0][0] + TWIN[1][0]) / 2) @ cam[2] > 0
        ax.add_collection(PolyCollection(P[near][:, :, :2], facecolors=FOLD, edgecolors="k",
                                         linewidths=lw, alpha=0.9, zorder=5))

    fig = plt.figure(figsize=(14, 10))
    gs = fig.add_gridspec(2, 3, height_ratios=[1, 1])
    stats = []
    for i, (who, V, F, col) in enumerate(meshes):
        err, a = normal_error_deg(V, F)
        fold = err > FOLD_DEG
        cosv = np.cos(np.radians(err))
        A = a.sum()
        stats.append((who, col, A, (a * cosv).sum(), (a * (1 - cosv))[~fold].sum(),
                      (a * (1 - cosv))[fold].sum(), fold.sum(), err, a))
        rgb = cm.YlGnBu(0.15 + 0.8 * norm(err))[:, :3]
        ax = fig.add_subplot(gs[0, i])
        draw_mesh(ax, V, F, cam, face_rgb=rgb, edge=0.0, edgecolor="none")
        folds_on_top(ax, V, F, fold, 0.0)
        set_view(ax, cam, (TWIN[0][0] + TWIN[1][0]) / 2, 0.85)
        ax.add_patch(Rectangle(proj(cam, centre)[:2] - half, 2 * half, 2 * half, fill=False, ec="k",
                               lw=1.2))
        ax.set_title(f"{who}: {len(F)} tris, area {A:.4f} ({pct(A, TWIN_AREA):+.2f}%)", color=col,
                     fontsize=11)
        ax.text(0.02, 0.02, f"{fold.sum()} folded triangles in the mesh\n(magenta, drawn on top "
                f"so they show)", transform=ax.transAxes, fontsize=8.5)
        ax = fig.add_subplot(gs[1, i])
        keep = np.linalg.norm(V[F] - centre, axis=2).min(1) < 1.6 * half
        draw_mesh(ax, V, F, cam, keep=keep, face_rgb=rgb, edge=0.5)
        inz = fold & keep
        folds_on_top(ax, V, F, inz, 0.6)
        set_view(ax, cam, centre, half)
        scalebar(ax, cell, f"one cell = {cell:g}")
        ax.set_title(f"{who}, the black box: {2 * half:.3g} wide, {inz.sum()} folded here",
                     fontsize=10, color=col)
    # where the area goes: total = projected + tilt + folds
    ax = fig.add_subplot(gs[0, 2])
    for k, (who, col, A, proj_a, tilt, folds, nf, _, _) in enumerate(stats):
        parts = [(proj_a - TWIN_AREA, "0.6", "projected area − exact"),
                 (tilt, "#7fb3d5", f"tilt, Σ a(1−cos θ), θ ≤ {FOLD_DEG}°"),
                 (folds, FOLD, f"folds, Σ a(1−cos θ), θ > {FOLD_DEG}°")]
        x0 = 0
        for v, c, lab in parts:
            w = 100 * v / TWIN_AREA
            ax.barh(k, w, left=x0 if w >= 0 else x0 + w, color=c, label=lab if k == 0 else None,
                    height=0.55)
            x0 += max(w, 0)
        ax.text(x0 + 0.05, k, f"{100 * (A - TWIN_AREA) / TWIN_AREA:+.2f}%", va="center",
                fontsize=9, color=col)
    ax.set_yticks([0, 1], [s[0] for s in stats])
    ax.set_xlabel("area error, % of the exact area")
    ax.set_xlim(-0.1, 3.8)
    ax.axvline(0, color="k", lw=0.8)
    ax.legend(fontsize=8, loc="lower right")
    ax.set_title("where fidget's extra area comes from", fontsize=10)
    ax = fig.add_subplot(gs[1, 2])
    bins = np.linspace(0, 180, 73)
    for who, col, A, _, _, _, _, err, a in stats:
        ax.hist(err, bins=bins, weights=a / TWIN_AREA * 100, histtype="step", color=col, lw=1.6,
                label=who)
    ax.axvspan(FOLD_DEG, 180, color=FOLD, alpha=0.12)
    ax.set_yscale("log")
    ax.set_xlabel("angle θ between triangle normal and exact sphere normal (°)")
    ax.set_ylabel("% of the exact area (log)")
    ax.legend(fontsize=9)
    ax.set_title("area by normal error (log): fidget's folds sit near 180°", fontsize=10)
    sm = cm.ScalarMappable(norm=norm, cmap=colors.LinearSegmentedColormap.from_list(
        "c", cm.YlGnBu(np.linspace(0.15, 0.95, 64))))
    cb = fig.colorbar(sm, ax=fig.axes[:4], orientation="horizontal", fraction=0.03, pad=0.03,
                      shrink=0.5, extend="max")
    cb.set_label("normal error θ (°)", fontsize=9)
    fig.suptitle(f"twin (two balls), n = {n}: exact area {TWIN_AREA}. Triangles coloured by the "
                 f"angle between their normal and the exact sphere normal.", fontsize=11)
    fig.savefig(os.path.join(DOCS, fname), dpi=120, bbox_inches="tight")
    plt.close(fig)
    return stats


def main():
    for n in (32, 64):
        nv, nf = mesh("notch", "nina", n)
        fv, ff = mesh("notch", "fidget", n)
        print(f"notch n={n}: nina vol {volume(nv, nf):.6f} ({pct(volume(nv, nf), NOTCH_VOL):+.4f}%), "
              f"fidget vol {volume(fv, ff):.6f} ({pct(volume(fv, ff), NOTCH_VOL):+.4f}%)")
        for s in corners_in_solid():
            print(f"  corner {s}: nina gap {corner_gap(nv, s):.4f}, fidget gap {corner_gap(fv, s):.4f}")
        for who, label, d in bevel_table(n):
            print(f"  {who:6s} {label}: {d:.4f}")
        tv, tf = mesh("twin", "nina", n)
        gv, gf = mesh("twin", "fidget", n)
        for who, V, F in (("nina", tv, tf), ("fidget", gv, gf)):
            err, a = normal_error_deg(V, F)
            print(f"twin n={n} {who}: area {area(V, F):.4f} ({pct(area(V, F), TWIN_AREA):+.3f}%), "
                  f"vol {volume(V, F):.6f} ({pct(volume(V, F), TWIN_VOL):+.3f}%), "
                  f"mean normal error {np.average(err, weights=a):.2f} deg")
    worst = max(corners_in_solid(), key=lambda s: corner_gap(mesh("notch", "fidget", 64)[0], s))
    fig_notch_corner(64, worst, 0.075, "notch-corner-64.png")
    fig_notch_corner(32, worst, 0.15, "notch-corner-32.png")
    fig_notch_all_corners(64, 0.075, "notch-all-corners-64.png")
    fig_notch_slice(64, -0.2, 0.06, "notch-slice-64.png")
    fig_notch_overview(64, "notch-overview-64.png")
    for nn in (32, 64):
        for who in ("nina", "fidget"):
            V, F = mesh("notch", who, nn)
            b = volume_budget(V, F, 2 / nn)
            print(f"notch n={nn} {who} first-order volume budget: " + ", ".join(
                f"{r} {100 * v / NOTCH_VOL:+.4f}%" for r, v in zip(BUDGET_REGIONS, b)))
    fig_twin(64, "twin-normals-64.png")


if __name__ == "__main__":
    main()
