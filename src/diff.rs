// SPDX-License-Identifier: MIT
//! Two programs in, one report out.

use cobfront::ast::*;
use serde_json::Value as Json;

use crate::canon::squash;
use crate::data::{self, match_items, DataDiff};
use crate::layout::BinarySize;
use crate::load::Loaded;
use crate::model::Model;
use crate::procedure::{self, Side};
use crate::report::{Change, Impact, Report};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub binary_size: BinarySize,
}

pub fn diff(old: &Loaded, new: &Loaded, opts: &Options) -> Report {
    let mut changes = vec![];
    let mut warnings = vec![];
    programs(
        old,
        new,
        &old.parsed.unit.programs,
        &new.parsed.unit.programs,
        None,
        opts,
        &mut changes,
        &mut warnings,
    );
    warnings.sort();
    warnings.dedup();
    let impact = changes.iter().map(|c: &Change| c.impact).max().unwrap_or(Impact::Safe);
    Report {
        old: old.name.clone(),
        new: new.name.clone(),
        impact,
        changes,
        warnings,
    }
}

struct Outer<'a> {
    old: &'a Model<'a>,
    new: &'a Model<'a>,
    ids: (Vec<String>, Vec<String>),
}

#[allow(clippy::too_many_arguments)]
fn programs(
    lo: &Loaded,
    ln: &Loaded,
    old: &[Program],
    new: &[Program],
    outer: Option<&Outer>,
    opts: &Options,
    changes: &mut Vec<Change>,
    warnings: &mut Vec<String>,
) {
    let mut pairs: Vec<(Option<&Program>, Option<&Program>)> = vec![];
    let mut used = vec![false; old.len()];
    for n in new {
        let hit = old.iter().enumerate().position(|(i, o)| !used[i] && o.name == n.name);
        pairs.push((hit.map(|i| &old[i]), Some(n)));
        if let Some(i) = hit {
            used[i] = true;
        }
    }
    // one program renamed
    let left: Vec<usize> = (0..old.len()).filter(|&i| !used[i]).collect();
    if left.len() == 1 && pairs.iter().filter(|p| p.0.is_none()).count() == 1 {
        let p = pairs.iter_mut().find(|p| p.0.is_none()).unwrap();
        p.0 = Some(&old[left[0]]);
        used[left[0]] = true;
    }
    for (i, o) in old.iter().enumerate() {
        if !used[i] {
            pairs.push((Some(o), None));
        }
    }
    let nested = outer.is_some();
    for (o, n) in pairs {
        match (o, n) {
            (Some(o), Some(n)) => program(lo, ln, o, n, outer, opts, changes, warnings),
            (None, Some(n)) => changes.push(change(
                Impact::Safe,
                "program-added",
                n,
                "program",
                format!("new program {}", n.name),
                None,
                Some(ln.place(n.pos)),
            )),
            (Some(o), None) => changes.push(change(
                if nested { Impact::Behavior } else { Impact::Breaking },
                "program-removed",
                o,
                "program",
                format!("program {} is gone", o.name),
                Some(lo.place(o.pos)),
                None,
            )),
            (None, None) => {}
        }
    }
}

fn change(
    impact: Impact,
    kind: &'static str,
    p: &Program,
    subject: &str,
    message: String,
    old: Option<crate::report::Place>,
    new: Option<crate::report::Place>,
) -> Change {
    Change {
        impact,
        kind,
        program: p.name.clone(),
        subject: subject.into(),
        message,
        details: vec![],
        old,
        new,
    }
}

/// A clause as text, without positions.
fn plain<T: serde::Serialize>(x: &T) -> String {
    fn strip(v: &mut Json) {
        match v {
            Json::Object(m) => {
                m.remove("pos");
                m.remove("end");
                m.values_mut().for_each(strip);
            }
            Json::Array(a) => a.iter_mut().for_each(strip),
            _ => {}
        }
    }
    let mut v = serde_json::to_value(x).unwrap_or(Json::Null);
    strip(&mut v);
    v.to_string()
}

#[allow(clippy::too_many_arguments)]
fn program(
    lo: &Loaded,
    ln: &Loaded,
    o: &Program,
    n: &Program,
    outer: Option<&Outer>,
    opts: &Options,
    changes: &mut Vec<Change>,
    warnings: &mut Vec<String>,
) {
    let mo = Model::new(o, opts.binary_size, outer.map(|x| x.old));
    let mn = Model::new(n, opts.binary_size, outer.map(|x| x.new));
    warnings.extend(data::caveats(&mn));
    warnings.extend(data::caveats(&mo));
    let m = match_items(&mo, &mn);
    let (ido, idn) = m.ids();
    let at = (Some(lo.place(o.pos)), Some(ln.place(n.pos)));

    // the program as its callers see it
    if o.name != n.name || o.external_name != n.external_name {
        let full = |p: &Program| p.external_name.clone().unwrap_or_else(|| p.name.clone());
        changes.push(change(
            Impact::Breaking,
            "program-renamed",
            n,
            "program",
            format!("the program is called {}, was {}", full(n), full(o)),
            at.0.clone(),
            at.1.clone(),
        ));
    }
    // GnuCOBOL finds a called program by its name's exact spelling
    let spelled = |l: &Loaded, p: &Program| -> Option<String> {
        let t = &l.parsed.pre.tokens;
        let i = t.iter().position(|x| x.pos == p.pos)?;
        t[i..].iter().take(8).find(|x| x.up == p.name).map(|x| x.text.clone())
    };
    if let (Some(a), Some(b)) = (spelled(lo, o), spelled(ln, n)) {
        if o.name == n.name && a != b && o.external_name == n.external_name {
            changes.push(change(
                Impact::Breaking,
                "program-renamed",
                n,
                "program",
                format!("PROGRAM-ID is spelled {b}, was {a}: GnuCOBOL's CALL tells them apart"),
                at.0.clone(),
                at.1.clone(),
            ));
        }
    }
    if o.is_function != n.is_function {
        changes.push(change(
            Impact::Breaking,
            "program-kind",
            n,
            "program",
            "a program became a function, or the other way round".into(),
            at.0.clone(),
            at.1.clone(),
        ));
    }
    if o.attributes != n.attributes {
        let t = |v: &Vec<String>| if v.is_empty() { "none".to_string() } else { v.join(" ") };
        changes.push(change(
            Impact::Behavior,
            "program-attributes",
            n,
            "program",
            format!("program attributes: {}, was {}", t(&n.attributes), t(&o.attributes)),
            at.0.clone(),
            at.1.clone(),
        ));
    }
    interface(lo, ln, &mo, &mn, &ido, &idn, changes);
    environment(lo, ln, &mo, &mn, &ido, &idn, changes);

    let mut dd = DataDiff {
        old: &mo,
        new: &mn,
        lo,
        ln,
        m: &m,
        changes: vec![],
    };
    dd.run();
    changes.extend(dd.changes);
    if o.data.other_sections != n.data.other_sections {
        let key = |p: &Program| {
            p.data
                .other_sections
                .iter()
                .map(|(a, b)| (a.clone(), squash(b)))
                .collect::<Vec<_>>()
        };
        if key(o) != key(n) {
            changes.push(change(
                Impact::Behavior,
                "section-text",
                n,
                "REPORT and COMMUNICATION sections",
                "changed (compared as text)".into(),
                None,
                None,
            ));
        }
    }

    let side_o = Side {
        model: &mo,
        loaded: lo,
        ids: &ido,
        outer: outer.map(|x| x.ids.0.as_slice()),
    };
    let side_n = Side {
        model: &mn,
        loaded: ln,
        ids: &idn,
        outer: outer.map(|x| x.ids.1.as_slice()),
    };
    changes.extend(procedure::compare(&side_o, &side_n, ln.copybook));
    let use_text = |p: &Program| {
        p.procedure
            .iter()
            .flat_map(|d| &d.declaratives)
            .map(|s| (s.name.clone(), s.use_statement.as_deref().map(squash)))
            .collect::<Vec<_>>()
    };
    if use_text(o) != use_text(n) {
        changes.push(change(
            Impact::Behavior,
            "declaratives",
            n,
            "DECLARATIVES",
            "a USE statement changed".into(),
            None,
            None,
        ));
    }

    let here = Outer {
        old: &mo,
        new: &mn,
        ids: (ido.clone(), idn.clone()),
    };
    if !o.nested.is_empty() || !n.nested.is_empty() {
        programs(lo, ln, &o.nested, &n.nested, Some(&here), opts, changes, warnings);
    }
}

fn interface(
    lo: &Loaded,
    ln: &Loaded,
    mo: &Model,
    mn: &Model,
    ido: &[String],
    idn: &[String],
    changes: &mut Vec<Change>,
) {
    let (Some(po), Some(pn)) = (&mo.program.procedure, &mn.program.procedure) else {
        return;
    };
    let n = mn.program;
    let params = |m: &Model, ids: &[String], p: &ProcedureDivision| -> Vec<(String, String, String)> {
        p.using
            .iter()
            .map(|u| {
                (
                    m.id(&u.name)
                        .map(|i| ids[i].clone())
                        .unwrap_or_else(|| u.name.name.clone()),
                    format!("{:?}{}", u.mode, if u.optional { " optional" } else { "" }),
                    u.name.name.clone(),
                )
            })
            .collect()
    };
    let (a, b) = (params(mo, ido, po), params(mn, idn, pn));
    let at = (Some(lo.place(po.pos)), Some(ln.place(pn.pos)));
    if a.iter().map(|x| (&x.0, &x.1)).ne(b.iter().map(|x| (&x.0, &x.1))) {
        let names = |v: &[(String, String, String)]| {
            if v.is_empty() {
                "nothing".to_string()
            } else {
                v.iter().map(|x| x.2.clone()).collect::<Vec<_>>().join(", ")
            }
        };
        let msg = if names(&a) == names(&b) {
            format!("the program takes {} in a different way", names(&b))
        } else {
            format!("the program takes {}, was {}", names(&b), names(&a))
        };
        let mut c = change(
            Impact::Breaking,
            "parameters",
            n,
            "parameters",
            msg,
            at.0.clone(),
            at.1.clone(),
        );
        for (i, y) in b.iter().enumerate() {
            match a.get(i) {
                Some(x) if x.0 == y.0 && x.1 != y.1 => c.details.push(format!(
                    "parameter {}: {}, was {}",
                    i + 1,
                    y.1.to_lowercase(),
                    x.1.to_lowercase()
                )),
                _ => {}
            }
        }
        changes.push(c);
    }
    let ret = |m: &Model, ids: &[String], p: &ProcedureDivision| {
        p.returning
            .as_ref()
            .map(|r| m.id(r).map(|i| ids[i].clone()).unwrap_or_else(|| r.name.clone()))
    };
    if ret(mo, ido, po) != ret(mn, idn, pn) {
        let t = |p: &ProcedureDivision| {
            p.returning
                .as_ref()
                .map(|r| r.name.clone())
                .unwrap_or_else(|| "nothing".into())
        };
        changes.push(change(
            Impact::Breaking,
            "parameters",
            n,
            "parameters",
            format!("the program returns {}, was {}", t(pn), t(po)),
            at.0,
            at.1,
        ));
    }
}

fn environment(
    lo: &Loaded,
    ln: &Loaded,
    mo: &Model,
    mn: &Model,
    ido: &[String],
    idn: &[String],
    changes: &mut Vec<Change>,
) {
    let (o, n) = (mo.program, mn.program);
    let (eo, en) = (&o.environment, &n.environment);
    let id = |m: &Model, ids: &[String], x: &Option<Ident>| {
        x.as_ref()
            .map(|x| m.id(x).map(|i| ids[i].clone()).unwrap_or_else(|| x.name.clone()))
    };
    for s in &en.files {
        let place = Some(ln.place(s.pos));
        let subject = format!("file {}", s.name);
        let Some(t) = eo.files.iter().find(|t| t.name == s.name) else {
            changes.push(change(
                Impact::Behavior,
                "file-added",
                n,
                &subject,
                format!("new file {} assigned to {}", s.name, s.assign.join(" ")),
                None,
                place,
            ));
            continue;
        };
        let was = Some(lo.place(t.pos));
        let mut say = |i: Impact, kind: &'static str, msg: String| {
            changes.push(change(i, kind, n, &subject, msg, was.clone(), place.clone()))
        };
        if squash(&t.assign.join(" ")) != squash(&s.assign.join(" ")) {
            say(
                Impact::Behavior,
                "file-assign",
                format!("assigned to {}, was {}", s.assign.join(" "), t.assign.join(" ")),
            );
        }
        // no clause means SEQUENTIAL, for both
        let word = |d: String| match d.as_str() {
            "Unspecified" => "SEQUENTIAL".to_string(),
            "LineSequential" => "LINE SEQUENTIAL".to_string(),
            d => d.to_uppercase(),
        };
        let (was, is) = (
            word(format!("{:?}", t.organization)),
            word(format!("{:?}", s.organization)),
        );
        if was != is {
            say(
                Impact::Breaking,
                "file-organization",
                format!("organization is {is}, was {was}: existing files have the other format"),
            );
        }
        let (was, is) = (word(format!("{:?}", t.access)), word(format!("{:?}", s.access)));
        if was != is {
            say(Impact::Behavior, "file-access", format!("access is {is}, was {was}"));
        }
        let keys = |m: &Model, ids: &[String], f: &SelectEntry| {
            format!(
                "{:?} {:?}",
                id(m, ids, &f.record_key),
                f.alternate_keys
                    .iter()
                    .map(|(k, d)| (id(m, ids, &Some(k.clone())), *d))
                    .collect::<Vec<_>>()
            )
        };
        if keys(mo, ido, t) != keys(mn, idn, s) {
            say(
                Impact::Breaking,
                "file-key",
                "the record keys changed: existing indexed files have the old ones".into(),
            );
        }
        if id(mo, ido, &t.relative_key) != id(mn, idn, &s.relative_key)
            || id(mo, ido, &t.file_status) != id(mn, idn, &s.file_status)
        {
            say(
                Impact::Behavior,
                "file-status",
                "FILE STATUS or RELATIVE KEY is a different field".into(),
            );
        }
        if t.optional != s.optional {
            say(
                Impact::Behavior,
                "file-optional",
                if s.optional {
                    "is OPTIONAL now: a missing file is not an error"
                } else {
                    "is no longer OPTIONAL: a missing file is an error"
                }
                .into(),
            );
        }
        if t.other != s.other {
            say(
                Impact::Behavior,
                "file-clauses",
                format!("{}, was {}", none(&s.other.join(" ")), none(&t.other.join(" "))),
            );
        }
    }
    for t in &eo.files {
        if !en.files.iter().any(|s| s.name == t.name) {
            changes.push(change(
                Impact::Behavior,
                "file-removed",
                n,
                &format!("file {}", t.name),
                format!("file {} (assigned to {}) is gone", t.name, t.assign.join(" ")),
                Some(lo.place(t.pos)),
                None,
            ));
        }
    }
    for f in &n.data.files {
        let Some(g) = o.data.files.iter().find(|g| g.name == f.name) else {
            continue;
        };
        let key = |m: &Model, ids: &[String], f: &FileDescription| {
            let dep = id(m, ids, &f.record_depending);
            let st = id(m, ids, &f.file_status);
            format!(
                "{} {:?} {:?} {:?} {:?} {:?} {:?}",
                f.sort, f.record_min, f.record_max, dep, f.recording_mode, f.linage, st
            )
        };
        if key(mo, ido, g) != key(mn, idn, f) {
            changes.push(change(
                Impact::Breaking,
                "file-description",
                n,
                &format!("file {}", f.name),
                "its FD changed (record size, RECORDING MODE or LINAGE)".into(),
                Some(lo.place(g.pos)),
                Some(ln.place(f.pos)),
            ));
        }
        if g.other != f.other || g.block_contains != f.block_contains {
            changes.push(change(
                Impact::Behavior,
                "file-description",
                n,
                &format!("file {}", f.name),
                format!(
                    "FD clauses: {}, was {}",
                    none(&f.other.join(" ")),
                    none(&g.other.join(" "))
                ),
                Some(lo.place(g.pos)),
                Some(ln.place(f.pos)),
            ));
        }
    }
    let (so, sn) = (&eo.special_names, &en.special_names);
    let mut say = |msg: String| {
        changes.push(change(
            Impact::Behavior,
            "special-names",
            n,
            "SPECIAL-NAMES",
            msg,
            None,
            None,
        ))
    };
    if so.decimal_point_comma != sn.decimal_point_comma {
        say(format!(
            "DECIMAL-POINT IS COMMA {}",
            if sn.decimal_point_comma { "added" } else { "removed" }
        ));
    }
    if (&so.currency_sign, &so.currency_picture_symbol) != (&sn.currency_sign, &sn.currency_picture_symbol) {
        say("the currency sign changed".into());
    }
    if plain(&so.classes) != plain(&sn.classes) {
        say("a CLASS changed".into());
    }
    if so.mnemonics != sn.mnemonics
        || so.switch_conditions != sn.switch_conditions
        || so.other != sn.other
        || so.crt_status != sn.crt_status
        || so.cursor != sn.cursor
    {
        say("device names, switches, alphabets or CRT settings changed".into());
    }
    let text = |x: &Option<String>| x.as_deref().map(squash).unwrap_or_default();
    // what the collating sequence or an I-O-CONTROL clause does is up to the compiler
    if text(&eo.object_computer) != text(&en.object_computer)
        && (text(&eo.object_computer) + &text(&en.object_computer)).contains("SEQUENCE")
    {
        say("OBJECT-COMPUTER's collating sequence changed".into());
    }
    if text(&eo.io_control) != text(&en.io_control) {
        say("I-O-CONTROL changed".into());
    }
    if eo.debugging_mode != en.debugging_mode {
        say(format!(
            "DEBUGGING MODE {}",
            if en.debugging_mode { "added" } else { "removed" }
        ));
    }
}

fn none(s: &str) -> String {
    if s.is_empty() {
        "none".into()
    } else {
        s.into()
    }
}
