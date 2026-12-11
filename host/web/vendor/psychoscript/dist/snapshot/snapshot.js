import { SnapshotError } from "./codec.js";
export { SnapshotError };
/** A snapshot as bytes: UTF-8 JSON. */
export const toBytes = (snapshot) => new TextEncoder().encode(JSON.stringify(snapshot));
/** Reads bytes `toBytes` wrote; `restore` checks what they hold. */
export const fromBytes = (bytes) => {
    try {
        return JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
    }
    catch (error) {
        throw new SnapshotError(`Invalid snapshot: the bytes are not UTF-8 JSON (${String(error)}).`);
    }
};
/** The snapshot format this build writes and reads (see `src/snapshot.ts`). */
export const FORMAT = 3;
export const hostsId = (ctx) => hash([...ctx.intrinsics.hosts(), ...(ctx.hosts?.shape ?? [])].join("\n"));
// --- Validation ---
const fail = (message) => {
    throw new SnapshotError(`Invalid snapshot: ${message}`);
};
const object = (value, what) => typeof value === "object" && value !== null && !Array.isArray(value)
    ? value
    : fail(`${what} is not an object.`);
const array = (value, what) => Array.isArray(value) ? value : fail(`${what} is not a list.`);
const string = (value, what) => typeof value === "string" ? value : fail(`${what} is not text.`);
const number = (value, what) => typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : fail(`${what} is not a number.`);
const json = (value, what) => {
    if (value === undefined)
        fail(`${what} is missing.`);
    return value;
};
const limit = (value, what) => (value === null ? null : number(value, what));
/** A saved state's header, checked in full, before anything is restored. */
export const header = (saved) => validate(saved).header;
// The header is checked in full; records are checked as they are decoded.
export const validate = (saved) => {
    const root = object(saved, "the snapshot");
    if (root.format !== FORMAT)
        fail(`format ${String(root.format)} is not ${FORMAT}.`);
    const header = object(root.header, "the header");
    const limits = object(header.limits, "the limits");
    const budget = object(header.budget, "the budget");
    const checked = {
        build: string(header.build, "the build"),
        hosts: string(header.hosts, "the host globals"),
        runId: string(header.runId, "the run id"),
        sources: array(header.sources, "the sources").map((item) => {
            const source = object(item, "a source");
            return {
                id: string(source.id, "a source id"),
                code: string(source.code, "a source"),
                hash: string(source.hash, "a source hash"),
                bytecode: string(source.bytecode, "a bytecode hash"),
            };
        }),
        limits: {
            timeoutMs: limit(limits.timeoutMs, "timeoutMs"),
            maxOutputBytes: limit(limits.maxOutputBytes, "maxOutputBytes"),
        },
        budget: { activeMs: number(budget.activeMs, "the active time") },
        metadata: json(header.metadata, "the metadata"),
    };
    const roots = array(root.roots, "the roots");
    if (roots.length < 3)
        fail("there are fewer than three roots.");
    return {
        format: FORMAT,
        header: checked,
        roots: roots,
        records: array(root.records, "the records"),
    };
};
// --- Helpers ---
// FNV-1a over UTF-16 code units, twice with different offsets: a fingerprint, not a security check.
export const hash = (text) => {
    let a = 0x811c9dc5;
    let b = 0x01000193 ^ 0x9e3779b9;
    for (let at = 0; at < text.length; at++) {
        const code = text.charCodeAt(at);
        a = Math.imul(a ^ code, 0x01000193);
        b = Math.imul(b ^ code, 0x01000193) ^ (b >>> 13);
    }
    return (a >>> 0).toString(16).padStart(8, "0") + (b >>> 0).toString(16).padStart(8, "0");
};
