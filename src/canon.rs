// SPDX-License-Identifier: MIT
//! Statements with everything that doesn't change their meaning taken out:
//! formatting, qualification, renamed data and paragraphs, `IF NOT A = B`
//! against `IF A <> B`, `EVALUATE` against nested `IF`s, a level-88 name
//! against the comparison it stands for.
//!
//! Every rule here must hold for *every* program, because a rule that doesn't
//! makes cobsem say "same meaning" about a change. tests/equivalent has a pair
//! for each rule, and CI runs both sides with GnuCOBOL.

use std::collections::HashMap;

use cobfront::ast::*;
use cobfront::Pos;
use serde_json::Value as Json;

use crate::load::Loaded;
use crate::model::Model;

/// A condition three ways: as named, with 88-levels spelled out, and both negated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CondKey {
    pub raw: String,
    pub full: String,
    pub not_raw: String,
    pub not_full: String,
}

impl CondKey {
    pub fn same(&self, o: &CondKey) -> bool {
        self.raw == o.raw || self.full == o.full
    }
    pub fn opposite(&self, o: &CondKey) -> bool {
        self.raw == o.not_raw || self.full == o.not_full
    }
}

#[derive(Debug, Clone)]
pub struct Arm {
    pub cond: CondKey,
    /// As the source has it.
    pub text: String,
    pub pos: Pos,
    pub body: Vec<Node>,
}

#[derive(Debug, Clone)]
pub enum Body {
    /// A statement and the statements inside it (`AT END`, an inline PERFORM...).
    Plain {
        key: String,
        full: String,
        parts: Vec<(String, Vec<Node>)>,
    },
    /// IF / ELSE IF / EVALUATE: the first arm that holds, else `other`.
    Choice { arms: Vec<Arm>, other: Vec<Node> },
}

#[derive(Debug, Clone)]
pub struct Node {
    pub pos: Pos,
    pub verb: String,
    pub text: String,
    pub body: Body,
}

impl Node {
    pub fn same(&self, o: &Node) -> bool {
        match (&self.body, &o.body) {
            (
                Body::Plain {
                    key: a,
                    full: af,
                    parts: ap,
                },
                Body::Plain {
                    key: b,
                    full: bf,
                    parts: bp,
                },
            ) => {
                (a == b || af == bf)
                    && ap.len() == bp.len()
                    && ap.iter().zip(bp).all(|(x, y)| x.0 == y.0 && same_all(&x.1, &y.1))
            }
            (Body::Choice { arms: a, other: ao }, Body::Choice { arms: b, other: bo }) => {
                if a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|(x, y)| x.cond.same(&y.cond) && same_all(&x.body, &y.body))
                    && same_all(ao, bo)
                {
                    return true;
                }
                // IF A x ELSE y  is  IF NOT A y ELSE x
                a.len() == 1
                    && b.len() == 1
                    && a[0].cond.opposite(&b[0].cond)
                    && same_all(&a[0].body, bo)
                    && same_all(ao, &b[0].body)
            }
            _ => false,
        }
    }
}

pub fn same_all(a: &[Node], b: &[Node]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.same(y))
}

/// What names mean, for one side of the diff.
pub struct Canon<'a> {
    pub model: &'a Model<'a>,
    pub loaded: &'a Loaded,
    /// Item -> identity shared by both sides.
    pub ids: &'a [String],
    /// Paragraph or section, as `SECTION/PARAGRAPH` -> shared identity.
    pub procs: HashMap<String, String>,
    /// The section of the paragraph being read.
    pub section: String,
    /// Identities for the containing program's items, if any.
    pub outer: Option<&'a [String]>,
}

const COND_TAGS: [&str; 8] = ["Relation", "Class", "Sign", "Name", "Omitted", "Not", "And", "Or"];

impl Canon<'_> {
    fn item(&self, id: &Ident) -> Option<usize> {
        self.model.id(id)
    }

    /// The identity of what a name means.
    fn name(&self, id: &Ident) -> String {
        if let Some(i) = self.item(id) {
            return self.ids[i].clone();
        }
        if let Some(&t) = self.model.indexes.get(&id.name) {
            let n = self.model.items[t]
                .laid
                .index_names
                .iter()
                .position(|x| *x == id.name)
                .unwrap_or(0);
            return format!("index{n}({})", self.ids[t]);
        }
        if let (Some(m), Some(ids)) = (self.model.outer(), self.outer) {
            if let Some(i) = m.id(id) {
                return format!("outer{}", ids[i]);
            }
        }
        let mut s = id.name.clone();
        for q in &id.qualifiers {
            s += " OF ";
            s += q;
        }
        s
    }

    fn tail(&self, id: &Ident) -> String {
        let mut s = String::new();
        if !id.subscripts.is_empty() {
            let v: Vec<String> = id
                .subscripts
                .iter()
                .map(|x| match x {
                    Subscript::All => "ALL".into(),
                    Subscript::Expr { expr } => self.expr(expr, true),
                })
                .collect();
            s += &format!("({})", v.join(","));
        }
        if let Some(r) = &id.refmod {
            s += &self.refmod(r);
        }
        s
    }

    fn refmod(&self, r: &RefMod) -> String {
        format!(
            "({}:{})",
            self.expr(&r.start, true),
            r.length.as_ref().map(|l| self.expr(l, true)).unwrap_or_default()
        )
    }

    pub fn ident(&self, id: &Ident) -> String {
        format!("{}{}", self.name(id), self.tail(id))
    }

    /// `numeric`: used for its value alone, so 7, 07 and 7.0 are the same.
    pub fn literal(l: &Literal, numeric: bool) -> String {
        match l.kind {
            LitKind::Numeric if numeric => format!("n{}", number(&l.value)),
            LitKind::Numeric => format!("n{}", l.value),
            LitKind::Alphanumeric => format!("{:?}", l.value),
            k => format!("{k:?}{:?}", l.value),
        }
    }

    pub fn operand(&self, o: &Operand, numeric: bool) -> String {
        match o {
            Operand::Ident { ident } => {
                // a level 78 or CONSTANT stands for its value
                if let Some(e) = self.item(ident).and_then(|i| self.model.items[i].ast.constant.as_ref()) {
                    if ident.refmod.is_none()
                        && !matches!(e, Expr::Operand { operand: Operand::Ident { ident: i2 } } if i2.name == ident.name)
                    {
                        return self.expr(e, numeric);
                    }
                }
                self.ident(ident)
            }
            Operand::Literal { lit } => Self::literal(lit, numeric),
            Operand::Figurative { fig: Figurative::Zero } if numeric => "n0".into(),
            Operand::Figurative { fig } => format!("{fig:?}"),
            Operand::AllLiteral { lit } => format!("ALL {}", Self::literal(lit, false)),
            Operand::Function { call } => {
                let a: Vec<String> = call.args.iter().map(|a| self.expr(a, false)).collect();
                format!(
                    "FUNCTION {}({}{}){}",
                    call.name,
                    a.join(","),
                    call.modifier.as_deref().map(|m| format!(" {m}")).unwrap_or_default(),
                    call.refmod.as_ref().map(|r| self.refmod(r)).unwrap_or_default()
                )
            }
            Operand::LengthOf { ident } => format!("LENGTH OF {}", self.ident(ident)),
            Operand::AddressOf { ident } => format!("ADDRESS OF {}", self.ident(ident)),
        }
    }

    pub fn expr(&self, e: &Expr, numeric: bool) -> String {
        match e {
            Expr::Operand { operand } => self.operand(operand, numeric),
            // inside arithmetic 7.0 is not 7: the digits decide how precise the
            // intermediate results are
            Expr::Neg { expr } => format!("-({})", self.expr(expr, false)),
            Expr::Plus { expr } => self.expr(expr, false),
            Expr::Binary { op, left, right } => format!(
                "({} {} {})",
                self.expr(left, false),
                op.symbol(),
                self.expr(right, false)
            ),
        }
    }

    /// Is this compared as a number whatever is on the other side?
    fn is_number(&self, e: &Expr) -> bool {
        match e {
            Expr::Operand {
                operand: Operand::Ident { ident },
            } => ident.refmod.is_none() && self.item(ident).is_some_and(|i| self.model.items[i].numeric()),
            Expr::Operand { .. } => false,
            _ => true,
        }
    }

    fn relation(&self, l: &Expr, op: RelOp, r: &Expr) -> String {
        // `A = 07` is `A = 7` when A is a number; against text the digits are text
        let (ln, rn) = (self.is_number(l), self.is_number(r));
        let (a, b) = (self.expr(l, rn), self.expr(r, ln));
        // B > A is A < B; = and <> are sorted
        let (a, op, b) = match op {
            RelOp::Gt => (b, RelOp::Lt, a),
            RelOp::Ge => (b, RelOp::Le, a),
            RelOp::Eq | RelOp::Ne if b < a => (b, op, a),
            _ => (a, op, b),
        };
        format!("{a} {} {b}", op.symbol())
    }

    /// A condition as text; `not` negates it, `full` spells 88-levels out.
    fn cond(&self, c: &Cond, not: bool, full: bool) -> String {
        match c {
            Cond::Relation { left, op, right } => self.relation(left, if not { op.negate() } else { *op }, right),
            Cond::Class { operand, class, not: n } => format!(
                "{} {}{class:?}",
                self.expr(operand, false),
                if *n != not { "NOT " } else { "" }
            ),
            Cond::Sign { operand, sign, not: n } => format!(
                "{} {}{sign:?}",
                self.expr(operand, true),
                if *n != not { "NOT " } else { "" }
            ),
            Cond::Omitted { ident, not: n } => {
                format!("{} {}OMITTED", self.ident(ident), if *n != not { "NOT " } else { "" })
            }
            Cond::Not { cond } => self.cond(cond, !not, full),
            Cond::And { left, right } => self.join(left, right, if not { "OR" } else { "AND" }, not, full),
            Cond::Or { left, right } => self.join(left, right, if not { "AND" } else { "OR" }, not, full),
            Cond::Name { ident } => {
                if full {
                    if let Some(e) = self.spell_out(ident) {
                        return self.cond(&e, not, full);
                    }
                }
                format!("{}{}", if not { "NOT " } else { "" }, self.ident(ident))
            }
        }
    }

    /// AND and OR chains, flattened: grouping doesn't matter within one operator.
    /// The order is kept (a subscript check may guard the next test).
    fn join(&self, l: &Cond, r: &Cond, word: &str, not: bool, full: bool) -> String {
        let mut v = vec![];
        for c in [l, r] {
            let s = self.cond(c, not, full);
            // a side of the same operator was wrapped by us: splice it
            match s.strip_prefix(&format!("{word}[")) {
                Some(x) if x.ends_with(']') => v.push(x[..x.len() - 1].to_string()),
                _ => v.push(s),
            }
        }
        format!("{word}[{}]", v.join("; "))
    }

    /// The comparison a level-88 name stands for.
    fn spell_out(&self, id: &Ident) -> Option<Cond> {
        let i = self.item(id)?;
        let it = &self.model.items[i];
        if it.ast.level != 88 || it.ast.condition_any || it.ast.condition_values.is_empty() {
            return None;
        }
        let var = self.variable(id, i)?;
        let mut out: Option<Cond> = None;
        for v in &it.ast.condition_values {
            let rel = |op, x: &Value| {
                Some(Cond::Relation {
                    left: var.clone(),
                    op,
                    right: Expr::Operand {
                        operand: value_operand(x)?,
                    },
                })
            };
            let c = match &v.thru {
                None => rel(RelOp::Eq, &v.from)?,
                Some(t) => Cond::And {
                    left: Box::new(rel(RelOp::Ge, &v.from)?),
                    right: Box::new(rel(RelOp::Le, t)?),
                },
            };
            out = Some(match out {
                None => c,
                Some(p) => Cond::Or {
                    left: Box::new(p),
                    right: Box::new(c),
                },
            });
        }
        out
    }

    /// The item an 88 belongs to, as an expression with the same subscripts.
    fn variable(&self, id: &Ident, i: usize) -> Option<Expr> {
        let p = self.model.items[i].laid.parent?;
        let mut v = Ident::simple(self.model.items[p].name(), id.pos);
        if self.model.items[p].is_filler() {
            return None;
        }
        v.qualifiers = self
            .model
            .ancestors(p)
            .iter()
            .filter(|&&a| !self.model.items[a].is_filler())
            .map(|&a| self.model.items[a].name().to_string())
            .collect();
        if let crate::model::Section::File(f) = &self.model.items[p].section {
            v.qualifiers.push(f.clone());
        }
        if self.item(&v) != Some(p) {
            return None;
        }
        v.subscripts = id.subscripts.clone();
        Some(Expr::Operand {
            operand: Operand::Ident { ident: v },
        })
    }

    pub fn cond_key(&self, c: &Cond) -> CondKey {
        CondKey {
            raw: self.cond(c, false, false),
            full: self.cond(c, false, true),
            not_raw: self.cond(c, true, false),
            not_full: self.cond(c, true, true),
        }
    }

    /// A paragraph or section name in this section's scope.
    pub fn proc(&self, name: &str) -> String {
        let n = name.to_ascii_uppercase();
        let split = n.split_once(" OF ").or_else(|| n.split_once(" IN "));
        let key = match split {
            Some((p, s)) => format!("{}/{}", s.trim(), p.trim()),
            None => {
                let here = format!("{}/{}", self.section, n);
                let sec = format!("{n}/");
                if self.procs.contains_key(&here) {
                    here
                } else if self.procs.contains_key(&sec) {
                    sec
                } else {
                    let end = format!("/{n}");
                    let mut hits = self.procs.keys().filter(|k| k.ends_with(&end));
                    match (hits.next(), hits.next()) {
                        (Some(k), None) => k.clone(),
                        _ => here,
                    }
                }
            }
        };
        self.procs.get(&key).cloned().unwrap_or(key)
    }

    /// Any part of the tree as text, with names, literals and conditions made canonical.
    fn json(&self, v: &Json, full: bool) -> String {
        match v {
            Json::Object(m) => {
                if m.contains_key("qualifiers") && m.contains_key("subscripts") {
                    if let Ok(id) = serde_json::from_value::<Ident>(v.clone()) {
                        return self.ident(&id);
                    }
                }
                if let Some(t) = m.get("type").and_then(|t| t.as_str()) {
                    if COND_TAGS.contains(&t) {
                        if let Ok(c) = serde_json::from_value::<Cond>(v.clone()) {
                            return self.cond(&c, false, full);
                        }
                    }
                    if let Ok(o) = serde_json::from_value::<Operand>(v.clone()) {
                        return self.operand(&o, false);
                    }
                    if matches!(t, "Neg" | "Plus" | "Binary") {
                        if let Ok(e) = serde_json::from_value::<Expr>(v.clone()) {
                            return self.expr(&e, false);
                        }
                    }
                }
                if m.contains_key("text") && m.contains_key("kind") && m.contains_key("value") {
                    if let Ok(l) = serde_json::from_value::<Literal>(v.clone()) {
                        return Self::literal(&l, false);
                    }
                }
                let parts: Vec<String> = m
                    .iter()
                    .filter(|(k, _)| !matches!(k.as_str(), "pos" | "end"))
                    .map(|(k, x)| format!("{k}={}", self.json(x, full)))
                    .collect();
                format!("{{{}}}", parts.join(" "))
            }
            Json::Array(a) => format!(
                "[{}]",
                a.iter().map(|x| self.json(x, full)).collect::<Vec<_>>().join(",")
            ),
            Json::String(s) => s.clone(),
            other => other.to_string(),
        }
    }

    pub fn block(&self, sts: &[Statement]) -> Vec<Node> {
        let mut out = vec![];
        for s in sts {
            self.statement(s, &mut out);
        }
        out
    }

    fn head_text(&self, st: &Statement) -> String {
        // up to the end of the statement, or to the first statement inside it
        let inner = first_inner(&st.stmt);
        let mut done = false;
        let s = self.loaded.text_between(st.pos, |t, first| {
            if done || (Some(t.pos) == inner && !first) {
                return true;
            }
            done = t.pos == st.end;
            false
        });
        s.trim_end_matches('.').to_string()
    }

    fn arm_text(&self, c: &Cond) -> String {
        strip_parens(&cobfront::printer::cond(c))
    }

    fn statement(&self, st: &Statement, out: &mut Vec<Node>) {
        let pos = st.pos;
        match &st.stmt {
            Stmt::Continue | Stmt::Exit { kind: ExitKind::Plain } => {}
            Stmt::If {
                cond,
                then: Branch::Statements { body },
                otherwise,
            } if !matches!(otherwise, Some(Branch::NextSentence)) => {
                let arm = Arm {
                    cond: self.cond_key(cond),
                    text: self.arm_text(cond),
                    pos,
                    body: self.block(body),
                };
                let other = match otherwise {
                    Some(Branch::Statements { body }) => self.block(body),
                    _ => vec![],
                };
                out.push(self.choice(pos, "IF", vec![arm], other));
            }
            Stmt::Evaluate { subjects, whens, other } => {
                let mut arms = vec![];
                for w in whens {
                    match self.when(subjects, w) {
                        Some(c) => {
                            // the subject the way the source has it: WHEN 3
                            arms.push(Arm {
                                cond: self.cond_key(&c),
                                text: self.arm_text(&c),
                                pos: w.body.first().map(|s| s.pos).unwrap_or(pos),
                                body: self.block(&w.body),
                            });
                        }
                        None => return out.push(self.plain(st)),
                    }
                }
                let other = other.as_ref().map(|b| self.block(b)).unwrap_or_default();
                out.push(self.choice(pos, "EVALUATE", arms, other));
            }
            // a literal can't be changed by the first store: MOVE 0 TO A B is two MOVEs
            Stmt::Move {
                corresponding: false,
                from,
                to,
            } if to.len() > 1 && !matches!(from, Operand::Ident { .. } | Operand::Function { .. }) => {
                for t in to {
                    self.push_move(st, from, t, out);
                }
            }
            Stmt::Move {
                corresponding: false,
                from,
                to,
            } if to.len() == 1 => self.push_move(st, from, &to[0], out),
            Stmt::Move {
                corresponding: true,
                from: Operand::Ident { ident: a },
                to,
            } => {
                // means a MOVE per pair of names, so a rename can change it
                let mut key = format!("MOVE CORRESPONDING {} TO", self.ident(a));
                for b in to {
                    key += &format!(" {}", self.ident(b));
                    if let (Some(x), Some(y)) = (self.item(a), self.item(b)) {
                        for (p, q) in self.model.corresponding(x, y) {
                            key += &format!(" [{}>{}]", self.ids[p], self.ids[q]);
                        }
                    }
                }
                out.push(Node {
                    pos,
                    verb: "MOVE".into(),
                    text: self.head_text(st),
                    body: Body::Plain {
                        key: key.clone(),
                        full: key,
                        parts: vec![],
                    },
                });
            }
            Stmt::Set {
                targets,
                action: SetAction::ToTrue,
            } => {
                for t in targets {
                    let Operand::Ident { ident } = t else {
                        return out.push(self.plain(st));
                    };
                    let key = format!("SET {} TO TRUE", self.ident(ident));
                    let full = self
                        .item(ident)
                        .and_then(|i| {
                            let it = &self.model.items[i];
                            let v = value_operand(&it.ast.condition_values.first()?.from)?;
                            let Expr::Operand {
                                operand: Operand::Ident { ident: var },
                            } = self.variable(ident, i)?
                            else {
                                return None;
                            };
                            Some(self.move_key(&v, &var))
                        })
                        .unwrap_or_else(|| key.clone());
                    out.push(Node {
                        pos,
                        verb: "SET".into(),
                        text: self.head_text(st),
                        body: Body::Plain {
                            key,
                            full,
                            parts: vec![],
                        },
                    });
                }
            }
            _ => out.push(self.plain(st)),
        }
    }

    fn push_move(&self, st: &Statement, from: &Operand, to: &Ident, out: &mut Vec<Node>) {
        let key = self.move_key(from, to);
        out.push(Node {
            pos: st.pos,
            verb: "MOVE".into(),
            text: self.head_text(st),
            body: Body::Plain {
                key: key.clone(),
                full: key,
                parts: vec![],
            },
        });
    }

    fn move_key(&self, from: &Operand, to: &Ident) -> String {
        format!("MOVE {} TO {}", self.operand(from, false), self.ident(to))
    }

    /// `ELSE IF` becomes one more arm, and an empty first arm with an ELSE is a NOT.
    fn choice(&self, pos: Pos, verb: &str, mut arms: Vec<Arm>, mut other: Vec<Node>) -> Node {
        if arms.len() == 1 && arms[0].body.is_empty() && !other.is_empty() {
            let c = &arms[0].cond;
            arms[0].cond = CondKey {
                raw: c.not_raw.clone(),
                full: c.not_full.clone(),
                not_raw: c.raw.clone(),
                not_full: c.full.clone(),
            };
            arms[0].text = format!("NOT ({})", arms[0].text);
            arms[0].body = std::mem::take(&mut other);
        }
        if other.len() == 1 {
            if let Body::Choice { arms: a2, other: o2 } = &other[0].body {
                arms.extend(a2.clone());
                other = o2.clone();
            }
        }
        let text = format!("{verb} {}", arms.first().map(|a| a.text.as_str()).unwrap_or(""));
        Node {
            pos,
            verb: "IF".into(),
            text,
            body: Body::Choice { arms, other },
        }
    }

    /// The condition one WHEN tests; None when it isn't a plain comparison
    /// (a subject with a FUNCTION is evaluated once, so it can't be repeated).
    fn when(&self, subjects: &[EvalSubject], w: &WhenClause) -> Option<Cond> {
        let mut any: Option<Cond> = None;
        for line in &w.conditions {
            let mut all: Option<Cond> = None;
            for (s, o) in subjects.iter().zip(line) {
                let c = match (s, o) {
                    (_, EvalObject::Any) => continue,
                    (EvalSubject::True, EvalObject::Cond { cond }) => cond.clone(),
                    (EvalSubject::False, EvalObject::Cond { cond }) => Cond::Not {
                        cond: Box::new(cond.clone()),
                    },
                    (EvalSubject::Cond { cond }, EvalObject::True) => cond.clone(),
                    (EvalSubject::Cond { cond }, EvalObject::False) => Cond::Not {
                        cond: Box::new(cond.clone()),
                    },
                    (EvalSubject::Expr { expr }, EvalObject::Value { not, from, thru }) if !has_function(expr) => {
                        let rel = |op, r: &Expr| Cond::Relation {
                            left: expr.clone(),
                            op,
                            right: r.clone(),
                        };
                        let c = match thru {
                            None => rel(RelOp::Eq, from),
                            Some(t) => Cond::And {
                                left: Box::new(rel(RelOp::Ge, from)),
                                right: Box::new(rel(RelOp::Le, t)),
                            },
                        };
                        if *not {
                            Cond::Not { cond: Box::new(c) }
                        } else {
                            c
                        }
                    }
                    _ => return None,
                };
                all = Some(match all {
                    None => c,
                    Some(p) => Cond::And {
                        left: Box::new(p),
                        right: Box::new(c),
                    },
                });
            }
            let line = all?;
            any = Some(match any {
                None => line,
                Some(p) => Cond::Or {
                    left: Box::new(p),
                    right: Box::new(line),
                },
            });
        }
        any
    }

    fn plain(&self, st: &Statement) -> Node {
        let mut st2 = st.clone();
        let mut parts: Vec<(String, Vec<Node>)> = vec![];
        self.lift(&mut st2.stmt, &mut parts);
        let v = serde_json::to_value(&st2.stmt).unwrap_or(Json::Null);
        let verb = v
            .get("type")
            .and_then(|t| t.as_str())
            .unwrap_or("?")
            .to_ascii_uppercase();
        let (key, full) = match &st.stmt {
            // SQL and CICS: spacing and case don't matter outside literals
            Stmt::Exec { language, body } => {
                let k = format!("EXEC {language} {}", squash(body));
                (k.clone(), k)
            }
            _ => (self.json(&v, false), self.json(&v, true)),
        };
        Node {
            pos: st.pos,
            verb,
            text: self.head_text(st),
            body: Body::Plain { key, full, parts },
        }
    }

    /// Take nested statements out of a statement, and put shared names on the
    /// paragraphs it performs.
    fn lift(&self, s: &mut Stmt, parts: &mut Vec<(String, Vec<Node>)>) {
        let target = |t: &mut PerformTarget| {
            t.from = self.proc(&t.from);
            t.thru = t.thru.as_ref().map(|x| self.proc(x)).filter(|x| *x != t.from);
        };
        match s {
            Stmt::Perform { target: t, body, .. } => {
                if let Some(t) = t {
                    target(t);
                }
                if let Some(b) = body {
                    parts.push(("the loop".into(), self.block(b)));
                    b.clear();
                }
            }
            Stmt::GoTo { targets, .. } => targets.iter_mut().for_each(|t| *t = self.proc(t)),
            Stmt::Alter { pairs } => pairs.iter_mut().for_each(|(a, b)| {
                *a = self.proc(a);
                *b = self.proc(b);
            }),
            Stmt::Sort { input, output, .. } => {
                if let SortInput::Procedure { target: t } = input {
                    target(t);
                }
                if let SortOutput::Procedure { target: t } = output {
                    target(t);
                }
            }
            Stmt::Merge {
                output: SortOutput::Procedure { target: t },
                ..
            } => target(t),
            Stmt::If { then, otherwise, .. } => {
                for (n, b) in [("THEN", Some(then)), ("ELSE", otherwise.as_mut())] {
                    if let Some(Branch::Statements { body }) = b {
                        parts.push((n.into(), self.block(body)));
                        body.clear();
                    }
                }
            }
            Stmt::Evaluate { whens, other, .. } => {
                for (i, w) in whens.iter_mut().enumerate() {
                    parts.push((format!("WHEN {}", i + 1), self.block(&w.body)));
                    w.body.clear();
                }
                if let Some(o) = other {
                    parts.push(("WHEN OTHER".into(), self.block(o)));
                    o.clear();
                }
            }
            Stmt::Search { at_end, whens, .. } => {
                if let Some(a) = at_end {
                    parts.push(("AT END".into(), self.block(a)));
                    a.clear();
                }
                for (i, w) in whens.iter_mut().enumerate() {
                    if let Some(b) = &mut w.body {
                        parts.push((format!("WHEN {}", i + 1), self.block(b)));
                        b.clear();
                    }
                }
            }
            Stmt::Accept { handlers: h, .. }
            | Stmt::Display { handlers: h, .. }
            | Stmt::Add { handlers: h, .. }
            | Stmt::Subtract { handlers: h, .. }
            | Stmt::Multiply { handlers: h, .. }
            | Stmt::Divide { handlers: h, .. }
            | Stmt::Compute { handlers: h, .. }
            | Stmt::Call { handlers: h, .. }
            | Stmt::String { handlers: h, .. }
            | Stmt::Unstring { handlers: h, .. }
            | Stmt::Read { handlers: h, .. }
            | Stmt::Write { handlers: h, .. }
            | Stmt::Rewrite { handlers: h, .. }
            | Stmt::Delete { handlers: h, .. }
            | Stmt::Start { handlers: h, .. }
            | Stmt::Return { handlers: h, .. } => {
                h.sort_by_key(|x| (format!("{:?}", x.kind), x.not));
                for x in h.iter_mut() {
                    let name = match x.kind {
                        HandlerKind::SizeError => "ON SIZE ERROR",
                        HandlerKind::AtEnd => "AT END",
                        HandlerKind::InvalidKey => "INVALID KEY",
                        HandlerKind::Overflow => "ON OVERFLOW",
                        HandlerKind::Exception => "ON EXCEPTION",
                        HandlerKind::EndOfPage => "AT END-OF-PAGE",
                    };
                    parts.push((
                        format!("{}{name}", if x.not { "NOT " } else { "" }),
                        self.block(&x.body),
                    ));
                    x.body.clear();
                }
            }
            _ => {}
        }
    }
}

fn first_inner(s: &Stmt) -> Option<Pos> {
    let h = |h: &Vec<Handler>| {
        h.iter()
            .flat_map(|x| x.body.first())
            .map(|s| s.pos)
            .min_by_key(|p| (p.file, p.line, p.col))
    };
    match s {
        Stmt::Perform { body: Some(b), .. } => b.first().map(|s| s.pos),
        Stmt::If {
            then: Branch::Statements { body },
            ..
        } => body.first().map(|s| s.pos),
        Stmt::Evaluate { whens, other, .. } => whens
            .iter()
            .flat_map(|w| w.body.first())
            .chain(other.iter().flat_map(|o| o.first()))
            .map(|s| s.pos)
            .next(),
        Stmt::Search { at_end, whens, .. } => at_end
            .iter()
            .flat_map(|a| a.first())
            .chain(whens.iter().flat_map(|w| w.body.iter().flat_map(|b| b.first())))
            .map(|s| s.pos)
            .next(),
        Stmt::Accept { handlers, .. }
        | Stmt::Display { handlers, .. }
        | Stmt::Add { handlers, .. }
        | Stmt::Subtract { handlers, .. }
        | Stmt::Multiply { handlers, .. }
        | Stmt::Divide { handlers, .. }
        | Stmt::Compute { handlers, .. }
        | Stmt::Call { handlers, .. }
        | Stmt::String { handlers, .. }
        | Stmt::Unstring { handlers, .. }
        | Stmt::Read { handlers, .. }
        | Stmt::Write { handlers, .. }
        | Stmt::Rewrite { handlers, .. }
        | Stmt::Delete { handlers, .. }
        | Stmt::Start { handlers, .. }
        | Stmt::Return { handlers, .. } => h(handlers),
        _ => None,
    }
}

fn has_function(e: &Expr) -> bool {
    match e {
        Expr::Operand {
            operand: Operand::Function { .. },
        } => true,
        Expr::Operand { .. } => false,
        Expr::Neg { expr } | Expr::Plus { expr } => has_function(expr),
        Expr::Binary { left, right, .. } => has_function(left) || has_function(right),
    }
}

pub fn value_operand(v: &Value) -> Option<Operand> {
    Some(match v {
        Value::Literal { lit } => Operand::Literal { lit: lit.clone() },
        Value::Figurative { fig, all: _ } => Operand::Figurative { fig: *fig },
        Value::AllLiteral { lit } => Operand::AllLiteral { lit: lit.clone() },
    })
}

/// A number without its spelling: `+007.50` is `7.5`.
pub fn number(s: &str) -> String {
    let (neg, s) = match s.as_bytes().first() {
        Some(b'-') => (true, &s[1..]),
        Some(b'+') => (false, &s[1..]),
        _ => (false, s),
    };
    let (i, f) = s.split_once(['.', ',']).unwrap_or((s, ""));
    let i = i.trim_start_matches('0');
    let f = f.trim_end_matches('0');
    let body = format!(
        "{}{}{}",
        if i.is_empty() { "0" } else { i },
        if f.is_empty() { "" } else { "." },
        f
    );
    if neg && body != "0" {
        format!("-{body}")
    } else {
        body
    }
}

fn strip_parens(s: &str) -> String {
    let b = s.as_bytes();
    if b.first() != Some(&b'(') || b.last() != Some(&b')') {
        return s.into();
    }
    let (mut depth, mut quote) = (0, 0u8);
    for (i, &c) in b.iter().enumerate() {
        if quote != 0 {
            if c == quote {
                quote = 0;
            }
            continue;
        }
        match c {
            b'"' | b'\'' => quote = c,
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 && i + 1 < b.len() {
                    return s.into();
                }
            }
            _ => {}
        }
    }
    s[1..s.len() - 1].to_string()
}

/// Uppercase outside quotes, one space between words.
pub fn squash(s: &str) -> String {
    let mut out = String::new();
    let mut quote: Option<char> = None;
    for c in s.trim().chars() {
        match quote {
            Some(q) => {
                out.push(c);
                if c == q {
                    quote = None;
                }
            }
            None if c.is_whitespace() => {
                if !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            None => {
                if c == '"' || c == '\'' {
                    quote = Some(c);
                }
                out.push(c.to_ascii_uppercase());
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_lose_their_spelling() {
        for (a, b) in [
            ("+007.50", "7.5"),
            ("0", "0"),
            ("-0", "0"),
            ("-01", "-1"),
            (".5", "0.5"),
            ("10", "10"),
        ] {
            assert_eq!(number(a), b);
        }
    }

    #[test]
    fn squash_keeps_literals() {
        assert_eq!(
            squash("select  a\n from t where b = 'x  y'"),
            "SELECT A FROM T WHERE B = 'x  y'"
        );
    }

    #[test]
    fn outer_parentheses_only() {
        assert_eq!(strip_parens("(A = 1)"), "A = 1");
        assert_eq!(strip_parens("(A = 1) OR (B = 2)"), "(A = 1) OR (B = 2)");
        assert_eq!(strip_parens("(A = \")\")"), "A = \")\"");
    }
}
