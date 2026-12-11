import { typeError } from "./model.js";
import { define, frozen, hidden, Native, Obj, positionIterator, } from "./objects.js";
import { describeValue } from "./references.js";
export const native = (builtins, options) => new Native(builtins.Function, options);
export const fn = (builtins, name, length, impl) => native(builtins, { name, length, call: impl });
export const methods = (builtins, target, table) => {
    for (const [name, length, impl] of table)
        define(target, name, fn(builtins, name, length, impl), hidden);
};
/** `keys`, `values`, and `entries`: built-in iterators over the receiver `self` checks. */
export const iteratorMethods = (builtins, self) => ["keys", "values", "entries"].map((kind) => [
    kind,
    0,
    (thisValue) => positionIterator(builtins, self(thisValue, kind), kind),
]);
export const constants = (target, table) => {
    for (const [name, value] of Object.entries(table))
        define(target, name, value, frozen);
};
/** A constructor wired to its prototype: `C.prototype === proto` and `proto.constructor === C`. */
export const constructor = (builtins, proto, options) => {
    const ctor = native(builtins, options);
    define(ctor, "prototype", proto, frozen);
    define(proto, "constructor", ctor, hidden);
    return ctor;
};
/** The `call` of a constructor that JS requires to be invoked with `new`. */
export const requiresNew = (name) => () => {
    throw typeError(`Constructor ${name} requires 'new'.`);
};
/** The instance prototype for `new` via `newTarget.prototype`, falling back to the built-in's own. */
export const prototypeFrom = (newTarget, fallback) => {
    const proto = newTarget.props.get("prototype");
    return proto !== undefined && "value" in proto && proto.value instanceof Obj ? proto.value : fallback;
};
/** Narrows a method receiver to the built-in it belongs to, or throws the TypeError JS would. */
export const receiver = (cls, thisValue, method) => {
    if (thisValue instanceof cls)
        return thisValue;
    throw typeError(`${method} called on incompatible receiver ${describeValue(thisValue)}.`);
};
