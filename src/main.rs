// SPDX-License-Identifier: MIT
//! The command line.

use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use cobfront::Extensions;
use cobsem::layout::BinarySize;
use cobsem::tree::{compare, problems, Findings, Repo, Tree};
use cobsem::{diff, load_file, Impact, Options};

const USAGE: &str = "\
cobsem: what changed in a COBOL program, by meaning

usage: cobsem [options] OLD NEW            two programs, two copybooks or two directories
       cobsem [options] git [REV | REV..REV] [PATH...]
                                           two revisions, or one and the work tree
                                           (default: HEAD and the work tree)

options:
  -I DIR             look for copybooks in DIR too (also $COBCPY)
  --old-include DIR  the same, for the old side only
  --new-include DIR  the same, for the new side only
  --format FORMAT    text (default), markdown or json
  --all              show safe changes too, not just count them
  --fail-on LEVEL    exit 1 on: breaking, behavior (default), any, never
  --binary-size S    how the compiler sizes COMP: 1-2-4-8 (default), 1--8, 2-4-8
  --ext NAME         accept a tool's syntax extensions: ferrobol, cobol2rust, all
  --keep-going       compare what parses, and don't fail for what doesn't
  -h, --help         this
  -V, --version      the version

exit status: 0 the same meaning, 1 the meaning changed (see --fail-on), 2 trouble
";

#[derive(Clone, Copy, PartialEq)]
enum Format {
    Text,
    Markdown,
    Json,
}

struct Args {
    old_include: Vec<PathBuf>,
    new_include: Vec<PathBuf>,
    format: Format,
    all: bool,
    fail_on: Option<Impact>,
    any: bool,
    opts: Options,
    ext: Extensions,
    keep_going: bool,
    rest: Vec<String>,
}

fn parse(args: Vec<String>) -> Result<Args, String> {
    let mut a = Args {
        old_include: vec![],
        new_include: vec![],
        format: Format::Text,
        all: false,
        fail_on: Some(Impact::Behavior),
        any: false,
        opts: Options::default(),
        ext: Extensions::none(),
        keep_going: false,
        rest: vec![],
    };
    let mut it = args.into_iter();
    while let Some(s) = it.next() {
        if s == "--" {
            a.rest.extend(it);
            break;
        }
        if !s.starts_with('-') || s == "-" {
            a.rest.push(s);
            continue;
        }
        let (name, mut given) = match s.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_string(), Some(v.to_string())),
            _ if s.starts_with("-I") && s.len() > 2 => ("-I".to_string(), Some(s[2..].to_string())),
            _ => (s.clone(), None),
        };
        let mut value = || {
            given
                .take()
                .or_else(|| it.next())
                .ok_or(format!("{name} needs a value"))
        };
        match name.as_str() {
            "-I" => {
                let d = PathBuf::from(value()?);
                a.old_include.push(d.clone());
                a.new_include.push(d);
            }
            "--old-include" => a.old_include.push(value()?.into()),
            "--new-include" => a.new_include.push(value()?.into()),
            "--format" => {
                a.format = match value()?.as_str() {
                    "text" => Format::Text,
                    "markdown" | "md" => Format::Markdown,
                    "json" => Format::Json,
                    f => return Err(format!("unknown format {f}: use text, markdown or json")),
                }
            }
            "--fail-on" => {
                (a.fail_on, a.any) = match value()?.as_str() {
                    "breaking" => (Some(Impact::Breaking), false),
                    "behavior" | "behaviour" => (Some(Impact::Behavior), false),
                    "any" => (Some(Impact::Safe), true),
                    "never" => (None, false),
                    f => return Err(format!("unknown level {f}: use breaking, behavior, any or never")),
                }
            }
            "--binary-size" => {
                let v = value()?;
                a.opts.binary_size =
                    BinarySize::parse(&v).ok_or(format!("unknown binary size {v}: use 1-2-4-8, 1--8 or 2-4-8"))?;
            }
            "--ext" => {
                let n = value()?;
                a.ext = Extensions::preset(&n).ok_or(format!(
                    "unknown extension set {n}: use ferrobol, cobol2rust, all or none"
                ))?;
            }
            "--all" => a.all = true,
            "--keep-going" => a.keep_going = true,
            _ => return Err(format!("unknown option {s}")),
        }
    }
    Ok(a)
}

fn files(a: &Args, old: &Path, new: &Path) -> Result<Findings, String> {
    let load =
        |p: &Path, inc: &[PathBuf]| load_file(p, inc, &a.ext).map_err(|e| format!("cannot read {}: {e}", p.display()));
    let (o, n) = (load(old, &a.old_include)?, load(new, &a.new_include)?);
    let bad: Vec<String> = problems(&o).into_iter().chain(problems(&n)).collect();
    if !bad.is_empty() && !a.keep_going {
        return Err(bad.join("\n"));
    }
    Ok(Findings::one(diff(&o, &n, &a.opts), bad))
}

fn run(a: &Args) -> Result<Findings, String> {
    let e = |e: std::io::Error| e.to_string();
    if a.rest.first().is_some_and(|x| x == "git") && !(a.rest.len() == 2 && Path::new("git").exists()) {
        let repo = Repo::here().map_err(e)?;
        let mut paths = &a.rest[1..];
        let (mut from, mut to) = ("HEAD".to_string(), None);
        // like git, a word that names a file is a path, anything else a revision
        if let Some(r) = paths.first().filter(|p| !Path::new(p).exists()) {
            match r.split_once("..") {
                Some((x, y)) => {
                    let or_head = |s: &str| {
                        if s.is_empty() {
                            "HEAD".to_string()
                        } else {
                            s.to_string()
                        }
                    };
                    (from, to) = (or_head(x), Some(or_head(y.trim_start_matches('.'))));
                }
                None => from = r.clone(),
            }
            paths = &paths[1..];
        }
        let only: Vec<String> = paths.iter().map(|p| tidy(&format!("{}{p}", repo.prefix))).collect();
        let (old, _keep) = repo.revision(&from, &a.old_include).map_err(e)?;
        return Ok(match to {
            Some(t) => {
                let (new, _keep) = repo.revision(&t, &a.new_include).map_err(e)?;
                compare(&old, &new, &only, &a.ext, &a.opts)
            }
            None => compare(
                &old,
                &repo.work_tree(&a.new_include).map_err(e)?,
                &only,
                &a.ext,
                &a.opts,
            ),
        });
    }
    let [old, new] = a.rest.as_slice() else {
        return Err("needs an OLD and a NEW (see --help)".into());
    };
    let (old, new) = (Path::new(old), Path::new(new));
    match (old.is_dir(), new.is_dir()) {
        (true, true) => {
            let t =
                |p: &Path, inc: &[PathBuf]| Tree::walk(p, inc).map_err(|e| format!("cannot read {}: {e}", p.display()));
            Ok(compare(
                &t(old, &a.old_include)?,
                &t(new, &a.new_include)?,
                &[],
                &a.ext,
                &a.opts,
            ))
        }
        (false, false) => files(a, old, new),
        _ => Err("OLD and NEW must both be files or both be directories".into()),
    }
}

/// `./src/../lib/` is `lib`.
fn tidy(p: &str) -> String {
    let mut v: Vec<&str> = vec![];
    for x in p.split('/') {
        match x {
            "" | "." => {}
            ".." => {
                v.pop();
            }
            x => v.push(x),
        }
    }
    v.join("/")
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|x| x == "-h" || x == "--help") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    if args.iter().any(|x| x == "-V" || x == "--version") {
        println!("cobsem {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    let trouble = |m: &str| {
        for l in m.lines() {
            eprintln!("cobsem: {l}");
        }
        ExitCode::from(2)
    };
    let a = match parse(args) {
        Ok(a) => a,
        Err(m) => return trouble(&m),
    };
    let f = match run(&a) {
        Ok(f) => f,
        Err(m) => return trouble(&m),
    };
    let out = std::io::stdout();
    let color = out.is_terminal() && std::env::var_os("NO_COLOR").is_none();
    let text = match a.format {
        Format::Text => f.text(a.all, color),
        Format::Markdown => f.markdown(a.all),
        Format::Json => serde_json::to_string_pretty(&f).expect("JSON") + "\n",
    };
    // a closed pipe (| head) is not trouble
    let _ = out.lock().write_all(text.as_bytes());
    if !f.problems.is_empty() {
        let code = trouble(&f.problems.join("\n"));
        if !a.keep_going {
            return code;
        }
    }
    let changed = f.reports.iter().any(|r| !r.changes.is_empty());
    match a.fail_on {
        Some(level) if changed && f.impact >= level && (a.any || f.impact > Impact::Safe) => ExitCode::from(1),
        _ => ExitCode::SUCCESS,
    }
}
