import { Throw, typeError } from "./runtime/model.js";
import { GeneratorObj, get, iteratorResult, Obj, Opaque, Position, } from "./runtime/objects.js";
import { requireIteratorMethod, requireIteratorObject } from "./runtime/operations.js";
import { capability } from "./runtime/promises.js";
import { abrupt, Interruption, normal, Resume } from "./runtime/signals.js";
import { internalCode, VmIntrinsic } from "./prelude/internal.js";
import { CodeFlags, Op } from "./opcodes.js";
import { CustomIter, Mode, REDO, REDO_ENTERED } from "./vm.js";
/**
 * CreateAsyncFromSyncIterator's object: an async iterator over a synchronous one, for `for await` and an async
 * generator's `yield*`. Its methods are the `%AsyncFromSyncIterator%` intrinsics, so it is plain data.
 */
export class AsyncFromSyncIterator extends Opaque {
    sync;
    site;
    tag = "AsyncFromSyncIterator";
    constructor(proto, 
    /** The synchronous iterator it drives. */
    sync, 
    /** Where it was made, so a failure that rejects one of its promises is located there. */
    site) {
        super(proto);
        this.sync = sync;
        this.site = site;
    }
    get describe() {
        return "an iterator";
    }
}
const result = (vm, value, done) => iteratorResult(vm.ctx.builtins.Object, value, done);
// A request reaches a resumed body as a number on its stack (see `RESUME`): its index here.
const REQUEST_KINDS = ["next", "throw", "return"];
const NO_THROW_METHOD = "The delegated iterator does not provide a throw() method.";
// Hands a resumed body its request: the value, then the kind's number.
const pushRequest = (frame, request) => {
    frame.regs[frame.sp++] = request.value;
    frame.regs[frame.sp++] = request.kind === "next" ? 0 : request.kind === "throw" ? 1 : 2;
};
// Takes the generator's body off the job stack, to continue after the instruction at `pc`.
const suspend = (vm, generator, frame, pc, sp) => {
    generator.frame = frame;
    frame.pc = pc + 1;
    frame.sp = sp;
    vm.frames.pop();
    if (frame.counted)
        vm.depth--;
};
// A synchronous generator's step answers the caller now on the stack: a `for...of` waiting at `ITER_STEP` takes the
// value or leaves the loop; any other caller receives an iterator result.
const answerCallerWide = (caller, code, pc, prevW, w, value, done) => {
    if (done) {
        caller.pc = ((prevW >>> 16) << 16) | (w >>> 16);
        return;
    }
    const prev2W = pc > 1 ? code[pc - 2] : 0;
    const slot = (prev2W & 0xff) === Op.EXTRA
        ? ((prev2W >>> 16) << 16) | (prevW & 0xff00) | ((w >>> 8) & 0xff)
        : (prevW & 0xff00) | ((w >>> 8) & 0xff);
    caller.regs[slot].done = false;
    caller.regs[caller.sp++] = value;
    caller.pc = pc + ((code[pc + 1] & 0xff) === Op.EXTRA ? 3 : 2);
};
const answerCaller = (vm, value, done) => {
    const caller = vm.frames[vm.frames.length - 1];
    const pc = caller.pc;
    const code = caller.code.code;
    const w = code[pc];
    if ((w & 0xff) !== Op.ITER_STEP) {
        caller.regs[caller.sp++] = result(vm, value, done);
        caller.pc = pc + 1;
        return;
    }
    const prevW = pc > 0 ? code[pc - 1] : 0;
    if ((prevW & 0xff) === Op.EXTRA)
        return answerCallerWide(caller, code, pc, prevW, w, value, done);
    if (done) {
        caller.pc = w >>> 16;
        return;
    }
    ;
    caller.regs[(w >>> 8) & 0xff].done = false;
    caller.regs[caller.sp++] = value;
    caller.pc = pc + 2;
};
/** Generator.prototype.next/return/throw: the body runs on the caller's job stack until it yields, returns, or throws. */
export const generatorStep = (vm, generator, kind, value) => {
    if (generator.state === "executing") {
        throw typeError(generator.proto === vm.ctx.builtins.IteratorHelper
            ? "Iterator helper is already running."
            : "Generator is already running.");
    }
    if (generator.state === "suspendedStart" && kind !== "next")
        generator.state = "completed";
    if (generator.state === "completed") {
        if (kind === "throw")
            throw new Throw(value);
        return result(vm, kind === "return" ? value : undefined, true);
    }
    generator.state = "executing";
    return new Resume(generator, { kind, value });
};
/**
 * AsyncGenerator.prototype.next/return/throw: queue the request with its promise, and run the body now if it is
 * waiting for one. A request that arrives while the body runs is answered when the body reaches it.
 */
export const generatorRequest = (vm, thisValue, kind, value) => {
    const resolving = vm.scheduler.resolving(vm.scheduler.newPromise());
    const promise = resolving.promise;
    if (!(thisValue instanceof GeneratorObj) || !thisValue.asynchronous) {
        resolving.reject(typeError(`AsyncGenerator.prototype.${kind} called on incompatible receiver.`));
        return promise;
    }
    const generator = thisValue;
    const state = generator.state;
    if (kind === "next" && state === "completed") {
        resolving.resolve(result(vm, undefined, true));
        return promise;
    }
    if (kind === "throw") {
        if (state === "suspendedStart")
            generator.state = "completed";
        if (generator.state === "completed") {
            resolving.reject(new Throw(value));
            return promise;
        }
    }
    const queued = { kind, value };
    generator.queue.push({ request: queued, resolving });
    if (kind === "return" && (state === "suspendedStart" || state === "completed")) {
        generator.state = "awaiting-return";
        awaitReturn(vm, generator);
        return promise;
    }
    if (state !== "suspendedStart" && state !== "suspendedYield")
        return promise;
    generator.state = "executing";
    return new Resume(generator, queued);
};
// AsyncGeneratorCompleteStep: answer the oldest request.
const completeStep = (vm, generator, completion, done) => {
    const next = generator.queue.shift();
    if (completion.ok)
        next.resolving.resolve(result(vm, completion.value, done));
    else
        next.resolving.reject(completion.error);
};
// AsyncGeneratorDrainQueue: once the body has ended, answer the remaining requests in order.
const drainQueue = (vm, generator) => {
    generator.state = "draining";
    while (true) {
        const next = generator.queue[0];
        if (next === undefined) {
            generator.state = "completed";
            return;
        }
        if (next.request.kind === "return") {
            generator.state = "awaiting-return";
            return awaitReturn(vm, generator);
        }
        completeStep(vm, generator, next.request.kind === "throw" ? abrupt(new Throw(next.request.value)) : normal(undefined), true);
    }
};
// AsyncGeneratorAwaitReturn: a `return(value)` on an ended or unstarted generator settles once `value` does.
const awaitReturn = (vm, generator) => {
    try {
        vm.scheduler.then(vm.scheduler.promiseResolve(generator.queue[0].request.value), {
            kind: "awaitReturn",
            generator,
        });
    }
    catch (error) {
        finishAwaitReturn(vm, generator, abrupt(error));
    }
};
/** The `awaitReturn` reaction: answers the `return` request with how its value settled, then drains the queue. */
export const finishAwaitReturn = (vm, generator, completion) => {
    completeStep(vm, generator, completion, true);
    drainQueue(vm, generator);
};
export const execGeneratorStart = (vm, frame, pc, sp) => {
    const fn = frame.fn;
    const isAsync = (frame.code.flags & CodeFlags.ASYNC) !== 0;
    const proto = get(fn, "prototype");
    const builtins = vm.ctx.builtins;
    const gen = new GeneratorObj(proto instanceof Obj ? proto : isAsync ? builtins.AsyncGenerator : builtins.Generator, isAsync);
    gen.state = "suspendedStart";
    frame.mode = Mode.GENERATOR;
    frame.target = gen;
    suspend(vm, gen, frame, pc, sp);
    const caller = vm.frames[vm.frames.length - 1];
    caller.regs[caller.sp++] = gen;
    caller.pc++;
};
export const execYield = (vm, frame, pc, sp) => {
    const v = frame.regs[--sp];
    const gen = frame.target;
    if (!gen.asynchronous) {
        gen.state = "suspendedYield";
        suspend(vm, gen, frame, pc, sp);
        answerCaller(vm, v, false);
        return true;
    }
    completeStep(vm, gen, normal(v), false);
    const next = gen.queue[0];
    if (next !== undefined) {
        frame.sp = sp;
        frame.pc = pc + 1;
        pushRequest(frame, next.request);
        return false;
    }
    gen.state = "suspendedYield";
    suspend(vm, gen, frame, pc, sp);
    vm.deliverAnswer(frame);
    return true;
};
export const execResume = (frame, bx, pc, sp) => {
    const kind = frame.regs[--sp];
    if (kind === 0) {
        frame.sp = sp;
        return bx;
    }
    if (kind === 1) {
        const errVal = frame.regs[--sp];
        frame.pc = pc;
        frame.sp = sp;
        throw new Throw(errVal);
    }
    frame.sp = sp;
    return pc + 1;
};
const synchronous = (frame) => frame.mode === Mode.CALLER ||
    frame.mode === Mode.REDO ||
    frame.mode === Mode.CONSTRUCT ||
    (frame.mode === Mode.GENERATOR && !frame.target.asynchronous);
export const execAwait = (vm, frame, a, pc, sp) => {
    const v = frame.regs[--sp];
    frame.pc = pc;
    frame.sp = sp;
    const promise = vm.scheduler.promiseResolve(v);
    const site = a === 1 ? undefined : frame.code.siteAt(pc);
    frame.pc = pc + 1;
    let bIdx = vm.frames.length - 1;
    // Only `$vmHostWait` awaits under synchronous code (a host call waiting on its arguments): a getter an iterator op
    // runs (`Mode.REDO`) and a synchronous generator's body run inside their caller's job, so the await parks it all.
    while (bIdx > 0 && synchronous(vm.frames[bIdx]))
        bIdx--;
    const cut = vm.frames.splice(bIdx);
    for (const f of cut) {
        if (f.counted)
            vm.depth--;
    }
    const root = cut[0];
    const result = root.mode === Mode.ASYNC || root.mode === Mode.REJECT_ONLY
        ? root.target.promise
        : root.mode === Mode.GENERATOR
            ? root.target.queue[0]?.resolving.promise
            : undefined;
    vm.deliverAnswer(root);
    vm.scheduler.park(cut, promise, site, result);
};
export const execYstar = (vm, frame, itSlot, bx, pc, sp) => {
    const kind = frame.regs[sp - 1];
    const recv = frame.regs[sp - 2];
    const rec = frame.regs[itSlot];
    const site = frame.code.siteAt(pc) ?? frame.origin;
    if (kind === 0) {
        frame.regs[sp - 2] = rec.iterator;
        frame.regs[sp - 1] = rec.next;
        frame.regs[sp] = recv;
        frame.sp = sp + 1;
        return bx;
    }
    const methodName = REQUEST_KINDS[kind];
    const method = vm.redoRead(frame, rec.iterator, methodName, rec.iterator, pc, sp, []);
    if (method === REDO)
        return REDO_ENTERED;
    if (method === undefined || method === null) {
        frame.sp = sp - 1;
        return pc + 1;
    }
    const callable = requireIteratorMethod(method, `Iterator ${methodName}`, site);
    frame.regs[sp - 2] = rec.iterator;
    frame.regs[sp - 1] = callable;
    frame.regs[sp] = recv;
    frame.sp = sp + 1;
    return bx;
};
export const execYstarResult = (vm, frame, kindSlot, bx, pc, sp) => {
    const res = frame.regs[sp - 1];
    const kind = frame.regs[kindSlot];
    const site = frame.code.siteAt(pc) ?? frame.origin;
    const obj = requireIteratorObject(res, `Iterator ${REQUEST_KINDS[kind]}() result`, site);
    const reads = [];
    const done = vm.redoRead(frame, obj, "done", obj, pc, sp, reads);
    if (done === REDO)
        return REDO_ENTERED;
    const value = vm.redoRead(frame, obj, "value", obj, pc, sp, reads);
    if (value === REDO)
        return REDO_ENTERED;
    frame.regs[sp - 1] = value;
    return done ? bx : pc + 1;
};
/** Puts a suspended generator's body back on the job stack, handing it `request` unless it has not started yet. */
export const resumeVmGenerator = (vm, gen, request) => {
    const f = gen.frame;
    gen.frame = undefined;
    if (gen.asynchronous)
        f.answer = gen.queue[0].resolving.promise;
    if ((f.code.code[f.pc - 1] & 0xff) !== Op.GENERATOR_START)
        pushRequest(f, request);
    if (f.counted)
        vm.depth++;
    vm.frames.push(f);
};
export const completeGeneratorReturn = (vm, frame, v) => {
    const gen = frame.target;
    vm.frames.pop();
    gen.frame = undefined;
    if (!gen.asynchronous) {
        gen.state = "completed";
        vm.release(frame);
        answerCaller(vm, v, true);
        return;
    }
    vm.deliverAnswer(frame);
    vm.release(frame);
    completeStep(vm, gen, normal(v), true);
    drainQueue(vm, gen);
};
export const unwindGenerator = (vm, frame, error) => {
    const gen = frame.target;
    gen.frame = undefined;
    if (!gen.asynchronous) {
        gen.state = "completed";
        vm.release(frame);
        return false;
    }
    vm.deliverAnswer(frame);
    vm.release(frame);
    completeStep(vm, gen, abrupt(error), true);
    drainQueue(vm, gen);
    return true;
};
const settleAdapterStep = (vm, adapter, value, done, closeOnRejection, made) => {
    const reaction = {
        kind: "asyncFromSync",
        made,
        done,
        close: closeOnRejection ? adapter.sync : undefined,
        site: adapter.site,
    };
    let wrapper;
    try {
        wrapper = vm.scheduler.promiseResolve(value);
    }
    catch (error) {
        if (!done && closeOnRejection && adapter.sync !== undefined && !(error instanceof Interruption)) {
            vm.scheduler.enqueue({ kind: "reaction", reaction, settled: abrupt(error) });
        }
        else {
            made.reject(error);
        }
        return;
    }
    vm.scheduler.then(wrapper, reaction);
};
export const handleAdapterPush = (vm, callerFrame, slots) => {
    const adapter = slots[0];
    const kind = slots[1];
    const args = slots[2];
    const site = adapter.site;
    const made = capability(vm.ctx, site);
    const sync = adapter.sync;
    if (sync instanceof Position) {
        if (kind === "next") {
            const step = sync.step();
            settleAdapterStep(vm, adapter, step.value, step.done, true, made);
        }
        else if (kind === "return")
            made.resolve(result(vm, args[0], true));
        else
            made.reject(typeError(NO_THROW_METHOD, site));
        callerFrame.regs[callerFrame.sp++] = made.promise;
        return 0;
    }
    vm.pushInternal(internalCode("$vmAsyncFromSync"), [adapter, kind, args.length > 0, args[0]], site, Mode.REJECT_ONLY, made, made.promise);
    return 1;
};
export const registerGeneratorIntrinsics = (map, vm) => {
    const ctx = vm.ctx;
    const builtins = ctx.builtins;
    const add = (name, fn) => {
        map.set(name, new VmIntrinsic(name, fn));
    };
    // The `$vmAsyncFromSync` frame running now settles this.
    const made = () => vm.frames[vm.frames.length - 1].target;
    add("$AfsRequireObj", ([syncVal]) => requireIteratorObject(syncVal, "Iterator method result", vm.currentSite()));
    add("$WrapAsyncFromSync", ([obj, nextVal]) => {
        const site = vm.currentSite();
        const next = requireIteratorMethod(nextVal, "Iterator next", site);
        return new AsyncFromSyncIterator(builtins.AsyncFromSyncIterator, { iterator: obj, next, asynchronous: false }, site);
    });
    add("$AfsGetIter", ([adapter]) => adapter.sync.iterator);
    add("$AfsGetNext", ([adapter]) => adapter.sync.next);
    // An iterator method the prelude read: undefined when absent, else it must be a function.
    add("$AfsMethod", ([adapter, method, kind]) => {
        const site = adapter.site;
        if (method === undefined || method === null)
            return undefined;
        return requireIteratorMethod(method, `Iterator ${kind}`, site);
    });
    add("$AfsCheckObj", ([adapter, res, kind]) => requireIteratorObject(res, `Iterator ${kind}() result`, adapter.site));
    add("$AfsResolveDone", ([value]) => {
        made().resolve(result(vm, value, true));
        return undefined;
    });
    add("$AfsRejectNoThrow", ([adapter]) => {
        made().reject(typeError(NO_THROW_METHOD, adapter.site));
        return undefined;
    });
    add("$AfsSettle", ([adapter, value, done, close]) => {
        settleAdapterStep(vm, adapter, value, Boolean(done), Boolean(close), made());
        return undefined;
    });
};
