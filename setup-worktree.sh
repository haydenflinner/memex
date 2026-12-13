#!/bin/sh
# Materialize a fresh worktree: everything it needs that the parent's
# git does not carry.
#
#   ./setup-worktree.sh                 # materialize everything
#   ./setup-worktree.sh --pkgs          # clone only the wasm packages
#   ./setup-worktree.sh --pkgs --force  # re-clone them (agent-worktree --refresh)
#
# Three layers:
#
#  1. `git submodule update --init` — every vendored dep at the SHA the
#     parent commit pins (.gitmodules). Clones borrow objects from the
#     canonical checkout (--reference), so SHAs that exist only locally
#     — commits not yet pushed to the forks — still resolve, and big
#     deps (three.js, rapier) don't re-download.
#
#  2. No sibling checkouts: the former external path deps are pinned
#     submodules under `deps/` (`kurbo`, `nushell`, `rust-handwriting`,
#     `oar-ocr`, `fennel-eval`), so a fresh worktree resolves cargo and
#     vite paths inside its own checkout.
#
#  3. The generated wasm packages vite imports (`*/pkg` dirs — wasm-pack
#     output, untracked). Cloned copy-on-write from the canonical
#     checkout. Without them vite 500s on /@vite/lazy and the page never
#     boots — the D6 papercut.
#
# Migrating an old symlink-farm worktree: the script removes symlinks
# that shadow submodule paths, so run it before merging the submodule
# commit.
#
# Env: DSA_CANONICAL overrides the canonical checkout (default: the
# first entry of `git worktree list`, i.e. the main working tree).

set -e
cd "$(dirname "$0")"

CANON=${DSA_CANONICAL:-}
if [ -z "$CANON" ]; then
    CANON=$(git worktree list --porcelain | sed -n 's/^worktree //p' | head -1)
fi
echo "canonical checkout: $CANON"

PKGS_ONLY=
FORCE=
for a in "$@"; do
    case "$a" in
        --pkgs) PKGS_ONLY=1 ;;
        --force) FORCE=1 ;;
        *) echo "usage: ./setup-worktree.sh [--pkgs] [--force]" >&2; exit 2 ;;
    esac
done

# -- generated wasm packages (D6) ---------------------------------------------

# The vite page imports the sibling packages wasm-pack emits into */pkg —
# generated output git does not carry. The canonical checkout is the
# build site; a worktree clones its pkgs copy-on-write (`cp -cR`, plain
# `cp -R` off-APFS). A pkg the canonical also lacks is named: missing
# pkgs are the D6 failure — vite 500s on /@vite/lazy and `__lit` never
# sets, so the boot timeout reads as a bundling error when it is not.
PKGS="host/wasm/pkg host/wasm/pkg-lite host/net/pkg host/seal-wasm/pkg
host/mls-wasm/pkg host/typeset-wasm/pkg host/nu/pkg host/py/pkg host/cppwasm/pkg host/shokado-wasm/pkg
host/voice/pkg"

clone_pkgs() {
    if [ "$CANON" -ef . ] 2>/dev/null; then
        echo "wasm pkgs: this is the canonical checkout — nothing to clone"
        return 0
    fi
    missing=""
    for d in $PKGS; do
        if [ -n "$FORCE" ]; then
            rm -rf "$d"
        elif [ -d "$d" ]; then
            continue
        fi
        if [ -d "$CANON/$d" ]; then
            mkdir -p "$(dirname "$d")"
            cp -cR "$CANON/$d" "$d" 2>/dev/null || cp -R "$CANON/$d" "$d"
            echo "wasm pkg $d: cloned from canonical"
        else
            missing="$missing $d"
        fi
    done
    # A clone keeps the canonical's mtimes, but this checkout's sources all
    # carry the checkout time, so by mtime every clone looks stale and
    # e2e/serve.js would start a release rebuild. Stamp the literate-wasm
    # clones with the canonical's source digest when the canonical package
    # is newer than its sources; serve.js then compares content.
    if command -v node >/dev/null 2>&1; then
        node host/web/scripts/wasm-stamp.mjs --adopt "$CANON" host/wasm/pkg host/wasm/pkg-lite || true
        # Side packages the same: every one is <crate>/pkg, so the crate
        # dir falls out of the pkg path. crateDigest covers each crate's
        # own closure; the same newer-than-sources proof applies.
        for d in $PKGS; do
            case "$d" in
                host/wasm/pkg|host/wasm/pkg-lite) continue ;;
            esac
            if [ -d "$d" ] && [ ! -f "$d/SOURCES" ]; then
                node host/web/scripts/wasm-stamp.mjs --adopt-crate "$CANON" "${d%/pkg}" "$d" || true
            fi
        done
    fi
    if [ -n "$missing" ]; then
        echo "wasm pkgs MISSING in canonical too:$missing" >&2
        echo "  vite will 500 on /@vite/lazy and the page never boots (D6)." >&2
        echo "  Build them once in the canonical checkout: host/web npm run wasm*" >&2
    fi
}

if [ -n "$PKGS_ONLY" ]; then
    clone_pkgs
    exit 0
fi

# -- 1. vendored submodules -------------------------------------------------

# Old worktrees parked a symlink where a submodule now lives; a link
# would shadow the checkout (and block merges), so drop it first.
git config -f .gitmodules --get-regexp 'submodule\..*\.path' 2>/dev/null |
while read -r _ path; do
    if [ -L "$path" ]; then
        echo "removing symlink at $path (was the shared-checkout hack)"
        rm "$path"
    fi
done

# Every dep clones shallow: one `fetch --depth 1 <url> <sha>` of the
# recorded pin, no history. (`git submodule update --depth` can't do
# this — the helper drops --depth on its pin fetch and pulls the full
# ancestry.) A pin that never reached the remote — an unpushed local
# commit — falls back to fetching from the canonical checkout.
# `git fetch --unshallow` inside a submodule gets history back.
git submodule init
git submodule status 2>/dev/null | while read -r line; do
    sha=$(echo "$line" | awk '{print $1}' | tr -d '+-')
    path=$(echo "$line" | awk '{print $2}')
    [ -n "$path" ] || continue
    # `update = none` in .gitmodules marks an on-demand submodule (a large
    # vendored tree few lanes need, like deps/prima.cpp). It is fetched only
    # by `git submodule update --init --checkout <path>`.
    [ "$(git config -f .gitmodules --get "submodule.$path.update" 2>/dev/null)" = none ] && continue
    # Skip only when the checkout already sits on the pin; a killed
    # clone leaves a .git behind, so existence alone can't skip.
    [ "$(git -C "$path" rev-parse -q --verify HEAD 2>/dev/null)" = "$sha" ] && continue
    url=$(git config -f .gitmodules --get "submodule.$path.url" 2>/dev/null)
    mkdir -p "$(dirname "$path")"
    if [ ! -e "$path/.git" ]; then
        mkdir -p "$path"
        git -C "$path" init -q
    fi
    git -C "$path" remote get-url origin >/dev/null 2>&1 ||
        git -C "$path" remote add origin "$url"
    git -C "$path" fetch -q --depth 1 origin "$sha" ||
        git -C "$path" fetch -q --depth 1 "$CANON/$path" "$sha" ||
        git -C "$path" fetch -q "$CANON/$path" "$sha" ||
        git -C "$path" fetch -q --depth 1 origin ||
        { echo "$path: cannot fetch pin $sha — push it to the fork"; continue; }
    # The last fallback fetches the default branch, which may not hold the
    # pin. A pin that will not check out is skipped like one that will not
    # fetch; under `set -e` it used to stop the whole setup, and every
    # submodule after it stayed empty (a fresh clone without gpui-kit).
    git -C "$path" checkout -q --detach "$sha" 2>/dev/null ||
        { echo "$path: cannot check out pin $sha — push it to the fork"; continue; }
    git submodule absorbgitdirs "$path" >/dev/null 2>&1 || true
    echo "$path: $(git -C "$path" rev-parse --short HEAD)"
done

# -- 3. generated wasm packages ------------------------------------------------

# Runs after the submodule checkout. The function and the package list
# live at the top of this script, next to the --pkgs standalone mode.
clone_pkgs

# -- 4. web toolchain ---------------------------------------------------------

# node_modules backs `npm run wasm*`, tsc and the e2e scripts — real
# deps fetch, not a check. Skipped once node_modules exists.
if [ -f host/web/package.json ]; then
    # Cloned node_modules (agent-worktree cp -c) always "exists" but can
    # predate the lockfile — every locked package must sit in
    # node_modules at its locked version (optional platform packages
    # skipped). A missing package like pdfjs-dist otherwise surfaces as
    # a mysterious vite UNRESOLVED_IMPORT two lanes later.
    stale=0
    [ -d host/web/node_modules ] || stale=1
    if [ "$stale" = 0 ]; then
        node -e '
const lock = require("./host/web/package-lock.json").packages || {};
const fs = require("fs");
for (const [path, meta] of Object.entries(lock)) {
  if (!path || meta.optional) continue;
  const pj = "host/web/" + path + "/package.json";
  try { if (JSON.parse(fs.readFileSync(pj)).version !== meta.version) process.exit(1); }
  catch { process.exit(1); }
}' || stale=1
    fi
    if [ "$stale" = 1 ]; then
        echo "host/web: npm ci (node_modules missing or stale vs package-lock.json)"
        (cd host/web && npm ci)
    fi
fi

# -- 4b. ejected TypeScript/Svelte files (tsgen-eject via CoW artifact cache) --

# `.gen.{ts,svelte.ts,svelte,test.ts}` files are NOT committed in git; the
# build graph materializes them from `host/web/{rules,nina,components,stores}`
# via APFS CoW cache (~50ms warm) or `tools/tsgen sync` (cold).
if [ "${DSA_BOOTSTRAP_LINA:-}" = 1 ]; then
    # A fresh remote checkout has the runner shim but no compiler.
    if [ ! -x host/target/debug/lina ] && [ ! -x lina/target/debug/lina ]; then
        ./tools/build-lock cargo build --locked --manifest-path lina/Cargo.toml -p lina-cli
    fi
    ./tools/memex verify tsgen-eject
elif [ -x ./tools/nina ]; then
    echo "host/web: materializing ejected .gen.* files (tools/nina verify tsgen-eject)"
    ./tools/nina verify tsgen-eject ||
        echo "host/web: tsgen-eject deferred (run ./tools/nina verify tsgen-eject once lina/cargo are ready)"
elif [ -x ./tools/tsgen ]; then
    echo "host/web: materializing ejected .gen.* files (tools/tsgen sync)"
    ./tools/tsgen sync || true
fi

# -- 5. ctags symbol index ----------------------------------------------------

# ./.ctags.d holds optlib langdefs for Mimas (.lina/.lina) and Typst
# (.typ/.memex, including #r("id") requirement ids and #gl/#term vocab);
# uctags auto-loads them from the worktree root. Runs after submodule
# checkout so --recurse-submodules sees the vendored sources. .json is
# excluded: its parser tags every key of every package-lock. The evalgame
# import is excluded too: it is a served reference tree full of saved web
# bundles, not source the host links against, and it dominates the scan.
if command -v ctags >/dev/null 2>&1; then
    git ls-files --recurse-submodules | grep -v '\.json$' | grep -v '^deps/fennel-eval/' |
        ctags -L - -f tags --extras=+F &&
        echo "tags: $(grep -vc '^!' tags) entries"
else
    echo "ctags not found — skipping tags index (brew install universal-ctags)"
fi

echo
git submodule status

# -- 6. tree-sitter-mimas parser ------------------------------------------------

# tools/tree-sitter-lina is a real tree-sitter grammar for Mimas.
# Building it produces lina.dylib, which sgconfig.yml registers as an
# ast-grep custom language: `ast-grep --custom-languages allow scan`
# then runs structural queries over .lina. Parser generation is a
# grammar-JS compile, seconds, no cargo.
if command -v tree-sitter >/dev/null 2>&1; then
    (cd tools/tree-sitter-lina && tree-sitter generate && tree-sitter build) &&
        echo "tree-sitter-mimas: built lina.dylib"
else
    echo "tree-sitter CLI not found — skipping mimas parser (brew install tree-sitter)"
fi

# -- 7. racer wasm ----------------------------------------------------------------

# host/racer is a standalone crate (crates.io deps only, no sibling
# checkouts), and world3d.ts imports its wasm for `world::jcar` props.
# Without a build the dev server falls back to src/racerstub-pkg, and
# games/racerjuly and every jcar prop say "racer is not built here". The
# build is a release wasm-pack of the one crate, under the build lock.
# (🧊/racer-wasm)
RACER_WASM=host/racer/pkg/racer_bg.wasm
if [ ! -s "$RACER_WASM" ] || [ "$(wc -c < "$RACER_WASM")" -le 8 ]; then
    if command -v wasm-pack >/dev/null 2>&1 && [ -d host/web/node_modules ]; then
        echo "host/racer: building the racer wasm (npm run wasm:racer:release)"
        (cd host/web && ../../tools/build-lock npm run wasm:racer:release) ||
            echo "host/racer: build failed; world pages use the racer stub until it is built"
    else
        echo "host/racer: wasm-pack or node_modules missing; world pages use the racer stub"
    fi
fi
