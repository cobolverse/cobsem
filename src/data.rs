// SPDX-License-Identifier: MIT
//! Which data item became which, and what that did to every record.

use std::collections::{BTreeMap, HashMap, HashSet};

use cobfront::ast::*;

use crate::canon::Canon;
use crate::layout::{float_edited, usage_name, Kind};
use crate::load::Loaded;
use crate::model::{Item, Model, Section, Touch};
use crate::report::{Change, Impact, Place};

/// The pairing of two programs' data items.
pub struct Match {
    /// New item for each old one.
    pub fwd: Vec<Option<usize>>,
    pub back: Vec<Option<usize>>,
}

impl Match {
    fn pair(&mut self, o: usize, n: usize) {
        self.fwd[o] = Some(n);
        self.back[n] = Some(o);
    }

    /// Shared identities: an old item and what it became have the same one.
    pub fn ids(&self) -> (Vec<String>, Vec<String>) {
        let o = (0..self.fwd.len()).map(|i| format!("#{i}")).collect();
        let n = self
            .back
            .iter()
            .enumerate()
            .map(|(j, b)| b.map(|i| format!("#{i}")).unwrap_or(format!("#new{j}")))
            .collect();
        (o, n)
    }
}

pub fn match_items(old: &Model, new: &Model) -> Match {
    let mut m = Match {
        fwd: vec![None; old.items.len()],
        back: vec![None; new.items.len()],
    };
    let mut sections: Vec<Section> = vec![];
    for it in old.items.iter().chain(&new.items) {
        if !sections.contains(&it.section) {
            sections.push(it.section.clone());
        }
    }
    let top = |md: &Model, s: &Section| -> Vec<usize> {
        (0..md.items.len())
            .filter(|&i| md.items[i].laid.parent.is_none() && md.items[i].section == *s)
            .collect()
    };
    for s in &sections {
        siblings(old, new, &top(old, s), &top(new, s), &mut m);
    }
    // the same unique name somewhere else: it moved to another group or section
    let count = |md: &Model| {
        let mut c: HashMap<String, usize> = HashMap::new();
        for it in &md.items {
            *c.entry(it.name().into()).or_default() += 1;
        }
        c
    };
    let (co, cn) = (count(old), count(new));
    for o in 0..old.items.len() {
        let name = old.items[o].name();
        if m.fwd[o].is_some() || old.items[o].is_filler() || co.get(name) != Some(&1) || cn.get(name) != Some(&1) {
            continue;
        }
        let n = new.items.iter().position(|x| x.name() == name).unwrap();
        if m.back[n].is_none() && old.items[o].is_storage() == new.items[n].is_storage() {
            m.pair(o, n);
            let (a, b) = (old.items[o].children.clone(), new.items[n].children.clone());
            siblings(old, new, &a, &b, &mut m);
        }
    }
    m
}

/// Pair the items of one group (or the records of one section).
fn siblings(old: &Model, new: &Model, os: &[usize], ns: &[usize], m: &mut Match) {
    let free = |m: &Match, os: &[usize], ns: &[usize]| -> (Vec<usize>, Vec<usize>) {
        (
            os.iter().copied().filter(|&i| m.fwd[i].is_none()).collect(),
            ns.iter().copied().filter(|&j| m.back[j].is_none()).collect(),
        )
    };
    // by name, in order (a name can repeat)
    let (fo, _) = free(m, os, ns);
    for o in fo {
        if old.items[o].is_filler() {
            continue;
        }
        if let Some(&n) = ns.iter().find(|&&n| {
            m.back[n].is_none()
                && new.items[n].name() == old.items[o].name()
                && new.items[n].is_storage() == old.items[o].is_storage()
        }) {
            m.pair(o, n);
        }
    }
    // renamed: the same shape in the same place
    let place = |list: &[usize], i: usize, other: &dyn Fn(usize) -> Option<usize>| -> Option<Option<usize>> {
        let k = list.iter().position(|&x| x == i)?;
        // what comes before, in the other program's terms
        if k == 0 {
            return Some(None);
        }
        other(list[k - 1]).map(Some)
    };
    loop {
        let (fo, fnew) = free(m, os, ns);
        let mut hit = None;
        'find: for &o in &fo {
            for &n in &fnew {
                let (a, b) = (&old.items[o], &new.items[n]);
                if a.is_filler() != b.is_filler() || !same_shape(old, o, new, n) {
                    continue;
                }
                let before_o = place(os, o, &|x| m.fwd[x]);
                let k = ns.iter().position(|&x| x == n).unwrap();
                let before_n = if k == 0 { None } else { Some(ns[k - 1]) };
                let same_offset = a.laid.parent.is_some() && rel(old, o) == rel(new, n);
                if before_o == Some(before_n) || same_offset {
                    hit = Some((o, n));
                    break 'find;
                }
            }
        }
        match hit {
            Some((o, n)) => m.pair(o, n),
            None => break,
        }
    }
    // fillers that changed size: the ones after the same item
    let (fo, fnew) = free(m, os, ns);
    for o in fo {
        if !old.items[o].is_filler() || !old.items[o].is_storage() {
            continue;
        }
        let ko = os.iter().position(|&x| x == o).unwrap();
        let last = |list: &[usize], k: usize, done: &dyn Fn(usize) -> Option<usize>| {
            list[..k].iter().rev().find_map(|&x| done(x))
        };
        let po = last(os, ko, &|x| m.fwd[x]);
        let cand = fnew.iter().copied().find(|&n| {
            let kn = ns.iter().position(|&x| x == n).unwrap();
            m.back[n].is_none()
                && new.items[n].is_filler()
                && new.items[n].is_storage()
                && last(ns, kn, &|x| m.back[x].map(|_| x)) == po
        });
        if let Some(n) = cand {
            m.pair(o, n);
        }
    }
    for &o in os {
        if let Some(n) = m.fwd[o] {
            let (a, b) = (old.items[o].children.clone(), new.items[n].children.clone());
            siblings(old, new, &a, &b, m);
        }
    }
}

fn rel(m: &Model, i: usize) -> u32 {
    let p = m.items[i].laid.parent.map(|p| m.items[p].laid.offset).unwrap_or(0);
    m.items[i].laid.offset - p
}

fn same_shape(old: &Model, o: usize, new: &Model, n: usize) -> bool {
    let (a, b) = (&old.items[o], &new.items[n]);
    if a.laid.kind != b.laid.kind {
        return false;
    }
    if !a.is_storage() {
        return a.ast.level == b.ast.level
            && cond_values(a.ast) == cond_values(b.ast)
            && a.laid.kind == Kind::Condition;
    }
    a.laid.size == b.laid.size
        && a.laid.occurs == b.laid.occurs
        && (a.is_group() || kind_of(a) == kind_of(b))
        && storage_kids(old, o) == storage_kids(new, n)
}

fn storage_kids(m: &Model, i: usize) -> usize {
    m.items[i].children.iter().filter(|&&c| m.items[c].is_storage()).count()
}

fn cond_values(d: &DataItem) -> String {
    let one = |v: &Value| match v {
        Value::Literal { lit } => Canon::literal(lit, true),
        Value::Figurative { fig, .. } => format!("{fig:?}"),
        Value::AllLiteral { lit } => format!("ALL {}", Canon::literal(lit, false)),
    };
    d.condition_values
        .iter()
        .map(|c| {
            format!(
                "{}{}",
                one(&c.from),
                c.thru.as_ref().map(|t| format!(" THRU {}", one(t))).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// What an item's bytes mean, apart from its size: two spellings of one PICTURE are equal.
fn kind_of(i: &Item) -> String {
    let l = &i.laid;
    let sign = match &l.sign {
        Some(s) if l.picture.as_ref().is_some_and(|p| p.signed) => format!(
            " SIGN {}{}",
            if s.leading { "LEADING" } else { "TRAILING" },
            if s.separate { " SEPARATE" } else { "" }
        ),
        _ => String::new(),
    };
    // SIGN TRAILING without SEPARATE is the default
    let sign = if sign == " SIGN TRAILING" { String::new() } else { sign };
    let usage = match &l.usage {
        Some(Usage::FixedBinary { word, signed }) => format!("{word} signed={signed}"),
        u => usage_name(u.as_ref()),
    };
    let pic = l.picture.as_ref().map(|p| p.expanded.clone()).unwrap_or_default();
    format!("{pic}|{usage}{sign}")
}

/// `PIC S9(5)V99 COMP-3`, as written but on one line.
pub fn describe(i: &Item) -> String {
    let mut s = match &i.laid.picture {
        Some(p) => format!("PIC {}", p.text),
        None if i.is_group() => "a group".into(),
        None => String::new(),
    };
    if i.laid.usage.is_some() && !matches!(i.laid.usage, Some(Usage::Display)) && !i.is_group() {
        if !s.is_empty() {
            s.push(' ');
        }
        s += &usage_name(i.laid.usage.as_ref());
    }
    if let Some(sg) = &i.laid.sign {
        if i.laid.picture.as_ref().is_some_and(|p| p.signed) {
            s += &format!(
                " SIGN {}{}",
                if sg.leading { "LEADING" } else { "TRAILING" },
                if sg.separate { " SEPARATE" } else { "" }
            );
        }
    }
    s
}

pub fn bytes(n: u32) -> String {
    if n == 1 {
        "1 byte".into()
    } else {
        format!("{n} bytes")
    }
}

fn value_text(d: &DataItem) -> String {
    match &d.value {
        None => "no VALUE".into(),
        Some(Value::Literal { lit }) => format!("VALUE {}", lit.text),
        Some(Value::Figurative { fig, .. }) => format!("VALUE {}", format!("{fig:?}").to_uppercase()),
        Some(Value::AllLiteral { lit }) => format!("VALUE ALL {}", lit.text),
    }
}

fn value_key(i: &Item) -> String {
    match &i.ast.value {
        None => String::new(),
        Some(Value::Literal { lit }) => Canon::literal(lit, i.numeric()),
        Some(Value::Figurative {
            fig: Figurative::Zero, ..
        }) if i.numeric() => "n0".into(),
        Some(Value::Figurative { fig, .. }) => format!("{fig:?}"),
        Some(Value::AllLiteral { lit }) => format!("ALL {}", Canon::literal(lit, false)),
    }
}

/// Digits before and after the decimal point.
fn digits(i: &Item) -> Option<(i32, i32)> {
    match &i.laid.usage {
        Some(Usage::Float { .. } | Usage::FixedBinary { .. } | Usage::Index | Usage::Pointer { .. }) => None,
        _ => i
            .laid
            .picture
            .as_ref()
            .filter(|p| p.category == PicCategory::Numeric)
            .map(|p| (p.digits as i32 - p.scale, p.scale)),
    }
}

/// What a MOVE from one item to another cuts off: (characters or integer digits, decimals).
fn loss(from: &Item, to: &Item) -> (i32, i32) {
    let alnum = |i: &Item| {
        i.is_group()
            || i.laid
                .picture
                .as_ref()
                .is_some_and(|p| matches!(p.category, PicCategory::Alphanumeric | PicCategory::Alphabetic))
    };
    if alnum(from) && alnum(to) {
        return ((from.laid.size as i32 - to.laid.size as i32).max(0), 0);
    }
    match (digits(from), digits(to)) {
        (Some(a), Some(b)) => ((a.0 - b.0).max(0), (a.1 - b.1).max(0)),
        _ => (0, 0),
    }
}

pub struct DataDiff<'a> {
    pub old: &'a Model<'a>,
    pub new: &'a Model<'a>,
    pub lo: &'a Loaded,
    pub ln: &'a Loaded,
    pub m: &'a Match,
    pub changes: Vec<Change>,
}

impl DataDiff<'_> {
    fn place(&self, i: usize, new: bool) -> Option<Place> {
        Some(if new {
            self.ln.place(self.new.items[i].laid.pos)
        } else {
            self.lo.place(self.old.items[i].laid.pos)
        })
    }

    fn label(&self, m: &Model, i: usize) -> String {
        let it = &m.items[i];
        if it.is_filler() {
            format!("FILLER at byte {}", it.laid.offset + 1)
        } else {
            it.name().to_string()
        }
    }

    /// Does anything outside the program see this storage?
    fn contract(&self, m: &Model, i: usize) -> bool {
        let l = if std::ptr::eq(m, self.new) { self.ln } else { self.lo };
        let it = &m.items[i];
        if l.copybook {
            return true;
        }
        match &it.section {
            Section::File(f) => !m.program.data.files.iter().any(|x| x.name == *f && x.sort),
            Section::Linkage => true,
            Section::Working | Section::Local => m.items[it.laid.record].ast.external,
            Section::Screen => false,
        }
    }

    fn used(&self, m: &Model, i: usize) -> bool {
        (if std::ptr::eq(m, self.new) {
            self.ln.copybook
        } else {
            self.lo.copybook
        }) || m.used(i)
    }

    fn lines(&self, m: &Model, l: &Loaded, items: &[usize], touch: impl Fn(Touch) -> bool) -> Vec<String> {
        let mut v: Vec<Place> = m
            .refs
            .iter()
            .filter(|r| items.contains(&r.item) && touch(r.touch))
            .map(|r| l.place(r.pos))
            .collect();
        v.sort_by(|a, b| (&a.file, a.line).cmp(&(&b.file, b.line)));
        v.dedup();
        v.iter().map(|p| p.to_string()).collect()
    }

    fn uses(&self, n: usize) -> Vec<String> {
        let v = self.lines(self.new, self.ln, &[n], |_| true);
        match v.len() {
            0 => vec![],
            1 => vec![format!("used at {}", v[0])],
            k if k <= 4 => vec![format!("used at {}", v.join(", "))],
            k => vec![format!("used in {k} places, first at {}", v[..3].join(", "))],
        }
    }

    pub fn run(&mut self) {
        let (old, new) = (self.old, self.new);
        let mut records: Vec<(Option<usize>, Option<usize>)> = vec![];
        for n in 0..new.items.len() {
            if new.items[n].laid.parent.is_none() {
                records.push((self.m.back[n], Some(n)));
            }
        }
        for o in 0..old.items.len() {
            if old.items[o].laid.parent.is_none() && self.m.fwd[o].is_none() {
                records.push((Some(o), None));
            }
        }
        for (o, n) in records {
            match (o, n) {
                (Some(o), Some(n)) if old.items[o].laid.parent.is_none() => self.record(o, n),
                (Some(_), Some(n)) => {
                    let msg = format!("{} is now a record of its own", new.items[n].name());
                    self.moved_home(n, msg);
                }
                (None, Some(n)) => self.record_added(n),
                (Some(o), None) => self.record_removed(o),
                (None, None) => {}
            }
        }
        for n in 0..new.items.len() {
            if let Some(o) = self.m.back[n] {
                self.attributes(o, n);
                let same_home = match (old.items[o].laid.parent, new.items[n].laid.parent) {
                    (Some(a), Some(b)) => self.m.fwd[a] == Some(b),
                    (None, None) => old.items[o].section == new.items[n].section,
                    (Some(_), None) => true, // said above
                    (None, Some(_)) => false,
                };
                if !same_home {
                    let to = new.items[n]
                        .laid
                        .parent
                        .map(|p| self.label(new, p))
                        .unwrap_or_else(|| new.items[n].section.describe());
                    let from = old.items[o]
                        .laid
                        .parent
                        .map(|p| self.label(old, p))
                        .unwrap_or_else(|| old.items[o].section.describe());
                    self.moved_home(n, format!("{} moved from {from} to {to}", self.label(new, n)));
                }
            }
        }
        self.truncation();
    }

    fn moved_home(&mut self, n: usize, message: String) {
        let o = self.m.back[n].unwrap();
        let impact = if self.contract(self.new, n) || self.contract(self.old, o) {
            Impact::Breaking
        } else if self.used(self.new, n) || self.used(self.old, o) {
            Impact::Behavior
        } else {
            Impact::Safe
        };
        let subject = self.subject(self.new, n);
        self.push(impact, "field-regrouped", subject, message, vec![], Some(o), Some(n));
    }

    fn subject(&self, m: &Model, i: usize) -> String {
        let r = m.items[i].laid.record;
        let it = &m.items[r];
        match &it.section {
            _ if self.ln.copybook => format!("record {}", it.name()),
            Section::File(f) => format!("file {f}, record {}", it.name()),
            s => format!("{} {}", s.describe(), it.name()),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        impact: Impact,
        kind: &'static str,
        subject: String,
        message: String,
        details: Vec<String>,
        o: Option<usize>,
        n: Option<usize>,
    ) {
        let c = Change {
            impact,
            kind,
            program: self.new.program.name.clone(),
            subject,
            message,
            details,
            old: o.and_then(|i| self.place(i, false)),
            new: n.and_then(|i| self.place(i, true)),
        };
        self.changes.push(c);
    }

    fn record_added(&mut self, n: usize) {
        let it = &self.new.items[n];
        if !it.is_storage() {
            return;
        }
        let contract = self.contract(self.new, n);
        let redef = it
            .ast
            .redefines
            .as_ref()
            .map(|r| format!(", another view of {r}"))
            .unwrap_or_default();
        let msg = format!("new record {} ({}){redef}", it.name(), bytes(it.laid.total()));
        // using it shows up as changed statements; a parameter shows up in USING
        let impact = if contract && matches!(it.section, Section::File(_)) && !self.ln.copybook {
            Impact::Behavior
        } else {
            Impact::Safe
        };
        let s = self.subject(self.new, n);
        self.push(impact, "record-added", s, msg, vec![], None, Some(n));
    }

    fn record_removed(&mut self, o: usize) {
        let it = &self.old.items[o];
        if !it.is_storage() {
            return;
        }
        let impact = if self.contract(self.old, o)
            && (self.lo.copybook || matches!(it.section, Section::File(_)) || it.ast.external)
        {
            Impact::Breaking
        } else {
            Impact::Safe
        };
        let s = self.subject(self.old, o);
        let msg = format!("record {} ({}) is gone", it.name(), bytes(it.laid.total()));
        self.push(impact, "record-removed", s, msg, vec![], Some(o), None);
    }

    /// Offsets and sizes inside one record.
    fn record(&mut self, o: usize, n: usize) {
        let (old, new) = (self.old, self.new);
        let (io, inw) = (&old.items[o], &new.items[n]);
        if !io.is_storage() {
            return;
        }
        let subject = self.subject(new, n);
        let contract = self.contract(new, n) || self.contract(old, o);
        let used = self.used(new, n) || self.used(old, o);
        let mut touched: HashSet<usize> = HashSet::new(); // new items whose bytes changed place or shape
        let kids_n: Vec<usize> = std::iter::once(n)
            .chain(new.descendants(n))
            .filter(|&i| new.items[i].is_storage())
            .collect();
        let kids_o: Vec<usize> = std::iter::once(o)
            .chain(old.descendants(o))
            .filter(|&i| old.items[i].is_storage())
            .collect();
        let in_record = |i: usize| self.m.fwd[i].is_some_and(|x| kids_n.contains(&x));

        // what grew, shrank, came or went: the causes of every move
        struct Cause {
            at: u32, // new offset
            delta: i64,
            why: String,
        }
        let mut causes: Vec<Cause> = vec![];
        for &x in &kids_n {
            let it = &new.items[x];
            match self.m.back[x].filter(|b| kids_o.contains(b)) {
                Some(b) => {
                    let a = &old.items[b];
                    let d = it.laid.total() as i64 - a.laid.total() as i64;
                    if d != 0
                        && !(it.is_group() && a.is_group() && it.laid.occurs == a.laid.occurs)
                        && it.ast.redefines.is_none()
                    {
                        causes.push(Cause {
                            at: it.laid.offset,
                            delta: d,
                            why: format!(
                                "{} {} {}",
                                self.label(new, x),
                                if d > 0 { "grew" } else { "shrank" },
                                bytes(d.unsigned_abs() as u32)
                            ),
                        });
                    }
                }
                None if it.ast.redefines.is_none()
                    && it.laid.parent.is_none_or(|p| p == n || self.m.back[p].is_some()) =>
                {
                    causes.push(Cause {
                        at: it.laid.offset,
                        delta: it.laid.total() as i64,
                        why: format!("{} ({}) was added", self.label(new, x), bytes(it.laid.total())),
                    });
                }
                _ => {}
            }
        }
        for &x in &kids_o {
            let it = &old.items[x];
            if !in_record(x) && it.ast.redefines.is_none() && it.laid.parent.is_none_or(|p| p == o || in_record(p)) {
                // where it would be now: after the nearest item before it that is still here
                let before = kids_o
                    .iter()
                    .copied()
                    .filter(|&k| old.items[k].laid.offset < it.laid.offset && !old.items[k].is_group() && in_record(k))
                    .max_by_key(|&k| old.items[k].laid.offset);
                let at = before
                    .map(|k| new.items[self.m.fwd[k].unwrap()].laid.offset + 1)
                    .unwrap_or(0);
                causes.push(Cause {
                    at,
                    delta: -(it.laid.total() as i64),
                    why: format!("{} ({}) was removed", self.label(old, x), bytes(it.laid.total())),
                });
            }
        }

        // fields that moved, in runs that moved together
        let mut runs: Vec<(i64, Vec<usize>)> = vec![];
        for &x in kids_n.iter().skip(1) {
            let Some(b) = self.m.back[x].filter(|b| kids_o.contains(b)) else {
                continue;
            };
            let d = new.items[x].laid.offset as i64 - old.items[b].laid.offset as i64;
            // a group that moved with everything in it is told by its name alone
            if let Some(p) = new.items[x].laid.parent {
                if let Some(pb) = self.m.back[p] {
                    let pd = new.items[p].laid.offset as i64 - old.items[pb].laid.offset as i64;
                    if d == pd && p != n && kids_o.contains(&pb) {
                        if d != 0 {
                            touched.insert(x);
                        }
                        continue;
                    }
                }
            }
            if d == 0 {
                runs.push((0, vec![]));
                continue;
            }
            touched.insert(x);
            if new.items[x].is_filler() {
                continue;
            }
            match runs.last_mut() {
                Some(r) if r.0 == d => r.1.push(x),
                _ => runs.push((d, vec![x])),
            }
        }
        let sz = (io.laid.total(), inw.laid.total());
        if sz.0 != sz.1 {
            let why: Vec<String> = causes.iter().map(|c| c.why.clone()).collect();
            let impact = if contract { Impact::Breaking } else { Impact::Safe };
            if inw.is_group() && io.is_group() {
                let details = if why.is_empty() || why.len() > 4 {
                    vec![]
                } else {
                    vec![format!("because {}", list(&why))]
                };
                self.push(
                    impact,
                    "record-resized",
                    subject.clone(),
                    format!("{} is {} bytes long, was {}", inw.name(), sz.1, sz.0),
                    details,
                    Some(o),
                    Some(n),
                );
            }
        }
        for (d, xs) in runs.iter().filter(|r| !r.1.is_empty()) {
            let first = xs[0];
            let last = *xs.last().unwrap();
            let fo = self.m.back[first].unwrap();
            let who = if xs.len() == 1 {
                self.label(new, first)
            } else if xs.len() == 2 {
                format!("{} and {}", self.label(new, first), self.label(new, last))
            } else {
                format!(
                    "{} to {} ({} fields)",
                    self.label(new, first),
                    self.label(new, last),
                    xs.len()
                )
            };
            let at = new.items[first].laid.offset;
            let mine: Vec<&Cause> = causes
                .iter()
                .filter(|c| c.at < at || (c.at == at && c.delta < 0))
                .collect();
            let details = if !mine.is_empty() && mine.iter().map(|c| c.delta).sum::<i64>() == *d {
                let w: Vec<String> = mine.iter().map(|c| c.why.clone()).collect();
                if w.len() > 4 {
                    vec![format!(
                        "because {} and {} more changes before it",
                        w[..3].join(", "),
                        w.len() - 3
                    )]
                } else {
                    vec![format!("because {}", list(&w))]
                }
            } else {
                vec!["because the fields are in a different order".to_string()]
            };
            let from = old.items[fo].laid.offset;
            let msg = format!(
                "{who} moved {} {} (byte {} -> {})",
                bytes(d.unsigned_abs() as u32),
                if *d > 0 { "later" } else { "earlier" },
                from + 1,
                at + 1
            );
            // inside a program, moving a named field changes nothing by itself
            let impact = if contract { Impact::Breaking } else { Impact::Safe };
            self.push(
                impact,
                "field-moved",
                subject.clone(),
                msg,
                details,
                Some(fo),
                Some(first),
            );
        }

        // fields that came and went
        for &x in &kids_n {
            if self.m.back[x].is_some() || !new.items[x].laid.parent.is_some_and(|p| self.m.back[p].is_some()) {
                continue;
            }
            touched.insert(x);
            let it = &new.items[x];
            if it.is_filler() {
                continue;
            }
            let d = describe(it);
            let view = it
                .ast
                .redefines
                .as_ref()
                .map(|r| format!(", another view of {r}"))
                .unwrap_or_default();
            let end = it.laid.offset + it.laid.total();
            let msg = format!(
                "new field {} ({}) at bytes {}-{}{view}",
                it.name(),
                if d.is_empty() || it.is_group() {
                    bytes(it.laid.total())
                } else {
                    d
                },
                it.laid.offset + 1,
                end.max(it.laid.offset + 1)
            );
            // bytes nobody used before, and nothing else moved: files and callers still fit
            let quiet = sz.0 == sz.1 && runs.iter().all(|r| r.1.is_empty());
            let over_filler = quiet && it.ast.redefines.is_none() && self.was_filler(&kids_o, it.laid.offset, end);
            let details = if over_filler && contract {
                vec!["it uses bytes that were FILLER, so nothing else moved".to_string()]
            } else {
                vec![]
            };
            let impact = if contract && it.ast.redefines.is_none() && !over_filler {
                Impact::Breaking
            } else {
                Impact::Safe
            };
            self.push(impact, "field-added", subject.clone(), msg, details, None, Some(x));
        }
        for &x in &kids_o {
            if self.m.fwd[x].is_some() || !old.items[x].laid.parent.is_some_and(|p| self.m.fwd[p].is_some()) {
                continue;
            }
            touched.insert(old.items[x].laid.parent.and_then(|p| self.m.fwd[p]).unwrap_or(n));
            let it = &old.items[x];
            if it.is_filler() {
                continue;
            }
            let impact = if contract { Impact::Breaking } else { Impact::Safe };
            let msg = format!(
                "field {} ({}) is gone",
                it.name(),
                if it.is_group() {
                    bytes(it.laid.total())
                } else {
                    describe(it)
                }
            );
            self.push(impact, "field-removed", subject.clone(), msg, vec![], Some(x), None);
        }

        // reshaped fields count as touched too
        for &x in &kids_n {
            if let Some(b) = self.m.back[x] {
                let (a, c) = (&old.items[b], &new.items[x]);
                if a.laid.total() != c.laid.total()
                    || (!c.is_group() && kind_of(a) != kind_of(c))
                    || (!c.is_group() && value_key(a) != value_key(c) && c.is_filler())
                {
                    touched.insert(x);
                }
            }
        }
        // for a file or a parameter, the changes above already say who must change
        if touched.is_empty() || !used || contract {
            return;
        }
        self.groups_used_whole(o, n, &touched, &subject);
    }

    fn was_filler(&self, kids_o: &[usize], from: u32, to: u32) -> bool {
        kids_o.iter().filter(|&&i| !self.old.items[i].is_group()).all(|&i| {
            let l = &self.old.items[i].laid;
            self.old.items[i].is_filler() || l.offset >= to || l.offset + l.total() <= from
        })
    }

    /// The layout of a group matters where the program treats the group, or
    /// another view of its bytes, as one thing.
    fn groups_used_whole(&mut self, o: usize, n: usize, touched: &HashSet<usize>, subject: &str) {
        let (old, new) = (self.old, self.new);
        let groups: Vec<usize> = std::iter::once(n)
            .chain(new.descendants(n))
            .filter(|&g| new.items[g].is_group() && touched.iter().any(|&t| t != g && new.within(t, g)))
            .collect();
        let mut by_verb: BTreeMap<(&'static str, bool), Vec<(usize, Place)>> = BTreeMap::new();
        for r in &new.refs {
            if groups.contains(&r.item) && r.touch != Touch::Fill {
                by_verb
                    .entry((r.verb, r.touch == Touch::Escapes))
                    .or_default()
                    .push((r.item, self.ln.place(r.pos)));
            }
        }
        for ((verb, escapes), mut v) in by_verb {
            v.sort_by(|a, b| (&a.1.file, a.1.line).cmp(&(&b.1.file, b.1.line)));
            v.dedup();
            let g = v[0].0;
            let what = if verb.is_empty() {
                "used as a whole".to_string()
            } else {
                format!("used as a whole by {verb}")
            };
            let at: Vec<String> = v.iter().map(|x| x.1.to_string()).collect();
            let impact = if escapes { Impact::Breaking } else { Impact::Behavior };
            let msg = format!("{} is {what}, so its new layout matters there", new.items[g].name());
            let details = vec![if at.len() > 4 {
                format!("at {} and {} more places", at[..3].join(", "), at.len() - 3)
            } else {
                format!("at {}", at.join(", "))
            }];
            self.push(
                impact,
                "group-layout",
                subject.to_string(),
                msg,
                details,
                self.m.back[g],
                Some(g),
            );
        }
        // other views of the same bytes
        if !(new.has_views(n) || old.has_views(o)) {
            return;
        }
        let direct: Vec<usize> = new
            .refs
            .iter()
            .map(|r| r.item)
            .filter(|&i| new.same_area(i, n))
            .collect();
        if !direct.is_empty() {
            let mut views: Vec<String> = vec![];
            for (i, it) in new.items.iter().enumerate() {
                if new.same_area(i, n) && (it.ast.redefines.is_some() || it.laid.kind == Kind::Renames) {
                    views.push(format!(
                        "{} {} {}",
                        self.label(new, i),
                        if it.ast.redefines.is_some() {
                            "REDEFINES"
                        } else {
                            "RENAMES part of"
                        },
                        it.ast
                            .redefines
                            .clone()
                            .unwrap_or_else(|| new.items[it.laid.record].name().into())
                    ));
                }
            }
            let msg = format!(
                "{} has more than one view of its bytes, and they no longer line up the way they did",
                new.items[n].name()
            );
            self.push(
                Impact::Behavior,
                "views-shifted",
                subject.to_string(),
                msg,
                views,
                Some(o),
                Some(n),
            );
        }
    }

    /// What an item is, rather than where.
    fn attributes(&mut self, o: usize, n: usize) {
        let (old, new) = (self.old, self.new);
        let (a, b) = (&old.items[o], &new.items[n]);
        let subject = self.subject(new, n);
        let contract = self.contract(new, n) || self.contract(old, o);
        let used = self.used(new, n) || self.used(old, o);
        let soft = if used { Impact::Behavior } else { Impact::Safe };
        let hard = if contract { Impact::Breaking } else { soft };
        let name = self.label(new, n);

        if a.name() != b.name() {
            let mut details = vec![];
            let impact = if self.ln.copybook {
                details.push("programs that COPY this and use the old name won't compile".to_string());
                Impact::Breaking
            } else {
                Impact::Safe
            };
            self.push(
                impact,
                "renamed",
                subject.clone(),
                format!("{} is now called {}", a.name(), b.name()),
                details,
                Some(o),
                Some(n),
            );
        }
        match b.laid.kind {
            Kind::Condition => {
                if cond_values(a.ast) != cond_values(b.ast) || a.ast.condition_any != b.ast.condition_any {
                    let msg = format!("{name} means {}, was {}", cond_text(b.ast), cond_text(a.ast));
                    let u = self.uses(n);
                    let i = if new.refs.iter().any(|r| r.item == n) || self.ln.copybook {
                        Impact::Behavior
                    } else {
                        Impact::Safe
                    };
                    self.push(i, "condition-values", subject.clone(), msg, u, Some(o), Some(n));
                }
                if format!("{:?}", a.ast.false_value.as_ref().map(strip))
                    != format!("{:?}", b.ast.false_value.as_ref().map(strip))
                {
                    self.push(
                        soft,
                        "condition-values",
                        subject,
                        format!("{name} has a different FALSE value"),
                        vec![],
                        Some(o),
                        Some(n),
                    );
                }
                return;
            }
            Kind::Constant => {
                let t = |d: &DataItem| {
                    d.constant
                        .as_ref()
                        .map(cobfront::printer::expr)
                        .unwrap_or_else(|| value_text(d))
                };
                if t(a.ast) != t(b.ast) {
                    // where it is used as a value the statement changes too
                    let msg = format!("constant {name} is {}, was {}", t(b.ast), t(a.ast));
                    let u = self.uses(n);
                    self.push(Impact::Behavior, "constant-value", subject, msg, u, Some(o), Some(n));
                }
                return;
            }
            Kind::Renames => {
                if (a.laid.offset, a.laid.size) != (b.laid.offset, b.laid.size) {
                    let msg = format!(
                        "{name} covers bytes {}-{}, was {}-{}",
                        b.laid.offset + 1,
                        b.laid.offset + b.laid.size,
                        a.laid.offset + 1,
                        a.laid.offset + a.laid.size
                    );
                    self.push(soft, "renames-range", subject, msg, vec![], Some(o), Some(n));
                }
                return;
            }
            _ => {}
        }
        // a FILLER's shape is told by what moved around it
        let filler = a.is_filler() && b.is_filler();
        if a.is_group() != b.is_group() {
            let t = |i: &Item| {
                if i.is_group() {
                    format!("a group of {}", bytes(i.laid.size))
                } else {
                    describe(i)
                }
            };
            self.push(
                hard,
                "field-type",
                subject.clone(),
                format!("{name} is now {}, was {}", t(b), t(a)),
                vec![],
                Some(o),
                Some(n),
            );
        } else if !b.is_group() && kind_of(a) != kind_of(b) && !filler {
            let mut details = vec![];
            if a.laid.size != b.laid.size {
                details.push(format!("{} -> {}", bytes(a.laid.size), bytes(b.laid.size)));
            }
            if let (Some(x), Some(y)) = (digits(a), digits(b)) {
                let mut d = vec![];
                if x.0 != y.0 {
                    d.push(format!("{} digits before the decimal point, was {}", y.0, x.0));
                }
                if x.1 != y.1 {
                    d.push(format!("{} after it, was {}", y.1, x.1));
                }
                if !d.is_empty() {
                    details.push(d.join("; "));
                }
                let s = |i: &Item| i.laid.picture.as_ref().is_some_and(|p| p.signed);
                if s(a) != s(b) {
                    details.push(if s(b) {
                        "it can be negative now".into()
                    } else {
                        "it can no longer be negative".to_string()
                    });
                }
            }
            details.extend(self.uses(n));
            let (kind, msg) = if a.laid.size != b.laid.size {
                (
                    "field-resized",
                    format!("{name} is {}, was {}", describe(b), describe(a)),
                )
            } else {
                ("field-type", format!("{name} is {}, was {}", describe(b), describe(a)))
            };
            self.push(hard, kind, subject.clone(), msg, details, Some(o), Some(n));
        }
        let occ = |i: &Item| {
            i.laid
                .occurs_clauses
                .iter()
                .map(|c| {
                    let dep = c
                        .depending_on
                        .as_ref()
                        .map(|d| format!(" DEPENDING ON {}", d.name))
                        .unwrap_or_default();
                    if c.depending_on.is_some() {
                        format!("OCCURS {} TO {}{dep}", c.min, c.max)
                    } else {
                        format!("OCCURS {}", c.max)
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let occ_key = |m: &Model, i: &Item, ids: &dyn Fn(usize) -> String| {
            let id = |x: &Ident| m.id(x).map(ids).unwrap_or_else(|| x.name.clone());
            i.laid
                .occurs_clauses
                .iter()
                .map(|c| {
                    format!(
                        "{} {} {:?} {:?}",
                        c.min,
                        c.max,
                        c.depending_on.as_ref().map(id),
                        c.keys
                            .iter()
                            .map(|k| (k.0, k.1.iter().map(id).collect::<Vec<_>>()))
                            .collect::<Vec<_>>()
                    )
                })
                .collect::<Vec<_>>()
        };
        let ko = occ_key(old, a, &|i| format!("#{i}"));
        let kn = occ_key(new, b, &|j| {
            self.m.back[j].map(|i| format!("#{i}")).unwrap_or(format!("#new{j}"))
        });
        if ko != kn {
            let t = |s: String| if s.is_empty() { "not a table".to_string() } else { s };
            let (x, y) = (t(occ(a)), t(occ(b)));
            let msg = if x == y {
                format!("{name}'s table keys changed")
            } else {
                format!("{name} is {y}, was {x}")
            };
            self.push(hard, "table-size", subject.clone(), msg, vec![], Some(o), Some(n));
        }
        if value_key(a) != value_key(b) && b.section != Section::Linkage {
            let views = b.ast.redefines.is_some();
            let used = if filler {
                self.used(new, new.items[n].laid.record)
                    && (new.ancestors(n).iter().any(|g| new.refs.iter().any(|r| r.item == *g))
                        || new.has_views(b.laid.record))
            } else {
                used
            };
            let i = if used && !views { Impact::Behavior } else { Impact::Safe };
            let msg = format!("{name} starts as {}, was {}", value_text(b.ast), value_text(a.ast));
            self.push(i, "initial-value", subject.clone(), msg, vec![], Some(o), Some(n));
        }
        let target = |m: &Model, i: &Item, ids: &dyn Fn(usize) -> String| {
            i.ast.redefines.as_ref().map(|r| {
                m.items
                    .iter()
                    .position(|x| x.name() == r && x.laid.parent == i.laid.parent && x.section == i.section)
                    .map(ids)
                    .unwrap_or_else(|| r.clone())
            })
        };
        let (ro, rn) = (
            target(old, a, &|i| format!("#{i}")),
            target(new, b, &|j| {
                self.m.back[j].map(|i| format!("#{i}")).unwrap_or(format!("#new{j}"))
            }),
        );
        if ro != rn {
            let t = |i: &Item| {
                i.ast
                    .redefines
                    .as_ref()
                    .map(|r| format!("a view of {r}"))
                    .unwrap_or_else(|| "storage of its own".into())
            };
            self.push(
                hard,
                "redefines",
                subject.clone(),
                format!("{name} is {}, was {}", t(b), t(a)),
                vec![],
                Some(o),
                Some(n),
            );
        }
        for (what, x, y) in [
            ("JUSTIFIED RIGHT", a.ast.justified, b.ast.justified),
            ("BLANK WHEN ZERO", a.ast.blank_when_zero, b.ast.blank_when_zero),
            ("EXTERNAL", a.ast.external, b.ast.external),
            ("BASED", a.ast.based, b.ast.based),
            ("GLOBAL", a.ast.global, b.ast.global),
            ("SYNCHRONIZED", a.ast.synchronized, b.ast.synchronized),
        ] {
            if x != y {
                let i = match what {
                    "EXTERNAL" => Impact::Breaking,
                    "SYNCHRONIZED" => hard,
                    _ => soft,
                };
                let msg = if y {
                    format!("{name} is now {what}")
                } else {
                    format!("{name} is no longer {what}")
                };
                self.push(i, "clause", subject.clone(), msg, vec![], Some(o), Some(n));
            }
        }
        if a.ast.external_name != b.ast.external_name {
            self.push(
                Impact::Breaking,
                "clause",
                subject.clone(),
                format!("{name} has a different EXTERNAL name"),
                vec![],
                Some(o),
                Some(n),
            );
        }
        if a.ast.other != b.ast.other {
            self.push(
                soft,
                "clause",
                subject,
                format!("{name}: {} (was {})", b.ast.other.join(" "), a.ast.other.join(" ")),
                vec![],
                Some(o),
                Some(n),
            );
        }
    }

    /// MOVEs that were fine before a field changed size and cut something off now.
    fn truncation(&mut self) {
        let (old, new) = (self.old, self.new);
        let mut seen = HashSet::new();
        for st in new.program.statements() {
            let Stmt::Move {
                corresponding: false,
                from: Operand::Ident { ident: f },
                to,
            } = &st.stmt
            else {
                continue;
            };
            if f.refmod.is_some() {
                continue;
            }
            let Some(x) = new.id(f) else { continue };
            for t in to {
                let Some(y) = new.id(t).filter(|_| t.refmod.is_none()) else {
                    continue;
                };
                let (Some(ox), Some(oy)) = (self.m.back[x], self.m.back[y]) else {
                    continue;
                };
                let (now, was) = (loss(&new.items[x], &new.items[y]), loss(&old.items[ox], &old.items[oy]));
                if now.0 <= was.0 && now.1 <= was.1 || !seen.insert((x, y, st.pos)) {
                    continue;
                }
                let numeric = digits(&new.items[x]).is_some() && digits(&new.items[y]).is_some();
                let mut lost = vec![];
                if now.0 > was.0 {
                    lost.push(match (numeric, now.0) {
                        (true, 1) => "the leading digit".into(),
                        (true, k) => format!("{k} leading digits"),
                        (false, 1) => "the last character".into(),
                        (false, k) => format!("the last {k} characters"),
                    });
                }
                if now.1 > was.1 {
                    lost.push(if now.1 == 1 {
                        "the last decimal".into()
                    } else {
                        format!("{} decimals", now.1)
                    });
                }
                let c = Change {
                    impact: Impact::Behavior,
                    kind: "truncation",
                    program: new.program.name.clone(),
                    subject: "values cut short".into(),
                    message: format!("MOVE {} TO {} now loses {}", f.name, t.name, lost.join(" and ")),
                    details: vec![],
                    old: None,
                    new: Some(self.ln.place(st.pos)),
                };
                self.changes.push(c);
            }
        }
    }
}

fn strip(v: &Value) -> String {
    match v {
        Value::Literal { lit } => Canon::literal(lit, true),
        Value::Figurative { fig, .. } => format!("{fig:?}"),
        Value::AllLiteral { lit } => format!("ALL {}", Canon::literal(lit, false)),
    }
}

fn cond_text(d: &DataItem) -> String {
    let one = |v: &Value| match v {
        Value::Literal { lit } => lit.text.clone(),
        Value::Figurative { fig, .. } => format!("{fig:?}").to_uppercase(),
        Value::AllLiteral { lit } => format!("ALL {}", lit.text),
    };
    if d.condition_any {
        return "anything".into();
    }
    d.condition_values
        .iter()
        .map(|c| {
            format!(
                "{}{}",
                one(&c.from),
                c.thru.as_ref().map(|t| format!(" THRU {}", one(t))).unwrap_or_default()
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// "a", "a and b", "a, b and c".
pub fn list(v: &[String]) -> String {
    match v {
        [] => String::new(),
        [a] => a.clone(),
        [a @ .., b] => format!("{} and {b}", a.join(", ")),
    }
}

/// What the sizes leave out, said once per report.
pub fn caveats(m: &Model) -> Vec<String> {
    let mut v = vec![];
    for it in &m.items {
        if it.ast.synchronized {
            v.push(format!(
                "{} is SYNCHRONIZED: alignment bytes are not counted, so offsets after it can be off",
                it.name()
            ));
        }
        if it.laid.unknown && it.is_storage() && !it.is_group() && it.section != Section::Screen {
            v.push(format!("{}: size unknown ({})", it.name(), it.laid.notes.join("; ")));
        }
        if float_edited(it.laid.picture.as_ref()) {
            v.push(format!(
                "{}: compilers disagree on the size of a floating-point edited item",
                it.name()
            ));
        }
    }
    v
}

/// One elementary item on a record map.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Slot {
    pub name: String,
    pub what: String,
    pub offset: u32,
    pub size: u32,
    /// Shared by an old field and what it became.
    pub id: String,
}

/// A record before and after, for drawing.
#[derive(Debug, Clone, serde::Serialize)]
pub struct RecordMap {
    pub name: String,
    pub old_size: u32,
    pub new_size: u32,
    pub old: Vec<Slot>,
    pub new: Vec<Slot>,
}

/// Records with more than one field that are laid out differently now.
/// Other views of the same bytes (REDEFINES) are left out.
pub fn record_maps(old: &Model, new: &Model) -> Vec<RecordMap> {
    let m = match_items(old, new);
    let (ido, idn) = m.ids();
    let slots = |md: &Model, r: usize, ids: &[String]| -> Vec<Slot> {
        std::iter::once(r)
            .chain(md.descendants(r))
            .filter(|&i| {
                let it = &md.items[i];
                it.is_storage()
                    && !it.is_group()
                    && !std::iter::once(i)
                        .chain(md.ancestors(i))
                        .any(|a| a != r && md.items[a].ast.redefines.is_some())
            })
            .map(|i| {
                let l = &md.items[i].laid;
                Slot {
                    name: md.items[i].name().into(),
                    what: describe(&md.items[i]),
                    offset: l.offset,
                    size: l.total(),
                    id: ids[i].clone(),
                }
            })
            .collect()
    };
    let mut out = vec![];
    for n in 0..new.items.len() {
        let Some(o) = m.back[n] else { continue };
        if new.items[n].laid.parent.is_some() || old.items[o].laid.parent.is_some() || !new.items[n].is_storage() {
            continue;
        }
        let (a, b) = (slots(old, o, &ido), slots(new, n, &idn));
        let key = |v: &[Slot]| v.iter().map(|s| (s.id.clone(), s.offset, s.size)).collect::<Vec<_>>();
        if (a.len() > 1 || b.len() > 1) && key(&a) != key(&b) {
            out.push(RecordMap {
                name: new.items[n].name().into(),
                old_size: old.items[o].laid.total(),
                new_size: new.items[n].laid.total(),
                old: a,
                new: b,
            });
        }
    }
    out
}
