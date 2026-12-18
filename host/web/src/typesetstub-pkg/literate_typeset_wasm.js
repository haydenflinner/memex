// Stands in for host/typeset-wasm/pkg when it has not been built
// (vite.config.ts points `literate-typeset-wasm-pkg/` here). Loading fails
// on purpose: the typeset client then marks itself down and the eval
// worker bakes prose, as it did before ⚡/typeset-module. Build the real
// module with `npm run wasm:typeset` and restart the dev server.
const missing = () => {
    throw new Error('typeset module not built (npm run wasm:typeset)');
};
export default async function init() {
    return missing();
}
export const typeset = missing;
export const typesetSvg = missing;
export const typesetPages = missing;
export const typesetPrint = missing;
export const typesetPdf = missing;
export const typesetCheck = missing;
export const typesetMemoryBytes = missing;
export const typesetAddFont = missing;
export const typesetAddPackage = missing;
export const typesetAddPackageFile = missing;
export const typesetHasPackage = missing;
