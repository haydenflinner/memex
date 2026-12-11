import { Obj, type Value } from "../runtime/objects.js";
import type { Interpreter } from "../runtime/interpreter.js";
/** What `count`, `group` and `time` remember between calls; kept on the interpreter so a saved run keeps it. */
export type ConsoleState = {
    readonly counts: Map<string, number>;
    /** Epoch milliseconds each `time` label started at, so the elapsed time survives a save and restore. */
    readonly timers: Map<string, number>;
    indent: string;
};
/** Captured console: every method appends one formatted line to `logs`. */
export declare const consoleGlobal: <R>(ctx: Interpreter<R>) => Obj;
/** One value as `console.log` shows it. */
export declare const formatValue: (value: Value) => string;
