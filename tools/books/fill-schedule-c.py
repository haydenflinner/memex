#!/usr/bin/env python3
"""Fill the IRS's own Schedule C PDF from the books chapter's computed lines.

    python3 tools/books/fill-schedule-c.py [out.pdf] [--values values.json]

Without --values, the script asks the page for its numbers:

    node host/web/scripts/mim.ts host/web/lessons/work/09-books.memex \
        --env pdf_fields,pdf_checks,pdf_part5

`pdf_fields` is a list of [AcroForm field name, text]; `pdf_checks` lists
the checkbox widgets to turn on; `pdf_part5` lists Part V rows as
[description, amount]. The page owns every number. This script only
writes them into the form.

The blank form is `f1040sc-2026.pdf` beside this script (IRS, "Created
5/15/26", sha256 cc44e7d1...ca9e50e6f532b51293a86b4). IRS forms carry an
XFA copy of the form as well as the AcroForm. A viewer that reads XFA
would show the blank XFA copy, so the script removes it and keeps the
AcroForm.

Needs pypdf (`python3 -m venv v && v/bin/pip install pypdf`).
"""
import hashlib
import json
import subprocess
import sys
from pathlib import Path

from pypdf import PdfReader, PdfWriter
from pypdf.generic import BooleanObject, NameObject

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
BLANK = HERE / "f1040sc-2026.pdf"
BLANK_SHA = "cc44e7d1150e54d991835814c1191f60a32617730ca9e50e6f532b51293a86b4"
PAGE = ROOT / "host/web/lessons/work/09-books.memex"

# Part V: nine description/amount pairs, f2_15/f2_16 through f2_31/f2_32.
P2 = "topmostSubform[0].Page2[0]."
PART5 = [(f"{P2}f2_{15 + 2 * i}[0]", f"{P2}f2_{16 + 2 * i}[0]") for i in range(9)]


def page_values() -> dict:
    out = subprocess.run(
        ["node", "scripts/mim.ts", str(PAGE), "--env", "pdf_fields,pdf_checks,pdf_part5"],
        cwd=ROOT / "host/web", capture_output=True, text=True,
    )
    if out.returncode != 0:
        sys.exit(f"the page's checks fail, so its numbers are not filed:\n{out.stdout}{out.stderr}")
    return json.loads(out.stdout.strip().splitlines()[-1])


def widgets(reader: PdfReader):
    """Each widget annotation with its fully qualified field name."""
    for pi, page in enumerate(reader.pages):
        for ref in page.get("/Annots", []):
            a = ref.get_object()
            if a.get("/Subtype") != "/Widget":
                continue
            parts, node = [], a
            while node is not None:
                if "/T" in node:
                    parts.append(str(node["/T"]))
                node = node.get("/Parent")
                node = node.get_object() if node is not None else None
            yield pi, ".".join(reversed(parts)), a


def main() -> None:
    args = sys.argv[1:]
    values = None
    if "--values" in args:
        i = args.index("--values")
        values = json.loads(Path(args[i + 1]).read_text())
        del args[i : i + 2]
    out_path = Path(args[0]) if args else ROOT / "schedule-c-filled.pdf"
    if values is None:
        values = page_values()

    digest = hashlib.sha256(BLANK.read_bytes()).hexdigest()
    if digest != BLANK_SHA:
        sys.exit(f"{BLANK} is not the form this map was made from (sha256 {digest})")

    text = {name: val for name, val in values["pdf_fields"]}
    rows = values["pdf_part5"]
    if len(rows) > len(PART5):
        sys.exit(f"Part V holds {len(PART5)} rows; the page has {len(rows)}. Attach a statement.")
    for (desc_f, amt_f), (desc, amt) in zip(PART5, rows):
        text[desc_f], text[amt_f] = desc, amt
    checks = set(values["pdf_checks"])

    reader = PdfReader(BLANK)
    writer = PdfWriter(clone_from=reader)
    known = {name for _, name, _ in widgets(writer)}
    missing = sorted((set(text) | checks) - known)
    if missing:
        sys.exit(f"no such field in the form: {missing}")

    for pi, page in enumerate(writer.pages):
        names = {name for wpi, name, _ in widgets(writer) if wpi == pi}
        page_text = {k: v for k, v in text.items() if k in names}
        if page_text:
            writer.update_page_form_field_values(page, page_text, auto_regenerate=False)
    for _, name, a in widgets(writer):
        if name in checks:
            on = [k for k in a["/AP"]["/N"].keys() if k != "/Off"][0]
            a[NameObject("/AS")] = NameObject(on)
            target = a if "/T" in a else a["/Parent"].get_object()
            target[NameObject("/V")] = NameObject(on)

    form = writer._root_object["/AcroForm"]
    if "/XFA" in form:
        del form["/XFA"]
    form[NameObject("/NeedAppearances")] = BooleanObject(True)
    with open(out_path, "wb") as f:
        writer.write(f)

    # read back what the file now says
    back = PdfReader(out_path).get_fields()
    wrong = [k for k, v in text.items() if str(back[k].get("/V")) != v]
    if wrong:
        sys.exit(f"fields did not take their values: {wrong}")
    print(f"{out_path}: {len(text)} text fields, {len(checks)} boxes")


if __name__ == "__main__":
    main()
