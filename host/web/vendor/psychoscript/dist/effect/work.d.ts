import { Effect } from "effect";
import { HostWork } from "../runtime/contract.js";
export declare const adapt: (value: unknown) => unknown;
export declare const work: (effect: Effect.Effect<unknown, unknown, unknown>) => HostWork;
