// Unit & integration tests for Nina's Spaced Repetition & Mind Palace app:
//   - spaced-kit.lina & algebra-cards-kit.lina checks + live scenes
//   - spaced-rep.memex, spaced-nina.memex, spaced-algebra.memex, mind-palace.memex
//   - Anki .apkg importer (legacy anki2, modern zstd+protobuf anki21b, .memex export,
//     and read-only check on ~/code/coop/bsn.apkg when present)

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { DatabaseSync } from "node:sqlite";
import { fileURLToPath } from "node:url";
import { zstdCompressSync } from "node:zlib";
import { zipSync } from "fflate";
import {
  ankiIntervalToFibStage,
  decodeMediaEntriesProtobuf,
  exportDeckToNinaLit,
  extractFirstImgSrc,
  fibInterval,
  isZstdFrame,
  parseApkgBytes,
  stripHtml,
  type SqliteDb,
} from "../src/anki-import.ts";
import { assembleSource } from "../src/assemble.ts";

function openNodeSqlite(bytes: Uint8Array): SqliteDb {
  const db = new DatabaseSync(":memory:");
  db.deserialize(bytes);
  return {
    query(sql: string): unknown[][] {
      const stmt = db.prepare(sql);
      const rows = stmt.all() as Record<string, unknown>[];
      return rows.map((row) => Object.values(row));
    },
    close(): void {
      db.close();
    },
  };
}

async function parseApkgFile(filePath: string) {
  const buf = readFileSync(filePath);
  return parseApkgBytes(new Uint8Array(buf.buffer, buf.byteOffset, buf.byteLength), openNodeSqlite);
}
import { parseChapter } from "../src/chapter.ts";

const web = join(dirname(fileURLToPath(import.meta.url)), "..");

let failed = 0;
function check(name: string, ok: boolean, detail = "") {
  console.log(`${ok ? "✅" : "❌"} ${name}${ok || !detail ? "" : `. ${detail}`}`);
  if (!ok) failed++;
}

// ── 1. TypeScript Fibonacci & Anki credit parity ─────────────────────

const expectedFib = [1, 2, 3, 5, 8, 13, 21, 34, 55, 89, 144, 233];
check(
  "fibInterval matches 12-stage Fibonacci cadence",
  expectedFib.every((v, i) => fibInterval(i) === v),
);
check("ankiIntervalToFibStage maps 1d -> 0", ankiIntervalToFibStage(1) === 0);
check("ankiIntervalToFibStage maps 14d -> 5 (13d)", ankiIntervalToFibStage(14) === 5);
check("ankiIntervalToFibStage maps 35d -> 7 (34d)", ankiIntervalToFibStage(35) === 7);
check("ankiIntervalToFibStage maps 100d -> 9 (89d)", ankiIntervalToFibStage(100) === 9);
check(
  "stripHtml & extractFirstImgSrc clean Anki note fields",
  stripHtml('<div>What is <b>#m.x</b>?<br><img src="fig1.png"></div>') === "What is #m.x?" &&
    extractFirstImgSrc('<img src="fig1.png" alt="ok">') === "fig1.png",
);

// ── 2. Synthetic legacy Anki 2.0 (.anki2) round-trip ─────────────────

function makeLegacyApkg(): Uint8Array {
  const db = new DatabaseSync(":memory:");
  db.exec(`
    CREATE TABLE col (id integer primary key, decks text, models text);
    CREATE TABLE notes (id integer primary key, mid integer, flds text, tags text);
    CREATE TABLE cards (id integer primary key, nid integer, did integer, odid integer, due integer, ivl integer, factor integer);
  `);
  const decksJson = JSON.stringify({
    "1": { id: 1, name: "Default" },
    "42": { id: 42, name: "Marriage Epiphanies" },
  });
  db.prepare("INSERT INTO col (id, decks, models) VALUES (1, ?, '{}')").run(decksJson);
  db.prepare("INSERT INTO notes (id, mid, flds, tags) VALUES (?, 1, ?, ?)").run(
    101,
    'What resets an argument fast?\x1fPause 20 seconds and ask "what do you need right now?" <img src="calm.png">',
    "marriage habit",
  );
  db.prepare("INSERT INTO notes (id, mid, flds, tags) VALUES (?, 1, ?, ?)").run(
    102,
    "Weekly Sunday walk ritual\x1fNo phones for 30 minutes along the river.",
    "ritual",
  );
  db.prepare(
    "INSERT INTO cards (id, nid, did, odid, due, ivl, factor) VALUES (1001, 101, 42, 0, 5, 22, 2500)",
  ).run();
  db.prepare(
    "INSERT INTO cards (id, nid, did, odid, due, ivl, factor) VALUES (1002, 102, 42, 0, 10, 60, 2600)",
  ).run();
  const sqlBytes = db.serialize();
  db.close();

  const fakePng = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  return zipSync({
    "collection.anki2": sqlBytes,
    media: new TextEncoder().encode(JSON.stringify({ "0": "calm.png" })),
    "0": fakePng,
  });
}

const legacyDecks = await parseApkgBytes(makeLegacyApkg(), openNodeSqlite);
check("legacy .apkg parses 1 non-empty deck", legacyDecks.length === 1 && legacyDecks[0].name === "Marriage Epiphanies");
check("legacy .apkg extracts 2 cards with Fibonacci stages", legacyDecks[0].cards.length === 2 && legacyDecks[0].cards[0].fibStage === 6 && legacyDecks[0].cards[1].fibStage === 8);
check(
  "legacy .apkg extracts media bytes and resolves img src",
  legacyDecks[0].cards[0].imageName === "calm.png" && legacyDecks[0].mediaBytesByName["calm.png"]?.[0] === 0x89,
);

// ── 3. Synthetic modern Anki 23+ (.anki21b zstd + protobuf media) ────

function encodeVarint(n: number): number[] {
  const out: number[] = [];
  let v = n >>> 0;
  while (v >= 0x80) {
    out.push((v & 0x7f) | 0x80);
    v >>>= 7;
  }
  out.push(v);
  return out;
}

function encodeMediaEntriesProto(names: string[]): Uint8Array {
  const out: number[] = [];
  const enc = new TextEncoder();
  for (const name of names) {
    const nb = enc.encode(name);
    const entry = [0x0a, ...encodeVarint(nb.length), ...nb];
    out.push(0x0a, ...encodeVarint(entry.length), ...entry);
  }
  return new Uint8Array(out);
}

function makeModernApkg(): Uint8Array {
  const db = new DatabaseSync(":memory:");
  db.exec(`
    CREATE TABLE decks (id integer primary key, name text);
    CREATE TABLE notes (id integer primary key, mid integer, flds text, tags text);
    CREATE TABLE cards (id integer primary key, nid integer, did integer, odid integer, due integer, ivl integer, factor integer);
  `);
  db.prepare("INSERT INTO decks (id, name) VALUES (1, 'Default')").run();
  db.prepare("INSERT INTO decks (id, name) VALUES (99, 'Physics\x1fOptics')").run();
  db.prepare("INSERT INTO notes (id, mid, flds, tags) VALUES (201, 1, ?, 'optics')").run(
    'Snell law\x1fn1 sin(theta1) = n2 sin(theta2) <img src="prism.jpg">',
  );
  db.prepare(
    "INSERT INTO cards (id, nid, did, odid, due, ivl, factor) VALUES (2001, 201, 99, 0, 1, 35, 2500)",
  ).run();
  const sqlBytes = new Uint8Array(db.serialize());
  db.close();
  // Simulate Anki 23+ WAL-mode SQLite header flags (bytes 18-19 = 2, 2)
  sqlBytes[18] = 2;
  sqlBytes[19] = 2;

  const fakeJpg = new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10]);
  const protoMedia = encodeMediaEntriesProto(["prism.jpg"]);
  return zipSync({
    "collection.anki21b": new Uint8Array(zstdCompressSync(sqlBytes)),
    media: new Uint8Array(zstdCompressSync(protoMedia)),
    "0": new Uint8Array(zstdCompressSync(fakeJpg)),
  });
}

const protoTest = decodeMediaEntriesProtobuf(encodeMediaEntriesProto(["a.png", "b.jpg"]));
check("protobuf MediaEntries decoder round-trips names", protoTest.length === 2 && protoTest[0] === "a.png" && protoTest[1] === "b.jpg");

const modernDecks = await parseApkgBytes(makeModernApkg(), openNodeSqlite);
check(
  "modern anki21b .apkg decompresses zstd SQLite (with WAL patch) and normalizes deck separator",
  modernDecks.length === 1 && modernDecks[0].name === "Physics :: Optics" && modernDecks[0].cards.length === 1,
);
check(
  "modern anki21b .apkg maps 35d interval -> stage 7 and decompresses zstd media",
  modernDecks[0].cards[0].fibStage === 7 &&
    modernDecks[0].mediaBytesByName["prism.jpg"]?.[0] === 0xff &&
    !isZstdFrame(modernDecks[0].mediaBytesByName["prism.jpg"]),
);

// ── 4. Optional read-only check on ~/code/coop/bsn.apkg ──────────────

const coopBsn = join(homedir(), "code", "coop", "bsn.apkg");
if (existsSync(coopBsn)) {
  const bsnDecks = await parseApkgFile(coopBsn);
  const allCards = bsnDecks.flatMap((d) => d.cards);
  check("read-only ~/code/coop/bsn.apkg parses all 349 cards", allCards.length === 349, `got ${allCards.length}`);
  const needle = "A Full Liquid diet would include Clear Liquid + which of the following?";
  check(
    "read-only bsn.apkg finds expected nutrition question",
    allCards.some((c) => c.front.includes(needle) || c.rawFront.includes(needle)),
  );
  const mediaEntries = Object.values(bsnDecks[0]?.mediaBytesByName ?? {});
  const rawImages = mediaEntries.filter(
    (b) => !isZstdFrame(b) && ((b[0] === 0xff && b[1] === 0xd8) || (b[0] === 0x89 && b[1] === 0x50)),
  );
  check("read-only bsn.apkg decompresses embedded JPEG/PNG media", rawImages.length >= 10, `got ${rawImages.length}`);
} else {
  console.log("ℹ️  skipping ~/code/coop/bsn.apkg read-only check (file not present)");
}

// ── 5. Real Nina WASM verification of all kits, pages, & exported .memex ─

const wasmPath = join(web, "../wasm/pkg/literate_wasm_bg.wasm");
const { default: initWasm, PageHandle } = await import("../../wasm/pkg/literate_wasm.js");
await initWasm({ module_or_path: readFileSync(wasmPath) });
const handle = new PageHandle();

const resolveInclude = (name: string): string | null => {
  for (const dir of ["games", "lessons"]) {
    const p = join(web, dir, `${name}.lina`);
    if (existsSync(p)) return readFileSync(p, "utf8");
  }
  return null;
};

function verifyLitText(label: string, litText: string, expectedScenes: string[] = []) {
  const cards = parseChapter(litText);
  const own = cards
    .map((c) => (c.kind === "code" ? c.text : ""))
    .filter(Boolean)
    .join("\n\n");
  const { src, missing } = assembleSource(
    cards.map((c, i) => ({ id: `c${i}`, kind: c.kind, text: c.text })),
    own,
    resolveInclude,
  );
  check(`${label}: no missing includes`, missing.length === 0, missing.join(", "));
  const rep = JSON.parse(handle.runChecksSource(src)) as {
    compileError?: string;
    results?: { ok: boolean; name?: string; message?: string; line?: number }[];
  };
  check(`${label}: compiles cleanly`, !rep.compileError, rep.compileError ?? "");
  const results = rep.results ?? [];
  const failing = results.filter((r) => !r.ok);
  check(
    `${label}: all ${results.length} check lines pass`,
    results.length > 0 && failing.length === 0,
    failing.map((f) => `line ${f.line}: ${f.message ?? f.name}`).join("; "),
  );

  if (expectedScenes.length > 0) {
    const live = JSON.parse(handle.liveDrawsSource(src)) as {
      compileError?: string;
      scenes?: { name: string; prims?: unknown[] }[];
    };
    const sceneMap = new Map((live.scenes ?? []).map((s) => [s.name, s.prims?.length ?? 0]));
    for (const sname of expectedScenes) {
      const count = sceneMap.get(sname) ?? 0;
      check(`${label}: live scene '${sname}' draws prims`, count > 5, `got ${count} prims`);
    }
  }
}

for (const kitName of ["spaced-kit", "algebra-cards-kit"]) {
  const srcRaw = readFileSync(join(web, "lessons", `${kitName}.lina`), "utf8");
  const { src, missing } = assembleSource([{ id: "c0", kind: "code", text: srcRaw }], srcRaw, resolveInclude);
  check(`${kitName}.lina: no missing includes`, missing.length === 0, missing.join(", "));
  const rep = JSON.parse(handle.runChecksSource(src)) as {
    compileError?: string;
    results?: { ok: boolean; line?: number; message?: string }[];
  };
  check(`${kitName}.lina: compiles cleanly`, !rep.compileError, rep.compileError ?? "");
  const results = rep.results ?? [];
  const failing = results.filter((r) => !r.ok);
  check(
    `${kitName}.lina: all ${results.length} checks pass`,
    results.length > 0 && failing.length === 0,
    failing.map((f) => `line ${f.line}: ${f.message}`).join("; "),
  );
}

verifyLitText("spaced-rep.memex", readFileSync(join(web, "lessons/spaced-rep.memex"), "utf8"), ["live_wagon_chart"]);
verifyLitText("spaced-nina.memex", readFileSync(join(web, "lessons/spaced-nina.memex"), "utf8"), ["live_nina_deck"]);
verifyLitText("spaced-algebra.memex", readFileSync(join(web, "lessons/spaced-algebra.memex"), "utf8"), [
  "live_algebra_studio",
  "live_parabola_widget",
  "live_complete_square_widget",
]);
verifyLitText("mind-palace.memex", readFileSync(join(web, "lessons/mind-palace.memex"), "utf8"), ["live_palace_walker"]);

// Verify that a generated Anki-imported .memex page compiles and passes all its own checks in Nina!
const generatedLit = exportDeckToNinaLit(legacyDecks[0], { dailySec: 10 });
verifyLitText("exported Anki .memex page", generatedLit, ["live_imported_deck"]);

// Verify pure-Lina CLI importer (`tools/memex anki`) self-test passes too!
const repoRoot = join(web, "../..");
const ankiSelfTest = execFileSync(
  join(repoRoot, "tools/lina"),
  ["run", join(repoRoot, "tools/memex-anki/anki-import.lina"), "--", "--self-test"],
  { cwd: repoRoot, encoding: "utf8" },
);
check("pure-Lina tools/memex anki --self-test passes", ankiSelfTest.includes("all 9 checks passed"), ankiSelfTest.trim());

if (failed > 0) {
  console.error(`\n❌ ${failed} spaced-rep test(s) failed`);
  process.exit(1);
}
console.log("\n✅ All spaced-rep, algebra, mind-palace, and Anki importer tests passed!");
