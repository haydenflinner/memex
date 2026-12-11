import { locate } from "./runtime/errors.js";
/**
 * Host work the program waits on. The VM queues it and hands it to the driver at its next stop; the driver runs it and
 * reports how it ended with `Vm.complete`. A concurrent call's outcome waits in the inbox and settles its promise in a
 * later job; a blocking call stops the VM, and no other job runs until it ends. Its live parts, the host function and
 * what it returned, are never saved: a resumed run finds the function again by `path`.
 */
export class HostCall {
    id;
    key;
    policy;
    args;
    blocking;
    resolving;
    site;
    /**
     * Where the call is: `queued` (written ahead, not started), `running` (or in `start` for a durable call),
     * `started` (a durable call whose `start` returned its `data`, now in `wait`), or `completed`.
     */
    status = "queued";
    /** The JSON data a durable call's `start` returned, saved so a resumed run can call `wait(data)`. */
    data = undefined;
    /** The host function, while the call is in progress. */
    fn = undefined;
    /** What a host function returned and left pending (an Effect, or a Promise), which the driver waits on. */
    work = undefined;
    /** Whether host functions crossed back among its arguments: they have no data form, so it blocks a suspend. */
    holdsFunctions = false;
    /** What the program names it by, where it is among the host globals, and whose hooks save what it returns. */
    label;
    path;
    owner;
    constructor(id, 
    /** The call's stable idempotency key, `<runId>:<callId>`. */
    key, target, policy, 
    /** The arguments as they crossed to the host. */
    args, 
    /** The running job waits for it: its outcome continues the frame that asked, before any other job. */
    blocking, 
    /** Settles a concurrent call's promise. */
    resolving, 
    /** The call that started the work, where a defect it raises is located. */
    site) {
        this.id = id;
        this.key = key;
        this.policy = policy;
        this.args = args;
        this.blocking = blocking;
        this.resolving = resolving;
        this.site = site;
        this.label = target.label;
        this.path = target.path;
        this.owner = target.owner;
    }
}
/**
 * CreateResolvingFunctions as data: settles one promise at most once, however many `Resolver`s share it. `reject` takes
 * the failure as thrown; one without a location is located at `site`, the call that created the promise.
 */
export class Resolving {
    scheduler;
    promise;
    site;
    done = false;
    constructor(scheduler, promise, site) {
        this.scheduler = scheduler;
        this.promise = promise;
        this.site = site;
    }
    resolve(resolution) {
        if (this.done)
            return;
        this.done = true;
        this.scheduler.resolveWith(this.promise, resolution, this.site);
    }
    reject(reason) {
        if (this.done)
            return;
        this.done = true;
        this.scheduler.reject(this.promise, locate(reason, this.site));
    }
}
