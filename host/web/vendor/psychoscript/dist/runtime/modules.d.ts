import { type Value } from "./objects.js";
/** `node:fs` names the same module as `fs`. */
export declare const moduleName: (specifier: string) => string;
/** Whether a specifier names a module a runtime provides, as Node's and Bun's own modules are, rather than a package. */
export declare const isRuntimeModule: (specifier: string) => boolean;
/** `hosted` names the global a host's own module names load (`{ bun: "Bun" }`). */
export declare const resolveModule: (specifier: string, global: (name: string) => Value, hosted?: Readonly<Record<string, string>>) => Value;
