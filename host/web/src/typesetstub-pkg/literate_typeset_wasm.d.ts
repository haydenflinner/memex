/* tslint:disable */
/* eslint-disable */

/**
 * Raster bake: `markup` wrapped at `w` page units, `ppp` px per unit
 * (clamped 1..8), `ink` the default text fill. `files_json` is the
 * `{name: base64}` map from `filesForMarkup`, or nothing. A
 * `view_y0`/`view_y1` pair (document pt) rasterizes only that window.
 * Returns the `typesetMarkup` JSON.
 */
export function typeset(markup: string, w: number, ink?: string | null, ppp?: number | null, files_json?: string | null, view_y0?: number | null, view_y1?: number | null): string;

/**
 * Push a font blob (TTF/OTF/TTC) into this module's typesetter, present
 * and future. Returns the number of faces parsed.
 */
export function typesetAddFont(data: Uint8Array): number;

/** Register a runtime Typst package (`{relPath: base64}` JSON). */
export function typesetAddPackage(spec: string, files_json: string): number;

/** Register one file of a runtime Typst package. */
export function typesetAddPackageFile(spec: string, rel_path: string, data: Uint8Array): number;

/** Whether a runtime Typst package is already registered. */
export function typesetHasPackage(spec: string): boolean;

/**
 * Vector bake: the `typesetSvg` JSON for `markup` at width `w`.
 */
export function typesetSvg(markup: string, w: number, ink?: string | null, files_json?: string | null): string;

/** Vector bake of a complete Typst document, one SVG per fixed page. */
export function typesetPages(source: string, files_json?: string | null): string;

/** Vector proof pages plus PDF bytes for a complete Typst document. */
export function typesetPrint(source: string, files_json?: string | null): string;

/** PDF bytes for a complete Typst document. */
export function typesetPdf(source: string, files_json?: string | null): string;

/** Typst's errors for prose `markup` as the diagnostics JSON. */
export function typesetCheck(prelude: string, markup: string, full: boolean): string;

/** Current wasm linear memory in bytes. */
export function typesetMemoryBytes(): number;

export type InitInput = RequestInfo | URL | Response | BufferSource | WebAssembly.Module;

export interface InitOutput {
    readonly memory: WebAssembly.Memory;
    readonly typeset: (a: number, b: number, c: number, d: number, e: number, f: number, g: number, h: number, i: number, j: number, k: number, l: number, m: number) => [number, number, number, number];
    readonly typesetAddFont: (a: number, b: number) => number;
    readonly typesetSvg: (a: number, b: number, c: number, d: number, e: number, f: number, g: number) => [number, number, number, number];
    readonly __wbindgen_externrefs: WebAssembly.Table;
    readonly __wbindgen_malloc: (a: number, b: number) => number;
    readonly __wbindgen_realloc: (a: number, b: number, c: number, d: number) => number;
    readonly __externref_table_dealloc: (a: number) => void;
    readonly __wbindgen_free: (a: number, b: number, c: number) => void;
    readonly __wbindgen_start: () => void;
}

export type SyncInitInput = BufferSource | WebAssembly.Module;

/**
 * Instantiates the given `module`, which can either be bytes or
 * a precompiled `WebAssembly.Module`.
 *
 * @param {{ module: SyncInitInput }} module - Passing `SyncInitInput` directly is deprecated.
 *
 * @returns {InitOutput}
 */
export function initSync(module: { module: SyncInitInput } | SyncInitInput): InitOutput;

/**
 * If `module_or_path` is {RequestInfo} or {URL}, makes a request and
 * for everything else, calls `WebAssembly.instantiate` directly.
 *
 * @param {{ module_or_path: InitInput | Promise<InitInput> }} module_or_path - Passing `InitInput` directly is deprecated.
 *
 * @returns {Promise<InitOutput>}
 */
export default function __wbg_init (module_or_path?: { module_or_path: InitInput | Promise<InitInput> } | InitInput | Promise<InitInput>): Promise<InitOutput>;
