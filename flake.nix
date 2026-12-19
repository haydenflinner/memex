{
  description = "Nina development toolchains and honestly scoped Nix package proofs";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";
    rust-overlay = {
      url = "github:oxalica/rust-overlay";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    crane.url = "github:ipetkov/crane";
    disko = {
      url = "github:nix-community/disko";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    lina-src = {
      url = "github:haydenflinner/lina/8cdf3b9821716227e7bb11d383f26ace83c477c0";
      flake = false;
    };
    polars-src = {
      url = "git+https://github.com/haydenflinner/polars.git?ref=literate-2.0&rev=d4c600d9f5885f0b31da0cd5d97a2667153f8441";
      flake = false;
    };
    # Submodule pins at the HEAD index (`git ls-tree HEAD`), enforced by
    # `tools/nina self-check` (`flake-pins-check`). Needed because flake src
    # omits submodule contents while the root workspace's manifests path-depend
    # into them (loro/, mimas/, deps/...). lina-src above rides the same pin.
    loro-src = {
      url = "github:haydenflinner/loro/0f906461abcd9e8472c372c5d6f35dbdbdddf6d5";
      flake = false;
    };
    vortex-src = {
      url = "github:haydenflinner/vortex/b7e2ca457f82ac5c5fff44af26fb6f2609900511";
      flake = false;
    };
    # `app`/`quick` reach the gpui-kit submodule plus handwriting/ocr —
    # all native-only, so the composed src scopes them out of members
    # (a wasm32 deps layer can't compile that tree anyway).
    iroh-src = {
      url = "github:haydenflinner/iroh/2812ff686324aa367a10d44ea48e0410c7532acd";
      flake = false;
    };
    kurbo-src = {
      url = "github:haydenflinner/kurbo/2c2e7837f7ed99514feb34d08068201d9280c66e";
      flake = false;
    };
    nushell-src = {
      url = "github:haydenflinner/nushell/0b38768c694c1a6dbe06f72753a2dc9e59e685a3";
      flake = false;
    };
    iroh-webrtc-src = {
      url = "github:haydenflinner/iroh-webrtc-transport/6af318c1a09fc0ad44dfedd9f0793f61b692fbfa";
      flake = false;
    };
  };

  outputs = { self, nixpkgs, rust-overlay, crane, disko, lina-src, polars-src
    , loro-src, vortex-src
    , iroh-src, kurbo-src, nushell-src, iroh-webrtc-src
    }:
    let
      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];

      forAllSystems = nixpkgs.lib.genAttrs systems;
      pkgsFor = system: import nixpkgs {
        inherit system;
        overlays = [ rust-overlay.overlays.default ];
      };
    in
    {
      # Big-vps: Hetzner auction box (95.216.35.54, HEL1). Two identical
      # TOSHIBA drives swap sd letters between boots — every disk reference
      # is by-id or by-label. `persist` is mounted, never formatted.
      nixosConfigurations.big-vps = nixpkgs.lib.nixosSystem {
        system = "x86_64-linux";
        modules = [
          disko.nixosModules.disko
          ./nix/hosts/big-vps/disko.nix
          ./nix/hosts/big-vps/configuration.nix
          ./nix/hosts/big-vps/hardware-configuration.nix
        ];
      };

      devShells = forAllSystems (system:
        let
          pkgs = pkgsFor system;
          rustToolchain = pkgs.rust-bin.stable."1.99.1".default.override {
            extensions = [ "rust-src" "rustfmt" "clippy" ];
            targets = [ "wasm32-unknown-unknown" ];
          };
        in
        {
          default = pkgs.mkShell {
            packages = [
              rustToolchain
              pkgs.wasm-pack
              pkgs.wasm-bindgen-cli_0_2_127
              pkgs.binaryen
              pkgs.nodejs_26
              # typst: the spec does not use it (`tools/memex spec` builds
              # with host/typeset). The print tools still start the typst
              # program: tools/soundbar.lina, tools/check-soundbar.lina,
              # tools/paperprint, tools/memex-paperprint, tools/papercontrols,
              # tools/printbook, tools/fiducial, vannevar/scripts/eject.lina
              # and host/web/scripts/print-pdf.ts. Remove it when they call
              # memex-typeset.
              pkgs.typst
              # pdftoppm: the print checks render typst PDFs to PNG.
              pkgs.poppler-utils
              pkgs.git
              pkgs.pkg-config
              pkgs.cmake
              pkgs.python3
              pkgs.sccache
              # ctags and ast-grep serve Rust, TypeScript and Typst only.
              # Lina symbols and structure come from the compiler:
              # `tools/memex meta` (lina iface, lina meta query, lina meta
              # lint). The tree-sitter CLI built only the old Lina grammar
              # and is not in the shell. lina-cpp links its C++ parser as a
              # crate (arborium-tree-sitter) and needs no CLI.
              pkgs.universal-ctags
              pkgs.ast-grep
              pkgs.gzip
              pkgs.brotli # wasm-guard --dist decodes .br assets
              # wasm32-target C deps (zstd-sys cover.c et al.) need clang
              # --target=wasm32; gcc dies on wasm-shim implicit decls.
              pkgs.llvmPackages.clang-unwrapped
              pkgs.llvmPackages.llvm
              # deps/iroh/.cargo/config.toml links x86_64-linux via clang
              # -fuse-ld=lld; unwrapped clang can't find it otherwise.
              pkgs.llvmPackages.lld
            ] ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [ pkgs.alsa-lib ];

            # Same contract mkWasmPipeline.extraArgs encodes for cppwasm.
            shellHook = pkgs.lib.optionalString pkgs.stdenv.hostPlatform.isLinux ''
              # wgpu loads Vulkan at runtime. Add Mesa's software adapter
              # for the native paint tests on Linux hosts without a GPU.
              export LD_LIBRARY_PATH="${pkgs.vulkan-loader}/lib''${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
              export XDG_DATA_DIRS="''${XDG_DATA_DIRS:-/usr/local/share:/usr/share}:${pkgs.mesa}/share"
            '' + ''
              export CC_wasm32_unknown_unknown=clang
              export CXX_wasm32_unknown_unknown=clang++
              export AR_wasm32_unknown_unknown=llvm-ar
              # sccache for the interactive loop: dep compiles hash-hit
              # across worktrees and agents. DSA_SCCACHE_DIR overrides
              # (the box points it at /persist so it survives reboots);
              # nix sandbox builds never see the wrapper, so the cache
              # only ever serves interactive cargo runs.
              export RUSTC_WRAPPER=sccache
              export SCCACHE_DIR="''${DSA_SCCACHE_DIR:-''${XDG_CACHE_HOME:-$HOME/.cache}/dsa-sccache}"
              export SCCACHE_CACHE_SIZE="''${SCCACHE_CACHE_SIZE:-40G}"
              mkdir -p "$SCCACHE_DIR"
              echo "nina nix shell: $(rustc --version), $(node --version), wasm-bindgen $(wasm-bindgen --version)"
              echo "scope: toolchains only; generated wasm packages and npm dependencies are built, not copied from a canonical checkout"
            '';
          };
        });

      packages = forAllSystems (system:
        let
          pkgs = pkgsFor system;
          rustWasmToolchain = p: p.rust-bin.stable."1.99.1".minimal.override {
            targets = [ "wasm32-unknown-unknown" ];
          };
          craneLib = (crane.mkLib pkgs).overrideToolchain rustWasmToolchain;

          wasmPackageJson = { name, version, description, main, types, wasmFile }: pkgs.writeText "${name}-package.json" (builtins.toJSON {
            inherit name version description main types;
            type = "module";
            files = [ wasmFile main types ];
            sideEffects = [ "./snippets/*" ];
          });

          # crane's buildDepsOnly rewrites every lib.rs under the source tree
          # to an empty stub — workspace member or not. That includes all the
          # [patch]-target crates vendored deps genuinely compile against
          # (openmls → rayon-shim on native: the rayon code is cfg'd out on
          # wasm32, which is why only native builds tripped over the stub).
          # depsSrcKeep restores real sources for the non-member subtrees.
          mkDepsSrc = { src, keep, name ? "dsa-deps-src" }: pkgs.runCommand name { } ''
            cp -r ${craneLib.mkDummySrc { inherit src; }} $out
            chmod -R u+w $out
            for d in ${pkgs.lib.concatStringsSep " " keep}; do
              rm -rf "$out/$d"
              cp -r "${src}/$d" "$out/$d"
            done
          '';

          hostDepsSrc = mkDepsSrc {
            src = hostComposedSrc;
            keep = [
              "lina" "loro" "vortex" "deps"
              "host/vendor" "host/rayon-shim" "host/rayon-core-shim"
            ];
          };

          # Split the wasm pipeline at semantic cache boundaries: dependency
          # artifacts, local crate compilation, bindgen adaptation, and the
          # compressed package a web client consumes. The intermediate outputs
          # are exposed deliberately; they are the first granular cache map.
          # profileDir: cargo profile dir under target/wasm32-unknown-unknown/
          # ("release" or "devwasm"). CARGO_PROFILE in extraArgs selects it.
          mkWasmPipeline = { pname, version, src, cargoExtraArgs, wasmInput, outName, bindgenCli, packageJson, profileDir ? "release", depsSrc ? null, extraArgs ? { } }:
            let
              cargoArtifacts = craneLib.buildDepsOnly ({
                inherit src cargoExtraArgs;
                pname = "${pname}-deps";
                inherit version;
                strictDeps = true;
                doCheck = false;
              } // pkgs.lib.optionalAttrs (depsSrc != null) { dummySrc = depsSrc; }
                // extraArgs);

              cargo = craneLib.buildPackage ({
                inherit src cargoArtifacts cargoExtraArgs;
                inherit pname version;
                strictDeps = true;
                doCheck = false;
                installPhaseCommand = ''
                  mkdir -p $out/lib
                  cp target/wasm32-unknown-unknown/${profileDir}/${wasmInput} $out/lib/${wasmInput}
                '';
              } // extraArgs);

              stripped = pkgs.runCommand "${pname}-stripped" {
                nativeBuildInputs = [ pkgs.binaryen ];
              } ''
                wasm-opt --strip-debug ${cargo}/lib/${wasmInput} -o $out
              '';

              bindgen = pkgs.runCommand "${pname}-bindgen" {
                nativeBuildInputs = [ bindgenCli ];
              } ''
                mkdir -p $out
                wasm-bindgen --target web --out-dir $out --out-name ${outName} ${stripped}
              '';

              pkg = pkgs.runCommand pname {
                nativeBuildInputs = [ pkgs.binaryen pkgs.gzip ];
              } ''
                mkdir -p $out
                cp -R ${bindgen}/. $out/
                chmod +w $out/${outName}_bg.wasm
                wasm-opt -Os $out/${outName}_bg.wasm -o $out/${outName}_bg.wasm
                gzip -9kf $out/*.wasm
                cp ${packageJson} $out/package.json
                printf '*' > $out/.gitignore
              '';
            in
            {
              inherit cargoArtifacts cargo stripped bindgen pkg;
            };

          racerWasm = mkWasmPipeline {
            pname = "nina-racer-wasm";
            version = "0.1.0";
            src = ./host/racer;
            cargoExtraArgs = "--target wasm32-unknown-unknown --no-default-features --features wasm";
            wasmInput = "racer.wasm";
            outName = "racer";
            bindgenCli = pkgs.wasm-bindgen-cli_0_2_129;
            packageJson = wasmPackageJson {
              name = "racer";
              version = "0.1.0";
              description = "Optimal-lap test bench: tiny car physics, generated tracks, and exact/approximate searches over input tapes.";
              main = "racer.js";
              types = "racer.d.ts";
              wasmFile = "racer_bg.wasm";
            };
          };

          # Compose the dataframe proof from the public hard forks. The
          # patch is deterministic source selection: it narrows Mimas to its
          # core workspace, keeps only the dataframe payload, and rewrites
          # Cargo's two Polars entries to the in-tree `_nix/polars` copy of
          # the explicit `polars-src` input.
          linaDataframeSrc = pkgs.runCommand "lina-dataframe-composed-src" {
            nativeBuildInputs = [ pkgs.python3 ];
          } ''
            mkdir -p $out/lina/_nix
            cp -R ${lina-src}/. $out/lina/
            cp -R ${polars-src} $out/lina/_nix/polars
            chmod -R u+w $out/lina
            cp ${./nix/lina-dataframe-Cargo.lock} $out/lina/Cargo.lock
            cd $out/lina
            python3 ${./nix/lina-dataframe-patch.py}
          '';

          cppwasmSrc = pkgs.runCommand "cppwasm-composed-src" { } ''
            mkdir -p $out/host $out/lina
            cp -R ${./host/cppwasm} $out/host/cppwasm
            cp -R ${lina-src}/. $out/lina/
            cat >$out/Cargo.toml <<'EOF'
[workspace]
resolver = "2"
members = ["host/cppwasm"]
exclude = ["lina"]
EOF
            cp ${./nix/cppwasm-Cargo.lock} $out/Cargo.lock
          '';

          cppWasm = mkWasmPipeline {
            pname = "nina-cppwasm";
            version = "0.1.0";
            src = cppwasmSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p literate-cppwasm";
            wasmInput = "literate_cppwasm.wasm";
            outName = "literate_cppwasm";
            bindgenCli = pkgs.wasm-bindgen-cli_0_2_127;
            extraArgs = {
              nativeBuildInputs = [ pkgs.llvmPackages.clang-unwrapped pkgs.llvmPackages.llvm ];
              CC_wasm32_unknown_unknown = "clang";
              CXX_wasm32_unknown_unknown = "clang++";
              AR_wasm32_unknown_unknown = "llvm-ar";
            };
            packageJson = wasmPackageJson {
              name = "literate-cppwasm";
              version = "0.1.0";
              description = "C++ -> mimas transpiler as a wasm-bindgen module for the web app";
              main = "literate_cppwasm.js";
              types = "literate_cppwasm.d.ts";
              wasmFile = "literate_cppwasm_bg.wasm";
            };
          };

          # wasm32-target C deps (zstd-sys, opus, wasm-libc shims) need
          # clang --target=wasm32; gcc dies on the implicit-decl shims.
          wasm32CcArgs = {
            nativeBuildInputs = [ pkgs.llvmPackages.clang-unwrapped pkgs.llvmPackages.llvm pkgs.cmake ];
            CC_wasm32_unknown_unknown = "clang";
            CXX_wasm32_unknown_unknown = "clang++";
            AR_wasm32_unknown_unknown = "llvm-ar";
          };

          # mkDummySrc stubs EVERY crate with a manifest — including the
          # [patch.crates-io] targets that crates.io deps compile against
          # (indexmap/krilla/polars -> rayon-shim; typst-layout/peniko ->
          # kurbo fork; typst-html -> vendored typst-svg). A stubbed `rayon`
          # fails `unresolved import rayon::iter`. Restore those crates'
          # real sources in the dummy tree; path crates that only feed
          # other path crates stay stubbed (their consumers get real
          # sources again in buildPackage).
          hostRealPatchCrates = [
            "host/rayon-shim"
            "host/rayon-core-shim"
            "deps/kurbo/kurbo"
            "deps/kurbo/polycool"
            "host/vendor/typst-svg"
            "host/vendor/typst-render"
            "host/vendor/stl_io"
          ];
          # Keep the cleaned Cargo.toml (crane resolves workspace
          # inheritance into it — the real kurbo manifest's
          # `lints.workspace = true` would die against the stubbed root);
          # restore only src/.
          hostDummyRestore = ''
            for c in ${pkgs.lib.concatStringsSep " " hostRealPatchCrates}; do
              rm -rf $out/$c/src
              if [ -d ${hostComposedSrc}/$c/src ]; then
                cp -r ${hostComposedSrc}/$c/src $out/$c/src
              fi
            done
          '';

          # The whole repo tree crane sees: ./host plus every submodule a
          # host member manifest reaches via `path = "../..."`, laid out at
          # repo-root positions so relative paths resolve. host/Cargo.toml
          # (the host workspace root) is promoted to the tree root — cargo
          # resolves the workspace there — so members/exclude entries gain a
          # `host/` prefix and root-internal path deps do too, while `../x`
          # paths become `x` at the new root. host/Cargo.lock moves with it.
          # Foreign workspaces (lina, loro, deps/*, the standalone
          # host/ members) are excluded so they can't auto-join as members;
          # path deps still resolve into them in their own workspace.
          # Root Cargo.{toml,lock} exist only after upstream commit
          # "cargo: promote the workspace root to the repo root"; on a
          # pre-promotion checkout the same tree is synthesized from
          # host/Cargo.toml below. builtins.pathExists keeps the path
          # literal lazy enough for both layouts.
          rootCargoToml = if builtins.pathExists ./Cargo.toml then ./Cargo.toml else null;
          rootCargoLock = if builtins.pathExists ./Cargo.lock then ./Cargo.lock else null;

          hostComposedSrc = pkgs.runCommand "dsa-host-composed-src" {
            nativeBuildInputs = [ pkgs.python3 ];
          } ''
            mkdir -p $out/deps $out/.cargo
            cp -R ${./host} $out/host
            chmod -R u+w $out/host
            ${pkgs.lib.optionalString (rootCargoToml != null) "cp ${rootCargoToml} $out/Cargo.toml && chmod u+w $out/Cargo.toml"}
            ${pkgs.lib.optionalString (rootCargoLock != null) "cp ${rootCargoLock} $out/Cargo.lock && chmod u+w $out/Cargo.lock"}
            cp -R ${lina-src} $out/lina
            cp -R ${loro-src} $out/loro
            cp -R ${vortex-src} $out/vortex
            cp -R ${iroh-src} $out/deps/iroh
            cp -R ${kurbo-src} $out/deps/kurbo
            cp -R ${nushell-src} $out/deps/nushell
            cp -R ${iroh-webrtc-src} $out/deps/iroh-webrtc-transport
            # The repo's .cargo/config.toml is untracked (machine-local
            # knobs). This is its one load-bearing part for wasm32 builds:
            # getrandom's wasm_js backend needs the explicit cfg opt-in or
            # the vortex/ahash closure fails to compile for wasm32.
            cat >$out/.cargo/config.toml <<'CFG'
[target.wasm32-unknown-unknown]
rustflags = ['--cfg', 'getrandom_backend="wasm_js"']
CFG
            python3 - "$out" <<'PY'
import os, re, sys
root = sys.argv[1]
# `app` and `quick` are the only members that reach the private gpui-kit
# submodule (rust-handwriting/oar-ocr likewise hang off `app`), and none of
# the wasm crates need them — drop them from members.
# The rayon shims are [patch.crates-io] targets, not real members: crane's
# buildDepsOnly stubs every workspace member's lib.rs to a dummy, which
# left vendored crates (openmls on native) compiling against an empty
# `rayon`. Excluding them keeps their real sources in the build.
drop_members = {"app", "quick", "host/app", "host/quick",
                "rayon-shim", "rayon-core-shim",
                "host/rayon-shim", "host/rayon-core-shim"}
def rewrite_members(line):
    items = [i for i in re.findall(r'"([^"]+)"', line) if i not in drop_members]
    return "members = [%s]\n" % ", ".join('"%s"' % i for i in items)

# Ensure `exclude` gains the non-member dirs so their manifests don't
# auto-join the workspace through the [patch] path deps.
extra_exclude = ["host/rayon-shim", "host/rayon-core-shim"]
def extend_exclude(lines):
    out = []
    in_exclude = False
    for line in lines:
        if in_exclude and line.strip().startswith("]"):
            out.extend('    "%s",\n' % d for d in extra_exclude)
            in_exclude = False
        elif line.strip().startswith("exclude"):
            in_exclude = True
        out.append(line)
    return out

host_toml = os.path.join(root, "host", "Cargo.toml")
if os.path.exists(host_toml):
    # Pre-promotion checkout: host/ is the workspace root. Promote it to
    # the tree root: members/exclude get a `host/` prefix, `../x` paths
    # become `x` at the new root, other paths become `host/x`.
    lines = open(host_toml).read().splitlines(keepends=True)
    foreign = ["lina", "loro", "vortex", "gpui-kit", "deps",
               "host/racer", "host/voice",
               "host/rayon-shim", "host/rayon-core-shim",
               "deps/rust-handwriting", "deps/oar-ocr"]
    out = []
    in_exclude = False
    for line in lines:
        s = line.strip()
        if s.startswith("members"):
            items = ["host/" + i for i in re.findall(r'"([^"]+)"', line) if i not in drop_members]
            line = "members = [%s]\n" % ", ".join('"%s"' % i for i in items)
        elif s.startswith("exclude"):
            in_exclude = True
        elif in_exclude:
            if s.startswith("]"):
                line = "".join('    "%s",\n' % d for d in foreign) + line
                in_exclude = False
            else:
                line = re.sub(r'"([^"]+)"', r'"host/\1"', line)
        else:
            def fix(m):
                p = m.group(1)
                return 'path = "%s"' % (p[3:] if p.startswith("../") else "host/" + p)
            line = re.sub(r'path = "([^"]+)"', fix, line)
        out.append(line)
    with open(os.path.join(root, "Cargo.toml"), "w") as f:
        f.writelines(out)
    os.remove(host_toml)
    os.rename(os.path.join(root, "host", "Cargo.lock"), os.path.join(root, "Cargo.lock"))
else:
    # Promoted checkout: repo root already is the workspace root. Only the
    # member drop is needed; paths are already root-relative.
    toml = os.path.join(root, "Cargo.toml")
    lines = open(toml).read().splitlines(keepends=True)
    out = [rewrite_members(l) if l.strip().startswith("members") else l for l in lines]
    out = extend_exclude(out)
    with open(toml, "w") as f:
        f.writelines(out)
PY
          '';

          hostBindgen = pkgs.wasm-bindgen-cli_0_2_127;

          literateWasm = mkWasmPipeline {
            pname = "literate-wasm";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p literate-wasm";
            profileDir = "devwasm";
            wasmInput = "literate_wasm.wasm";
            outName = "literate_wasm";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { CARGO_PROFILE = "devwasm"; extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "literate-wasm";
              version = "0.1.0";
              description = "CRDT document authority + Mimas eval for the web host (full module)";
              main = "literate_wasm.js";
              types = "literate_wasm.d.ts";
              wasmFile = "literate_wasm_bg.wasm";
            };
          };

          # Boot module: literate-wasm --no-default-features (doc ops only).
          literateWasmLite = mkWasmPipeline {
            pname = "literate-wasm-lite";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p literate-wasm --no-default-features";
            profileDir = "devwasm";
            wasmInput = "literate_wasm.wasm";
            outName = "literate_wasm";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { CARGO_PROFILE = "devwasm"; extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "literate-wasm-lite";
              version = "0.1.0";
              description = "Lite boot module: literate-wasm document ops only, no eval/typeset/tape";
              main = "literate_wasm.js";
              types = "literate_wasm.d.ts";
              wasmFile = "literate_wasm_bg.wasm";
            };
          };

          sealWasm = mkWasmPipeline {
            pname = "literate-seal-wasm";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p literate-seal-wasm";
            wasmInput = "literate_seal_wasm.wasm";
            outName = "literate_seal_wasm";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "literate-seal-wasm";
              version = "0.1.0";
              description = "Sealed-page crypto surface (seal+names+ledger) for the web host";
              main = "literate_seal_wasm.js";
              types = "literate_seal_wasm.d.ts";
              wasmFile = "literate_seal_wasm_bg.wasm";
            };
          };

          mlsWasm = mkWasmPipeline {
            pname = "literate-mls-wasm";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p literate-mls-wasm";
            profileDir = "devwasm";
            wasmInput = "literate_mls_wasm.wasm";
            outName = "literate_mls_wasm";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { CARGO_PROFILE = "devwasm"; extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "literate-mls-wasm";
              version = "0.1.0";
              description = "OpenMLS group-messaging module for the web host";
              main = "literate_mls_wasm.js";
              types = "literate_mls_wasm.d.ts";
              wasmFile = "literate_mls_wasm_bg.wasm";
            };
          };

          netWasm = mkWasmPipeline {
            pname = "literate-net";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p literate-net";
            profileDir = "devwasm";
            wasmInput = "literate_net.wasm";
            outName = "literate_net";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { CARGO_PROFILE = "devwasm"; extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "literate-net";
              version = "0.1.0";
              description = "iroh endpoint glue for the web host";
              main = "literate_net.js";
              types = "literate_net.d.ts";
              wasmFile = "literate_net_bg.wasm";
            };
          };

          typesetWasm = mkWasmPipeline {
            pname = "literate-typeset-wasm";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p literate-typeset-wasm";
            profileDir = "devwasm";
            wasmInput = "literate_typeset_wasm.wasm";
            outName = "literate_typeset_wasm";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { CARGO_PROFILE = "devwasm"; extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "literate-typeset-wasm";
              version = "0.1.0";
              description = "Typst-backed prose/math baking module";
              main = "literate_typeset_wasm.js";
              types = "literate_typeset_wasm.d.ts";
              wasmFile = "literate_typeset_wasm_bg.wasm";
            };
          };

          nuWasm = mkWasmPipeline {
            pname = "lit-nu";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p lit-nu";
            profileDir = "devwasm";
            wasmInput = "lit_nu.wasm";
            outName = "lit_nu";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { CARGO_PROFILE = "devwasm"; extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "lit-nu";
              version = "0.1.0";
              description = "Nushell engine for the web host";
              main = "lit_nu.js";
              types = "lit_nu.d.ts";
              wasmFile = "lit_nu_bg.wasm";
            };
          };

          pyWasm = mkWasmPipeline {
            pname = "lit-py";
            depsSrc = hostDepsSrc;
            version = "0.1.0";
            src = hostComposedSrc;
            cargoExtraArgs = "--target wasm32-unknown-unknown -p lit-py";
            profileDir = "devwasm";
            wasmInput = "lit_py.wasm";
            outName = "lit_py";
            bindgenCli = hostBindgen;
            extraArgs = wasm32CcArgs // { CARGO_PROFILE = "devwasm"; extraDummyScript = hostDummyRestore; };
            packageJson = wasmPackageJson {
              name = "lit-py";
              version = "0.1.0";
              description = "Python eval surface for the web host";
              main = "lit_py.js";
              types = "lit_py.d.ts";
              wasmFile = "lit_py_bg.wasm";
            };
          };

          # Raw-wasm lane: cargo build -> copy .wasm -> gzip, no bindgen
          # (worklet scope, mirror of `npm run wasm:voice`).
          voiceCargo = craneLib.buildPackage ({
            pname = "literate-voice";
            version = "0.1.0";
            src = ./host/voice;
            cargoExtraArgs = "--locked --target wasm32-unknown-unknown";
            strictDeps = true;
            doCheck = false;
            installPhaseCommand = ''
              mkdir -p $out/lib
              cp target/wasm32-unknown-unknown/release/literate_voice.wasm $out/lib/literate_voice.wasm
            '';
          } // wasm32CcArgs);

          voicePkg = pkgs.runCommand "literate-voice" {
            nativeBuildInputs = [ pkgs.gzip ];
          } ''
            mkdir -p $out
            cp ${voiceCargo}/lib/literate_voice.wasm $out/voice.wasm
            gzip -9kf $out/voice.wasm
          '';
        in
        {
          racer = pkgs.rustPlatform.buildRustPackage {
            pname = "nina-racer";
            version = "0.1.0";
            src = ./host/racer;
            cargoLock.lockFile = ./host/racer/Cargo.lock;
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.oniguruma ];
            doCheck = false;
            meta = {
              description = "Nina's standalone optimal-lap test bench";
              mainProgram = "racer";
            };
          };

          # A real core-cli proof, not a pretend full CLI. The upstream
          # default payload adapters are large and outside this artifact's
          # scope, so this variant removes those optional adapters before
          # resolution and then asks the feature-aware CLI for no defaults.
          lina-core = pkgs.rustPlatform.buildRustPackage {
            pname = "lina-cli-core";
            version = "0.2.0";
            src = lina-src;
            nativeBuildInputs = [ pkgs.python3 ];
            postPatch = ''
              python3 ${./nix/lina-core-patch.py}
              cp ${./nix/lina-core-Cargo.lock} Cargo.lock
            '';
            cargoLock.lockFile = ./nix/lina-core-Cargo.lock;
            cargoBuildFlags = [ "-p" "lina-cli" "--no-default-features" ];
            cargoInstallFlags = [ "-p" "lina-cli" "--no-default-features" ];
            doCheck = false;
            meta = {
              description = "The Mimas command-line core interpreter, without dataframe/darkly/tensor features";
              mainProgram = "lina";
            };
          };

          lina-dataframe = pkgs.rustPlatform.buildRustPackage {
            pname = "lina-cli-dataframe";
            version = "0.2.0";
            src = "${linaDataframeSrc}/mimas";
            cargoLock.lockFile = ./nix/lina-dataframe-Cargo.lock;
            nativeBuildInputs = [ pkgs.pkg-config pkgs.cmake ];
            cargoBuildFlags = [ "-p" "lina-cli" "--no-default-features" "--features" "dataframe" ];
            cargoInstallFlags = [ "-p" "lina-cli" "--no-default-features" "--features" "dataframe" ];
            doCheck = false;
            meta = {
              description = "The Mimas command-line interpreter with the dataframe payload, built from public hard forks";
              mainProgram = "lina";
            };
          };

          racer-wasm-deps = racerWasm.cargoArtifacts;
          racer-wasm-cargo = racerWasm.cargo;
          racer-wasm-stripped = racerWasm.stripped;
          racer-wasm-bindgen = racerWasm.bindgen;
          racer-wasm = racerWasm.pkg;

          cppwasm-deps = cppWasm.cargoArtifacts;
          cppwasm-cargo = cppWasm.cargo;
          cppwasm-stripped = cppWasm.stripped;
          cppwasm-bindgen = cppWasm.bindgen;
          cppwasm = cppWasm.pkg;

          # Composed host-workspace src & deps dummy src, reused by packages and pure Rust checks.
          host-src = hostComposedSrc;
          host-deps-src = hostDepsSrc;

          literate-wasm-deps = literateWasm.cargoArtifacts;
          literate-wasm-cargo = literateWasm.cargo;
          literate-wasm = literateWasm.pkg;

          literate-wasm-lite-deps = literateWasmLite.cargoArtifacts;
          literate-wasm-lite = literateWasmLite.pkg;

          literate-seal-wasm = sealWasm.pkg;
          literate-mls-wasm = mlsWasm.pkg;
          literate-net = netWasm.pkg;
          literate-typeset-wasm = typesetWasm.pkg;
          lit-nu = nuWasm.pkg;
          lit-py = pyWasm.pkg;
          literate-voice = voicePkg;

          # Native packages.
          literate-keeper = craneLib.buildPackage {
            pname = "literate-keeper";
            version = "0.1.0";
            src = hostComposedSrc;
            dummySrc = hostDepsSrc;
            cargoExtraArgs = "-p literate-keeper";
            CARGO_PROFILE = "dev";
            strictDeps = true;
            doCheck = false;
            nativeBuildInputs = [
              pkgs.llvmPackages.clang-unwrapped
              pkgs.llvmPackages.llvm
              pkgs.llvmPackages.lld
              pkgs.pkg-config
            ];
            installPhaseCommand = ''
              mkdir -p $out/bin
              cp target/debug/literate-keeper $out/bin/literate-keeper
            '';
          };

          # deps/iroh is its own workspace; its .cargo/config.toml links
          # x86_64-linux via `clang -fuse-ld=lld`.
          iroh-relay = craneLib.buildPackage {
            pname = "iroh-relay";
            version = "0.1.0";
            src = iroh-src;
            cargoExtraArgs = "--locked -p iroh-relay";
            CARGO_PROFILE = "dev";
            strictDeps = true;
            doCheck = false;
            nativeBuildInputs = [ pkgs.clang pkgs.llvmPackages.lld ];
            installPhaseCommand = ''
              mkdir -p $out/bin
              cp target/debug/iroh-relay $out/bin/iroh-relay
            '';
          };

          default = self.packages.${system}.racer;
        });

      # Honest Nix checks: pure hermetic Rust/Mimas test suites + executable smoke
      # proofs. Chrome E2E, Vite devnet, Android emulator (`impure-env`), and
      # performance benchmarks (`bench`) remain explicitly outside Nix.
      checks = forAllSystems (system:
        let
          pkgs = pkgsFor system;
          rustToolchain = p: p.rust-bin.stable."1.99.1".minimal;
          craneLib = (crane.mkLib pkgs).overrideToolchain rustToolchain;

          hostSrc = self.packages.${system}.host-src;
          hostDeps = self.packages.${system}.host-deps-src;

          hostNativeArgs = {
            CARGO_PROFILE = "dev";
            strictDeps = true;
            nativeBuildInputs = [
              pkgs.llvmPackages.clang-unwrapped
              pkgs.llvmPackages.llvm
              pkgs.llvmPackages.lld
              pkgs.pkg-config
              pkgs.cmake
            ];
          };

          # Shared dependency-compilation layer for all pure host crate tests.
          hostNativeTestPackages = [
            "literate-page"
            "literate-eval"
            "literate-seal"
            "literate-names"
            "literate-ledger"
            "literate-store"
            "literate-typeset"
            "literate-keeper"
            "tsgen"
          ];
          hostNativePkgFlags = pkgs.lib.concatMapStringsSep " " (p: "-p ${p}") hostNativeTestPackages;

          hostNativeTestArtifacts = craneLib.buildDepsOnly (hostNativeArgs // {
            pname = "dsa-host-native-test-deps";
            version = "0.1.0";
            src = hostSrc;
            dummySrc = hostDeps;
            cargoExtraArgs = "${hostNativePkgFlags} --tests";
            doCheck = false;
          });

          # hostComposedSrc intentionally drops host/app and host/quick from
          # workspace members, so the root Cargo.lock still carries their
          # entries; pass --offline (matching hostNativeTestArtifacts and
          # literate-keeper) instead of crane's default --locked.
          mkHostCrateTest = pkg: extraTestArgs: craneLib.cargoTest (hostNativeArgs // {
            pname = "${pkg}-test";
            version = "0.1.0";
            src = hostSrc;
            cargoArtifacts = hostNativeTestArtifacts;
            cargoExtraArgs = "--offline";
            cargoTestExtraArgs = "-p ${pkg}${extraTestArgs}";
          });

          # Pure Mimas core workspace for unit tests (reuses nix/lina-core-Cargo.lock
          # without pulling Polars; restores pretty_assertions dev-dep for vm/compile).
          linaCoreTestSrc = pkgs.runCommand "lina-core-test-src" {
            nativeBuildInputs = [ pkgs.python3 ];
          } ''
            cp -R ${lina-src} $out
            chmod -R u+w $out
            cd $out
            python3 ${./nix/lina-core-patch.py}
            cp ${./nix/lina-core-Cargo.lock} Cargo.lock
            for c in vm compile; do
              printf '\n[dev-dependencies]\npretty_assertions.workspace = true\n' >> "crates/$c/Cargo.toml"
            done
          '';

          linaCoreTestArtifacts = craneLib.buildDepsOnly {
            pname = "lina-core-test-deps";
            version = "0.2.0";
            src = linaCoreTestSrc;
            cargoExtraArgs = "-p lina-parse -p lina-solve -p lina-vm -p lina-compile -p lina-hash --tests";
            CARGO_PROFILE = "dev";
            strictDeps = true;
            doCheck = false;
          };

          mkLinaCoreTest = pkg: craneLib.cargoTest {
            pname = "${pkg}-test";
            version = "0.2.0";
            src = linaCoreTestSrc;
            cargoArtifacts = linaCoreTestArtifacts;
            cargoTestExtraArgs = "-p ${pkg} --lib";
            CARGO_PROFILE = "dev";
            strictDeps = true;
          };

          # Standalone racer native crate test layer.
          racerNativeArtifacts = craneLib.buildDepsOnly {
            pname = "nina-racer-test-deps";
            version = "0.1.0";
            src = ./host/racer;
            cargoExtraArgs = "--locked --tests";
            CARGO_PROFILE = "dev";
            strictDeps = true;
            doCheck = false;
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.oniguruma ];
          };
        in
        {
          # ---- Pure Rust / Mimas unit & solver test suites ----
          lina-parse-test = mkLinaCoreTest "lina-parse";
          lina-solve-test = mkLinaCoreTest "lina-solve";
          lina-vm-test = mkLinaCoreTest "lina-vm";
          lina-compile-test = mkLinaCoreTest "lina-compile";
          lina-hash-test = mkLinaCoreTest "lina-hash";

          literate-page-test = mkHostCrateTest "literate-page" "";
          # --lib runs all ~477 pure hermetic unit tests; tests/it includes
          # git-history replays (pong_replay/brick_replay) and external
          # tools/bots corpus paths outside hostComposedSrc.
          literate-eval-test = mkHostCrateTest "literate-eval" " --lib";
          literate-seal-test = mkHostCrateTest "literate-seal" "";
          literate-names-test = mkHostCrateTest "literate-names" "";
          literate-ledger-test = mkHostCrateTest "literate-ledger" "";
          literate-store-test = mkHostCrateTest "literate-store" "";
          literate-typeset-test = mkHostCrateTest "literate-typeset" "";
          literate-keeper-test = mkHostCrateTest "literate-keeper" "";
          literate-tsgen-test = mkHostCrateTest "tsgen" "";

          racer-test = craneLib.cargoTest {
            pname = "nina-racer-test";
            version = "0.1.0";
            src = ./host/racer;
            cargoArtifacts = racerNativeArtifacts;
            CARGO_PROFILE = "dev";
            strictDeps = true;
            nativeBuildInputs = [ pkgs.pkg-config ];
            buildInputs = [ pkgs.oniguruma ];
          };

          # ---- Executable & WASM smoke proofs ----
          racer-executable = pkgs.runCommand "racer-executable-check" { } ''
            set +e
            ${self.packages.${system}.racer}/bin/racer >racer.out 2>&1
            status=$?
            set -e
            test "$status" -eq 2
            grep -q 'usage: racer' racer.out
            touch $out
          '';

          lina-runs = pkgs.runCommand "lina-run-check" { } ''
            printf 'print("nix-ok");\n' > hello.lina
            ${self.packages.${system}.lina-core}/bin/lina run hello.lina > lina.out
            grep -q '^nix-ok$' lina.out
            touch $out
          '';

          lina-dataframe-runs = pkgs.runCommand "lina-dataframe-run-check" { } ''
            cat >dataframe.lina <<'EOF'
use std::polars::*;
let csv = "name,age
Alice,34
Bob,29
";
let df = from_csv(csv)!;
print(df.filter(col("age") > 30)!.pull("name")!.len());
EOF
            ${self.packages.${system}.lina-dataframe}/bin/lina run dataframe.lina > lina-dataframe.out
            grep -q '^1$' lina-dataframe.out
            touch $out
          '';

          racer-wasm-runs = pkgs.runCommand "racer-wasm-check" {
            nativeBuildInputs = [ pkgs.nodejs_26 ];
          } ''
            cat >check.mjs <<'EOF'
import { readFileSync } from 'node:fs';
const pkg = "${self.packages.${system}.racer-wasm}";
const mod = await import("file://" + pkg + "/racer.js");
mod.initSync({ module: readFileSync(pkg + "/racer_bg.wasm") });
const sim = new mod.JulySim("#####\n#.@F#\n#####\n");
const dims = Array.from(sim.dims());
if (dims[0] !== 5 || dims[1] !== 3 || sim.obs_len() !== 19) {
  throw new Error("unexpected racer wasm shape: " + dims.join(","));
}
console.log("racer-wasm-ok", dims.join(","), sim.obs_len());
EOF
            node check.mjs > racer-wasm.out
            grep -q '^racer-wasm-ok 5,3,2 19$' racer-wasm.out
            test -s ${self.packages.${system}.racer-wasm}/racer_bg.wasm.gz
            touch $out
          '';

          cppwasm-runs = pkgs.runCommand "cppwasm-check" {
            nativeBuildInputs = [ pkgs.nodejs_26 ];
          } ''
            cat >check.mjs <<'EOF'
import { readFileSync } from 'node:fs';
const pkg = "${self.packages.${system}.cppwasm}";
const mod = await import("file://" + pkg + "/literate_cppwasm.js");
mod.initSync({ module: readFileSync(pkg + "/literate_cppwasm_bg.wasm") });
const out = JSON.parse(mod.lina_cpp_transpile("int main() { return 0; }\n"));
if (!out.source || !out.source.includes("fn main()") || !Array.isArray(out.diags)) {
  throw new Error("unexpected cppwasm transpile result");
}
console.log("cppwasm-ok", Object.keys(out).join(","));
EOF
            node check.mjs > cppwasm.out
            grep -q '^cppwasm-ok source,diags,line_map$' cppwasm.out
            test -s ${self.packages.${system}.cppwasm}/literate_cppwasm_bg.wasm.gz
            touch $out
          '';
        });
    };
}
