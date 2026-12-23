// SPDX-License-Identifier: MIT
//! One program as cobsem sees it: every data item laid out and named by its
//! path, and every name resolved to the item it means.

use std::collections::HashMap;

use cobfront::ast::*;
use cobfront::Pos;

use crate::layout::{lay_out, BinarySize, Kind, Laid};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Section {
    File(String),
    Working,
    Local,
    Linkage,
    Screen,
}

impl Section {
    pub fn describe(&self) -> String {
        match self {
            Section::File(f) => format!("file {f}"),
            Section::Working => "WORKING-STORAGE".into(),
            Section::Local => "LOCAL-STORAGE".into(),
            Section::Linkage => "LINKAGE".into(),
            Section::Screen => "SCREEN".into(),
        }
    }
}

pub struct Item<'a> {
    pub laid: Laid,
    pub ast: &'a DataItem,
    pub section: Section,
    pub children: Vec<usize>,
}

impl Item<'_> {
    pub fn name(&self) -> &str {
        self.ast.name.as_deref().unwrap_or("FILLER")
    }
    pub fn is_filler(&self) -> bool {
        self.ast.name.as_deref().is_none_or(|n| n == "FILLER")
    }
    /// Has bytes of its own (not an 88, 66 or 78).
    pub fn is_storage(&self) -> bool {
        matches!(self.laid.kind, Kind::Group | Kind::Elementary)
    }
    pub fn is_group(&self) -> bool {
        self.laid.kind == Kind::Group
    }
    pub fn numeric(&self) -> bool {
        self.laid.kind == Kind::Elementary
            && match &self.laid.picture {
                Some(p) => p.category == PicCategory::Numeric,
                None => matches!(
                    self.laid.usage,
                    Some(Usage::Float { .. } | Usage::FixedBinary { .. } | Usage::Index)
                ),
            }
    }
}

/// How a statement touches an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Touch {
    /// By value or by bytes: the layout matters to a group.
    Whole,
    /// INITIALIZE, MOVE SPACES: the same whatever the layout.
    Fill,
    /// Leaves the program: CALL USING, WRITE FROM, EXEC SQL.
    Escapes,
}

#[derive(Debug, Clone)]
pub struct Ref {
    pub item: usize,
    pub pos: Pos,
    pub touch: Touch,
    pub verb: &'static str,
}

pub struct Model<'a> {
    pub program: &'a Program,
    pub items: Vec<Item<'a>>,
    by_name: HashMap<String, Vec<usize>>,
    /// Index names: name -> the table item.
    pub indexes: HashMap<String, usize>,
    pub refs: Vec<Ref>,
    /// Names from the program this one is contained in.
    outer: Option<&'a Model<'a>>,
}

impl<'a> Model<'a> {
    pub fn new(program: &'a Program, bin: BinarySize, outer: Option<&'a Model<'a>>) -> Model<'a> {
        let mut m = Model {
            program,
            items: vec![],
            by_name: HashMap::new(),
            indexes: HashMap::new(),
            refs: vec![],
            outer,
        };
        for f in &program.data.files {
            m.add(&f.records, Section::File(f.name.clone()), bin);
        }
        let d = &program.data;
        m.add(&d.working_storage, Section::Working, bin);
        m.add(&d.local_storage, Section::Local, bin);
        m.add(&d.linkage, Section::Linkage, bin);
        m.add(&d.screen, Section::Screen, bin);
        for (i, it) in m.items.iter().enumerate() {
            if let Some(n) = &it.ast.name {
                m.by_name.entry(n.clone()).or_default().push(i);
            }
            for ix in &it.laid.index_names {
                m.indexes.insert(ix.clone(), i);
            }
        }
        m.collect_refs();
        m
    }

    fn add(&mut self, items: &'a [DataItem], section: Section, bin: BinarySize) {
        let base = self.items.len();
        let mut flat: Vec<&'a DataItem> = vec![];
        for it in items {
            it.walk(&mut |x| flat.push(x));
        }
        let laid = lay_out(items, bin);
        debug_assert_eq!(laid.len(), flat.len());
        for (mut l, ast) in laid.into_iter().zip(flat) {
            l.parent = l.parent.map(|p| p + base);
            l.record += base;
            self.items.push(Item {
                laid: l,
                ast,
                section: section.clone(),
                children: vec![],
            });
        }
        for i in base..self.items.len() {
            if let Some(p) = self.items[i].laid.parent {
                self.items[p].children.push(i);
            }
        }
    }

    pub fn ancestors(&self, i: usize) -> Vec<usize> {
        let mut v = vec![];
        let mut at = self.items[i].laid.parent;
        while let Some(p) = at {
            v.push(p);
            at = self.items[p].laid.parent;
        }
        v
    }

    pub fn within(&self, i: usize, top: usize) -> bool {
        i == top || self.ancestors(i).contains(&top)
    }

    pub fn descendants(&self, i: usize) -> Vec<usize> {
        let mut v = vec![];
        for &c in &self.items[i].children {
            v.push(c);
            v.extend(self.descendants(c));
        }
        v
    }

    /// The item a reference means; None when undeclared or ambiguous.
    pub fn resolve(&self, name: &str, qualifiers: &[String]) -> Option<usize> {
        let hits: Vec<usize> = self
            .by_name
            .get(name)?
            .iter()
            .copied()
            .filter(|&i| {
                let mut chain: Vec<&str> = self.ancestors(i).iter().map(|&a| self.items[a].name()).collect();
                if let Section::File(f) = &self.items[i].section {
                    chain.push(f);
                }
                let mut at = 0;
                qualifiers
                    .iter()
                    .all(|q| match chain[at..].iter().position(|c| c == q) {
                        Some(k) => {
                            at += k + 1;
                            true
                        }
                        None => false,
                    })
            })
            .collect();
        match hits.as_slice() {
            [one] => Some(*one),
            // screen fields named like the data they show: the data wins
            many => {
                let data: Vec<usize> = many
                    .iter()
                    .copied()
                    .filter(|&i| self.items[i].section != Section::Screen)
                    .collect();
                if data.len() == 1 {
                    Some(data[0])
                } else {
                    None
                }
            }
        }
    }

    pub fn id(&self, id: &Ident) -> Option<usize> {
        self.resolve(&id.name, &id.qualifiers)
    }

    pub fn outer(&self) -> Option<&'a Model<'a>> {
        self.outer
    }

    /// `A OF B` pairs of `MOVE CORRESPONDING` between two groups.
    pub fn corresponding(&self, a: usize, b: usize) -> Vec<(usize, usize)> {
        let mut out = vec![];
        for &x in &self.items[a].children {
            let ix = &self.items[x];
            if ix.is_filler() || !ix.is_storage() || ix.ast.redefines.is_some() || ix.ast.occurs.is_some() {
                continue;
            }
            for &y in &self.items[b].children {
                let iy = &self.items[y];
                if iy.name() != ix.name() || !iy.is_storage() || iy.ast.redefines.is_some() || iy.ast.occurs.is_some() {
                    continue;
                }
                if ix.is_group() && iy.is_group() {
                    out.extend(self.corresponding(x, y));
                } else {
                    out.push((x, y));
                }
            }
        }
        out
    }

    /// Every way the program touches its data: references in statements, and the
    /// names other clauses use.
    fn collect_refs(&mut self) {
        let mut refs = vec![];
        struct Names(Vec<(Ident, Pos)>);
        impl cobfront::visit::Visitor for Names {
            fn ident(&mut self, id: &Ident) {
                self.0.push((id.clone(), id.pos));
            }
        }
        // everything, nested or not, as Whole; statements then refine it
        let mut all = Names(vec![]);
        cobfront::visit::walk_program(self.program, &mut all);
        fn nested(p: &Program, v: &mut Names) {
            for n in &p.nested {
                cobfront::visit::walk_program(n, v);
                nested(n, v);
            }
        }
        nested(self.program, &mut all);
        let mut special: HashMap<Pos, (Touch, &'static str)> = HashMap::new();
        let mut exec: Vec<(String, Pos)> = vec![];
        for st in self.program.statements() {
            fn mark(o: &Operand, t: Touch, verb: &'static str, special: &mut HashMap<Pos, (Touch, &'static str)>) {
                if let Operand::Ident { ident } | Operand::AddressOf { ident } = o {
                    special.insert(ident.pos, (t, verb));
                }
            }
            match &st.stmt {
                Stmt::Move { from, to, .. } => {
                    let fill = matches!(from, Operand::Figurative { .. } | Operand::AllLiteral { .. });
                    for t in to {
                        special.insert(t.pos, (if fill { Touch::Fill } else { Touch::Whole }, "MOVE"));
                    }
                    mark(from, Touch::Whole, "MOVE", &mut special);
                }
                Stmt::Initialize { targets, .. } => {
                    for t in targets {
                        special.insert(t.pos, (Touch::Fill, "INITIALIZE"));
                    }
                }
                Stmt::Call { using, returning, .. } => {
                    for a in using {
                        if let Some(v) = &a.value {
                            mark(v, Touch::Escapes, "CALL", &mut special);
                        }
                    }
                    if let Some(r) = returning {
                        special.insert(r.pos, (Touch::Escapes, "CALL"));
                    }
                }
                Stmt::Write { from: Some(f), .. }
                | Stmt::Rewrite { from: Some(f), .. }
                | Stmt::Release { from: Some(f), .. } => mark(f, Touch::Escapes, "WRITE FROM", &mut special),
                Stmt::Read { into: Some(i), .. } | Stmt::Return { into: Some(i), .. } => {
                    special.insert(i.pos, (Touch::Escapes, "READ INTO"));
                }
                Stmt::Display { items, .. } => {
                    for i in items {
                        mark(i, Touch::Whole, "DISPLAY", &mut special);
                    }
                }
                Stmt::Exec { body, .. } => {
                    let b: Vec<char> = body.chars().collect();
                    let mut i = 0;
                    while i < b.len() {
                        if b[i] == ':' {
                            let mut j = i + 1;
                            while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == '-' || b[j] == '_') {
                                j += 1;
                            }
                            exec.push((b[i + 1..j].iter().collect::<String>().to_ascii_uppercase(), st.pos));
                            i = j;
                        } else {
                            i += 1;
                        }
                    }
                }
                _ => {}
            }
        }
        for (id, pos) in &all.0 {
            if let Some(item) = self.id(id) {
                let (touch, verb) = special.get(pos).copied().unwrap_or((Touch::Whole, ""));
                refs.push(Ref {
                    item,
                    pos: *pos,
                    touch,
                    verb,
                });
            } else if let Some(&t) = self.indexes.get(&id.name) {
                refs.push(Ref {
                    item: t,
                    pos: *pos,
                    touch: Touch::Fill,
                    verb: "index",
                });
            }
        }
        for (n, pos) in exec {
            if let Some(item) = self.resolve(&n, &[]) {
                refs.push(Ref {
                    item,
                    pos,
                    touch: Touch::Escapes,
                    verb: "EXEC",
                });
            }
        }
        self.refs = refs;
    }

    /// Whether anything reads or writes these bytes: the item, something it is
    /// in or that is in it, or another view of the same record area.
    pub fn used(&self, i: usize) -> bool {
        let views = self.has_views(self.items[i].laid.record);
        self.refs
            .iter()
            .any(|r| self.within(r.item, i) || self.within(i, r.item) || (views && self.same_area(r.item, i)))
    }

    /// Does the record have a REDEFINES or RENAMES in it, or does another record redefine it?
    pub fn has_views(&self, record: usize) -> bool {
        let r = &self.items[record];
        r.ast.redefines.is_some()
            || matches!(r.section, Section::File(_))
            || self
                .descendants(record)
                .iter()
                .any(|&d| self.items[d].ast.redefines.is_some() || self.items[d].laid.kind == Kind::Renames)
            || self.items.iter().any(|x| {
                x.laid.parent.is_none() && x.section == r.section && x.ast.redefines.as_deref() == Some(r.name())
            })
    }

    /// Do two items live in the same storage (one record, or records that share an area)?
    pub fn same_area(&self, a: usize, b: usize) -> bool {
        self.area(a) == self.area(b)
    }

    fn area(&self, i: usize) -> (Section, usize) {
        let mut r = self.items[i].laid.record;
        let sec = self.items[r].section.clone();
        if let Section::File(_) = sec {
            return (sec, 0);
        }
        for _ in 0..64 {
            let Some(n) = &self.items[r].ast.redefines else { break };
            match self
                .items
                .iter()
                .position(|x| x.laid.parent.is_none() && x.section == sec && x.name() == n)
            {
                Some(p) if p != r => r = p,
                _ => break,
            }
        }
        (sec, r)
    }
}
