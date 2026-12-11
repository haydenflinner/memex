import { methods } from "../runtime/native.js";
import { accessorLabel, coerceToString, get, Arr, HostNamespace, isProgramAccessor, lookup, Obj, shownEntries, } from "../runtime/objects.js";
import { isOpaque } from "../runtime/references.js";
const consoleMethods = ["log", "info", "debug", "warn", "error", "dir", "table"];
/** Captured console: every method appends one formatted line to `logs`. */
export const consoleGlobal = (ctx) => {
    const builtins = ctx.builtins;
    const console = new Obj(builtins.Object);
    const state = () => ctx.consoleState;
    const push = (prefix, message) => {
        const indent = state().indent;
        ctx.logs.push(prefix + (indent === "" ? message : message.replace(/^/gm, indent)));
        return undefined;
    };
    const label = (value) => (value === undefined ? "default" : coerceToString(value));
    const elapsed = (name, method) => {
        const start = state().timers.get(name);
        if (start === undefined)
            push("[warn] ", `No such label '${name}' for console.${method}()`);
        return start === undefined ? undefined : formatDuration(Date.now() - start);
    };
    const group = (_, args) => {
        if (args.length > 0)
            push("", formatArgs(args));
        state().indent += "  ";
        return undefined;
    };
    methods(builtins, console, [
        ...consoleMethods.map((name) => [name, 0, (_, args) => push(prefixOf(name), formatConsoleMessage(name, args))]),
        [
            "assert",
            0,
            (_, args) => {
                if (Boolean(args[0]))
                    return undefined;
                const rest = args.slice(1);
                const separator = typeof rest[0] === "string" ? ": " : " ";
                return push("[error] ", rest.length === 0 ? "Assertion failed" : `Assertion failed${separator}${formatArgs(rest)}`);
            },
        ],
        [
            "count",
            0,
            (_, args) => {
                const name = label(args[0]);
                const count = (state().counts.get(name) ?? 0) + 1;
                state().counts.set(name, count);
                return push("", `${name}: ${count}`);
            },
        ],
        [
            "countReset",
            0,
            (_, args) => {
                const name = label(args[0]);
                if (!state().counts.has(name))
                    return push("[warn] ", `Count for '${name}' does not exist`);
                state().counts.set(name, 0);
                return undefined;
            },
        ],
        ["group", 0, group],
        ["groupCollapsed", 0, group],
        [
            "groupEnd",
            0,
            () => {
                state().indent = state().indent.slice(2);
                return undefined;
            },
        ],
        ["trace", 0, (_, args) => push("[error] ", args.length === 0 ? "Trace" : `Trace: ${formatArgs(args)}`)],
        [
            "time",
            0,
            (_, args) => {
                const name = label(args[0]);
                if (state().timers.has(name))
                    return push("[warn] ", `Label '${name}' already exists for console.time()`);
                state().timers.set(name, Date.now());
                return undefined;
            },
        ],
        [
            "timeLog",
            0,
            (_, args) => {
                const name = label(args[0]);
                const time = elapsed(name, "timeLog");
                if (time === undefined)
                    return undefined;
                return push("", [`${name}: ${time}`, ...args.slice(1).map((arg) => formatValue(arg))].join(" "));
            },
        ],
        [
            "timeEnd",
            0,
            (_, args) => {
                const name = label(args[0]);
                const time = elapsed(name, "timeEnd");
                if (time === undefined)
                    return undefined;
                state().timers.delete(name);
                return push("", `${name}: ${time}`);
            },
        ],
    ]);
    return console;
};
const MAX_CONSOLE_DEPTH = 32;
const prefixOf = (name) => name === "warn" ? "[warn] " : name === "error" ? "[error] " : name === "debug" ? "[debug] " : "";
const formatArgs = (args) => args.map((arg) => formatValue(arg)).join(" ");
// As Node shows a `console.time` duration.
const formatDuration = (ms) => (ms < 1000 ? `${ms.toFixed(3)}ms` : `${(ms / 1000).toFixed(3)}s`);
const formatConsoleMessage = (name, args) => {
    if (name === "dir")
        return args.length === 0 ? "undefined" : formatValue(args[0]);
    if (name === "table")
        return formatConsoleTable(args[0], args[1]);
    return formatArgs(args);
};
/** One value as `console.log` shows it. */
export const formatValue = (value) => {
    if (value === undefined)
        return "undefined";
    if (typeof value === "string")
        return value;
    return formatConsoleValue(value, new Set(), 0);
};
const formatConsoleValue = (value, seen, depth) => {
    if (value === null)
        return "null";
    if (value === undefined)
        return "undefined";
    if (typeof value === "string")
        return JSON.stringify(value);
    if (typeof value === "bigint")
        return `${value}n`;
    if (!(value instanceof Obj))
        return value instanceof HostNamespace ? "[opaque reference]" : String(value);
    if (depth > MAX_CONSOLE_DEPTH)
        return "...";
    if (seen.has(value))
        return "[Circular]";
    seen.add(value);
    try {
        return value.inspect((item) => formatConsoleValue(item, seen, depth + 1));
    }
    finally {
        seen.delete(value);
    }
};
const formatConsoleTable = (value, columnsArgument) => {
    if (value === undefined)
        return "undefined";
    if (isOpaque(value))
        return formatValue(value);
    const columns = columnsArgument instanceof Arr ? columnsArgument.items.map(String) : undefined;
    const rows = consoleTableRows(value, columns);
    const keys = columns ?? Array.from(new Set(rows.flatMap((row) => Object.keys(row.values))));
    const header = ["(index)", ...keys].join("\t");
    return [
        header,
        ...rows.map((row) => [row.index, ...keys.map((key) => formatConsoleTableCell(row.values[key]))].join("\t")),
    ].join("\n");
};
const consoleTableRows = (data, columns) => {
    if (data instanceof Arr) {
        return data.items.map((item, index) => ({ index: String(index), values: consoleTableValues(item, columns) }));
    }
    if (data instanceof Obj) {
        return shownEntries(data).map(([index, item]) => ({ index, values: consoleTableValues(item, columns) }));
    }
    return [{ index: "0", values: { Value: data } }];
};
const consoleTableValues = (value, columns) => {
    if (value instanceof Obj && !(value instanceof Arr)) {
        if (columns !== undefined)
            return Object.fromEntries(columns.map((column) => [column, shownProperty(value, column)]));
        return Object.fromEntries(shownEntries(value));
    }
    return { Value: value };
};
// A column of a table row, as display shows it: a program accessor (own or inherited) by its label.
const shownProperty = (value, column) => {
    const slot = lookup(value, column);
    return slot !== undefined && isProgramAccessor(slot) ? accessorLabel(slot) : get(value, column);
};
const formatConsoleTableCell = (value) => {
    if (value === undefined)
        return "";
    if (typeof value === "string")
        return value;
    return formatConsoleValue(value, new Set(), 0);
};
