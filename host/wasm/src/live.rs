//! One analysis session per full WASM instance. No PageHandle edits.
use super::*;
use literate_eval::source_image::{target, SourceImage};
use std::cell::RefCell;

thread_local! {
    static IMAGE: RefCell<SourceImage> = RefCell::new(SourceImage::default());
}

#[wasm_bindgen(js_name = sourcePut)]
pub fn source_put(path: String, base: String, overlay: Option<String>) {
    IMAGE.with(|db| db.borrow_mut().put(path, base, overlay));
}

#[wasm_bindgen(js_name = sourceInspect)]
pub fn source_inspect(path: &str, offset: usize) -> String {
    IMAGE.with(|db| db.borrow_mut().analyze(path, offset).to_string())
}

#[wasm_bindgen(js_name = sourceTarget)]
pub fn source_target(path: &str, text: &str) -> String {
    target(path, text).into()
}

// r[impl page.live-image]
#[wasm_bindgen(js_name = compileLive)]
pub fn compile_live(path: &str, text: &str, globals: &str) -> Result<String, JsError> {
    if target(path, text) != "browser-module" {
        return Err(err("This file cannot replace a browser module."));
    }
    tsgen::eject_live(path, text, globals).map_err(|errors| {
        err(errors
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join("\n"))
    })
}

#[wasm_bindgen(js_name = runPureSource)]
pub fn run_pure_source(path: &str, text: &str) -> Result<String, JsError> {
    if target(path, text) != "pure-wasm" {
        return Err(err("This file requires a host keycard."));
    }
    check_report_json(&literate_eval::run_source(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    // r[verify page.live-image]
    #[test]
    fn full_bridge_uses_memory_only() {
        let path = "host/web/memex/example.lina";
        let text = "fn sample() -> int { 7 }";
        assert!(compile_live(path, text, "")
            .unwrap()
            .contains("export function sample"));
        source_put(path.into(), text.into(), Some("use std::process;".into()));
        assert!(source_inspect(path, 100).contains("host-script"));
        assert_eq!(source_target("tools/a.lina", text), "host-script");
    }
}
