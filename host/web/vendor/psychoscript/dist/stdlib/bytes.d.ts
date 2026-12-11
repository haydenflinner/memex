import { Obj, type Value } from "../runtime/objects.js";
import type { Interpreter } from "../runtime/interpreter.js";
export declare const finishBytes: (bytes: Uint8Array, into: Obj, offset: number) => Value;
export declare const uint8ArrayGlobal: <R>(ctx: Interpreter<R>) => import("../runtime/objects.js").Native;
export declare const textEncoderGlobal: <R>(ctx: Interpreter<R>) => import("../runtime/objects.js").Native;
export declare class TextDecoderObj extends Obj {
    readonly decoder: TextDecoder;
    readonly ignoreBOM: boolean;
    queued: Uint8Array;
    seen: boolean;
    constructor(proto: Obj, decoder: TextDecoder, ignoreBOM: boolean);
    decode(bytes: Uint8Array, stream: boolean): string;
}
export declare const textDecoderGlobal: <R>(ctx: Interpreter<R>) => import("../runtime/objects.js").Native;
