// The /7guis showcase reads the real 7GUIs pages at build time
// (host/web/lessons/7guis/*.memex), so every excerpt on the site is the
// code the page check ran. An excerpt that no longer matches its page
// fails the build instead of drifting.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

const DIR = resolve(process.cwd(), '../host/web/lessons/7guis');

/** A run of lines: from the first line that starts with `from`, up to
 *  the line before one that starts with `before`, or to the fence end. */
interface Cut { from: string; before?: string }

export interface GuiTask {
  no: string;
  slug: string;
  file: string;
  /** the page name in the app's studio book */
  page: string;
  title: string;
  claim: string;
  why: string;
  cuts: Cut[];
  /** a fenced card shown as plain text before the code (the data card) */
  dataCard?: string;
}

export const TASKS: GuiTask[] = [
  {
    no: '1', slug: 'counter', file: '01-counter.memex', page: 'studio/7guis-counter',
    title: 'Counter',
    claim: 'One value and two traits, Draw and Respond.',
    why: 'A press calls respond and writes the new count into the page itself, so the count is saved, shared and undoable.',
    cuts: [{ from: '/// The whole state of the counter' }],
  },
  {
    no: '2', slug: 'temperature', file: '02-temperature.memex', page: 'studio/7guis-temperature',
    title: 'Temperature Converter',
    claim: 'One temperature in kelvin, shown on two scales. A unit slip is a compile error.',
    why: 'Most answers keep two strings and call parseFloat on each keystroke. Here K is a checked dimension, so adding a temperature to a length does not compile.',
    cuts: [{ from: '/// Water freezes' }],
  },
  {
    no: '3', slug: 'flight', file: '03-flight.memex', page: 'studio/7guis-flight',
    title: 'Flight Booker',
    claim: 'The booking rules are plain functions, checked on calendar edge cases.',
    why: 'parse_day refuses 2027-02-29 and accepts 2028-02-29. Book stays off until the return is on or after the departure, and the checks say so.',
    cuts: [
      { from: '/// The day `text` writes', before: '/// A number that grows' },
      { from: '/// True when the booking names', before: '/// What the page says' },
    ],
  },
  {
    no: '4', slug: 'timer', file: '04-timer.memex', page: 'studio/7guis-timer',
    title: 'Timer',
    claim: 'A timer value in seconds, moved on by the page’s own frame loop.',
    why: 'step, with_duration and reset are pure functions checked without a clock. The loop that runs them is six lines.',
    cuts: [
      { from: '/// How long the timer has run', before: '/// How much of the duration' },
      { from: 'let timer = start' },
    ],
  },
  {
    no: '5', slug: 'crud', file: '05-crud.memex', page: 'studio/7guis-crud',
    title: 'CRUD',
    claim: 'Create, update and delete on a roster that is saved in the page.',
    why: 'Each button rewrites the roster in the page document. The change is saved, sent to every open copy and undoable.',
    cuts: [{ from: 'fn create(r: Roster)', before: '/// The roster with the person at `i` chosen' }],
  },
  {
    no: '6', slug: 'circles', file: '06-circles.memex', page: 'studio/7guis-circles',
    title: 'Circle Drawer',
    claim: 'Taps, declarative drags, and undo as a list of earlier values.',
    why: 'drag names the numbers a press may change. The page draws candidates and finds the one under the pointer, so you write no hit-test code.',
    cuts: [{ from: 'impl Drag for Sketch {', before: 'impl Draw for Sketch {' }],
  },
  {
    no: '7', slug: 'cells', file: '07-cells.memex', page: 'studio/7guis-cells',
    title: 'Cells',
    claim: 'A formula language and recalculation in Lina, beside a sheet card.',
    why: 'A reference asks the other cell for its value, so recalculation asks again, and a chain past 100 references reports a cycle.',
    cuts: [
      { from: '/// The value of the cell `at`.', before: '/// The number a value stands for' },
      { from: 'check v("A2")', before: '// Change one cell' },
    ],
  },
  {
    no: '+', slug: 'drag-todo', file: '08-drag-todo.memex', page: 'studio/drag-todo',
    title: 'Drag-and-drop todo board',
    claim: 'Tasks live in a data card. The board keeps their order, and a drag lists where it may end.',
    why: 'Add a row to the tasks table and it appears in Todo. The drag offers every slot in every column. The page draws each one and snaps to the nearest.',
    cuts: [{ from: 'impl Drag for Board {', before: 'let board = Board' }],
    dataCard: 'tasks',
  },
];

function read(file: string): string[] {
  return readFileSync(resolve(DIR, file), 'utf8').split('\n');
}

/** The lines of every ```lina fence, each fence closed by a null. */
function linaLines(lines: string[]): (string | null)[] {
  const out: (string | null)[] = [];
  let inLina = false;
  for (const l of lines) {
    if (!inLina && l.trim() === '```lina') { inLina = true; continue; }
    if (inLina && l.trim() === '```') { inLina = false; out.push(null); continue; }
    if (inLina) out.push(l);
  }
  return out;
}

function cut(file: string, lines: (string | null)[], c: Cut): string {
  const start = lines.findIndex((l) => l !== null && l.startsWith(c.from));
  if (start < 0) throw new Error(`7guis: ${file} has no line starting ${JSON.stringify(c.from)}`);
  const out: string[] = [];
  for (let i = start; i < lines.length; i++) {
    const l = lines[i];
    if (l === null) break;
    if (c.before && i > start && l.startsWith(c.before)) break;
    out.push(l);
  }
  if (c.before && !lines.slice(start).some((l) => l !== null && l.startsWith(c.before!))) {
    throw new Error(`7guis: ${file} has no line starting ${JSON.stringify(c.before)} after ${JSON.stringify(c.from)}`);
  }
  while (out.length && out[out.length - 1].trim() === '') out.pop();
  return out.join('\n');
}

/** The text of the named ```data card. */
function dataCard(file: string, lines: string[], name: string): string {
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].trim() === '```data' && lines[i + 1]?.trim() === name) {
      const end = lines.indexOf('```', i + 1);
      return lines.slice(i + 1, end).join('\n');
    }
  }
  throw new Error(`7guis: ${file} has no data card named ${name}`);
}

export interface GuiStats {
  /** check lines across the page's code cards */
  checks: number;
  /** non-blank, non-comment Lina lines that are not checks or test helpers */
  loc: number;
}

/** Lines of Lina in the page, without blanks, comments and the checks section. */
function stats(lines: string[]): GuiStats {
  const code = linaLines(lines);
  const checks = code.filter((l) => l !== null && l.startsWith('check ')).length;
  // The page's last section is its checks; count the code before it.
  const checksAt = lines.findIndex((l) => l.trim() === '== The checks');
  const body = linaLines(checksAt < 0 ? lines : lines.slice(0, checksAt));
  const loc = body.filter((l) => {
    if (l === null) return false;
    const t = l.trim();
    return t !== '' && !t.startsWith('//') && !t.startsWith('check ');
  }).length;
  return { checks, loc };
}

export interface GuiShown extends GuiTask {
  code: string;
  data?: string;
  stats: GuiStats;
}

export function shownTasks(): GuiShown[] {
  return TASKS.map((t) => {
    const lines = read(t.file);
    const code = linaLines(lines);
    return {
      ...t,
      code: t.cuts.map((c) => cut(t.file, code, c)).join('\n\n'),
      data: t.dataCard ? dataCard(t.file, lines, t.dataCard) : undefined,
      stats: stats(lines),
    };
  });
}

export const INDEX_PAGE = 'studio/7guis';
