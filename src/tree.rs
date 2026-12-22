// SPDX-License-Identifier: MIT
//! Two directories (or two git revisions) in, one report per program that
//! changed, and which programs each changed copybook reaches.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cobfront::source::decode;
use cobfront::{CopyLoader, Extensions, FsLoader};
use serde::Serialize;

use crate::diff::{diff, Options};
use crate::load::{load_source, Loaded};
use crate::report::{Impact, Report};

const PROGRAMS: [&str; 5] = ["cbl", "cob", "cobol", "pco", "sqb"];
const COPYBOOKS: [&str; 3] = ["cpy", "copy", "cpb"];

/// A changed copybook and the programs that read it.
#[derive(Debug, Clone, Serialize)]
pub struct Reach {
    pub file: String,
    pub programs: Vec<String>,
}

/// Everything one run found, whether it compared two files or two trees.
#[derive(Debug, Serialize)]
pub struct Findings {
    pub impact: Impact,
    pub reports: Vec<Report>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub copybooks: Vec<Reach>,
    /// What couldn't be read or parsed: the diff says nothing about these.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<String>,
    /// Programs looked at, changed or not.
    pub compared: usize,
    #[serde(skip)]
    pub tree: bool,
}

impl Findings {
    pub fn one(report: Report, problems: Vec<String>) -> Self {
        Findings {
            impact: report.impact,
            reports: vec![report],
            copybooks: vec![],
            problems,
            compared: 1,
            tree: false,
        }
    }

    fn summary(&self) -> String {
        let n = self.reports.len();
        let s = |n: usize| if n == 1 { "" } else { "s" };
        if n == 0 {
            return format!(
                "no COBOL changed ({} program{} compared)",
                self.compared,
                s(self.compared)
            );
        }
        let c = |i: Impact| self.reports.iter().filter(|r| r.impact == i).count();
        format!(
            "{n} file{} changed: {} breaking, {} behavior, {} with the same meaning",
            s(n),
            c(Impact::Breaking),
            c(Impact::Behavior),
            c(Impact::Safe)
        )
    }

    pub fn text(&self, all: bool, color: bool) -> String {
        let mut s = String::new();
        if self.tree {
            s += &format!("{}\n", self.summary());
            for r in &self.copybooks {
                s += &format!("{} reaches {}\n", r.file, reach(r));
            }
        }
        for (i, r) in self.reports.iter().enumerate() {
            if self.tree || i > 0 {
                s.push('\n');
            }
            s += &r.text(all, color);
        }
        s
    }

    pub fn markdown(&self, all: bool) -> String {
        let mut s = String::new();
        if self.tree {
            s += &format!("## cobsem: {}\n\n", self.summary());
            for r in &self.copybooks {
                s += &format!("- `{}` reaches {}\n", r.file, reach(r));
            }
        }
        for r in &self.reports {
            s += &format!("\n{}", r.markdown(all));
        }
        if !self.problems.is_empty() {
            s += "\n**Not compared**\n\n";
            for p in &self.problems {
                s += &format!("- {}\n", crate::report::md(p));
            }
        }
        s
    }
}

fn reach(r: &Reach) -> String {
    match r.programs.len() {
        0 => "no program here".into(),
        1 => r.programs[0].clone(),
        n if n <= 6 => format!("{n} programs: {}", r.programs.join(", ")),
        n => format!("{n} programs: {} and {} more", r.programs[..5].join(", "), n - 5),
    }
}

/// One side: a directory and the COBOL files under it, by relative path.
pub struct Tree {
    pub root: PathBuf,
    pub files: BTreeSet<String>,
    /// Where COPY looks besides the program's own directory.
    pub include: Vec<PathBuf>,
}

fn ext_of(p: &str) -> String {
    p.rsplit_once('.').map(|x| x.1.to_ascii_lowercase()).unwrap_or_default()
}

pub fn is_program(p: &str) -> bool {
    PROGRAMS.contains(&ext_of(p).as_str())
}

pub fn is_copybook(p: &str) -> bool {
    COPYBOOKS.contains(&ext_of(p).as_str())
}

impl Tree {
    /// Every COBOL file under a directory; hidden directories are skipped.
    pub fn walk(root: &Path, include: &[PathBuf]) -> io::Result<Tree> {
        fn go(root: &Path, rel: &str, out: &mut BTreeSet<String>) -> io::Result<()> {
            for e in std::fs::read_dir(root.join(rel))? {
                let e = e?;
                let name = e.file_name().to_string_lossy().into_owned();
                let path = if rel.is_empty() {
                    name.clone()
                } else {
                    format!("{rel}/{name}")
                };
                let kind = e.file_type()?;
                if kind.is_dir() {
                    if !name.starts_with('.') {
                        go(root, &path, out)?;
                    }
                } else if kind.is_file() && (is_program(&name) || is_copybook(&name)) {
                    out.insert(path);
                }
            }
            Ok(())
        }
        let mut files = BTreeSet::new();
        go(root, "", &mut files)?;
        Ok(Tree::new(root, files, include))
    }

    fn new(root: &Path, files: BTreeSet<String>, include: &[PathBuf]) -> Tree {
        let mut dirs: Vec<PathBuf> = include.iter().map(|d| root.join(d)).collect();
        // then every directory that has copybooks in it
        for f in files.iter().filter(|f| is_copybook(f)) {
            let d = root.join(f.rsplit_once('/').map(|x| x.0).unwrap_or(""));
            if !dirs.contains(&d) {
                dirs.push(d);
            }
        }
        Tree {
            root: root.to_path_buf(),
            files,
            include: dirs,
        }
    }

    fn read(&self, rel: &str, ext: &Extensions) -> Option<Loaded> {
        if !self.files.contains(rel) {
            return None;
        }
        let text = decode(&std::fs::read(self.root.join(rel)).ok()?);
        let mut l = InTree {
            root: &self.root,
            fs: FsLoader {
                include_dirs: self.include.clone(),
                ..Default::default()
            },
        };
        Some(load_source(&text, rel, &mut l, ext))
    }
}

/// Finds copybooks in the tree and reports them by their path inside it.
struct InTree<'a> {
    root: &'a Path,
    fs: FsLoader,
}

impl CopyLoader for InTree<'_> {
    fn load(&mut self, name: &str, library: Option<&str>, from: &str) -> Result<(String, Vec<u8>), String> {
        let (path, bytes) = self.fs.load(name, library, &self.root.join(from).to_string_lossy())?;
        let rel = Path::new(&path)
            .strip_prefix(self.root)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or(path);
        Ok((rel, bytes))
    }
}

/// Parse errors, as `file:line: message`.
pub fn problems(l: &Loaded) -> Vec<String> {
    if l.parsed.has_errors() {
        l.parsed
            .diagnostics
            .iter()
            .filter(|d| d.severity == cobfront::diag::Severity::Error)
            .map(|d| d.render(&l.parsed.pre.files))
            .collect()
    } else {
        vec![]
    }
}

/// `only`: relative paths to report on; empty means everything.
pub fn compare(old: &Tree, new: &Tree, only: &[String], ext: &Extensions, opts: &Options) -> Findings {
    let wanted = |f: &str| {
        only.is_empty()
            || only
                .iter()
                .any(|o| o.is_empty() || f == o || f.strip_prefix(o.as_str()).is_some_and(|r| r.starts_with('/')))
    };
    let mut out = Findings {
        impact: Impact::Safe,
        reports: vec![],
        copybooks: vec![],
        problems: vec![],
        compared: 0,
        tree: true,
    };
    let all: BTreeSet<&String> = old.files.union(&new.files).collect();
    let mut changed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for f in all.iter().filter(|f| is_copybook(f)) {
        let bytes = |t: &Tree| {
            t.files
                .contains(*f)
                .then(|| std::fs::read(t.root.join(f)).ok())
                .flatten()
        };
        if bytes(old) != bytes(new) {
            changed.insert(f.to_string(), BTreeSet::new());
        }
    }
    let mut programs = vec![];
    for f in all.iter().filter(|f| is_program(f)) {
        let (a, b) = (old.read(f, ext), new.read(f, ext));
        out.compared += 1;
        for l in [&a, &b].into_iter().flatten() {
            for used in &l.parsed.pre.files {
                if let Some(c) = changed.get_mut(used) {
                    c.insert(f.to_string());
                }
            }
        }
        let same = match (&a, &b) {
            (Some(a), Some(b)) => a.texts == b.texts && a.parsed.pre.files == b.parsed.pre.files,
            _ => false,
        };
        if same || !wanted(f) {
            continue;
        }
        let bad: Vec<String> = [("old", &a), ("new", &b)]
            .iter()
            .filter_map(|(w, l)| l.as_ref().map(|l| (w, problems(l))))
            .flat_map(|(w, p)| p.into_iter().map(move |p| format!("{w} {p}")))
            .collect();
        if !bad.is_empty() {
            out.problems.extend(bad);
            continue;
        }
        programs.push(match (a, b) {
            (Some(a), Some(b)) => diff(&a, &b, opts),
            (None, Some(b)) => one_sided(&b, f, true),
            (Some(a), None) => one_sided(&a, f, false),
            (None, None) => continue,
        });
    }
    // a changed copybook on its own: what it means for programs that aren't here
    for (f, users) in &changed {
        if !wanted(f) {
            continue;
        }
        out.copybooks.push(Reach {
            file: f.clone(),
            programs: users.iter().cloned().collect(),
        });
        match (old.read(f, ext), new.read(f, ext)) {
            (Some(a), Some(b)) => {
                let bad: Vec<String> = problems(&a)
                    .into_iter()
                    .map(|p| format!("old {p}"))
                    .chain(problems(&b).into_iter().map(|p| format!("new {p}")))
                    .collect();
                if bad.is_empty() {
                    out.reports.push(diff(&a, &b, opts));
                } else if users.is_empty() {
                    // one that only makes sense after REPLACING is covered by its programs
                    out.problems.extend(bad);
                }
            }
            (a, b) => out
                .reports
                .extend(b.map(|b| one_sided(&b, f, true)).or(a.map(|a| one_sided(&a, f, false)))),
        }
    }
    out.reports.extend(programs);
    out.impact = out.reports.iter().map(|r| r.impact).max().unwrap_or(Impact::Safe);
    out
}

fn one_sided(l: &Loaded, f: &str, added: bool) -> Report {
    let what = if l.copybook { "copybook" } else { "program" };
    let (impact, kind) = match (added, l.copybook) {
        (true, false) => (Impact::Safe, "program-added"),
        (true, true) => (Impact::Safe, "copybook-added"),
        (false, false) => (Impact::Breaking, "program-removed"),
        (false, true) => (Impact::Breaking, "copybook-removed"),
    };
    let place = l
        .parsed
        .unit
        .programs
        .first()
        .map(|p| l.place(p.pos))
        .filter(|p| p.line > 0);
    let change = crate::report::Change {
        impact,
        kind,
        program: l
            .parsed
            .unit
            .programs
            .first()
            .map(|p| p.name.clone())
            .unwrap_or_default(),
        subject: what.into(),
        message: if added {
            format!("new {what}")
        } else {
            format!("the {what} is gone")
        },
        details: vec![],
        old: if added { None } else { place.clone() },
        new: if added { place } else { None },
    };
    Report {
        old: f.into(),
        new: f.into(),
        impact,
        changes: vec![change],
        warnings: vec![],
    }
}

/// A directory deleted when dropped.
pub struct Scratch(pub PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str], index: Option<&Path>) -> io::Result<Vec<u8>> {
    let mut c = Command::new("git");
    c.current_dir(dir).args(args).stderr(Stdio::piped());
    if let Some(i) = index {
        c.env("GIT_INDEX_FILE", i);
    }
    let o = c
        .output()
        .map_err(|e| io::Error::new(e.kind(), format!("cannot run git: {e}")))?;
    if !o.status.success() {
        return Err(io::Error::other(String::from_utf8_lossy(&o.stderr).trim().to_string()));
    }
    Ok(o.stdout)
}

pub struct Repo {
    pub top: PathBuf,
    /// The current directory inside it: "" or "src/".
    pub prefix: String,
}

impl Repo {
    pub fn here() -> io::Result<Repo> {
        let line = |a: &str| -> io::Result<String> {
            Ok(String::from_utf8_lossy(&git(Path::new("."), &["rev-parse", a], None)?)
                .trim_end_matches('\n')
                .to_string())
        };
        Ok(Repo {
            top: PathBuf::from(line("--show-toplevel")?),
            prefix: line("--show-prefix")?,
        })
    }

    /// The COBOL files of one revision, checked out into a scratch directory.
    /// The repository's own index and work tree aren't touched.
    pub fn revision(&self, rev: &str, include: &[PathBuf]) -> io::Result<(Tree, Scratch)> {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        let id = git(
            &self.top,
            &[
                "rev-parse",
                "--verify",
                "--quiet",
                "--end-of-options",
                &format!("{rev}^{{tree}}"),
            ],
            None,
        )
        .map_err(|_| io::Error::other(format!("no revision {rev}")))?;
        let id = String::from_utf8_lossy(&id).trim().to_string();
        let dir = std::env::temp_dir().join(format!(
            "cobsem-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir(&dir)?;
        let scratch = Scratch(dir.clone());
        let index = dir.join(".index");
        git(&self.top, &["read-tree", &id], Some(&index))?;
        let listed = git(&self.top, &["ls-files", "-z"], Some(&index))?;
        let names: Vec<String> = String::from_utf8_lossy(&listed)
            .split('\0')
            .filter(|f| is_program(f) || is_copybook(f))
            .map(String::from)
            .collect();
        let prefix = format!("--prefix={}/", dir.display());
        for chunk in names.chunks(500) {
            let mut args = vec!["checkout-index", "-q", "-f", prefix.as_str(), "--"];
            args.extend(chunk.iter().map(String::as_str));
            git(&self.top, &args, Some(&index))?;
        }
        std::fs::remove_file(&index)?;
        let files = names.into_iter().filter(|f| dir.join(f).is_file()).collect();
        Ok((Tree::new(&dir, files, include), scratch))
    }

    /// The files on disk that git doesn't ignore.
    pub fn work_tree(&self, include: &[PathBuf]) -> io::Result<Tree> {
        let listed = git(
            &self.top,
            &["ls-files", "-z", "--cached", "--others", "--exclude-standard"],
            None,
        )?;
        let files = String::from_utf8_lossy(&listed)
            .split('\0')
            .filter(|f| (is_program(f) || is_copybook(f)) && self.top.join(f).is_file())
            .map(String::from)
            .collect();
        Ok(Tree::new(&self.top, files, include))
    }
}
