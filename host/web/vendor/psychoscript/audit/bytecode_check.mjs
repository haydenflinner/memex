// Recompile the prelude sources with the vendored compiler and compare to the shipped bytecode.json.
const dist = process.argv[2];
const { parse } = await import(process.argv[3]);
const { Source } = await import(`${dist}/runtime/source.js`);
const { hash } = await import(`${dist}/snapshot/snapshot.js`);
const { codeToJson } = await import(`${dist}/code.js`);
const { compileSource } = await import(`${dist}/compiler/compile.js`);
const { code: preludeText } = await import(`${dist}/prelude/source.js`);
const { INTERNAL_SOURCE } = await import(`${dist}/prelude/internal.js`);
const fs = await import('node:fs');
const saved = JSON.parse(fs.readFileSync(`${dist}/prelude/bytecode.json`, 'utf8'));
for (const [id, text] of [['@prelude', preludeText], ['@vm-internal', INTERNAL_SOURCE]]) {
  const made = compileSource(new Source(id, text, parse(text, { ecmaVersion: 'latest', sourceType: 'script' })), { internal: true }).map(codeToJson);
  const same = JSON.stringify(made) === JSON.stringify(saved[id].codes);
  console.log(id, 'text hash matches:', saved[id].text === hash(text), 'bytecode identical:', same, 'functions:', made.length);
}
