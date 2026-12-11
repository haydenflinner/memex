//! How many bytes an autosave writes: full snapshot vs incremental,
//! for a page carrying one inline blob. `cargo run --example save_cost`.
use literate_page::Page;
fn main() {
    for mb in [0usize, 1, 4] {
        let mut p = Page::new().unwrap();
        let id = p
            .add_card(0.0, 0.0, 200.0, "code", "fn main() {}\n")
            .unwrap();
        if mb > 0 {
            let mut x = 0x9e3779b97f4a7c15u64;
            // incompressible, like a real JPEG
            let bytes: Vec<u8> = (0..mb * 1024 * 1024)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    (x >> 24) as u8
                })
                .collect();
            let tok = p.put_blob(&bytes).unwrap();
            p.add_card(
                0.0,
                300.0,
                200.0,
                "image",
                &format!("pic\nimage image/png {tok}\n"),
            )
            .unwrap();
        }
        p.commit();
        let snap0 = p.save().len();
        let mut inc_total = 0;
        let mut snap_total = 0;
        for i in 0..50 {
            p.splice_card(&id, 0, 0, &format!("// edit {i}\n")).unwrap();
            p.commit();
            snap_total += p.snapshot().len();
            inc_total += p.save_incremental().len();
        }
        println!("blob {mb} MB: snapshot {snap0} B; 50 pauses → snapshots {} KB total, incremental {} B total", snap_total / 1024, inc_total);
    }
}
