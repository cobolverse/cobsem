// SPDX-License-Identifier: MIT
//! The PROCEDURE DIVISION: paragraphs paired up, their statements compared,
//! and the order they run in checked.

use std::collections::{BTreeSet, HashMap, HashSet};

use cobfront::ast::*;
use cobfront::Pos;

use crate::canon::{Body, Canon, Node};
use crate::load::Loaded;
use crate::model::Model;
use crate::report::{Change, Impact};

/// A paragraph, or the statements before a section's first paragraph.
pub struct Unit<'a> {
    pub section: String,
    pub name: String,
    pub pos: Pos,
    pub declarative: bool,
    pub paragraph: Option<&'a Paragraph>,
}

impl Unit<'_> {
    pub fn key(&self) -> String {
        format!("{}/{}", self.section, self.name)
    }
    fn label(&self) -> String {
        match (self.section.as_str(), self.name.as_str()) {
            ("", "") => "the start of the PROCEDURE DIVISION".into(),
            (s, "") => format!("section {s}"),
            (_, n) => format!("paragraph {n}"),
        }
    }
}

pub fn units(p: &Program) -> Vec<Unit<'_>> {
    let mut v = vec![];
    let Some(pd) = &p.procedure else { return v };
    for (decl, s) in pd
        .declaratives
        .iter()
        .map(|s| (true, s))
        .chain(pd.sections.iter().map(|s| (false, s)))
    {
        // every section has a unit under its own name, for PERFORM SECTION-NAME
        if !s.paragraphs.iter().any(|x| x.name.is_empty()) && !s.name.is_empty() {
            v.push(Unit {
                section: s.name.clone(),
                name: String::new(),
                pos: s.pos,
                declarative: decl,
                paragraph: None,
            });
        }
        for x in &s.paragraphs {
            v.push(Unit {
                section: s.name.clone(),
                name: x.name.clone(),
                pos: if x.name.is_empty() && !s.name.is_empty() {
                    s.pos
                } else {
                    x.pos
                },
                declarative: decl,
                paragraph: Some(x),
            });
        }
    }
    v
}

fn nodes(c: &Canon, u: &Unit) -> Vec<Node> {
    let Some(p) = u.paragraph else { return vec![] };
    let mut has_next = false;
    for s in &p.sentences {
        for st in &s.statements {
            has_next |= has_next_sentence(st);
        }
    }
    let mut out = vec![];
    for s in &p.sentences {
        out.extend(c.block(&s.statements));
        if has_next {
            // where a sentence ends matters only to NEXT SENTENCE
            out.push(Node {
                pos: s.pos,
                verb: "PERIOD".into(),
                text: "the end of a sentence".into(),
                body: Body::Plain {
                    key: ".".into(),
                    full: ".".into(),
                    parts: vec![],
                },
            });
        }
    }
    out
}

fn has_next_sentence(st: &Statement) -> bool {
    let s = serde_json::to_string(&st.stmt).unwrap_or_default();
    s.contains("\"type\":\"NextSentence\"") || (matches!(st.stmt, Stmt::Search { .. }) && s.contains("\"body\":null"))
}

/// Paragraphs as performed and fallen through, for one program.
struct Flow {
    /// The last statement always goes somewhere else.
    closed: Vec<bool>,
    /// What each unit performs: the first unit, the last one, and the one whose name
    /// says where the range ends (a section's name stands for its last paragraph).
    calls: Vec<Vec<(usize, usize, usize)>>,
    /// Where each unit's GO TOs land.
    jumps: Vec<Vec<usize>>,
    /// The last unit of the section, where a unit has an EXIT SECTION.
    leaves: Vec<Option<usize>>,
    /// Where control comes in from outside, and the unit it runs up to.
    starts: Vec<(usize, usize)>,
    reached: HashSet<usize>,
    /// Some transfer we can't follow (ALTER, EXEC): everything counts as reached.
    opaque: bool,
}

/// The end of the program, as a unit.
const END: usize = usize::MAX;
/// Back to the PERFORM.
const BACK: usize = usize::MAX - 1;

impl Flow {
    /// Where control goes from the end of a unit, in a PERFORM that ends at `end`.
    fn after(&self, i: usize, end: usize) -> usize {
        if i == end {
            BACK
        } else if i + 1 == self.closed.len() {
            END
        } else {
            i + 1
        }
    }

    /// The first unit at or after this one that does anything.
    fn slide(&self, mut i: usize, end: usize, empty: &dyn Fn(usize) -> bool) -> usize {
        while i < BACK && empty(i) {
            i = self.after(i, end);
        }
        i
    }
}

fn closed(sts: &[Statement]) -> bool {
    let Some(last) = sts.last() else { return false };
    let branch = |b: &Branch| matches!(b, Branch::Statements { body } if closed(body));
    match &last.stmt {
        Stmt::GoTo { depending: None, .. }
        | Stmt::GoBack { .. }
        | Stmt::Stop {
            kind: StopKind::Run { .. },
        }
        | Stmt::Exit {
            kind: ExitKind::Program { .. } | ExitKind::Function,
        } => true,
        Stmt::If {
            then,
            otherwise: Some(e),
            ..
        } => branch(then) && branch(e),
        Stmt::Evaluate {
            whens, other: Some(o), ..
        } => closed(o) && whens.iter().all(|w| closed(&w.body)),
        _ => false,
    }
}

fn flow(p: &Program, us: &[Unit]) -> Flow {
    let mut opaque = false;
    let mut leaves = vec![None; us.len()];
    let find = |from: usize, name: &str| -> Option<(usize, usize)> {
        let n = name.to_ascii_uppercase();
        let (para, sec) = match n.split_once(" OF ").or_else(|| n.split_once(" IN ")) {
            Some((a, b)) => (a.trim().to_string(), Some(b.trim().to_string())),
            None => (n, None),
        };
        let pick = |s: &str| us.iter().position(|u| u.name == para && u.section == s);
        let one = match &sec {
            Some(s) => pick(s),
            None => pick(&us[from].section).or_else(|| us.iter().position(|u| u.name == para)),
        };
        if let Some(i) = one {
            return Some((i, i));
        }
        let first = us.iter().position(|u| u.section == para)?;
        let last = us.iter().rposition(|u| u.section == para)?;
        Some((first, last))
    };
    let ends = |i: usize| -> bool {
        us[i]
            .paragraph
            .is_some_and(|p| closed(&p.sentences.last().map(|s| s.statements.clone()).unwrap_or_default()))
    };
    let closed: Vec<bool> = (0..us.len()).map(ends).collect();
    // who performs and jumps where
    let mut calls: Vec<Vec<(usize, usize, usize)>> = vec![vec![]; us.len()];
    let mut jumps: Vec<Vec<usize>> = vec![vec![]; us.len()];
    let mut entries: Vec<usize> = vec![];
    for (i, u) in us.iter().enumerate() {
        let Some(par) = u.paragraph else { continue };
        let mut all: Vec<Statement> = vec![];
        for s in &par.sentences {
            all.extend(s.statements.iter().cloned());
        }
        let tmp = Program {
            procedure: Some(ProcedureDivision {
                using: vec![],
                returning: None,
                declaratives: vec![],
                sections: vec![Section {
                    name: String::new(),
                    segment: None,
                    use_statement: None,
                    paragraphs: vec![Paragraph {
                        name: String::new(),
                        sentences: vec![Sentence {
                            statements: all,
                            pos: u.pos,
                        }],
                        pos: u.pos,
                    }],
                    pos: u.pos,
                }],
                pos: u.pos,
            }),
            nested: vec![],
            ..shell(p)
        };
        for st in tmp.statements() {
            let mut range = |t: &PerformTarget| {
                if let Some((a, b)) = find(i, &t.from) {
                    let (named, end) = t.thru.as_ref().and_then(|x| find(i, x)).unwrap_or((a, b));
                    calls[i].push((a, end, named));
                }
            };
            match &st.stmt {
                Stmt::Perform { target: Some(t), .. } => range(t),
                Stmt::Sort { input, output, .. } => {
                    if let SortInput::Procedure { target } = input {
                        range(target);
                    }
                    if let SortOutput::Procedure { target } = output {
                        range(target);
                    }
                }
                Stmt::Merge {
                    output: SortOutput::Procedure { target },
                    ..
                } => range(target),
                Stmt::GoTo { targets, .. } => jumps[i].extend(targets.iter().filter_map(|t| find(i, t)).map(|x| x.0)),
                Stmt::Entry { .. } => entries.push(i),
                Stmt::Alter { .. } => opaque = true,
                Stmt::Exit {
                    kind: ExitKind::Section,
                } => leaves[i] = us.iter().rposition(|x| x.section == u.section),
                Stmt::Exec { body, .. } => {
                    let b = body.to_ascii_uppercase();
                    opaque |= b.contains("GO TO")
                        || b.contains("GOTO")
                        || b.contains("HANDLE")
                        || b.contains("PERFORM")
                        || b.contains("DO ");
                }
                _ => {}
            }
        }
    }
    // walk (unit, the end of the PERFORM range it runs in)
    let mut todo: Vec<(usize, usize)> = vec![];
    if let Some(first) = us.iter().position(|u| !u.declarative) {
        todo.push((first, END));
    }
    todo.extend(entries.iter().map(|&e| (e, END)));
    for (i, u) in us.iter().enumerate() {
        if u.declarative && (i == 0 || us[i - 1].section != u.section) {
            let last = us.iter().rposition(|x| x.section == u.section).unwrap();
            todo.push((i, last));
        }
    }
    let mut f = Flow {
        closed,
        calls,
        jumps,
        leaves,
        starts: todo.clone(),
        reached: HashSet::new(),
        opaque,
    };
    let mut seen = HashSet::new();
    while let Some((i, end)) = todo.pop() {
        if i >= BACK || !seen.insert((i, end)) {
            continue;
        }
        f.reached.insert(i);
        todo.extend(f.calls[i].iter().map(|c| (c.0, c.1)));
        // a jump out of the range never comes back unless it goes back in
        todo.extend(f.jumps[i].iter().map(|&j| (j, end)));
        todo.extend(f.leaves[i].map(|l| (f.after(l, end), end)));
        if !f.closed[i] {
            todo.push((f.after(i, end), end));
        }
    }
    f
}

fn shell(p: &Program) -> Program {
    Program {
        name: p.name.clone(),
        external_name: None,
        is_function: false,
        attributes: vec![],
        pos: p.pos,
        id_paragraphs: vec![],
        environment: Default::default(),
        data: Default::default(),
        procedure: None,
        nested: vec![],
    }
}

/// Longest common subsequence of two lists under `same`; pairs of indexes.
pub fn lcs<T>(a: &[T], b: &[T], same: impl Fn(&T, &T) -> bool) -> Vec<(usize, usize)> {
    let mut head = 0;
    while head < a.len() && head < b.len() && same(&a[head], &b[head]) {
        head += 1;
    }
    let mut tail = 0;
    while tail < a.len() - head && tail < b.len() - head && same(&a[a.len() - 1 - tail], &b[b.len() - 1 - tail]) {
        tail += 1;
    }
    let (x, y) = (&a[head..a.len() - tail], &b[head..b.len() - tail]);
    let w = y.len() + 1;
    let eq: Vec<bool> = x
        .iter()
        .flat_map(|p| y.iter().map(|q| same(p, q)).collect::<Vec<_>>())
        .collect();
    let mut t = vec![0u32; (x.len() + 1) * w];
    for i in (0..x.len()).rev() {
        for j in (0..y.len()).rev() {
            t[i * w + j] = if eq[i * y.len() + j] {
                t[(i + 1) * w + j + 1] + 1
            } else {
                t[(i + 1) * w + j].max(t[i * w + j + 1])
            };
        }
    }
    let mut out: Vec<(usize, usize)> = (0..head).map(|i| (i, i)).collect();
    let (mut i, mut j) = (0, 0);
    while i < x.len() && j < y.len() {
        if eq[i * y.len() + j] {
            out.push((head + i, head + j));
            i += 1;
            j += 1;
        } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out.extend((0..tail).rev().map(|k| (a.len() - 1 - k, b.len() - 1 - k)));
    out
}

pub struct Side<'a> {
    pub model: &'a Model<'a>,
    pub loaded: &'a Loaded,
    pub ids: &'a [String],
    pub outer: Option<&'a [String]>,
}

impl<'a> Side<'a> {
    fn canon(&self, procs: &HashMap<String, String>, section: &str) -> Canon<'a> {
        Canon {
            model: self.model,
            loaded: self.loaded,
            ids: self.ids,
            procs: procs.clone(),
            section: section.into(),
            outer: self.outer,
        }
    }
}

struct Out<'a> {
    old: &'a Loaded,
    new: &'a Loaded,
    program: String,
    subject: String,
    /// Set for a paragraph nothing reaches in either version.
    dead: bool,
    changes: Vec<Change>,
}

impl Out<'_> {
    fn push(&mut self, kind: &'static str, message: String, details: Vec<String>, o: Option<Pos>, n: Option<Pos>) {
        self.changes.push(Change {
            impact: if self.dead { Impact::Safe } else { Impact::Behavior },
            kind,
            program: self.program.clone(),
            subject: if self.dead {
                format!("{} (never runs)", self.subject)
            } else {
                self.subject.clone()
            },
            message,
            details,
            old: o.map(|p| self.old.place(p)),
            new: n.map(|p| self.new.place(p)),
        });
    }

    fn block(&mut self, a: &[Node], b: &[Node], ctx: &str) {
        let pairs = lcs(a, b, |x, y| x.same(y));
        let kept_a: HashSet<usize> = pairs.iter().map(|p| p.0).collect();
        let kept_b: HashSet<usize> = pairs.iter().map(|p| p.1).collect();
        let mut gaps: Vec<(Vec<usize>, Vec<usize>)> = vec![];
        let (mut i, mut j) = (0, 0);
        for &(p, q) in pairs.iter().chain(std::iter::once(&(a.len(), b.len()))) {
            if p > i || q > j {
                gaps.push(((i..p).collect(), (j..q).collect()));
            }
            i = p + 1;
            j = q + 1;
        }
        let all_removed: Vec<usize> = (0..a.len()).filter(|x| !kept_a.contains(x)).collect();
        let mut taken_a: HashSet<usize> = HashSet::new();
        let mut taken_b: HashSet<usize> = HashSet::new();
        // the same statement somewhere else in this list
        for y in (0..b.len()).filter(|y| !kept_b.contains(y)) {
            if let Some(&x) = all_removed.iter().find(|&&x| !taken_a.contains(&x) && a[x].same(&b[y])) {
                taken_a.insert(x);
                taken_b.insert(y);
                let after = if y == 0 {
                    "runs first now".to_string()
                } else {
                    format!("runs after `{}` now", short(&b[y - 1].text))
                };
                self.push(
                    "statement-moved",
                    format!("{} {after}{ctx}", short(&b[y].text)),
                    vec![],
                    Some(a[x].pos),
                    Some(b[y].pos),
                );
            }
        }
        for (r, n) in gaps {
            let r: Vec<usize> = r.into_iter().filter(|x| !taken_a.contains(x)).collect();
            let mut n: Vec<usize> = n.into_iter().filter(|x| !taken_b.contains(x)).collect();
            let mut removed = vec![];
            for (k, &x) in r.iter().enumerate() {
                let left = r.len() - k;
                let best = n.iter().copied().filter(|&y| a[x].verb == b[y].verb).max_by(|&p, &q| {
                    likeness(&a[x], &b[p])
                        .total_cmp(&likeness(&a[x], &b[q]))
                        .then(q.cmp(&p))
                });
                match best {
                    Some(y) if likeness(&a[x], &b[y]) >= 0.5 || (left == 1 && n.len() == 1) => {
                        // everything new before it is an addition
                        let at = n.iter().position(|&z| z == y).unwrap();
                        for z in n.drain(..at).collect::<Vec<_>>() {
                            self.push(
                                "statement-added",
                                format!("now runs {}{ctx}", short(&b[z].text)),
                                vec![],
                                None,
                                Some(b[z].pos),
                            );
                        }
                        n.remove(0);
                        self.node(&a[x], &b[y], ctx);
                    }
                    _ => removed.push(x),
                }
            }
            for x in removed {
                self.push(
                    "statement-removed",
                    format!("no longer runs {}{ctx}", short(&a[x].text)),
                    vec![],
                    Some(a[x].pos),
                    None,
                );
            }
            for y in n {
                self.push(
                    "statement-added",
                    format!("now runs {}{ctx}", short(&b[y].text)),
                    vec![],
                    None,
                    Some(b[y].pos),
                );
            }
        }
    }

    /// Two statements that are the same statement, changed.
    fn node(&mut self, a: &Node, b: &Node, ctx: &str) {
        match (&a.body, &b.body) {
            (
                Body::Plain {
                    key: ka,
                    full: fa,
                    parts: pa,
                },
                Body::Plain {
                    key: kb,
                    full: fb,
                    parts: pb,
                },
            ) => {
                if ka != kb && fa != fb {
                    let (x, y) = (short(&a.text), short(&b.text));
                    let msg = if x == y {
                        format!("{y} means something else now: a name in it refers to different data{ctx}")
                    } else {
                        format!("{y}, was {x}{ctx}")
                    };
                    self.push("statement-changed", msg, vec![], Some(a.pos), Some(b.pos));
                }
                for (name, y) in pb {
                    let inner = format!(" in {name} of {}{ctx}", head(&b.text));
                    match pa.iter().find(|p| p.0 == *name) {
                        Some((_, x)) => self.block(x, y, &inner),
                        None => self.push(
                            "statement-changed",
                            format!("{} has a new {name}{ctx}", head(&b.text)),
                            y.iter().map(|n| short(&n.text)).collect(),
                            Some(a.pos),
                            Some(b.pos),
                        ),
                    }
                }
                for (name, x) in pa {
                    if !pb.iter().any(|p| p.0 == *name) {
                        self.push(
                            "statement-changed",
                            format!("{} no longer has {name}{ctx}", head(&b.text)),
                            x.iter().map(|n| short(&n.text)).collect(),
                            Some(a.pos),
                            Some(b.pos),
                        );
                    }
                }
            }
            (Body::Choice { arms: aa, other: oa }, Body::Choice { arms: ab, other: ob }) => {
                // a flipped test with its branches still in place
                if aa.len() == 1 && ab.len() == 1 && aa[0].cond.opposite(&ab[0].cond) {
                    self.push(
                        "condition-changed",
                        format!("IF {}, was the opposite: IF {}{ctx}", ab[0].text, aa[0].text),
                        vec![],
                        Some(aa[0].pos),
                        Some(ab[0].pos),
                    );
                    self.block(&aa[0].body, &ab[0].body, &format!(" when {}{ctx}", ab[0].text));
                    self.block(oa, ob, &format!(" otherwise{ctx}"));
                    return;
                }
                let pairs = lcs(aa, ab, |x, y| x.cond.same(&y.cond));
                let mut left_a: Vec<usize> = (0..aa.len()).filter(|i| !pairs.iter().any(|p| p.0 == *i)).collect();
                let mut left_b: Vec<usize> = (0..ab.len()).filter(|i| !pairs.iter().any(|p| p.1 == *i)).collect();
                for &(x, y) in &pairs {
                    self.block(&aa[x].body, &ab[y].body, &format!(" when {}{ctx}", ab[y].text));
                }
                // same place between the same neighbours: the test changed
                for y in left_b.clone() {
                    let slot = |i: usize, new: bool| pairs.iter().filter(|p| (if new { p.1 } else { p.0 }) < i).count();
                    if let Some(x) = left_a.iter().copied().find(|&x| slot(x, false) == slot(y, true)) {
                        left_a.retain(|&k| k != x);
                        left_b.retain(|&k| k != y);
                        self.push(
                            "condition-changed",
                            format!("tests {}, was {}{ctx}", ab[y].text, aa[x].text),
                            vec![],
                            Some(aa[x].pos),
                            Some(ab[y].pos),
                        );
                        self.block(&aa[x].body, &ab[y].body, &format!(" when {}{ctx}", ab[y].text));
                    }
                }
                for x in left_a {
                    // the same test further down: other cases are tried before it now
                    if ab.iter().any(|y| y.cond.same(&aa[x].cond)) {
                        self.push(
                            "branch-order",
                            format!("the case {} is tried in a different order{ctx}", aa[x].text),
                            vec![],
                            Some(aa[x].pos),
                            None,
                        );
                    } else {
                        self.push(
                            "branch-removed",
                            format!("no longer has a case for {}{ctx}", aa[x].text),
                            aa[x].body.iter().map(|n| short(&n.text)).collect(),
                            Some(aa[x].pos),
                            None,
                        );
                    }
                }
                for y in left_b {
                    if !aa.iter().any(|x| x.cond.same(&ab[y].cond)) {
                        self.push(
                            "branch-added",
                            format!("new case for {}{ctx}", ab[y].text),
                            ab[y].body.iter().map(|n| short(&n.text)).collect(),
                            None,
                            Some(ab[y].pos),
                        );
                    }
                }
                self.block(oa, ob, &format!(" when nothing else matches{ctx}"));
            }
            _ => self.push(
                "statement-changed",
                format!("{}, was {}{ctx}", short(&b.text), short(&a.text)),
                vec![],
                Some(a.pos),
                Some(b.pos),
            ),
        }
    }
}

fn short(s: &str) -> String {
    if s.chars().count() <= 100 {
        s.to_string()
    } else {
        format!("{}...", s.chars().take(97).collect::<String>())
    }
}

/// Enough of a statement to recognise it as a place.
fn head(s: &str) -> String {
    let w: Vec<&str> = s.split_whitespace().take(3).collect();
    w.join(" ")
}

/// How alike two statements with the same verb are, 0 to 1.
fn likeness(a: &Node, b: &Node) -> f64 {
    let words = |n: &Node| -> Vec<String> {
        let mut v: Vec<String> = n.text.split_whitespace().map(|w| w.to_ascii_uppercase()).collect();
        if let Body::Choice { arms, other } = &n.body {
            for x in arms.iter().flat_map(|a| &a.body).chain(other) {
                v.extend(x.text.split_whitespace().map(|w| w.to_ascii_uppercase()));
            }
        }
        if let Body::Plain { parts, .. } = &n.body {
            for x in parts.iter().flat_map(|p| &p.1) {
                v.extend(x.text.split_whitespace().map(|w| w.to_ascii_uppercase()));
            }
        }
        v
    };
    let (x, mut y) = (words(a), words(b));
    let total = x.len() + y.len();
    let mut both = 0;
    for w in &x {
        if let Some(i) = y.iter().position(|z| z == w) {
            y.swap_remove(i);
            both += 1;
        }
    }
    if total == 0 {
        1.0
    } else {
        2.0 * both as f64 / total as f64
    }
}

pub fn compare(o: &Side, n: &Side, everything_runs: bool) -> Vec<Change> {
    let (uo, un) = (units(o.model.program), units(n.model.program));
    let mut pair: Vec<Option<usize>> = vec![None; un.len()]; // new -> old
    let mut used: HashSet<usize> = HashSet::new();
    for (j, u) in un.iter().enumerate() {
        if let Some(i) = (0..uo.len()).find(|i| !used.contains(i) && uo[*i].key() == u.key()) {
            pair[j] = Some(i);
            used.insert(i);
        }
    }
    // same paragraph name in another section
    for (j, u) in un.iter().enumerate() {
        if pair[j].is_none() && !u.name.is_empty() {
            let hits: Vec<usize> = (0..uo.len())
                .filter(|i| !used.contains(i) && uo[*i].name == u.name)
                .collect();
            if let [i] = hits[..] {
                pair[j] = Some(i);
                used.insert(i);
            }
        }
    }
    let procs = |pair: &[Option<usize>]| {
        let po: HashMap<String, String> = uo.iter().map(|u| (u.key(), format!("@{}", u.key()))).collect();
        let pn: HashMap<String, String> = un
            .iter()
            .enumerate()
            .map(|(j, u)| {
                (
                    u.key(),
                    pair[j]
                        .map(|i| format!("@{}", uo[i].key()))
                        .unwrap_or(format!("@new {}", u.key())),
                )
            })
            .collect();
        (po, pn)
    };
    let build = |pair: &[Option<usize>]| -> (Vec<Vec<Node>>, Vec<Vec<Node>>) {
        let (po, pn) = procs(pair);
        (
            uo.iter().map(|u| nodes(&o.canon(&po, &u.section), u)).collect(),
            un.iter().map(|u| nodes(&n.canon(&pn, &u.section), u)).collect(),
        )
    };
    let (mut no, mut nn) = build(&pair);
    // renamed paragraphs: most of the same statements, best match first
    let mut cand: Vec<(f64, usize, usize)> = vec![];
    for (j, b) in nn.iter().enumerate() {
        if pair[j].is_some() {
            continue;
        }
        for (i, a) in no.iter().enumerate() {
            if used.contains(&i) || uo[i].name.is_empty() != un[j].name.is_empty() {
                continue;
            }
            let score = if a.is_empty() && b.is_empty() {
                // two empty paragraphs (exits) in the same place
                if i > 0 && j > 0 && pair[j - 1] == Some(i - 1) {
                    0.7
                } else {
                    0.0
                }
            } else {
                let same = lcs(a, b, |x, y| x.same(y)).len() as f64;
                let all: f64 = a
                    .iter()
                    .zip(b)
                    .map(|(x, y)| if x.verb == y.verb { likeness(x, y) } else { 0.0 })
                    .sum();
                (2.0 * same / (a.len() + b.len()) as f64).max(all / a.len().max(b.len()) as f64)
            };
            if score >= 0.6 {
                cand.push((score, i, j));
            }
        }
    }
    cand.sort_by(|x, y| y.0.total_cmp(&x.0).then(x.1.cmp(&y.1)));
    for (_, i, j) in cand {
        if pair[j].is_none() && used.insert(i) {
            pair[j] = Some(i);
        }
    }
    (no, nn) = build(&pair);

    let (fo, fnew) = (flow(o.model.program, &uo), flow(n.model.program, &un));
    let live_o = |i: usize| everything_runs || fo.opaque || fo.reached.contains(&i);
    let live_n = |j: usize| everything_runs || fnew.opaque || fnew.reached.contains(&j);
    let mut out = Out {
        old: o.loaded,
        new: n.loaded,
        program: n.model.program.name.clone(),
        subject: String::new(),
        dead: false,
        changes: vec![],
    };
    for (j, u) in un.iter().enumerate() {
        out.subject = u.label();
        match pair[j] {
            Some(i) => {
                let old = &uo[i];
                out.dead = true;
                if old.name != u.name || (u.name.is_empty() && old.section != u.section) {
                    out.subject = u.label();
                    out.push(
                        "paragraph-renamed",
                        format!("{} is now {}", old.label(), u.label()),
                        vec![],
                        Some(old.pos),
                        Some(u.pos),
                    );
                    out.changes.last_mut().unwrap().subject = u.label();
                } else if old.section != u.section {
                    out.push(
                        "paragraph-moved",
                        format!("moved from section {} to {}", old.section, u.section),
                        vec![],
                        Some(old.pos),
                        Some(u.pos),
                    );
                    out.changes.last_mut().unwrap().subject = u.label();
                }
                out.dead = !live_o(i) && !live_n(j);
                out.block(&no[i], &nn[j], "");
            }
            None if nn[j].is_empty() => {}
            None => {
                // calling it shows up where it is called
                out.dead = true;
                let what: Vec<String> = nn[j].iter().take(6).map(|x| short(&x.text)).collect();
                out.push(
                    "paragraph-added",
                    format!(
                        "new {} ({} statement{})",
                        u.label(),
                        nn[j].len(),
                        if nn[j].len() == 1 { "" } else { "s" }
                    ),
                    what,
                    None,
                    Some(u.pos),
                );
                out.changes.last_mut().unwrap().subject =
                    format!("{}{}", u.label(), if live_n(j) { "" } else { " (never runs)" });
            }
        }
    }
    for (i, u) in uo.iter().enumerate() {
        if !used.contains(&i) && !no[i].is_empty() {
            out.dead = true;
            out.subject = u.label();
            out.push(
                "paragraph-removed",
                format!("{} is gone", u.label()),
                vec![],
                Some(u.pos),
                None,
            );
            out.changes.last_mut().unwrap().subject =
                format!("{}{}", u.label(), if live_o(i) { "" } else { " (never ran)" });
        }
    }
    order(&uo, &un, &no, &nn, &pair, &fo, &fnew, everything_runs, &mut out);
    out.changes
}

/// Walks both programs together, one paragraph at a time, and says where control
/// goes to different places: past the end of a paragraph, or from the top of a
/// PERFORM or GO TO range whose paragraphs were moved about. Paragraphs that do
/// nothing (`P-EXIT. EXIT.`) don't count as places, only as ends of ranges.
#[allow(clippy::too_many_arguments)]
fn order(
    uo: &[Unit],
    un: &[Unit],
    no: &[Vec<Node>],
    nn: &[Vec<Node>],
    pair: &[Option<usize>],
    fo: &Flow,
    fnew: &Flow,
    everywhere: bool,
    out: &mut Out,
) {
    let (eo, en) = (|i: usize| no[i].is_empty(), |j: usize| nn[j].is_empty());
    let same = |a: usize, b: usize| {
        if a >= BACK || b >= BACK {
            a == b
        } else {
            pair[b] == Some(a)
        }
    };
    let name = |us: &[Unit], i: usize| match i {
        END => "the end of the program".to_string(),
        BACK => "the end of the PERFORM".to_string(),
        i => us[i].label(),
    };
    // (old unit, its range's end, new unit, its range's end)
    let mut todo: Vec<(usize, usize, usize, usize)> = vec![];
    // a place control goes in both, as named; `from` is who to blame if they differ
    let mut said: BTreeSet<(usize, usize, usize)> = BTreeSet::new();
    let mut go = |todo: &mut Vec<_>, out: &mut Out, from: Option<usize>, a: (usize, usize), b: (usize, usize)| {
        let (x, y) = (fo.slide(a.0, a.1, &eo), fnew.slide(b.0, b.1, &en));
        if same(x, y) {
            if x < BACK {
                todo.push((x, a.1, y, b.1));
            }
            return;
        }
        let who = from.unwrap_or(b.0);
        if !said.insert((who, x, y)) {
            return;
        }
        out.dead = false;
        out.subject = if who < BACK {
            un[who].label()
        } else {
            "the program".into()
        };
        let msg = match from {
            Some(_) => format!("after it, control goes on to {}, was {}", name(un, y), name(uo, x)),
            None => format!("starting there runs {} first, was {}", name(un, y), name(uo, x)),
        };
        out.push("falls-through", msg, vec![], None, un.get(who).map(|u| u.pos));
    };
    for (a, b) in fo.starts.iter().zip(&fnew.starts) {
        go(&mut todo, out, None, *a, *b);
    }
    if everywhere || fo.opaque || fnew.opaque {
        for (j, i) in pair.iter().enumerate() {
            if let Some(i) = i {
                go(&mut todo, out, None, (*i, END), (j, END));
            }
        }
    }
    let mut seen = HashSet::new();
    while let Some(s) = todo.pop() {
        if !seen.insert(s) {
            continue;
        }
        let (i, ei, j, ej) = s;
        if !fo.closed[i] && !fnew.closed[j] {
            go(&mut todo, out, Some(j), (fo.after(i, ei), ei), (fnew.after(j, ej), ej));
        }
        if let (Some(a), Some(b)) = (fo.leaves[i], fnew.leaves[j]) {
            go(&mut todo, out, Some(j), (fo.after(a, ei), ei), (fnew.after(b, ej), ej));
        }
        // the same names, in both; other names are changed statements
        for &(a, ea, na) in &fo.calls[i] {
            for &(b, eb, _) in fnew.calls[j]
                .iter()
                .filter(|c| pair[c.0] == Some(a) && pair[c.2] == Some(na))
            {
                go(&mut todo, out, None, (a, ea), (b, eb));
            }
        }
        for &a in &fo.jumps[i] {
            for &b in fnew.jumps[j].iter().filter(|b| pair[**b] == Some(a)) {
                go(&mut todo, out, None, (a, ei), (b, ej));
            }
        }
    }
    let kept: Vec<usize> = pair.iter().flatten().copied().filter(|&i| !no[i].is_empty()).collect();
    if said.is_empty() && kept.windows(2).any(|w| w[0] > w[1]) {
        out.dead = true;
        out.subject = "paragraph order".into();
        out.push(
            "paragraphs-reordered",
            "the paragraphs were moved around, and still run in the same order".into(),
            vec![],
            None,
            None,
        );
        out.changes.last_mut().unwrap().subject = "paragraph order".into();
    }
}
