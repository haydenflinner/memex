import { isSupportedCallback, requireCallback, withReads } from "../runtime/callback.js";
import { SORT_RUN, sortKeys, sorted } from "../stdlib/array.js";
import { finishBytes } from "../stdlib/bytes.js";
import { weakKey } from "../stdlib/collections.js";
import { buildPairs } from "../stdlib/url.js";
import { checkArrayLength } from "../runtime/limits.js";
import { AsyncIteratorSymbol, invalidData, IteratorSymbol, PendingThrow } from "../runtime/model.js";
import { native, receiver } from "../runtime/native.js";
import { Arr, Bytes, coerceToString, data, define, hidden, hasPrototype, keys, getOwn, own, ownKeys, IteratorObj, positionIterator, coerceToInteger, coerceToNumber, get, MapObj, Obj, PromiseObj, SetObj, WeakMapObj, WeakSetObj, } from "../runtime/objects.js";
import { builtinCursor, requireIteratorObject } from "../runtime/operations.js";
import { containsOpaqueReference, describeValue, isOpaque } from "../runtime/references.js";
import { compareText } from "../runtime/operations.js";
import { Invoke } from "../runtime/signals.js";
const classes = { Array: Arr, Uint8Array: Bytes, Map: MapObj, Set: SetObj };
export const helpers = (ctx) => {
    const builtins = ctx.builtins;
    const helpers = {
        /** Throws a program error of `type` ("TypeError", "RangeError", or "InvalidData") with `message`. */
        $Throw: [
            2,
            ([type, message]) => {
                if (type === "InvalidData")
                    throw invalidData(String(message));
                throw new PendingThrow(type, String(message));
            },
        ],
        /** The callback itself, or the TypeError for one a callback site doesn't admit. */
        $Callback: [2, ([value, label]) => requireCallback(value, String(label))],
        /** Calls `fn` with a receiver and arguments, as `Function.prototype.call` would, without reading `call`. */
        $Call: [2, ([fn, thisArg, ...args]) => new Invoke(fn, thisArg, args, undefined)],
        /** The receiver, when it is the built-in kind `kind` names, or the TypeError for any other. */
        $Receiver: [
            3,
            ([value, kind, method]) => receiver(classes[kind], value, String(method)),
        ],
        /** Whether `value` is an object; with `data`, one holding no opaque reference. */
        $IsObject: [2, ([value, data]) => value instanceof Obj && !(data === true && containsOpaqueReference(value))],
        /** Whether `for...of` can iterate `value`. */
        $IsIterable: [
            1,
            ([value]) => withReads(() => {
                if (builtinCursor(builtins, value) !== undefined)
                    return true;
                if (!(value instanceof Obj))
                    return false;
                const method = get(value, IteratorSymbol);
                return method !== undefined && method !== null;
            }),
        ],
        $Describe: [1, ([value]) => describeValue(value)],
        $Inherits: [2, ([value, proto]) => hasPrototype(value, proto)],
        /** An object's own enumerable string keys. */
        $Keys: [1, ([value]) => new Arr(builtins.Array, keys(value))],
        /**
         * An object's own keys as the copying built-ins visit them: strings and the iterator symbols, or only strings, less
         * `excluded` (canonical keys). Each is checked for enumerability when it is visited (`$IsEnumerableOwn`).
         */
        $OwnKeys: [
            3,
            ([value, strings, excluded]) => {
                const skip = excluded instanceof Arr ? new Set(excluded.items) : undefined;
                return new Arr(builtins.Array, ownKeys(value).filter((key) => (typeof key === "string" ||
                    (strings !== true && (key === IteratorSymbol || key === AsyncIteratorSymbol))) &&
                    skip?.has(key) !== true));
            },
        ],
        $IsEnumerableOwn: [2, ([value, key]) => own(value, key)?.enumerable === true],
        /** Defines an own data property, enumerable or hidden, and returns the object. */
        $Define: [
            4,
            ([target, key, value, enumerable]) => {
                define(target, key, value, enumerable === true ? data : hidden);
                return target;
            },
        ],
        /** Writes an element of a prelude-made array without going through the prototype chain. */
        $ArraySet: [
            3,
            ([array, index, value]) => {
                ;
                array.items[index] = value;
                return value;
            },
        ],
        /** An array-like's length, as ToLength gives it, capped like arrays. */
        $Length: [
            1,
            ([value]) => {
                const length = Math.max(0, coerceToInteger(value));
                checkArrayLength(length);
                return length;
            },
        ],
        $SumPrecise: [1, ([numbers]) => Math.sumPrecise(numbers.items)],
        /** A Uint8Array of the values (see `collectBytes`). */
        $Bytes: [
            3,
            ([values, into, offset]) => {
                const items = values.items;
                checkArrayLength(items.length);
                return finishBytes(Uint8Array.from(items, coerceToNumber), into, offset);
            },
        ],
        /** A Uint8Array of the values, of the same kind as the Uint8Array `source`: a Buffer's map makes a Buffer. */
        $DerivedBytes: [
            2,
            ([values, source]) => {
                const items = values.items;
                checkArrayLength(items.length);
                return source.derive(builtins, Uint8Array.from(items, coerceToNumber));
            },
        ],
        /** Headers or URLSearchParams from the pairs `readPairs` read, or from a record. */
        $Pairs: [
            4,
            ([kind, proto, value, label]) => withReads(() => buildPairs({ kind: kind, proto: proto }, value, String(label))),
        ],
        $IsCallable: [1, ([value]) => isSupportedCallback(value)],
        /**
         * An iterator object as `for...of` steps it, reading `next` once and calling it only then (GetIteratorDirect);
         * with `arrays`, an array's values.
         */
        $Direct: [
            2,
            ([value, arrays]) => arrays === true && value instanceof Arr
                ? positionIterator(builtins, value, "values")
                : value instanceof IteratorObj
                    ? value
                    : withReads(() => new IteratorObj(builtins.Iterator, {
                        iterator: requireIteratorObject(value, "An iterator"),
                        next: get(value, "next"),
                        asynchronous: false,
                    })),
        ],
        /** A sort's result written where it goes (see `sortWith`): the defined values in order, then `undefs` undefined. */
        $Sorted: [
            5,
            ([target, into, holes, values, undefs]) => sorted(builtins, target, into, holes, [
                ...values.items,
                ...Array(undefs).fill(undefined),
            ]),
        ],
        /** Ends one merge of `sortWith`: the runs' remaining values after the merged ones, then all of them back in `work`. */
        $MergeRest: [
            8,
            ([work, merged, count, left, middle, right, high, low]) => {
                const items = work.items;
                const out = merged.items;
                out.length = count;
                for (let at = left; at < middle; at++)
                    out.push(items[at]);
                for (let at = right; at < high; at++)
                    out.push(items[at]);
                for (let at = 0; at < out.length; at++)
                    items[low + at] = out[at];
                return undefined;
            },
        ],
        $SortState: [1, ([values]) => sortState(builtins, values)],
        $SortStep: [1, ([state]) => sortStep(state)],
        $SortResult: [
            2,
            ([state, values]) => {
                const items = values.items;
                return new Arr(builtins.Array, state.items[1].items.map((at) => items[at]));
            },
        ],
        /** What the collection built-ins need from a Map, Set, WeakMap, or WeakSet's table; see `table`. */
        $Table: [4, ([op, target, key, value]) => table(builtins, String(op), target, key, value)],
    };
    return Object.entries(helpers).map(([name, [length, call]]) => [
        name,
        native(builtins, { name, length, call: (_, args) => call(args), callback: false }),
    ]);
};
const table = (builtins, op, target, key, value) => {
    switch (op) {
        case "add":
            if (target instanceof MapObj)
                target.map.set(key, value);
            else if (target instanceof SetObj)
                target.set.add(key);
            else if (target instanceof WeakMapObj)
                target.map.set(weakKey(key, "as weak map key"), value);
            else
                target.set.add(weakKey(key, "in weak set"));
            return undefined;
        case "delete":
            return target.set.delete(key);
        case "has":
            return target.set.has(key);
        case "size":
            return target.set.size;
        case "copy": {
            const copy = new SetObj(builtins.Set);
            for (const item of target.set.liveKeys())
                copy.set.add(item);
            return copy;
        }
        case "values":
            return positionIterator(builtins, target, "values");
        case "entries":
            return positionIterator(builtins, target, "entries");
        case "groups":
            return target === "Map" ? new MapObj(builtins.Map) : new Obj(null);
        case "groupKey":
            if (target instanceof PromiseObj)
                return coerceToString(target);
            if (isOpaque(target)) {
                throw invalidData(`Object.groupBy callback must return a data value, received ${describeValue(target)}.`);
            }
            return target;
        case "group": {
            if (target instanceof MapObj) {
                const group = target.map.get(key);
                if (group === undefined)
                    target.map.set(key, new Arr(builtins.Array, [value]));
                else
                    group.items.push(value);
                return undefined;
            }
            const group = getOwn(target, key);
            if (group === undefined)
                define(target, key, new Arr(builtins.Array, [value]));
            else
                group.items.push(value);
            return undefined;
        }
    }
    throw new Error(`Unknown table operation ${op}.`);
};
// The most values one merge step writes.
const MERGE_STEP = 65_536;
/**
 * A default sort's state, as data: the values' string keys, the order so far and a buffer (indices into the values),
 * the next run to sort, and the merge pass's run width, output position, and positions in its two runs. Runs of
 * SORT_RUN are sorted first, then merged in passes of doubling width from the order into the buffer, which swap.
 */
const sortState = (builtins, values) => {
    const keys = sortKeys(values.items);
    const order = keys.map((_, at) => at);
    return new Arr(builtins.Array, [
        new Arr(builtins.Array, keys),
        new Arr(builtins.Array, order),
        new Arr(builtins.Array, [...order]),
        0,
        SORT_RUN,
        0,
        0,
        0,
    ]);
};
// One bounded step of a default sort: one run sorted, or up to MERGE_STEP values merged. Whether work remains.
const sortStep = (state) => {
    const slots = state.items;
    const keys = slots[0].items;
    const from = slots[1].items;
    const length = keys.length;
    const run = slots[3];
    const width = slots[4];
    const compare = (left, right) => compareText(keys[left], keys[right]);
    if (run < length) {
        const end = Math.min(run + SORT_RUN, length);
        const part = from.slice(run, end).sort(compare);
        for (let at = 0; at < part.length; at++)
            from[run + at] = part[at];
        slots[3] = end;
        return end < length || width < length;
    }
    const to = slots[2].items;
    let out = slots[5];
    let left = slots[6];
    let right = slots[7];
    const stop = Math.min(out + MERGE_STEP, length);
    while (out < stop) {
        const low = out - (out % (2 * width));
        const middle = Math.min(low + width, length);
        const high = Math.min(low + 2 * width, length);
        if (out === low) {
            left = low;
            right = middle;
        }
        while (out < high && out < stop) {
            to[out++] =
                left < middle && (right >= high || compare(from[left], from[right]) <= 0) ? from[left++] : from[right++];
        }
    }
    if (out === length) {
        const merged = slots[2];
        slots[2] = slots[1];
        slots[1] = merged;
        slots[4] = width * 2;
        out = 0;
    }
    slots[5] = out;
    slots[6] = left;
    slots[7] = right;
    return slots[4] < length;
};
