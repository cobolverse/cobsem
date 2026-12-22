// The built site's WebAssembly says the same as the command line on every example.
import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { loadCobsem } from "../../web/site/cobsem.js";

const site = process.argv[2] ?? "build/site";
const cli = process.env.COBSEM ?? "target/release/cobsem";
const run = await loadCobsem(readFileSync(join(site, "cobsem.wasm")));
const { examples } = JSON.parse(readFileSync(join(site, "data/site.json"), "utf8"));
let bad = 0;
for (const x of examples) {
  const dir = mkdtempSync(join(tmpdir(), "cobsem-site-"));
  for (const side of ["old", "new"]) {
    mkdirSync(join(dir, side));
    for (const [f, text] of Object.entries(x[side])) writeFileSync(join(dir, side, f), text);
  }
  const out = execFileSync(cli, ["--fail-on=never", "--format=json", join(dir, "old", x.main), join(dir, "new", x.main)], { encoding: "utf8" });
  const slim = (r) => JSON.stringify(r.changes.map((c) => [c.impact, c.kind, c.subject, c.message, c.new?.line, c.old?.line]));
  const web = run(x);
  if (web.problems.length || slim(web.report) !== slim(JSON.parse(out).reports[0])) {
    console.error(`${x.id}: the browser and the command line disagree`, web.problems);
    bad = 1;
  }
  rmSync(dir, { recursive: true });
}
console.log(`site: ${examples.length} examples agree with the command line`);
process.exit(bad);
