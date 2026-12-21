# Lina TextMate Grammar

`lina.tmLanguage.json` is the canonical in-repo TextMate grammar for Lina (`.lina`) and Memex (`.memex`) source code. Scope name: `source.lina`. License: MIT.

Verify grammar structure and lexer keyword coverage with:

```sh
tools/lina run --json tools/check-textmate.lina
```

## VS Code

Register the grammar in a local extension `package.json`:

```json
{
  "contributes": {
    "languages": [{ "id": "lina", "extensions": [".lina", ".memex"] }],
    "grammars": [{
      "language": "lina",
      "scopeName": "source.lina",
      "path": "./editors/textmate/lina.tmLanguage.json"
    }]
  }
}
```

## Zed

Place or symlink `lina.tmLanguage.json` in a Zed language extension grammar directory and map `lina` / `memex` to `source.lina`.

## Shiki

Pass the parsed JSON object in the `langs` array when initializing a highlighter:

```ts
import linaGrammar from './editors/textmate/lina.tmLanguage.json';
const highlighter = await createHighlighter({ themes: ['vitesse-dark'], langs: [linaGrammar] });
```

## Sikemux (`textmate-highlight`)

Load `editors/textmate/lina.tmLanguage.json` into the Sikemux `textmate-highlight` syntax registry with scope `source.lina` to highlight fenced `lina` blocks and `.lina` buffers natively.
