import { AsyncIteratorSymbol, IteratorSymbol, ToPrimitiveSymbol, ToStringTagSymbol } from "./model.js";
import { accessorFunction, Arr, Fn, Native, Obj } from "./objects.js";
/**
 * Deterministic names for one runtime's intrinsic objects, so saved state can refer to a built-in by name instead of
 * copying it, and whether each one changed since the runtime was made.
 *
 * - **Static ids.** Every object made with the intrinsics (`createBuiltins`, the globals, the prelude) has an id: its
 *   creation index, which is the same in every runtime because making them is deterministic (see `makingIntrinsics`).
 *   The ids are named once per process, by a breadth-first walk of the first runtime made, before any program runs:
 *   from the global names (`Array.prototype.map`), then `%Name%` for built-in prototypes the walk cannot reach
 *   (`%Generator%`) and the prelude's internals, and what is reachable from them. The first path found names a value.
 *   No later runtime walks anything.
 * - **`@host` names.** The host's globals (extensions, a test harness) differ between runtimes, so each runtime names
 *   them itself, `@name`, by a walk over only the objects they reach that have no static id. Host lists are small.
 * - **Dirty bits.** `Obj.intrinsic` is the id plus one while the object is as made, negated once it changes. Every
 *   write to an object's properties, prototype, extensibility or elements marks it (`changed` in objects.ts), and so
 *   does restoring it from a saved record, so a run suspended twice keeps what changed before the first suspend.
 */
export class IntrinsicNames {
    made;
    hostValues = [];
    hostNames = [];
    hostIndex = new Map();
    named;
    constructor(
    /** The objects made with the intrinsics, by id. */
    made, roots, hosts = []) {
        this.made = made;
        made.forEach((value, id) => {
            value.intrinsic = id + 1;
        });
        table ??= walk(made, roots);
        if (made.length !== table.count) {
            throw new Error(`This runtime made ${made.length} intrinsics, and the first one made ${table.count}.`);
        }
        const visit = (value, name) => {
            if (!(value instanceof Obj) || this.hostIndex.has(value) || this.isStatic(value))
                return;
            this.hostIndex.set(value, this.hostValues.length);
            this.hostValues.push(value);
            this.hostNames.push(name());
            value.intrinsic = table.count + this.hostValues.length;
        };
        let next = 0;
        for (const [name, value] of hosts) {
            visit(value, () => `@${name}`);
            for (; next < this.hostValues.length; next++) {
                const item = this.hostValues[next];
                const base = this.hostNames[next];
                for (const [key, slot] of item.props)
                    if ("value" in slot)
                        visit(slot.value, () => member(base, key));
                if (item.proto !== null)
                    visit(item.proto, () => member(base, prototypeKey));
            }
        }
    }
    /** The named intrinsics, in name order (see `all`). */
    get values() {
        return (this.named ??= [...table.order.map((id) => this.made[id]), ...this.hostValues]);
    }
    /** The name of an intrinsic, or undefined for any other object. */
    nameOf(value) {
        if (this.isStatic(value)) {
            const at = table.position[Math.abs(value.intrinsic) - 1];
            return at < 0 ? undefined : table.names[at];
        }
        const host = this.hostIndex.get(value);
        return host === undefined ? undefined : this.hostNames[host];
    }
    /** The intrinsic a name refers to. */
    valueOf(name) {
        const id = staticIds().get(name);
        if (id !== undefined)
            return this.made[id];
        const host = this.hostNames.indexOf(name);
        return host < 0 ? undefined : this.hostValues[host];
    }
    /** Every name: the static ones in walk order, then the host globals'. */
    all() {
        return [...table.names, ...this.hostNames];
    }
    /** The host globals' names, `@name`, in walk order. */
    hosts() {
        return this.hostNames;
    }
    /**
     * The named intrinsics a saved state has to record: those changed since the runtime was made, and host values of
     * classes whose state is not their properties (an extension's Map), which count as changed.
     */
    changed() {
        return this.values.filter((value) => !unchanged(value));
    }
    isStatic(value) {
        const id = Math.abs(value.intrinsic) - 1;
        return id >= 0 && id < this.made.length && this.made[id] === value;
    }
}
/** Whether a named object is still as the runtime made it, so its name alone restores it. */
export const unchanged = (value) => {
    if (value.intrinsic <= 0)
        return false;
    const ctor = value.constructor;
    return ctor === Obj || ctor === Arr || ctor === Native || ctor === Fn;
};
/** The static names, in walk order, once a runtime has been made in this process. */
export const staticNames = () => {
    if (table === undefined)
        throw new Error("No runtime has been made yet, so the intrinsics have no names.");
    return table.names;
};
let table;
let ids;
const staticIds = () => (ids ??= new Map(table.names.map((name, at) => [name, table.order[at]])));
const walk = (made, roots) => {
    const order = [];
    const paths = [];
    const position = made.map(() => -1);
    const visit = (value, path) => {
        if (!(value instanceof Obj))
            return;
        const id = value.intrinsic - 1;
        if (id < 0 || made[id] !== value) {
            throw new Error(`The intrinsic at ${describe(path)} was not made with this runtime's intrinsics.`);
        }
        if (position[id] !== -1)
            return;
        position[id] = order.length;
        order.push(id);
        paths.push(path);
    };
    const name = (base, path) => `${member(base, path[1])}${path[2] === undefined ? "" : path[2] === "get" ? "[[Get]]" : "[[Set]]"}`;
    const describe = (path) => (typeof path === "string" ? path : name(describe(paths[path[0]]), path));
    let next = 0;
    const drain = () => {
        for (; next < order.length; next++) {
            const item = made[order[next]];
            for (const [key, slot] of item.props) {
                if ("value" in slot)
                    visit(slot.value, [next, key]);
                else {
                    // A built-in accessor's halves are named by their companions: `Map.prototype.size[[Get]]`.
                    visit(accessorFunction(slot.get), [next, key, "get"]);
                    visit(accessorFunction(slot.set), [next, key, "set"]);
                }
            }
            if (item.proto !== null)
                visit(item.proto, [next, prototypeKey]);
        }
    };
    for (const [name, value] of roots.globals)
        visit(value, name);
    drain();
    for (const [name, value] of [...Object.entries(roots.builtins), ...roots.internals]) {
        visit(value, `%${name}%`);
        drain();
    }
    const names = [];
    for (const path of paths)
        names.push(typeof path === "string" ? path : name(names[path[0]], path));
    return { count: made.length, order, names, position };
};
const prototypeKey = Symbol("[[Prototype]]");
const symbolNames = new Map([
    [IteratorSymbol, "[Symbol.iterator]"],
    [AsyncIteratorSymbol, "[Symbol.asyncIterator]"],
    [ToPrimitiveSymbol, "[Symbol.toPrimitive]"],
    [ToStringTagSymbol, "[Symbol.toStringTag]"],
    [prototypeKey, ".[[Prototype]]"],
]);
/** How a program reads `key` from `base`: `base.key`, or `base["key"]` for a key that isn't a name. */
export const member = (base, key) => {
    if (typeof key === "symbol")
        return `${base}${symbolNames.get(key) ?? `[${String(key)}]`}`;
    return /^[A-Za-z_$][\w$]*$/.test(key) ? `${base}.${key}` : `${base}[${JSON.stringify(key)}]`;
};
