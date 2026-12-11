export interface KeywordItem {
  word: string;
  week1?: boolean;
  note: string;
}

export interface HardKeywordGroup {
  id: string;
  title: string;
  count: number;
  summary: string;
  accent: string;
  items: KeywordItem[];
}

export interface ContextualGroup {
  id: string;
  title: string;
  count: number;
  summary: string;
  accent: string;
  keywords: string[];
  extra?: string;
}

export interface TextbookItem {
  id: string;
  title: string;
  scope: string;
  audience: string;
  summary: string;
  proof: string;
  appHash: string;
}

export const HARD_KEYWORD_GROUPS: HardKeywordGroup[] = [
  {
    id: 'bindings',
    title: 'Bindings and declarations',
    count: 10,
    accent: 'var(--accent)',
    summary: 'Name values, functions, records, variants, pacts and modules.',
    items: [
      { word: 'let', week1: true, note: 'Local value binding' },
      { word: 'const', note: 'Compile-time constant' },
      { word: 'fn', week1: true, note: 'Function definition' },
      { word: 'struct', week1: true, note: 'Named record type' },
      { word: 'enum', note: 'Algebraic sum type' },
      { word: 'pact', note: 'Behavioral interface & laws' },
      { word: 'impl', note: 'Pact or inherent methods' },
      { word: 'pub', note: 'Public module export' },
      { word: 'module', note: 'Namespace declaration' },
      { word: 'use', note: 'Import sheet or library' },
    ],
  },
  {
    id: 'control',
    title: 'Control flow',
    count: 10,
    accent: 'var(--cobalt)',
    summary: 'Every branch and loop is an expression. collect builds a list from a loop.',
    items: [
      { word: 'if', week1: true, note: 'Conditional expression' },
      { word: 'else', week1: true, note: 'Fallback branch' },
      { word: 'match', note: 'Exhaustive pattern match' },
      { word: 'for', week1: true, note: 'Iterate range or sequence' },
      { word: 'in', week1: true, note: 'Loop source binding' },
      { word: 'while', note: 'Condition-checked loop' },
      { word: 'loop', note: 'Unbounded structured loop' },
      { word: 'break', note: 'Exit loop (with value)' },
      { word: 'continue', note: 'Advance to next iteration' },
      { word: 'collect', note: 'Gather loop results into list' },
    ],
  },
  {
    id: 'returns-errors',
    title: 'Returns and errors',
    count: 3,
    accent: 'var(--amber)',
    summary: 'Return early, raise an error, and absolve it where you can handle it.',
    items: [
      { word: 'return', week1: true, note: 'Early exit from function' },
      { word: 'raise', note: 'Signal typed recoverable error' },
      { word: 'absolve', note: 'Handle raised error locally' },
    ],
  },
  {
    id: 'values-receiver',
    title: 'Values and receiver',
    count: 4,
    accent: 'var(--emerald)',
    summary: 'The two booleans, one empty value (null), and the method receiver self.',
    items: [
      { word: 'true', week1: true, note: 'Boolean truth literal' },
      { word: 'false', week1: true, note: 'Boolean falsity literal' },
      { word: 'null', note: 'Single explicit empty value' },
      { word: 'self', note: 'Current impl receiver' },
    ],
  },
  {
    id: 'primitives',
    title: 'Primitive types',
    count: 4,
    accent: 'var(--indigo)',
    summary: 'Four scalar types. Units and the exact dec type build on them.',
    items: [
      { word: 'int', week1: true, note: '64-bit signed integer' },
      { word: 'float', week1: true, note: '64-bit IEEE floating point' },
      { word: 'str', week1: true, note: 'UTF-8 immutable text' },
      { word: 'bool', week1: true, note: 'Logical true or false' },
    ],
  },
  {
    id: 'logic-aliases',
    title: 'Logic words',
    count: 3,
    accent: 'var(--accent)',
    summary: 'Other spellings of &&, || and !. If you declare a function named and, your name wins.',
    items: [
      { word: 'and', note: 'Readable alias for &&' },
      { word: 'or', note: 'Readable alias for ||' },
      { word: 'not', note: 'Readable alias for !' },
    ],
  },
];

export const CONTEXTUAL_GROUPS: ContextualGroup[] = [
  {
    id: 'types-units-regions',
    title: 'Types, units and regions',
    count: 12,
    accent: 'var(--cobalt)',
    summary: 'Physical unit axes, dimensional algebra, value semantics, and scoped memory regions.',
    keywords: ['type', 'unit', 'axis', 'is', 'as', 'value', 'region', 'inout', 'mut', 'opp', 'space', 'via'],
  },
  {
    id: 'verification-effects',
    title: 'Checks and effects',
    count: 7,
    accent: 'var(--emerald)',
    summary: 'Inline checks, pre- and postconditions, capability effects and operator yields.',
    keywords: ['check', 'where', 'ensures', 'needs', 'with', 'granting', 'yield'],
  },
  {
    id: 'data-tables-logic',
    title: 'Data, tables, Z-sets and logic',
    count: 9,
    accent: 'var(--amber)',
    summary: 'Tables, incremental Z-sets (DBSP), queries and Datalog.',
    keywords: ['table', 'zset', 'query', 'datalog', 'from', 'aggregate', 'agg', 'data', 'z'],
  },
  {
    id: 'web-reactive-ui',
    title: 'Web and reactive UI',
    count: 8,
    accent: 'var(--accent)',
    summary: 'HTML blocks that escape their values, nested CSS, reactive props and effects, keyed loops and async I/O.',
    keywords: ['html', 'style', 'props', 'effect', 'by', 'render', 'async', 'await'],
  },
  {
    id: 'metaprogramming',
    title: 'Metaprogramming',
    count: 7,
    accent: 'var(--indigo)',
    summary: 'Domain notations such as typed templates, hygienic macros and operator overloading.',
    keywords: ['embed', 'notation', 'macro', 'infix', 'subscript', 'method', 'multi'],
    extra: 'Plus word operators: div, nand, nor, xor',
  },
];

export const TEXTBOOKS: TextbookItem[] = [
  {
    id: 'how-to-code',
    title: 'How to Code',
    scope: 'Preface + 14 chapters + appendix',
    audience: 'CS1 and first-time programmers',
    summary: 'Week 1 draws pictures and small games with 14 keywords. By the end, students write an interpreter and use all 34.',
    proof: 'Each exercise has checks that turn green when the answer is right. --answers prints the instructor key.',
    appHash: '#/how-to-code',
  },
  {
    id: 'the-lina-book',
    title: 'The Lina Book',
    scope: '8 chapters',
    audience: 'Intermediate and systems learners',
    summary: 'After the Smalltalk Blue Book, it explains Lina in Lina: from live sheets and pacts with laws (93 checks in chapter 4) to a Scheme evaluator and parser.',
    proof: 'Every listing runs in the book.',
    appHash: '#/books',
  },
  {
    id: 'work',
    title: 'Work',
    scope: 'Preface + 9 chapters',
    audience: 'Analysts, operators and small teams',
    summary: 'Tables, spreadsheets, charts, joins, exact decimal money, mileage logs and Schedule C bookkeeping.',
    proof: 'Money carries a unit, and formulas name columns instead of cell coordinates.',
    appHash: '#/books',
  },
  {
    id: 'drawing',
    title: 'Drawing',
    scope: 'Preface + 7 chapters',
    audience: 'Artists, designers and creative coders',
    summary: 'Shapes, oklch color, splines, motion, touch (Respond and Drag), sound synthesis and GPU paint.',
    proof: 'It uses the same 34 keywords as the other books.',
    appHash: '#/books',
  },
];

export const PLATFORM_VOCAB_TIERS = [
  {
    tier: 'Tier 1 · everyday',
    count: '49 words',
    title: 'What you see',
    desc: 'Sheet, card, prose, code, data, check, margin, trail: the words a newcomer needs to read, edit and share a sheet.',
  },
  {
    tier: 'Tiers 2 to 10 · craft and collaboration',
    count: '264 words',
    title: 'Units, tables, drawing, slides and sync',
    desc: 'Physical dimensions, PRQL and Datalog queries, brushes, speaker notes and sealed sync.',
  },
  {
    tier: 'Tiers 11 to 19 · engine and spec',
    count: '214 words',
    title: 'Effects, regions, rollback netcode and traces',
    desc: 'Linked to the 1,269 #r(...) spec rules that compiler diagnostics cite.',
  },
];

export const WEEK1_SNIPPET = `// Week 1: struct, fn, let and float
struct Point { x: float, y: float }

fn distance(a: Point, b: Point) -> float {
  let dx = b.x - a.x;
  let dy = b.y - a.y;
  (dx * dx + dy * dy).sqrt()
}

let p = Point { x: 0.0, y: 0.0 };
let q = Point { x: 3.0, y: 4.0 };
distance(p, q)`;

export const DOMAIN_OPTIN_SNIPPET = `// Later, opt into contextual keywords only when a page needs them
needs {};

let fruit = table {
  name     qty
  "apple"  3
  "pear"   5
};

fn inc_pos(x: int) -> int where x >= 5 ensures result >= 6, result > x {
  x + 1
}`;
