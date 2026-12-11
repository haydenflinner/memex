export const AsyncIteratorSymbol = Symbol("Symbol.asyncIterator");
export const IteratorSymbol = Symbol("Symbol.iterator");
export const ToPrimitiveSymbol = Symbol("Symbol.toPrimitive");
export const ToStringTagSymbol = Symbol("Symbol.toStringTag");
/** The well-known symbols programs can use as keys; the others throw when read from `Symbol`. */
export const wellKnownSymbols = new Set([
    AsyncIteratorSymbol,
    IteratorSymbol,
    ToPrimitiveSymbol,
    ToStringTagSymbol,
]);
export class Throw {
    value;
    constructor(value) {
        this.value = value;
    }
}
/**
 * A failure raised by the interpreter or a built-in. It travels as a defect and becomes one program Error object
 * the first time a handler observes it, so every observer of the same failure sees the same value.
 */
export class PendingThrow {
    type;
    message;
    kind;
    suggestions;
    node;
    value;
    constructor(
    /** The JS error class a program sees when it catches this failure. */
    type, message, node, kind = "ExecutionFailure", suggestions) {
        this.type = type;
        this.message = message;
        this.kind = kind;
        this.suggestions = suggestions;
        if (node)
            this.node = node;
    }
}
/**
 * A failure a host function raises with its own diagnostic `kind` and `suggestions` (see `Host.fail`). It reaches the
 * program as an Error with its message, and a result as a diagnostic of its kind.
 */
export class HostFailure extends Error {
    kind;
    suggestions;
    constructor(kind, message, suggestions = []) {
        super(message);
        this.kind = kind;
        this.suggestions = suggestions;
    }
}
/**
 * A host value a restored run cannot have back: a function an extension returned, or what a host function returned,
 * which have no data form. Using it fails with `lostError`.
 */
export class Lost {
    description;
    constructor(description) {
        this.description = description;
    }
}
/** What using a value lost to a suspend throws. */
export const lostError = (description, node) => new PendingThrow("TypeError", `${description} came from the host and was lost when the run was suspended; get it again after resuming.`, node);
const failure = (type, kind) => (message, node) => new PendingThrow(type, message, node, kind);
export const typeError = failure("TypeError");
export const invalidData = failure("TypeError", "InvalidDataValue");
export const rangeError = failure("RangeError");
export const referenceError = failure("ReferenceError");
export const syntaxError = failure("SyntaxError");
export const uriError = failure("URIError");
// Orient the program's author rather than enumerate JavaScript; interpreter-support.md is the full matrix.
export const supportedSyntaxMessage = "This is a restricted JavaScript-like language. Supported: plain and async functions, data literals, destructuring, standard control flow, await and Promise, and built-ins such as Array, Object, Math, JSON, Date, RegExp, Map, Set, and URL. Unsupported: private class members and custom Symbols.";
// Acorn lines are 1-based and its columns are 0-based. Diagnostics use 1-based columns of the submitted source.
export const sourceLocation = (node) => ({
    line: node.loc?.start.line ?? 1,
    column: (node.loc?.start.column ?? 0) + 1,
});
export const formatLocation = (location) => location ? ` (line ${location.line}, col ${location.column})` : "";
