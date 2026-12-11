//! Compact key overlay. The README is the long form.

pub fn overlay() -> String {
    let paint = if cfg!(feature = "voice") {
        "paint    click chips  hold V talk    ,/. brush    -/= size"
    } else {
        "paint    click chips                 ,/. brush    -/= size"
    };
    format!(
        "\
pens     1/2 pens     3/4 layers     Tab type     Esc draw
{paint}
         ; erase      O layer        K mask       ' new        drop/⌘V pic
         W move       click layers / picker
run      Space run    R rerun        E/Shift+E ex L/Shift+L list
ocr      Q read burst ⇧Q layer      ⇧drag lasso  Enter accept  X drop
debug    S step       G FAIL         Shift+G step D dataflow
nav      J jump       Shift+J caller C callers    B blob
fn       Y yank fn    Shift+Y copy   A select fn  Shift+B restore
hash     H hash       Shift+H one    I/Shift+I items  P walk ⇧P resolve-all
store    N namespace  Shift+N one    U unbind     M workspace  Shift+M prune
page     [ ] pages    Z undo         X clear      / find ⇧⏎ ⌘/
view     0 fit        T counts       ⌘S save      ⌘K snap     F2 list
         ⌘E .mim      ⌘⇧\\ match     ⌘+/- type    ⌘0 reset    F1 / ? keys"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_names_the_verbs() {
        let t = overlay();
        assert!(t.contains("Space run"), "{t}");
        assert!(t.contains("Shift+H"), "{t}");
        assert!(t.contains("dataflow"), "{t}");
        assert!(t.contains("Shift+E"), "{t}");
        assert!(t.contains("L/Shift+L"), "{t}");
        assert!(t.contains("U unbind"), "{t}");
        assert!(t.contains("Shift+N"), "{t}");
        assert!(t.contains("match"), "{t}");
        assert!(t.contains("0 fit"), "{t}");
        assert!(t.contains("⌘+/- type"), "{t}");
        assert!(t.contains("⌘S save"), "{t}");
        assert!(t.contains("⌘E .mim"), "{t}");
        assert!(t.contains("⌘K snap"), "{t}");
        assert!(t.contains("F2 list"), "{t}");
        assert!(t.contains("⌘/"), "{t}");
        assert!(t.contains("T counts"), "{t}");
        assert!(t.contains("erase"), "{t}");
        assert!(t.contains("W move"), "{t}");
        assert_eq!(t.contains("hold V talk"), cfg!(feature = "voice"), "{t}");
        assert!(t.contains("⌘+/- type"), "{t}");
    }
}
