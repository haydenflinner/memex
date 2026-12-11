// Which embedded faces actually carry a glyph? cmap via ttf-parser.
fn main() {
    let cps: Vec<char> = std::env::args()
        .skip(1)
        .filter_map(|s| s.chars().next())
        .collect();
    for f in [
        "fonts/LibertinusSerif-Regular.otf",
        "fonts/LibertinusSerif-Bold.otf",
        "fonts/NewCMMath-Regular.otf",
        "fonts/DejaVuSansMono.ttf",
        "fonts/DejaVuSansMono-Bold.ttf",
    ] {
        let bytes = std::fs::read(f).unwrap();
        let face = ttf_parser::Face::parse(&bytes, 0).unwrap();
        let hits: Vec<String> = cps
            .iter()
            .map(|&c| format!("{}:{}", c, face.glyph_index(c).is_some()))
            .collect();
        println!("{f:45} {}", hits.join(" "));
    }
}
