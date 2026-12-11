import { Invoke } from "../runtime/signals.js";
import { constructor, fn, methods, prototypeFrom, receiver, requiresNew, iteratorMethods, } from "../runtime/native.js";
import { IteratorSymbol, PendingThrow, typeError, uriError } from "../runtime/model.js";
import { define, defineAccessor, entries, get, hidden, Arr, Obj, URLObj, URLSearchParamsObj, HeadersObj, coerceToString, isRuntimeReference, } from "../runtime/objects.js";
import { requireCallback } from "../runtime/callback.js";
const urlProperties = [
    "href",
    "origin",
    "protocol",
    "username",
    "password",
    "host",
    "hostname",
    "port",
    "pathname",
    "search",
    "hash",
];
const uriFunctions = {
    encodeURI,
    encodeURIComponent,
    decodeURI,
    decodeURIComponent,
};
export const uriGlobal = (ctx, name) => fn(ctx.builtins, name, 1, (_, args) => {
    const value = coerceToString(args[0]);
    try {
        return uriFunctions[name](value);
    }
    catch (error) {
        throw uriError(`${name} received malformed URI data: ${error instanceof Error ? error.message : String(error)}`);
    }
});
const urlArgument = (value) => (value instanceof URLObj ? value.url.href : coerceToString(value));
export const urlGlobal = (ctx) => {
    const builtins = ctx.builtins;
    const proto = builtins.URL;
    const construct = (args, into) => {
        if (args.length === 0) {
            throw typeError("new URL(...) requires a URL string and an optional base URL.");
        }
        const input = urlArgument(args[0]);
        const base = args[1] === undefined ? undefined : urlArgument(args[1]);
        try {
            return new URLObj(into, builtins.URLSearchParams, new URL(input, base));
        }
        catch {
            throw typeError(`new URL(...) received an invalid URL${base === undefined ? "" : " or base URL"}.`);
        }
    };
    const url = constructor(builtins, proto, {
        name: "URL",
        length: 1,
        call: requiresNew("URL"),
        construct: (args, newTarget) => construct(args, prototypeFrom(newTarget, proto)),
    });
    const parse = (name) => [
        name,
        1,
        (_, args) => {
            if (args.length === 0)
                throw typeError(`URL.${name} requires a URL argument.`);
            const input = urlArgument(args[0]);
            const base = args[1] === undefined ? undefined : urlArgument(args[1]);
            try {
                const parsed = new URL(input, base);
                return name === "canParse" ? true : new URLObj(proto, builtins.URLSearchParams, parsed);
            }
            catch {
                return name === "canParse" ? false : null;
            }
        },
    ];
    methods(builtins, url, [parse("canParse"), parse("parse")]);
    const self = (thisValue, name) => receiver(URLObj, thisValue, `URL.prototype.${name}`);
    for (const name of urlProperties) {
        defineAccessor(proto, name, (thisValue) => self(thisValue, name).url[name], name === "origin"
            ? undefined
            : (thisValue, value) => {
                const target = self(thisValue, name);
                try {
                    target.url[name] = coerceToString(value);
                }
                catch (error) {
                    if (error instanceof PendingThrow)
                        throw error;
                    throw typeError(`URL.${name} received an invalid value.`);
                }
            });
    }
    defineAccessor(proto, "searchParams", (thisValue) => self(thisValue, "searchParams").searchParams);
    methods(builtins, proto, [
        ["toString", 0, (thisValue) => self(thisValue, "toString").url.href],
        ["toJSON", 0, (thisValue) => self(thisValue, "toJSON").url.href],
    ]);
    return url;
};
/**
 * Reads a synchronous iterable of `[name, value]` pairs as strings (in the prelude), then builds `into` from them; a
 * record of names to values when `init` is not iterable. As in WebIDL, the whole sequence is converted before any
 * pair's length is checked.
 */
export const readPairs = (ctx, init, label, into) => new Invoke(ctx.prelude.fn("readPairs"), undefined, [init, label, into.kind, into.proto], undefined);
/** What `readPairs` makes of the pairs it read (an array of arrays of strings), or of a record. */
export const buildPairs = (into, value, label) => {
    if (!(value instanceof Arr))
        return fromRecord(into, value);
    const pairs = value.items.map((pair) => pair.items);
    if (pairs.some((entry) => entry.length !== 2))
        throw typeError(`${label} expects iterable [name, value] pairs.`);
    if (into.kind === "URLSearchParams") {
        return new URLSearchParamsObj(into.proto, new URLSearchParams(pairs));
    }
    return new HeadersObj(into.proto, attempt(() => new Headers(pairs)));
};
const fromRecord = (into, init) => {
    if (into.kind === "Headers") {
        if (!(init instanceof Obj) || isRuntimeReference(init)) {
            throw typeError("new Headers(...) expects a record of names to values, iterable [name, value] pairs, or Headers.");
        }
        return new HeadersObj(into.proto, attempt(() => new Headers(Object.fromEntries(entries(init).map(([key, value]) => [key, coerceToString(value)])))));
    }
    if (isRuntimeReference(init)) {
        throw typeError("new URLSearchParams(...) expects a query string, data object, or synchronous iterable pairs.");
    }
    if (!(init instanceof Obj)) {
        throw typeError("new URLSearchParams(...) expects a query string, data object, iterable pairs, or URLSearchParams.");
    }
    return new URLSearchParamsObj(into.proto, new URLSearchParams(Object.fromEntries(entries(init).map(([key, value]) => [key, coerceToString(value)]))));
};
/** The host validates header names and values and throws its own TypeError; the program gets one of its own. */
export const attempt = (run) => {
    try {
        return run();
    }
    catch (error) {
        throw typeError(error instanceof Error ? error.message : String(error));
    }
};
/** Headers and URLSearchParams `forEach`: the callback sees each `[name, value]` pair as listed when it started. */
export const pairsForEach = (ctx, target, pairs, callback, thisArg) => {
    const list = new Arr(ctx.builtins.Array, pairs.map((pair) => new Arr(ctx.builtins.Array, pair)));
    return new Invoke(ctx.prelude.fn("pairsForEach"), undefined, [target, list, callback, thisArg], undefined);
};
const constructURLSearchParams = (ctx, init, proto) => {
    const wrap = (params) => new URLSearchParamsObj(proto, params);
    if (init === undefined)
        return wrap(new URLSearchParams());
    if (init instanceof URLSearchParamsObj)
        return wrap(new URLSearchParams(init.params));
    if (typeof init === "string")
        return wrap(new URLSearchParams(init));
    if (init === null || typeof init === "number" || typeof init === "boolean") {
        return wrap(new URLSearchParams(coerceToString(init)));
    }
    return readPairs(ctx, init, "new URLSearchParams(...)", { kind: "URLSearchParams", proto });
};
export const urlSearchParamsGlobal = (ctx) => {
    const builtins = ctx.builtins;
    const proto = builtins.URLSearchParams;
    const searchParams = constructor(builtins, proto, {
        name: "URLSearchParams",
        call: requiresNew("URLSearchParams"),
        construct: (args, newTarget) => constructURLSearchParams(ctx, args[0], prototypeFrom(newTarget, proto)),
    });
    const self = (thisValue, name) => receiver(URLSearchParamsObj, thisValue, `URLSearchParams.prototype.${name}`);
    const wrap = (items) => new Arr(builtins.Array, items);
    const arg = (args, index) => coerceToString(args[index]);
    const requireArgs = (name, args, count) => {
        if (args.length < count) {
            throw typeError(`URLSearchParams.${name} requires ${count} argument${count === 1 ? "" : "s"}.`);
        }
    };
    defineAccessor(proto, "size", (thisValue) => self(thisValue, "size").params.size);
    methods(builtins, proto, [
        [
            "append",
            2,
            (thisValue, args) => {
                requireArgs("append", args, 2);
                self(thisValue, "append").params.append(arg(args, 0), arg(args, 1));
                return undefined;
            },
        ],
        [
            "delete",
            1,
            (thisValue, args) => {
                requireArgs("delete", args, 1);
                const params = self(thisValue, "delete").params;
                if (args[1] !== undefined)
                    params.delete(arg(args, 0), arg(args, 1));
                else
                    params.delete(arg(args, 0));
                return undefined;
            },
        ],
        [
            "get",
            1,
            (thisValue, args) => {
                requireArgs("get", args, 1);
                return self(thisValue, "get").params.get(arg(args, 0));
            },
        ],
        [
            "getAll",
            1,
            (thisValue, args) => {
                requireArgs("getAll", args, 1);
                return wrap(self(thisValue, "getAll").params.getAll(arg(args, 0)));
            },
        ],
        [
            "has",
            1,
            (thisValue, args) => {
                requireArgs("has", args, 1);
                const params = self(thisValue, "has").params;
                return args[1] !== undefined ? params.has(arg(args, 0), arg(args, 1)) : params.has(arg(args, 0));
            },
        ],
        [
            "set",
            2,
            (thisValue, args) => {
                requireArgs("set", args, 2);
                self(thisValue, "set").params.set(arg(args, 0), arg(args, 1));
                return undefined;
            },
        ],
        [
            "sort",
            0,
            (thisValue) => {
                self(thisValue, "sort").params.sort();
                return undefined;
            },
        ],
        ...iteratorMethods(builtins, self),
        ["toString", 0, (thisValue) => self(thisValue, "toString").params.toString()],
        [
            "forEach",
            1,
            (thisValue, args) => {
                requireArgs("forEach", args, 1);
                const target = self(thisValue, "forEach");
                const callback = requireCallback(args[0], "URLSearchParams.forEach");
                return pairsForEach(ctx, target, Array.from(target.params.entries()), callback, args[1]);
            },
        ],
    ]);
    define(proto, IteratorSymbol, get(proto, "entries"), hidden);
    return searchParams;
};
