import { constructor, methods, prototypeFrom, receiver } from "../runtime/native.js";
import { rangeError } from "../runtime/model.js";
import { DateObj, Obj, coerceToNumber, coerceToString } from "../runtime/objects.js";
import { withPrimitives } from "../runtime/callback.js";
import { dateTimeFormatOptions, formatLocale } from "./locale.js";
const constructDate = (args, proto) => {
    if (args.length === 0)
        return new DateObj(proto, Date.now());
    if (args.length === 1) {
        const arg = args[0];
        if (arg instanceof DateObj)
            return new DateObj(proto, arg.time);
        return withPrimitives("default", [arg], ([value]) => typeof value === "string"
            ? new DateObj(proto, Date.parse(value))
            : new DateObj(proto, new Date(coerceToNumber(value)).getTime()));
    }
    // The spec converts at most seven components, in order, so extra arguments never run program code.
    return toNumbers(args.slice(0, 7), (parts) => new DateObj(proto, new Date(...parts).getTime()));
};
// ToNumber on each value in turn, so a symbol throws before any later value's conversion runs program code.
const toNumbers = (values, body) => withPrimitives("number", values, (primitives) => body(primitives.map(coerceToNumber)), true);
const getters = [
    "getFullYear",
    "getMonth",
    "getDate",
    "getDay",
    "getHours",
    "getMinutes",
    "getSeconds",
    "getMilliseconds",
    "getUTCFullYear",
    "getUTCMonth",
    "getUTCDate",
    "getUTCDay",
    "getUTCHours",
    "getUTCMinutes",
    "getUTCSeconds",
    "getUTCMilliseconds",
    "getTimezoneOffset",
];
const setters = [
    ["setTime", 1],
    ["setMilliseconds", 1],
    ["setUTCMilliseconds", 1],
    ["setSeconds", 2],
    ["setUTCSeconds", 2],
    ["setMinutes", 3],
    ["setUTCMinutes", 3],
    ["setHours", 4],
    ["setUTCHours", 4],
    ["setDate", 1],
    ["setUTCDate", 1],
    ["setMonth", 2],
    ["setUTCMonth", 2],
    ["setFullYear", 3],
    ["setUTCFullYear", 3],
];
export const dateGlobal = (ctx) => {
    const builtins = ctx.builtins;
    const proto = builtins.Date;
    const date = constructor(builtins, proto, {
        name: "Date",
        length: 7,
        // ISO instead of the host's locale string: date strings are deterministic and must not leak the host timezone.
        call: () => new Date().toISOString(),
        construct: (args, newTarget) => constructDate(args, prototypeFrom(newTarget, proto)),
    });
    methods(builtins, date, [
        ["now", 0, () => Date.now()],
        ["parse", 1, (_, args) => Date.parse(coerceToString(args[0]))],
        [
            "UTC",
            7,
            (_, args) => toNumbers(args.slice(0, 7), (parts) => Date.UTC(...parts)),
        ],
    ]);
    const self = (thisValue, name) => receiver(DateObj, thisValue, `Date.prototype.${name}`);
    const iso = (value) => {
        if (!Number.isFinite(value.time))
            throw rangeError("Invalid time value.");
        return new Date(value.time).toISOString();
    };
    methods(builtins, proto, [
        ["getTime", 0, (thisValue) => self(thisValue, "getTime").time],
        ["valueOf", 0, (thisValue) => self(thisValue, "valueOf").time],
        ["toISOString", 0, (thisValue) => iso(self(thisValue, "toISOString"))],
        [
            "toJSON",
            1,
            (thisValue) => {
                const value = self(thisValue, "toJSON");
                return Number.isFinite(value.time) ? iso(value) : null;
            },
        ],
        ["toString", 0, (thisValue) => coerceToString(self(thisValue, "toString"))],
        ["toDateString", 0, (thisValue) => new Date(self(thisValue, "toDateString").time).toDateString()],
        ["toTimeString", 0, (thisValue) => new Date(self(thisValue, "toTimeString").time).toTimeString()],
        ["toUTCString", 0, (thisValue) => new Date(self(thisValue, "toUTCString").time).toUTCString()],
        ["toGMTString", 0, (thisValue) => new Date(self(thisValue, "toGMTString").time).toUTCString()],
        ...["toLocaleString", "toLocaleDateString", "toLocaleTimeString"].map((name) => [
            name,
            0,
            (thisValue, args) => {
                const time = self(thisValue, name).time;
                return formatLocale(args[0], args[1], dateTimeFormatOptions, (locales, options) => new Date(time)[name](locales, options));
            },
        ]),
        ...getters.map((name) => [name, 0, (thisValue) => new Date(self(thisValue, name).time)[name]()]),
        ...setters.map(([name, length]) => [
            name,
            length,
            (thisValue, args) => {
                const target = self(thisValue, name);
                // Native setters read the current time before argument coercion, whose callbacks may mutate the Date.
                return toNumbers([target.time, ...args.slice(0, length)], ([time, ...values]) => {
                    const hosted = new Date(time);
                    // Every setter but setTime and setFullYear leaves an invalid Date untouched and answers NaN.
                    if (Number.isNaN(hosted.getTime()) && name !== "setTime" && !name.endsWith("FullYear"))
                        return NaN;
                    target.time = hosted[name](...values);
                    return target.time;
                });
            },
        ]),
    ]);
    return date;
};
