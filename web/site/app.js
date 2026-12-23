import { loadCobsem } from "./cobsem.js";

const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const n = document.createElement(tag);
  if (cls) n.className = cls;
  if (text !== undefined) n.textContent = text;
  return n;
};
const LEVELS = ["breaking", "behavior", "safe"];
const HEADINGS = {
  breaking: "Breaking: files, callers or other programs are affected",
  behavior: "Behavior: this program may do something different",
  safe: "Safe: the same behavior",
};

let run, examples = [], main = "", file = "", sides = { old: {}, new: {} };

function show(name) {
  file = name;
  for (const side of ["old", "new"]) {
    $(side).value = sides[side][name] ?? "";
    number(side);
    $(side).scrollTop = 0;
  }
  $("tabs").replaceChildren(...Object.keys(sides.new).map((f) => {
    const b = el("button", "", f);
    b.type = "button";
    b.setAttribute("role", "tab");
    b.setAttribute("aria-selected", f === name);
    b.onclick = () => show(f);
    return b;
  }));
}

function number(side) {
  const n = $(side).value.split("\n").length;
  $("nums-" + side).textContent = Array.from({ length: n }, (_, i) => i + 1).join("\n");
  $("nums-" + side).scrollTop = $(side).scrollTop;
}

function pick(id) {
  const x = examples.find((e) => e.id === id) ?? examples[0];
  $("example").value = x.id;
  main = x.main;
  sides = { old: { ...x.old }, new: { ...x.new } };
  // open the file that differs first
  show(Object.keys(sides.new).find((f) => /\.cpy$/i.test(f) && sides.old[f] !== sides.new[f]) ?? main);
  compare();
}

/** Select a line of one side. */
function jump(side, place) {
  if (sides[side][place.file] === undefined) return;
  if (file !== place.file) show(place.file);
  const t = $(side);
  const lines = t.value.split("\n");
  const from = lines.slice(0, place.line - 1).reduce((n, l) => n + l.length + 1, 0);
  t.focus({ preventScroll: true });
  t.setSelectionRange(from, from + (lines[place.line - 1] ?? "").length);
  t.scrollTop = Math.max(0, (place.line - 6) * 20);
  t.scrollLeft = 0;
  t.closest(".sheets").scrollIntoView({ block: "nearest" });
}

function compare() {
  const verdict = $("verdict");
  let r;
  try {
    r = run({ main, ...sides, binary_size: $("binary").value });
  } catch (e) {
    // a trap leaves the instance unusable
    verdict.className = "verdict trouble";
    verdict.textContent = "The comparer crashed on this input. Reload the page to go on.";
    console.error(e);
    return;
  }
  $("maps").replaceChildren();
  $("changes").replaceChildren();
  if (r.problems.length) {
    verdict.className = "verdict trouble";
    verdict.replaceChildren("Can't compare these yet", ...r.problems.slice(0, 5).map((p) => el("small", "", `${p.side === "old" ? "Before" : "After"}, ${p.message}`)));
    return;
  }
  verdict.className = "verdict " + r.report.impact;
  verdict.textContent = r.verdict[0].toUpperCase() + r.verdict.slice(1);
  $("maps").replaceChildren(...r.records.slice(0, 4).map(map));
  for (const level of LEVELS) {
    const cs = r.report.changes.filter((c) => c.impact === level);
    if (!cs.length) continue;
    const g = el("div", "group " + level);
    g.append(el("h3", "", HEADINGS[level]));
    const ul = el("ul");
    for (const c of cs) {
      const li = el("li");
      const m = el("div", "message", c.message);
      for (const d of c.details ?? []) m.append(el("small", "", d));
      li.append(el("div", "subject", c.subject), m);
      const side = c.new ? "new" : "old", place = c.new ?? c.old;
      if (place) {
        const b = el("button", "", `${c.new ? "" : "before, "}${place.file.split("/").pop()}:${place.line}`);
        b.type = "button";
        b.onclick = () => jump(side, place);
        li.append(b);
      }
      ul.append(li);
    }
    g.append(ul);
    $("changes").append(g);
  }
  for (const w of r.report.warnings ?? []) $("changes").append(el("p", "", "Note: " + w));
}

/** A record before and after, to scale, with bands that follow each field. */
function map(rec) {
  const W = 1200, H = 34, GAP = 46, TOP = 20, total = Math.max(rec.old_size, rec.new_size, 1);
  const NS = "http://www.w3.org/2000/svg";
  const s = (tag, attrs, text) => {
    const n = document.createElementNS(NS, tag);
    for (const [k, v] of Object.entries(attrs)) n.setAttribute(k, v);
    if (text !== undefined) n.textContent = text;
    return n;
  };
  const left = 64, x = (b) => left + (b / total) * (W - left);
  const svg = s("svg", { viewBox: `0 0 ${W} ${TOP + 2 * H + GAP + 20}`, role: "img", "aria-label": `${rec.name}: ${rec.old_size} bytes before, ${rec.new_size} after` });
  const olds = new Map(rec.old.map((f) => [f.id, f])), news = new Map(rec.new.map((f) => [f.id, f]));
  const y1 = TOP, y2 = TOP + H + GAP;
  for (const f of rec.new) {
    const o = olds.get(f.id);
    if (!o) continue;
    const moved = o.offset !== f.offset || o.size !== f.size;
    svg.append(s("path", { class: "band" + (moved ? " moved" : ""), d: `M${x(o.offset)} ${y1 + H}L${x(o.offset + o.size)} ${y1 + H}L${x(f.offset + f.size)} ${y2}L${x(f.offset)} ${y2}Z` }));
  }
  const row = (fields, other, y, cls, tickY, label, size) => {
    svg.append(s("text", { x: 0, y: y + 21, class: "dim" }, label));
    for (const f of fields) {
      const o = other.get(f.id), w = x(f.offset + f.size) - x(f.offset);
      const kind = !o ? cls : o.size !== f.size || o.what !== f.what ? "changed" : o.offset !== f.offset ? "moved" : "";
      const c = s("rect", { x: x(f.offset), y, width: Math.max(w, 1), height: H, class: "cell " + kind });
      c.append(s("title", {}, `${f.name} ${f.what}, bytes ${f.offset + 1} to ${f.offset + f.size}`));
      svg.append(c);
      const room = Math.floor((w - 8) / 7.3);
      const name = f.name.length <= room ? f.name : room >= 4 ? f.name.slice(0, room - 1) + "…" : "";
      svg.append(s("text", { x: x(f.offset) + 5, y: y + 21, "pointer-events": "none" }, name));
      if (w > 24) svg.append(s("text", { x: x(f.offset) + 1, y: tickY, class: "dim" }, f.offset + 1));
    }
  };
  row(rec.old, news, y1, "gone", y1 - 6, "before", rec.old_size);
  row(rec.new, olds, y2, "new", y2 + H + 14, "after", rec.new_size);
  const box = el("div", "map"), scroll = el("div", "scroll");
  box.append(el("h3", "", rec.old_size === rec.new_size ? `${rec.name}, ${rec.new_size} bytes` : `${rec.name}, ${rec.old_size} bytes before and ${rec.new_size} after`));
  scroll.append(svg);
  box.append(scroll);
  return box;
}

const site = await (await fetch("data/site.json")).json();
examples = site.examples;
run = await loadCobsem("cobsem.wasm");
$("example").append(...examples.map((e) => { const o = el("option", "", e.title); o.value = e.id; return o; }));
$("example").onchange = (e) => { pick(e.target.value); history.replaceState(null, "", "#" + e.target.value); };
$("binary").onchange = compare;
let timer;
for (const side of ["old", "new"]) {
  $(side).addEventListener("input", () => {
    sides[side][file] = $(side).value;
    number(side);
    clearTimeout(timer);
    timer = setTimeout(compare, 150);
  });
  $(side).addEventListener("scroll", () => { $("nums-" + side).scrollTop = $(side).scrollTop; });
}
const t = el("table");
for (const [n, what] of site.numbers) {
  const tr = el("tr");
  tr.append(el("td", "", Number(n).toLocaleString("en")), el("td", "", what));
  t.append(tr);
}
$("numbers").append(t);
$("build").textContent = `Version ${site.version}, built ${site.built} from ${site.commit.slice(0, 7)}.`;
pick(location.hash.slice(1));
