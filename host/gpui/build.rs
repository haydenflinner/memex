fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    #[cfg(target_os = "macos")]
    {
        let surface_src = "csrc/macos_metal_surface.m";
        println!("cargo:rerun-if-changed={surface_src}");
        cc::Build::new()
            .file(surface_src)
            .flag("-fobjc-arc")
            .flag("-O3")
            .compile("macos_metal_surface");
        println!("cargo:rustc-link-lib=framework=Metal");
        println!("cargo:rustc-link-lib=framework=Foundation");
        println!("cargo:rustc-link-lib=framework=IOSurface");
        println!("cargo:rustc-link-lib=framework=CoreVideo");
        println!("cargo:rustc-link-lib=framework=CoreFoundation");

        let runner_src = "../shokado-cluster/coordinator/csrc/metal_air_runner.m";
        println!("cargo:rerun-if-changed={runner_src}");
        if std::env::var_os("CARGO_FEATURE_METAL_AIR").is_some()
            && std::path::Path::new(runner_src).exists()
        {
            cc::Build::new()
                .file(runner_src)
                .flag("-fobjc-arc")
                .flag("-O3")
                .compile("metal_air_runner");
        }
    }

    #[cfg(target_os = "windows")]
    {
        if std::env::var_os("CARGO_FEATURE_DX12").is_some() {
            println!("cargo:rustc-link-lib=d3d12");
            println!("cargo:rustc-link-lib=dxgi");
        }
    }
}
