fn main() {
    println!("cargo:rerun-if-changed=csrc/metal_air_runner.m");
    #[cfg(target_os = "macos")]
    {
        cc::Build::new()
            .file("csrc/metal_air_runner.m")
            .flag("-fobjc-arc")
            .flag("-O3")
            .compile("metal_air_runner");
        println!("cargo:rustc-link-lib=framework=Metal");
        println!("cargo:rustc-link-lib=framework=Foundation");
    }
}
