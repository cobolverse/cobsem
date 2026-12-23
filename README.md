# cobsem

A diff that reads COBOL. It compares two versions of a program by what they mean, and says so in a sentence:

```
$ cobsem old/PAYROLL.cbl new/PAYROLL.cbl
old/PAYROLL.cbl -> new/PAYROLL.cbl: 3 breaking changes, 1 behavior change, 4 safe changes

BREAKING  other programs, files or callers are affected
  file EMP-FILE, record EMP-REC
    EMP-REC is 38 bytes long, was 34  [new/EMPREC.cpy:1]
      because EMP-NAME grew 4 bytes
    EMP-RATE to EMP-STATUS (3 fields) moved 4 bytes later (byte 26 -> 30)  [new/EMPREC.cpy:4]
      because EMP-NAME grew 4 bytes
    EMP-NAME is PIC X(24), was PIC X(20)  [new/EMPREC.cpy:3]
      20 bytes -> 24 bytes

BEHAVIOR  this program may do something different
  paragraph PAY-EMP
    tests EMP-HOURS >= 40, was EMP-HOURS > 40 when EMP-STATUS = "A"  [new/PAYROLL.cbl:28]

4 safe changes not shown (--all)
```

The four safe changes are a renamed switch, a renamed paragraph, paragraphs in another order and an unused
level 88. The same edit rewrote a nested `IF` as an `EVALUATE`, which isn't a change, so it isn't mentioned.

**[Try it in your browser](https://cobolverse.github.io/cobsem/)**: paste two versions and see which bytes moved.

## Use it

```
cargo install --git https://github.com/cobolverse/cobsem

cobsem OLD NEW                 # two programs, two copybooks or two directories
cobsem git                     # HEAD against your work tree
cobsem git main..my-branch     # two revisions; add paths to narrow it
```

In git and directory mode a changed copybook is traced to every program that reads it.

Copybooks are looked for next to the program, in `-I DIR` and in `$COBCPY`. When the two sides have different
copybook libraries, use `--old-include` and `--new-include`. `cobsem --help` lists the rest.

| Exit status | |
|---|---|
| 0 | the same meaning |
| 1 | the meaning changed; `--fail-on breaking`, `any` or `never` moves the line |
| 2 | something couldn't be read or parsed |

`--format json` is for tools ([the kinds of change](docs/CHANGES.md)), `--format markdown` for comments and summaries.

### On pull requests

```yaml
on: pull_request
jobs:
  cobsem:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
        with: { fetch-depth: 2 }
      - uses: cobolverse/cobsem@main
        with:
          fail-on: breaking   # or behavior, any, never (the default)
```

The report goes to the job's summary.

## Can you trust "same meaning"?

That answer has to be right, so it is tested against GnuCOBOL:

- `tools/soundness.py` makes random programs with [crustsmith](https://github.com/cobolverse/crustsmith), changes
  each a little, and compiles and runs both versions. If they print different things, cobsem must have reported it.
  The latest long run is in [docs/soundness.json](docs/soundness.json).
- `tests/equivalent` has a pair of programs for each rewrite cobsem calls harmless, and CI runs both sides.
- Record layouts come from [cobls](https://github.com/cobolverse/cobls), which checks them against `cobc`.

It errs toward reporting. What it doesn't look at is listed in [docs/CHANGES.md](docs/CHANGES.md#limits).

## How it works

[cobfront](https://github.com/cobolverse/cobfront) parses both sides, copybooks included. cobsem lays out every
record, pairs up the data items, rewrites each statement into a form without names or spelling, and compares
those. Then it walks both programs' paragraphs together to see whether control still flows the same way. It is a
Rust library too: `cobsem::diff`.

MIT license.
