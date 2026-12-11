import { Throw, typeError } from "./model.js";
import { Callable, changed, define, hidden, Arr, Obj, PromiseObj, record, Resolver } from "./objects.js";
import { constructor, methods, native, receiver, requiresNew } from "./native.js";
import { createAggregateErrorValue, materialize } from "./errors.js";
import { describeValue, typeofValue } from "./references.js";
import { isSupportedCallback } from "./callback.js";
import { Interruption, Push } from "./signals.js";
import { finishAwaitReturn } from "../generators.js";
// A `resolve`/`reject` handed to an executor or thenable: calling it settles the capability.
const resolvingFunctions = (ctx, resolving) => ({
    resolve: new Resolver(ctx.builtins.Function, "resolve", resolving, "resolve"),
    reject: new Resolver(ctx.builtins.Function, "reject", resolving, "reject"),
});
/**
 * NewPromiseCapability(%Promise%): a pending promise with what settles it once. A built-in's own failure that rejects
 * it is located at `site`, the call that created it.
 */
export const capability = (ctx, site) => ctx.vm.scheduler.resolving(ctx.vm.scheduler.newPromise(), site);
/** Settles `resolving` with a completion: a fulfillment value is resolved, so a thenable is adopted. */
const settleWith = (resolving, completion) => completion.ok ? resolving.resolve(completion.value) : resolving.reject(completion.error);
/**
 * Runs a settled promise's reaction as a job: it finishes at once, or returns the call into program code the VM makes
 * for it.
 */
export const react = (ctx, reaction, settled) => {
    switch (reaction.kind) {
        case "settle":
            return settleWith(reaction.target, settled);
        case "handler":
            return handle(ctx, reaction, settled);
        case "combinator":
            return combine(ctx, reaction, settled);
        case "finally":
            return cleanUp(ctx, reaction, settled);
        case "finallyCleaned":
            return settled.ok ? reaction.target.resolve(undefined) : reaction.target.reject(settled.error);
        case "finallyOutcome":
            return settleWith(reaction.target, settled.ok ? reaction.outcome : settled);
        case "awaitReturn":
            return finishAwaitReturn(ctx.vm, reaction.generator, settled);
    }
};
/**
 * NewPromiseResolveThenableJob: the work that calls the thenable's `then`. Adopting a native promise through the
 * intrinsic `then` takes the same jobs as calling it, and keeps the rejection as thrown so its diagnostic survives.
 */
export const adoptThenable = (ctx, promise, thenable, then) => {
    const vm = ctx.vm;
    const resolving = vm.scheduler.resolving(promise);
    if (then === vm.scheduler.intrinsicThen && thenable instanceof PromiseObj) {
        vm.scheduler.then(thenable, { kind: "settle", target: resolving });
        return;
    }
    const proto = ctx.builtins.Function;
    const resolve = new Resolver(proto, "", resolving, "resolve");
    const reject = new Resolver(proto, "", resolving, "reject");
    return { kind: "thenable", resolving, then, thenable, functions: [resolve, reject] };
};
// A `then`/`catch` reaction calls program code: the handler runs as a job, and its result or failure settles the
// derived promise. A missing handler passes the outcome through.
const handle = (ctx, reaction, settled) => {
    const handler = settled.ok ? reaction.onFulfilled : reaction.onRejected;
    const derived = reaction.derived;
    if (handler === undefined || (!settled.ok && settled.error instanceof Interruption)) {
        return settleWith(derived, settled);
    }
    const argument = settled.ok ? settled.value : materialize(ctx, settled.error);
    return { kind: "handler", derived, handler, argument };
};
const promiseStatics = ["all", "allSettled", "race", "any", "resolve", "reject", "withResolvers", "try"];
const invokePromiseMethod = (ctx, name, args, site) => {
    if (name === "resolve")
        return ctx.vm.scheduler.promiseResolve(args[0]);
    if (name === "reject") {
        const made = capability(ctx, site);
        made.reject(new Throw(args[0]));
        return made.promise;
    }
    if (name === "withResolvers") {
        const made = capability(ctx, site);
        const functions = resolvingFunctions(ctx, made);
        return record(ctx.builtins.Object, { promise: made.promise, resolve: functions.resolve, reject: functions.reject });
    }
    if (name === "try") {
        const made = capability(ctx, site);
        if (typeofValue(args[0]) !== "function") {
            made.reject(typeError(`Promise.try expects a function, received ${describeValue(args[0])}.`, site));
            return made.promise;
        }
        return new Push("Promise.try", [made, args[0], args.slice(1)]);
    }
    return new Push("Promise combinator", [capability(ctx, site), name, args[0]]);
};
// Promise.all, allSettled, race, and any: the prelude iterates the input (`$vmCombine`), resolving each element to a
// promise observed through a reaction, so the result settles in the job where the deciding element's reaction runs,
// or at once for an empty input. A failure while iterating rejects the result.
// One member settled. Once the result settles early, the remaining members' reactions can do nothing: they are
// detached so a member that stays pending for the rest of the program does not keep them.
const combine = (ctx, reaction, settled) => {
    if (reaction.called)
        return;
    reaction.called = true;
    const combination = reaction.combination;
    const made = combination.made;
    const name = combination.name;
    if (name === "race" || (!settled.ok && settled.error instanceof Interruption)) {
        settleWith(made, settled);
        return detachAll(ctx, combination);
    }
    if (name === "all") {
        if (!settled.ok) {
            made.reject(settled.error);
            return detachAll(ctx, combination);
        }
        combination.values[reaction.index] = settled.value;
        return finishCombination(ctx, combination);
    }
    if (name === "any") {
        if (settled.ok) {
            made.resolve(settled.value);
            return detachAll(ctx, combination);
        }
        combination.reasons[reaction.index] = materialize(ctx, settled.error);
        return finishCombination(ctx, combination);
    }
    combination.values[reaction.index] = settled.ok
        ? record(ctx.builtins.Object, { status: "fulfilled", value: settled.value })
        : record(ctx.builtins.Object, { status: "rejected", reason: materialize(ctx, settled.error) });
    finishCombination(ctx, combination);
};
const detachAll = (ctx, combination) => {
    for (const [item, reaction] of combination.attached)
        ctx.vm.scheduler.detach(item, reaction);
};
export const finishCombination = (ctx, combination) => {
    if (--combination.remaining > 0)
        return;
    if (combination.name === "any") {
        combination.made.reject(new Throw(createAggregateErrorValue(ctx, combination.reasons, "All promises were rejected")));
        return;
    }
    combination.made.resolve(new Arr(ctx.builtins.Array, combination.values));
};
const instanceMethod = (ctx, name, thisValue, args, site) => {
    const method = `Promise.prototype.${name}`;
    const promise = receiver(PromiseObj, thisValue, method);
    if (name === "finally")
        return chainFinally(ctx, promise, reactionHandler(args[0], method), site);
    const onFulfilled = name === "then" ? reactionHandler(args[0], method) : undefined;
    const onRejected = reactionHandler(name === "then" ? args[1] : args[0], method);
    const made = capability(ctx, site);
    ctx.vm.scheduler.then(promise, { kind: "handler", onFulfilled, onRejected, derived: made });
    return made.promise;
};
// Promise.prototype.finally: the cleanup runs as a reaction, then the original outcome passes through once the
// cleanup's own result settles; a failing cleanup wins.
const chainFinally = (ctx, source, cleanup, site) => {
    const made = capability(ctx, site);
    ctx.vm.scheduler.then(source, cleanup === undefined ? { kind: "settle", target: made } : { kind: "finally", cleanup, target: made, site });
    return made.promise;
};
const cleanUp = (_ctx, reaction, settled) => {
    const made = reaction.target;
    if (!settled.ok && settled.error instanceof Interruption)
        return made.reject(settled.error);
    return { kind: "finally", made, cleanup: reaction.cleanup, site: reaction.site, outcome: settled };
};
const reactionHandler = (value, method) => {
    if (isSupportedCallback(value))
        return value;
    if (typeofValue(value) === "function") {
        throw typeError(`${method} cannot use this callable as a handler; wrap it in an arrow function, e.g. (value) => fn(value).`);
    }
    return undefined;
};
const constructPromise = (ctx, executor, site) => {
    if (!isSupportedCallback(executor)) {
        if (typeofValue(executor) === "function") {
            throw typeError("new Promise(...) cannot use this callable as an executor; wrap it in an arrow function, e.g. (resolve, reject) => fn(resolve, reject).");
        }
        throw typeError("new Promise(...) expects an executor function (e.g. new Promise((resolve, reject) => { ... })).");
    }
    const made = capability(ctx, site);
    const functions = resolvingFunctions(ctx, made);
    return new Push("Promise executor", [made, executor, [functions.resolve, functions.reject]]);
};
/**
 * Lets a synchronous object result also be awaited or chained like a Promise. It inherits non-enumerable
 * then/catch/finally that settle with a plain copy, so data views never show them and awaiting does not recurse.
 */
export const promiseLike = (ctx, value) => {
    if (!(value instanceof Obj) || value.proto !== ctx.builtins.Object)
        return value;
    changed(value);
    value.proto = ctx.builtins.PromiseLike;
    return value;
};
const promiseLikeMethods = (ctx) => {
    const settled = (thisValue, name) => {
        const source = receiver(Obj, thisValue, name);
        const copy = new Obj(ctx.builtins.Object);
        for (const [key, slot] of source.props)
            copy.props.set(key, { ...slot });
        copy.hasProgramAccessors = source.hasProgramAccessors;
        return ctx.vm.scheduler.promiseResolve(copy);
    };
    methods(ctx.builtins, ctx.builtins.PromiseLike, ["then", "catch", "finally"].map((name) => [
        name,
        name === "then" ? 2 : 1,
        (thisValue, args, site) => instanceMethod(ctx, name, settled(thisValue, name), args, site),
    ]));
};
export const promiseGlobal = (ctx) => {
    const builtins = ctx.builtins;
    const proto = builtins.Promise;
    const promise = constructor(builtins, proto, {
        name: "Promise",
        length: 1,
        call: requiresNew("Promise"),
        construct: (args, _, site) => constructPromise(ctx, args[0], site),
    });
    // Combinators are not callbacks: `[p].map(Promise.resolve)` must ask for an arrow function.
    for (const name of promiseStatics) {
        define(promise, name, native(builtins, {
            name,
            length: 1,
            call: (_, args, site) => invokePromiseMethod(ctx, name, args, site),
            callback: false,
        }), hidden);
    }
    methods(builtins, proto, [
        ["then", 2, (thisValue, args, site) => instanceMethod(ctx, "then", thisValue, args, site)],
        ["catch", 1, (thisValue, args, site) => instanceMethod(ctx, "catch", thisValue, args, site)],
        ["finally", 1, (thisValue, args, site) => instanceMethod(ctx, "finally", thisValue, args, site)],
    ]);
    promiseLikeMethods(ctx);
    return promise;
};
