// Types for the vendored rapier checkout (deps/rapier → the vite
// 'rapier3d' alias points at the wasm-pack+tsc output the bindings'
// build emits; its own .d.ts files live next to the js but tsc can't
// see through the alias).
declare module 'rapier3d/rapier.js' {
    const RAPIER: any;
    export default RAPIER;
}
declare module 'rapier3d/rapier_wasm3d.js' {
    const init: (input?: unknown) => Promise<unknown>;
    export default init;
}
declare module 'rapier3d/rapier_wasm3d_bg.wasm?url' {
    const url: string;
    export default url;
}
// The wasm module itself (rapierload.ts imports it first to finish its
// instantiation before the glue runs).
declare module 'rapier3d/rapier_wasm3d_bg.wasm' {
    const wasm: unknown;
    export default wasm;
}
