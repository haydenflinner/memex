// Stands in for host/racer/pkg when it has not been built (vite.config.ts
// points `racer/` here). world3d.ts imports the racer module statically,
// so without this every world page would fail to load, not only the
// `world::jcar` ones. init resolves; a JulySim says how to get the real
// build. `npm run wasm:racer:release` builds it (setup-worktree.sh step 6
// does it on a fresh worktree). (🧊/racer-wasm)
export default async function initRacer() {
    return {};
}
export class JulySim {
    constructor() {
        throw new Error('racer is not built here (npm run wasm:racer:release in host/web)');
    }
}
