//! How much an embedded sample costs the page document: base64-in-Text
//! versus one Binary value. `cargo run --release -p literate-page
//! --example media_cost [kb] [count]`
use loro::{ExportMode, LoroDoc, LoroMap, LoroText, LoroValue};
use std::time::Instant;

fn main() {
    let mut args = std::env::args().skip(1);
    let kb: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(200);
    let count: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(15);
    let raw: Vec<u8> = (0..kb * 1024)
        .map(|i| (i * 2654435761usize >> 13) as u8)
        .collect();
    // base64's length and alphabet, the cost is per character, not per value
    const ALPHA: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b64: String = (0..raw.len().div_ceil(3) * 4)
        .map(|i| ALPHA[raw[i * 3 / 4 % raw.len()] as usize % 64] as char)
        .collect();
    println!("{count} samples × {kb}KB ({} base64 chars each)", b64.len());

    for mode in ["text", "binary"] {
        let doc = LoroDoc::new();
        let cards = doc.get_map("cards");
        let t = Instant::now();
        for i in 0..count {
            let card = cards
                .insert_container(&format!("c{i}"), LoroMap::new())
                .unwrap();
            let text = card.insert_container("text", LoroText::new()).unwrap();
            if mode == "text" {
                text.splice(0, 0, &format!("s{i}\nsample audio/wav {b64}\n"))
                    .unwrap();
            } else {
                text.splice(0, 0, &format!("s{i}\nsample audio/wav blob\n"))
                    .unwrap();
                card.insert("blob", LoroValue::Binary(raw.clone().into()))
                    .unwrap();
            }
        }
        let write = t.elapsed();
        let t = Instant::now();
        let bytes = doc.export(ExportMode::Snapshot).unwrap();
        let save = t.elapsed();
        let t = Instant::now();
        LoroDoc::new().import(&bytes).unwrap();
        let load = t.elapsed();
        println!(
            "{mode:>6}: write {write:>9.1?}  save {save:>9.1?}  load {load:>9.1?}  file {:>6} KB",
            bytes.len() / 1024
        );
    }
}
