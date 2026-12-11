import type { HostBridge } from "../snapshot/codec.js";
import { Vm } from "../vm.js";
import type { Builtins } from "./intrinsics.js";
import { IntrinsicNames } from "./intrinsic-names.js";
import { type AstNode, type Binding } from "./model.js";
import { type HostNamespace, Obj, Protector, type Value } from "./objects.js";
import type { HostResult } from "../host.js";
import { Prelude } from "../prelude/prelude.js";
import type { ConsoleState } from "../stdlib/console.js";
import type { NodeId, Source } from "./source.js";
/** What a host namespace does, by the global it is under; see `HostNamespace`. */
export type NamespaceHandler = {
    /** The names directly under `path`, for `Object.keys` and `for...in`. */
    readonly keys: (path: ReadonlyArray<string>) => ReadonlyArray<string>;
    /** Calls the function at `path`. */
    readonly call: (path: ReadonlyArray<string>, args: Array<Value>, site: AstNode | undefined) => HostResult;
};
/** One program execution: the VM that runs it, captured logs, and the global scope built once. */
export declare class Interpreter<R> {
    readonly builtins: Builtins;
    readonly logs: Array<string>;
    /** Runs program code, and keeps the job queue, promises, and host calls the program waits on. */
    readonly vm: Vm;
    /** Names for this runtime's intrinsics, taken before any program code can change a built-in. */
    readonly intrinsics: IntrinsicNames;
    /** The built-ins written in psychoscript, and the scope they close over. */
    readonly prelude: Prelude;
    /** How the program meets its host globals: calls, values crossing, and saving what they return; see `hostGlobals`. */
    hosts: HostBridge | undefined;
    /** The host namespaces among the globals, by the global they are under. */
    readonly hostNamespaces: Map<string, NamespaceHandler>;
    /** The parsed sources this execution runs, by id, so a `NodeId` resolves to its node. */
    readonly sources: Map<string, Source>;
    /** The global bindings: the intrinsics, the host's globals, and the program's bindings. */
    readonly globalScope: Map<string, Binding>;
    private readonly modules;
    private readonly moduleGlobals;
    private readonly namespaces;
    /** Whether arrays may still be iterated directly; see `Protector`. Saved with the run. */
    readonly protector: Protector;
    /** What `console.count`, `group` and `time` remember between calls. Saved with the run. */
    readonly consoleState: ConsoleState;
    constructor(options: {
        readonly builtins: Builtins;
        readonly logs?: Array<string>;
        /** Module names that load a global, beyond its own name; see `Runtime.Options`. */
        readonly modules?: Readonly<Record<string, string>> | undefined;
        /** The host's globals (extensions, a test harness): made again, the same way, when a saved run is restored. */
        readonly globals?: (ctx: Interpreter<R>) => ReadonlyArray<readonly [string, Value]>;
        /** Data bound for this program, part of its saved state; host globals of the same name win. */
        readonly bindings?: (ctx: Interpreter<R>) => ReadonlyArray<readonly [string, Value]>;
    });
    /** A module, as `require` returns it and a default import binds it: a global, by its Node module name. */
    module(specifier: string, site?: AstNode): Value;
    /**
     * What `import * as` and `import()` see: the module's own properties, and the module itself as `default`, the way
     * Node presents a CommonJS module.
     */
    namespace(specifier: string, site?: AstNode): Obj;
    /** The names directly under a namespace path. */
    namespaceKeys(value: HostNamespace): ReadonlyArray<string>;
    /** Calls the function a namespace path names. */
    callNamespace(value: HostNamespace, args: Array<Value>, site: AstNode | undefined): HostResult;
    private namespaceHandler;
    /** The node a `NodeId` names, in one of this execution's sources. */
    node(id: NodeId): AstNode | undefined;
}
