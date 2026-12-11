"""Unit tests for the clipboard page's projection and its clipd daemon.

    python3 -B -m unittest discover -s host/quick/clipboard -p 'test_*.py'

Each run tangles clipboard.memex into a temp dir and imports the projected
clipd.py, so the tests exercise the page, not a hand-kept copy. The live
proofs (the Swift binary, a real thin) are in prove.py.
"""
import gzip
import hashlib
import importlib.util
import os
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import tangle  # noqa: E402

PAGE_TEXT = open(os.path.join(HERE, "clipboard.memex")).read()
OUT = tempfile.mkdtemp(prefix="clipd-test-")
FILES = tangle.tangle(PAGE_TEXT)
for _n, _src in FILES.items():
    with open(os.path.join(OUT, _n), "w") as _f:
        _f.write(_src)
os.makedirs(os.path.expanduser("~/.nina/bridge"), exist_ok=True)
_spec = importlib.util.spec_from_file_location("clipd", os.path.join(OUT, "clipd.py"))
clipd = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(clipd)

SECRET = "hunter2-correct-horse-SECRET"


def put(path, data):
    with open(path, "wb") as f:
        f.write(data.encode() if isinstance(data, str) else data)


class FakeBridge:
    """The agent ops clipd uses, over an in-memory page set."""

    def __init__(self):
        self.pages = {}
        self.blobs = {}
        self.seq = 0

    def issue(self, op, a):
        if op == "create":
            self.pages.setdefault(a["name"], [])
            return {"ok": True}
        if op == "pages":
            return {"pages": [{"name": n} for n in self.pages]}
        if op == "putblob":
            import base64
            data = base64.b64decode(a["data"])
            h = hashlib.sha256(data).hexdigest()
            self.blobs[h] = data
            return {"ok": True, "token": "blob:" + h}
        page = self.pages.setdefault(a["page"], [])
        if op in ("insert", "insert_once"):
            self.seq += 1
            card = {"id": f"{self.seq:08d}-card", "kind": a.get("kind", "md"), "text": a["text"],
                    "props": {}, "x": 0, "y": self.seq}
            page.append(card)
            return {"ok": True, "id": card["id"]}
        card = next(c for c in page if c["id"] == a["card"])
        if op == "prop":
            card["props"][a["key"]] = a["value"]
        elif op == "write":
            card["text"] = a["text"]
        elif op == "delete":
            page.remove(card)
        return {"ok": True, "id": card["id"]}

    def cards(self, page):
        if page not in self.pages:
            raise RuntimeError(f"no page {page!r}")
        return [dict(c) for c in self.pages[page]]

    def dump(self):
        return repr(self.pages)


def clip(i, size, **kw):
    c = {"id": f"c{i}", "kind": "file", "token": f"blob:{i:064x}", "token_hash": f"{i:064x}",
         "bytes": size, "raw": size, "b3": f"{i:064x}", "name": f"f{i}.bin", "app": "", "path": "",
         "ts": 1000.0 + i}
    c.update(kw)
    return c


def policy(rules):
    return clipd.parse_rules([f"{clipd.FENCE}rules\n{rules}\n{clipd.FENCE}"])


class Tangle(unittest.TestCase):
    def test_projects_two_files_deterministically(self):
        self.assertEqual(list(FILES), ["clipwatch.swift", "clipd.py"])
        self.assertEqual(tangle.tangle(PAGE_TEXT), FILES)

    def test_illustration_blocks_project_nowhere(self):
        self.assertNotIn("swiftc -O", FILES["clipd.py"])

    def test_nina_card_split_rejoins_to_the_same_projection(self):
        rejoined = "\n\n".join(tangle.chapters(PAGE_TEXT)) + "\n"
        self.assertEqual(tangle.tangle(rejoined), FILES)

    def test_secret_test_precedes_every_data_read(self):
        src = FILES["clipwatch.swift"]
        tick = src[src.index("func tick()"):]
        first_read = min(tick.index(k) for k in ("readObjects", "imageData()", "board.string"))
        self.assertLess(tick.index("isConcealed(types)"), first_read)


class Rules(unittest.TestCase):
    def test_seed_rules_parse_clean(self):
        p = clipd.parse_rules([clipd.SEED])
        self.assertEqual((p.budget, p.item_cap, p.errors), (clipd.GiB, 8 * clipd.MiB, []))
        self.assertEqual([r.src for r in p.rules], ["skip into-nina"])

    def test_prose_outside_fences_is_ignored(self):
        p = clipd.parse_rules(["pin kind image\nbudget 1KiB"])
        self.assertEqual((p.rules, p.budget), ([], clipd.DEFAULT_BUDGET))

    def test_errors_are_reported_not_fatal(self):
        p = policy("budget lots\nkeep kind image\nitem-cap 64MiB\npin kind image")
        self.assertEqual(len(p.errors), 3)
        self.assertEqual(p.item_cap, clipd.HARD_CAP)
        self.assertEqual(len(p.rules), 1)

    def test_sizes(self):
        self.assertEqual(clipd.parse_size("1GiB"), 1 << 30)
        self.assertEqual(clipd.parse_size("1.5 MB"), 1_500_000)
        self.assertEqual(clipd.parse_size("12"), 12)

    def test_matchers(self):
        p = policy("pin ext .dmg iso size > 1KiB app com.figma.*")
        r = p.rules[0]
        self.assertTrue(r.matches(clip(1, 2048, name="x.ISO", app="com.figma.Desktop"), set(), 0))
        self.assertFalse(r.matches(clip(1, 512, name="x.iso", app="com.figma.Desktop"), set(), 0))
        self.assertFalse(r.matches(clip(1, 2048, name="x.iso", app="com.apple.Preview"), set(), 0))
        old = policy("shed older 2d").rules[0]
        self.assertTrue(old.matches(clip(1, 1, ts=0), set(), 3 * 86400))
        self.assertFalse(old.matches(clip(1, 1, ts=0), set(), 86400))


class Plan(unittest.TestCase):
    def test_sheds_largest_unpinned_until_under_budget(self):
        clips = [clip(1, 100), clip(2, 250, name="keep-me"), clip(3, 120), clip(4, 50)]
        actions, rep = clipd.plan(clips, policy("budget 300\npin name keep-*"), now=0)
        self.assertEqual([a["clips"][0]["id"] for a in actions], ["c3", "c1"])
        self.assertEqual((rep["before"], rep["after"], rep["pinned"]), (520, 300, 1))
        self.assertFalse(rep["over_budget_pinned"])

    def test_shed_rule_goes_first(self):
        clips = [clip(1, 100), clip(2, 10, name="a.dmg"), clip(3, 120)]
        actions, _ = clipd.plan(clips, policy("budget 200\nshed ext .dmg"), now=0)
        self.assertEqual([a["clips"][0]["id"] for a in actions], ["c2", "c3"])

    def test_equal_sizes_shed_oldest_first(self):
        actions, _ = clipd.plan([clip(5, 100), clip(2, 100)], policy("budget 100"), now=0)
        self.assertEqual([a["clips"][0]["id"] for a in actions], ["c2"])

    def test_skip_beats_pin(self):
        actions, _ = clipd.plan([clip(1, 10, app="com.bank")],
                                policy("pin kind file\nskip app com.bank"), now=0)
        self.assertEqual([a["verb"] for a in actions], ["drop"])

    def test_shared_token_counts_once_and_sheds_together(self):
        a, b = clip(1, 100, id="x"), clip(1, 100, id="y")
        actions, rep = clipd.plan([a, b, clip(2, 30)], policy("budget 50"), now=0)
        self.assertEqual(rep["before"], 130)
        self.assertEqual(sorted(c["id"] for c in actions[0]["clips"]), ["x", "y"])

    def test_only_pins_left_stays_over_and_says_so(self):
        actions, rep = clipd.plan([clip(1, 100), clip(2, 100)], policy("budget 50\npin kind file"), now=0)
        self.assertEqual(actions, [])
        self.assertTrue(rep["over_budget_pinned"])

    def test_into_nina_drops_bytes_held_elsewhere(self):
        c = clip(1, 10, b3="ab" * 32)
        actions, _ = clipd.plan([c, clip(2, 10)], policy("skip into-nina"), held={"ab" * 32}, now=0)
        self.assertEqual([(a["verb"], a["clips"][0]["id"]) for a in actions], [("drop", "c1")])


class Daemon(unittest.TestCase):
    def setUp(self):
        self.b = FakeBridge()
        self.d = clipd.Daemon(self.b)
        self.tmp = tempfile.mkdtemp(prefix="clipd-d-")

    def page(self):
        return self.b.pages.get(clipd.PAGE, [])

    def test_concealed_never_content_and_spool_removed_unread(self):
        spool = os.path.join(self.tmp, "x.png")
        put(spool, SECRET)
        self.d.handle({"ts": 1, "kind": "concealed", "text": SECRET, "spool": spool})
        self.d.handle({"ts": 2, "kind": "text", "text": SECRET,
                       "types": ["public.utf8-plain-text", "org.nspasteboard.ConcealedType"]})
        self.d.handle({"ts": 3, "kind": "image", "spool": spool, "bytes": 5, "b3": "00" * 32,
                       "types": ["public.png", "com.agilebits.onepassword"]})
        self.assertNotIn(SECRET, self.b.dump())
        self.assertEqual(self.b.blobs, {})
        self.assertFalse(os.path.exists(spool))
        self.assertEqual(len(self.page()), 3)
        self.assertTrue(all("concealed clip" in c["text"] for c in self.page()))

    def test_text_card_matches_v1(self):
        self.d.handle({"ts": 0, "kind": "text", "text": "hello", "chars": 5})
        ts = clipd.hhmmss(0)
        self.assertEqual(self.page()[0]["text"], f"`{ts}`\n\n```\nhello\n```")

    def test_file_lands_as_gzip_data_with_props(self):
        path = os.path.join(self.tmp, "notes.txt")
        raw = ("the clipboard remembers\n" * 400).encode()
        put(path, raw)
        self.d.handle({"ts": 5, "kind": "files", "app": "com.apple.finder",
                       "files": [{"path": path, "name": "notes.txt", "bytes": len(raw), "b3": "cd" * 32}]})
        card = self.page()[0]
        self.assertEqual(card["kind"], "file")
        tok = card["props"]["clip-token"]
        self.assertTrue(card["text"].startswith(f"notes.txt.gz\nfile application/gzip {tok}"))
        self.assertEqual(gzip.decompress(self.b.blobs[tok[5:]]), raw)
        self.assertEqual(card["props"]["clip-raw-bytes"], str(len(raw)))
        self.assertEqual(card["props"]["clip-b3"], "cd" * 32)

    def test_over_cap_and_folders_are_notes(self):
        self.b.pages["clipboard rules"] = [{"id": "r", "text": f"{clipd.FENCE}rules\nitem-cap 1KiB\n{clipd.FENCE}", "props": {}}]
        path = os.path.join(self.tmp, "noise.bin")
        put(path, os.urandom(4096))
        self.d.handle({"ts": 6, "kind": "files", "files": [
            {"path": path, "name": "noise.bin", "bytes": 4096},
            {"path": self.tmp, "name": "dir", "bytes": 0, "dir": True}]})
        texts = [c["text"] for c in self.page()]
        self.assertIn("over the 1.0 KiB item cap, not stored", texts[0])
        self.assertIn("folders are not stored", texts[1])
        self.assertEqual(self.b.blobs, {})

    def test_sweep_sheds_and_writes_status(self):
        self.b.pages["clipboard rules"] = [{"id": "r", "text": f"{clipd.FENCE}rules\nbudget 5KiB\npin name keep*\n{clipd.FENCE}", "props": {}}]
        for i, name in enumerate(["a.bin", "keep.bin", "b.bin"]):
            p = os.path.join(self.tmp, name)
            put(p, os.urandom(3000 + i))
            self.d.handle({"ts": 10 + i, "kind": "files", "files": [{"path": p, "name": name, "bytes": 3000 + i}]})
        names = [c["props"].get("clip-name") for c in self.page() if "clip-token" in c["props"]]
        # a goes when keep pushes past 5 KiB, b when it does; keep is pinned
        self.assertEqual(names, ["keep.bin"])
        self.assertLessEqual(self.d.used, 5 * 1024)
        tombs = [c for c in self.page() if c["props"].get("clip-retired")]
        self.assertEqual(sorted(t["props"]["clip-name"] for t in tombs), ["a.bin", "b.bin"])
        self.assertTrue(all("shed by retention" in t["text"] for t in tombs))
        # Nina keeps a blob while any 64-hex run in the page names it
        import re
        self.assertFalse(any(re.search(r"[0-9a-f]{64}", repr(t)) for t in tombs))
        status = [c for c in self.b.pages["clipboard rules"] if c["props"].get("clip-role") == "status"]
        self.assertEqual(len(status), 1)
        self.assertIn("retention status", status[0]["text"])


if __name__ == "__main__":
    unittest.main()
