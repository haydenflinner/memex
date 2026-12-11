import { normalizeError, locate } from "./runtime/errors.js";
import { MAX_PENDING_PROMISES } from "./runtime/limits.js";
import { IteratorSymbol, rangeError, typeError } from "./runtime/model.js";
import { access, Arr, BoundFn, Fn, GetterCall, isProgramAccessor, lookup, peek, iteratorResult, Obj, Position, PromiseObj, Resolver, } from "./runtime/objects.js";
import { builtinCursor, isThenable } from "./runtime/operations.js";
import { adoptThenable, capability, finishCombination, react } from "./runtime/promises.js";
import { describeValue, typeofValue } from "./runtime/references.js";
import { abrupt, Interruption, Invoke, MAX_CALL_DEPTH, normal } from "./runtime/signals.js";
import { Resolving } from "./scheduler.js";
import { internalCode, VmIntrinsic } from "./prelude/internal.js";
import { CodeFlags } from "./opcodes.js";
import { Mode } from "./vm.js";
/**
 * Target for a `Promise.prototype.finally` cleanup frame running in `Mode.SETTLE`.
 * When the cleanup completes with `result`, chains `finallyCleaned` and `finallyOutcome` reactions.
 */
export class FinallyTarget {
    vm;
    made;
    site;
    outcome;
    constructor(vm, made, site, outcome) {
        this.vm = vm;
        this.made = made;
        this.site = site;
        this.outcome = outcome;
    }
    resolve(result) {
        const after = this.vm.scheduler.promiseResolve(result);
        const derived = capability(this.vm.ctx, this.site);
        this.vm.scheduler.then(after, { kind: "finallyCleaned", target: derived });
        this.vm.scheduler.then(derived.promise, {
            kind: "finallyOutcome",
            target: this.made,
            outcome: this.outcome,
        });
    }
    reject(reason) {
        this.made.reject(reason);
    }
}
/**
 * Target for `$vmAsyncFromSyncClose`: regardless of whether `iterator.return()` succeeds or throws,
 * the original rejection reason wins.
 */
export class AsyncFromSyncCloseTarget {
    made;
    reason;
    constructor(made, reason) {
        this.made = made;
        this.reason = reason;
    }
    resolve(_value) {
        this.made.reject(this.reason);
    }
    reject(_error) {
        this.made.reject(this.reason);
    }
}
export class VmScheduler {
    vm;
    intrinsicThen;
    parked = new Map();
    queue = [];
    head = 0;
    pending = 0;
    nextID = 0;
    unhandled = new Map();
    constructor(vm) {
        this.vm = vm;
    }
    get hasJobs() {
        return this.head < this.queue.length;
    }
    newPromise() {
        if (this.pending >= MAX_PENDING_PROMISES) {
            throw rangeError(`Too many pending promises (limit ${MAX_PENDING_PROMISES}); await promises before creating more.`);
        }
        this.pending++;
        return new PromiseObj(this.vm.ctx.builtins.Promise, this.nextID++);
    }
    resolving(promise, site) {
        return new Resolving(this, promise, site);
    }
    then(promise, reaction) {
        if (promise.state === "pending") {
            promise.reactions.push(reaction);
        }
        else {
            if (promise.state === "rejected")
                this.unhandled.delete(promise);
            const settled = promise.state === "fulfilled" ? normal(promise.result) : abrupt(promise.result);
            this.enqueue({ kind: "reaction", reaction, settled });
        }
        promise.handled = true;
    }
    detach(promise, reaction) {
        const index = promise.reactions.indexOf(reaction);
        if (index >= 0)
            promise.reactions.splice(index, 1);
    }
    promiseResolve(value) {
        if (value instanceof PromiseObj)
            return value;
        const promise = this.newPromise();
        this.resolveWith(promise, value);
        return promise;
    }
    reject(promise, reason) {
        this.settle(promise, abrupt(reason));
    }
    resolveWith(promise, resolution, site) {
        if (resolution === promise) {
            const cycle = typeError("Chaining cycle detected: a promise cannot resolve with itself.", site);
            this.settle(promise, abrupt(cycle));
            return;
        }
        if (!(resolution instanceof Obj)) {
            this.settle(promise, normal(resolution));
            return;
        }
        const then = access(resolution, "then");
        // A program `then` getter is program code, so it runs in a job of its own (`$vmThenableGet`).
        if (then instanceof GetterCall) {
            this.enqueue({ kind: "thenable-get", promise, thenable: resolution });
            return;
        }
        if (typeofValue(then) !== "function") {
            this.settle(promise, normal(resolution));
            return;
        }
        this.enqueue({ kind: "thenable", promise, thenable: resolution, then });
    }
    settle(promise, completion) {
        if (promise.state !== "pending")
            return;
        this.pending--;
        promise.state = completion.ok ? "fulfilled" : "rejected";
        promise.result = completion.ok ? completion.value : completion.error;
        const reactions = promise.reactions;
        promise.reactions = [];
        if (!completion.ok && !promise.handled && !(completion.error instanceof Interruption)) {
            const failure = normalizeError(completion.error);
            this.unhandled.set(promise, {
                ...failure,
                message: `Unhandled rejection from an un-awaited promise: ${failure.message}`,
            });
        }
        for (const reaction of reactions) {
            this.enqueue({ kind: "reaction", reaction, settled: completion });
        }
    }
    enqueue(job) {
        this.queue.push(job);
    }
    dequeue() {
        if (this.head === this.queue.length) {
            if (this.head > 0) {
                this.queue.length = 0;
                this.head = 0;
            }
            return undefined;
        }
        const job = this.queue[this.head++];
        if (this.head > 4096 && this.head * 2 > this.queue.length) {
            this.queue.splice(0, this.head);
            this.head = 0;
        }
        return job;
    }
    compact() {
        this.queue.splice(0, this.head);
        this.head = 0;
    }
    park(frames, promise, node, result) {
        this.parked.set(frames[0], { promise, node, result });
        this.then(promise, { kind: "await", frames });
    }
    stuckAwait() {
        const results = new Set();
        for (const parked of this.parked.values()) {
            if (parked.result instanceof PromiseObj)
                results.add(parked.result);
        }
        const located = [...this.parked.values()].filter((parked) => parked.node !== undefined);
        return (located.find((parked) => !results.has(parked.promise)) ?? located[0])?.node;
    }
    diagnostics() {
        return [...this.unhandled].sort(([left], [right]) => left.id - right.id).map(([, diagnostic]) => diagnostic);
    }
    beginJob(job) {
        const vm = this.vm;
        if (job.kind === "thenable-get") {
            const resolving = this.resolving(job.promise);
            const proto = vm.ctx.builtins.Function;
            vm.pushInternal(internalCode("$vmThenableGet"), [job.thenable, new Resolver(proto, "", resolving, "resolve"), new Resolver(proto, "", resolving, "reject")], undefined, Mode.REJECT_ONLY, resolving);
            return;
        }
        if (job.kind === "thenable") {
            const call = adoptThenable(vm.ctx, job.promise, job.thenable, job.then);
            if (call === undefined || call.kind !== "thenable")
                return;
            this.enterSettlingCall(undefined, call.then, call.thenable, call.functions, Mode.REJECT_ONLY, call.resolving, undefined, undefined);
            return;
        }
        const reaction = job.reaction;
        if (reaction.kind === "await") {
            const frames = reaction.frames;
            this.parked.delete(frames[0]);
            for (const f of frames) {
                if (f.counted)
                    vm.depth++;
                vm.frames.push(f);
            }
            const top = frames[frames.length - 1];
            if (job.settled.ok) {
                top.regs[top.sp++] = job.settled.value;
                return;
            }
            top.pc--;
            vm.unwind(job.settled.error);
            return;
        }
        if (reaction.kind === "asyncFromSync") {
            if (job.settled.ok) {
                reaction.made.resolve(iteratorResult(vm.ctx.builtins.Object, job.settled.value, reaction.done));
                return;
            }
            if (reaction.done ||
                reaction.close === undefined ||
                job.settled.error instanceof Interruption ||
                reaction.close instanceof Position) {
                reaction.made.reject(job.settled.error);
                return;
            }
            vm.pushInternal(internalCode("$vmAsyncFromSyncClose"), [reaction.close.iterator], reaction.site, Mode.SETTLE, new AsyncFromSyncCloseTarget(reaction.made, job.settled.error));
            return;
        }
        const call = react(vm.ctx, reaction, job.settled);
        if (call === undefined)
            return;
        if (call.kind === "handler") {
            this.enterSettlingCall(undefined, call.handler, undefined, [call.argument], Mode.SETTLE, call.derived, undefined, undefined);
            return;
        }
        if (call.kind === "finally") {
            this.enterSettlingCall(undefined, call.cleanup, undefined, [], Mode.SETTLE, new FinallyTarget(vm, call.made, call.site, call.outcome), undefined, call.site);
        }
    }
    enterSettlingCall(callerFrame, callable, thisVal, args, mode, target, answer, site) {
        const vm = this.vm;
        while (callable instanceof BoundFn) {
            thisVal = callable.boundThis;
            args = [...callable.boundArgs, ...args];
            callable = callable.target;
        }
        if (callable instanceof Resolver) {
            try {
                const res = callable.invoke(thisVal, args);
                if (mode === Mode.SETTLE)
                    target.resolve(res);
            }
            catch (err) {
                target.reject(locate(err, site ?? vm.currentSite()));
            }
            if (answer !== undefined && callerFrame !== undefined) {
                callerFrame.regs[callerFrame.sp++] = answer;
            }
            return 0;
        }
        if (callable instanceof Fn) {
            const code = callable.code;
            if ((code.flags & (CodeFlags.ASYNC | CodeFlags.GENERATOR | CodeFlags.CLASS_CONSTRUCTOR)) === 0) {
                const counted = (code.flags & CodeFlags.INTERNAL) === 0;
                if (counted && vm.depth > MAX_CALL_DEPTH) {
                    target.reject(rangeError("Maximum call stack size exceeded", site ?? vm.currentSite()));
                    if (answer !== undefined && callerFrame !== undefined) {
                        callerFrame.regs[callerFrame.sp++] = answer;
                    }
                    return 0;
                }
                vm.pushFn(callable, thisVal, args, site ?? callerFrame?.origin, mode, target, answer);
                return 1;
            }
        }
        vm.pushInternal(internalCode("$vmSettleCall"), [callable, thisVal, new Arr(vm.ctx.builtins.Array, args)], site ?? callerFrame?.origin, mode, target, answer);
        return 1;
    }
    handlePromisePush(callerFrame, kindName, slots, site) {
        // An executor's result is ignored and only its failure rejects; `Promise.try` settles with its callback's outcome.
        if (kindName === "Promise executor" || kindName === "Promise.try") {
            const made = slots[0];
            const mode = kindName === "Promise.try" ? Mode.SETTLE : Mode.REJECT_ONLY;
            return this.enterSettlingCall(callerFrame, slots[1], undefined, slots[2], mode, made, made.promise, site);
        }
        if (kindName === "Promise combinator") {
            const made = slots[0];
            this.vm.pushInternal(internalCode("$vmCombine"), [slots[1], slots[2]], site ?? callerFrame.origin, Mode.REJECT_ONLY, made, made.promise);
            return 1;
        }
        return undefined;
    }
}
export const registerAsyncIntrinsics = (map, vm) => {
    const ctx = vm.ctx;
    const builtins = ctx.builtins;
    const add = (name, fn) => {
        map.set(name, new VmIntrinsic(name, fn));
    };
    add("$Apply", ([callable, thisVal, args]) => {
        const argItems = args instanceof Arr ? [...args.items] : [];
        return new Invoke(callable, thisVal, argItems, vm.currentSite());
    });
    add("$CombineStart", ([nameVal, items]) => {
        const name = nameVal;
        // Only whether there is a method: `$vmCombine`'s for...of reads it (a getter too) in program code.
        const slot = items instanceof Obj ? lookup(items, IteratorSymbol) : undefined;
        const method = slot === undefined || isProgramAccessor(slot) ? slot : peek(items, IteratorSymbol);
        const isIter = builtinCursor(builtins, items) !== undefined || (method !== undefined && method !== null);
        if (!isIter) {
            throw typeError(`Promise.${name} expects a synchronous iterable, received ${describeValue(items)}.`);
        }
        const top = vm.frames[vm.frames.length - 1];
        const made = top.target;
        const comb = { name, made, values: [], reasons: [], remaining: 1, attached: [] };
        return comb;
    });
    add("$CombineAdd", ([combVal, item]) => {
        const c = combVal;
        const p = vm.scheduler.promiseResolve(item);
        const reaction = { kind: "combinator", combination: c, index: c.values.length, called: false };
        c.values.push(undefined);
        c.reasons.push(undefined);
        c.remaining++;
        c.attached.push([p, reaction]);
        vm.scheduler.then(p, reaction);
        return undefined;
    });
    add("$CombineEnd", ([combVal]) => {
        const c = combVal;
        if (c.name === "race" && c.attached.length === 0) {
            throw typeError("Promise.race([]) would never settle; provide at least one promise or value.");
        }
        finishCombination(ctx, c);
        return undefined;
    });
    add("$IsThenable", ([val]) => isThenable(val));
};
