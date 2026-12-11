// The editor frame <-> worker contract, declared once.
import type { ArtifactEncoding, ArtifactRef, Baked, ViewCard } from './render.ts';
export type { ArtifactEncoding, ArtifactRef, Baked, ViewCard };

declare module 'orca' {
    interface PluginRequests {
        /** One part of the file's text (frame messages are capped at 64 KiB). */
        'lit.put': { input: { doc: string; i: number; n: number; text: string }; output: { complete: boolean } };
        /** Parse the uploaded file: its cards, image resolution, and which cards the worker will typeset. */
        'lit.open': { input: { doc: string; base?: string }; output: { cards: ViewCard[] } };
        /** Typeset cards from `from` on, as small artifact metadata; `next` is where to go on. */
        'lit.bake': { input: { doc: string; from: number }; output: { baked: Baked[]; next: number | null } };
        /** One bounded chunk of a content-addressed picture artifact. */
        'lit.art': {
            input: { id: string; part: number };
            output: { id: string; part: number; chunks: number; mime: string; encoding: ArtifactEncoding; bytes: number; text: string };
        };
    }
}
