//! Compile the frame-lane corpus and report whether adaptive tiering
//! can start: the VM refuses generated bodies for any program that has
//! a generator closure anywhere in its chunks.
//!
//! Run from the host workspace:
//!
//!   cargo run -p literate-eval --bin tieraudit

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use literate_eval::game::Game;
use literate_eval::runtime::Runtime;
use literate_eval::world::World;
use lina::vm::{Program, Vm};

#[derive(Clone, Copy)]
enum Lane {
    Game,
    World,
}

struct Case {
    label: &'static str,
    lane: Lane,
    path: &'static str,
}

const CASES: &[Case] = &[
    Case {
        label: "game/pong",
        lane: Lane::Game,
        path: "games/pong.lina",
    },
    Case {
        label: "game/asteroids",
        lane: Lane::Game,
        path: "games/asteroids.lina",
    },
    Case {
        label: "game/mimo",
        lane: Lane::Game,
        path: "games/mimo.lina",
    },
    Case {
        label: "world/racer3d",
        lane: Lane::World,
        path: "games/racer3d.lina",
    },
    Case {
        label: "world/dogfight",
        lane: Lane::World,
        path: "games/dogfight.lina",
    },
    Case {
        label: "game/evalworld",
        lane: Lane::Game,
        path: "evalworld/eval-world.lina",
    },
];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            walk(&p, out);
        } else if p.extension().and_then(|x| x.to_str()) == Some("lina") {
            out.push(p);
        }
    }
}

/// The include map the evalworld tests use: evalworld first, then the
/// arcade kits, then lessons. Include lookup is by lowercase file stem.
fn include_map(web: &Path) -> HashMap<String, String> {
    let mut by_stem = HashMap::new();
    for dir in ["evalworld", "games", "lessons", "story", "mel"] {
        let mut paths = Vec::new();
        walk(&web.join(dir), &mut paths);
        paths.sort();
        for p in paths {
            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                by_stem
                    .entry(stem.to_lowercase())
                    .or_insert_with(|| std::fs::read_to_string(&p).unwrap());
            }
        }
    }
    by_stem
}

fn compile_lane(lane: Lane, src: &str) -> Result<(), String> {
    match lane {
        Lane::Game => Game::compile(src).map(|_| ()),
        Lane::World => World::compile(src).map(|_| ()),
    }
}

fn compile_parts(lane: Lane, src: &str) -> Result<Program, String> {
    match lane {
        Lane::Game => Game::compile_parts(src).map(|(program, _)| program),
        Lane::World => {
            let rt = Runtime::World;
            literate_eval::runtime::check_modules(src, rt)?;
            Vm::compile_parts(&[("<compile>", src)], |api| {
                literate_eval::runtime::install(api, rt);
            })
            .map(|(program, _)| program)
            .map_err(|e| e.to_string())
        }
    }
}

fn line_of(src: &str, byte: usize) -> usize {
    src.as_bytes()[..byte.min(src.len())]
        .iter()
        .filter(|b| **b == b'\n')
        .count()
        + 1
}

fn line_text(src: &str, line: usize) -> String {
    src.lines()
        .nth(line.saturating_sub(1))
        .unwrap_or("")
        .trim()
        .chars()
        .take(120)
        .collect()
}

/// The included page that owns a byte offset in a spliced source. The
/// splice marks each include with `//# page: name`; blanking keeps byte
/// offsets, so the nearest preceding mark is the owner.
fn page_at(src: &str, byte: usize) -> String {
    let mut page = "<own>".to_string();
    let mut at = 0usize;
    for line in src.split_inclusive('\n') {
        let end = at + line.len();
        if end > byte {
            break;
        }
        if let Some(rest) = line.strip_prefix("//# page:") {
            let name = rest.trim().trim_end_matches('\n');
            page = if name.is_empty() {
                "<own>".into()
            } else {
                name.into()
            };
        }
        at = end;
    }
    page
}

fn report(
    label: &str,
    src: &str,
    lane_compile: &Result<(), String>,
    parts: &Result<Program, String>,
) {
    let lane = match lane_compile {
        Ok(()) => "lane-compile=ok".to_string(),
        Err(e) => format!("lane-compile=ERR({})", e.lines().next().unwrap_or("")),
    };
    if let Err(e) = lane_compile {
        println!("{label}: lane-compile-detail {}", e.replace('\n', " / "));
    }
    match parts {
        Err(e) => {
            println!(
                "{label}: {lane} parts=ERR({})",
                e.lines().next().unwrap_or("")
            );
            println!("{label}: parts-detail {}", e.replace('\n', " / "));
        }
        Ok(program) => {
            let generators: Vec<_> = program
                .chunks
                .iter()
                .filter(|(_, c)| c.locals.contains_key("__generator_type"))
                .collect();
            let verdict = if generators.is_empty() {
                "ACTIVE"
            } else {
                "INERT"
            };
            println!(
                "{label}: {verdict} {lane} chunks={} generator-chunks={}",
                program.chunks.len(),
                generators.len()
            );
            for (body, chunk) in generators.iter().take(12) {
                let mut spots: Vec<(usize, usize)> = Vec::new();
                for (_, loc) in &chunk.locs {
                    let byte = loc.span.start();
                    let line = line_of(src, byte);
                    if line_text(src, line).is_empty() {
                        continue;
                    }
                    if !spots.contains(&(byte, line)) {
                        spots.push((byte, line));
                    }
                }
                if spots.is_empty() {
                    let loc = chunk.loc_at(0);
                    spots.push((loc.span.start(), line_of(src, loc.span.start())));
                }
                let where_: Vec<String> = spots
                    .iter()
                    .take(5)
                    .map(|(byte, line)| {
                        format!("{}:{} `{}`", page_at(src, *byte), line, line_text(src, *line))
                    })
                    .collect();
                println!("  body#{} {}", body.index(), where_.join(" | "));
            }
            if generators.len() > 12 {
                println!("  … {} more generator chunks", generators.len() - 12);
            }
        }
    }
}

fn main() {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    let includes = include_map(&web);
    for case in CASES {
        let own = std::fs::read_to_string(web.join(case.path)).unwrap();
        let mut src =
            literate_eval::splice_includes(&own, |inc| includes.get(&inc.to_lowercase()).cloned())
                .unwrap_or_else(|missing| panic!("{}: missing includes {missing:?}", case.label));
        if case.label == "game/mimo" {
            // Mimo is a literate data page: its host supplies the level
            // data cell. gewatch uses this same shim for a standalone run.
            // Add it after slicing too: imports::slice owns the program text
            // until this point, and a pre-splice prefix does not survive it.
            let csv = include_str!("../../../../lina/search/mimo/level.csv");
            let esc = csv
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n");
            src = format!(
                "use std::polars::*;\nfn data(name: str) -> DataFrame! {{\n    std::polars::from_csv(\"{esc}\")!\n}}\n{src}"
            );
        }
        let lane = compile_lane(case.lane, &src);
        let parts = compile_parts(case.lane, &src);
        report(case.label, &src, &lane, &parts);
    }
}
