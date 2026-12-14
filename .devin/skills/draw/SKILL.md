---
name: draw
description: Draw on a Nina page — ink strokes through memex_draw, vector scenes through Mimas code cards (live*/show_* fns, the `use "img"` Img tree), and sprite cards. Use for sketching, illustration, annotation, game art, or any task that ends with "look at it, then fix it." Triggers: draw, sketch, ink, illustrate, sprite, paint on the page, diagram.
---

# Draw on a Nina page

A page is one A4 sheet in page-plane units — portrait 1654×2339 (landscape
2339×1654, phone 1080×2340). **Sheet space is y-down**: x grows right, y
grows down, and card `x`/`y` from `memex_read` is the same frame as ink points.

Two ways to put marks down, and they compose: ink strokes (raster, in the
document, what a pen would leave) and Mimas scenes (vector prims a code card
emits — they draw *under* the ink, like a printed guide layer). Use scenes
for anything precise — curves, shapes, text, anything you'd want to tweak by
editing numbers. Use ink for painterly marks and for drawing over/into
another card's art.

## The loop

1. **Look.** `memex_read` for the cards and their rects; `memex_see` `op:
   snapshot` returns a PNG — actually open it and look, don't guess.
2. **Change.** `memex_draw` for ink, `memex_edit` for a code card's scene.
3. **Check.** Snapshot again after every pass. For code, compile before it
   lands: `memex_run` `op: checksrc` compiles arbitrary `src` with `use`
   lines resolving against the workspace; `op: live` returns the page's
   emitted scenes as JSON when you need the machine-readable list.
4. **Undo freely.** `memex_edit` `op: undo` — ink and card edits are document
   edits: undoable, synced, and the user sees them land live.

Keep snapshots cheap: one look per pass, not one per stroke.

## Ink: `memex_draw`

`strokes` is a list of polylines, each a list of `[x, y]` page-plane points.
One call can hold many strokes — batch related marks. `color` is `#rrggbb`
(six hex digits only), `erase: true` rubs out instead of painting.

- Every point is pushed at fixed pressure 0.5 — **no per-point pressure**.
  Line weight comes from the brush and `size`, not from your gesture data.
- `size` is the darkly brush-size knob, *not* pixels: the dab is about
  `size`×512 px on the sheet. The pen's default is 0.05 (≈26 px). The
  bridge clamps to 0.01–4 — pass `size: 3` meaning 3 px and you paint a
  ~1536 px blob that covers the neighbourhood. Fine lines are `size`
  0.02–0.06 (≈10–30 px).
- Strokes always land on the `canvas` ink layer (or the first layer if the
  page predates it) with the pen's current brush — you can't pick a brush
  or a layer per call. If the drawing needs layers or another brush, see
  the `__lit` escape hatch below.
- Points land ~8 ms apart; give a stroke enough points to bend (a dozen
  for a curve, not three corners).

### Stroke decomposition

One giant polyline reads as a plotted shape, not a drawing. Build a contour
like a hand would:

- Several short strokes beat one long one. Lift between strokes; close a
  contour where another shape covers the join and run a little past it.
- A straight line wants a slight bow — offset interior points a few units
  off the chord, less at the ends.
- Vary width stroke to stroke (separate `memex_draw` calls with different
  `size`), heavier on the shadow side and the silhouette, lighter inside.
- Resample long paths to ~8–16 points with uneven spacing (closer where the
  curvature is high). Overlapping back-to-front order is free — later
  strokes paint over earlier ones.

## Vector scenes: a `live` fn on a code card

A code card whose program defines `fn live() -> [Img]` (or `live_*`, or
`show_*`) draws its return value as vector prims beside the card — the
page's procedural layer. `use "img";` splices the `Img` enum, shorthand
constructors (`rect`, `ellipse`, `line`, `dashed`, `text`, `ctext`, `group`,
`pose`) and the `Draw` pact. A `let` binding whose value has a `draw`
method also shows its picture.

```lina
use "img";

/// a dusk band over the town sketch
fn live_scene() -> [Img] {
    [
        rect(60.0px, 40.0px, 640.0px, 560.0px, "#1a2030"),
        ellipse(80.0px, 480.0px, 220.0px, 80.0px, "#3d4e6e"),
        Img::Path {
            points = [(100.0px, 500.0px), (300.0px, 420.0px), (560.0px, 510.0px)],
            closed = true, fill = "#242b3a", stroke = "#0d1117", stroke_w = 2.0px,
        },
    ]
}
```

- **Scene space is y-up**: the origin is the picture's own lower-left, a
  `Rect`'s `y` is its *lower* edge, `+y` rises — the opposite of ink's
  y-down. The host anchors the picture beside its card; a `show_*` output
  lands right of the fn that makes it.
- Kinds: `Rect`, `Ellipse`, `Line`, `Arrow` (`head` = arrowhead length),
  `Path` (`points: [(px↔, px↕)]`, `closed` for a polygon), `Dashed`,
  `Text`, `Ctext` (centred), `Prose` (Typst markup, `w` wraps), `Math`
  (one Typst equation), `Sprite`/`Tile` (baked card art),
  `Group`/`Pose` (`at`/`spin`/`zoom`
  transform for children), `Poke` (a hit region for livelits — skip it
  for static art).
- `fill`/`stroke` take `"#rgb"`, `"#rrggbb"`, `"#rrggbbaa"`, `[r,g,b,(a)]`
  (0–1 floats, or 0–255 if any channel is > 1), `0xrrggbb`, or a `Color`
  value (`Color::hex("#f80")!`). `""`/`null` means none — and an
  unparseable color string silently draws nothing, so `"red"` is a
  no-fill, not a red fill.
- `Spline::new(knots, closed)!` solves a smooth curve through plain `Vec2`
  knots; `s.pts(n)` returns `[(px↔, px↕)]` ready for `Img::Path` — use it
  instead of hand-plotting Bezier points. `s.at(t)`/`s.len()` place things
  along the arc; `s.value_at(x)` eases between knots authored as x→y pairs.
- `game::bounds(node)` measures a scene's `[x, y, w, h]` — useful to lay
  out neighbours that must not overlap.
- Edit-and-iterate is the point: the scene redraws when the card's source
  changes, so tweak the numbers and snapshot again.

### Dims — the traps that bite

- A bare `3.0` into a `px`/`px↔`/`px↕` field is a **compile error** —
  literals do not adopt. Write `3.0px`, or `v * 1.0px` at the boundary;
  strip with `q.to(1px)`.
- `px↔` and `px↕` never mix: x takes `px↔`, y takes `px↕`. An untagged
  `1.0px` adopts an axis slot (`x = 1.0px` works).
- A list holds one dim — `[q.0, q.1]` on a `(px↔, px↕)` fails. Points are
  tuples `(x, y)`, indexed `.0`/`.1` or `.x`/`.y`; `let (a, b) = p`
  destructures.
- `index` and `rad` interconvert with plain numbers freely (`i += 1`,
  `theta + 2.0`). Rust `f64` params strip dims — only `px`-typed params
  enforce.
- Struct literals use field shorthand: `Img::Group { at = (x, y), children }`,
  and `at` is a tuple, never a list.

## Sprite cards: art the code can reuse

A `sprite` card's first line is a name and its rect captures whatever
renders inside it — ink and live prims — as a bitmap. `grid CxR` on a line
under the name makes a sprite sheet, sliced row-major into frames;
`game::sprite("hero")`, `"hero#3"`, or `"hero#1x2"` (col,row) draws one,
and `page.hero.frame(i)` is the same ref inside the handle. `Img::Sprite`
places it in a scene; `Img::Tile` repeats it. A name resolves most-
explicit-first: a `sprite`/`image`/`plate` card, then a `live_<name>` fn,
then a page named it — `page.hero` beats the string because a typo is a
compile error, not a silent no-draw. Workflow: `memex_edit` `op: insert` a
`sprite` card at x/y, draw inside its rect (ink or a scene), and the bake
follows the next render. This is how a one-off sketch becomes an asset a
game or scene reuses.

## The craft, briefly

Decide before you draw — a weak picture is short of decisions, not marks:

1. One focal point, one sentence on what the picture is for.
2. One main light: where it is, its size (soft vs hard shadow edges),
   its colour.
3. A value plan in three or four flat values: which one covers most of the
   sheet, and how many steps separate lit planes from the same plane in
   shadow — keep the gap constant. Nothing in shadow may be as light as
   anything lit.
4. Silhouettes: every mass should read filled solid black. Irregular
   outlines that belong to the thing, not circles and boxes.
5. Big masses first as flat values, then light and shadow shapes, then
   detail — detail and contrast peak at the focus and fall off.
6. Mix sharp, soft and lost edges; uniformly crisp edges scream
   typed-in coordinates.

After a pass, snapshot and judge it in this order: do the masses read in
grey? is the light-shadow gap constant? do silhouettes hold? does detail
peak at the focus? is there a mix of edges? one strong accent?

## Pitfalls

- **Two y conventions.** Ink and `memex_read` rects are y-down; `Img` scenes
  and game code are y-up — and a scene's space is its own picture rect
  anchored beside its card, not the sheet's frame. Don't transcribe a point
  between them by formula; keep each drawing in one space and check the
  landing spot with a snapshot.
- **`memex_draw` `size` is brush units, not px.** The dab is about
  `size`×512 px, clamped to 0.01–4. A small `size` gives a fine line —
  0.02–0.06 reads as pen or pencil. `size` ≥ 0.5 is a ~256+ px blob,
  almost never what you want.
- **Pressure is fixed.** Ink points carry 0.5 — taper and weight come from
  stroke decomposition and `size`, not gesture.
- **No brush or layer choice.** `memex_draw` uses the pen's current brush on
  the `canvas` layer. The `__lit` handle (see the chrome-repl skill) is the
  escape hatch: `__lit.doc.page.beginStroke(layer, r,g,b,a, size, brush,
  erase, style)` + `pushPoint`/`endStroke` + `__lit.doc.dirty()` drives any
  layer and any darkly brush name (`'Pencil'`, `'Charcoal'`,
  `'Smooth Watercolor'`, `'Smudge'`, …) directly.
- **The layer may carry a transform.** Ink points are page-plane coords
  un-transformed into the `canvas` layer's space (`layerXf`); if the user
  moved or scaled that layer, your points land where the layer puts them —
  not where the page rect says. `__lit.doc.layerXf('canvas')` reads it.
- **Scenes draw under ink.** Live prims sit below the ink layers — a scene
  can't paint over a stroke; erase or move the ink instead.
- **Check before you land code.** `checksrc` catches the dims errors a
  page write would surface as a broken card; write the card after it
  compiles clean.
- **It's live and shared.** Strokes and edits broadcast to collaborators
  as you make them — draft in a scratch page (`memex_nav` `op: goto` with
  `create: true`) when the page isn't yours to scribble on, then move or
  redraw the result.
