import { methods } from "../runtime/native.js";
import { requireCallback } from "../runtime/callback.js";
import { syntaxError } from "../runtime/model.js";
import { typeofValue } from "../runtime/references.js";
import { fromJson } from "../data.js";
import { Arr, Obj, coerceToString, define, record } from "../runtime/objects.js";
import { Invoke, Push } from "../runtime/signals.js";
export const jsonGlobal = (ctx) => {
    const json = new Obj(ctx.builtins.Object);
    methods(ctx.builtins, json, [
        ["parse", 2, (_, args) => parse(ctx, args)],
        ["stringify", 3, (_, args) => stringify(args)],
    ]);
    return json;
};
const parse = (ctx, args) => {
    const text = coerceToString(args[0]);
    const json = (() => {
        try {
            return JSON.parse(text);
        }
        catch (error) {
            throw syntaxError(`JSON.parse received invalid JSON: ${error instanceof Error ? error.message : String(error)}`);
        }
    })();
    if (typeofValue(args[1]) !== "function")
        return fromJson(ctx, json);
    const reviver = requireCallback(args[1], "JSON.parse");
    // Each primitive replaced by its source text, for the reviver's context argument.
    const source = JSON.parse(text, (_, value, context) => context.source ?? value);
    const [parsed, snapshot] = revivable(ctx, json, source);
    return new Invoke(ctx.prelude.fn("revive"), undefined, [record(ctx.builtins.Object, { "": parsed }), "", reviver, snapshot], undefined);
};
// The parsed value, and its snapshot for `revive`: [object, children's snapshots by key] or [source text, primitive].
const revivable = (ctx, json, source) => {
    if (json === null || typeof json !== "object")
        return [json, new Arr(ctx.builtins.Array, [source, json])];
    const children = new Obj(null);
    const entries = Object.entries(json).map(([key, item]) => {
        const [value, snapshot] = revivable(ctx, item, source[key]);
        define(children, key, snapshot);
        return [key, value];
    });
    const parsed = Array.isArray(json)
        ? new Arr(ctx.builtins.Array, entries.map((entry) => entry[1]))
        : record(ctx.builtins.Object, Object.fromEntries(entries));
    return [parsed, new Arr(ctx.builtins.Array, [parsed, children])];
};
const stringify = (args) => {
    const space = args[2];
    const indent = typeof space === "number" || typeof space === "string" ? space : undefined;
    const replacer = args[1];
    const properties = replacer instanceof Arr
        ? replacer.items
            .filter((item) => typeof item === "string" || typeof item === "number")
            .map(String)
        : undefined;
    const callback = typeofValue(replacer) === "function" ? requireCallback(replacer, "JSON.stringify") : undefined;
    return new Push("JSON.stringify", [args[0], callback, properties, indent]);
};
