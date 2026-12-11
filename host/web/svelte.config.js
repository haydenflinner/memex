import { readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';

// A component's <style> block can pull its rules from `.css` files:
//
//     <style>
//         @import './app/styles/cards.css';
//     </style>
//
// This preprocessor splices each file in place before Svelte compiles
// the component. The spliced rules are scoped and pruned like rules
// written in the block, so a large component keeps its styles in several
// files at no runtime cost.
//
// Only a relative `.css` path on a line of its own is spliced. Other
// `@import` forms pass through. A spliced file cannot import another.
function inlineStyleImports() {
    const line = /^[ \t]*@import\s+(['"])(\.{1,2}\/[^'"]+\.css)\1\s*;[ \t]*$/gm;
    return {
        name: 'inline-style-imports',
        style({ content, filename }) {
            if (!filename || !content.includes('@import')) return;
            const dir = dirname(filename);
            const dependencies = [];
            const code = content.replace(line, (_, _quote, rel) => {
                const file = resolve(dir, rel);
                dependencies.push(file);
                return readFileSync(file, 'utf8');
            });
            // A relative import that is still here would reach the
            // browser unscoped and resolve against the page URL.
            const left = /@import\s+['"]\.{1,2}\/[^'"]*['"]/.exec(code);
            if (left) throw new Error(`${filename}: cannot splice ${left[0]} (write it on a line of its own, in the component's own <style>)`);
            // The build tool watches `dependencies` and compiles the
            // component again when one of the files changes.
            return dependencies.length ? { code, dependencies } : undefined;
        },
    };
}

// vite-plugin-svelte, svelte-check and the editor all read this file.
export default {
    preprocess: [inlineStyleImports()],
    vitePlugin: {
        // App.svelte keeps its state in modules (src/app/state). A hot
        // swap would mount a new App on the old state: a stale canvas, a
        // `wasmReady` that is already true. With `hmr` off the update
        // reaches main.ts, nothing accepts it, and the page reloads.
        // Other components still hot swap.
        dynamicCompileOptions({ filename }) {
            if (filename.endsWith('/src/App.svelte')) return { hmr: false };
        },
    },
};
