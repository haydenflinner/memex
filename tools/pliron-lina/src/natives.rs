// The fixture native table lives in `mimas-fixture-natives` — one
// install for the driver, the mimas-plwasm shim and any future lane.
// Native ids are registration-order, so a second copy of the list
// drifts silently and every `CallNative` in generated code dispatches
// to the wrong fn (that broke wasm parity once).

pub use fixture_natives::{install, Kept};

/// The page environment — host's `compile_page` table (`std` + `game`
/// + `sim`; `game` pulls `squish` under that feature) plus the same
/// fixture natives. Used for `page_*` workloads, which `use game`/
/// `use squish`/`use music`: native lane only, the plwasm shim can't
/// mirror `literate-eval` from inside the mimas workspace.
pub fn install_page(api: &mut vm::api::Api<'_, '_>) {
    install(api);
    eval::game::install(api);
    eval::sim::install(api);
}
