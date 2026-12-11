/// The vite alias 'littlejs' → ../../LittleJS/dist/littlejs.esm.js carries
/// the engine's types, which declare themselves under the npm name.
/// <reference path="../../../LittleJS/dist/littlejs.d.ts" />
declare module 'littlejs' {
    export * from 'littlejsengine';
}
