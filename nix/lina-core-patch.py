#!/usr/bin/env python3
"""Prepare a lina checkout for the credential-less core-cli proof build.

This is not an FHS compatibility patch. It removes optional payload adapters
outside the core artifact's scope (the large dataframe/tensor/darkly/xlsx/
parquet dependency closure) and keeps their feature names as empty switches
so feature cfgs still evaluate. The CLI build passes --no-default-features;
empty defaults alone cannot disable features that the CLI explicitly forwards.
"""

from pathlib import Path
import re

DROP = {
    "crates/vm/Cargo.toml": {"polars", "burn-backend", "burn-flex"},
    "crates/library/Cargo.toml": {
        "polars", "polars-io", "zip", "serde", "calamine", "rust_xlsxwriter",
        "ureq", "rusqlite", "zstd",
    },
}


CORE_MEMBERS = [
    "api", "cli", "compile", "cpp", "hash", "library",
    "macros", "parse", "shared", "solve", "vm",
]

EMPTY_FEATURES = {
    "crates/vm/Cargo.toml": {"default", "dataframe", "darkly", "tensor"},
    "crates/library/Cargo.toml": {
        "default", "dataframe", "darkly", "xlsx", "parquet", "tensor",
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


def add_default_features_false(text: str, dep: str) -> str:
    pattern = re.compile(rf"^{re.escape(dep)} = \{{(.*)\}}$", re.MULTILINE)
    def repl(match):
        body = match.group(1)
        if "default-features" in body:
            return match.group(0)
        return f"{dep} = {{{body}, default-features = false}}"
    result, count = pattern.subn(repl, text)
    if count != 1:
        raise SystemExit(f"expected one {dep} dependency entry, found {count}")
    return result


for rel, names in DROP.items():
    path = Path(rel)
    text = path.read_text()
    text = drop_dependency_entries(text, names)
    text = empty_features(text, EMPTY_FEATURES[rel])
    path.write_text(text)

root = Path("Cargo.toml")
text = root.read_text()
members = "members = [" + ", ".join(f"\"crates/{name}\"" for name in CORE_MEMBERS) + "]"
text, count = re.subn(r"^members = .*$", members, text, count=1, flags=re.MULTILINE)
if count != 1:
    raise SystemExit("expected one workspace members line")
root.write_text(text)

for name in CORE_MEMBERS:
    path = Path("crates") / name / "Cargo.toml"
    path.write_text(drop_table(path.read_text(), "[dev-dependencies]"))

cli = Path("crates/cli/Cargo.toml")
text = cli.read_text()
text = add_default_features_false(text, "vm")
text = add_default_features_false(text, "library")
cli.write_text(text)
