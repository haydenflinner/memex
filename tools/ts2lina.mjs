#!/usr/bin/env node
/**
 * ts2mimas.mjs — TypeChecker-powered TypeScript 6.0 -> Nina (.lina) lifter.
 *
 * Loads host/web/tsconfig.json via TypeScript's real compiler API so every
 * imported symbol, expression, `.length`, `[i]`, template hole, and closure
 * gets its exact static type.
 *
 * Usage:
 *   node tools/ts2lina.mjs <file.ts>...             # dry-run lift
 *   node tools/ts2lina.mjs --verify <file.ts>...    # lift + tsgen check (cleanup on fail)
 *   node tools/ts2lina.mjs --migrate <file.ts>...   # lift + tsgen + tsc verify + wire re-export
 */
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL } from 'node:url';
import { createRequire } from 'node:module';
import { spawnSync } from 'node:child_process';

const ROOT = path.resolve(path.dirname(new URL(import.meta.url).pathname), '..');

// The ambient JS globals tsgen preloads into every module: a lifted module
// needs no stub of its own for a name declared there in the same form.
const SHARED_GLOBALS = (() => {
    try {
        const text = fs.readFileSync(path.join(ROOT, 'host/web/memex/js-globals.lina'), 'utf8');
        return new Set([...text.matchAll(/#\[ts\(global\)\]\n((?:struct|const) [^\n]+)/g)].map((m) => m[1]));
    } catch {
        return new Set();
    }
})();
const WEB = path.join(ROOT, 'host/web');
const SRC = path.join(WEB, 'src');
const require = createRequire(path.join(WEB, 'package.json'));
const ts = require('typescript');

const NIMAS_KEYWORDS = new Set([
    'fn', 'let', 'const', 'struct', 'enum', 'impl', 'pact', 'type', 'use', 'pub',
    'mod', 'module', 'if', 'else', 'match', 'for', 'in', 'while', 'loop', 'break',
    'continue', 'return', 'raise', 'absolve', 'where', 'true', 'false', 'null',
    'and', 'or', 'not', 'xor', 'nand', 'nor', 'self', 'check', 'is', 'as', 'ref',
    'inout', 'mut', 'unit', 'needs', 'examples', 'test', 'dict', 'int', 'float',
    'bool', 'str', 'from', 'by', 'html', 'datalog', 'to', 'step', 'with', 'do',
    'yield', 'import', 'export', 'default', 'class', 'extends', 'new', 'delete',
    'typeof', 'void', 'switch', 'case', 'try', 'catch', 'finally', 'throw',
    'debugger', 'instanceof', 'var', 'function', 'super', 'this', 'collect',
]);

const AMBIENT_GLOBALS = new Set([
    'console', 'location', 'navigator', 'crypto', 'performance', 'globalThis',
    'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'queueMicrotask',
    'fetch', 'atob', 'btoa', 'structuredClone', 'AbortSignal', 'AbortController',
    'URL', 'URLSearchParams', 'Response', 'Request', 'Headers', 'Blob', 'File',
    'FormData', 'Intl', 'process', 'Promise', 'Object', 'Array', 'Number', 'String',
    'Boolean', 'Math', 'Reflect', 'Symbol', 'Error', 'TypeError', 'RangeError',
    'Buffer', 'TextEncoder', 'TextDecoder', 'Date', 'JSON', 'RegExp', 'Map', 'Set',
    'WeakMap', 'WeakSet', 'WeakRef', 'DataView', 'ArrayBuffer', 'SharedArrayBuffer',
    'Uint8Array', 'Int8Array', 'Uint16Array', 'Int16Array', 'Uint32Array', 'Int32Array',
    'Float32Array', 'Float64Array', 'Uint8ClampedArray', 'BigInt', 'NaN', 'Infinity',
    'isNaN', 'isFinite', 'parseInt', 'parseFloat', 'encodeURI', 'decodeURI',
    'encodeURIComponent', 'decodeURIComponent', 'localStorage', 'sessionStorage',
    'indexedDB', 'caches', 'self', 'Worker', 'BroadcastChannel', 'MessageChannel',
    'EventTarget', 'CustomEvent', 'Event', 'ReadableStream', 'WritableStream',
    'TransformStream', 'CompressionStream', 'DecompressionStream', 'WebSocket',
    'EventSource', 'AudioContext', 'FileReader', 'DOMException', 'FinalizationRegistry',
    'Proxy', 'requestAnimationFrame', 'cancelAnimationFrame', 'matchMedia',
    'window', 'document', 'WebAssembly', 'customElements', 'confirm', 'alert', 'prompt',
    'history', 'screen', 'visualViewport', 'devicePixelRatio', 'innerWidth', 'innerHeight',
    'getComputedStyle', 'IntersectionObserver', 'ResizeObserver', 'MutationObserver',
    'PerformanceObserver', 'Audio', 'Image', 'Option', 'Path2D', 'OffscreenCanvas',
    'ImageData', 'DOMParser', 'XMLSerializer', 'Range', 'Selection', 'Node', 'Element',
    'HTMLElement', 'SVGElement', 'HTMLCanvasElement', 'CanvasRenderingContext2D',
    'HTMLInputElement', 'HTMLTextAreaElement', 'HTMLButtonElement', 'HTMLDivElement',
    'HTMLImageElement', 'HTMLVideoElement', 'HTMLAudioElement', 'MouseEvent',
    'PointerEvent', 'KeyboardEvent', 'WheelEvent', 'TouchEvent', 'FocusEvent',
    'ClipboardEvent', 'DragEvent', 'InputEvent', 'SubmitEvent', 'ErrorEvent',
    'MessageEvent', 'StorageEvent', 'HashChangeEvent', 'PopStateEvent',
    'PageTransitionEvent', 'AnimationEvent', 'TransitionEvent', 'CSS', 'FontFace',
    'SubtleCrypto', 'CryptoKey', 'MediaRecorder', 'MediaStream', 'SpeechSynthesisUtterance',
    'speechSynthesis', 'RTCPeerConnection', 'RTCSessionDescription', 'RTCIceCandidate',
    'FileList', 'DataTransfer', 'ClipboardItem', 'Notification', 'Permissions',
    'createImageBitmap', 'addEventListener', 'removeEventListener', 'postMessage',
    'unescape', 'escape', 'GPUTextureUsage', 'GPUBufferUsage', 'GPUShaderStage',
    'GPUMapMode', 'BigInt64Array', 'BigUint64Array', 'CSSStyleSheet', 'AudioBuffer',
    'OfflineAudioContext', 'GainNode', 'OscillatorNode', 'BiquadFilterNode',
    'WebGL2RenderingContext', 'WebGLRenderingContext', 'CanvasGradient', 'CanvasPattern',
    'DOMMatrix', 'DOMRect', 'DOMPoint', 'AudioWorkletNode', 'MediaDevices',
    'importScripts', 'close', 'reportError', 'isSecureContext', 'origin', 'dispatchEvent',
    'scrollTo', 'scrollBy', 'focus', 'blur', 'open', 'print', 'find', 'getSelection',
    'requestIdleCallback', 'cancelIdleCallback', 'FileSystemFileHandle', 'FileSystemDirectoryHandle',
    'CompressionStream', 'DecompressionStream', 'AudioWorklet', 'VideoFrame', 'EncodedVideoChunk',
    'MediaStreamTrack', 'WakeLock', 'Clipboard', 'Storage', 'History', 'Screen', 'Navigator',
    'Location', 'Window', 'Document', 'ShadowRoot', 'DocumentFragment', 'Text', 'Comment',
    'HTMLFormElement', 'HTMLSelectElement', 'HTMLOptionElement', 'HTMLAnchorElement',
    'HTMLIFrameElement', 'HTMLDialogElement', 'HTMLDetailsElement', 'HTMLTableElement',
    'SVGSVGElement', 'SVGPathElement', 'SVGElement', 'HTMLStyleElement', 'HTMLScriptElement',
    'HTMLLinkElement', 'HTMLMetaElement', 'HTMLSpanElement', 'HTMLParagraphElement',
    'IDBKeyRange', 'IDBDatabase', 'IDBTransaction', 'IDBRequest', 'IDBObjectStore',
    'IDBIndex', 'IDBCursor', 'IDBCursorWithValue',
]);

function safeIdent(name) {
    if (!name) return '_';
    if (NIMAS_KEYWORDS.has(name)) return `${name}_val`;
    if (name.length > 1 && name.endsWith('_')) return `${name}v`;
    return name;
}

function escapeMimasStr(s) {
    let out = '"';
    for (let i = 0; i < s.length; i++) {
        const ch = s[i];
        const code = s.charCodeAt(i);
        if (ch === '\\') out += '\\\\';
        else if (ch === '"') out += '\\"';
        else if (ch === '\n') out += '\\n';
        else if (ch === '\r') out += '\\r';
        else if (ch === '\t') out += '\\t';
        else if (code < 0x20) out += `\\u{${code.toString(16)}}`;
        else out += ch;
    }
    return out + '"';
}

function emitMimasStrExpr(s) {
    return escapeMimasStr(s);
}

function isExported(node) {
    return Boolean(node.modifiers?.some((m) => m.kind === ts.SyntaxKind.ExportKeyword));
}

function isAsync(node) {
    return Boolean(node.modifiers?.some((m) => m.kind === ts.SyntaxKind.AsyncKeyword));
}

function toPascal(s) {
    return s
        .replace(/[^a-zA-Z0-9]+/g, ' ')
        .trim()
        .split(/\s+/)
        .map((w) => (w ? w[0].toUpperCase() + w.slice(1) : ''))
        .join('') || 'Empty';
}

function detectCaseStyle(lits) {
    if (lits.some((s) => s.includes('-')) && lits.every((s) => /^[a-z0-9-]+$/.test(s))) return 'dash_case';
    if (lits.every((s) => /^[A-Z0-9_]+$/.test(s)) && lits.some((s) => /[A-Z]/.test(s))) return 'all_caps';
    if (lits.every((s) => /^[a-z0-9_]+$/.test(s))) return 'snake_case';
    if (lits.every((s) => /^[A-Z][a-zA-Z0-9]*$/.test(s))) return 'pascal_case';
    if (lits.every((s) => /^[a-z][a-zA-Z0-9]*$/.test(s))) return 'camel_case';
    return null;
}

function createProgram() {
    const cfgPath = path.join(WEB, 'tsconfig.json');
    const cfgText = fs.readFileSync(cfgPath, 'utf8');
    const parsed = ts.parseConfigFileTextToJson(cfgPath, cfgText);
    const cmd = ts.parseJsonConfigFileContent(parsed.config, ts.sys, WEB);
    return ts.createProgram({ rootNames: cmd.fileNames, options: { ...cmd.options, noEmit: true } });
}

function tsTypeIsString(checker, t) {
    if (!t) return false;
    if (t.flags & (ts.TypeFlags.String | ts.TypeFlags.StringLiteral | ts.TypeFlags.TemplateLiteral)) return true;
    if (t.isUnion()) return t.types.every((sub) => tsTypeIsString(checker, sub));
    return false;
}

function tsTypeIsNumber(checker, t) {
    if (!t) return false;
    if (t.flags & (ts.TypeFlags.Number | ts.TypeFlags.NumberLiteral)) return true;
    if (t.isUnion()) return t.types.every((sub) => tsTypeIsNumber(checker, sub));
    return false;
}

function tsTypeIsArray(checker, t) {
    if (!t) return false;
    return checker.isArrayType(t) || checker.isTupleType(t);
}

function toCamel(s) {
    return s.replace(/_+([a-zA-Z0-9])/g, (_, c) => c.toUpperCase());
}

function tsTypeToNina(checker, t, depth = 0, ctx = null) {
    if (!t || depth > 4) return 'JsAny';
    const aliasName = t.aliasSymbol?.getName();
    if (aliasName && ctx && (ctx.declaredNames.has(aliasName) || ctx.localTypes.has(aliasName))) {
        const aArgs = t.aliasTypeArguments || [];
        if (aArgs.length === 0) return aliasName;
    }
    if (t.flags & ts.TypeFlags.Void) return '()';
    if (t.flags & (ts.TypeFlags.String | ts.TypeFlags.StringLiteral | ts.TypeFlags.TemplateLiteral)) return 'str';
    if (t.flags & (ts.TypeFlags.Number | ts.TypeFlags.NumberLiteral)) return 'float';
    if (t.flags & (ts.TypeFlags.Boolean | ts.TypeFlags.BooleanLiteral)) return 'bool';
    if (t.flags & ts.TypeFlags.Null) return 'null';
    if (t.flags & ts.TypeFlags.Undefined) return 'Undef';
    if (t.flags & ts.TypeFlags.Any) return 'JsAny';
    if (t.flags & ts.TypeFlags.Unknown) return 'Json';
    if (checker.isArrayType(t)) {
        const el = checker.getTypeArguments(t)?.[0];
        return `[${tsTypeToNina(checker, el, depth + 1, ctx)}]`;
    }
    const symName = t.symbol?.getName();
    if (symName === 'Uint8Array') return 'Bytes';
    if (symName === 'Float32Array') return 'F32Array';
    if (symName === 'Float64Array') return 'F64Array';
    if (symName === 'Int32Array') return 'I32Array';
    if (symName === 'Uint32Array') return 'U32Array';
    if (symName === 'Uint16Array') return 'U16Array';
    if (symName === 'RegExp') return 'Regex';
    if (symName === 'DataView') return 'DataView';
    if (symName === 'Map') {
        const args = checker.getTypeArguments(t) || [];
        if (args.length === 2) return `Map<${tsTypeToNina(checker, args[0], depth + 1, ctx)}, ${tsTypeToNina(checker, args[1], depth + 1, ctx)}>`;
    }
    if (symName === 'Set') {
        const args = checker.getTypeArguments(t) || [];
        if (args.length === 1) return `Set<${tsTypeToNina(checker, args[0], depth + 1, ctx)}>`;
    }
    if (symName === 'Promise') {
        const args = checker.getTypeArguments(t) || [];
        if (args.length === 1) return `Promise<${tsTypeToNina(checker, args[0], depth + 1, ctx)}>`;
        return 'Promise<JsAny>';
    }
    if (t.isUnion()) {
        const nonNull = t.types.filter((sub) => !(sub.flags & (ts.TypeFlags.Null | ts.TypeFlags.Undefined)));
        const hasNull = t.types.some((sub) => Boolean(sub.flags & ts.TypeFlags.Null));
        const hasUndef = t.types.some((sub) => Boolean(sub.flags & ts.TypeFlags.Undefined));
        if (nonNull.length === 0) return hasNull ? 'null' : 'Undef';
        const wrap = (base) => {
            let r = base;
            if (hasNull && !r.endsWith('?')) r = `${r}?`;
            if (hasUndef) r = `${r} | Undef`;
            return r;
        };
        if (nonNull.every((sub) => sub.flags & (ts.TypeFlags.String | ts.TypeFlags.StringLiteral))) {
            return wrap('str');
        }
        if (nonNull.every((sub) => sub.flags & (ts.TypeFlags.Number | ts.TypeFlags.NumberLiteral))) {
            return wrap('float');
        }
        if (nonNull.every((sub) => sub.flags & (ts.TypeFlags.Boolean | ts.TypeFlags.BooleanLiteral))) {
            return wrap('bool');
        }
        if (nonNull.length === 1) {
            return wrap(tsTypeToNina(checker, nonNull[0], depth + 1, ctx));
        }
    }
    const idx = checker.getIndexTypeOfType(t, ts.IndexKind.String);
    if (idx && (!t.getProperties || t.getProperties().length === 0)) {
        return `{${tsTypeToNina(checker, idx, depth + 1, ctx)}}`;
    }
    return 'JsAny';
}

function defaultStubValue(ty) {
    if (ty === 'str') return '""';
    if (ty === 'int') return '0';
    if (ty === 'float') return '0.0';
    if (ty === 'bool') return 'false';
    if (ty === '()') return '{}';
    if (ty.endsWith('?')) return 'null';
    if (ty.startsWith('[')) return '[]';
    if (ty.startsWith('{')) return '{}';
    if (ty.startsWith('Map<')) return 'map_new()';
    if (ty.startsWith('Set<')) return 'set_new()';
    if (ty === 'Bytes') return 'bytes_new(0)';
    return 'null';
}

// Method names that tsgen intercepts/rewrites on JsAny, Unknown, Union, or Dict
// receivers (e.g. `AbortSignal.any` -> `.some`, `ls.get` -> `Object.hasOwn`,
// `Map.keys` -> `Array.from`). Emit `js_method(recv, "name", ...)` on fallback
// receivers so JS semantics are never silently altered.
const TSGEN_COLLIDING_METHODS = new Set([
    'contains', 'any', 'all', 'get', 'replace', 'sorted', 'flatten', 'extend',
    'len', 'keys', 'values', 'entries', 'pairs', 'insert', 'remove', 'contains_key',
    'min', 'max', 'pow', 'hypot', 'atan2', 'imul',
    'abs', 'floor', 'ceil', 'round', 'sqrt', 'sin', 'cos', 'tan',
    'asin', 'acos', 'atan', 'sinh', 'cosh', 'tanh', 'trunc', 'exp',
    'ln', 'log2', 'log10', 'cbrt', 'fround', 'clz32', 'signum',
    'toString', 'step',
]);

function flattenRawType(rawTs) {
    // Strip // and /* */ comments lexically via TS's scanner so string literals
    // containing "https://..." survive intact while line comments never eat
    // subsequent union variants when collapsed to a single line.
    const scanner = ts.createScanner(ts.ScriptTarget.Latest, false, ts.LanguageVariant.Standard, rawTs);
    let out = '';
    let tok = scanner.scan();
    while (tok !== ts.SyntaxKind.EndOfFileToken) {
        if (tok === ts.SyntaxKind.SingleLineCommentTrivia || tok === ts.SyntaxKind.MultiLineCommentTrivia) {
            out += ' ';
        } else if (tok === ts.SyntaxKind.NewLineTrivia || tok === ts.SyntaxKind.WhitespaceTrivia) {
            out += ' ';
        } else {
            out += scanner.getTokenText();
        }
        tok = scanner.scan();
    }
    return out.replace(/\s+/g, ' ').trim();
}

function isSimpleSwitchSubject(node) {
    return (
        ts.isIdentifier(node) ||
        ts.isStringLiteral(node) ||
        ts.isNumericLiteral(node) ||
        node.kind === ts.SyntaxKind.TrueKeyword ||
        node.kind === ts.SyntaxKind.FalseKeyword ||
        node.kind === ts.SyntaxKind.ThisKeyword
    );
}

function isLowPrecForRangeEnd(node) {
    let cur = node;
    while (ts.isParenthesizedExpression(cur)) cur = cur.expression;
    if (ts.isConditionalExpression(cur)) return true;
    if (ts.isBinaryExpression(cur)) {
        const op = cur.operatorToken.kind;
        return (
            op === ts.SyntaxKind.QuestionQuestionToken ||
            op === ts.SyntaxKind.BarBarToken ||
            op === ts.SyntaxKind.AmpersandAmpersandToken ||
            op === ts.SyntaxKind.EqualsToken ||
            op === ts.SyntaxKind.CommaToken
        );
    }
    return false;
}

function isTypedArrayType(t) {
    const name = t?.symbol?.getName();
    return Boolean(
        name &&
            [
                'Uint8Array', 'Int8Array', 'Uint8ClampedArray',
                'Uint16Array', 'Int16Array', 'Uint32Array', 'Int32Array',
                'Float32Array', 'Float64Array', 'BigInt64Array', 'BigUint64Array',
            ].includes(name),
    );
}

function liftFile(tsPath, program) {
    const abs = path.resolve(tsPath);
    const sf = program.getSourceFile(abs) || ts.createSourceFile(abs, fs.readFileSync(abs, 'utf8'), ts.ScriptTarget.Latest, true, ts.ScriptKind.TS);
    const srcText = sf.getFullText();
    const checker = program.getTypeChecker();

    const ctx = {
        sf,
        srcText,
        checker,
        hoisted: [],
        hoistIdx: 0,
        tmpIdx: 0,
        structs: new Map(),
        enums: new Map(),
        localTypes: new Set(),
        activeTypeParams: new Set(),
        declaredNames: new Set(),
        renamedImports: new Map(),
        usedGlobals: new Set(),
        usedGlobalTypes: new Set(),
        unsupported: [],
        onContinue: null,
        inSwitch: false,
    };

    function withContinue(lines, fn) {
        const prev = ctx.onContinue;
        ctx.onContinue = lines;
        try {
            return fn();
        } finally {
            ctx.onContinue = prev;
        }
    }

    function withFunctionBoundary(fn) {
        const prevCont = ctx.onContinue;
        const prevSw = ctx.inSwitch;
        ctx.onContinue = null;
        ctx.inSwitch = false;
        try {
            return fn();
        } finally {
            ctx.onContinue = prevCont;
            ctx.inSwitch = prevSw;
        }
    }

    const MIMAS_DOT_KEYWORDS = new Set([
        'match', 'type', 'in', 'from', 'by', 'to', 'as', 'is', 'if', 'else', 'for',
        'while', 'loop', 'break', 'continue', 'return', 'raise', 'absolve', 'fn',
        'let', 'const', 'struct', 'enum', 'impl', 'pact', 'use', 'pub', 'mod',
        'module', 'where', 'true', 'false', 'null', 'and', 'or', 'not', 'xor',
        'nand', 'nor', 'self', 'check', 'ref', 'inout', 'mut', 'unit', 'needs',
        'examples', 'test', 'dict', 'int', 'float', 'bool', 'str', 'html', 'datalog', 'collect',
    ]);

    function withTypeParams(tps, fn) {
        const added = [];
        for (const tp of tps) {
            if (!ctx.activeTypeParams.has(tp)) {
                ctx.activeTypeParams.add(tp);
                added.push(tp);
            }
        }
        try {
            return fn();
        } finally {
            for (const tp of added) ctx.activeTypeParams.delete(tp);
        }
    }

    function tmpName(prefix = '__t') {
        ctx.tmpIdx += 1;
        return `${prefix}${ctx.tmpIdx}`;
    }

    function noteIdentUse(raw) {
        if (AMBIENT_GLOBALS.has(raw) && !ctx.declaredNames.has(raw)) {
            ctx.usedGlobals.add(raw);
        }
    }

    function warn(node, msg) {
        const { line, character } = sf.getLineAndCharacterOfPosition(node.getStart(sf));
        ctx.unsupported.push(`${line + 1}:${character + 1}: ${msg}`);
    }

    function hoistName(base) {
        ctx.hoistIdx += 1;
        return `${toPascal(base)}T${ctx.hoistIdx}`;
    }

    function exprType(node) {
        try {
            return checker.getTypeAtLocation(node);
        } catch {
            return null;
        }
    }

    function leadingComments(node) {
        const ranges = ts.getLeadingCommentRanges(srcText, node.pos) || [];
        const lines = [];
        for (const r of ranges) {
            const raw = srcText.slice(r.pos, r.end);
            if (raw.startsWith('//')) {
                lines.push(raw);
            } else if (raw.startsWith('/*')) {
                const body = raw.replace(/^\/\*+\s?/, '').replace(/\*\/$/, '');
                for (const l of body.split('\n')) {
                    const clean = l.replace(/^\s*\*\s?/, '').trimEnd();
                    if (clean) lines.push(`/// ${clean}`);
                }
            }
        }
        return lines;
    }

    function hoistRawType(rawTs, hintName) {
        const flat = flattenRawType(rawTs);
        const tname = hoistName(hintName);
        const tps = [...ctx.activeTypeParams];
        const tpDecl = tps.length ? `<${tps.join(', ')}>` : '';
        ctx.hoisted.push(`#[ts(private)]\n#[ts(raw_type, ${escapeMimasStr(flat)})]\ntype ${tname}${tpDecl} = JsAny;`);
        return tps.length ? `${tname}<${tps.join(', ')}>` : tname;
    }

    function liftType(node, hintName = 'Anon') {
        if (!node) return 'JsAny';
        switch (node.kind) {
            case ts.SyntaxKind.StringKeyword:
                return 'str';
            case ts.SyntaxKind.NumberKeyword:
                return 'float';
            case ts.SyntaxKind.BooleanKeyword:
                return 'bool';
            case ts.SyntaxKind.VoidKeyword:
                return '()';
            case ts.SyntaxKind.NullKeyword:
                return 'null';
            case ts.SyntaxKind.UndefinedKeyword:
                return 'Undef';
            case ts.SyntaxKind.AnyKeyword:
                return 'JsAny';
            case ts.SyntaxKind.UnknownKeyword:
                return 'Json';
            case ts.SyntaxKind.ArrayType:
                return `[${liftType(node.elementType, hintName)}]`;
            case ts.SyntaxKind.TupleType: {
                if (node.elements.some((e) => ts.isRestTypeNode(e) || ts.isOptionalTypeNode(e))) {
                    return hoistRawType(node.getText(sf), hintName);
                }
                const els = node.elements.map((e, i) => liftType(ts.isNamedTupleMember(e) ? e.type : e, `${hintName}${i}`));
                return `(${els.join(', ')})`;
            }
            case ts.SyntaxKind.ParenthesizedType:
                return liftType(node.type, hintName);
            case ts.SyntaxKind.TypeOperator:
                if (node.operator === ts.SyntaxKind.ReadonlyKeyword) {
                    if (ts.isArrayTypeNode(node.type)) return `ReadonlyArray<${liftType(node.type.elementType, hintName)}>`;
                    if (ts.isTupleTypeNode(node.type)) return hoistRawType(node.getText(sf), hintName);
                    return liftType(node.type, hintName);
                }
                return hoistRawType(node.getText(sf), hintName);
            case ts.SyntaxKind.IntersectionType:
            case ts.SyntaxKind.IndexedAccessType:
            case ts.SyntaxKind.TypeQuery:
            case ts.SyntaxKind.ConditionalType:
            case ts.SyntaxKind.MappedType:
                return hoistRawType(node.getText(sf), hintName);
            case ts.SyntaxKind.TypeReference: {
                const name = node.typeName.getText(sf);
                const args = node.typeArguments || [];
                if (name === 'Uint8Array') return 'Bytes';
                if (name === 'Float32Array') return 'F32Array';
                if (name === 'Float64Array') return 'F64Array';
                if (name === 'Int32Array') return 'I32Array';
                if (name === 'Uint32Array') return 'U32Array';
                if (name === 'Uint16Array') return 'U16Array';
                if (name === 'RegExp') return 'Regex';
                if (name === 'DataView') return 'DataView';
                if (name === 'Record' && args.length === 2) {
                    const kTxt = args[0].getText(sf);
                    if (kTxt === 'string') return `{${liftType(args[1], `${hintName}Val`)}}`;
                    return `Record<${liftType(args[0], hintName)}, ${liftType(args[1], `${hintName}Val`)}>`;
                }
                if (name === 'Array' && args.length === 1) return `[${liftType(args[0], hintName)}]`;
                if (name === 'ReadonlyArray' && args.length === 1) return `ReadonlyArray<${liftType(args[0], hintName)}>`;
                if (name === 'Promise') {
                    return args.length === 1 ? `Promise<${liftType(args[0], hintName)}>` : 'Promise<JsAny>';
                }
                if (['Map', 'Set', 'WeakMap', 'WeakSet', 'WeakRef', 'Partial', 'Readonly', 'Required', 'Pick', 'Omit', 'Awaited', 'ReturnType', 'Parameters', 'NonNullable', 'Extract', 'Exclude', 'Iterable', 'Iterator', 'AsyncIterable', 'Generator', 'AsyncGenerator'].includes(name) && args.length > 0) {
                    return `${name}<${args.map((a) => liftType(a, hintName)).join(', ')}>`;
                }
                if (name.includes('.')) {
                    return 'JsAny';
                }
                if (args.length > 0) {
                    if (/^[A-Z][a-zA-Z0-9_]*$/.test(name) && !ctx.declaredNames.has(name) && !ctx.localTypes.has(name) && !ctx.activeTypeParams.has(name)) {
                        ctx.usedGlobalTypes.add(name);
                    }
                    return `${name}<${args.map((a) => liftType(a, hintName)).join(', ')}>`;
                }
                if (
                    /^[A-Z][a-zA-Z0-9_]*$/.test(name) &&
                    !ctx.declaredNames.has(name) &&
                    !ctx.localTypes.has(name) &&
                    !ctx.activeTypeParams.has(name) &&
                    !['Json', 'JsAny', 'Unknown', 'Bytes', 'Regex', 'DataView', 'Html', 'F32Array', 'F64Array', 'I32Array', 'U32Array', 'U16Array'].includes(name)
                ) {
                    ctx.usedGlobalTypes.add(name);
                }
                return name;
            }
            case ts.SyntaxKind.FunctionType: {
                const ps = node.parameters.map((p) => liftType(p.type, hintName));
                const ret = liftType(node.type, hintName);
                return `(${ps.join(', ')}) -> ${ret}`;
            }
            case ts.SyntaxKind.LiteralType: {
                if (node.literal.kind === ts.SyntaxKind.NullKeyword) return 'null';
                if (ts.isStringLiteral(node.literal)) return 'str';
                if (ts.isNumericLiteral(node.literal)) return 'float';
                if (node.literal.kind === ts.SyntaxKind.TrueKeyword || node.literal.kind === ts.SyntaxKind.FalseKeyword) return 'bool';
                return 'JsAny';
            }
            case ts.SyntaxKind.UnionType: {
                const parts = node.types;
                const nonNull = parts.filter(
                    (t) =>
                        t.kind !== ts.SyntaxKind.NullKeyword &&
                        t.kind !== ts.SyntaxKind.UndefinedKeyword &&
                        !(ts.isLiteralTypeNode(t) && t.literal.kind === ts.SyntaxKind.NullKeyword),
                );
                const hasNull = parts.some(
                    (t) => t.kind === ts.SyntaxKind.NullKeyword || (ts.isLiteralTypeNode(t) && t.literal.kind === ts.SyntaxKind.NullKeyword),
                );
                const hasUndef = parts.some((t) => t.kind === ts.SyntaxKind.UndefinedKeyword);
                if (
                    parts.some(
                        (t) =>
                            ts.isFunctionTypeNode(t) ||
                            (ts.isParenthesizedTypeNode(t) && ts.isFunctionTypeNode(t.type)) ||
                            ts.isTypeLiteralNode(t) ||
                            ts.isIntersectionTypeNode(t),
                    )
                ) {
                    return hoistRawType(node.getText(sf), hintName);
                }
                const wrapNullUndef = (base) => {
                    let res = base;
                    if (hasNull && !res.endsWith('?')) res = `${res}?`;
                    if (hasUndef) res = `${res} | Undef`;
                    return res;
                };
                if (nonNull.length >= 2 && nonNull.every((t) => ts.isLiteralTypeNode(t) && ts.isStringLiteral(t.literal))) {
                    const lits = nonNull.map((t) => t.literal.text);
                    const style = detectCaseStyle(lits);
                    if (style) {
                        const enumName = hoistName(hintName);
                        const variants = [];
                        const vmap = new Map();
                        const used = new Set();
                        for (const lit of lits) {
                            let vn = toPascal(lit);
                            if (used.has(vn)) vn += 'V';
                            used.add(vn);
                            variants.push(vn);
                            vmap.set(lit, vn);
                        }
                        ctx.enums.set(enumName, { kind: 'string', variants: vmap });
                        ctx.hoisted.push(`#[ts(string_union, ${style})]\nenum ${enumName} { ${variants.join(', ')} }`);
                        return wrapNullUndef(enumName);
                    }
                    return wrapNullUndef('str');
                }
                if (nonNull.length === 1) {
                    const inner = liftType(nonNull[0], hintName);
                    return wrapNullUndef(inner);
                }
                const lifted = [...new Set(nonNull.map((t, i) => liftType(t, `${hintName}${i}`)))];
                const body = lifted.length === 1 ? lifted[0] : lifted.join(' | ');
                return wrapNullUndef(body);
            }
            case ts.SyntaxKind.TypeLiteral: {
                // Preserve inline types with literal fields, index signatures, or call signatures faithfully
                const hasSpecial = node.members.some(
                    (m) =>
                        ts.isIndexSignatureDeclaration(m) ||
                        ts.isCallSignatureDeclaration(m) ||
                        ts.isConstructSignatureDeclaration(m) ||
                        (ts.isPropertySignature(m) && m.type && ts.isLiteralTypeNode(m.type)),
                );
                if (hasSpecial) {
                    return hoistRawType(node.getText(sf), hintName);
                }
                const sName = hoistName(hintName);
                const def = buildStruct(sName, node.members, false, []);
                ctx.hoisted.push(def);
                return sName;
            }
            default:
                return 'JsAny';
        }
    }

    function liftAsyncRetType(node, fallbackType, hintName) {
        if (node) {
            if (ts.isTypeReferenceNode(node) && node.typeName.getText(sf) === 'Promise' && node.typeArguments?.length === 1) {
                return liftType(node.typeArguments[0], hintName);
            }
            const t = liftType(node, hintName);
            const m = t.match(/^Promise<(.+)>$/);
            return m ? m[1] : t;
        }
            return tsTypeToNina(checker, fallbackType, 0, ctx).replace(/^Promise<(.+)>$/, '$1');
    }

    function buildStruct(name, members, exported, typeParams = [], extraAttrs = []) {
        const optFields = [];
        const renameAttrs = [];
        const fieldLines = [];
        const fieldInfo = new Map();
        for (const m of members) {
            if (!ts.isPropertySignature(m) && !ts.isPropertyDeclaration(m) && !ts.isMethodSignature(m)) continue;
            const rawKey = ts.isIdentifier(m.name)
                ? m.name.text
                : ts.isStringLiteral(m.name)
                  ? m.name.text
                  : m.name.getText(sf);
            if (!/^[a-zA-Z_][a-zA-Z0-9_]*$/.test(rawKey)) {
                warn(m, `non-identifier struct field ${rawKey}`);
                continue;
            }
            const ninaKey = MIMAS_DOT_KEYWORDS.has(rawKey) ? `${rawKey}_val` : rawKey;
            if (ninaKey !== rawKey) {
                renameAttrs.push(`#[ts(rename, ${ninaKey}, ${escapeMimasStr(rawKey)})]`);
            }
            const isOpt = Boolean(m.questionToken);
            if (isOpt) optFields.push(ninaKey);
            let fty;
            if (ts.isMethodSignature(m)) {
                const hasOptOrRestParam = m.parameters.some((p) => Boolean(p.questionToken || p.dotDotDotToken));
                const fnRaw = `(${m.parameters.map((p) => p.getText(sf)).join(', ')}) => ${m.type ? m.type.getText(sf) : 'any'}`;
                if (isOpt || hasOptOrRestParam) {
                    fty = hoistRawType(isOpt ? `(${fnRaw}) | undefined` : fnRaw, `${name}_${rawKey}`);
                } else {
                    const ps = m.parameters.map((p) => liftType(p.type, `${name}_${rawKey}`));
                    const ret = m.type ? liftType(m.type, `${name}_${rawKey}`) : 'JsAny';
                    fty = `(${ps.join(', ')}) -> ${ret}`;
                }
            } else {
                if (m.type && ts.isLiteralTypeNode(m.type) && m.type.literal.kind !== ts.SyntaxKind.NullKeyword) {
                    fty = hoistRawType(m.type.getText(sf), `${name}_${rawKey}`);
                } else {
                    fty = m.type ? liftType(m.type, `${name}_${rawKey}`) : tsTypeToNina(checker, exprType(m), 0, ctx);
                }
            }
            if (isOpt && !fty.endsWith('?') && !ts.isMethodSignature(m)) {
                if (fty.includes('->')) {
                    fty = hoistRawType(`(${m.type ? m.type.getText(sf) : 'any'}) | undefined`, `${name}_${rawKey}`);
                } else {
                    fty = `${fty}?`;
                }
            }
            fieldInfo.set(rawKey, { typeStr: fty, isOpt, ninaKey });
            for (const c of leadingComments(m)) fieldLines.push(`    ${c}`);
            fieldLines.push(`    ${ninaKey}: ${fty},`);
        }
        ctx.structs.set(name, { fields: fieldInfo });
        ctx.localTypes.add(name);
        const attrs = [...extraAttrs, ...renameAttrs];
        if (!exported) attrs.push('#[ts(private)]');
        if (optFields.length > 0) attrs.push(`#[ts(optional, ${optFields.join(', ')})]`);
        const tp = typeParams.length ? `<${typeParams.join(', ')}>` : '';
        return `${attrs.join('\n')}${attrs.length ? '\n' : ''}struct ${name}${tp} {\n${fieldLines.join('\n')}\n}`;
    }

    function liftExpr(node, expectedType = null) {
        if (!node) return 'null';
        switch (node.kind) {
            case ts.SyntaxKind.StringLiteral:
            case ts.SyntaxKind.NoSubstitutionTemplateLiteral: {
                const text = node.text;
                if (expectedType) {
                    const base = expectedType.replace(/\?$/, '');
                    const en = ctx.enums.get(base);
                    if (en?.kind === 'string' && en.variants.has(text)) {
                        return `${base}::${en.variants.get(text)}`;
                    }
                }
                return emitMimasStrExpr(text);
            }
            case ts.SyntaxKind.NumericLiteral: {
                const raw = node.text;
                if (raw.startsWith('0x') || raw.startsWith('0X')) return raw.toLowerCase();
                if (expectedType === 'float' && !raw.includes('.') && !raw.includes('e') && !raw.includes('E')) {
                    return `${raw}.0`;
                }
                return raw;
            }
            case ts.SyntaxKind.BigIntLiteral: {
                const raw = node.text.replace(/n$/, '');
                return `js_bigint(${escapeMimasStr(raw)})`;
            }
            case ts.SyntaxKind.TrueKeyword:
                return 'true';
            case ts.SyntaxKind.FalseKeyword:
                return 'false';
            case ts.SyntaxKind.NullKeyword:
                return 'null';
            case ts.SyntaxKind.UndefinedKeyword:
                return 'undefined';
            case ts.SyntaxKind.Identifier:
                if (node.text === 'undefined') return 'undefined';
                if (ctx.renamedImports.has(node.text)) return ctx.renamedImports.get(node.text);
                noteIdentUse(node.text);
                return safeIdent(node.text);
            case ts.SyntaxKind.ThisKeyword:
                return 'self';
            case ts.SyntaxKind.SuperKeyword:
                noteIdentUse('super');
                return 'super_val';
            case ts.SyntaxKind.ImportKeyword:
                return 'js_import';
            case ts.SyntaxKind.ParenthesizedExpression:
                return `(${liftExpr(node.expression, expectedType)})`;
            case ts.SyntaxKind.AsExpression: {
                const inner = liftExpr(node.expression, expectedType);
                const rawTy = node.type.getText(sf).trim();
                if (rawTy.includes('\n') || rawTy.length > 120) return inner;
                if (rawTy === 'const' || /^[a-zA-Z0-9_<>,\s|\[\]?{}:;'"()&.=/-]+$/.test(rawTy)) {
                    return `js_as(${inner}, ${escapeMimasStr(rawTy)})`;
                }
                return inner;
            }
            case ts.SyntaxKind.SatisfiesExpression:
                return liftExpr(node.expression, expectedType);
            case ts.SyntaxKind.NonNullExpression:
                return `(${liftExpr(node.expression, expectedType)})!`;
            case ts.SyntaxKind.TypeOfExpression:
                return `js_typeof(${liftExpr(node.expression)})`;
            case ts.SyntaxKind.VoidExpression:
                return `js_void(${liftExpr(node.expression)})`;
            case ts.SyntaxKind.DeleteExpression: {
                if (ts.isElementAccessExpression(node.expression)) {
                    return `js_delete(${liftExpr(node.expression.expression)}, ${liftExpr(node.expression.argumentExpression)})`;
                }
                if (ts.isPropertyAccessExpression(node.expression)) {
                    return `js_delete(${liftExpr(node.expression.expression)}, ${escapeMimasStr(node.expression.name.text)})`;
                }
                warn(node, 'delete expression');
                return 'null';
            }
            case ts.SyntaxKind.MetaProperty:
                if (node.getText(sf) === 'import.meta') return 'import_meta()';
                warn(node, `meta ${node.getText(sf)}`);
                return 'null';
            case ts.SyntaxKind.PrefixUnaryExpression: {
                if (node.operator === ts.SyntaxKind.PlusPlusToken || node.operator === ts.SyntaxKind.MinusMinusToken) {
                    const t = liftAssignTarget(node.operand);
                    const op = node.operator === ts.SyntaxKind.PlusPlusToken ? '+=' : '-=';
                    return `({ ${t} ${op} 1; ${t} })`;
                }
                const inner = liftExpr(node.operand, expectedType);
                if (node.operator === ts.SyntaxKind.ExclamationToken) return `(not ${inner})`;
                if (node.operator === ts.SyntaxKind.MinusToken) return `-${inner}`;
                if (node.operator === ts.SyntaxKind.TildeToken) return `~${inner}`;
                if (node.operator === ts.SyntaxKind.PlusToken) return `num_of(${inner})`;
                warn(node, `prefix unary ${ts.SyntaxKind[node.operator]}`);
                return inner;
            }
            case ts.SyntaxKind.PostfixUnaryExpression: {
                const t = liftAssignTarget(node.operand);
                const tmp = tmpName('__p');
                if (node.operator === ts.SyntaxKind.PlusPlusToken) return `({ let ${tmp} = ${t}; ${t} += 1; ${tmp} })`;
                if (node.operator === ts.SyntaxKind.MinusMinusToken) return `({ let ${tmp} = ${t}; ${t} -= 1; ${tmp} })`;
                warn(node, `postfix unary ${ts.SyntaxKind[node.operator]}`);
                return t;
            }
            case ts.SyntaxKind.TemplateExpression: {
                const parts = [];
                if (node.head.text) parts.push(emitMimasStrExpr(node.head.text));
                for (const sp of node.templateSpans) {
                    const hole = liftExpr(sp.expression);
                    const t = exprType(sp.expression);
                    parts.push(tsTypeIsString(checker, t) ? hole : `str_of(${hole})`);
                    if (sp.literal.text) parts.push(emitMimasStrExpr(sp.literal.text));
                }
                return parts.length ? parts.join(' + ') : '""';
            }
            case ts.SyntaxKind.ArrayLiteralExpression: {
                let elemType = null;
                if (expectedType) {
                    const base = expectedType.replace(/\?$/, '');
                    if (base.startsWith('[') && base.endsWith(']')) elemType = base.slice(1, -1);
                }
                const items = node.elements.map((e) => (ts.isSpreadElement(e) ? `...${liftExpr(e.expression)}` : liftExpr(e, elemType)));
                if (items.length > 4) {
                    return `[\n    ${items.join(',\n    ')},\n]`;
                }
                return `[${items.join(', ')}]`;
            }
            case ts.SyntaxKind.ObjectLiteralExpression: {
                const base = expectedType ? expectedType.replace(/\?$/, '') : null;
                const sInfo = base ? ctx.structs.get(base) : null;
                const hasAccessor = node.properties.some((p) => ts.isGetAccessorDeclaration(p) || ts.isSetAccessorDeclaration(p));
                if (sInfo && sInfo.fields.size > 0 && !hasAccessor) {
                    const provided = new Map();
                    let spreadExpr = null;
                    for (const p of node.properties) {
                        if (ts.isSpreadAssignment(p)) {
                            spreadExpr = liftExpr(p.expression, base);
                        } else if (ts.isPropertyAssignment(p)) {
                            const k = ts.isIdentifier(p.name)
                                ? p.name.text
                                : ts.isStringLiteral(p.name)
                                  ? p.name.text
                                  : p.name.getText(sf);
                            const fMeta = sInfo.fields.get(k);
                            provided.set(k, liftExpr(p.initializer, fMeta?.typeStr ?? null));
                        } else if (ts.isShorthandPropertyAssignment(p)) {
                            const k = p.name.text;
                            provided.set(k, safeIdent(k));
                        } else if (ts.isMethodDeclaration(p)) {
                            const k = ts.isIdentifier(p.name) ? p.name.text : p.name.getText(sf);
                            const clo = withFunctionBoundary(() => {
                                const { params: ps, prelude } = liftParamList(p.parameters, false);
                                const rawBody = p.body ? liftBlock(p.body) : '';
                                const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
                                const c = `|${ps.join(', ')}| {\n${indentStr(body, 4)}\n}`;
                                return isAsync(p) ? `async ${c}` : c;
                            });
                            provided.set(k, clo);
                        }
                    }
                    const fields = [];
                    for (const [fname, fMeta] of sInfo.fields.entries()) {
                        const nk = fMeta.ninaKey || fname;
                        if (provided.has(fname)) {
                            const val = provided.get(fname);
                            fields.push(val === nk ? nk : `${nk}: ${val}`);
                        } else if (!spreadExpr && fMeta.isOpt) {
                            fields.push(`${nk}: null`);
                        }
                    }
                    if (spreadExpr) fields.push(`..${spreadExpr}`);
                    return `${base} { ${fields.join(', ')} }`;
                }
                // Plain record literal with native `...expr` spread support!
                const pairs = [];
                for (const p of node.properties) {
                    if (ts.isSpreadAssignment(p)) {
                        pairs.push(`...${liftExpr(p.expression)}`);
                    } else if (ts.isPropertyAssignment(p)) {
                        if (ts.isComputedPropertyName(p.name)) {
                            const ck = tmpName('__ck');
                            pairs.push(`${ck}: js_computed(${liftExpr(p.name.expression)}, ${liftExpr(p.initializer)})`);
                        } else {
                            const k = ts.isIdentifier(p.name)
                                ? p.name.text
                                : ts.isStringLiteral(p.name)
                                  ? p.name.text
                                  : p.name.getText(sf);
                            const keyTok = /^[a-zA-Z_][a-zA-Z0-9_]*$/.test(k) ? k : escapeMimasStr(k);
                            pairs.push(`${keyTok}: ${liftExpr(p.initializer)}`);
                        }
                    } else if (ts.isShorthandPropertyAssignment(p)) {
                        noteIdentUse(p.name.text);
                        pairs.push(`${p.name.text}: ${safeIdent(p.name.text)}`);
                    } else if (ts.isMethodDeclaration(p)) {
                        const k = ts.isIdentifier(p.name) ? p.name.text : p.name.getText(sf);
                        const clo = withFunctionBoundary(() => {
                            const { params: ps, prelude } = liftParamList(p.parameters, false);
                            const rawBody = p.body ? liftBlock(p.body) : '';
                            const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
                            const c = `|${ps.join(', ')}| {\n${indentStr(body, 4)}\n}`;
                            return isAsync(p) ? `async ${c}` : c;
                        });
                        pairs.push(`${k}: ${clo}`);
                    } else if (ts.isGetAccessorDeclaration(p) && p.body) {
                        const k = ts.isIdentifier(p.name) ? p.name.text : p.name.getText(sf);
                        const keyTok = /^[a-zA-Z_][a-zA-Z0-9_]*$/.test(k) ? k : escapeMimasStr(k);
                        const body = liftBlock(p.body);
                        pairs.push(`${keyTok}: js_getter(|| {\n${indentStr(body, 4)}\n})`);
                    } else if (ts.isSetAccessorDeclaration(p) && p.body) {
                        const k = ts.isIdentifier(p.name) ? p.name.text : p.name.getText(sf);
                        const keyTok = /^[a-zA-Z_][a-zA-Z0-9_]*$/.test(k) ? k : escapeMimasStr(k);
                        const pr = p.parameters[0];
                        const pn = pr ? safeIdent(pr.name.getText(sf)) : 'v';
                        const pt = pr?.type ? liftType(pr.type, pn) : 'JsAny';
                        const body = liftBlock(p.body);
                        pairs.push(`${keyTok}: js_setter(|${pn}: ${pt}| {\n${indentStr(body, 4)}\n})`);
                    } else {
                        warn(p, 'unsupported object literal property');
                    }
                }
                return pairs.length ? `{ ${pairs.join(', ')} }` : 'dict::new()';
            }
            case ts.SyntaxKind.PropertyAccessExpression: {
                const rawTxt = node.getText(sf);
                if (rawTxt === 'import.meta.url') return 'import_meta_url()';
                if (rawTxt === 'import.meta.env') return 'import_meta_env()';
                const obj = liftExpr(node.expression);
                const prop = node.name.text;
                if (node.questionDotToken) {
                    return `${obj}?.${prop}`;
                }
                if (prop === 'length') {
                    const t = exprType(node.expression);
                    if (tsTypeIsString(checker, t)) return `${obj}.utf16_len()`;
                    if (tsTypeIsArray(checker, t) || t?.symbol?.getName()?.endsWith('Array')) return `${obj}.len()`;
                    return `${obj}.length`;
                }
                if (prop === 'size') {
                    return `${obj}.size`;
                }
                if (prop.startsWith('$')) {
                    return `js_prop(${obj}, ${escapeMimasStr(prop)})`;
                }
                return `${obj}.${prop}`;
            }
            case ts.SyntaxKind.ElementAccessExpression: {
                const obj = liftExpr(node.expression);
                const idx = liftExpr(node.argumentExpression);
                if (node.questionDotToken) {
                    return `${obj}?.[${idx}]`;
                }
                // Keep `js_at(s, i)` even for strings: `s[i]` yields `undefined`
                // past end-of-string, whereas `s.charAt(i)` yields `""`.
                return `js_at(${obj}, ${idx})`;
            }
            case ts.SyntaxKind.BinaryExpression: {
                const op = node.operatorToken.kind;
                if (
                    (op === ts.SyntaxKind.EqualsEqualsEqualsToken || op === ts.SyntaxKind.ExclamationEqualsEqualsToken) &&
                    ts.isTypeOfExpression(node.left) &&
                    ts.isStringLiteral(node.right)
                ) {
                    const inner = liftExpr(node.left.expression);
                    const neg = op === ts.SyntaxKind.ExclamationEqualsEqualsToken;
                    const t = node.right.text;
                    const fn = t === 'string' ? 'json_is_str' : t === 'number' ? 'json_is_num' : t === 'boolean' ? 'json_is_bool' : null;
                    if (fn) return neg ? `(not ${fn}(${inner}))` : `${fn}(${inner})`;
                }
                if (op === ts.SyntaxKind.EqualsEqualsToken || op === ts.SyntaxKind.ExclamationEqualsToken) {
                    const isNullishLit = (n) =>
                        n.kind === ts.SyntaxKind.NullKeyword ||
                        n.kind === ts.SyntaxKind.UndefinedKeyword ||
                        (ts.isIdentifier(n) && n.text === 'undefined');
                    const helper = op === ts.SyntaxKind.EqualsEqualsToken ? 'js_is_nullish' : 'js_not_nullish';
                    if (isNullishLit(node.right)) return `${helper}(${liftExpr(node.left)})`;
                    if (isNullishLit(node.left)) return `${helper}(${liftExpr(node.right)})`;
                }
                if (op === ts.SyntaxKind.GreaterThanGreaterThanGreaterThanToken) {
                    return `ushr(${liftExpr(node.left)}, ${liftExpr(node.right)})`;
                }
                if (op === ts.SyntaxKind.InstanceOfKeyword) {
                    if (node.right.getText(sf) === 'Error') return `is_error(${liftExpr(node.left)})`;
                    return `js_instanceof(${liftExpr(node.left)}, ${liftExpr(node.right)})`;
                }
                if (op === ts.SyntaxKind.InKeyword) {
                    return `js_in(${liftExpr(node.left)}, ${liftExpr(node.right)})`;
                }
                let l = liftExpr(node.left);
                let r = liftExpr(node.right);
                if (op === ts.SyntaxKind.PlusToken) {
                    const lt = exprType(node.left);
                    const rt = exprType(node.right);
                    if (tsTypeIsString(checker, lt) && !tsTypeIsString(checker, rt)) r = `str_of(${r})`;
                    else if (!tsTypeIsString(checker, lt) && tsTypeIsString(checker, rt)) l = `str_of(${l})`;
                }
                if (op === ts.SyntaxKind.EqualsEqualsEqualsToken || op === ts.SyntaxKind.ExclamationEqualsEqualsToken) {
                    const isNullOrUndefNode = (n) =>
                        n.kind === ts.SyntaxKind.NullKeyword ||
                        (ts.isIdentifier(n) && n.text === 'undefined');
                    const isNonPrimitiveObjectType = (t) => {
                        if (!t) return false;
                        const primMask =
                            ts.TypeFlags.StringLike | ts.TypeFlags.NumberLike | ts.TypeFlags.BooleanLike |
                            ts.TypeFlags.BigIntLike | ts.TypeFlags.Void | ts.TypeFlags.Any |
                            ts.TypeFlags.Unknown | ts.TypeFlags.Never | ts.TypeFlags.TypeParameter |
                            ts.TypeFlags.ESSymbolLike;
                        const nullMask = ts.TypeFlags.Null | ts.TypeFlags.Undefined;
                        if (t.isUnion()) {
                            const nonNull = t.types.filter((u) => !(u.flags & nullMask));
                            return nonNull.length > 0 && nonNull.every((u) => !(u.flags & primMask) && Boolean(u.flags & ts.TypeFlags.Object));
                        }
                        return !(t.flags & (primMask | nullMask)) && Boolean(t.flags & ts.TypeFlags.Object);
                    };
                    if (!isNullOrUndefNode(node.left) && !isNullOrUndefNode(node.right)) {
                        const lt = exprType(node.left);
                        const rt = exprType(node.right);
                        if (isNonPrimitiveObjectType(lt) && isNonPrimitiveObjectType(rt)) {
                            noteIdentUse('Object');
                            return op === ts.SyntaxKind.EqualsEqualsEqualsToken
                                ? `Object.is(${l}, ${r})`
                                : `(not Object.is(${l}, ${r}))`;
                        }
                    }
                }
                const map = {
                    [ts.SyntaxKind.PlusToken]: '+',
                    [ts.SyntaxKind.MinusToken]: '-',
                    [ts.SyntaxKind.AsteriskToken]: '*',
                    [ts.SyntaxKind.SlashToken]: '/',
                    [ts.SyntaxKind.PercentToken]: 'mod',
                    [ts.SyntaxKind.AsteriskAsteriskToken]: '^',
                    [ts.SyntaxKind.EqualsEqualsEqualsToken]: '==',
                    [ts.SyntaxKind.EqualsEqualsToken]: '==',
                    [ts.SyntaxKind.ExclamationEqualsEqualsToken]: '!=',
                    [ts.SyntaxKind.ExclamationEqualsToken]: '!=',
                    [ts.SyntaxKind.LessThanToken]: '<',
                    [ts.SyntaxKind.LessThanEqualsToken]: '<=',
                    [ts.SyntaxKind.GreaterThanToken]: '>',
                    [ts.SyntaxKind.GreaterThanEqualsToken]: '>=',
                    [ts.SyntaxKind.AmpersandAmpersandToken]: '&&',
                    [ts.SyntaxKind.BarBarToken]: '||',
                    [ts.SyntaxKind.QuestionQuestionToken]: '??',
                    [ts.SyntaxKind.AmpersandToken]: '&',
                    [ts.SyntaxKind.BarToken]: '|',
                    [ts.SyntaxKind.CaretToken]: 'xor',
                    [ts.SyntaxKind.LessThanLessThanToken]: '<<',
                    [ts.SyntaxKind.GreaterThanGreaterThanToken]: '>>',
                };
                if (map[op]) return `(${l} ${map[op]} ${r})`;
                if (op === ts.SyntaxKind.QuestionQuestionEqualsToken) {
                    const lhs = liftAssignTarget(node.left);
                    return `js_coalesce_assign(${lhs}, ${r})`;
                }
                const assignExprMap = {
                    [ts.SyntaxKind.EqualsToken]: '=',
                    [ts.SyntaxKind.PlusEqualsToken]: '+=',
                    [ts.SyntaxKind.MinusEqualsToken]: '-=',
                    [ts.SyntaxKind.AsteriskEqualsToken]: '*=',
                    [ts.SyntaxKind.SlashEqualsToken]: '/=',
                };
                if (assignExprMap[op]) {
                    if (ts.isPropertyAccessExpression(node.left) && MIMAS_DOT_KEYWORDS.has(node.left.name.text) && op === ts.SyntaxKind.EqualsToken) {
                        return `js_set_prop(${liftExpr(node.left.expression)}, ${escapeMimasStr(node.left.name.text)}, ${r})`;
                    }
                    if (ts.isElementAccessExpression(node.left) && op === ts.SyntaxKind.EqualsToken && !ts.isStringLiteral(node.left.argumentExpression)) {
                        const tgtT = exprType(node.left.expression);
                        const idxT = exprType(node.left.argumentExpression);
                        if (!tsTypeIsArray(checker, tgtT) && !isTypedArrayType(tgtT) && (tsTypeIsString(checker, idxT) || !tsTypeIsNumber(checker, idxT))) {
                            return `js_set_prop(${liftExpr(node.left.expression)}, ${liftExpr(node.left.argumentExpression)}, ${r})`;
                        }
                    }
                    const lhs = liftAssignTarget(node.left);
                    return `({ ${lhs} ${assignExprMap[op]} ${r}; ${lhs} })`;
                }
                const bitAssignOp = {
                    [ts.SyntaxKind.PercentEqualsToken]: 'mod',
                    [ts.SyntaxKind.AmpersandEqualsToken]: '&',
                    [ts.SyntaxKind.BarEqualsToken]: '|',
                    [ts.SyntaxKind.CaretEqualsToken]: 'xor',
                    [ts.SyntaxKind.LessThanLessThanEqualsToken]: '<<',
                    [ts.SyntaxKind.GreaterThanGreaterThanEqualsToken]: '>>',
                }[op];
                if (bitAssignOp) {
                    const lhs = liftAssignTarget(node.left);
                    return `({ ${lhs} = (${lhs} ${bitAssignOp} ${r}); ${lhs} })`;
                }
                if (op === ts.SyntaxKind.CommaToken) {
                    return `({ let _ = ${l}; ${r} })`;
                }
                warn(node, `binary op ${ts.SyntaxKind[op]}`);
                return `(${l} + ${r})`;
            }
            case ts.SyntaxKind.ConditionalExpression: {
                const c = liftExpr(node.condition);
                const t = liftExpr(node.whenTrue, expectedType);
                const f = liftExpr(node.whenFalse, expectedType);
                return `(if ${c} { ${t} } else { ${f} })`;
            }
            case ts.SyntaxKind.CallExpression: {
                const rawArgs = node.arguments;
                const args = rawArgs.map((a) => (ts.isSpreadElement(a) ? `...${liftExpr(a.expression)}` : liftExpr(a)));
                const plainArgs = rawArgs.map((a) => (ts.isSpreadElement(a) ? liftExpr(a.expression) : liftExpr(a)));
                const hasSpread = rawArgs.some((a) => ts.isSpreadElement(a));
                if (node.expression.kind === ts.SyntaxKind.ImportKeyword && args.length === 1) {
                    return `js_import(${args[0]})`;
                }
                if (node.questionDotToken) {
                    const callee = liftExpr(node.expression);
                    return `${callee}?.(${args.join(', ')})`;
                }
                if (ts.isPropertyAccessExpression(node.expression)) {
                    const recvRaw = node.expression.expression.getText(sf);
                    const m = node.expression.name.text;
                    if (recvRaw === '$state' && m === 'raw' && args.length === 1) {
                        if (node.typeArguments?.length === 1) {
                            return `sv_state_raw(${escapeMimasStr(node.typeArguments[0].getText(sf).trim())}, ${args[0]})`;
                        }
                        return `sv_state_raw(${args[0]})`;
                    }
                    if (recvRaw === '$derived' && m === 'by' && args.length === 1) return `sv_derived_by(${args[0]})`;
                    if (recvRaw === '$effect' && m === 'root' && args.length === 1) return `sv_effect_root(${args[0]})`;
                    if (node.expression.questionDotToken) {
                        const recv = liftExpr(node.expression.expression);
                        return `${recv}?.${m}(${args.join(', ')})`;
                    }
                    if (recvRaw === 'Math') {
                        if (['abs', 'floor', 'ceil', 'round', 'sqrt', 'sin', 'cos', 'tan', 'asin', 'acos', 'atan', 'sinh', 'cosh', 'tanh', 'exp', 'trunc', 'log2', 'log10', 'cbrt', 'fround', 'clz32'].includes(m) && args.length === 1 && !hasSpread) {
                            return `(${args[0]}).${m}()`;
                        }
                        if (m === 'log' && args.length === 1 && !hasSpread) return `(${args[0]}).ln()`;
                        if (m === 'sign' && args.length === 1 && !hasSpread) return `(${args[0]}).signum()`;
                        if (['min', 'max', 'pow', 'hypot', 'atan2', 'imul'].includes(m) && args.length === 2 && !hasSpread) {
                            return `(${args[0]}).${m}(${args[1]})`;
                        }
                    }
                    if (recvRaw === 'JSON') {
                        if (m === 'parse' && args.length === 1) return `json_parse(${args[0]})`;
                        if (m === 'stringify' && args.length === 1) return `json_stringify(${args[0]})`;
                    }
                    if (recvRaw === 'String') {
                        if (m === 'fromCharCode') return `str_from_char_code(${args.join(', ')})`;
                        if (m === 'fromCodePoint') return `str_from_code_point(${args.join(', ')})`;
                    }
                    if (recvRaw === 'Object') {
                        if (m === 'keys' && args.length === 1) return `obj_keys(${args[0]})`;
                        if (m === 'values' && args.length === 1) return `obj_values(${args[0]})`;
                        if (m === 'entries' && args.length === 1) return `obj_entries(${args[0]})`;
                        if (m === 'fromEntries' && args.length === 1) return `obj_from_entries(${args[0]})`;
                        if (m === 'assign') return `obj_assign(${args.join(', ')})`;
                        if (m === 'hasOwn' && args.length === 2) return `obj_has_own(${args[0]}, ${args[1]})`;
                    }
                    if (recvRaw === 'Array') {
                        if (m === 'isArray' && args.length === 1) return `json_is_arr(${args[0]})`;
                        if (m === 'from' && args.length === 1) return `arr_from(${args[0]})`;
                    }
                    if (recvRaw === 'Number') {
                        if (m === 'isNaN' && args.length === 1) return `(${args[0]}).is_nan()`;
                        if (m === 'isFinite' && args.length === 1) return `(${args[0]}).is_finite()`;
                        if (m === 'isInteger' && args.length === 1) return `(${args[0]}).is_integer()`;
                    }
                    if (recvRaw === 'Date' && m === 'now' && args.length === 0) return 'date_now()';
                    const recv = liftExpr(node.expression.expression);
                    if (m === 'push' && args.length === 1 && hasSpread) {
                        return `${recv}.extend(${plainArgs[0]})`;
                    }
                    const rt = exprType(node.expression.expression);
                    const rSym = rt?.symbol?.getName();
                    if (m === 'get' && args.length === 1 && (rSym === 'Map' || rSym === 'WeakMap')) {
                        return `js_get(${recv}, ${args[0]})`;
                    }
                    if (m === 'exec' && args.length === 1 && rSym === 'RegExp') {
                        return `js_exec(${recv}, ${args[0]})`;
                    }
                    // Uint8Array/TypedArray `.slice(a, b)` copies bytes in JS, whereas
                    // tsgen lowers `Bytes.slice(a, b)` to `.subarray(a, b)` (a view).
                    if (m === 'slice' && args.length === 2 && !hasSpread && isTypedArrayType(rt)) {
                        return `js_method(${recv}, "slice", ${args[0]}, ${args[1]})`;
                    }
                    const isListOrStr = tsTypeIsArray(checker, rt) || tsTypeIsString(checker, rt);
                    if (isListOrStr) {
                        if (m === 'find' && args.length === 1 && tsTypeIsArray(checker, rt)) return `js_find(${recv}, ${args[0]})`;
                        if (m === 'pop' && args.length === 0 && tsTypeIsArray(checker, rt)) return `js_pop(${recv})`;
                        if (m === 'shift' && args.length === 0 && tsTypeIsArray(checker, rt)) return `js_shift(${recv})`;
                        if (m === 'match' && args.length === 1 && tsTypeIsString(checker, rt)) return `js_match(${recv}, ${args[0]})`;
                        if (m === 'matchAll' && args.length === 1 && tsTypeIsString(checker, rt)) return `js_match_all(${recv}, ${args[0]})`;
                        if (m === 'sort' && args.length === 1 && !hasSpread) return `${recv}.sort_in_place(${args[0]})`;
                        if (m === 'sort' && args.length === 0) return `${recv}.sorted()`;
                        if (m === 'join' && args.length === 0) return `${recv}.join(",")`;
                        // Keep `.slice(a)` directly (not `.slice_from(a)`): tsgen supports
                        // 0/1/2-arg `.slice(...)` without clamping negative indices to 0.
                        if (m === 'replace' && args.length === 2 && !ts.isRegularExpressionLiteral(rawArgs[0]) && exprType(rawArgs[0])?.symbol?.getName() !== 'RegExp') {
                            return `${recv}.replace_once(${args[0]}, ${args[1]})`;
                        }
                        const mMap = {
                            includes: 'contains',
                            startsWith: 'starts_with',
                            endsWith: 'ends_with',
                            toLowerCase: 'to_lower',
                            toUpperCase: 'to_upper',
                            replaceAll: 'replace',
                            some: 'any',
                            every: 'all',
                            flat: 'flatten',
                            flatMap: 'flat_map',
                            indexOf: 'index_of',
                            lastIndexOf: 'last_index_of',
                            findIndex: 'find_index',
                            forEach: 'for_each',
                            charCodeAt: 'char_code_at',
                            codePointAt: 'code_point_at',
                            charAt: 'char_at',
                            padStart: 'pad_start',
                            padEnd: 'pad_end',
                            trimStart: 'trim_start',
                            trimEnd: 'trim_end',
                            localeCompare: 'locale_compare',
                            matchAll: 'match_all',
                        };
                        const nm = mMap[m] || m;
                        return `${recv}.${nm}(${args.join(', ')})`;
                    }
                    if (tsTypeIsNumber(checker, rt)) {
                        if (m === 'toFixed' && args.length === 1) return `${recv}.to_fixed(${args[0]})`;
                        if (m === 'toString' && args.length === 1) return `${recv}.to_radix(${args[0]})`;
                        if (m === 'toString' && args.length === 0) return `${recv}.to_str()`;
                    }
                    if (node.typeArguments && node.typeArguments.length > 0) {
                        const targsRaw = node.typeArguments.map((ta) => ta.getText(sf).trim()).join(', ');
                        if (!targsRaw.includes('\n') && targsRaw.length < 100) {
                            return `js_method_typed(${recv}, ${escapeMimasStr(m)}, ${escapeMimasStr(targsRaw)}${args.length ? ', ' + args.join(', ') : ''})`;
                        }
                    }
                    if (TSGEN_COLLIDING_METHODS.has(m) || MIMAS_DOT_KEYWORDS.has(m) || m.startsWith('$') || (m.length > 1 && m.endsWith('_'))) {
                        return `js_method(${recv}, ${escapeMimasStr(m)}${args.length ? ', ' + args.join(', ') : ''})`;
                    }
                    return `${recv}.${m}(${args.join(', ')})`;
                }
                const calleeRaw = node.expression.getText(sf);
                if (calleeRaw === '$state' && args.length <= 1) {
                    const arg = args.length === 1 ? args[0] : 'undefined';
                    if (node.typeArguments?.length === 1) {
                        return `sv_state(${escapeMimasStr(node.typeArguments[0].getText(sf).trim())}, ${arg})`;
                    }
                    return `sv_state(${arg})`;
                }
                if (calleeRaw === '$derived' && args.length === 1) return `sv_derived(${args[0]})`;
                if (calleeRaw === '$effect' && args.length === 1) return `sv_effect(${args[0]})`;
                const callee = liftExpr(node.expression);
                if (node.typeArguments && node.typeArguments.length > 0) {
                    const targsRaw = node.typeArguments.map((ta) => ta.getText(sf).trim()).join(', ');
                    if (!targsRaw.includes('\n') && targsRaw.length < 100) {
                        return `js_call_typed(${callee}, ${escapeMimasStr(targsRaw)}${args.length ? ', ' + args.join(', ') : ''})`;
                    }
                }
                if (callee === 'String' && args.length === 1) return `str_of(${args[0]})`;
                if (callee === 'Number' && args.length === 1) return `num_of(${args[0]})`;
                if (callee === 'Boolean' && args.length === 1) return `bool_of(${args[0]})`;
                if (callee === 'encodeURIComponent' && args.length === 1) return `encode_uri_component(${args[0]})`;
                if (callee === 'decodeURIComponent' && args.length === 1) return `decode_uri_component(${args[0]})`;
                return `${callee}(${args.join(', ')})`;
            }
            case ts.SyntaxKind.NewExpression: {
                const clsRaw = node.expression.getText(sf);
                const args = (node.arguments || []).map((a) => (ts.isSpreadElement(a) ? `...${liftExpr(a.expression)}` : liftExpr(a)));
                if (node.typeArguments && node.typeArguments.length > 0 && ts.isIdentifier(node.expression)) {
                    const targsRaw = node.typeArguments.map((ta) => ta.getText(sf).trim()).join(', ');
                    if (!targsRaw.includes('\n') && targsRaw.length < 80) {
                        return `js_new_typed(${escapeMimasStr(clsRaw)}, ${escapeMimasStr(targsRaw)}${args.length ? ', ' + args.join(', ') : ''})`;
                    }
                }
                if (clsRaw === 'Uint8Array' && args.length === 1) return `bytes_new(${args[0]})`;
                if (clsRaw === 'Float32Array' && args.length === 1) return `f32_array(${args[0]})`;
                if (clsRaw === 'Float64Array' && args.length === 1) return `f64_array(${args[0]})`;
                if (clsRaw === 'Int32Array' && args.length === 1) return `i32_array(${args[0]})`;
                if (clsRaw === 'Uint32Array' && args.length === 1) return `u32_array(${args[0]})`;
                if (clsRaw === 'Uint16Array' && args.length === 1) return `u16_array(${args[0]})`;
                if (clsRaw === 'DataView' && args.length === 1) return `data_view(${args[0]})`;
                if (clsRaw === 'Error' && args.length === 1) return `error_new(${args[0]})`;
                if (clsRaw === 'Map' && args.length === 0) return 'map_new()';
                if (clsRaw === 'Map' && args.length === 1) return `map_of(${args[0]})`;
                if (clsRaw === 'Set' && args.length === 0) return 'set_new()';
                if (clsRaw === 'Set' && args.length === 1) return `set_of(${args[0]})`;
                if (clsRaw === 'RegExp') return `re_new(${args.join(', ')})`;
                if (ts.isIdentifier(node.expression) && /^[A-Z]/.test(clsRaw)) {
                    noteIdentUse(clsRaw);
                    return `${clsRaw}::new(${args.join(', ')})`;
                }
                return `js_new(${liftExpr(node.expression)}${args.length ? ', ' + args.join(', ') : ''})`;
            }
            case ts.SyntaxKind.RegularExpressionLiteral: {
                const raw = node.getText(sf);
                return `re${escapeMimasStr(raw)}`;
            }
            case ts.SyntaxKind.AwaitExpression:
                return `(await ${liftExpr(node.expression)})`;
            case ts.SyntaxKind.TaggedTemplateExpression: {
                const tag = liftExpr(node.tag);
                if (ts.isNoSubstitutionTemplateLiteral(node.template)) {
                    const raw = node.template.rawText ?? node.template.text;
                    return `js_tagged(${tag}, [${escapeMimasStr(raw)}])`;
                }
                const strs = [escapeMimasStr(node.template.head.rawText ?? node.template.head.text)];
                const vals = [];
                for (const sp of node.template.templateSpans) {
                    vals.push(liftExpr(sp.expression));
                    strs.push(escapeMimasStr(sp.literal.rawText ?? sp.literal.text));
                }
                return `js_tagged(${tag}, [${strs.join(', ')}]${vals.length ? ', ' + vals.join(', ') : ''})`;
            }
            case ts.SyntaxKind.ClassExpression: {
                const cname = node.name ? node.name.text : hoistName('AnonClass');
                const clsBlocks = liftClass(node, cname, false);
                ctx.hoisted.push(...clsBlocks);
                return cname;
            }
            case ts.SyntaxKind.FunctionExpression:
            case ts.SyntaxKind.ArrowFunction: {
                return withFunctionBoundary(() => {
                    const { params: ps, prelude } = liftParamList(node.parameters, false);
                    let clo;
                    if (ts.isBlock(node.body)) {
                        const body = [...prelude, ...node.body.statements.flatMap((s) => liftStmt(s))].join('\n');
                        clo = `|${ps.join(', ')}| {\n${indentStr(body, 4)}\n}`;
                    } else if (prelude.length > 0) {
                        const body = [...prelude, `return ${liftExpr(node.body)};`].join('\n');
                        clo = `|${ps.join(', ')}| {\n${indentStr(body, 4)}\n}`;
                    } else {
                        const bodyTy = exprType(node.body);
                        const returnsPromise = bodyTy?.symbol?.getName() === 'Promise';
                        const bodyExpr = liftExpr(node.body);
                        // An expression-bodied arrow calling an `async fn() -> ()` returns
                        // `Promise<void>`; use an explicit block return so tsgen never
                        // wraps the call in `void ...` and drops the Promise.
                        if (returnsPromise && ts.isCallExpression(node.body)) {
                            clo = `|${ps.join(', ')}| {\n    return ${bodyExpr};\n}`;
                        } else {
                            clo = `|${ps.join(', ')}| ${bodyExpr}`;
                        }
                    }
                    if (node.type && ts.isTypePredicateNode(node.type)) {
                        clo = `js_pred(${clo}, ${escapeMimasStr(flattenRawType(node.type.getText(sf)))})`;
                    }
                    return isAsync(node) ? `async ${clo}` : clo;
                });
            }
            default:
                warn(node, `expr ${ts.SyntaxKind[node.kind]}`);
                return 'null';
        }
    }

    function liftAssignTarget(node) {
        let cur = node;
        while (ts.isParenthesizedExpression(cur)) {
            cur = cur.expression;
        }
        if (ts.isElementAccessExpression(cur)) {
            return `${liftAssignTarget(cur.expression)}[${liftExpr(cur.argumentExpression)}]`;
        }
        if (ts.isPropertyAccessExpression(cur) && !cur.questionDotToken && !MIMAS_DOT_KEYWORDS.has(cur.name.text)) {
            return `${liftAssignTarget(cur.expression)}.${cur.name.text}`;
        }
        return liftExpr(cur);
    }

    function liftBlock(block) {
        const lines = [];
        // Emit nested function declarations in place unless referenced by an earlier statement.
        // If referenced earlier, declare `let fn: JsAny = null;` at top and assign in place so
        // earlier `let`/`const` bindings captured by the function are already in scope!
        const forwardDecls = new Set();
        const stmts = block.statements;
        for (let i = 0; i < stmts.length; i++) {
            const st = stmts[i];
            if (ts.isFunctionDeclaration(st) && st.name && st.body) {
                const rawName = st.name.text;
                const re = new RegExp(`\\b${rawName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}\\b`);
                for (let j = 0; j < i; j++) {
                    if (re.test(stmts[j].getText(sf))) {
                        forwardDecls.add(rawName);
                        break;
                    }
                }
            }
        }
        for (const fnName of forwardDecls) {
            lines.push(`let ${safeIdent(fnName)}: JsAny = null;`);
        }
        for (const st of stmts) {
            if (ts.isFunctionDeclaration(st) && st.name && st.body && forwardDecls.has(st.name.text)) {
                const fnName = safeIdent(st.name.text);
                const { params: ps, prelude } = liftParamList(st.parameters, false);
                const rawBody = liftBlock(st.body);
                const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
                const clo = `|${ps.join(', ')}| {\n${indentStr(body, 4)}\n}`;
                lines.push(`${fnName} = ${isAsync(st) ? `async ${clo}` : clo};`);
                continue;
            }
            lines.push(...liftStmt(st));
        }
        return lines.join('\n');
    }

    function liftParamList(parameters, requireTypes = true) {
        const params = [];
        const prelude = [];
        for (const p of parameters) {
            let pt = p.type ? liftType(p.type, ts.isIdentifier(p.name) ? p.name.text : 'Param') : null;
            if (!pt) {
                const rawT = exprType(p);
                const needsType =
                    requireTypes ||
                    Boolean(p.initializer) ||
                    (p.parent && (ts.isFunctionDeclaration(p.parent) || ts.isMethodDeclaration(p.parent)));
                if (needsType) {
                    pt = tsTypeToNina(checker, rawT, 0, ctx);
                } else if (!rawT || (rawT.flags & ts.TypeFlags.Any)) {
                    // Only annotate unannotated closure params when TS couldn't contextually type them
                    pt = 'JsAny';
                }
            }
            const isRest = Boolean(p.dotDotDotToken);
            if (!requireTypes && pt && pt.includes(' | ')) {
                // Mimas closures are delimited by `|...|`; hoist union param types to a named alias
                pt = p.type ? hoistRawType(p.type.getText(sf), 'Param') : hoistRawType(pt.replace(/\bstr\b/g, 'string').replace(/\bfloat\b/g, 'number').replace(/\bbool\b/g, 'boolean').replace(/\bUndef\b/g, 'undefined'), 'Param');
            }
            const defVal = !isRest && p.initializer ? liftExpr(p.initializer, pt) : null;
            const def = defVal ? ` = ${defVal}` : '';
            if (p.questionToken && pt && !p.initializer && !isRest) {
                if (pt.endsWith('?')) pt = pt.slice(0, -1);
            }
            if (ts.isIdentifier(p.name)) {
                const pn = safeIdent(p.name.text);
                if (isRest) {
                    params.push(pt ? `...${pn}: ${pt}` : `...${pn}`);
                } else if (defVal && !requireTypes) {
                    // Mimas closures (`|...|`) do not allow `= default` syntax;
                    // lower to an optional parameter + prelude default binding.
                    const rawPn = tmpName('__dp');
                    params.push(pt ? `${rawPn}?: ${pt}` : `${rawPn}?`);
                    prelude.push(pt ? `let ${pn}: ${pt} = (if (${rawPn} == undefined) { ${defVal} } else { ${rawPn} });` : `let ${pn} = (if (${rawPn} == undefined) { ${defVal} } else { ${rawPn} });`);
                } else if (defVal) {
                    params.push(pt ? `${pn}: ${pt} = ${defVal}` : `${pn} = ${defVal}`);
                } else if (p.questionToken) {
                    params.push(pt ? `${pn}?: ${pt}` : `${pn}?`);
                } else {
                    params.push(pt ? `${pn}: ${pt}` : pn);
                }
            } else if (ts.isArrayBindingPattern(p.name)) {
                if (defVal && !requireTypes) {
                    const rawPn = tmpName('__dp');
                    const pn = tmpName('__pa');
                    params.push(`${rawPn}?: ${pt || 'JsAny'}`);
                    prelude.push(`let ${pn} = (if (${rawPn} == undefined) { ${defVal} } else { ${rawPn} });`);
                    prelude.push(...liftArrayBinding(p.name, pn));
                } else {
                    const pn = tmpName('__pa');
                    params.push(`${pn}${p.questionToken && !defVal ? '?' : ''}: ${pt || 'JsAny'}${def}`);
                    prelude.push(...liftArrayBinding(p.name, pn));
                }
            } else if (ts.isObjectBindingPattern(p.name)) {
                if (defVal && !requireTypes) {
                    const rawPn = tmpName('__dp');
                    const pn = tmpName('__po');
                    params.push(`${rawPn}?: ${pt || 'JsAny'}`);
                    prelude.push(`let ${pn} = (if (${rawPn} == undefined) { ${defVal} } else { ${rawPn} });`);
                    prelude.push(...liftObjectBinding(p.name, pn));
                } else {
                    const pn = tmpName('__po');
                    params.push(`${pn}${p.questionToken && !defVal ? '?' : ''}: ${pt || 'JsAny'}${def}`);
                    prelude.push(...liftObjectBinding(p.name, pn));
                }
            } else {
                const pn = tmpName('__px');
                params.push(`${pn}${p.questionToken && !defVal ? '?' : ''}: ${pt || 'JsAny'}${requireTypes ? def : ''}`);
            }
        }
        return { params, prelude };
    }

    function liftArrayBinding(pat, srcExpr) {
        const isFlat =
            pat.elements.length >= 2 &&
            pat.elements.every((e) => ts.isOmittedExpression(e) || (ts.isIdentifier(e.name) && !e.initializer && !e.dotDotDotToken));
        if (isFlat) {
            const names = pat.elements.map((e) => (ts.isOmittedExpression(e) ? '_' : safeIdent(e.name.getText(sf))));
            return [`let (${names.join(', ')}) = ${srcExpr};`];
        }
        const tmp = tmpName('__a');
        const out = [`let ${tmp} = ${srcExpr};`];
        pat.elements.forEach((el, idx) => {
            if (ts.isOmittedExpression(el)) return;
            const acc = el.dotDotDotToken ? `${tmp}.slice(${idx})` : `js_at(${tmp}, ${idx})`;
            const rhs = el.initializer ? `(${acc} ?? ${liftExpr(el.initializer)})` : acc;
            if (ts.isIdentifier(el.name)) {
                out.push(`let ${safeIdent(el.name.text)} = ${rhs};`);
            } else if (ts.isArrayBindingPattern(el.name)) {
                out.push(...liftArrayBinding(el.name, rhs));
            } else if (ts.isObjectBindingPattern(el.name)) {
                out.push(...liftObjectBinding(el.name, rhs));
            }
        });
        return out;
    }

    function liftObjectBinding(pat, srcExpr) {
        const tmp = tmpName('__d');
        const out = [`let ${tmp} = ${srcExpr};`];
        const takenProps = [];
        let restName = null;
        for (const el of pat.elements) {
            if (el.dotDotDotToken) {
                restName = safeIdent(el.name.getText(sf));
                continue;
            }
            const prop = el.propertyName
                ? (ts.isIdentifier(el.propertyName) ? el.propertyName.text : el.propertyName.getText(sf))
                : el.name.getText(sf);
            takenProps.push(prop);
            const acc = MIMAS_DOT_KEYWORDS.has(prop) ? `js_prop(${tmp}, ${escapeMimasStr(prop)})` : `${tmp}.${prop}`;
            const rhs = el.initializer ? `(${acc} ?? ${liftExpr(el.initializer)})` : acc;
            if (ts.isIdentifier(el.name)) {
                out.push(`let ${safeIdent(el.name.text)} = ${rhs};`);
            } else if (ts.isObjectBindingPattern(el.name)) {
                out.push(...liftObjectBinding(el.name, rhs));
            } else if (ts.isArrayBindingPattern(el.name)) {
                out.push(...liftArrayBinding(el.name, rhs));
            }
        }
        if (restName) {
            const keysArr = `[${takenProps.map(escapeMimasStr).join(', ')}]`;
            out.push(`let ${restName} = js_omit(${tmp}, ${keysArr});`);
        }
        return out;
    }

    function liftStmt(st) {
        if (ts.isEmptyStatement(st)) return [];
        if (ts.isBlock(st)) {
            return [`{\n${indentStr(liftBlock(st), 4)}\n}`];
        }
        if (ts.isInterfaceDeclaration(st)) {
            if (ctx.localTypes.has(st.name.text)) return [];
            const tps = (st.typeParameters || []).map((t) => t.name.text);
            withTypeParams(tps, () => ctx.hoisted.push(buildStruct(st.name.text, st.members, false, tps)));
            return [];
        }
        if (ts.isClassDeclaration(st)) {
            const cname = st.name ? st.name.text : hoistName('LocalClass');
            ctx.hoisted.push(...liftClass(st, cname, false));
            return [];
        }
        if (ts.isFunctionDeclaration(st) && st.name && st.body) {
            const fnName = safeIdent(st.name.text);
            return withFunctionBoundary(() => {
                const { params: ps, prelude } = liftParamList(st.parameters, false);
                const rawBody = liftBlock(st.body);
                const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
                const clo = `|${ps.join(', ')}| {\n${indentStr(body, 4)}\n}`;
                return [`let ${fnName} = ${isAsync(st) ? `async ${clo}` : clo};`];
            });
        }
        if (ts.isTypeAliasDeclaration(st)) {
            const name = st.name.text;
            if (ctx.localTypes.has(name)) return [];
            ctx.localTypes.add(name);
            const rhs = liftType(st.type, name);
            ctx.hoisted.push(`#[ts(private)]\ntype ${name} = ${rhs};`);
            return [];
        }
        if (ts.isVariableStatement(st)) {
            const out = [];
            for (const d of st.declarationList.declarations) {
                let ty = d.type ? liftType(d.type) : null;
                let val;
                if (d.initializer) {
                    val = liftExpr(d.initializer, ty);
                } else {
                    val = ty ? 'js_as(undefined, "any")' : 'undefined';
                }
                if (ts.isArrayBindingPattern(d.name)) {
                    out.push(...liftArrayBinding(d.name, val));
                } else if (ts.isObjectBindingPattern(d.name)) {
                    out.push(...liftObjectBinding(d.name, val));
                } else if (ts.isIdentifier(d.name)) {
                    const n = safeIdent(d.name.text);
                    const isPrimLit =
                        d.initializer &&
                        (ts.isStringLiteral(d.initializer) ||
                            ts.isNoSubstitutionTemplateLiteral(d.initializer) ||
                            ts.isNumericLiteral(d.initializer) ||
                            d.initializer.kind === ts.SyntaxKind.TrueKeyword ||
                            d.initializer.kind === ts.SyntaxKind.FalseKeyword);
                    if (!ty && d.initializer && !isPrimLit) {
                        if (d.initializer.kind === ts.SyntaxKind.NullKeyword) {
                            ty = 'JsAny';
                        } else if (ts.isObjectLiteralExpression(d.initializer) && d.initializer.properties.length === 0) {
                            ty = '{JsAny}';
                        } else if (ts.isArrayLiteralExpression(d.initializer) && d.initializer.elements.length === 0) {
                            const inferred = tsTypeToNina(checker, exprType(d.name), 0, ctx);
                            ty = inferred.startsWith('[') ? inferred : '[JsAny]';
                        } else {
                            const inferred = tsTypeToNina(checker, exprType(d.name), 0, ctx);
                            if (inferred.startsWith('Map<') || inferred.startsWith('Set<')) {
                                ty = inferred;
                            }
                        }
                    }
                    out.push(`let ${n}${ty ? `: ${ty}` : ''} = ${val};`);
                } else {
                    warn(d, 'unsupported destructuring let');
                }
            }
            return out;
        }
        if (ts.isReturnStatement(st)) {
            return [st.expression ? `return ${liftExpr(st.expression)};` : 'return;'];
        }
        if (ts.isIfStatement(st)) {
            const c = liftExpr(st.expression);
            const thenBody = ts.isBlock(st.thenStatement) ? liftBlock(st.thenStatement) : liftStmt(st.thenStatement).join('\n');
            if (!st.elseStatement) return [`if ${c} {\n${indentStr(thenBody, 4)}\n}`];
            if (ts.isIfStatement(st.elseStatement)) {
                const rest = liftStmt(st.elseStatement).join('\n');
                return [`if ${c} {\n${indentStr(thenBody, 4)}\n} else ${rest}`];
            }
            const elseBody = ts.isBlock(st.elseStatement) ? liftBlock(st.elseStatement) : liftStmt(st.elseStatement).join('\n');
            return [`if ${c} {\n${indentStr(thenBody, 4)}\n} else {\n${indentStr(elseBody, 4)}\n}`];
        }
        if (ts.isTryStatement(st)) {
            const tryBody = liftBlock(st.tryBlock);
            let inner;
            if (st.catchClause) {
                const catchVar = st.catchClause.variableDeclaration
                    ? safeIdent(st.catchClause.variableDeclaration.name.getText(sf))
                    : '_err';
                const catchBody = liftBlock(st.catchClause.block);
                inner = `({\n${indentStr(tryBody, 4)}\n}) absolve |${catchVar}| {\n${indentStr(catchBody, 4)}\n}`;
            } else {
                inner = tryBody;
            }
            if (st.finallyBlock) {
                const finBody = liftBlock(st.finallyBlock);
                return [`js_finally(|| {\n${indentStr(inner, 4)}\n}, || {\n${indentStr(finBody, 4)}\n});`];
            }
            return [inner];
        }
        if (ts.isSwitchStatement(st)) {
            // Strip unlabeled `break;` statements targeting this switch, including inside
            // block cases (`case 'a': { ...; break; }`) and early-exit branches
            // (`if (cond) { ...; break; } rest...` -> `if (cond) { ... } else { rest... }`).
            const isUnlabeledBreak = (s) => ts.isBreakStatement(s) && !s.label;
            const stmtListEndsWithBreak = (stmts) => {
                if (!stmts || stmts.length === 0) return false;
                const last = stmts[stmts.length - 1];
                if (isUnlabeledBreak(last)) return true;
                if (ts.isBlock(last)) return stmtListEndsWithBreak(last.statements);
                return false;
            };
            const branchEndsWithBreak = (branch) => {
                if (!branch) return false;
                if (isUnlabeledBreak(branch)) return true;
                if (ts.isBlock(branch)) return stmtListEndsWithBreak(branch.statements);
                return false;
            };
            const hasSwitchTargetingBreak = (node) => {
                if (!node) return false;
                if (isUnlabeledBreak(node)) return true;
                if (
                    ts.isForStatement(node) ||
                    ts.isForOfStatement(node) ||
                    ts.isForInStatement(node) ||
                    ts.isWhileStatement(node) ||
                    ts.isDoStatement(node) ||
                    ts.isSwitchStatement(node) ||
                    ts.isFunctionLike(node) ||
                    ts.isClassLike(node)
                ) {
                    return false;
                }
                let found = false;
                ts.forEachChild(node, (ch) => {
                    if (!found && hasSwitchTargetingBreak(ch)) found = true;
                });
                return found;
            };
            const liftSwitchSeq = (stmts) => {
                // Unwrap a single wrapping block (`case X: { ...; break; }`)
                let list = [...stmts];
                if (list.length === 1 && ts.isBlock(list[0])) {
                    list = [...list[0].statements];
                }
                // Drop trailing unlabeled break(s)
                while (list.length > 0 && isUnlabeledBreak(list[list.length - 1])) {
                    list.pop();
                }
                const out = [];
                for (let i = 0; i < list.length; i++) {
                    const s = list[i];
                    if (isUnlabeledBreak(s)) {
                        // Everything after an unconditional switch break is unreachable
                        break;
                    }
                    if (ts.isIfStatement(s) && hasSwitchTargetingBreak(s)) {
                        const c = liftExpr(s.expression);
                        const thenBrk = branchEndsWithBreak(s.thenStatement);
                        const elseBrk = branchEndsWithBreak(s.elseStatement);
                        const thenSeq = ts.isBlock(s.thenStatement) ? [...s.thenStatement.statements] : [s.thenStatement];
                        const elseSeq = s.elseStatement
                            ? (ts.isBlock(s.elseStatement) ? [...s.elseStatement.statements] : [s.elseStatement])
                            : null;
                        const rest = list.slice(i + 1);
                        if (thenBrk && !elseSeq && rest.length > 0) {
                            const thenBody = liftSwitchSeq(thenSeq).join('\n');
                            const restBody = liftSwitchSeq(rest).join('\n');
                            out.push(`if ${c} {\n${indentStr(thenBody, 4)}\n} else {\n${indentStr(restBody, 4)}\n}`);
                            break;
                        }
                        if (thenBrk && elseBrk) {
                            const thenBody = liftSwitchSeq(thenSeq).join('\n');
                            const elseBody = liftSwitchSeq(elseSeq).join('\n');
                            out.push(`if ${c} {\n${indentStr(thenBody, 4)}\n} else {\n${indentStr(elseBody, 4)}\n}`);
                            break;
                        }
                        if (thenBrk && elseSeq && !elseBrk && rest.length > 0) {
                            const thenBody = liftSwitchSeq(thenSeq).join('\n');
                            const elseAndRest = liftSwitchSeq([...elseSeq, ...rest]).join('\n');
                            out.push(`if ${c} {\n${indentStr(thenBody, 4)}\n} else {\n${indentStr(elseAndRest, 4)}\n}`);
                            break;
                        }
                        if (!thenBrk && elseBrk && rest.length > 0) {
                            const thenAndRest = liftSwitchSeq([...thenSeq, ...rest]).join('\n');
                            const elseBody = liftSwitchSeq(elseSeq).join('\n');
                            out.push(`if ${c} {\n${indentStr(thenAndRest, 4)}\n} else {\n${indentStr(elseBody, 4)}\n}`);
                            break;
                        }
                        // At tail (rest.length === 0): simply strip breaks inside both branches
                        const thenBody = liftSwitchSeq(thenSeq).join('\n');
                        if (!elseSeq) {
                            out.push(`if ${c} {\n${indentStr(thenBody, 4)}\n}`);
                        } else {
                            const elseBody = liftSwitchSeq(elseSeq).join('\n');
                            out.push(`if ${c} {\n${indentStr(thenBody, 4)}\n} else {\n${indentStr(elseBody, 4)}\n}`);
                        }
                        continue;
                    }
                    if (ts.isBlock(s) && hasSwitchTargetingBreak(s)) {
                        const inner = liftSwitchSeq([...s.statements]).join('\n');
                        out.push(`{\n${indentStr(inner, 4)}\n}`);
                        if (stmtListEndsWithBreak(s.statements)) break;
                        continue;
                    }
                    out.push(...liftStmt(s));
                }
                return out;
            };

            const pre = [];
            let subj;
            if (isSimpleSwitchSubject(st.expression)) {
                subj = liftExpr(st.expression);
            } else {
                subj = tmpName('__sw');
                pre.push(`let ${subj} = ${liftExpr(st.expression)};`);
            }
            const parts = [];
            let pending = [];
            for (const cl of st.caseBlock.clauses) {
                if (ts.isCaseClause(cl)) {
                    pending.push(`${subj} == ${liftExpr(cl.expression)}`);
                    if (cl.statements.length === 0) continue; // fallthrough
                    const body = liftSwitchSeq(cl.statements).join('\n');
                    const cond = pending.join(' or ');
                    pending = [];
                    parts.push({ cond, body });
                } else {
                    const body = liftSwitchSeq(cl.statements).join('\n');
                    if (pending.length > 0) {
                        // Case(s) falling straight into default: default subsumes them
                        pending = [];
                    }
                    parts.push({ cond: null, body });
                }
            }
            if (parts.length === 0) return pre;
            let acc = '';
            for (let i = 0; i < parts.length; i++) {
                const p = parts[i];
                if (p.cond === null) {
                    acc += i === 0 ? p.body : ` else {\n${indentStr(p.body, 4)}\n}`;
                } else {
                    const kw = i === 0 ? 'if' : ' else if';
                    acc += `${kw} ${p.cond} {\n${indentStr(p.body, 4)}\n}`;
                }
            }
            return [...pre, acc];
        }
        if (ts.isForStatement(st)) {
            if (
                st.initializer &&
                ts.isVariableDeclarationList(st.initializer) &&
                st.initializer.declarations.length === 1 &&
                st.condition &&
                ts.isBinaryExpression(st.condition) &&
                (st.condition.operatorToken.kind === ts.SyntaxKind.LessThanToken ||
                    st.condition.operatorToken.kind === ts.SyntaxKind.LessThanEqualsToken) &&
                st.incrementor &&
                (ts.isPostfixUnaryExpression(st.incrementor) || ts.isPrefixUnaryExpression(st.incrementor)) &&
                st.incrementor.operator === ts.SyntaxKind.PlusPlusToken
            ) {
                const decl = st.initializer.declarations[0];
                const condMatchesVar = ts.isIdentifier(decl.name) && ts.isIdentifier(st.condition.left) && st.condition.left.text === decl.name.text;
                const incMatchesVar = ts.isIdentifier(decl.name) && ts.isIdentifier(st.incrementor.operand) && st.incrementor.operand.text === decl.name.text;
                if (condMatchesVar && incMatchesVar && decl.initializer && !isLowPrecForRangeEnd(st.condition.right)) {
                    const vn = safeIdent(decl.name.text);
                    const start = liftExpr(decl.initializer);
                    const end = liftExpr(st.condition.right);
                    const dots = st.condition.operatorToken.kind === ts.SyntaxKind.LessThanEqualsToken ? '..=' : '..';
                    const body = withContinue(null, () =>
                        ts.isBlock(st.statement) ? liftBlock(st.statement) : liftStmt(st.statement).join('\n'),
                    );
                    return [`for ${vn} in ${start}${dots}${end} {\n${indentStr(body, 4)}\n}`];
                }
            }
            const out = [];
            if (st.initializer) {
                if (ts.isVariableDeclarationList(st.initializer)) {
                    for (const d of st.initializer.declarations) {
                        const ty = d.type ? liftType(d.type) : null;
                        const val = d.initializer ? liftExpr(d.initializer, ty) : 'null';
                        out.push(`let ${safeIdent(d.name.getText(sf))}${ty ? `: ${ty}` : ''} = ${val};`);
                    }
                } else {
                    out.push(`${liftExpr(st.initializer)};`);
                }
            }
            const cond = st.condition ? liftExpr(st.condition) : 'true';
            const incLines = st.incrementor ? liftStmt(ts.factory.createExpressionStatement(st.incrementor)) : null;
            let body = withContinue(incLines, () =>
                ts.isBlock(st.statement) ? liftBlock(st.statement) : liftStmt(st.statement).join('\n'),
            );
            if (incLines && incLines.length > 0) {
                const inc = incLines.join('\n');
                body = body ? `${body}\n${inc}` : inc;
            }
            out.push(`while ${cond} {\n${indentStr(body, 4)}\n}`);
            return [`{\n${indentStr(out.join('\n'), 4)}\n}`];
        }
        if (ts.isForOfStatement(st)) {
            let bind = '_';
            let prelude = [];
            if (ts.isVariableDeclarationList(st.initializer) && st.initializer.declarations.length === 1) {
                const n = st.initializer.declarations[0].name;
                if (ts.isArrayBindingPattern(n)) {
                    const isFlat =
                        n.elements.length >= 2 &&
                        n.elements.every((e) => ts.isOmittedExpression(e) || (ts.isIdentifier(e.name) && !e.initializer && !e.dotDotDotToken));
                    if (isFlat) {
                        bind = `(${n.elements.map((e) => (ts.isOmittedExpression(e) ? '_' : safeIdent(e.name.getText(sf)))).join(', ')})`;
                    } else {
                        bind = tmpName('__it');
                        prelude = liftArrayBinding(n, bind);
                    }
                } else if (ts.isObjectBindingPattern(n)) {
                    bind = tmpName('__it');
                    prelude = liftObjectBinding(n, bind);
                } else {
                    bind = safeIdent(n.getText(sf));
                }
            }
            const iter = liftExpr(st.expression);
            const rawBody = withContinue(null, () =>
                ts.isBlock(st.statement) ? liftBlock(st.statement) : liftStmt(st.statement).join('\n'),
            );
            const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
            return [`for ${bind} in ${iter} {\n${indentStr(body, 4)}\n}`];
        }
        if (ts.isForInStatement(st)) {
            let bind = '_';
            if (ts.isVariableDeclarationList(st.initializer) && st.initializer.declarations.length === 1) {
                bind = safeIdent(st.initializer.declarations[0].name.getText(sf));
            }
            const iter = `obj_keys(${liftExpr(st.expression)})`;
            const body = withContinue(null, () =>
                ts.isBlock(st.statement) ? liftBlock(st.statement) : liftStmt(st.statement).join('\n'),
            );
            return [`for ${bind} in ${iter} {\n${indentStr(body, 4)}\n}`];
        }
        if (ts.isWhileStatement(st)) {
            // Recognize `while ((m = expr) !== null)` / `while ((m = expr))`
            let cond = st.expression;
            let assignExpr = null;
            let cmpNull = false;
            if (
                ts.isBinaryExpression(cond) &&
                (cond.operatorToken.kind === ts.SyntaxKind.ExclamationEqualsEqualsToken ||
                    cond.operatorToken.kind === ts.SyntaxKind.ExclamationEqualsToken) &&
                cond.right.kind === ts.SyntaxKind.NullKeyword
            ) {
                let inner = cond.left;
                while (ts.isParenthesizedExpression(inner)) inner = inner.expression;
                if (ts.isBinaryExpression(inner) && inner.operatorToken.kind === ts.SyntaxKind.EqualsToken) {
                    assignExpr = inner;
                    cmpNull = true;
                }
            } else {
                let inner = cond;
                while (ts.isParenthesizedExpression(inner)) inner = inner.expression;
                if (ts.isBinaryExpression(inner) && inner.operatorToken.kind === ts.SyntaxKind.EqualsToken) {
                    assignExpr = inner;
                }
            }
            if (assignExpr) {
                const lhs = liftExpr(assignExpr.left);
                const rhs = liftExpr(assignExpr.right);
                const check = cmpNull ? `if ${lhs} == null { break; }` : `if (not ${lhs}) { break; }`;
                const body = withContinue(null, () =>
                    ts.isBlock(st.statement) ? liftBlock(st.statement) : liftStmt(st.statement).join('\n'),
                );
                return [`loop {\n${indentStr(`${lhs} = ${rhs};\n${check}\n${body}`, 4)}\n}`];
            }
            const c = liftExpr(st.expression);
            const body = withContinue(null, () =>
                ts.isBlock(st.statement) ? liftBlock(st.statement) : liftStmt(st.statement).join('\n'),
            );
            return [`while ${c} {\n${indentStr(body, 4)}\n}`];
        }
        if (ts.isDoStatement(st)) {
            const c = liftExpr(st.expression);
            const guard = `if (not ${c}) { break; }`;
            const body = withContinue([guard], () =>
                ts.isBlock(st.statement) ? liftBlock(st.statement) : liftStmt(st.statement).join('\n'),
            );
            return [`loop {\n${indentStr(`${body}\n${guard}`, 4)}\n}`];
        }
        if (ts.isBreakStatement(st)) {
            if (st.label) warn(st, `labeled break ${st.label.text}`);
            return ['break;'];
        }
        if (ts.isContinueStatement(st)) {
            if (st.label) warn(st, `labeled continue ${st.label.text}`);
            if (!st.label && ctx.onContinue && ctx.onContinue.length > 0) {
                return [...ctx.onContinue, 'continue;'];
            }
            return ['continue;'];
        }
        if (ts.isThrowStatement(st)) return [`raise ${liftExpr(st.expression)};`];
        if (ts.isExpressionStatement(st)) {
            const e = st.expression;
            if (ts.isVoidExpression(e)) {
                return [`let _ = ${liftExpr(e.expression)};`];
            }
            if (ts.isBinaryExpression(e)) {
                const op = e.operatorToken.kind;
                if (op === ts.SyntaxKind.QuestionQuestionEqualsToken) {
                    const lhs = liftAssignTarget(e.left);
                    return [`if ${lhs} == null {\n    ${lhs} = ${liftExpr(e.right)};\n}`];
                }
                if (op === ts.SyntaxKind.BarBarEqualsToken) {
                    const lhs = liftAssignTarget(e.left);
                    return [`if (not ${lhs}) {\n    ${lhs} = ${liftExpr(e.right)};\n}`];
                }
                if (op === ts.SyntaxKind.AmpersandAmpersandEqualsToken) {
                    const lhs = liftAssignTarget(e.left);
                    return [`if ${lhs} {\n    ${lhs} = ${liftExpr(e.right)};\n}`];
                }
                const aMap = {
                    [ts.SyntaxKind.EqualsToken]: '=',
                    [ts.SyntaxKind.PlusEqualsToken]: '+=',
                    [ts.SyntaxKind.MinusEqualsToken]: '-=',
                    [ts.SyntaxKind.AsteriskEqualsToken]: '*=',
                    [ts.SyntaxKind.SlashEqualsToken]: '/=',
                };
                if (aMap[op]) {
                    if (op === ts.SyntaxKind.EqualsToken && ts.isArrayLiteralExpression(e.left)) {
                        const tmp = tmpName('__da');
                        const out = [`let ${tmp} = ${liftExpr(e.right)};`];
                        e.left.elements.forEach((el, idx) => {
                            if (ts.isOmittedExpression(el)) return;
                            if (ts.isSpreadElement(el)) {
                                out.push(`${liftAssignTarget(el.expression)} = ${tmp}.slice(${idx});`);
                            } else {
                                out.push(`${liftAssignTarget(el)} = js_at(${tmp}, ${idx});`);
                            }
                        });
                        return out;
                    }
                    if (op === ts.SyntaxKind.EqualsToken && ts.isObjectLiteralExpression(e.left)) {
                        const tmp = tmpName('__do');
                        const out = [`let ${tmp} = ${liftExpr(e.right)};`];
                        for (const prop of e.left.properties) {
                            if (ts.isShorthandPropertyAssignment(prop)) {
                                const k = prop.name.text;
                                const acc = MIMAS_DOT_KEYWORDS.has(k) ? `js_prop(${tmp}, ${escapeMimasStr(k)})` : `${tmp}.${k}`;
                                out.push(`${safeIdent(k)} = ${acc};`);
                            } else if (ts.isPropertyAssignment(prop)) {
                                const k = ts.isIdentifier(prop.name) ? prop.name.text : prop.name.getText(sf);
                                const acc = MIMAS_DOT_KEYWORDS.has(k) ? `js_prop(${tmp}, ${escapeMimasStr(k)})` : `${tmp}.${k}`;
                                out.push(`${liftAssignTarget(prop.initializer)} = ${acc};`);
                            }
                        }
                        return out;
                    }
                    if (ts.isPropertyAccessExpression(e.left) && MIMAS_DOT_KEYWORDS.has(e.left.name.text)) {
                        const obj = liftExpr(e.left.expression);
                        const prop = escapeMimasStr(e.left.name.text);
                        const rhs = liftExpr(e.right);
                        if (op === ts.SyntaxKind.EqualsToken) return [`let _ = js_set_prop(${obj}, ${prop}, ${rhs});`];
                        const bin = aMap[op].slice(0, -1);
                        return [`let _ = js_set_prop(${obj}, ${prop}, (js_prop(${obj}, ${prop}) ${bin} ${rhs}));`];
                    }
                    if (ts.isElementAccessExpression(e.left) && op === ts.SyntaxKind.EqualsToken && !ts.isStringLiteral(e.left.argumentExpression)) {
                        const tgtT = exprType(e.left.expression);
                        const idxT = exprType(e.left.argumentExpression);
                        if (!tsTypeIsArray(checker, tgtT) && !isTypedArrayType(tgtT) && (tsTypeIsString(checker, idxT) || !tsTypeIsNumber(checker, idxT))) {
                            return [`let _ = js_set_prop(${liftExpr(e.left.expression)}, ${liftExpr(e.left.argumentExpression)}, ${liftExpr(e.right)});`];
                        }
                    }
                    const lhs = liftAssignTarget(e.left);
                    return [`${lhs} ${aMap[op]} ${liftExpr(e.right)};`];
                }
                const bitOp = {
                    [ts.SyntaxKind.PercentEqualsToken]: 'mod',
                    [ts.SyntaxKind.AmpersandEqualsToken]: '&',
                    [ts.SyntaxKind.BarEqualsToken]: '|',
                    [ts.SyntaxKind.CaretEqualsToken]: 'xor',
                    [ts.SyntaxKind.LessThanLessThanEqualsToken]: '<<',
                    [ts.SyntaxKind.GreaterThanGreaterThanEqualsToken]: '>>',
                }[op];
                if (bitOp) {
                    const lhs = liftAssignTarget(e.left);
                    return [`${lhs} = (${lhs} ${bitOp} ${liftExpr(e.right)});`];
                }
            }
            if (ts.isPostfixUnaryExpression(e) || ts.isPrefixUnaryExpression(e)) {
                const lhs = liftAssignTarget(e.operand);
                if (e.operator === ts.SyntaxKind.PlusPlusToken) return [`${lhs} += 1;`];
                if (e.operator === ts.SyntaxKind.MinusMinusToken) return [`${lhs} -= 1;`];
            }
            return [`${liftExpr(e)};`];
        }
        warn(st, `stmt ${ts.SyntaxKind[st.kind]}`);
        return [];
    }

    function indentStr(s, spaces) {
        if (!s) return '';
        const pad = ' '.repeat(spaces);
        return s.split('\n').map((l) => (l ? pad + l : '')).join('\n');
    }

    const outBlocks = [];
    const firstTok = sf.statements[0];
    if (firstTok) {
        const hdr = leadingComments(firstTok);
        if (hdr.length) outBlocks.push(hdr.join('\n'));
    }

    // Pass 0: collect locally declared names so ambient globals don't shadow them
    for (const st of sf.statements) {
        if (ts.isImportDeclaration(st) && st.importClause) {
            if (st.importClause.name) ctx.declaredNames.add(st.importClause.name.text);
            if (st.importClause.namedBindings && ts.isNamespaceImport(st.importClause.namedBindings)) {
                ctx.declaredNames.add(st.importClause.namedBindings.name.text);
            }
            if (st.importClause.namedBindings && ts.isNamedImports(st.importClause.namedBindings)) {
                for (const el of st.importClause.namedBindings.elements) ctx.declaredNames.add(el.name.text);
            }
        } else if (ts.isInterfaceDeclaration(st) || ts.isTypeAliasDeclaration(st) || ts.isClassDeclaration(st) || ts.isFunctionDeclaration(st)) {
            if (st.name) ctx.declaredNames.add(st.name.text);
        } else if (ts.isVariableStatement(st)) {
            for (const d of st.declarationList.declarations) {
                if (ts.isIdentifier(d.name)) ctx.declaredNames.add(d.name.text);
            }
        }
    }

    // Pass 1: imports, interfaces, type aliases
    for (const st of sf.statements) {
        if (ts.isImportDeclaration(st) && ts.isStringLiteral(st.moduleSpecifier)) {
            const spec = st.moduleSpecifier.text;
            const ic = st.importClause;
            if (!ic) continue;
            if (ic.name) {
                const n = ic.name.text;
                const isRaw = spec.includes('?raw') || spec.includes('?url');
                const ty = isRaw ? 'str' : tsTypeToNina(checker, exprType(ic.name), 0, ctx);
                outBlocks.push(`#[ts(default_import, ${escapeMimasStr(spec)})]\nconst ${safeIdent(n)}: ${ty} = ${defaultStubValue(ty)};`);
            }
            if (ic.namedBindings && ts.isNamespaceImport(ic.namedBindings)) {
                const ns = ic.namedBindings.name.text;
                outBlocks.push(`#[ts(ns_import, ${escapeMimasStr(spec)})]\nconst ${safeIdent(ns)}: JsAny = null;`);
            }
            if (ic.namedBindings && ts.isNamedImports(ic.namedBindings)) {
                for (const el of ic.namedBindings.elements) {
                    const orig = el.propertyName ? el.propertyName.text : el.name.text;
                    const local = el.name.text;
                    const isTy = ic.isTypeOnly || el.isTypeOnly;
                    const camelLocal = toCamel(local);
                    let bindName = safeIdent(local);
                    if (!isTy && local.includes('_') && camelLocal !== local && ctx.declaredNames.has(camelLocal)) {
                        bindName = `imp${camelLocal[0].toUpperCase()}${camelLocal.slice(1)}`;
                        ctx.renamedImports.set(local, bindName);
                    }
                    const needAlias = orig !== bindName || orig.includes('_') || bindName !== local;
                    const aliasPart = needAlias ? `, ${escapeMimasStr(orig)}` : '';
                    if (isTy) {
                        ctx.structs.set(local, { fields: new Map() });
                        outBlocks.push(`#[ts(import, ${escapeMimasStr(spec)}${aliasPart})]\nstruct ${local} {}`);
                    } else {
                        const symTy = exprType(el.name);
                        const callSigs = symTy?.getCallSignatures?.() || [];
                        const ctorSigs = symTy?.getConstructSignatures?.() || [];
                        if (ctorSigs.length > 0) {
                            ctx.structs.set(local, { fields: new Map() });
                            outBlocks.push(`#[ts(import, ${escapeMimasStr(spec)}${aliasPart})]\n#[ts(class)]\nstruct ${local} {}`);
                        } else if (callSigs.length > 0) {
                            const sig = callSigs[0];
                            const ps = sig.parameters.map((p, idx) => {
                                const pTy = tsTypeToNina(checker, checker.getTypeOfSymbolAtLocation(p, el.name), 0, ctx);
                                return `_p${idx}: ${pTy}`;
                            });
                            const rTy = tsTypeToNina(checker, sig.getReturnType(), 0, ctx);
                            const body = rTy === '()' ? '{}' : `{ ${defaultStubValue(rTy)} }`;
                            outBlocks.push(`#[ts(import, ${escapeMimasStr(spec)}${aliasPart})]\nfn ${bindName}(${ps.join(', ')}) -> ${rTy} ${body}`);
                        } else {
                            const ty = tsTypeToNina(checker, symTy, 0, ctx);
                            outBlocks.push(`#[ts(import, ${escapeMimasStr(spec)}${aliasPart})]\nconst ${bindName}: ${ty} = ${defaultStubValue(ty)};`);
                        }
                    }
                }
            }
        } else if (ts.isInterfaceDeclaration(st)) {
            const tps = (st.typeParameters || []).map((t) => t.name.text);
            const extAttrs = [];
            if (st.heritageClauses) {
                for (const hc of st.heritageClauses) {
                    if (hc.token === ts.SyntaxKind.ExtendsKeyword && hc.types.length > 0) {
                        extAttrs.push(`#[ts(extends, ${escapeMimasStr(hc.types.map((t) => t.getText(sf)).join(', '))})]`);
                    }
                }
            }
            withTypeParams(tps, () => outBlocks.push(buildStruct(st.name.text, st.members, isExported(st), tps, extAttrs)));
        } else if (ts.isTypeAliasDeclaration(st)) {
            const name = st.name.text;
            const exp = isExported(st);
            const tps = (st.typeParameters || []).map((t) => t.name.text);
            const priv = exp ? '' : '#[ts(private)]\n';
            if (
                ts.isUnionTypeNode(st.type) &&
                st.type.types.every((t) => ts.isLiteralTypeNode(t) && ts.isStringLiteral(t.literal))
            ) {
                const lits = st.type.types.map((t) => t.literal.text);
                const style = detectCaseStyle(lits);
                if (style) {
                    const vmap = new Map();
                    const variants = [];
                    const used = new Set();
                    for (const lit of lits) {
                        let vn = toPascal(lit);
                        if (used.has(vn)) vn += 'V';
                        used.add(vn);
                        vmap.set(lit, vn);
                        variants.push(vn);
                    }
                    ctx.enums.set(name, { kind: 'string', variants: vmap });
                    outBlocks.push(`${priv}#[ts(string_union, ${style})]\nenum ${name} { ${variants.join(', ')} }`);
                    continue;
                }
            }
            const rawTypeText = st.type.getText(sf).trim();
            const needsRaw =
                ts.isIntersectionTypeNode(st.type) ||
                ts.isIndexedAccessTypeNode(st.type) ||
                ts.isTypeQueryNode(st.type) ||
                ts.isConditionalTypeNode(st.type) ||
                ts.isMappedTypeNode(st.type) ||
                (ts.isTypeOperatorNode(st.type) && st.type.operator === ts.SyntaxKind.KeyOfKeyword) ||
                (ts.isUnionTypeNode(st.type) && st.type.types.some((t) => ts.isTypeLiteralNode(t) || ts.isIntersectionTypeNode(t)));
            const tp = tps.length ? `<${tps.join(', ')}>` : '';
            if (needsRaw) {
                const flatRaw = flattenRawType(rawTypeText);
                outBlocks.push(`${priv}#[ts(raw_type, ${escapeMimasStr(flatRaw)})]\ntype ${name}${tp} = JsAny;`);
            } else {
                const rhs = withTypeParams(tps, () => liftType(st.type, name));
                outBlocks.push(`${priv}type ${name}${tp} = ${rhs};`);
            }
        }
    }

    function liftClass(st, name, exp) {
        const blocks = [];
        const tps = (st.typeParameters || []).map((t) => t.name.text);
        const extraAttrs = ['#[ts(class)]'];
        if (st.heritageClauses) {
            for (const hc of st.heritageClauses) {
                if (hc.token === ts.SyntaxKind.ExtendsKeyword && hc.types.length === 1) {
                    extraAttrs.push(`#[ts(extends, ${escapeMimasStr(hc.types[0].expression.getText(sf))})]`);
                }
            }
        }
        const propMembers = st.members.filter((m) => ts.isPropertyDeclaration(m));
        const extraFieldLines = [];
        const methodBlocks = [];
        withTypeParams(tps, () => {
            for (const m of propMembers) {
                const isStatic = Boolean(m.modifiers?.some((mod) => mod.kind === ts.SyntaxKind.StaticKeyword));
                if ((m.initializer || isStatic) && ts.isIdentifier(m.name)) {
                    const rawKey = m.name.text;
                    const ninaKey = MIMAS_DOT_KEYWORDS.has(rawKey) ? `${rawKey}_val` : rawKey;
                    const initExpr = m.initializer ? liftExpr(m.initializer) : 'js_uninit()';
                    const stAttr = isStatic ? '    #[ts(static)]\n' : '';
                    methodBlocks.push(`${stAttr}    #[ts(field_init, ${escapeMimasStr(rawKey)})]\n    fn __init_${ninaKey}() -> JsAny {\n        ${initExpr}\n    }`);
                }
            }
            for (const m of st.members) {
                if (ts.isConstructorDeclaration(m) && m.body) {
                    const ps = [];
                    const ctorPrelude = [];
                    for (const p of m.parameters) {
                        const pn = safeIdent(p.name.getText(sf));
                        let pt = p.type ? liftType(p.type, pn) : tsTypeToNina(checker, exprType(p), 0, ctx);
                        if (p.dotDotDotToken) {
                            ps.push(`...${pn}: ${pt}`);
                        } else if (p.initializer) {
                            ps.push(`${pn}: ${pt} = ${liftExpr(p.initializer, pt)}`);
                        } else if (p.questionToken) {
                            ps.push(`${pn}?: ${pt}`);
                        } else {
                            ps.push(`${pn}: ${pt}`);
                        }
                        const hasVis = p.modifiers?.some((mod) =>
                            [ts.SyntaxKind.PublicKeyword, ts.SyntaxKind.PrivateKeyword, ts.SyntaxKind.ProtectedKeyword, ts.SyntaxKind.ReadonlyKeyword].includes(mod.kind),
                        );
                        if (hasVis && ts.isIdentifier(p.name)) {
                            const rawF = p.name.text;
                            extraFieldLines.push(`    ${rawF}: ${pt},`);
                            ctorPrelude.push(`self.${rawF} = ${pn};`);
                        }
                    }
                    const rawStmts = m.body.statements.flatMap((s) => liftStmt(s));
                    // Put constructor parameter property assigns AFTER any leading `super(...)` call
                    const superIdx = rawStmts.findIndex((line) => line.trimStart().startsWith('super(') || line.trimStart().startsWith('super_val('));
                    let bodyLines;
                    if (superIdx >= 0) {
                        bodyLines = [...rawStmts.slice(0, superIdx + 1), ...ctorPrelude, ...rawStmts.slice(superIdx + 1)];
                    } else {
                        bodyLines = [...ctorPrelude, ...rawStmts];
                    }
                    const body = bodyLines.join('\n');
                    methodBlocks.push(`    #[ts(constructor)]\n    fn constructor(self${ps.length ? ', ' + ps.join(', ') : ''}) -> () {\n${indentStr(body, 8)}\n    }`);
                } else if (ts.isMethodDeclaration(m) && m.body && ts.isIdentifier(m.name)) {
                    const rawMn = m.name.text;
                    const mn = safeIdent(rawMn);
                    const attrs = [];
                    if (mn !== rawMn) attrs.push(`#[ts(rename, ${escapeMimasStr(rawMn)})]`);
                    const mAsync = isAsync(m);
                    const asyncKw = mAsync ? 'async ' : '';
                    if (m.modifiers?.some((mod) => mod.kind === ts.SyntaxKind.StaticKeyword)) attrs.push('#[ts(static)]');
                    if (m.modifiers?.some((mod) => mod.kind === ts.SyntaxKind.PrivateKeyword)) attrs.push('#[ts(private)]');
                    const mtps = (m.typeParameters || []).map((t) => t.name.text);
                    const mtp = mtps.length ? `<${mtps.join(', ')}>` : '';
                    withTypeParams(mtps, () => {
                        const { params: ps, prelude } = liftParamList(m.parameters, true);
                        const sigRet = checker.getSignatureFromDeclaration(m)?.getReturnType();
                        const ret = mAsync ? liftAsyncRetType(m.type, sigRet, mn) : m.type ? liftType(m.type, mn) : tsTypeToNina(checker, sigRet, 0, ctx);
                        const rawBody = liftBlock(m.body);
                        const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
                        const attrStr = attrs.length ? attrs.map((a) => `    ${a}\n`).join('') : '';
                        methodBlocks.push(`${attrStr}    ${asyncKw}fn ${mn}${mtp}(self${ps.length ? ', ' + ps.join(', ') : ''}) -> ${ret} {\n${indentStr(body, 8)}\n    }`);
                    });
                } else if ((ts.isGetAccessorDeclaration(m) || ts.isSetAccessorDeclaration(m)) && m.body && ts.isIdentifier(m.name)) {
                    const mn = safeIdent(m.name.text);
                    const isGet = ts.isGetAccessorDeclaration(m);
                    const ps = m.parameters.map((p) => {
                        const pn = safeIdent(p.name.getText(sf));
                        const pt = p.type ? liftType(p.type, pn) : tsTypeToNina(checker, exprType(p), 0, ctx);
                        return `${pn}: ${pt}`;
                    });
                    const ret = isGet ? (m.type ? liftType(m.type, mn) : tsTypeToNina(checker, checker.getSignatureFromDeclaration(m)?.getReturnType(), 0, ctx)) : '()';
                    const body = liftBlock(m.body);
                    methodBlocks.push(`    #[ts(${isGet ? 'get' : 'set'})]\n    fn ${mn}(self${ps.length ? ', ' + ps.join(', ') : ''}) -> ${ret} {\n${indentStr(body, 8)}\n    }`);
                }
            }
            let structText = buildStruct(name, propMembers, exp, tps, extraAttrs);
            if (extraFieldLines.length > 0) {
                structText = structText.replace(/\{\n([\s\S]*?)\n?\}$/, (_, inner) => {
                    const existing = inner.trim() ? `${inner.trimEnd()}\n` : '';
                    return `{\n${existing}${extraFieldLines.join('\n')}\n}`;
                });
            }
            blocks.push(structText);
            if (methodBlocks.length > 0) {
                blocks.push(`impl ${name} {\n${methodBlocks.join('\n\n')}\n}`);
            }
        });
        return blocks;
    }

    // Pass 2: consts, functions, classes, re-exports, top-level init statements
    let initIdx = 0;
    let reexpIdx = 0;
    for (const st of sf.statements) {
        if (ts.isImportDeclaration(st) || ts.isInterfaceDeclaration(st) || ts.isTypeAliasDeclaration(st)) continue;
        if (ts.isExportDeclaration(st)) {
            if (st.moduleSpecifier && ts.isStringLiteral(st.moduleSpecifier)) {
                reexpIdx += 1;
                const spec = st.moduleSpecifier.text;
                if (!st.exportClause) {
                    outBlocks.push(`#[ts(reexport, ${escapeMimasStr(spec)})]\nstruct _Reexport${reexpIdx} {}`);
                } else if (ts.isNamedExports(st.exportClause)) {
                    const items = st.exportClause.elements.map((el) => {
                        const prefix = st.isTypeOnly || el.isTypeOnly ? 'type ' : '';
                        return el.propertyName ? `${prefix}${el.propertyName.text} as ${el.name.text}` : `${prefix}${el.name.text}`;
                    });
                    outBlocks.push(`#[ts(reexport, ${escapeMimasStr(spec)}, ${escapeMimasStr(items.join(', '))})]\nstruct _Reexport${reexpIdx} {}`);
                } else {
                    warn(st, 'unsupported ExportDeclaration');
                }
                continue;
            }
            // Local `export { a, b }` without module specifier — mark already-exported or emit reexport_local
            if (st.exportClause && ts.isNamedExports(st.exportClause)) {
                reexpIdx += 1;
                const items = st.exportClause.elements.map((el) => {
                    const prefix = st.isTypeOnly || el.isTypeOnly ? 'type ' : '';
                    return el.propertyName ? `${prefix}${el.propertyName.text} as ${el.name.text}` : `${prefix}${el.name.text}`;
                });
                outBlocks.push(`#[ts(reexport, "", ${escapeMimasStr(items.join(', '))})]\nstruct _Reexport${reexpIdx} {}`);
                continue;
            }
        }
        if (ts.isClassDeclaration(st) && st.name) {
            outBlocks.push(...liftClass(st, st.name.text, isExported(st)));
            continue;
        }
        if (ts.isVariableStatement(st)) {
            const exp = isExported(st);
            const isLet = (st.declarationList.flags & ts.NodeFlags.Let) !== 0;
            const priv = exp ? '' : '#[ts(private)]\n';
            const mutAttr = isLet ? '#[ts(mutable)]\n' : '';
            for (const d of st.declarationList.declarations) {
                if (!ts.isIdentifier(d.name)) {
                    warn(d, 'destructuring top-level var');
                    continue;
                }
                const name = safeIdent(d.name.text);
                if (!d.initializer) {
                    const ty = d.type ? liftType(d.type, name) : 'JsAny';
                    outBlocks.push(`${priv}${mutAttr}const ${name}: ${ty} = js_uninit();`);
                    continue;
                }
                if (ts.isArrowFunction(d.initializer)) {
                    const af = d.initializer;
                    const afAsync = isAsync(af);
                    const asyncKw = afAsync ? 'async ' : '';
                    const isPred = Boolean(af.type && ts.isTypePredicateNode(af.type));
                    const retRawAttr = isPred ? `#[ts(ret_raw, ${escapeMimasStr(flattenRawType(af.type.getText(sf)))})]\n` : '';
                    const tps = (af.typeParameters || []).map((t) => t.name.text);
                    const tp = tps.length ? `<${tps.join(', ')}>` : '';
                    withTypeParams(tps, () => {
                        const { params: ps, prelude } = liftParamList(af.parameters, true);
                        const sigRet = checker.getSignatureFromDeclaration(af)?.getReturnType();
                        let ret = isPred ? 'bool' : afAsync ? liftAsyncRetType(af.type, sigRet, name) : af.type ? liftType(af.type, name) : tsTypeToNina(checker, sigRet, 0, ctx);
                        if (!af.type && !isPred && ret === 'Undef') ret = 'JsAny';
                        const rawBody = ts.isBlock(af.body) ? liftBlock(af.body) : liftExpr(af.body, ret);
                        const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
                        outBlocks.push(`${priv}${retRawAttr}${asyncKw}fn ${name}${tp}(${ps.join(', ')}) -> ${ret} {\n${indentStr(body, 4)}\n}`);
                    });
                    continue;
                }
                let ty = d.type ? liftType(d.type, name) : null;
                if (!ty && !exp) {
                    if (ts.isRegularExpressionLiteral(d.initializer)) ty = 'Regex';
                }
                const val = liftExpr(d.initializer, ty);
                outBlocks.push(`${priv}${mutAttr}const ${name}${ty ? `: ${ty}` : ''} = ${val};`);
            }
        } else if (ts.isFunctionDeclaration(st) && st.name && st.body) {
            const name = safeIdent(st.name.text);
            const exp = isExported(st);
            const priv = exp ? '' : '#[ts(private)]\n';
            const fnAsync = isAsync(st);
            const asyncKw = fnAsync ? 'async ' : '';
            const isPred = Boolean(st.type && ts.isTypePredicateNode(st.type));
            const retRawAttr = isPred ? `#[ts(ret_raw, ${escapeMimasStr(flattenRawType(st.type.getText(sf)))})]\n` : '';
            const tps = (st.typeParameters || []).map((t) => t.name.text);
            const tp = tps.length ? `<${tps.join(', ')}>` : '';
            withTypeParams(tps, () => {
                const { params: ps, prelude } = liftParamList(st.parameters, true);
                const sigRet = checker.getSignatureFromDeclaration(st)?.getReturnType();
                let ret = isPred ? 'bool' : fnAsync ? liftAsyncRetType(st.type, sigRet, name) : st.type ? liftType(st.type, name) : tsTypeToNina(checker, sigRet, 0, ctx);
                if (!st.type && !isPred && ret === 'Undef') ret = 'JsAny';
                const rawBody = liftBlock(st.body);
                const body = prelude.length ? `${prelude.join('\n')}\n${rawBody}` : rawBody;
                outBlocks.push(`${priv}${retRawAttr}${asyncKw}fn ${name}${tp}(${ps.join(', ')}) -> ${ret} {\n${indentStr(body, 4)}\n}`);
            });
        } else if (
            ts.isForOfStatement(st) ||
            ts.isForStatement(st) ||
            ts.isForInStatement(st) ||
            ts.isIfStatement(st) ||
            ts.isExpressionStatement(st) ||
            ts.isTryStatement(st)
        ) {
            initIdx += 1;
            const body = liftStmt(st).join('\n');
            outBlocks.push(`#[ts(init)]\nfn __init_${initIdx}() -> () {\n${indentStr(body, 4)}\n}`);
        } else if (ts.isEmptyStatement(st)) {
            continue;
        } else {
            warn(st, `top-level ${ts.SyntaxKind[st.kind]}`);
        }
    }

    const globalBlocks = [];
    const emittedGlobals = new Set();
    for (const g of [...ctx.usedGlobals].sort()) {
        if (ctx.declaredNames.has(g) || emittedGlobals.has(g)) continue;
        emittedGlobals.add(g);
        const safeG = safeIdent(g);
        const alias = safeG !== g ? `, ${escapeMimasStr(g)}` : '';
        const decl = /^[A-Z]/.test(g) ? `struct ${safeG} {}` : `const ${safeG}: JsAny = null;`;
        if (!alias && SHARED_GLOBALS.has(decl)) continue;
        globalBlocks.push(`#[ts(global${alias})]\n${decl}`);
    }
    for (const gt of [...ctx.usedGlobalTypes].sort()) {
        if (ctx.declaredNames.has(gt) || ctx.localTypes.has(gt) || emittedGlobals.has(gt)) continue;
        emittedGlobals.add(gt);
        if (SHARED_GLOBALS.has(`struct ${gt} {}`)) continue;
        globalBlocks.push(`#[ts(global)]\nstruct ${gt} {}`);
    }

    const finalBlocks = [];
    let insertedHoist = false;
    for (const b of outBlocks) {
        if (!insertedHoist && !b.startsWith('//') && !b.startsWith('#[ts(import') && !b.startsWith('#[ts(default_import')) {
            finalBlocks.push(...globalBlocks);
            finalBlocks.push(...ctx.hoisted);
            insertedHoist = true;
        }
        finalBlocks.push(b);
    }
    if (!insertedHoist) {
        finalBlocks.push(...globalBlocks);
        finalBlocks.push(...ctx.hoisted);
    }

    return { text: finalBlocks.join('\n\n') + '\n', unsupported: ctx.unsupported };
}

function liftSource(code, filename = '__ts2mimas_inline__.ts') {
    const abs = path.resolve(SRC, filename);
    const defaultHost = ts.createCompilerHost({ target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, strict: true });
    const host = {
        ...defaultHost,
        getSourceFile(fileName, languageVersion) {
            if (path.resolve(fileName) === abs) {
                return ts.createSourceFile(fileName, code, languageVersion, true, ts.ScriptKind.TS);
            }
            return defaultHost.getSourceFile(fileName, languageVersion);
        },
        fileExists(fileName) {
            return path.resolve(fileName) === abs || defaultHost.fileExists(fileName);
        },
        readFile(fileName) {
            return path.resolve(fileName) === abs ? code : defaultHost.readFile(fileName);
        },
    };
    const program = ts.createProgram([abs], { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.ESNext, strict: true, noEmit: true }, host);
    return liftFile(abs, program);
}

export { liftFile, liftSource, flattenRawType, TSGEN_COLLIDING_METHODS };

// CLI
const isMain = Boolean(process.argv[1]) && import.meta.url === pathToFileURL(path.resolve(process.argv[1])).href;
if (isMain) {
const args = process.argv.slice(2);
const verify = args.includes('--verify');
const migrate = args.includes('--migrate');
const emitOut = args.includes('--emit');
const keep = args.includes('--keep');
const emitOnly = args.includes('--emit');
const files = args.filter((a) => !a.startsWith('--'));

if (!files.length) {
    console.error('usage: node tools/ts2lina.mjs [--emit|--verify|--migrate] <host/web/src/file.ts>...');
    process.exit(2);
}

const program = createProgram();
const tsgenBin = fs.existsSync(path.join(ROOT, 'host/target/debug/tsgen'))
    ? path.join(ROOT, 'host/target/debug/tsgen')
    : path.join(ROOT, 'tools/tsgen');

let okFiles = 0;
let okLines = 0;
const liftedEntries = [];

for (const f of files) {
    const abs = path.resolve(f);
    const relFromSrc = path.relative(SRC, abs);
    const isSvelteTs = relFromSrc.endsWith('.svelte.ts');
    const stem = isSvelteTs ? relFromSrc.replace(/\.svelte\.ts$/, '') : relFromSrc.replace(/\.ts$/, '');
    const outMimas = path.join(WEB, 'memex', isSvelteTs ? `${stem}.svelte.lina` : `${stem}.lina`);
    const outGen = path.join(SRC, isSvelteTs ? `${stem}.gen.svelte.ts` : `${stem}.gen.ts`);
    const origSrc = fs.readFileSync(abs, 'utf8');
    if (origSrc.startsWith('// Generated from Nina') || fs.existsSync(outGen)) {
        continue;
    }
    const origLines = origSrc.split('\n').length;

    const { text, unsupported } = liftFile(abs, program);
    if (emitOnly) {
        fs.mkdirSync(path.dirname(outMimas), { recursive: true });
        fs.writeFileSync(outMimas, text, 'utf8');
        console.log(`EMITTED ${relFromSrc} (${origLines}L, unsupported: ${unsupported.length}) -> ${path.relative(ROOT, outMimas)}`);
        continue;
    }
    if (!verify && !migrate) {
        if (emitOut) {
            process.stdout.write(text);
        } else {
            console.log(`=== ${relFromSrc} (unsupported: ${unsupported.length}) ===`);
        }
        if (unsupported.length) console.error(unsupported.slice(0, 6).join('\n'));
        continue;
    }
    if (unsupported.length) {
        console.log(`SKIP ${relFromSrc} (${origLines}L): ${unsupported.length} unsupported (${unsupported[0]})`);
        continue;
    }
    fs.mkdirSync(path.dirname(outMimas), { recursive: true });
    fs.writeFileSync(outMimas, text, 'utf8');
    const relMimas = path.relative(ROOT, outMimas);
    const relGen = path.relative(ROOT, outGen);
    const run = spawnSync(tsgenBin, [relMimas, relGen], { cwd: ROOT, encoding: 'utf8' });
    if (run.status !== 0) {
        console.log(`REFUSED ${relFromSrc} (${origLines}L): ${run.stderr.trim().split('\n')[0]}`);
        fs.unlinkSync(outMimas);
        continue;
    }
    okFiles++;
    okLines += origLines;
    liftedEntries.push({ abs, relFromSrc, stem, isSvelteTs, outMimas, outGen, origLines, origSrc });
    console.log(`OK ${relFromSrc} (${origLines}L) -> ${relGen}`);
    if (verify && !migrate) {
        if (fs.existsSync(outMimas)) fs.unlinkSync(outMimas);
        if (fs.existsSync(outGen)) fs.unlinkSync(outGen);
    }
}

console.log(`\nSummary: ${okFiles}/${files.length} lifted & ejected cleanly (${okLines} original TS lines)`);

if (migrate && liftedEntries.length > 0) {
    // Snapshot baseline tsc errors BEFORE wiring shims, then verify BOTH .gen.ts AND all callers!
    const runTsc = () => {
        const r = spawnSync(path.join(WEB, 'node_modules/.bin/tsc'), ['--noEmit'], { cwd: WEB, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
        const out = (r.stdout || '') + '\n' + (r.stderr || '');
        const errs = new Map();
        for (const line of out.split('\n')) {
            const m = line.match(/^(src\/[^(:\s]+)[\(:]/);
            if (m) errs.set(m[1], (errs.get(m[1]) || 0) + 1);
        }
        return { out, errs };
    };
    console.log('Running tsc --noEmit verification (gen + callers)...');
    // First pass: check .gen.ts errors before replacing .ts shims
    const pass1 = runTsc();
    const kept1 = [];
    for (const ent of liftedEntries) {
        const genKey = ent.isSvelteTs ? `src/${ent.stem}.gen.svelte.ts` : `src/${ent.stem}.gen.ts`;
        if (pass1.errs.has(genKey) && !keep) {
            console.log(`ROLLBACK (gen tsc error) ${ent.relFromSrc}`);
            if (fs.existsSync(ent.outMimas)) fs.unlinkSync(ent.outMimas);
            if (fs.existsSync(ent.outGen)) fs.unlinkSync(ent.outGen);
            continue;
        }
        kept1.push(ent);
    }
    // Snapshot baseline errors on non-gen files before writing re-export shims
    const base = runTsc();
    for (const ent of kept1) {
        const baseName = path.basename(ent.stem);
        const mimasRel = ent.isSvelteTs ? `${ent.stem}.svelte.lina` : `${ent.stem}.lina`;
        const genRel = ent.isSvelteTs ? `${ent.stem}.gen.svelte.ts` : `${ent.stem}.gen.ts`;
        const genBase = ent.isSvelteTs ? `${baseName}.gen.svelte.ts` : `${baseName}.gen.ts`;
        fs.writeFileSync(
            ent.abs,
            `// Generated from Nina (\`host/web/memex/${mimasRel}\` -> \`host/web/src/${genRel}\`).\nexport * from './${genBase}';\n`,
            'utf8',
        );
    }
    // Verify ZERO new errors anywhere (including callers!)
    const after = runTsc();
    const newBadFiles = [];
    for (const [file, cnt] of after.errs.entries()) {
        if (cnt > (base.errs.get(file) || 0)) newBadFiles.push(file);
    }
    if (newBadFiles.length > 0) {
        console.log(`Caller/shim tsc regressions detected in ${newBadFiles.length} file(s) — bisecting offenders...`);
        const badSet = new Set(newBadFiles);
        const importedStems = new Set();
        for (const bf of newBadFiles) {
            const p = path.join(WEB, bf);
            if (!fs.existsSync(p)) continue;
            const txt = fs.readFileSync(p, 'utf8');
            for (const m of txt.matchAll(/from\s+['"]([^'"]+)['"]/g)) {
                const spec = m[1].replace(/\.(ts|js)$/, '');
                importedStems.add(path.basename(spec));
            }
        }
        // Candidates: any migrated file that is itself in badSet or directly imported by a regressed caller
        const suspects = [];
        for (let i = kept1.length - 1; i >= 0; i--) {
            const ent = kept1[i];
            const srcKey = ent.isSvelteTs ? `src/${ent.stem}.svelte.ts` : `src/${ent.stem}.ts`;
            const genKey = ent.isSvelteTs ? `src/${ent.stem}.gen.svelte.ts` : `src/${ent.stem}.gen.ts`;
            const baseStem = path.basename(ent.stem);
            if (badSet.has(srcKey) || badSet.has(genKey) || importedStems.has(baseStem)) {
                suspects.push(ent);
                fs.writeFileSync(ent.abs, ent.origSrc, 'utf8');
                if (fs.existsSync(ent.outMimas)) fs.unlinkSync(ent.outMimas);
                if (fs.existsSync(ent.outGen)) fs.unlinkSync(ent.outGen);
                kept1.splice(i, 1);
            }
        }
        // Re-test suspects cleanly in chunks of 10 so 1 bad file never kills 30 clean siblings!
        const recheckChunk = (chunk) => {
            if (chunk.length === 0) return;
            for (const ent of chunk) {
                const { text } = liftFile(ent.abs, program);
                fs.writeFileSync(ent.outMimas, text, 'utf8');
                spawnSync(tsgenBin, [path.relative(ROOT, ent.outMimas), path.relative(ROOT, ent.outGen)], { cwd: ROOT });
                const baseName = path.basename(ent.stem);
                const mimasRel = ent.isSvelteTs ? `${ent.stem}.svelte.lina` : `${ent.stem}.lina`;
                const genRel = ent.isSvelteTs ? `${ent.stem}.gen.svelte.ts` : `${ent.stem}.gen.ts`;
                const genBase = ent.isSvelteTs ? `${baseName}.gen.svelte.ts` : `${baseName}.gen.ts`;
                fs.writeFileSync(
                    ent.abs,
                    `// Generated from Nina (\`host/web/memex/${mimasRel}\` -> \`host/web/src/${genRel}\`).\nexport * from './${genBase}';\n`,
                    'utf8',
                );
            }
            const chk = runTsc();
            let regressed = false;
            for (const [file, cnt] of chk.errs.entries()) {
                if (cnt > (base.errs.get(file) || 0)) {
                    regressed = true;
                    break;
                }
            }
            if (!regressed) {
                kept1.push(...chunk);
                return;
            }
            for (const ent of chunk) {
                fs.writeFileSync(ent.abs, ent.origSrc, 'utf8');
                if (fs.existsSync(ent.outMimas)) fs.unlinkSync(ent.outMimas);
                if (fs.existsSync(ent.outGen)) fs.unlinkSync(ent.outGen);
            }
            if (chunk.length === 1) {
                console.log(`ROLLBACK (confirmed caller tsc error) ${chunk[0].relFromSrc}`);
                return;
            }
            const mid = Math.floor(chunk.length / 2);
            recheckChunk(chunk.slice(0, mid));
            recheckChunk(chunk.slice(mid));
        };
        if (suspects.length > 0 && suspects.length <= 60) {
            recheckChunk(suspects);
        } else {
            for (const ent of suspects) console.log(`ROLLBACK (caller tsc error) ${ent.relFromSrc}`);
        }
    }
    const keptLines = kept1.reduce((s, e) => s + e.origLines, 0);
    console.log(`Migrated & tsc-verified: ${kept1.length}/${liftedEntries.length} files (${keptLines} original TS lines)!`);
    // The two-line shims are tsgen build output (`tools/tsgen sync` writes them and
    // lists them in a self-ignoring host/web/src/.gitignore): untrack the
    // originals they replaced so no shim is ever committed.
    if (kept1.length > 0) {
        const kept = kept1.map((e) => e.abs);
        spawnSync('git', ['rm', '--cached', '--quiet', '--ignore-unmatch', '--', ...kept], { stdio: 'inherit' });
        const tsgen = path.join(path.dirname(new URL(import.meta.url).pathname), 'tsgen');
        spawnSync(tsgen, ['sync'], { stdio: 'inherit' });
    }
}
}
