import type { Node } from "acorn";
import type { ErrorType } from "./intrinsics.js";
import type { ErrorObj, Value } from "./objects.js";
/**
 * A diagnostic's category: one of the language's (`ParseError`, `UnsupportedSyntax`, `InvalidDataValue`,
 * `TimeoutExceeded`, `ExecutionFailure`, `Truncated`), or one a host function gives with `Host.fail`.
 */
export type DiagnosticKind = string;
/** A program's failure or warning, as plain data. */
export type Diagnostic = {
    readonly kind: DiagnosticKind;
    readonly message: string;
    readonly location?: {
        readonly line: number;
        readonly column: number;
    };
    readonly suggestions?: ReadonlyArray<string>;
};
/** Any parsed node; the compiler narrows on `type`, and diagnostics read `loc`. */
export type AstNode = Node;
/** A global binding: globals are immutable per run, and top-level declarations are the program's own locals. */
export type Binding = {
    readonly value: Value;
};
export type GeneratorRequestKind = "next" | "return" | "throw";
export declare const AsyncIteratorSymbol: unique symbol;
export declare const IteratorSymbol: unique symbol;
export declare const ToPrimitiveSymbol: unique symbol;
export declare const ToStringTagSymbol: unique symbol;
/** The well-known symbols programs can use as keys; the others throw when read from `Symbol`. */
export declare const wellKnownSymbols: ReadonlySet<symbol>;
export declare class Throw {
    readonly value: Value;
    constructor(value: Value);
}
/**
 * A failure raised by the interpreter or a built-in. It travels as a defect and becomes one program Error object
 * the first time a handler observes it, so every observer of the same failure sees the same value.
 */
export declare class PendingThrow {
    /** The JS error class a program sees when it catches this failure. */
    readonly type: ErrorType;
    readonly message: string;
    readonly kind: DiagnosticKind;
    readonly suggestions?: ReadonlyArray<string> | undefined;
    node?: AstNode;
    value?: ErrorObj;
    constructor(
    /** The JS error class a program sees when it catches this failure. */
    type: ErrorType, message: string, node?: AstNode, kind?: DiagnosticKind, suggestions?: ReadonlyArray<string> | undefined);
}
/**
 * A failure a host function raises with its own diagnostic `kind` and `suggestions` (see `Host.fail`). It reaches the
 * program as an Error with its message, and a result as a diagnostic of its kind.
 */
export declare class HostFailure extends Error {
    readonly kind: DiagnosticKind;
    readonly suggestions: ReadonlyArray<string>;
    constructor(kind: DiagnosticKind, message: string, suggestions?: ReadonlyArray<string>);
}
/**
 * A host value a restored run cannot have back: a function an extension returned, or what a host function returned,
 * which have no data form. Using it fails with `lostError`.
 */
export declare class Lost {
    readonly description: string;
    constructor(description: string);
}
/** What using a value lost to a suspend throws. */
export declare const lostError: (description: string, node?: AstNode) => PendingThrow;
export declare const typeError: (message: string, node?: AstNode) => PendingThrow;
export declare const invalidData: (message: string, node?: AstNode) => PendingThrow;
export declare const rangeError: (message: string, node?: AstNode) => PendingThrow;
export declare const referenceError: (message: string, node?: AstNode) => PendingThrow;
export declare const syntaxError: (message: string, node?: AstNode) => PendingThrow;
export declare const uriError: (message: string, node?: AstNode) => PendingThrow;
export declare const supportedSyntaxMessage = "This is a restricted JavaScript-like language. Supported: plain and async functions, data literals, destructuring, standard control flow, await and Promise, and built-ins such as Array, Object, Math, JSON, Date, RegExp, Map, Set, and URL. Unsupported: private class members and custom Symbols.";
export declare const sourceLocation: (node: AstNode) => {
    readonly line: number;
    readonly column: number;
};
export declare const formatLocation: (location?: {
    readonly line: number;
    readonly column: number;
}) => string;
