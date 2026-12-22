# What cobsem reports

Each change has an impact, a kind, a subject and one sentence. The kinds are stable names for tools
that read `--format json`; the sentences may be reworded.

## Impact

| Impact | Means |
|---|---|
| `breaking` | Something outside the program must change with it: files, callers, users of a copybook. |
| `behavior` | This program may do something different. |
| `safe` | The program does the same thing. |

A report's verdict is its worst change. A copybook compared on its own is a contract: any change to its
bytes is breaking, because the programs that read it aren't there to ask.

"May" is meant literally. cobsem doesn't run anything, so a change it can't prove harmless is reported.
A paragraph nothing reaches can change freely.

## Data

| Kind | When | Impact |
|---|---|---|
| `record-added`, `record-removed`, `record-resized` | an 01 or 77 level | breaking for files, parameters, EXTERNAL and copybooks, else safe |
| `field-moved` | a field starts at another byte; the detail says why | the same |
| `field-added`, `field-removed` | a new field in bytes that were FILLER is safe | the same |
| `field-resized`, `field-type`, `table-size` | PICTURE, USAGE, SIGN or OCCURS | breaking as above, else behavior if it is used |
| `field-regrouped` | it moved to another group or section | as above |
| `renamed` | same place, same shape, another name | safe |
| `condition-values`, `constant-value`, `initial-value` | level 88, level 78, VALUE | behavior if used |
| `redefines`, `renames-range`, `clause` | REDEFINES, level 66, JUSTIFIED, SYNCHRONIZED... | behavior if used |
| `group-layout` | a group whose fields moved is used as a whole (MOVE, CALL, comparison) | behavior; breaking when it leaves the program |
| `views-shifted` | two views of the same bytes no longer line up | behavior |
| `truncation` | a MOVE now cuts characters or digits off | behavior |

## Procedure

| Kind | When | Impact |
|---|---|---|
| `statement-added`, `statement-removed`, `statement-changed`, `statement-moved` | | behavior |
| `condition-changed` | an IF, WHEN or UNTIL tests something else | behavior |
| `branch-added`, `branch-removed`, `branch-order` | the cases of an IF or EVALUATE | behavior |
| `paragraph-added`, `paragraph-removed`, `paragraph-renamed`, `paragraph-moved` | using one shows up where it is performed | safe |
| `paragraphs-reordered` | and control still flows the same way | safe |
| `falls-through` | control goes on to another paragraph than before | behavior |
| `declaratives` | a USE statement | behavior |

## Program, files and environment

| Kind | When | Impact |
|---|---|---|
| `parameters` | USING or RETURNING | breaking |
| `program-renamed`, `program-kind`, `program-removed` | PROGRAM-ID's spelling counts: GnuCOBOL's CALL is case-sensitive | breaking |
| `program-added`, `copybook-added` | | safe |
| `copybook-removed` | | breaking |
| `program-attributes` | INITIAL, RECURSIVE, COMMON | behavior |
| `file-organization`, `file-key`, `file-description` | existing files have the old format | breaking; other FD clauses are behavior |
| `file-added`, `file-removed`, `file-assign`, `file-access`, `file-status`, `file-optional`, `file-clauses` | | behavior |
| `special-names`, `section-text` | SPECIAL-NAMES, I-O-CONTROL, REPORT and COMMUNICATION sections | behavior |

## What counts as the same

One pair in `tests/equivalent` per rule, and CI runs both sides with GnuCOBOL:

- formatting, case, `END-IF` or a period where they end the same thing, optional words;
- renamed data items and paragraphs, and more or less qualification;
- `B < A` for `A > B`, `NOT (A AND B)` for `NOT A OR NOT B`, `IF NOT` with the branches swapped;
- a level 88 for the comparison it stands for, `SET ... TO TRUE` for its MOVE, a level 78 for its value;
- EVALUATE for IF and ELSE IF, when the subjects are plain;
- `MOVE 0 TO A B` for two MOVEs, `MOVE CORRESPONDING` spelled either way, `CONTINUE` and `EXIT`;
- paragraphs and records in another order, when control and storage don't depend on it.

## Limits

- Only what the programs and copybooks say. Compiler options, JCL and other programs' use of a file aren't seen.
  `--binary-size` sets the one option that moves bytes most often.
- `EXEC SQL` and `EXEC CICS` are compared as text, and so are the REPORT and COMMUNICATION sections.
- A paragraph split in two, or a loop written another way, is reported even when it does the same thing.
- "Same" assumes numeric fields hold numbers. GnuCOBOL 3.1.2 can say that spaces are not greater than a number and
  not less than it either, so there `B < A` and `A > B` can differ.
