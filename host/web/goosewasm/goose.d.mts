// Types for the Emscripten module (see README.md).
export interface GooseModule {
    cwrap(name: 'goose_compile_kernels', ret: 'string', args: ['string']): (source: string) => string;
    cwrap(name: 'goose_compile_kernels_named', ret: 'string', args: ['string', 'string']): (source: string, name: string) => string;
}
export default function createGoose(opts?: {
    print?: (s: string) => void;
    printErr?: (s: string) => void;
    locateFile?: (path: string, dir: string) => string;
}): Promise<GooseModule>;
