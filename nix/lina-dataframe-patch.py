#!/usr/bin/env python3
"""Prepare Mimas for the dataframe-only Nix proof.

The composed Mimas source carries the public Polars hard fork under
`_nix/polars`. This script narrows Mimas to the core CLI workspace, keeps
the dataframe payload, removes unrelated payload dependencies, and rewrites
the two Polars git dependencies to that explicit in-tree source. It is a
source composition transform, not an impure dependency fetch.
"""

from pathlib import Path
import re

DROP = {
    "crates/vm/Cargo.toml": {"burn-backend", "burn-flex"},
    "crates/library/Cargo.toml": {
        "zip", "serde", "calamine", "rust_xlsxwriter",
        "ureq", "rusqlite", "zstd",
    },
}

CORE_MEMBERS = [
    "api", "cli", "compile", "cpp", "hash", "library",
    "macros", "parse", "shared", "solve", "vm",
]

EMPTY_FEATURES = {
    "crates/vm/Cargo.toml": {"default", "darkly", "tensor"},
    "crates/library/Cargo.toml": {
        "default", "darkly", "xlsx", "parquet", "tensor",
        "http", "sqlite", "archive",
    },
}


def drop_table(text: str, table: str) -> str:
    lines = text.splitlines(keepends=True)
    out = []
    dropping = False
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("["):
            dropping = stripped == table
            if dropping:
                continue
        if not dropping:
            out.append(line)
    return "".join(out)


def drop_dependency_entries(text: str, names: set[str]) -> str:
    lines = text.splitlines(keepends=True)
    out = []
    in_dependencies = False
    dropping = False
    array_depth = 0
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("["):
            in_dependencies = stripped == "[dependencies]"
        if in_dependencies:
            if dropping:
                array_depth += line.count("[") - line.count("]")
                if array_depth <= 0:
                    dropping = False
                continue
            match = re.match(r"^([A-Za-z0-9_-]+)\s*=", line)
            if match and match.group(1) in names:
                array_depth = line.count("[") - line.count("]")
                if array_depth > 0:
                    dropping = True
                continue
        out.append(line)
    return "".join(out)


def empty_features(text: str, names: set[str]) -> str:
    lines = []
    in_features = False
    for line in text.splitlines(keepends=True):
        stripped = line.strip()
        if stripped.startswith("["):
            in_features = stripped == "[features]"
        match = re.match(r"^([A-Za-z0-9_-]+)\s*=", line)
        if in_features and match and match.group(1) in names:
            newline = "\n" if line.endswith("\n") else ""
            line = f"{match.group(1)} = []{newline}"
        lines.append(line)
    return "".join(lines)


def point_polars_at_input(text: str, crate: str) -> str:
    pattern = re.compile(
        rf'^({re.escape(crate)} = )\{{ git = "https://github\.com/haydenflinner/polars\.git", rev = "[0-9a-f]+",',
        re.MULTILINE,
    )
    result, count = pattern.subn(rf'\1{{ path = "../../_nix/polars/crates/{crate}",', text)
    if count != 1:
        raise SystemExit(f"expected one {crate} git dependency, found {count}")
    return result


for rel, names in DROP.items():
    path = Path(rel)
    text = path.read_text()
    text = drop_dependency_entries(text, names)
    text = empty_features(text, EMPTY_FEATURES[rel])
    if rel in {"crates/vm/Cargo.toml", "crates/library/Cargo.toml"}:
        text = point_polars_at_input(text, "polars")
    if rel == "crates/library/Cargo.toml":
        text = point_polars_at_input(text, "polars-io")
    path.write_text(text)

root = Path("Cargo.toml")
text = root.read_text()
members = "members = [" + ", ".join(f"\"crates/{name}\"" for name in CORE_MEMBERS) + "]"
text, count = re.subn(r"^members = .*$", members, text, count=1, flags=re.MULTILINE)
if count != 1:
    raise SystemExit("expected one workspace members line")
text, count = re.subn(
    r"^exclude = .*$",
    'exclude = ["examples/bevy", "crates/bevy", "_nix/polars"]',
    text,
    count=1,
    flags=re.MULTILINE,
)
if count != 1:
    raise SystemExit("expected one workspace exclude line")
# The Nix proof does not ship debuginfo. Keeping Mimas's normal
# line-tables-only release profile would multiply temporary object size in
# an already large Polars compile without changing the artifact under test.
text = text.replace('debug = "line-tables-only"', 'debug = false', 1)
root.write_text(text)

for name in CORE_MEMBERS:
    path = Path("crates") / name / "Cargo.toml"
    path.write_text(drop_table(path.read_text(), "[dev-dependencies]"))
