export * as Runtime from "./runtime.js";
import { Interrupted } from "./runtime/contract.js";
import { checkMaxBytes, finishExecution, makeProgram, resumeProgram, startProgram, SuspendError, } from "./runtime/execute.js";
import { makeSetup } from "./runtime/options.js";
export { SuspendError };
/**
 * Creates a runtime whose programs reach the host globals `options.globals` makes for each run. Throws a `RangeError`
 * for invalid limits.
 */
export const make = (options = {}) => {
    const setup = makeSetup(options);
    const start = (code, programOptions) => makeProgram(() => startProgram(setup, code, programOptions?.bindings, programOptions?.runId));
    return {
        execute: (code, executeOptions) => aborting(finishExecution(start(code, executeOptions).run({ signal: executeOptions?.signal })), executeOptions?.signal),
        program: (code, programOptions) => wrap(start(code, programOptions)),
        resume: (state) => wrap(makeProgram(() => resumeProgram(setup, state))),
    };
};
const wrap = (program) => ({
    run: (runOptions) => aborting(program.run({ signal: runOptions?.signal }), runOptions?.signal),
    suspend: async (suspendOptions) => {
        checkMaxBytes(suspendOptions?.maxBytes);
        return program.suspend(suspendOptions?.maxBytes);
    },
});
// An aborted run rejects with a DOMException named "AbortError", as `fetch` does; its cause is the signal's reason.
const aborting = (promise, signal) => promise.catch((error) => {
    if (!(error instanceof Interrupted))
        throw error;
    const abort = new DOMException("The run was aborted.", "AbortError");
    if (signal?.reason !== undefined)
        Object.defineProperty(abort, "cause", { value: signal.reason, configurable: true });
    throw abort;
});
