import { type Call } from "./contract.js";
import type { Interpreter } from "./interpreter.js";
import { type Value } from "./objects.js";
import type { Translate } from "../runtime.js";
export declare const hostGlobals: <R>(ctx: Interpreter<R>, globals: Readonly<Record<string, unknown>>, translate?: Required<Translate>, adapt?: (value: unknown, call: Call) => unknown) => ReadonlyArray<readonly [string, Value]>;
