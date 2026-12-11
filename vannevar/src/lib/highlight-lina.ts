// Deterministic, zero-runtime compile-time syntax highlighter for Lina (.lina)
// Runs inside Astro components at build time, so the client gets no JS for it.

const KEYWORDS = new Set([
  'fn', 'let', 'mut', 'struct', 'enum', 'pact', 'impl',
  'if', 'else', 'match', 'for', 'while', 'loop', 'return',
  'break', 'continue', 'collect', 'raise', 'absolve',
  'needs', 'with', 'granting', 'yield', 'check', 'ensures',
  'where', 'pub', 'module', 'use', 'region', 'value', 'type', 'const',
  'mod', 'as', 'in', 'is', 'true', 'false', 'null', 'self',
  'and', 'or', 'not', 'unit', 'axis', 'inout', 'opp', 'space', 'via',
  'table', 'zset', 'query', 'from', 'filter', 'aggregate', 'agg', 'data',
  'derive', 'sort', 'take', 'group', 'relation', 'datalog', 'prql', 'fuzz',
  'html', 'style', 'props', 'effect', 'by', 'render', 'async', 'await',
  'embed', 'notation', 'macro', 'infix', 'subscript', 'method', 'multi',
]);

const BUILTIN_TYPES = new Set([
  'int', 'float', 'str', 'bool', 'dec', 'void', 'never',
  'f32', 'f64', 'i32', 'i64', 'u32', 'u64', 'usize', 'Color',
  'Html', 'Css', 'Template', 'DragSpec', 'LatLon',
]);

const KNOWN_MODULES = new Set([
  'motor', 'inference', 'rng', 'clock', 'net', 'io', 'fs',
  'doc', 'math', 'pga', 'draw', 'seal', 'bento', 'oklch',
  'sha256', 'zset', 'tape', 'page', 'agent', 'host', 'bio',
  'geo', 'midi', 'std', 'lit',
]);

const KNOWN_UNIT_TYPES = new Set([
  'm', 'mm', 'cm', 'km', 's', 'ms', 'h', 'hr', 'deg', 'rad',
  'kg', 'g', 'N', 'W', 'kW', 'kWh', 'J', 'Pa', 'MPa', 'Hz',
  'usd', 'eur', 'gbp', 'K', 'C', 'shekel', 'bushel', 'barley',
]);

function esc(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function span(cls: string, text: string): string {
  return `<span class="${cls}">${esc(text)}</span>`;
}

const MULTI_OPS = ['->', '=>', '::', '==', '!=', '<=', '>=', '&&', '||', '..=', '..', '<--', '|>'];
const SINGLE_OPS = new Set(['+', '-', '*', '/', '^', '~', '=', '<', '>', '!', '%', '|', '&', '≤', '≥', '≠', '→', '←', '×', '·', '∈']);
const UNICODE_IDENT_RE = /[α-ωΑ-ΩΔπΣλθφμ]/;
const PUNCS = new Set(['(', ')', '{', '}', '[', ']', ',', ';', ':', '.']);

function isIdentStart(ch: string): boolean {
  return (ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || ch === '_' || UNICODE_IDENT_RE.test(ch);
}

function isIdentChar(ch: string): boolean {
  return isIdentStart(ch) || (ch >= '0' && ch <= '9');
}

function isDigit(ch: string): boolean {
  return ch >= '0' && ch <= '9';
}

/**
 * Highlights a single or multi-line Lina source string into semantic `<span class="hl-*">` HTML.
 * Optional `replacePlaceholder` maps a literal sentinel (such as `__SCRUB__`) to custom HTML.
 */
export function highlightLina(
  source: string,
  placeholders?: Record<string, string>
): string {
  let out = '';
  let i = 0;
  const n = source.length;
  let prevNonWs = '';

  while (i < n) {
    // Check explicit placeholders (used e.g. for HeroWorkbench live scrub token)
    if (placeholders) {
      let matchedPlaceholder = false;
      for (const [key, html] of Object.entries(placeholders)) {
        if (source.startsWith(key, i)) {
          out += html;
          i += key.length;
          prevNonWs = '__PH__';
          matchedPlaceholder = true;
          break;
        }
      }
      if (matchedPlaceholder) continue;
    }

    const ch = source[i];

    // Whitespace
    if (ch === ' ' || ch === '\t' || ch === '\r' || ch === '\n') {
      out += ch;
      i++;
      continue;
    }

    // Line comment // ...
    if (ch === '/' && source[i + 1] === '/') {
      let end = source.indexOf('\n', i);
      if (end === -1) end = n;
      out += span('hl-com', source.slice(i, end));
      i = end;
      continue;
    }

    // Block comment /* ... */
    if (ch === '/' && source[i + 1] === '*') {
      let end = source.indexOf('*/', i + 2);
      end = end === -1 ? n : end + 2;
      out += span('hl-com', source.slice(i, end));
      i = end;
      continue;
    }

    // Typed template literal prefix: t"..." or html"..."
    if (
      (i === 0 || !isIdentChar(source[i - 1])) &&
      ((ch === 't' && source[i + 1] === '"') || source.startsWith('html"', i))
    ) {
      const prefixLen = ch === 't' ? 1 : 4;
      const prefix = source.slice(i, i + prefixLen);
      let j = i + prefixLen + 1;
      while (j < n && source[j] !== '"') {
        if (source[j] === '\\' && j + 1 < n) j += 2;
        else j++;
      }
      if (j < n) j++;
      out += span('hl-kw', prefix) + span('hl-str', source.slice(i + prefixLen, j));
      i = j;
      prevNonWs = '"';
      continue;
    }

    // String literal "..."
    if (ch === '"') {
      let j = i + 1;
      while (j < n && source[j] !== '"') {
        if (source[j] === '\\' && j + 1 < n) j += 2;
        else j++;
      }
      if (j < n) j++;
      out += span('hl-str', source.slice(i, j));
      i = j;
      prevNonWs = '"';
      continue;
    }

    // Prose binding #m.* or attribute #[...]
    if (ch === '#' && source[i + 1] === 'm' && source[i + 2] === '.') {
      let j = i + 3;
      while (j < n && (isIdentChar(source[j]) || source[j] === '*' || source[j] === '.')) {
        j++;
      }
      out += span('hl-bind', source.slice(i, j));
      i = j;
      prevNonWs = '#m';
      continue;
    }

    if (ch === '#' && source[i + 1] === '[') {
      const close = source.indexOf(']', i + 2);
      if (close !== -1) {
        out += span('hl-bind', source.slice(i, close + 1));
        i = close + 1;
        prevNonWs = ']';
        continue;
      }
    }

    // Content-addressed reference @sha256:xxxx
    if (ch === '@' && source.startsWith('@sha256:', i)) {
      let j = i + 8;
      while (j < n && /[0-9a-fA-F]/.test(source[j])) j++;
      out += span('hl-unit', source.slice(i, j));
      i = j;
      prevNonWs = '@';
      continue;
    }

    // Parameterized decimal type dec<usd/hr>, dec<usd>
    if (source.startsWith('dec<', i) && (i === 0 || !isIdentChar(source[i - 1]))) {
      const close = source.indexOf('>', i + 4);
      if (close !== -1) {
        const inner = source.slice(i + 4, close);
        if (/^[A-Za-z][A-Za-z0-9_*/^-]*$/.test(inner)) {
          out += span('hl-type', 'dec') + span('hl-punc', '<') + span('hl-unit', inner) + span('hl-punc', '>');
          i = close + 1;
          prevNonWs = '>';
          continue;
        }
      }
    }

    // Numeric literal with optional attached dimensional unit suffix (e.g. 42.5N*m, 9.81m/s^2, 18.50dec)
    if (isDigit(ch)) {
      let j = i;
      while (j < n && isDigit(source[j])) j++;
      if (source[j] === '.' && j + 1 < n && isDigit(source[j + 1])) {
        j++;
        while (j < n && isDigit(source[j])) j++;
      }
      // Scientific notation e.g. 1.5e-3
      if ((source[j] === 'e' || source[j] === 'E') && j + 1 < n) {
        let k = j + 1;
        if (source[k] === '+' || source[k] === '-') k++;
        if (k < n && isDigit(source[k])) {
          while (k < n && isDigit(source[k])) k++;
          j = k;
        }
      }
      const numPart = source.slice(i, j);
      out += span('hl-num', numPart);
      i = j;

      // Attached physical/currency unit suffix (no whitespace separating)
      if (i < n && isIdentStart(source[i])) {
        let u = i;
        while (u < n) {
          if (isIdentChar(source[u])) {
            u++;
          } else if ((source[u] === '/' || source[u] === '*') && u + 1 < n && isIdentStart(source[u + 1])) {
            u++;
          } else if (source[u] === '^' && u + 1 < n && (isDigit(source[u + 1]) || (source[u + 1] === '-' && u + 2 < n && isDigit(source[u + 2])))) {
            u++;
            if (source[u] === '-') u++;
            while (u < n && isDigit(source[u])) u++;
          } else {
            break;
          }
        }
        out += span('hl-unit', source.slice(i, u));
        i = u;
      }
      prevNonWs = '0';
      continue;
    }

    // Identifiers, keywords, types, modules, functions, or standalone unit types after ':'
    if (isIdentStart(ch)) {
      let j = i + 1;
      while (j < n && isIdentChar(source[j])) j++;
      const word = source.slice(i, j);

      // Standalone unit annotation in type position, e.g. `a: deg` or `v: m/s`
      if (prevNonWs === ':' && KNOWN_UNIT_TYPES.has(word)) {
        let u = j;
        while (u < n) {
          if ((source[u] === '/' || source[u] === '*') && u + 1 < n && isIdentStart(source[u + 1])) {
            u++;
            while (u < n && isIdentChar(source[u])) u++;
          } else if (source[u] === '^' && u + 1 < n && (isDigit(source[u + 1]) || source[u + 1] === '-')) {
            u++;
            if (source[u] === '-') u++;
            while (u < n && isDigit(source[u])) u++;
          } else {
            break;
          }
        }
        out += span('hl-unit', source.slice(i, u));
        i = u;
        prevNonWs = word;
        continue;
      }

      // Peek next non-whitespace token for '(' or '::'
      const nextTwo = source.slice(j, j + 2);
      const nextChar = source[j];

      if (KEYWORDS.has(word)) {
        out += span('hl-kw', word);
      } else if (nextTwo === '::') {
        out += span('hl-type', word);
      } else if (nextChar === '(') {
        out += span('hl-fn', word);
      } else if (BUILTIN_TYPES.has(word) || KNOWN_MODULES.has(word) || /^[A-Z][A-Za-z0-9_]*$/.test(word)) {
        out += span('hl-type', word);
      } else {
        out += span('hl-id', word);
      }
      i = j;
      prevNonWs = word;
      continue;
    }

    // Multi-character operators
    let matchedOp = '';
    for (const op of MULTI_OPS) {
      if (source.startsWith(op, i)) {
        matchedOp = op;
        break;
      }
    }
    if (matchedOp) {
      out += span('hl-op', matchedOp);
      i += matchedOp.length;
      prevNonWs = matchedOp;
      continue;
    }

    // Single-character operators
    if (SINGLE_OPS.has(ch)) {
      out += span('hl-op', ch);
      i++;
      prevNonWs = ch;
      continue;
    }

    // Punctuation
    if (PUNCS.has(ch)) {
      out += span('hl-punc', ch);
      i++;
      prevNonWs = ch;
      continue;
    }

    // Fallback: escaped character
    out += esc(ch);
    i++;
    prevNonWs = ch;
  }

  return out;
}

export function highlightLinaLines(
  source: string,
  placeholders?: Record<string, string>
): string[] {
  return source
    .replace(/^\n/, '')
    .trimEnd()
    .split('\n')
    .map((line) => highlightLina(line, placeholders));
}

const GLSL_KEYWORDS = new Set([
  'for', 'if', 'else', 'return', 'break', 'continue', 'const',
  'uniform', 'in', 'out', 'inout', 'struct', 'void', 'while',
  'do', 'true', 'false', 'precision', 'highp', 'mediump', 'lowp',
]);

const GLSL_TYPES = new Set([
  'float', 'int', 'uint', 'bool',
  'vec2', 'vec3', 'vec4',
  'ivec2', 'ivec3', 'ivec4',
  'uvec2', 'uvec3', 'uvec4',
  'bvec2', 'bvec3', 'bvec4',
  'mat2', 'mat3', 'mat4',
]);

const GLSL_HOST_BINDINGS = new Set([
  'frag_xy', 'resolution', 'time', 'color', 'gl_FragCoord', 'u_res', 'u_time',
]);

const GLSL_MULTI_OPS = ['+=', '-=', '*=', '/=', '++', '--', '<=', '>=', '==', '!=', '&&', '||'];
const GLSL_SINGLE_OPS = new Set(['+', '-', '*', '/', '=', '<', '>', '!', '%', '?', ':']);
const GLSL_PUNCS = new Set(['(', ')', '{', '}', '[', ']', ',', ';', '.']);

/**
 * Compile-time GLSL ES 3.00 tokenizer emitting semantic `<span class="hl-*">` HTML.
 * Preserves whitespace and character positions verbatim so a transparent `<textarea>`
 * overlay aligns 1:1 over the pre-highlighted `<pre><code>` layer before JS hydrates.
 */
export function highlightGlsl(source: string): string {
  let out = '';
  let i = 0;
  const n = source.length;

  while (i < n) {
    const ch = source[i];

    if (ch === ' ' || ch === '\t' || ch === '\r' || ch === '\n') {
      out += ch;
      i++;
      continue;
    }

    if (ch === '/' && source[i + 1] === '/') {
      let end = source.indexOf('\n', i);
      if (end === -1) end = n;
      out += span('hl-com', source.slice(i, end));
      i = end;
      continue;
    }

    if (ch === '/' && source[i + 1] === '*') {
      let end = source.indexOf('*/', i + 2);
      end = end === -1 ? n : end + 2;
      out += span('hl-com', source.slice(i, end));
      i = end;
      continue;
    }

    if (isDigit(ch) || (ch === '.' && i + 1 < n && isDigit(source[i + 1]))) {
      let j = i;
      if (ch === '.') j++;
      while (j < n && isDigit(source[j])) j++;
      if (ch !== '.' && source[j] === '.') {
        j++;
        while (j < n && isDigit(source[j])) j++;
      }
      if ((source[j] === 'e' || source[j] === 'E') && j + 1 < n) {
        let k = j + 1;
        if (source[k] === '+' || source[k] === '-') k++;
        if (k < n && isDigit(source[k])) {
          while (k < n && isDigit(source[k])) k++;
          j = k;
        }
      }
      if (source[j] === 'f' || source[j] === 'F' || source[j] === 'u' || source[j] === 'U') j++;
      out += span('hl-num', source.slice(i, j));
      i = j;
      continue;
    }

    if ((ch >= 'a' && ch <= 'z') || (ch >= 'A' && ch <= 'Z') || ch === '_') {
      let j = i + 1;
      while (j < n && ((source[j] >= 'a' && source[j] <= 'z') || (source[j] >= 'A' && source[j] <= 'Z') || isDigit(source[j]) || source[j] === '_')) {
        j++;
      }
      const word = source.slice(i, j);
      if (GLSL_KEYWORDS.has(word)) {
        out += span('hl-kw', word);
      } else if (GLSL_TYPES.has(word)) {
        out += span('hl-type', word);
      } else if (GLSL_HOST_BINDINGS.has(word)) {
        out += span('hl-bind', word);
      } else if (source[j] === '(') {
        out += span('hl-fn', word);
      } else {
        out += span('hl-id', word);
      }
      i = j;
      continue;
    }

    let matchedOp = '';
    for (const op of GLSL_MULTI_OPS) {
      if (source.startsWith(op, i)) {
        matchedOp = op;
        break;
      }
    }
    if (matchedOp) {
      out += span('hl-op', matchedOp);
      i += matchedOp.length;
      continue;
    }

    if (GLSL_SINGLE_OPS.has(ch)) {
      out += span('hl-op', ch);
      i++;
      continue;
    }

    if (GLSL_PUNCS.has(ch)) {
      out += span('hl-punc', ch);
      i++;
      continue;
    }

    out += esc(ch);
    i++;
  }

  return out;
}
