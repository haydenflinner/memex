import { DurableFn, HostDefect, HostWork, Interrupted, promiseControllers } from "./contract.js";
import { locate } from "./errors.js";
import { HostFailure, PendingThrow } from "./model.js";
import { abrupt, Interruption, normal } from "./signals.js";
/** What `Driver.run` returns once the run was suspended: its state is saved, and the VM stopped. */
export const SUSPENDED = Symbol("psychoscript.suspended");
/** What `Driver.run` returns once `cancel` stopped it (a timeout, or the caller interrupting the run). */
export const CANCELLED = Symbol("psychoscript.cancelled");
/** For tests: `onPark` is called each time a run has nothing to do but wait on host calls in flight. */
export const parking = {};
/**
 * Runs the VM (see `Vm`): the only place program execution meets the host. It calls `vm.run` until the program ends,
 * and does what each stop asks: yields to the event loop for a slice, and starts the host calls the VM queued,
 * reporting each outcome back with `vm.complete`. Calls in flight live only here, by host call id, and never become
 * part of the VM's state.
 *
 * A durable call runs as two parts, `start` then `wait`, so suspending can detach the second and keep the JSON data
 * `start` gave. An idempotent call in flight is detached and aborted on suspend, and the call is saved as queued to run
 * again on resume. The VM can be swapped for a restored one between stops (the round-trip test mode does); an outcome
 * goes to whichever VM is current, by host call id.
 */
export class Driver {
    vm;
    context;
    pending = new Map();
    // Calls stopped to suspend or end the run: their outcomes are not reported.
    detached = new Set();
    wake;
    stopping = false;
    stopped;
    suspending = false;
    cancelled = false;
    // Blocking host work interrupted on its own, which interrupts the execution.
    interrupted = false;
    /** Called at every slice and host stop, before queued calls start: the round-trip test mode swaps the VM. */
    checkpoint;
    constructor(vm, 
    /** The run's opaque context, given to every host call. */
    context) {
        this.vm = vm;
        this.context = context;
    }
    /**
     * Runs the VM until the program's body completes, then returns how it ended, `SUSPENDED` once the run was suspended
     * (see `detach`), or `CANCELLED` once cancelled. Host work it started may still be running; `interrupt` stops it.
     * Host work interrupted on its own that reaches the program's body, or blocking host work that is interrupted,
     * rejects with `Interrupted`.
     */
    async run() {
        while (true) {
            if (this.interrupted)
                throw new Interrupted();
            if (this.suspending)
                return SUSPENDED;
            if (this.cancelled)
                return CANCELLED;
            const stop = this.vm.run();
            if (stop.kind === "slice") {
                this.checkpoint?.();
                await new Promise((resolve) => setImmediate(resolve));
                continue;
            }
            if (stop.kind === "host") {
                if (stop.calls.length === 0) {
                    parking.onPark?.();
                    await this.settled();
                    continue;
                }
                this.checkpoint?.();
                // Suspended now: the calls stay queued, and start on resume.
                if (this.suspending)
                    continue;
                for (const handed of stop.calls)
                    this.launch(this.vm.call(handed.id) ?? handed);
                continue;
            }
            if (stop.kind === "stuck") {
                return abrupt(new PendingThrow("Error", "The program is waiting on a promise that can never settle: nothing else is running, so nothing can resolve it. There are no timers or sleep, so don't wait or poll inside a program.", stop.node));
            }
            const outcome = stop.completion;
            if (!outcome.ok && outcome.error instanceof Interruption)
                throw new Interrupted();
            return outcome;
        }
    }
    /**
     * The host calls that block a suspend now: every call in progress except an idempotent call, or a durable call in
     * `started`. A call queued but not started starts on resume, unless its arguments hold host functions, which
     * can't be saved.
     */
    blocking() {
        return this.vm
            .calls()
            .filter((call) => call.holdsFunctions ||
            (call.status !== "queued" && call.status !== "started" && call.policy !== "idempotent"))
            .map((call) => ({ key: call.key, path: call.label }));
    }
    /**
     * Whether the run holds live host values: a call whose function can't be found again, that waits on its result, or
     * whose arguments hold host functions.
     */
    get holdsHostValues() {
        return this.vm.calls().some((call) => call.work !== undefined || call.path === undefined || call.holdsFunctions);
    }
    /**
     * Stops the run to suspend it, once its state is saved: `run` returns `SUSPENDED` at its next step, and calls in
     * flight are detached, so ending them reports nothing.
     */
    detach() {
        this.suspending = true;
        for (const id of this.pending.keys())
            this.detached.add(id);
        this.wake?.();
    }
    /** Stops the run: `run` returns `CANCELLED` at its next step. */
    cancel() {
        this.cancelled = true;
        this.wake?.();
    }
    /**
     * Stops host work still running, aborting each call and waiting for host work that can be waited on; a durable
     * call's work is cancelled unless the run was suspended.
     */
    interrupt() {
        this.stopping = true;
        return (this.stopped ??= this.stop());
    }
    async stop() {
        while (this.pending.size > 0) {
            const entries = [...this.pending.values()];
            this.pending.clear();
            for (const entry of entries)
                entry.abort();
            await Promise.all(entries.map((entry) => entry.done));
        }
        // A suspended run's durable work keeps running, to be waited on at resume.
        if (this.suspending)
            return;
        for (const call of this.vm.calls()) {
            if (call.status !== "started")
                continue;
            call.status = "completed";
            const fn = this.function(call);
            if (!(fn instanceof DurableFn))
                continue;
            const entry = new Pending();
            await new Promise((resolve) => {
                try {
                    settle(fn.cancel(call.data, this.call(call, entry)), entry, this.context, () => resolve());
                }
                catch {
                    resolve();
                }
            });
        }
    }
    /** Starts calls that were queued (including idempotent ones) and waits on durable calls in `started`. */
    resume() {
        if (this.suspending)
            return;
        for (const call of this.vm.calls()) {
            if (call.status === "queued")
                this.launch(call);
            else if (call.status === "started")
                this.wait(call);
        }
    }
    // Starts host work now; its outcome goes back to the VM: a blocking call's continues the job that made it, a
    // concurrent call's waits in the inbox and settles its promise in a later job, in completion order.
    launch(call) {
        call.status = "running";
        const work = call.work;
        if (work !== undefined)
            return this.begin(call, () => work);
        const fn = this.function(call);
        if (fn === undefined) {
            return this.begin(call, () => {
                throw new HostFailure("ExecutionFailure", `${call.label} is not available in this runtime.`);
            });
        }
        if (fn instanceof DurableFn) {
            return this.begin(call, (context) => fn.start(call.args, context), (data) => {
                const current = this.vm.call(call.id);
                if (current === undefined)
                    return;
                current.status = "started";
                current.data = data;
                if (this.stopping || this.detached.has(call.id))
                    return;
                this.wait(current);
            });
        }
        this.begin(call, (context) => fn.run(call.args, context));
    }
    wait(call) {
        const fn = this.function(call);
        if (!(fn instanceof DurableFn))
            return;
        this.begin(call, (context) => fn.wait(call.data, context));
    }
    // The call's host function: the one it was made with, or, in a restored run, the one at its path now.
    function(call) {
        if (call.fn !== undefined)
            return call.fn;
        if (call.path === undefined)
            return undefined;
        return (call.fn = this.vm.ctx.hosts?.resolve(call.path));
    }
    call(call, entry) {
        return new CallContext(call.key, call.args, () => this.suspending, entry, this.context);
    }
    // Runs `make` now, so host functions run before the VM runs another job, and settles what it gives. A success goes
    // to `next` when given, otherwise to the VM.
    begin(call, make, next) {
        const id = call.id;
        const entry = new Pending();
        this.pending.set(id, entry);
        const finish = (settled) => {
            if (this.pending.get(id) === entry)
                this.pending.delete(id);
            this.report(id, settled, next);
        };
        let result;
        try {
            result = make(this.call(call, entry));
        }
        catch (error) {
            return finish({ ok: false, error });
        }
        settle(result, entry, this.context, finish);
    }
    report(id, settled, next) {
        if (next !== undefined && settled.ok)
            return next(settled.value);
        // Stopped to end or suspend the run: nothing is left to settle.
        if (this.stopping || this.detached.has(id))
            return;
        const call = this.vm.call(id);
        if (call === undefined)
            return;
        const interrupted = !settled.ok && settled.error instanceof Interrupted;
        if (call.blocking && interrupted) {
            // Blocking work interrupted on its own interrupts the execution.
            this.interrupted = true;
            this.wake?.();
            return;
        }
        this.vm.complete(id, settled.ok
            ? normal(settled.value)
            : abrupt(interrupted
                ? new Interruption()
                : settled.error instanceof HostDefect
                    ? locate(settled.error.error, call.site)
                    : settled.error));
        this.wake?.();
    }
    settled() {
        if (this.vm.ready || this.suspending || this.cancelled || this.interrupted)
            return Promise.resolve();
        return new Promise((resolve) => {
            this.wake = () => {
                this.wake = undefined;
                resolve();
            };
        });
    }
}
// What a host call gets (see `Call`); its signal is made only when read.
class CallContext {
    key;
    args;
    suspending;
    entry;
    context;
    constructor(key, args, suspending, entry, context) {
        this.key = key;
        this.args = args;
        this.suspending = suspending;
        this.entry = entry;
        this.context = context;
    }
    get signal() {
        return this.entry.signal;
    }
}
// One call in flight: its abort controller, made when the call first reads its signal, and, for `HostWork`, how to
// stop it and when it ends, which stopping the run waits for.
class Pending {
    controller;
    // The controller of a call the VM made itself, whose Promise this entry settles.
    made;
    stop = undefined;
    done;
    get signal() {
        return (this.controller ??= new AbortController()).signal;
    }
    abort() {
        this.controller?.abort();
        this.made?.()?.abort();
        this.stop?.();
    }
}
// Settles what a host function returned: `HostWork` starts, a Promise settles, and anything else is its value.
const settle = (result, entry, context, finish) => {
    if (result instanceof HostWork) {
        let ended = false;
        let resolve;
        entry.stop = result.start(context, (settled) => {
            ended = true;
            resolve?.();
            finish(settled);
        });
        if (!ended)
            entry.done = new Promise((done) => (resolve = done));
        return;
    }
    if (result instanceof Promise) {
        entry.made = promiseControllers.get(result);
        result.then((value) => finish({ ok: true, value }), (error) => finish({ ok: false, error }));
        return;
    }
    finish({ ok: true, value: result });
};
