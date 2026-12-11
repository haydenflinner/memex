import type { DurableFn, Fn } from "../runtime/contract.js";
import { type AstNode } from "../runtime/model.js";
import { Native, Obj, PromiseObj, type Value } from "../runtime/objects.js";
import { Interruption } from "../runtime/signals.js";
/** A plain JSON value, as a snapshot holds it. */
export type Json = null | boolean | number | string | ReadonlyArray<Json> | {
    readonly [key: string]: Json;
};
/**
 * A value inside a record: a JSON primitive, or a tag (an array whose first item says what it is):
 * - `["u"]` undefined, `["n", "NaN" | "Infinity" | "-Infinity" | "-0"]` a number JSON cannot spell, `["-"]` an absent
 *   field, `["h"]` an array hole, `["b", digits]` a BigInt in hexadecimal with an optional `-`;
 * - `["s", name]` an interpreter symbol;
 * - `["i", name]` a built-in or host global, unchanged since the runtime was made;
 * - `["a", source, index]` an AST node (a call site, an error's location);
 * - `["x", data]` something the VM names itself (compiled code, by source and function index);
 * - `["r", id]` another record.
 */
export type Encoded = string | number | boolean | null | ReadonlyArray<Json>;
/** One object of the graph. `t` says how to read the rest. */
export type Record = {
    readonly t: string;
    readonly [field: string]: Json;
};
/** A saved state can't be read, or doesn't fit this runtime. */
export declare class SnapshotError extends Error {
    readonly name = "SnapshotError";
}
/**
 * Where a function inside a value a host function returned came from, so a saved state can name it instead of losing
 * it: the host function whose `snapshot` hooks save that value (`owner`, by label), the value (`root`), and the path
 * from there to the function.
 */
export type HostOrigin = {
    readonly owner: string;
    readonly root: object;
    readonly path: ReadonlyArray<string | number>;
    /** What the program calls it, for its errors (`fetch.text`). */
    readonly label: string;
};
/**
 * How a run meets its host globals (see `hostGlobals`): values crossing in each direction, calling host functions, and
 * saving and restoring the functions inside values they returned.
 */
export type HostBridge = {
    /** What a saved state must find again on resume: the host functions with `snapshot` hooks, and the namespaces. */
    readonly shape: ReadonlyArray<string>;
    /**
     * Program values as host values, for a call's arguments. When the runtime awaits promises in arguments, one that
     * hasn't fulfilled goes in `waiting` instead, and the arguments are to cross again once it settles. A function
     * inside a result crosses back as its host function and is added to `back`; without `back` it is treated like any
     * function.
     */
    readonly toHost: (values: ReadonlyArray<Value>, label: string, waiting: Array<PromiseObj>, back: Array<Function> | undefined) => ReadonlyArray<unknown>;
    /** A host value as a program value, for what a call returned; `owner`'s `snapshot` hooks can save it. */
    readonly fromHost: (value: unknown, label: string, owner: string | undefined) => Value;
    /** What a call's failure is to the program. */
    readonly failure: (reason: unknown, label: string) => unknown;
    /** Whether a call's result is still pending: a Promise or `HostWork`. */
    readonly isPending: (value: unknown) => boolean;
    /** Calls a host function now: its value, what it left pending, or the `HostWork` to block on. */
    readonly invoke: (fn: Fn<unknown>, args: ReadonlyArray<unknown>, key: string, label: string) => {
        readonly kind: "value";
        readonly value: unknown;
    } | {
        readonly kind: "pending" | "block";
        readonly work: unknown;
    };
    /** The host function at `path` among the run's host globals, for a resumed call. */
    readonly resolve: (path: ReadonlyArray<string>) => Fn<unknown> | DurableFn<unknown> | undefined;
    /** Where a program function wrapping a host function came from, when its owner can save it. */
    readonly origin: (value: object) => HostOrigin | undefined;
    /** A returned value as its owner saves it. */
    readonly encode: (owner: string, root: object) => unknown;
    /** A returned value back from what `encode` gave. */
    readonly decode: (owner: string, data: unknown) => object;
    /** Makes `target`, a restored program function, call the host function `origin` leads to. */
    readonly rewrap: (target: Native, origin: HostOrigin) => void;
};
/** What the encoder asks of the runtime whose state it saves. */
export type EncodeEnv = {
    /** The name of a built-in or host global object. */
    readonly nameOf: (value: Obj) => string | undefined;
    /** Whether a named object is still as the runtime made it, so its name alone restores it. */
    readonly unchanged: (value: Obj) => boolean;
    /** The anchors: objects the restored runtime already has, filled in place (the VM, its scheduler, ...). */
    readonly anchorOf: (value: object) => string | undefined;
    readonly nodeId: (node: AstNode) => readonly [source: string, index: number] | undefined;
    /** Values with no data form are reported here; strict encoding throws on the first instead. */
    readonly lost: Array<string>;
    readonly strict: boolean;
    readonly hosts?: HostBridge | undefined;
    /** More classes to save (the VM's frames and closures), after the built-in ones. */
    readonly specs?: ReadonlyArray<ClassSpec> | undefined;
    /** The data the VM names an object or symbol by, saved as `["x", data]`, instead of copying it. */
    readonly external?: ((value: object | symbol) => Json | undefined) | undefined;
};
/** What the decoder asks of the fresh runtime it restores into. */
export type DecodeEnv = {
    readonly named: (name: string) => Obj | undefined;
    readonly anchor: (name: string) => object | undefined;
    readonly node: (source: string, index: number) => AstNode | undefined;
    /** An `Interruption`. */
    readonly interruption: () => Interruption;
    readonly hosts?: HostBridge | undefined;
    readonly specs?: ReadonlyArray<ClassSpec> | undefined;
    /** What `EncodeEnv.external` named. */
    readonly external?: ((data: Json) => unknown) | undefined;
};
/** How one class saves: its own fields in order, and how a restored instance is made whole. */
export type ClassSpec = {
    readonly name: string;
    readonly ctor: Function;
    /** Saved fields, in the order a constructor makes them. */
    readonly fields: ReadonlyArray<string>;
    /** Own fields that are not saved: caches and runtime configuration, set to `reset`'s values. */
    readonly skip?: ReadonlyArray<string>;
    /** Own fields with the same value on every instance. */
    readonly constants?: Readonly<{
        [field: string]: unknown;
    }>;
    /** An `Obj`: its prototype, extensibility, and properties are saved too. */
    readonly obj?: boolean;
    /** The restored runtime already has this object; it is filled in place. */
    readonly anchor?: string;
    /** Sets fields that are not saved, once the saved ones are in. */
    readonly reset?: (value: never) => void;
    /** The saved fields' values, when they are not the own fields as they are (a frame saves its live registers only). */
    readonly view?: (value: never) => ReadonlyArray<unknown>;
};
/** The names of every class with a codec: a build that saves a different set cannot read this one's snapshots. */
export declare const codecShape: (extra?: ReadonlyArray<ClassSpec>) => string;
/** Encodes everything reachable from `roots`: the roots' values and the records they refer to. */
export declare const encode: (roots: ReadonlyArray<unknown>, env: EncodeEnv) => {
    readonly roots: Array<Encoded>;
    readonly records: Array<Record>;
};
/** Rebuilds the graph `encode` saved, filling anchors in place: the decoded roots. */
export declare const decode: (saved: {
    readonly roots: ReadonlyArray<unknown>;
    readonly records: ReadonlyArray<unknown>;
}, env: DecodeEnv) => Array<unknown>;
