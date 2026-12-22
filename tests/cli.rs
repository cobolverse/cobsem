// SPDX-License-Identifier: MIT
//! The command line: exit statuses, formats, directories and git revisions.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn cobsem(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cobsem"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap()
}

fn here(args: &[&str]) -> (i32, String, String) {
    split(cobsem(Path::new(env!("CARGO_MANIFEST_DIR")), args))
}

fn split(o: Output) -> (i32, String, String) {
    (
        o.status.code().unwrap(),
        String::from_utf8(o.stdout).unwrap(),
        String::from_utf8(o.stderr).unwrap(),
    )
}

const SAME: [&str; 2] = ["tests/equivalent/negation.old.cbl", "tests/equivalent/negation.new.cbl"];
const BEHAVIOR: [&str; 2] = ["tests/changed/period.old.cbl", "tests/changed/period.new.cbl"];
const BREAKING: [&str; 2] = ["tests/changed/parameters.old.cbl", "tests/changed/parameters.new.cbl"];

#[test]
fn exit_status_follows_fail_on() {
    for (level, want) in [
        ("breaking", [0, 0, 1]),
        ("behavior", [0, 1, 1]),
        ("any", [0, 1, 1]),
        ("never", [0, 0, 0]),
    ] {
        for (pair, want) in [SAME, BEHAVIOR, BREAKING].iter().zip(want) {
            assert_eq!(
                here(&["--fail-on", level, pair[0], pair[1]]).0,
                want,
                "{level} {pair:?}"
            );
        }
    }
    // a safe change is a change to `any`
    let safe = [
        "tests/equivalent/renamed-data.old.cbl",
        "tests/equivalent/renamed-data.new.cbl",
    ];
    assert_eq!(here(&["--fail-on=any", safe[0], safe[1]]).0, 1);
    assert_eq!(here(&[safe[0], safe[1]]).0, 0);
}

#[test]
fn trouble_is_2() {
    for args in [
        vec!["one.cbl"],
        vec!["--nope", "a", "b"],
        vec!["no-such.cbl", SAME[0]],
        vec!["src", SAME[0]],
        vec!["--format"],
    ] {
        let (code, out, err) = here(&args);
        assert_eq!(code, 2, "{args:?}");
        assert!(out.is_empty() && err.starts_with("cobsem: "), "{err}");
    }
}

#[test]
fn a_program_that_does_not_parse_is_trouble() {
    let d = Scratch::new("parse");
    d.write(
        "bad.cbl",
        "       IDENTIFICATION DIVISION.\n       PROGRAM-ID. T.\n       PROCEDURE DIVISION.\n           MOVE TO.\n",
    );
    let good = Path::new(env!("CARGO_MANIFEST_DIR")).join(SAME[0]);
    let (code, _, err) = split(cobsem(&d.0, &["bad.cbl", good.to_str().unwrap()]));
    assert_eq!(code, 2);
    assert!(err.contains("bad.cbl:4"), "{err}");
}

#[test]
fn json_has_the_changes() {
    let (_, out, _) = here(&["--format", "json", BREAKING[0], BREAKING[1]]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["impact"], "breaking");
    assert_eq!(v["reports"][0]["changes"][0]["kind"], "parameters");
}

#[test]
fn directories_say_which_programs_a_copybook_reaches() {
    let (code, out, _) = here(&["examples/payroll/old", "examples/payroll/new"]);
    assert_eq!(code, 1);
    assert!(out.contains("EMPREC.cpy reaches PAYROLL.cbl"), "{out}");
    assert!(
        out.contains("EMP-RATE to EMP-STATUS (3 fields) moved 4 bytes later (byte 26 -> 30)"),
        "{out}"
    );
    let (code, out, _) = here(&["examples/payroll/old", "examples/payroll/old"]);
    assert_eq!((code, out.as_str()), (0, "no COBOL changed (1 program compared)\n"));
}

#[test]
fn git_revisions_and_the_work_tree() {
    let d = Scratch::new("git");
    let git = |args: &[&str]| {
        let o = Command::new("git")
            .current_dir(&d.0)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .unwrap();
        assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    };
    let example = |side: &str| {
        for f in ["PAYROLL.cbl", "EMPREC.cpy"] {
            let from = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("examples/payroll")
                .join(side)
                .join(f);
            d.write(&format!("src/{f}"), &std::fs::read_to_string(from).unwrap());
        }
    };
    git(&["init", "-q"]);
    example("old");
    git(&["add", "-A"]);
    git(&["commit", "-qm", "old"]);
    assert_eq!(cobsem(&d.0, &["git"]).status.code(), Some(0));
    example("new");
    // the work tree, from a subdirectory
    let (code, out, _) = split(cobsem(&d.0.join("src"), &["git", "HEAD", "EMPREC.cpy"]));
    assert_eq!(code, 1);
    assert!(
        out.starts_with("1 file changed: 1 breaking") && out.contains("[src/EMPREC.cpy:4]"),
        "{out}"
    );
    git(&["commit", "-qam", "new"]);
    let (code, out, _) = split(cobsem(&d.0, &["git", "HEAD~1..HEAD"]));
    assert_eq!(code, 1);
    assert!(out.contains("src/EMPREC.cpy reaches src/PAYROLL.cbl"), "{out}");
    let (code, _, err) = split(cobsem(&d.0, &["git", "no-such-branch"]));
    assert_eq!((code, err.as_str()), (2, "cobsem: no revision no-such-branch\n"));
    // the repository is as it was
    let o = Command::new("git")
        .current_dir(&d.0)
        .args(["status", "--porcelain"])
        .output()
        .unwrap();
    assert!(o.stdout.is_empty());
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let d = std::env::temp_dir().join(format!("cobsem-test-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        Scratch(d)
    }
    fn write(&self, name: &str, text: &str) {
        let p = self.0.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
