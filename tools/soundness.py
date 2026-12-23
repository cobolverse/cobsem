#!/usr/bin/env python3
# SPDX-License-Identifier: MIT
"""Does cobsem ever say "same meaning" about a change that isn't?

    soundness.py [--programs N] [--mutants N] [--seed N] [--keep DIR]

Makes random programs with crustsmith, changes each one a little (a literal, an
operator, a deleted or swapped line, a PICTURE, a paragraph moved...), and runs
both versions with GnuCOBOL. If the two print different things, cobsem must
have reported a behavior or breaking change. The other way round is allowed:
a change can go unnoticed at run time.

Then it rewrites each program in ways that keep its meaning (renames, B < A for
A > B, a reprint through cobfront). There cobsem must say "same meaning", and
cobc must agree.

Needs cobc, target/release/cobsem ($COBSEM), and release builds of crustsmith and
cobfront: checkouts next to this one, or $CRUSTSMITH and $COBFRONT. Exit 1 on any miss, with the pair kept.
"""
import argparse, collections, concurrent.futures, json, os, random, re, shutil, subprocess, sys, tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
COBSEM = os.environ.get("COBSEM", str(ROOT / "target/release/cobsem"))
CRUSTSMITH = os.environ.get("CRUSTSMITH", str(ROOT.parent / "crustsmith/target/release/crustsmith"))
COBFRONT = os.environ.get("COBFRONT", str(ROOT.parent / "cobfront/target/release/cobfront"))
OPS = {">": [">=", "<", "="], ">=": [">", "<"], "<": ["<=", ">"], "<=": ["<", ">="], "=": ["<", ">"]}


def procedure(lines):
    return next(i for i, l in enumerate(lines) if "PROCEDURE DIVISION" in l) + 1


def pick(rng, lines, rng_lines, pattern):
    """A random match of a pattern on a random line of a range."""
    hits = [(i, m) for i in rng_lines for m in re.finditer(pattern, lines[i]) if '"' not in lines[i][:m.start()] or pattern.startswith('"')]
    return rng.choice(hits) if hits else (None, None)


def sub(lines, i, m, text):
    lines[i] = lines[i][:m.start()] + text + lines[i][m.end():]


def recase(text, to):
    """Change the case of everything but literals."""
    return re.sub(r'"[^"\n]*"|[^"]+', lambda m: m[0] if m[0].startswith('"') else to(m[0]), text)


def mutate(lines, rng):
    """One small change; returns its name, or None if there was nowhere to make it."""
    p = procedure(lines)
    code, data = range(p, len(lines)), range(0, p - 1)
    simple = [i for i in code if re.match(r"\s+(MOVE|ADD|DISPLAY|SET|SUBTRACT|MULTIPLY|DIVIDE|COMPUTE|INITIALIZE|PERFORM [A-Z0-9-]+\.?$|GO TO|WRITE|CLOSE|OPEN)", lines[i])
              and (i + 1 == len(lines) or not lines[i + 1].startswith(" " * 19))]
    kind = rng.choice(["number", "string", "operator", "delete", "swap", "repeat", "picture", "value", "target", "period",
                       "paragraph", "not", "andor", "verb", "fields", "name", "usage", "redefines", "rounded", "until", "literal-value", "88"])
    if kind == "number":
        i, m = pick(rng, lines, code, r"(?<![\w-])\d+(?![\w-])")
        if m: sub(lines, i, m, str(max(0, int(m.group()) + rng.choice([-1, 1, 7]))))
    elif kind == "string":
        i, m = pick(rng, lines, code, r'"([A-Z ]+)"')
        if m: sub(lines, i, m, '"' + rng.choice([m.group(1)[::-1], m.group(1) + " ", m.group(1)[:-1] or "Z"]) + '"')
    elif kind == "operator":
        i, m = pick(rng, lines, code, r"(?<= )(>=|<=|>|<|=)(?= )")
        if m: sub(lines, i, m, rng.choice(OPS[m.group()]))
    elif kind == "delete" and simple:
        i = rng.choice(simple)
        del lines[i]
        m = True
    elif kind == "swap" and simple:
        i = rng.choice(simple)
        m = i + 1 in simple and lines[i] != lines[i + 1]
        if m: lines[i], lines[i + 1] = lines[i + 1], lines[i]
    elif kind == "repeat" and simple:
        i = rng.choice(simple)
        lines.insert(i, lines[i])
        m = True
    elif kind == "picture":
        i, m = pick(rng, lines, data, r"(?<=PIC )(S?)([9X])\((\d+)\)")
        if m: sub(lines, i, m, f"{rng.choice(['', 'S']) if m[2] == '9' else ''}{m[2]}({max(1, int(m[3]) + rng.choice([-2, -1, 1, 3]))})")
    elif kind == "value":
        i, m = pick(rng, lines, data, r"(?<=VALUE )\d+(?![\d.])")
        if m: sub(lines, i, m, str(int(m.group()) // 2))
    elif kind == "literal-value":
        i, m = pick(rng, lines, data, r'"([A-Z]+)"\.')
        if m: sub(lines, i, m, f'"{m.group(1)[::-1]}".')
    elif kind == "88":
        i, m = pick(rng, lines, [i for i in data if " 88 " in lines[i]], r"\b\d+(?=\.| THRU)")
        if m: sub(lines, i, m, str(int(m.group()) + rng.choice([1, 100])))
    elif kind == "target":
        paras = [l.split()[0].rstrip(".") for l in lines[p:] if re.match(r" {8}[A-Z]\S+( SECTION)?\.", l)]
        i, m = pick(rng, lines, code, r"(?<=PERFORM )[SP]\d+-[A-Z]+")
        if m and paras: sub(lines, i, m, rng.choice(paras))
    elif kind == "period" and simple:
        i = rng.choice(simple)
        m = True
        lines[i] = lines[i][:-1] if lines[i].endswith(".") else lines[i] + "."
    elif kind == "paragraph":
        heads = [i for i in code if re.match(r" {8}[A-Z]\S+( SECTION)?\.", lines[i])]
        m = len(heads) > 3
        if m:
            k = rng.randrange(len(heads) - 2)
            a, b, c = heads[k], heads[k + 1], heads[k + 2]
            lines[a:c] = lines[b:c] + lines[a:b]
    elif kind == "not":
        i, m = pick(rng, lines, code, r"\bNOT (?=WS-|EQUAL)")
        if m: sub(lines, i, m, "")
    elif kind == "andor":
        i, m = pick(rng, lines, code, r" (AND|OR) ")
        if m: sub(lines, i, m, " OR " if m.group(1) == "AND" else " AND ")
    elif kind == "verb":
        i, m = pick(rng, lines, code, r"\bADD (?=[\w-]+ TO )")
        if m:
            sub(lines, i, m, "SUBTRACT ")
            lines[i] = lines[i].replace(" TO ", " FROM ", 1)
    elif kind == "fields":
        subs = [i for i in data if re.match(r" {15,}(05|10) ", lines[i]) and re.match(r" {15,}(05|10) ", lines[i + 1]) and lines[i][:25].split()[0] == lines[i + 1][:25].split()[0]]
        m = bool(subs)
        if m:
            i = rng.choice(subs)
            lines[i], lines[i + 1] = lines[i + 1], lines[i]
    elif kind == "name":
        names = [m.group(1) for l in lines[:p] if (m := re.search(r"\d\d (WS-NUM-\S+) PIC", l))]
        i, m = pick(rng, lines, code, r"WS-NUM-[A-Z0-9]+")
        if m and names: sub(lines, i, m, rng.choice(names))
    elif kind == "usage":
        i, m = pick(rng, lines, [i for i in data if re.search(r"PIC S?9", lines[i]) and "USAGE" not in lines[i] and "COMP" not in lines[i]], r"(?=( VALUE .*)?\.$)")
        if m: lines[i] = lines[i][:m.start()] + " " + rng.choice(["COMP-3", "BINARY"]) + lines[i][m.start():]
    elif kind == "redefines":
        i, m = pick(rng, lines, data, r" REDEFINES [A-Z0-9-]+")
        if m: sub(lines, i, m, "")
    elif kind == "rounded":
        i, m = pick(rng, lines, code, r"(?<=COMPUTE )([A-Z0-9-]+) =")
        if m: sub(lines, i, m, m.group(1) + " ROUNDED =")
    elif kind == "until":
        i, m = pick(rng, lines, code, r"\bBY 1\b")
        if m: sub(lines, i, m, "BY 2")
    else:
        m = None
    return kind if m else None


def refactor(lines, rng, src):
    """A rewrite that keeps the meaning."""
    kind = rng.choice(["rename", "flip", "reprint", "lowercase", "paragraph-name"])
    text = "\n".join(lines) + "\n"
    if kind in ("rename", "paragraph-name"):
        found = re.findall(r"\bWS-(?:NUM|TXT|CTR|SUB|CND|GRP)-[A-Z0-9]+\b" if kind == "rename" else r"(?m)^ {8}([PS]\d\d-[A-Z]+)", text)
        if not found: return None, None
        old = rng.choice(found)
        # as long as before, so no line grows past column 72
        text = re.sub(r"(?<![\w-])" + re.escape(old) + r"(?![\w-])", "Q" + old[1:], text)
    elif kind == "flip":
        hits = list(re.finditer(r"(?<=IF )(WS-[A-Z0-9-]+) ([<>]=?) (WS-[A-Z0-9-]+)(?=\n)", text))
        if not hits: return None, None
        m = rng.choice(hits)
        text = text[:m.start()] + f"{m[3]} {m[2].translate(str.maketrans('<>', '><'))} {m[1]}" + text[m.end():]
    elif kind == "lowercase":
        # not PROGRAM-ID: cobc looks for a called program by its exact name
        text = re.sub(r"(?m)^(?!.*PROGRAM).*$", lambda m: recase(m[0], str.lower), text)
    else:
        r = subprocess.run([COBFRONT, "print", str(src)], capture_output=True, text=True)
        if r.returncode: return None, None
        text = r.stdout
    return kind, text


def bad_digits(old, new, work):
    """Did the swapped comparison read a number that isn't one (spaces, say)? What
    GnuCOBOL does then depends on the order: spaces can be not greater, and less."""
    a, b = old.read_text().splitlines(), new.read_text().splitlines()
    i = next(i for i, (x, y) in enumerate(zip(a, b)) if x != y)
    m = re.search(r"IF (\S+) \S+ (\S+)$", a[i])
    if not m: return False
    test = [f"            IF {m[1]} IS NOT NUMERIC", f"                OR {m[2]} IS NOT NUMERIC", '                DISPLAY "@BAD" UPON SYSERR', "            END-IF"]
    probe = work.with_suffix(".cbl")
    probe.write_text("\n".join(a[:i] + test + a[i:]) + "\n")
    got = run(probe, work)
    return isinstance(got, tuple) and b"@BAD" in got[2]


def run(src, work):
    """What a program prints and leaves in its files; None if cobc won't have it."""
    work.mkdir()
    head = src.read_text()
    flags = [] if re.match(r" {7}", head) else ["-free"]
    c = subprocess.run(["cobc", "-x", "-w", *flags, "-o", str(work / "prog"), str(src)], capture_output=True, text=True, env={**os.environ, "COB_CFLAGS": "-O0 -pipe"})
    if c.returncode:
        return None
    try:
        r = subprocess.run(["./prog"], cwd=work, capture_output=True, timeout=5, stdin=subprocess.DEVNULL)
    except subprocess.TimeoutExpired:
        return "timeout"
    # the program's name is in libcob's messages
    err = re.sub(rb"libcob: [^:]+:\d+:", b"", r.stderr)
    (work / "prog").unlink()
    return r.returncode, r.stdout, err, sorted((f.name, f.read_bytes()) for f in work.iterdir())


def watch(lines):
    """Print every record at the end, so that a changed value shows."""
    tops = [m.group(1) for l in lines if (m := re.match(r" {7}01 (WS-(?:NUM|TXT|CTR|GRP)-\S+)", l))]
    out = []
    for l in lines:
        if l.strip() == "STOP RUN.":
            out += [f'            DISPLAY "#" {t}.' for t in tops]
        out.append(l)
    return out


def one(job):
    seed, mutants, keep = job
    rng = random.Random(seed)
    stats, misses = collections.Counter(), []
    with tempfile.TemporaryDirectory(prefix="cobsem-sound-") as d:
        d = Path(d)
        subprocess.run([CRUSTSMITH, "--seed", str(seed), "--statements", str(rng.choice([15, 40, 80])), "--outdir", str(d)], capture_output=True, check=True)
        gen = next(d.glob("*.cbl"))
        # crustsmith mixes cases; the mutations look for upper case
        lines = recase(gen.read_text(), str.upper).splitlines()
        if rng.random() < 0.5:
            lines = watch(lines)
        old = d / "old.cbl"
        old.write_text("\n".join(lines) + "\n")
        base = run(old, d / "w0")
        if base is None or base == "timeout" or base != run(old, d / "w1"):
            stats["base program skipped"] += 1
            return stats, misses
        for k in range(mutants):
            safe = k % 4 == 3
            new = d / f"new{k}.cbl"
            if safe:
                kind, text = refactor(list(lines), rng, old)
                if not kind: continue
                new.write_text(text)
            else:
                m = list(lines)
                kinds = [mutate(m, rng) for _ in range(rng.choice([1, 1, 1, 2]))]
                kind = "+".join(x for x in kinds if x)
                if not kind or m == lines: continue
                new.write_text("\n".join(m) + "\n")
            got = run(new, d / f"m{k}")
            if got is None:
                stats["mutant rejected by cobc"] += 1
                continue
            c = subprocess.run([COBSEM, str(old), str(new)], capture_output=True, text=True)
            group = "rewrites" if safe else "changes"
            stats[group] += 1
            why = None
            if c.returncode not in (0, 1):
                why = "cobsem failed: " + c.stderr[:300]
            elif safe:
                if got != base and kind == "flip" and bad_digits(old, new, d / f"b{k}"):
                    stats["rewrites skipped: the program reads a number that isn't one"] += 1
                    stats[group] -= 1
                elif got != base:
                    why = "the rewrite is not one: fix soundness.py"
                elif c.returncode:
                    why = "a rewrite was called a change"
            elif got != base:
                stats["changes that show"] += 1
                if c.returncode == 0:
                    why = "output differs, but cobsem says the meaning is the same"
            elif c.returncode == 0:
                stats["changes cobsem proves harmless"] += 1
            if why:
                keep.mkdir(parents=True, exist_ok=True)
                name = f"{seed}-{k}"
                shutil.copy(old, keep / f"{name}.old.cbl")
                shutil.copy(new, keep / f"{name}.new.cbl")
                misses.append(f"{name} [{kind}]: {why}\n{c.stdout}")
    return stats, misses


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--programs", type=int, default=50)
    ap.add_argument("--mutants", type=int, default=12)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--jobs", type=int, default=os.cpu_count())
    ap.add_argument("--keep", type=Path, default=ROOT / "build/soundness")
    ap.add_argument("--json", type=Path, help="write the counts here (docs/soundness.json is what the site shows)")
    a = ap.parse_args()
    total, misses = collections.Counter(), []
    with concurrent.futures.ThreadPoolExecutor(a.jobs) as ex:
        for s, m in ex.map(one, [(a.seed + i, a.mutants, a.keep) for i in range(a.programs)]):
            total.update(s)
            misses += m
    for m in misses:
        print(m)
    for k, v in sorted(total.items()):
        print(f"{v:6} {k}")
    print(f"{len(misses):6} misses" + (f", kept in {a.keep}" if misses else ""))
    if a.json:
        cobc = subprocess.run(["cobc", "--version"], capture_output=True, text=True).stdout.split("\n")[0]
        a.json.write_text(json.dumps({"compiler": cobc, "seed": a.seed, "programs": a.programs, **dict(sorted(total.items())), "misses": len(misses)}, indent=1) + "\n")
    if not total["changes that show"]:
        print("nothing was tested")
        return 1
    return 1 if misses else 0


if __name__ == "__main__":
    sys.exit(main())
