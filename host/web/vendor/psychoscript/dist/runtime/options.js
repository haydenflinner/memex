/** A runtime's setup from its options. Throws a `RangeError` for invalid limits. */
export const makeSetup = (options) => ({
    limits: {
        timeoutMs: validateLimit("timeoutMs", options.limits?.timeoutMs, 1),
        maxOutputBytes: validateLimit("maxOutputBytes", options.limits?.maxOutputBytes, 0),
    },
    globals: options.globals,
    modules: options.modules,
    translate: {
        functions: options.translate?.functions ?? "error",
        promises: options.translate?.promises ?? "error",
    },
});
const validateLimit = (name, value, minimum) => {
    if (value !== undefined && (!Number.isSafeInteger(value) || value < minimum)) {
        throw new RangeError(`${name} must be a safe integer greater than or equal to ${minimum}.`);
    }
    return value;
};
