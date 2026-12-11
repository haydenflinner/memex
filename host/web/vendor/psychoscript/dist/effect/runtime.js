export * as Runtime from "./runtime.js";
import { Effect } from "effect";
import { adapt } from "./work.js";
import { Interrupted } from "../runtime/contract.js";
import { checkMaxBytes, finishExecution, makeProgram, resumeProgram, startProgram, SuspendError, } from "../runtime/execute.js";
import { makeSetup } from "../runtime/options.js";
import { SnapshotError } from "../snapshot/snapshot.js";
export { SuspendError };
/**
 * Creates a runtime whose programs reach the host globals `options.globals` makes for each run. Throws a `RangeError`
 * for invalid limits.
 */
export const make = (options = {}) => {
    const setup = { ...makeSetup(options), adapt };
    const program = (code, programOptions) => wrap(makeProgram(() => startProgram(setup, code, programOptions?.bindings, programOptions?.runId)));
    return {
        execute: (code, programOptions) => Effect.flatMap(Effect.context(), (services) => fromPromise((signal) => finishExecution(makeProgram(() => startProgram(setup, code, programOptions?.bindings, programOptions?.runId)).run({
            signal,
            context: services,
        })))),
        program,
        resume: (state) => wrap(makeProgram(() => resumeProgram(setup, state))),
    };
};
// The Effect API over a program's Promise one: `run` gives host calls the caller's services, and interrupting it
// aborts the run.
const wrap = (program) => ({
    run: () => Effect.flatMap(Effect.context(), (services) => fromPromise((signal) => program.run({ signal, context: services }))),
    suspend: (options) => {
        const maxBytes = options?.maxBytes;
        checkMaxBytes(maxBytes);
        return fromPromise(() => program.suspend(maxBytes));
    },
});
// A Promise as an Effect: `Interrupted` interrupts, a `SuspendError` or `SnapshotError` fails, and anything else is a
// defect. Interrupting the Effect aborts the signal and waits for the Promise to settle.
const fromPromise = (start) => Effect.callback((resume) => {
    const controller = new AbortController();
    const settled = start(controller.signal).then((value) => resume(Effect.succeed(value)), (error) => resume(error instanceof Interrupted
        ? Effect.interrupt
        : error instanceof SuspendError || error instanceof SnapshotError
            ? Effect.fail(error)
            : Effect.die(error)));
    return Effect.promise(() => {
        controller.abort();
        return settled;
    });
});
