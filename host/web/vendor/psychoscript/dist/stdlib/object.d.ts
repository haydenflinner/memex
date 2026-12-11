import { type AstNode } from "../runtime/model.js";
import { Obj, type Value } from "../runtime/objects.js";
import { Invoke } from "../runtime/signals.js";
import type { Interpreter } from "../runtime/interpreter.js";
export declare const enumerableSource: <R>(ctx: Interpreter<R>, label: string, value: Value, node?: AstNode) => Obj;
export declare const objectAssign: <R>(ctx: Interpreter<R>, args: Array<Value>) => Value | Invoke;
export declare const classTag: <R>(ctx: Interpreter<R>, value: Value) => string;
export declare const objectGlobal: <R>(ctx: Interpreter<R>) => import("../runtime/objects.js").Native;
