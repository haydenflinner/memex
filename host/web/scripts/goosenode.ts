// The vendored Goose wasm compiler (goosewasm/) under node. For
// `pair` and the tests. Synchronous once loaded.
import createGoose from '../goosewasm/goose.mjs';
import { parseGooseJson, unshiftDiags, type GooseResult } from '../src/goosewasm.ts';
import { importingCompiler } from '../src/gooseimports.ts';

export async function gooseCompilerNode(): Promise<(source: string, name?: string) => GooseResult> {
    const m = await createGoose({ print: () => {}, printErr: () => {} });
    const compile = importingCompiler(m.cwrap('goose_compile_kernels_named', 'string', ['string', 'string']));
    return (source, name = 'cell') => {
        const { json, shift } = compile(source, name);
        return unshiftDiags(parseGooseJson(json), shift);
    };
}
