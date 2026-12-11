// Node.js loader for `host/shokado-wasm/pkg` — used by `scripts/pair.ts` (headless check)
// and Node unit tests. Synchronous once initialized.

import { readFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
    parseBentoCompileJson,
    parseBentoPreflightJson,
    parseBentoVmJson,
    type BentoCompileResult,
    type BentoPreflightResult,
    type BentoVmResult,
} from '../src/shokadowasm.ts';

const here = dirname(fileURLToPath(import.meta.url));
const wasmPath = join(here, '../../shokado-wasm/pkg/literate_shokado_wasm_bg.wasm');

export interface MimasLowerResult {
    ok: boolean;
    version: string;
    ir: string;
    diagnostics: { severity: string; line: number; col: number; message: string }[];
    entries: {
        name: string;
        stage: string;
        workgroup_size: [number, number, number];
        wgsl: string;
        spirv_bytes: number;
        air_bytes: number;
        dxil_bytes: number;
        bindings: unknown[];
    }[];
    functions: unknown[];
}

export interface ShokadoNode {
    version: string;
    compile: (source: string, name?: string) => BentoCompileResult;
    evalVm: (source: string, fnName: string, args: unknown[]) => BentoVmResult;
    preflightCompute: (source: string, entryName: string, config: unknown) => BentoPreflightResult;
    lowerMimas: (source: string, name?: string) => MimasLowerResult;
    evalMimasVm: (source: string, fnName: string, args: unknown[]) => BentoVmResult;
}

let cached: Promise<ShokadoNode> | null = null;

export function shokadoNode(): Promise<ShokadoNode> {
    if (!cached) {
        cached = (async () => {
            if (!existsSync(wasmPath)) {
                throw new Error(`shokado wasm missing at ${wasmPath} — run npm run wasm:shokado`);
            }
            const {
                default: init,
                shokado_compile,
                shokado_eval_mimas_vm,
                shokado_eval_vm,
                shokado_lower_mimas,
                shokado_preflight_compute,
                shokado_version,
            } = await import('../../shokado-wasm/pkg/literate_shokado_wasm.js');
            await init({ module_or_path: readFileSync(wasmPath) });
            return {
                version: shokado_version(),
                compile: (source: string, name = 'card.bento') =>
                    parseBentoCompileJson(shokado_compile(source, name)),
                evalVm: (source: string, fnName: string, args: unknown[]) =>
                    parseBentoVmJson(shokado_eval_vm(source, fnName, JSON.stringify(args))),
                preflightCompute: (source: string, entryName: string, config: unknown) =>
                    parseBentoPreflightJson(
                        shokado_preflight_compute(source, entryName, JSON.stringify(config)),
                    ),
                lowerMimas: (source: string, name = 'kernel.lina') =>
                    JSON.parse(shokado_lower_mimas(source, name)) as MimasLowerResult,
                evalMimasVm: (source: string, fnName: string, args: unknown[]) =>
                    parseBentoVmJson(shokado_eval_mimas_vm(source, fnName, JSON.stringify(args))),
            };
        })();
    }
    return cached;
}
