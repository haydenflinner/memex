//! Font book construction: an embedded subset (the faces prose markup can
//! actually hit) plus a runtime-injected tail. A host can push the rest
//! of the typst-assets set in after startup instead of shipping a second
//! binary. With no system fonts on wasm, an uninstalled family is the
//! tofu case; within a family, typst degrades weight/style. Never glyphs.
//! Native builds additionally index system fonts lazily, the same way
//! typst-kit's `FontSearcher` did.

#[cfg(not(target_arch = "wasm32"))]
use std::cell::Cell;
use std::cell::RefCell;
#[cfg(not(target_arch = "wasm32"))]
use std::sync::OnceLock;

use typst::foundations::Bytes;
#[cfg(not(target_arch = "wasm32"))]
use typst::text::FontInfo;
use typst::text::{Font, FontBook};

/// The faces `wrap_document`'s defaults can select: Libertinus Serif is
/// typst's body family (all four styles, `*bold*`, `_italic_`, `_*both*_`
/// all resolve), NewCM Math backs `$…$` (regular + `bold()`), DejaVu Sans
/// Mono backs `` `raw` `` (regular + bold). The rest of typst-assets.
/// NewCM10 text, semibold serif, mono obliques, math Book, ~4.3MB, rides
/// in through `inject_font` on demand instead of the binary.
static EMBEDDED: &[&[u8]] = &[
    include_bytes!("../fonts/LibertinusSerif-Regular.otf"),
    include_bytes!("../fonts/LibertinusSerif-Bold.otf"),
    include_bytes!("../fonts/LibertinusSerif-Italic.otf"),
    include_bytes!("../fonts/LibertinusSerif-BoldItalic.otf"),
    include_bytes!("../fonts/NewCMMath-Regular.otf"),
    include_bytes!("../fonts/NewCMMath-Bold.otf"),
    include_bytes!("../fonts/DejaVuSansMono.ttf"),
    include_bytes!("../fonts/DejaVuSansMono-Bold.ttf"),
];

/// One font face: embedded/injected bytes parse eagerly (the data is
/// already in-process), system faces parse on first use.
enum Face {
    Ready(Font),
    #[cfg(not(target_arch = "wasm32"))]
    Path(std::path::PathBuf, u32, OnceLock<Option<Font>>),
}

impl Face {
    fn get(&self) -> Option<Font> {
        match self {
            Face::Ready(f) => Some(f.clone()),
            #[cfg(not(target_arch = "wasm32"))]
            Face::Path(path, index, slot) => slot
                .get_or_init(|| {
                    std::fs::read(path)
                        .ok()
                        .and_then(|b| Font::iter(Bytes::new(b)).nth(*index as usize))
                })
                .clone(),
        }
    }
}

/// What typst-kit's `Fonts` was for us: a `FontBook` index over faces,
/// `Font` clones are refcounted and cheap.
pub(crate) struct FontSet {
    pub(crate) book: FontBook,
    faces: Vec<Face>,
}

impl FontSet {
    pub(crate) fn get(&self, index: usize) -> Option<Font> {
        self.faces.get(index)?.get()
    }
}

thread_local! {
    /// Host-injected font blobs; the generation bumps on every push so a
    /// live `Typesetter` knows its snapshot is stale and rebuilds.
    static INJECTED: RefCell<(u64, Vec<Vec<u8>>)> = const { RefCell::new((0, Vec::new())) };
}

/// Register a host-supplied font blob (TTF/OTF/TTC); returns the number of
/// faces it carried, 0 when nothing parsed. Typesetters built after this
/// call (and existing ones on their next render) see the faces.
pub fn inject_font(data: Vec<u8>) -> usize {
    let faces = Font::iter(Bytes::new(data.clone())).count();
    if faces > 0 {
        INJECTED.with(|i| {
            let mut i = i.borrow_mut();
            i.1.push(data);
            i.0 += 1;
        });
    }
    faces
}

#[cfg(not(target_arch = "wasm32"))]
thread_local! {
    /// Whether `build` indexes the fonts installed on this machine.
    static SYSTEM_FONTS: Cell<bool> = const { Cell::new(true) };
}

/// Turn the system font search on or off for this thread. With it off a
/// document sees the embedded faces and the injected ones only, so the
/// output does not depend on the machine (`typst compile
/// --ignore-system-fonts`). Call it before `Typesetter::new`.
#[cfg(not(target_arch = "wasm32"))]
pub fn set_system_fonts(on: bool) {
    SYSTEM_FONTS.with(|s| s.set(on));
}

/// The injection generation a `Typesetter` compares against.
pub(crate) fn generation() -> u64 {
    INJECTED.with(|i| i.borrow().0)
}

/// The full set: system faces (native, lazy) → embedded subset → injected
/// — system first keeps the typst-kit priority order — plus the
/// generation this build answered for.
pub(crate) fn build() -> (FontSet, u64) {
    let (injected, gen) = INJECTED.with(|i| {
        let i = i.borrow();
        (i.1.clone(), i.0)
    });
    let mut set = FontSet {
        book: FontBook::new(),
        faces: Vec::new(),
    };
    #[cfg(not(target_arch = "wasm32"))]
    {
        let mut db = fontdb::Database::new();
        if SYSTEM_FONTS.with(|s| s.get()) {
            db.load_system_fonts();
        }
        for f in db.faces() {
            let path = match &f.source {
                fontdb::Source::File(p) | fontdb::Source::SharedFile(p, _) => p,
                fontdb::Source::Binary(_) => continue,
            };
            let Some(info) = db.with_face_data(f.id, FontInfo::new).flatten() else {
                continue;
            };
            set.book.push(info);
            set.faces
                .push(Face::Path(path.clone(), f.index, OnceLock::new()));
        }
    }
    // `Bytes::new` wants owned or `'static`, embedded slices are static,
    // injected blobs clone the Vec under the Arc.
    for data in EMBEDDED.iter().copied() {
        for font in Font::iter(Bytes::new(data)) {
            set.book.push(font.info().clone());
            set.faces.push(Face::Ready(font));
        }
    }
    for data in &injected {
        for font in Font::iter(Bytes::new(data.clone())) {
            set.book.push(font.info().clone());
            set.faces.push(Face::Ready(font));
        }
    }
    (set, gen)
}
