// node test/books.test.ts. The books (docs/how-to-code.md,
// docs/memex-book.memex, docs/memex-at-work.memex) through the real wasm. For each chapter:
// - solved (each exercise's answer in its stub's place), it compiles and
//   every check passes, so each exercise is proved solvable;
// - as the reader gets it (stubs), it still compiles, and each exercise
//   has at least one red check, so no stub already solves its exercise;
// - every prose card typesets.
import {
  readFileSync,
  readdirSync,
  existsSync,
  mkdtempSync,
  copyFileSync,
  writeFileSync,
} from "node:fs";
import { execFileSync } from "node:child_process";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { PageHandle } from "../../wasm/pkg/literate_wasm.js";
import {
  parseChapter,
  solvedText,
  plantedText,
  type ChapterCard,
} from "../src/chapter.ts";
import { parseMcq, parseAnswer, graded } from "../src/wbkit.ts";
import { expandProtocols } from "../src/protocolkit.ts";
import { assembleSource } from "../src/assemble.ts";
import { usesLiveEnv, envPrelude } from "../src/liveenv.ts";
import { indexMarks, indexMarksToTypst } from "../src/indexkit.ts";
import { FIG_PRELUDE } from "../src/figbox.ts";
import { includeNames } from "../src/includes.ts";
import { useTarget } from "../src/pins.ts";

const web = join(dirname(fileURLToPath(import.meta.url)), "..");
const contentOnly = process.argv.includes("--content-only");
const page = contentOnly ? null : await openPage();

/// The shipped-page resolver books compile against in the live app. A
/// loose `lessons/foo-kit.lina` file is not enough: a fresh desk can
/// only include a page the bundle forges. Content-only mode has no
/// project wasm and stays a content check, so this fidelity check is
/// part of the full run.
let shippedSpec: ((name: string) => { name: string } | undefined) | null = null;
if (page) {
  const { server } = await import("./bundleharness.ts");
  const bundle = await server.ssrLoadModule("/src/bundle.ts");
  shippedSpec = bundle.bundleSpecByName;
}

function walkPkgFiles(dir: string, prefix: string, cb: (rel: string, data: Uint8Array) => void) {
  for (const ent of readdirSync(dir, { withFileTypes: true })) {
    const full = join(dir, ent.name);
    const rel = prefix ? `${prefix}/${ent.name}` : ent.name;
    if (ent.isDirectory()) walkPkgFiles(full, rel, cb);
    else if (ent.isFile()) cb(rel, new Uint8Array(readFileSync(full)));
  }
}

async function openPage() {
  const wasm = await import("../../wasm/pkg/literate_wasm.js");
  await wasm.default({
    module_or_path: readFileSync(join(web, "../wasm/pkg/literate_wasm_bg.wasm")),
  });
  const pkgRoot = join(web, "public/typst-packages");
  const manifestPath = join(pkgRoot, "manifest.json");
  if (existsSync(manifestPath) && typeof wasm.typesetAddPackageFile === "function") {
    const manifest = JSON.parse(readFileSync(manifestPath, "utf8"));
    for (const p of manifest.packages ?? []) {
      const dir = join(pkgRoot, p.namespace, p.name, p.version);
      if (!existsSync(dir)) continue;
      walkPkgFiles(dir, "", (rel, data) => wasm.typesetAddPackageFile(p.spec, rel, data));
    }
  }
  return new wasm.PageHandle();
}

let failed = 0;
const check = (name: string, ok: boolean, detail = "") => {
  console.log(
    `${ok ? "✅" : "❌"} ${name}${ok || !detail ? "" : `. ${detail}`}`,
  );
  if (!ok) failed++;
};
const resolve = (name: string): string | null => {
  for (const dir of ["games", "lessons"]) {
    const p = join(web, dir, `${name}.lina`);
    if (existsSync(p)) return readFileSync(p, "utf8");
  }
  return null;
};

/// Run the chapter's code cards (each through `text`), and give each
/// check's verdict with the card it sits in.
function run(page: PageHandle, cards: ChapterCard[], text: (c: ChapterCard) => string) {
  const MARK = (i: number) => `// @@book-card ${i}`;
  const own = cards
    .map((c, i) => (c.kind === "code" ? `${MARK(i)}\n${text(c)}` : ""))
    .filter(Boolean)
    // two newlines between cards, as assembleSource's cardCuts counts them
    .join("\n\n");
  const { src } = assembleSource(
    // the same text `own` holds, marker included, so includes splice at
    // the card they're written in
    cards.map((c, i) => ({
      id: `c${i}`,
      kind: c.kind,
      text: c.kind === "code" ? `${MARK(i)}\n${text(c)}` : text(c),
    })),
    own,
    resolve,
  );
  const lines = src.split("\n");
  const cardOf = (line: number) => {
    for (let l = line - 1; l >= 0; l--) {
      const m =
        /^\/\/ @@book-card (\d+)$/.exec(lines[l]) ??
        /^\/\/ wb-card c(\d+)$/.exec(lines[l]);
      if (m) return +m[1];
    }
    return -1;
  };
  const rep = JSON.parse(page.runChecksSource(src));
  const results = (rep.results ?? []).map(
    (r: { ok: boolean; line: number; name: string; message: string }) => ({
      ...r,
      card: cardOf(r.line),
    }),
  );
  return { error: rep.compileError as string | undefined, results, src };
}

// BOOK_DIR=lessons/work runs one book. Drawing with Nina 3.2 moves a
// Curve's knot as a drag does: r[verify program.livelit.spline.color]
const DIRS = process.env.BOOK_DIR
  ? [process.env.BOOK_DIR]
  : ["lessons/htc", "lessons/book", "lessons/work", "lessons/art", "lessons/onramp", "lessons/applied", "lessons/guide", "lessons/essays", "lessons/alphabet"];
for (const dir of DIRS) {
  const found = readdirSync(join(web, dir)).filter((f) => f.endsWith(".memex")).sort();
  // a book with no chapter checks nothing, so it must fail
  check(`${dir}: the scan finds chapters`, found.length > 0);
  for (const f of found) {
    const name = `${dir.split("/")[1]}/${f}`;
    const lit = readFileSync(join(web, dir, f), "utf8");
    const kits: Record<string, string> = {};
    for (const m of lit.matchAll(/^```protocol\n\s*\w+\s+from\s+([\w-]+)/gm))
      kits[m[1]] =
        m[1] === "std"
          ? readFileSync(join(web, "../../lina/crates/library/src/approx.lina"), "utf8")
          : (resolve(m[1]) ?? "");
    const cards = parseChapter(expandProtocols(lit, kits));

    // code that prints: no line wider than the printed column
    const wide: string[] = [];
    let inCode = false;
    lit.split("\n").forEach((l, i) => {
      if (/^```(mimas|exercise|listing)\s*$/.test(l)) inCode = true;
      else if (/^```\s*$/.test(l)) inCode = false;
      else if (inCode && [...l].length > 80) wide.push(`line ${i + 1}`);
    });
    check(`${name}: code lines fit 80 columns`, !wide.length, wide.join(", "));

    if (shippedSpec) {
      const missing = new Set<string>();
      for (const c of cards) {
        if (c.kind !== "code") continue;
        for (const raw of includeNames(c.text)) {
          const t = useTarget(raw);
          if (t.kind === "live" && !shippedSpec(t.name)) missing.add(raw);
        }
      }
      check(
        `${name}: every live include is a shipped page`,
        !missing.size,
        [...missing].join(", "),
      );
    }

    // a chapter of prose alone (a preface) has nothing to run
    // a page with tables, charts, cells or controls compiles, checks or none
    const hasCode = cards.some((c) => c.kind === "code");
    let solvedSrc: string | undefined;
    if (
      !cards.some((c) =>
        ["code", "data", "widget", "mcq", "answer"].includes(c.kind),
      )
    ) {
      check(`${name}: prose only`, true);
    } else if (page) {
      const solved = run(page, cards, solvedText);
      solvedSrc = solved.src;
      check(
        `${name}: solved, it compiles`,
        !solved.error,
        solved.error?.split("\n").slice(0, 7).join(" / "),
      );
      const bad = solved.results.filter((r: { ok: boolean }) => !r.ok);
      check(
        `${name}: solved, ${solved.results.length} checks pass`,
        (solved.results.length > 0 || !hasCode) && !bad.length,
        bad
          .map(
            (b: { name: string; message: string }) => `${b.name}: ${b.message}`,
          )
          .slice(0, 3)
          .join(" | "),
      );

      const exercises = cards
        .map((c, i) => [c, i] as const)
        .filter(([c]) => c.answer !== undefined);
      if (exercises.length) {
        // the reader's page holds the planted grammar — answers inside,
        // picks and responses empty — so its grading checks start red
        const reader = run(page, cards, plantedText);
        check(
          `${name}: the reader's page compiles`,
          !reader.error,
          reader.error?.split("\n")[0],
        );
        for (const [c, i] of exercises) {
          const mine = reader.results.filter(
            (r: { card: number }) => r.card === i,
          );
          check(
            `${name}: exercise "${c.text.split("\n")[0].slice(0, 40)}" starts red`,
            mine.length > 0 && mine.some((r: { ok: boolean }) => !r.ok),
            `${mine.length} checks, none fail`,
          );
          check(
            `${name}: exercise card ${i} has an answer`,
            !!c.answer?.trim(),
          );
        }
      }
    }
    // workbook cells: the planted grammar parses, the key is a real
    // option, and the card's own grading reads the marks it writes
    for (const c of cards) {
      if (c.kind === "mcq") {
        const m = parseMcq(plantedText(c));
        const title = c.text.split("\n")[0].slice(0, 40);
        check(
          `${name}: mcq "${title}" parses with its key in the options`,
          !!m && m.options.length >= 2 && m.answer.every((a) => m.options.some((o) => o.key === a)),
          m ? `answer "${m.answer}" vs keys ${m.options.map((o) => o.key)}` : "no parse",
        );
        if (m) {
          const solved = parseMcq(solvedText(c));
          check(
            `${name}: mcq "${title}" solved grades right`,
            !!solved && solved.pick !== null && solved.answer.includes(solved.pick),
          );
        }
      } else if (c.kind === "answer") {
        const a = parseAnswer(plantedText(c));
        const title = c.text.split("\n")[0].slice(0, 40);
        check(`${name}: answer "${title}" parses`, !!a);
        if (a) {
          const solved = parseAnswer(solvedText(c));
          check(
            `${name}: answer "${title}" solved grades right`,
            !!solved && graded(solved) === "right",
            solved ? `graded "${graded(solved)}"` : "no parse",
          );
        }
      }
    }
    if (!page) continue;
    const prose = cards.filter((c) => c.kind === "prose");
    // `#m.name` cards read the page's live bindings: typeset them with
    // the same `#let m = (…)` prelude the app splices in (solved env).
    const envPre =
      prose.some((c) => usesLiveEnv(c.text)) && solvedSrc
        ? envPrelude(
            JSON.parse(page.liveDrawsSource(solvedSrc, null, false, true))
              .env,
            undefined,
            cards,
          )
        : "";
    const badProse = prose
      .map((c) => [
        c.text.slice(0, 30),
        JSON.parse(
          page.typesetMarkup(
            FIG_PRELUDE + (usesLiveEnv(c.text) ? envPre + c.text : c.text),
            820,
            "#1b1b1b",
            4,
          ),
        ).error,
      ])
      .filter((r) => r[1]);
    check(
      `${name}: ${prose.length} prose cards typeset`,
      !badProse.length,
      JSON.stringify(badProse).slice(0, 200),
    );
  }
}
// r[verify app.print.index] — a book whose sources carry `// index[…]`
// marks ends with an index whose every entry resolves to a printed
// page. The probe typesets each chapter's prose the way print-chapter
// does, then asks index-entries() (scripts/print.typ) for the data —
// the terms, each with the pages typst measured for it.
for (const dir of DIRS) {
  const lits = readdirSync(join(web, dir))
    .filter((f) => f.endsWith(".memex"))
    .sort();
  const marked = lits
    .map(
      (f) =>
        [f, indexMarks(readFileSync(join(web, dir, f), "utf8"))] as const,
    )
    .filter(([, t]) => t.length);
  if (!marked.length) continue;
  const name = `${dir.split("/")[1]}/index`;
  const terms = [...new Set(marked.flatMap(([, t]) => t))];
  check(
    `${name}: ${terms.length} index entries (>= 150)`,
    terms.length >= 150,
  );
  if (contentOnly) continue;

  const tmp = mkdtempSync(join(tmpdir(), "book-index-"));
  copyFileSync(join(web, "scripts/print.typ"), join(tmp, "print.typ"));
  const parts: string[] = [];
  for (const [f] of marked) {
    const lit = readFileSync(join(web, dir, f), "utf8");
    for (const c of parseChapter(expandProtocols(lit, {})))
      if (c.kind === "prose") parts.push(indexMarksToTypst(c.text));
    parts.push("#pagebreak()");
  }
  writeFileSync(
    join(tmp, "probe.typ"),
    `#import "print.typ": *\n#show: book-style.with("probe")\n${parts.join("\n")}\n`,
  );
  let entries: [string, number[]][] | null = null;
  try {
    entries = JSON.parse(
      execFileSync(
        "typst",
        [
          "eval",
          'import "print.typ": index-entries; index-entries()',
          "--in",
          join(tmp, "probe.typ"),
          "--root",
          tmp,
        ],
        { encoding: "utf8" },
      ),
    );
  } catch {
    // a typst compile error lands here; the check below names it
  }
  check(`${name}: probe compiles, entries query back`, entries !== null);
  if (entries) {
    const qTerms = entries.map(([t]) => t);
    check(
      `${name}: every marked term has an entry`,
      qTerms.length === terms.length && terms.every((t) => qTerms.includes(t)),
      `queried ${qTerms.length} of ${terms.length}`,
    );
    const bad = entries.filter(
      ([, ps]) =>
        !Array.isArray(ps) ||
        !ps.length ||
        ps.some((p) => !Number.isInteger(p) || p < 1),
    );
    check(
      `${name}: every entry resolves to a page`,
      !bad.length,
      bad.map(([t]) => t).join(", "),
    );
    const sorted = [...qTerms].sort((a, b) =>
      a.toLowerCase().localeCompare(b.toLowerCase()),
    );
    check(
      `${name}: entries sorted case-blind`,
      JSON.stringify(qTerms) === JSON.stringify(sorted),
      qTerms.find((t, i) => t !== sorted[i]) ?? "",
    );
  }
}

console.log(failed ? `${failed} failed` : "books: all ok");
process.exit(failed ? 1 : 0);
