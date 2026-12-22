#!/bin/sh
# Build the GitHub Pages site into build/site (or $1): web/site, cobsem as
# WebAssembly, and data/site.json with the examples and the measured numbers.
set -eu
cd "$(dirname "$0")/../.."
OUT=${1:-build/site}
rustup target list --installed 2>/dev/null | grep -q wasm32-unknown-unknown ||
  rustup target add wasm32-unknown-unknown
cargo build --locked --release --target wasm32-unknown-unknown --manifest-path web/wasm/Cargo.toml
rm -rf "$OUT"
mkdir -p "$OUT/data"
cp -R web/site/. "$OUT/"
cp web/wasm/target/wasm32-unknown-unknown/release/cobsem_web.wasm "$OUT/cobsem.wasm"
python3 - "$OUT" <<'PY'
import datetime, glob, json, os, re, subprocess, sys
read = lambda p: open(p, encoding="utf-8").read()

def tree(d):
    return {os.path.basename(p): read(p) for p in sorted(glob.glob(d + "/*"), key=lambda p: p.endswith(".cpy"))}

def pair(d, name, ext="cbl"):
    f = name.split("/")[-1].upper() + "." + ext
    return {"old": {f: read(f"tests/{d}/{name}.old.{ext}")}, "new": {f: read(f"tests/{d}/{name}.new.{ext}")}, "main": f}

examples = [
    {"id": "payroll", "title": "A copybook field grew, and the program was tidied", "main": "PAYROLL.cbl",
     "old": tree("examples/payroll/old"), "new": tree("examples/payroll/new")},
    {"id": "filler", "title": "A new field in old FILLER", **pair("changed", "copybook-filler-used", "cpy")},
    {"id": "usage", "title": "A packed field became DISPLAY", **pair("changed", "copybook-usage", "cpy")},
    {"id": "period", "title": "One period moved", **pair("changed", "period")},
    {"id": "fall-through", "title": "A paragraph moved into a PERFORM range", **pair("changed", "fall-through")},
    {"id": "group-move", "title": "A field grew inside a group that is moved whole", **pair("changed", "group-move")},
    {"id": "evaluate", "title": "EVALUATE rewritten as IFs (same meaning)", **pair("equivalent", "evaluate-to-if")},
    {"id": "order", "title": "Paragraphs reordered and renamed (same meaning)", **pair("equivalent", "paragraph-order")},
]
s = json.loads(read("docs/soundness.json"))
numbers = [
    [s["changes that show"], f"random changes that made a program print something else under {s['compiler'].replace('cobc (', '').replace(')', '')}"],
    [s["misses"], "of them called the same meaning, or harmless rewrites called a change"],
    [s["rewrites"], "random rewrites (renames, reprints, swapped comparisons) all called the same meaning"],
    [len(glob.glob("tests/equivalent/*.old.cbl")), "hand-written equivalent pairs, one per rule, run on every pull request"],
]
site = {
    "version": re.search(r'^version = "(.*)"', read("Cargo.toml"), re.M)[1],
    "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], text=True).strip(),
    "built": datetime.date.today().isoformat(),
    "examples": examples,
    "numbers": numbers,
}
json.dump(site, open(f"{sys.argv[1]}/data/site.json", "w"))
print(f"site: {sys.argv[1]}, {len(examples)} examples, {os.path.getsize(sys.argv[1] + '/cobsem.wasm')} bytes of wasm")
PY
