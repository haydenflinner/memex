# typst-render 0.15.1, Nina patch

The published crate (crates.io, Apache-2.0, https://github.com/typst/typst),
with one change: `src/image.rs` no longer renders PDF images. Its
`ImageKind::Pdf` branch is a stub, and the `hayro` dependencies are gone
from `Cargo.toml`. A PDF image still lays out at its size; it draws
nothing.

Why: Nina's prose cards do not use PDF images, and hayro with its
renderer, font stack and base fonts was about 1.8 MB of the typeset wasm.
See docs/devlog/typst-015-qa-2026-11-22.md (🔒/typst-015-qa part 3).

On a Typst upgrade: copy the new published crate here, apply the same
stub to `src/image.rs`, drop the hayro entries from `Cargo.toml`, and
rerun `tools/typst-qa` to check the corpus.
