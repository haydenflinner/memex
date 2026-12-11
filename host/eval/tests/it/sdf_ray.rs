//! `sdf-ray-kit` on the bird page's sculpture: the compiled path
//! (`fast_picture`, through `jit::raster`) against the tree walk
//! (`picture`), pixel for pixel.
//!
//! `SDF_BIRD_OUT=<dir> cargo test -p literate-eval --test it -- sdf_ray::dump --ignored`
//! writes the page's views as PPM files (`SDF_BIRD_N` pixels a side,
//! `SDF_BIRD_WHO` a species), for looking at a sculpture without a browser.

use std::path::Path;

fn lessons() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../web/lessons")
}

/// The code cards of a `.memex` page, joined: its ```lina fences.
fn lit_code(name: &str) -> String {
    let text = std::fs::read_to_string(lessons().join(name)).unwrap();
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if inside {
            if line.trim_end() == "```" {
                inside = false;
            } else {
                out.push_str(line);
                out.push('\n');
            }
        } else if line.trim_end() == "```lina" || line.trim() == "```lina" {
            inside = true;
        }
    }
    out
}

/// The page's definitions (no top-level `let` or `check`), with its
/// kits spliced in, and `extra` after them.
fn program(extra: &str) -> String {
    let code = lit_code("sdf-bird.memex");
    let defs: String = code
        .lines()
        .filter(|l| !l.starts_with("let ") && !l.starts_with("check "))
        .map(|l| format!("{l}\n"))
        .collect();
    literate_eval::splice_includes(&format!("{defs}\n{extra}"), |n| {
        // kits live next to the page; `img` is with the games
        std::fs::read_to_string(lessons().join(format!("{n}.lina")))
            .or_else(|_| std::fs::read_to_string(lessons().join(format!("../games/{n}.lina"))))
            .ok()
    })
    .unwrap()
}

fn vm(extra: &str) -> lina::vm::Vm {
    let src = program(extra);
    let mut vm = lina::vm::Vm::compile(&src, |api| {
        literate_eval::runtime::install(api, literate_eval::runtime::Runtime::Notebook)
    })
    .unwrap_or_else(|e| panic!("{e}"));
    vm.run().unwrap_or_else(|e| panic!("{e}"));
    vm
}

const HELPERS: &str = "
fn fast(who: str, yaw: float, pitch: float, n: int) -> [int] { fast_picture(on_stand(bird(who)), view(yaw, pitch), n) }
fn slow(who: str, yaw: float, pitch: float, n: int) -> [int] { picture(on_stand(bird(who)), view(yaw, pitch), n) }
fn src(who: str) -> str { program(on_stand(bird(who))) }
";

// r[verify page.jit.exact]
#[test]
fn the_compiled_bird_equals_the_tree_walk() {
    let mut vm = vm(HELPERS);
    // 20 pixels a side keeps the tree walk inside a debug build's patience
    for (who, yaw, pitch) in [("cardinal", 18.0f64, 10.0f64), ("cardinal", 150.0, 14.0), ("chickadee", 240.0, 30.0), ("bluejay", 330.0, -5.0)] {
        let fast = vm.call::<Vec<i64>>("fast", (who.to_string(), yaw, pitch, 20i64)).unwrap();
        let slow = vm.call::<Vec<i64>>("slow", (who.to_string(), yaw, pitch, 20i64)).unwrap();
        let hits = fast.iter().filter(|p| **p != -1).count();
        assert!(hits > 60, "{who} from {yaw}: only {hits} of 400 pixels hit");
        assert!(hits < 400, "{who} from {yaw}: no clear pixel");
        let differ = fast.iter().zip(&slow).filter(|(a, b)| a != b).count();
        assert_eq!(differ, 0, "{who} from {yaw}, {pitch}: {differ} of 400 pixels differ");
    }
}

#[test]
#[ignore = "writes pictures; see the module doc"]
fn dump() {
    let Ok(dir) = std::env::var("SDF_BIRD_OUT") else { return };
    let n: i64 = std::env::var("SDF_BIRD_N").ok().and_then(|v| v.parse().ok()).unwrap_or(256);
    let who = std::env::var("SDF_BIRD_WHO").unwrap_or_else(|_| "cardinal".into());
    let mut vm = vm(HELPERS);
    let src = vm.call::<String>("src", (who.clone(),)).unwrap();
    std::fs::write(Path::new(&dir).join(format!("{who}.lina")), &src).unwrap();
    println!("{who}: program {} lines, {} bytes", src.lines().count(), src.len());
    for (yaw, pitch) in [(18.0f64, 10.0f64), (60.0, 14.0), (150.0, 14.0), (240.0, 14.0), (330.0, 14.0), (90.0, 5.0)] {
        let t = std::time::Instant::now();
        let px = vm.call::<Vec<i64>>("fast", (who.clone(), yaw, pitch, n)).unwrap();
        let c = literate_eval::jit::last_cost();
        println!("{who} yaw {yaw}: {:.1} ms in all; {c:?}", t.elapsed().as_secs_f64() * 1000.0);
        let mut ppm = format!("P6 {n} {n} 255\n").into_bytes();
        for j in (0..n).rev() {
            for i in 0..n {
                let p = px[(j * n + i) as usize];
                let [r, g, b, a] = literate_eval::raster_rgba(p);
                // clear pixels on a pale page
                let over = |c: u8| ((c as u32 * a as u32 + 246 * (255 - a as u32)) / 255) as u8;
                ppm.extend([over(r), over(g), over(b)]);
            }
        }
        std::fs::write(Path::new(&dir).join(format!("{who}-{yaw}.ppm")), ppm).unwrap();
    }
}
