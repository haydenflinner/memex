import { type NativeResult, type Value } from "../runtime/objects.js";
export type LocaleOptions = Readonly<Record<string, "string" | "number" | "boolean">>;
/**
 * Formats through a host `toLocaleString`-style method: the locale tags and the listed options are read from the
 * program's values, and program objects among them are converted first, as Intl's ToString and ToNumber would.
 */
export declare const formatLocale: (locales: Value, options: Value, reads: LocaleOptions, format: (locales: Intl.LocalesArgument, options: Record<string, Value> | undefined) => string) => NativeResult;
export declare const numberFormatOptions: LocaleOptions;
export declare const dateTimeFormatOptions: LocaleOptions;
