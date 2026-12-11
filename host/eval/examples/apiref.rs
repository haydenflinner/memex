//! Print the std/game native reference. The same text `pair docs`
//! serves from the wasm `apiDocs`, without needing a wasm build.
//! `cargo run -p literate-eval --example apiref > ../../docs/std-api.txt`

use std::process::ExitCode;

fn main() -> ExitCode {
    // `public: true` front matter: the web build ships only marked docs
    // (vite.config.ts `lit-docs`); the reference is public.
    print!("---\npublic: true\n---\n{}", literate_eval::api_reference());
    ExitCode::SUCCESS
}
