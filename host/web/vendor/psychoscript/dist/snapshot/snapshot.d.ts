import type { Interpreter } from "../runtime/interpreter.js";
import { type Encoded, type Json, type Record, SnapshotError } from "./codec.js";
export { SnapshotError };
/** A snapshot as bytes: UTF-8 JSON. */
export declare const toBytes: (snapshot: Snapshot) => Uint8Array;
/** Reads bytes `toBytes` wrote; `restore` checks what they hold. */
export declare const fromBytes: (bytes: Uint8Array) => unknown;
/** The snapshot format this build writes and reads (see `src/snapshot.ts`). */
export declare const FORMAT = 3;
/**
 * A suspended run's whole state as JSON: a header that says which build and sources it belongs to and what budget it
 * has used, and the graph of records (see codec.ts) rooted at the VM, the interpreter, and the global scope, then
 * every built-in or host global the run changed.
 */
export type Snapshot = {
    readonly format: typeof FORMAT;
    readonly header: Header;
    readonly roots: ReadonlyArray<Encoded>;
    readonly records: ReadonlyArray<Record>;
};
export type Header = {
    /** The build that wrote it: the package version, and a hash of the opcodes, the prelude's bytecode, codecs, and built-ins. */
    readonly build: string;
    /**
     * A hash of the host's globals (their names, the namespaces among them, and the host functions with `snapshot`
     * hooks), which the restoring runtime must have too.
     */
    readonly hosts: string;
    readonly runId: string;
    /** The program texts, re-parsed and recompiled on restore, and checked against their hashes and bytecode hashes. */
    readonly sources: ReadonlyArray<{
        readonly id: string;
        readonly code: string;
        readonly hash: string;
        readonly bytecode: string;
    }>;
    readonly limits: {
        readonly timeoutMs: number | null;
        readonly maxOutputBytes: number | null;
    };
    /** What the run has used so far, across every resume: active milliseconds. */
    readonly budget: {
        readonly activeMs: number;
    };
    /** The host's own state for the run (`run.metadata`), given back on resume. */
    readonly metadata: Json;
};
export type SnapshotHeader = Header;
export declare const hostsId: (ctx: Interpreter<unknown>) => string;
/** A saved state's header, checked in full, before anything is restored. */
export declare const header: (saved: unknown) => Header;
export declare const validate: (saved: unknown) => Snapshot;
export declare const hash: (text: string) => string;
