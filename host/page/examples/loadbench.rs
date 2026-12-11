use loro::LoroDoc;
use std::time::Instant;

fn unframe(bytes: &[u8]) -> Vec<Vec<u8>> {
    if bytes.starts_with(b"loro") {
        return vec![bytes.to_vec()];
    }
    let mut out = Vec::new();
    let mut at = 0usize;
    while at + 4 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let end = at + 4 + len;
        out.push(bytes[at + 4..end].to_vec());
        at = end;
    }
    out
}

fn main() {
    let path = std::env::args().nth(1).expect("usage: loadbench <blob>");
    let bytes = std::fs::read(&path).unwrap();
    let blobs = unframe(&bytes);
    println!("{} framed blobs, {} bytes", blobs.len(), bytes.len());

    // Phase A: detached import, oplog only, no state materialization
    {
        let doc = LoroDoc::new();
        doc.detach();
        let t = Instant::now();
        doc.import_batch(&blobs).unwrap();
        println!("detached import_batch: {:?}", t.elapsed());
        let vv = doc.oplog_vv();
        println!("oplog vv peers: {}", vv.iter().count());
    }

    // Phase B: attached import, full state rebuild
    {
        let doc = LoroDoc::new();
        let t = Instant::now();
        doc.import_batch(&blobs).unwrap();
        println!("attached import_batch: {:?}", t.elapsed());
    }
}
