import type { CallExpression, AnyNode, ArrowFunctionExpression, ClassDeclaration, ClassExpression, FunctionDeclaration, FunctionExpression, Identifier, Pattern, Program, PropertyDefinition } from "acorn";
import type { Source } from "../runtime/source.js";
/**
 * The `super(...args)` of each default derived constructor: it passes its arguments on as they are, without iterating
 * them, so an overridden array iterator is not observable (ES2022).
 */
export declare const defaultSuperCalls: WeakSet<CallExpression>;
type FunctionNode = Program | FunctionDeclaration | FunctionExpression | ArrowFunctionExpression;
type DeclKind = "var" | "let" | "const" | "function" | "param" | "catch" | "import" | "self" | "this" | "arguments" | "home" | "newTarget";
export type Decl = {
    readonly name: string;
    readonly kind: DeclKind;
    readonly fnIndex: number;
    mutable: boolean;
    captured: boolean;
    used: boolean;
    slot: number;
    /** When a body `var` shares a name with a parameter or `arguments` in a separate `paramScope`. */
    copyFromParam?: Decl | undefined;
};
export declare class Scope {
    readonly parent: Scope | undefined;
    readonly decls: Map<string, Decl>;
    readonly hoistedFunctions: Array<{
        readonly node: FunctionDeclaration;
        fnIndex: number;
        readonly decl: Decl;
    }>;
    constructor(parent: Scope | undefined);
}
type UpvalueInfo = {
    /** `0` = parent's local cell slot, `1` = parent's upvalue index. */
    readonly from: 0 | 1;
    index: number;
    readonly decl: Decl;
};
export type FunctionInfo = {
    readonly index: number;
    readonly node: FunctionNode;
    readonly parentIndex: number;
    readonly name: string;
    flags: number;
    readonly length: number;
    readonly params: ReadonlyArray<Pattern>;
    readonly selfScope: Scope | undefined;
    readonly paramScope: Scope;
    readonly bodyScope: Scope;
    readonly allDecls: Array<Decl>;
    readonly upvalues: Array<UpvalueInfo>;
    readonly upvalueMap: Map<Decl, number>;
    thisDecl: Decl | undefined;
    /** A method's home object (`super`), when it or an arrow in it uses `super`. */
    homeDecl: Decl | undefined;
    /** A derived constructor's new target, which `super()` passes on. */
    newTargetDecl: Decl | undefined;
    argumentsDecl: Decl | undefined;
    locals: number;
    readonly localNames: Array<string>;
};
export type ResolvedRef = {
    readonly kind: "local";
    readonly decl: Decl;
} | {
    readonly kind: "upval";
    readonly upvalIndex: number;
    readonly decl: Decl;
} | {
    readonly kind: "global";
    readonly name: string;
};
export type ScopeAnalysis = {
    readonly functions: ReadonlyArray<FunctionInfo>;
    readonly nodeToFunction: ReadonlyMap<FunctionNode, FunctionInfo>;
    readonly scopeOfNode: ReadonlyMap<AnyNode, Scope>;
    readonly refs: ReadonlyMap<Identifier, ResolvedRef>;
    readonly thisRefs: ReadonlyMap<AnyNode, ResolvedRef>;
    /** Each `super` of a `super.x`: its home object and `this`. Missing when it is outside a class method. */
    readonly superRefs: ReadonlyMap<AnyNode, {
        readonly home: ResolvedRef;
        readonly self: ResolvedRef;
    }>;
    /** Each class's constructor: its own, or a synthetic empty one when it has none. */
    readonly classConstructors: ReadonlyMap<ClassNode, FunctionExpression>;
    /** Each class's synthetic field-initializer functions, when it has instance or static fields. */
    readonly classFieldInits: ReadonlyMap<ClassNode, {
        instance?: FunctionExpression;
        static?: FunctionExpression;
    }>;
    /** The fields a synthetic field-initializer function defines, in order. */
    readonly fieldInitMembers: ReadonlyMap<FunctionNode, ReadonlyArray<PropertyDefinition>>;
    /** A computed field's key, evaluated once at class definition into a hidden class-scope binding read by this name. */
    readonly fieldKeys: ReadonlyMap<PropertyDefinition, Identifier>;
};
export type ClassNode = ClassDeclaration | ClassExpression;
/** The class elements compiled so far: methods, accessors and fields with plain or computed names. Anything else is refused. */
export declare const supportedClassMember: (member: ClassNode["body"]["body"][number]) => boolean;
/**
 * Pass 1: walks the AST to build lexical/var scopes, assign pre-order function indices,
 * resolve all identifier and `this` references, mark captured bindings, and assign local/upvalue slots.
 */
export declare const analyzeScopes: (source: Source, internal?: boolean) => ScopeAnalysis;
export {};
