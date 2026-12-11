//! Round-trip: a page out to a PDF and its own source back, byte for
//! byte (r[verify pdf.export]). The committed fixture under
//! `tests/fixtures/` is a real exported PDF — importing it proves the
//! corpus copy of a round trip still reads.

use literate_pdf::{
    Bundle, Card, Dep, MediaBlob, Tier, dep_tree, include_names, payload_bytes, read_bundle,
    read_payload, write_pdf,
};
use lopdf::dictionary;

const SAMPLE: &str = "// sample-page — a page small enough to read at a glance\nuse \"pdf-dep\";\n\nlet x = 41\nx + 1\n";

fn sample_bundle() -> Bundle {
    Bundle {
        name: "sample-page".into(),
        source: SAMPLE.into(),
        ..Bundle::default()
    }
}

/// `nina-pdf export` then `import`: the source comes back unchanged
/// (r[verify pdf.export]).
#[test]
fn roundtrip_source_byte_stable() {
    let pdf = write_pdf(&sample_bundle(), Tier::Text).unwrap();
    let back = read_bundle(&pdf).unwrap();
    assert_eq!(back.source, SAMPLE);
    assert_eq!(back.name, "sample-page");
}

/// The same file a reader opens carries the machine payload under
/// `/Names → /EmbeddedFiles` (r[verify pdf.embed]).
#[test]
fn payload_rides_embedded_files() {
    let pdf = write_pdf(&sample_bundle(), Tier::Text).unwrap();
    let v = read_payload(&pdf).unwrap();
    assert_eq!(v["kind"], "nina-page");
    assert_eq!(v["version"], 1);
    assert_eq!(v["name"], "sample-page");
    assert_eq!(v["source"], SAMPLE);
    // `text` pays for no section beyond the source.
    assert!(v.get("cards").is_none());
    assert!(v.get("media").is_none());
    assert!(v.get("deps").is_none());
}

/// A PDF with no `nina-page.json` is an error, never a guess
/// (r[verify pdf.embed]).
#[test]
fn no_payload_is_an_error() {
    let mut doc = lopdf::Document::with_version("1.5");
    let pages = doc.add_object(lopdf::dictionary! {
        "Type" => "Pages", "Kids" => Vec::<lopdf::Object>::new(), "Count" => 0,
    });
    let catalog = doc.add_object(lopdf::dictionary! {
        "Type" => "Catalog", "Pages" => pages,
    });
    doc.trailer.set("Root", catalog);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    let e = payload_bytes(&bytes).unwrap_err().to_string();
    assert!(e.contains("lopdf") || e.contains("pdf") || e.contains("Names"), "{e}");
}

/// Each tier pays for its own section and nothing above it
/// (r[verify pdf.tiers]).
#[test]
fn tiers_gate_sections() {
    let mut b = sample_bundle();
    b.cards = vec![Card {
        id: "c1".into(),
        kind: "code".into(),
        text: "let a = 1".into(),
    }];
    b.media = vec![MediaBlob {
        hash: "ab".repeat(32),
        bytes: b"pixels".to_vec(),
    }];
    b.deps = vec![Dep {
        name: "pdf-dep".into(),
        source: "let dep = 1".into(),
        deps: vec![],
    }];

    let at = |t: Tier| read_payload(&write_pdf(&b, t).unwrap()).unwrap();

    let text = at(Tier::Text);
    assert!(text.get("cards").is_none() && text.get("media").is_none() && text.get("deps").is_none());

    let cards = at(Tier::Cards);
    assert!(cards.get("cards").is_some());
    assert!(cards.get("media").is_none() && cards.get("deps").is_none());

    let media = at(Tier::Media);
    assert!(media.get("cards").is_some() && media.get("media").is_some());
    assert!(media.get("deps").is_none());

    let deps = at(Tier::Deps);
    assert!(deps.get("cards").is_some() && deps.get("media").is_some() && deps.get("deps").is_some());
}

/// `cards` keeps each card's id, kind and text
/// (r[verify pdf.cards]).
#[test]
fn cards_roundtrip() {
    let mut b = sample_bundle();
    b.cards = vec![
        Card { id: "a1".into(), kind: "md".into(), text: "hello".into() },
        Card { id: "b2".into(), kind: "code".into(), text: "let z = 2".into() },
    ];
    let back = read_bundle(&write_pdf(&b, Tier::Cards).unwrap()).unwrap();
    assert_eq!(back.cards, b.cards);
}

/// `media` carries the blob bytes the page names
/// (r[verify pdf.media]).
#[test]
fn media_roundtrip() {
    let mut b = sample_bundle();
    b.media = vec![MediaBlob {
        hash: "cd".repeat(32),
        bytes: vec![0, 1, 2, 250, 251, 255],
    }];
    let back = read_bundle(&write_pdf(&b, Tier::Media).unwrap()).unwrap();
    assert_eq!(back.media, b.media);
}

/// `use "…";` names a dep; comments, prose islands and mid-line uses
/// do not (r[verify pdf.deps]).
#[test]
fn include_names_grammar() {
    let src = "use \"a\";\nuse \"b\"; // trailing comment is fine\nuse \"c\"; let x = 1\n// use \"d\";\n```\nuse \"e\";\n```\nuse \"f\" extra\n";
    assert_eq!(include_names(src), vec!["a", "b"]);
    assert_eq!(include_names("use \"kit\";\nembed \"slide\";\n"), vec!["kit", "slide"]);
}

/// The dep tree walks `use`s depth-first, reports the unresolvable,
/// and cuts cycles (r[verify pdf.deps]).
#[test]
fn dep_tree_walks_and_reports() {
    let pages: &[(&str, &str)] = &[
        ("kid", "use \"grand\";\nlet k = 1"),
        ("grand", "use \"kid\";\nlet g = 1"), // cycle back to kid
    ];
    let mut resolve = |n: &str| {
        pages
            .iter()
            .find(|(name, _)| *name == n)
            .map(|(_, src)| src.to_string())
    };
    let mut missing = Vec::new();
    let deps = dep_tree(
        "use \"kid\";\nuse \"gone\";\nlet root = 0",
        "root",
        &mut resolve,
        &mut missing,
    );
    assert_eq!(deps.len(), 1);
    assert_eq!(deps[0].name, "kid");
    assert_eq!(deps[0].deps.len(), 1);
    assert_eq!(deps[0].deps[0].name, "grand");
    // grand's own `use "kid"` revisits — cut, not infinite.
    assert!(deps[0].deps[0].deps.is_empty());
    assert_eq!(missing, vec!["gone"]);
}

/// The fixture committed beside this test is a real `nina-pdf export`
/// output — re-importing it must recover its page
/// (r[verify pdf.export]).
#[test]
fn committed_fixture_roundtrips() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let pdf = std::fs::read(dir.join("sample-page.pdf")).unwrap();
    let want = std::fs::read_to_string(dir.join("sample-page.lina")).unwrap();
    let back = read_bundle(&pdf).unwrap();
    assert_eq!(back.name, "sample-page");
    assert_eq!(back.source, want);
}
