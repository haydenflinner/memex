//! Every integration test, in one binary. Each `tests/*.rs` used to link
//! its own copy of the whole stack (polars, loro, typst). 29 links of
//! hundreds of MB each. Filter by module: `cargo test -p literate-eval
//! --test it -- clash::`.

mod arcade;
mod bisect_cov;
mod block_check_unreached;
mod braid_kit;
mod brick_replay;
mod brawl;
mod burst_colors;
mod bst_demo;
mod cache;
mod cad;
mod carp_kit_dl;
mod check_tape;
mod clash;
mod corpus_compile;
mod ink_rules;
mod splice_twin;
mod include_census;
mod runtime_lib;
mod page_mod;
mod hypercard;
mod sdf_ray;
mod seq_kit;
mod squadpack;
mod const_cost;
mod evalworld;
mod evalworld_adjust;
mod evalworld_award;
mod evalworld_camera;
mod evalworld_chip;
mod evalworld_deck;
mod evalworld_derive;
mod evalworld_door;
mod evalworld_export;
mod evalworld_ink;
mod evalworld_listen;
mod evalworld_looper;
mod evalworld_mic;
mod paperbot_natives;
mod pose;
mod tags;
mod markers;
mod evalworld_pin;
mod evalworld_players;
mod evalworld_reflect;
mod evalworld_seq;
mod evalworld_sweep;
mod evalworld_symbol;
mod evalworld_write;
mod cue_kit;
mod dcic;
mod dsahash;
mod dsaswag;
mod echo;
mod egraphs;
mod env_probe;
mod face_local;
mod fault_isolate;
mod florilegium;
mod frame_dump;
mod fx_gate;
mod geo_demo;
mod hw2;
mod hw2_listen_dump;
mod hw3;
mod hw3_listen_dump;
mod interp_frames;
mod layout;
mod logic_kit;
mod lphw;
mod malbolge;
mod lit_audit;
mod mcfadden;
mod lina_deck;
mod mimo_carry;
mod mutation;
mod nina_layout;
mod ninabook;
mod opcost;
mod opp_kit;
mod panic_fuzz;
mod pong_replay;
mod loop_lint;
mod probe;
mod rank_my_pages;
mod repl;
mod rubiks;
mod scaling;
mod sim;
mod sixbirds;
mod spline;
mod store_kit;
mod sync_dst;
mod switchboard;
mod sync_pipe;
mod tour;
mod tiering;
mod trace;
mod treepos;
mod warc_fixture;
mod wgame_smoke;
mod zz_probe;

/// A shipped page's source by name. The `use "…"` resolver for tests
/// that splice a game: every seeded dir (games, lessons, story, mel,
/// evalworld), so a kit gaining an include of its own never breaks a
/// hand-written list. No stem is in two of these dirs.
pub fn shipped(name: &str) -> Option<String> {
    let web = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    ["games", "lessons", "story", "mel", "evalworld"]
        .iter()
        .find_map(|d| std::fs::read_to_string(web.join(d).join(format!("{name}.lina"))).ok())
}

/// A shipped page or kit by name with every `use "…"` spliced in through
/// [`shipped`]. Tests load Lina sources this way and keep no dir list of
/// their own, so a kit that adopts a kit from another seeded dir (a games
/// kit taking `laws-kit` from lessons) still compiles here.
pub fn spliced(name: &str) -> String {
    let own = shipped(name).unwrap_or_else(|| panic!("no shipped page {name:?}"));
    literate_eval::splice_includes(&own, shipped)
        .unwrap_or_else(|missing| panic!("{name}: unresolved includes {missing:?}"))
}

mod accessor_places;

mod corpus_places;
mod page_shadows_library;
