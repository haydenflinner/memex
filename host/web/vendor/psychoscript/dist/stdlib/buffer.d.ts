import { type Builtins } from "../runtime/intrinsics.js";
import type { Interpreter } from "../runtime/interpreter.js";
import { Bytes } from "../runtime/objects.js";
/** A Node Buffer: a Uint8Array whose text conversions default to UTF-8. */
export declare class BufferObj extends Bytes {
    toString(): string;
    toHost(): Buffer<ArrayBuffer>;
    derive(builtins: Builtins, bytes: Uint8Array): BufferObj;
    inspect(): string;
}
export declare const bufferGlobal: <R>(ctx: Interpreter<R>) => import("../runtime/objects.js").Native;
