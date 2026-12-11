import { ErrorObj, Obj, type Value } from "./objects.js";
export declare const errorTypes: readonly ["Error", "TypeError", "RangeError", "SyntaxError", "ReferenceError", "EvalError", "URIError", "AggregateError"];
export type ErrorType = (typeof errorTypes)[number];
export declare const isErrorType: (name: string) => name is ErrorType;
declare const builtins: readonly ["Object", "Function", "Array", "String", "Number", "BigInt", "Boolean", "Symbol", "Date", "RegExp", "Map", "Set", "WeakMap", "WeakSet", "URL", "URLSearchParams", "Headers", "Uint8Array", "Buffer", "TextEncoder", "TextDecoder", "Promise", "PromiseLike", "Iterator", "IteratorHelper", "AsyncIterator", "Generator", "AsyncGenerator", "AsyncFromSyncIterator"];
/**
 * The built-in prototype objects of one runtime, allocated empty in dependency order. The globals populate them
 * and attach their constructors when the runtime is built.
 */
export type Builtins = Readonly<Record<(typeof builtins)[number] | ErrorType, Obj>>;
/** A new error; its `stack` is `name: message` as of its first read, then `trace`, the `    at` lines where it was made. */
export declare const createErrorValue: (prototype: Obj, message: string | undefined, trace?: string) => ErrorObj;
/** The prototype a primitive reads its methods from without being boxed; none for null and undefined. */
export declare const primitivePrototype: (builtins: Builtins, value: Value) => Obj | undefined;
export declare const createBuiltins: () => Builtins;
export {};
