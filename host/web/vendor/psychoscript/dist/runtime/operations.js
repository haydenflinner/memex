import { invalidData, rangeError, typeError } from "./model.js";
import { UnaryOp } from "../opcodes.js";
import { checkBigIntSize, checkStringLength, MAX_BIGINT_BITS } from "./limits.js";
import { locate } from "./errors.js";
import { primitivePrototype } from "./intrinsics.js";
import { access, Arr, Builtin, Callable, GetterCall, isProgramAccessor, lookup, Fn, get, has, hasOwn, hasPrototype, HostNamespace, IteratorObj, keys, Obj, parseArrayIndex, Bytes, Position, PromiseObj, set, coerceToNumber, coerceToString, } from "./objects.js";
import { circularValue, describeValue, hasCircularReference, isOpaque, typeofValue } from "./references.js";
import { enumerableSource } from "../stdlib/object.js";
import { bigintSyntax } from "../stdlib/number.js";
// The synchronous semantics the VM's ops share: operators, property references, and the checks around them. Nothing
// here runs program code.
/** Orders two strings by UTF-16 code units, as `Array.prototype.sort` does by default. */
export const compareText = (left, right) => (left < right ? -1 : left > right ? 1 : 0);
/** The binary operators that convert object operands through ToPrimitive before acting on primitives. */
const primitiveOperators = new Set([
    "+",
    "-",
    "*",
    "/",
    "%",
    "**",
    "<",
    "<=",
    ">",
    ">=",
    "&",
    "|",
    "^",
    "<<",
    ">>",
    ">>>",
]);
/** ToPropertyKey on a primitive (or an opaque value, which keeps its built-in string form). */
export const propertyKey = (value) => typeof value === "string" || typeof value === "number" || typeof value === "symbol" ? value : coerceToString(value);
// Native engines name the callee (`search(...).catch is not a function`), including call chains. Returns
// undefined when a link cannot be named, so a chain is either named completely or not at all.
const calleeDescription = (node) => {
    if (node?.type === "Identifier")
        return node.name;
    if (node?.type === "CallExpression") {
        const target = calleeDescription(node.callee);
        return target === undefined ? undefined : `${target}(...)`;
    }
    if (node?.type !== "MemberExpression")
        return undefined;
    const property = node.property;
    const key = !node.computed && property.type === "Identifier"
        ? property.name
        : property.type === "Literal" && typeof property.value === "string"
            ? property.value
            : undefined;
    if (key === undefined)
        return undefined;
    const object = calleeDescription(node.object);
    return object === undefined ? undefined : `${object}.${key}`;
};
/** The TypeError for calling a value that is not a function. */
export const notAFunction = (callee, node) => typeError(`${calleeDescription(callee) ?? "The called value"} is not a function.`, callee ?? node);
/** The TypeError for `new` on a callee that cannot be constructed. */
export const notConstructible = (callee, node) => {
    // `new` itself is supported, so a non-constructible callee is a TypeError like JS rather than
    // unsupported syntax. Built-ins like Number are real constructors in JS, so do not claim
    // otherwise; say `new` is unsupported for them and point at the plain call.
    const name = calleeDescription(node.callee) ?? "The called value";
    const message = callee instanceof Fn
        ? `${name} is not a constructor: only classes can be constructed with new. Use a class, or call it as a function that returns an object.`
        : callee instanceof Builtin
            ? `new ${name}(...) is not supported; call ${name}(...) without new instead.`
            : `${name} is not a constructor.`;
    return typeError(message, node);
};
// OrdinaryHasInstance: walk the left operand's chain looking for the constructor's `prototype`, unless that is a
// program getter, which the VM runs first (`$vmInstanceof`).
export const instanceofValue = (lhs, rhs, node) => {
    if (!(rhs instanceof Callable)) {
        throw typeError("The right-hand side of 'instanceof' is not callable.", node);
    }
    const prototype = accessProperty(rhs, "prototype", node);
    if (prototype instanceof GetterCall)
        return prototype;
    return hasInstance(lhs, prototype, node);
};
/** The rest of OrdinaryHasInstance, once `prototype` is read. */
export const hasInstance = (lhs, prototype, node) => {
    if (!(prototype instanceof Obj)) {
        throw typeError("The right-hand side of 'instanceof' has no 'prototype' object.", node);
    }
    return hasPrototype(lhs, prototype);
};
export const applyBinaryOperator = (operator, lhs, rhs, node) => {
    if (operator === "===")
        return lhs === rhs;
    if (operator === "!==")
        return lhs !== rhs;
    if (typeof lhs === "bigint" && typeof rhs === "string" && rhs.length > 1024 && comparisons.has(operator))
        return applyBinaryOperator(operator, lhs, longTextAsNumeric(rhs), node);
    if (typeof lhs === "string" && typeof rhs === "bigint" && lhs.length > 1024 && comparisons.has(operator))
        return applyBinaryOperator(operator, longTextAsNumeric(lhs), rhs, node);
    if (operator === "==")
        return looselyEqual(lhs, rhs, node);
    if (operator === "!=")
        return !looselyEqual(lhs, rhs, node);
    if (operator === "in" && rhs instanceof Obj && !isOpaque(lhs))
        return has(rhs, propertyKey(lhs));
    if (isOpaque(lhs) || isOpaque(rhs)) {
        throw invalidData("Binary operators require data values.", node);
    }
    // Object operands were already converted through ToPrimitive; only primitives reach the arithmetic below.
    if ((typeof lhs === "bigint" || typeof rhs === "bigint") &&
        numericOperators.has(operator) &&
        !(operator === "+" && (typeof lhs === "string" || typeof rhs === "string")))
        return applyBigIntOperator(operator, lhs, rhs, node);
    switch (operator) {
        case "+": {
            const sum = lhs + rhs;
            if (typeof sum === "string")
                checkStringLength(sum.length);
            return sum;
        }
        case "-":
            return lhs - rhs;
        case "*":
            return lhs * rhs;
        case "/":
            return lhs / rhs;
        case "%":
            return lhs % rhs;
        case "**":
            return lhs ** rhs;
        case "<":
            return lhs < rhs;
        case "<=":
            return lhs <= rhs;
        case ">":
            return lhs > rhs;
        case ">=":
            return lhs >= rhs;
        case "&":
            return lhs & rhs;
        case "|":
            return lhs | rhs;
        case "^":
            return lhs ^ rhs;
        case "<<":
            return lhs << rhs;
        case ">>":
            return lhs >> rhs;
        case ">>>":
            return lhs >>> rhs;
        case "in":
            throw typeError("The 'in' operator requires a data object on the right-hand side.", node);
        default:
            throw typeError(`Unsupported binary operator '${operator}'.`, node);
    }
};
const comparisons = new Set(["==", "!=", "<", "<=", ">", ">="]);
// Comparing a BigInt with a string parses the string, which takes seconds for millions of digits. A long string is
// read here instead, giving the same answers: NaN when it is not an integer (every comparison is false), an infinity
// of its sign when it has more digits than any BigInt under the size limit, and otherwise the BigInt it spells.
const longTextAsNumeric = (text) => {
    const trimmed = text.trim();
    if (!bigintSyntax.test(trimmed))
        return Number.NaN;
    const radix = /^0[xob]/i.test(trimmed) ? trimmed.slice(0, 2) : "";
    const negative = radix === "" && trimmed.startsWith("-");
    const digits = trimmed.slice(radix === "" ? (/^[+-]/.test(trimmed) ? 1 : 0) : 2).replace(/^0+/, "");
    const bitsPerDigit = radix === "" ? Math.log2(10) : { x: 4, o: 3, b: 1 }[radix[1].toLowerCase()];
    if ((digits.length - 1) * bitsPerDigit >= MAX_BIGINT_BITS)
        return negative ? -Infinity : Infinity;
    return BigInt(`${negative ? "-" : ""}${radix}${digits || "0"}`);
};
const numericOperators = new Set(["+", "-", "*", "/", "%", "**", "&", "|", "^", "<<", ">>", ">>>"]);
// BigInt arithmetic. Both operands must be BigInts, and results stay under MAX_BIGINT_BITS so no single operator can
// run for long; `**` and `<<` are checked before they compute, the rest after.
const applyBigIntOperator = (operator, lhs, rhs, node) => {
    if (typeof lhs !== "bigint" || typeof rhs !== "bigint") {
        throw typeError("Cannot mix BigInt and other types, use explicit conversions.", node);
    }
    switch (operator) {
        case "+":
            return checkBigIntSize(lhs + rhs);
        case "-":
            return checkBigIntSize(lhs - rhs);
        case "*":
            return checkBigIntSize(lhs * rhs);
        case "/":
            if (rhs === 0n)
                throw rangeError("Division by zero", node);
            return lhs / rhs;
        case "%":
            if (rhs === 0n)
                throw rangeError("Division by zero", node);
            return lhs % rhs;
        case "**":
            if (rhs < 0n)
                throw rangeError("Exponent must be non-negative", node);
            if (lhs === 0n || lhs === 1n || lhs === -1n || rhs <= 1n)
                return lhs ** rhs;
            // The result has more than (bits - 1) * rhs bits.
            if (rhs >= BigInt(MAX_BIGINT_BITS) || (bitLength(lhs) - 1) * Number(rhs) >= MAX_BIGINT_BITS) {
                throw rangeError("Maximum BigInt size exceeded", node);
            }
            return checkBigIntSize(lhs ** rhs);
        case "&":
            return lhs & rhs;
        case "|":
            return lhs | rhs;
        case "^":
            return lhs ^ rhs;
        case "<<":
            return shiftLeft(lhs, rhs);
        case ">>":
            return shiftLeft(lhs, -rhs);
        default:
            throw typeError("BigInts have no unsigned right shift, use >> instead.", node);
    }
};
const shiftLeft = (value, shift) => {
    if (value === 0n || shift <= 0n)
        return value >> -shift;
    if (shift >= BigInt(MAX_BIGINT_BITS))
        throw rangeError("Maximum BigInt size exceeded");
    return checkBigIntSize(value << shift);
};
/** The number of bits in a BigInt's magnitude. */
const bitLength = (value) => {
    const hex = (value < 0n ? -value : value).toString(16);
    return (hex.length - 1) * 4 + 32 - Math.clz32(parseInt(hex[0], 16));
};
/** ToNumeric on a primitive: BigInts stay BigInts, everything else becomes a number. */
export const toNumeric = (value) => (typeof value === "bigint" ? value : coerceToNumber(value));
/** `-`, `+` and `~` on a primitive. Unary plus is ToNumber, which a BigInt refuses. */
export const applyUnaryOperator = (sub, value) => {
    const n = sub === UnaryOp.PLUS ? coerceToNumber(value) : toNumeric(value);
    // `~` and `-` of a BigInt at the limit can land one past it.
    if (typeof n === "bigint")
        return checkBigIntSize(sub === UnaryOp.NEG ? -n : ~n);
    return sub === UnaryOp.NEG ? -n : sub === UnaryOp.PLUS ? n : ~n;
};
/** `++` (flag 0) or `--` on a value already converted by ToNumeric. */
export const increment = (flag, value) => {
    if (typeof value === "bigint")
        return checkBigIntSize(flag === 0 ? value + 1n : value - 1n);
    return flag === 0 ? value + 1 : value - 1;
};
// IsLooselyEqual: objects (including functions and namespace paths) compare by identity, and a nullish
// primitive never equals an object.
const looselyEqual = (lhs, rhs, node) => {
    const lhsObject = lhs !== null && typeof lhs === "object";
    const rhsObject = rhs !== null && typeof rhs === "object";
    if (lhsObject === rhsObject)
        return lhsObject ? lhs === rhs : lhs == rhs;
    const primitive = lhsObject ? rhs : lhs;
    if (primitive === null || primitive === undefined)
        return false;
    // Data objects were converted through ToPrimitive, so only an opaque reference facing a primitive gets here.
    throw invalidData("Binary operators require data values.", node);
};
/**
 * How an operator with an object operand converts: `in` with a data object on the left asks ToPropertyKey of it,
 * a converting operator asks ToPrimitive of both operands with `hint`, and anything else needs no conversion.
 */
export const operatorConversion = (operator, lhs, rhs) => {
    // `in` checks the right operand before ToPropertyKey on the left, so a bad right side wins over a bad key.
    if (operator === "in" && lhs instanceof Obj && !isOpaque(lhs) && rhs instanceof Obj)
        return { kind: "key" };
    // IsLooselyEqual converts only an object facing a non-nullish primitive; two objects (including namespace
    // references, which are not Obj) compare by identity.
    const equality = operator === "==" || operator === "!=";
    const other = lhs instanceof Obj ? rhs : lhs;
    const converts = primitiveOperators.has(operator) || (equality && other !== null && other !== undefined && typeof other !== "object");
    if (!converts)
        return undefined;
    return { kind: "primitive", hint: operator === "+" || equality ? "default" : "number" };
};
// A thenable the program's implicit async body adopts before copy-out. A program `then` getter counts: the adoption
// reads it, in program code.
export const isThenable = (value) => {
    if (value instanceof PromiseObj)
        return true;
    if (!(value instanceof Obj))
        return false;
    const slot = lookup(value, "then");
    if (slot === undefined)
        return false;
    if (isProgramAccessor(slot))
        return true;
    return typeofValue(get(value, "then")) === "function";
};
/** A built-in iterator over `value` that needs no program code to start: an iterator object, a string, a collection. */
export const builtinCursor = (builtins, value) => {
    if (value instanceof IteratorObj) {
        // A built-in iterator over an array is stepped by its `next` once a program has replaced it.
        const cursor = value.cursor;
        if (builtins.Array.guard.protector.intact || !(cursor instanceof Position))
            return cursor;
        const source = cursor.source;
        return source instanceof Arr || source instanceof Bytes || Array.isArray(source) ? undefined : cursor;
    }
    if (typeof value === "string")
        return new Position(value, "values", builtins.Array);
    return value instanceof Obj ? value.iterator(builtins) : undefined;
};
export const requireIteratorObject = (value, context, node) => {
    if (value instanceof Obj)
        return value;
    throw typeError(`${context} must be an object.`, node);
};
export const requireIteratorMethod = (value, context, node) => {
    if (typeofValue(value) === "function")
        return value;
    throw typeError(`${context} must be a function.`, node);
};
// for...in over null/undefined iterates nothing, like JS. After the own keys come each prototype's enumerable
// string keys, skipping any key a nearer level has, even as a non-enumerable property.
export const forInKeys = (ctx, value, node) => {
    if (value instanceof HostNamespace)
        return [...ctx.namespaceKeys(value)];
    if (value === null || value === undefined)
        return [];
    const source = enumerableSource(ctx, "for...in", value, node);
    const chain = [source];
    // A string's characters stand in an array, but its prototype is String.prototype.
    let proto = primitivePrototype(ctx.builtins, value) ?? source.proto;
    while (proto !== null) {
        chain.push(proto);
        proto = proto.proto;
    }
    return chain.flatMap((target, depth) => {
        const nearer = chain.slice(0, depth);
        return keys(target).filter((key) => !nearer.some((level) => hasOwn(level, key)));
    });
};
// GetValue applies ToObject to the base before ToPropertyKey, so a nullish base throws before the key's own
// toString runs.
export const requireMemberBase = (node, objectValue, keyValue) => {
    if (objectValue === null || objectValue === undefined) {
        throw typeError(`Cannot read properties of ${objectValue} (reading '${coerceToString(keyValue)}').`, node.object);
    }
};
export const resolveProperty = (builtins, objectValue, key, objectNode, propertyNode) => {
    if (objectValue instanceof HostNamespace) {
        if (typeof key !== "string") {
            throw typeError(`${objectValue.root} paths must use string property names.`, propertyNode);
        }
        return new HostNamespace(objectValue.root, [...objectValue.path, key]);
    }
    if (objectValue instanceof Obj)
        return { target: objectValue, key, receiver: objectValue };
    // Strings own length and indexes; every other primitive property reads through the wrapper prototype.
    if (typeof objectValue === "string") {
        if (key === "length")
            return { value: objectValue.length };
        const index = typeof key === "symbol" ? undefined : parseArrayIndex(key);
        if (index !== undefined && index < objectValue.length)
            return { value: objectValue[index] };
    }
    const proto = primitivePrototype(builtins, objectValue);
    if (proto !== undefined)
        return { target: proto, key, receiver: objectValue };
    if (objectValue === null || objectValue === undefined) {
        throw typeError(`Cannot read properties of ${objectValue} (reading '${String(key)}').`, objectNode);
    }
    throw typeError("Cannot access a property on a non-object value.", objectNode);
};
/** Rejects reading a property a promise doesn't have, so a missing await cannot hide. */
export const requirePromiseProperty = (reference, node) => {
    if (reference.target instanceof PromiseObj && !has(reference.target, reference.key)) {
        throw invalidData("This value is an un-awaited Promise; await it first - e.g. `const result = await load(...)`.", node.object ?? node);
    }
};
/** [[Get]] for the VM's ops, located at `node`: the value, or a program getter for the op to enter. */
export const accessProperty = (target, key, node, receiver = target) => {
    try {
        return access(target, key, receiver);
    }
    catch (error) {
        throw locate(error, node);
    }
};
// Accessors throw without a location; the member or pattern that read them supplies it.
export const readProperty = (target, key, node, receiver = target) => {
    try {
        return get(target, key, receiver);
    }
    catch (error) {
        throw locate(error, node);
    }
};
/** The reference an assignment or update writes through: only a data field of an object. */
export const writableReference = (reference, node) => {
    if (typeof reference === "symbol" || reference instanceof HostNamespace || "value" in reference) {
        throw typeError("Only data fields may be assigned.", node);
    }
    if (reference.receiver !== reference.target) {
        throw typeError(`Cannot create property '${String(reference.key)}' on ${typeof reference.receiver} '${String(reference.receiver)}'.`, node);
    }
    return reference;
};
/** Assigns `target[key] = next`: the program setter to call with `target` and `[next]`, if the write reaches one. */
export const assignToReference = (target, key, next, node) => {
    let written;
    try {
        // An accessor decides what a write stores (or refuses it), so only a data write can make a cycle. The cycle check
        // goes first: the lookup is only needed in the rare case it fails.
        if (next instanceof Obj && hasCircularReference(target, next) && !isAccessor(lookup(target, key))) {
            throw circularValue(target instanceof Arr ? "Array assignment result" : "Object assignment result");
        }
        written = set(target, key, next);
    }
    catch (error) {
        throw locate(error, node);
    }
    if (written === true)
        return undefined;
    if (written === false)
        throw failedAssignment(target, key, node);
    return written;
};
const isAccessor = (slot) => slot !== undefined && !("value" in slot);
/** Why `[[Set]]` refused: an accessor with only a getter, or a read-only property. */
export const failedAssignment = (receiver, key, node) => {
    const slot = receiver instanceof Obj ? lookup(receiver, key) : undefined;
    if (slot !== undefined && !("value" in slot)) {
        return typeError(`Cannot set property '${String(key)}' of ${describeValue(receiver)} which has only a getter.`, node);
    }
    return typeError(`Cannot assign to read only property '${String(key)}'.`, node);
};
