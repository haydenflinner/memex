import { Arr, define, Obj } from "./runtime/objects.js";
/** Host JSON as program values: objects and arrays are copied, primitives pass through. */
export const fromJson = (ctx, value) => {
    if (value === null || typeof value !== "object")
        return value;
    if (Array.isArray(value))
        return new Arr(ctx.builtins.Array, value.map((item) => fromJson(ctx, item)));
    const copied = new Obj(ctx.builtins.Object);
    for (const [key, item] of Object.entries(value))
        define(copied, key, fromJson(ctx, item));
    return copied;
};
