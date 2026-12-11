//! A page's own type always shadows a host library type of the same name,
//! at any byte offset. `host.mim` declares `enum Img` and `struct VaryAt`;
//! reading order once compared a page offset with the library file's
//! offsets, so a page `Img` used past the library's `Img` offset resolved
//! to the library type ("expected [Img] but found [Img]").
// r[verify lina.decl.source-order]

use literate_eval::run_source;

const HOST_MIM: &str = include_str!("../../src/host.lina");

fn sweep(name: &str, decl: &str, body: &str) {
    let lib_at = HOST_MIM.find(name).unwrap_or_else(|| panic!("host.mim declares {name}"));
    let lo = lib_at.saturating_sub(200);
    for pad in (lo..lib_at + 200).step_by(11) {
        let src = format!("//{}\n{decl}\n{body}\n", "a".repeat(pad));
        let report = run_source(&src);
        assert!(
            report.compile_error.is_none(),
            "{name}, pad {pad} (library decl at {lib_at}): {:?}",
            report.compile_error
        );
    }
}

#[test]
fn a_page_img_shadows_the_library_img_at_any_offset() {
    sweep(
        "enum Img",
        "enum Img { Dot { x: px↔ }, Group { children: [Img] } }",
        "fn dot(x: px↔) -> Img { Img::Dot { x } }\nfn bed() -> [Img] { [] }\nfn sprout() -> [Img] { [dot(1.0px)] }",
    );
}

#[test]
fn a_page_varyat_shadows_the_library_varyat_at_any_offset() {
    sweep(
        "struct VaryAt",
        "struct VaryAt { n: int }",
        "fn make() -> VaryAt { VaryAt { n: 1 } }\nfn read(v: VaryAt) -> int { v.n }\nlet k = read(make());",
    );
}
