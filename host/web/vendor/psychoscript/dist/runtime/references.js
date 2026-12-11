import { invalidData } from "./model.js";
import { Callable, getOwn, HostNamespace, isProgramAccessor, isRuntimeReference, Obj, Opaque, own, ownKeys, } from "./objects.js";
/** Interpreter machinery that is never data, unlike a Date or Map, which cross some boundaries as copies. */
export const isOpaque = (value) => value instanceof Opaque || value instanceof HostNamespace;
// Depth-first search over a value tree. `match` stops the walk; `skip` prunes a subtree without matching it. A
// structural check, so it never runs program code: program accessors are left out.
const find = (value, match, skip, seen) => {
    const pending = [[value].values()];
    while (pending.length > 0) {
        const next = pending.at(-1).next();
        if (next.done) {
            pending.pop();
            continue;
        }
        const current = next.value;
        if (match(current))
            return true;
        if (!(current instanceof Obj) || skip(current) || seen.has(current))
            continue;
        seen.add(current);
        const keys = current.hasProgramAccessors
            ? ownKeys(current).filter((key) => !isProgramAccessor(own(current, key)))
            : ownKeys(current);
        pending.push(keys.map((key) => getOwn(current, key)).values());
    }
    return false;
};
const never = () => false;
export const containsRuntimeReference = (value) => find(value, isRuntimeReference, never, new Set());
export const containsOpaqueReference = (value) => find(value, isOpaque, (current) => isRuntimeReference(current) && !isOpaque(current), new Set());
// Reject cycles before mutation so later boundary walks remain safe.
export const rejectCircularInsertion = (container, value, label, seen = new Set()) => {
    if (hasCircularReference(container, value, seen))
        throw circularValue(label);
};
export const hasCircularReference = (container, value, seen = new Set()) => find(value, (current) => current === container, isRuntimeReference, seen);
export const circularValue = (label) => invalidData(`${label} contains a circular value.`);
export const describeValue = (value) => {
    if (value === null || value === undefined)
        return String(value);
    if (value instanceof Obj)
        return value.describe;
    if (value instanceof HostNamespace)
        return "a namespace reference";
    return `a ${typeof value}`;
};
export const typeofValue = (value) => {
    if (value instanceof Callable)
        return "function";
    if (value instanceof HostNamespace)
        return value.path.length > 0 ? "function" : "object";
    return typeof value;
};
