// Compiles the multi-pass Metal AIR runner for `--features metal-air` on macOS.
fn main() {
    println!("cargo:rerun-if-changed=rain_metal_runner.m");
    #[cfg(feature = "metal-air")]
    {
        if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
            cc::Build::new()
                .file("rain_metal_runner.m")
                .flag("-fobjc-arc")
                .flag("-O3")
                .compile("rain_metal_runner");
            println!("cargo:rustc-link-lib=framework=Metal");
            println!("cargo:rustc-link-lib=framework=Foundation");
        }
    }
}
