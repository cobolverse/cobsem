// SPDX-License-Identifier: MIT
//! tests/equivalent: pairs that mean the same (tools/equivalents.sh runs both
//! sides with GnuCOBOL). tests/changed: pairs that don't, with the exact report.
//! After an intended change: `UPDATE=1 cargo test`, then read the diff.

use std::path::{Path, PathBuf};

use cobfront::Extensions;
use cobsem::{diff, load_file, Impact, Options, Report};

fn pairs(dir: &str) -> Vec<(PathBuf, PathBuf)> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().contains(".old."))
        .collect();
    v.sort();
    v.into_iter()
        .map(|o| (o.clone(), PathBuf::from(o.to_string_lossy().replace(".old.", ".new."))))
        .collect()
}

fn report(old: &Path, new: &Path) -> Report {
    let load = |p: &Path| {
        let l = load_file(p, &[], &Extensions::none()).unwrap();
        assert!(
            !l.parsed.has_errors(),
            "{}: {:?}",
            p.display(),
            l.parsed.render_diagnostics()
        );
        l
    };
    diff(&load(old), &load(new), &Options::default())
}

#[test]
fn equivalent_pairs_mean_the_same() {
    let v = pairs("tests/equivalent");
    assert!(v.len() >= 14);
    for (o, n) in v {
        let r = report(&o, &n);
        assert_eq!(r.impact, Impact::Safe, "{}", r.text(true, false));
        assert_eq!(report(&n, &o).impact, Impact::Safe, "{} backwards", o.display());
    }
}

#[test]
fn changed_pairs_are_reported_exactly() {
    let v = pairs("tests/changed");
    assert!(v.len() >= 12);
    let mut wrong = vec![];
    for (o, n) in v {
        let r = report(&o, &n);
        assert!(!r.changes.is_empty(), "{} is a change", o.display());
        let got = r.text(true, false).replace("tests/changed/", "");
        let want = PathBuf::from(o.to_string_lossy().split(".old.").next().unwrap().to_string() + ".txt");
        if std::env::var_os("UPDATE").is_some() {
            std::fs::write(&want, &got).unwrap();
        } else if std::fs::read_to_string(&want).unwrap_or_default() != got {
            wrong.push(format!("{}:\n{got}", want.display()));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_program_equals_itself() {
    for d in ["tests/equivalent", "tests/changed"] {
        for (o, n) in pairs(d) {
            for p in [o, n] {
                let r = report(&p, &p);
                assert!(r.changes.is_empty(), "{}", r.text(true, false));
            }
        }
    }
}

#[test]
fn every_kind_reported_is_documented() {
    let doc = std::fs::read_to_string("docs/CHANGES.md").unwrap();
    for (o, n) in pairs("tests/changed").into_iter().chain(pairs("tests/equivalent")) {
        for c in report(&o, &n).changes {
            assert!(
                doc.contains(&format!("`{}`", c.kind)),
                "{} is not in docs/CHANGES.md",
                c.kind
            );
        }
    }
}
