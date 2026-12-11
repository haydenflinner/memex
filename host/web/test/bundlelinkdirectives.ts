import { installDirectives } from '../src/directives.ts';

// The link check only needs the chapter builder's include labels and a
// height estimate for widgets. The compiler suite uses the Rust parser.
function includeNames(src: string): string[] {
    const names: string[] = [];
    let prose = false;
    for (const raw of src.split('\n')) {
        const line = raw.trim();
        if (prose) {
            if (line === '```') prose = false;
        } else if (line.startsWith('```')) {
            prose = true;
        } else {
            const name = /^(?:use|embed)[ \t]+\s*"([^"]*)"[ \t]*(?:granting[ \t]*\{[^}]*\}[ \t]*)?;\s*(?:\/\/.*)?$/.exec(line)?.[1].trim();
            if (name) names.push(name);
        }
    }
    return names;
}

installDirectives({
    directiveIncludeNames: includeNames,
    directiveWidgetSpec: () => 'null',
} as Parameters<typeof installDirectives>[0]);
