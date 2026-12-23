// SPDX-License-Identifier: MIT
//! Reading a program, or a copybook on its own.

use std::path::{Path, PathBuf};

use cobfront::lexer::{TokKind, Token};
use cobfront::source::{decode, guess_format};
use cobfront::{CopyLoader, Extensions, FsLoader, Options, Parsed, Pos};

use crate::report::Place;

pub struct Loaded {
    /// The name shown for it.
    pub name: String,
    pub parsed: Parsed,
    /// A copybook read on its own: everything in it is somebody else's contract.
    pub copybook: bool,
    /// Text of every file read, by index in `parsed.pre.files`.
    pub texts: Vec<String>,
}

/// Serves the main text back when the wrapper around a copybook COPYs it, and
/// keeps what every copybook said.
struct Loader<'a> {
    book: Option<(String, String)>,
    inner: &'a mut dyn CopyLoader,
    read: Vec<(String, String)>,
}

const BOOK: &str = "COBSEM-BOOK";

impl CopyLoader for Loader<'_> {
    fn load(&mut self, name: &str, library: Option<&str>, from: &str) -> Result<(String, Vec<u8>), String> {
        if let Some((path, text)) = &self.book {
            if name.eq_ignore_ascii_case(BOOK) {
                return Ok((path.clone(), text.as_bytes().to_vec()));
            }
        }
        let r = self.inner.load(name, library, from)?;
        self.read.push((r.0.clone(), decode(&r.1)));
        Ok(r)
    }
}

/// The first code word of a source, skipping comments: what kind of file is it?
fn first_word(text: &str) -> String {
    for line in text.lines() {
        let b: Vec<char> = line.chars().collect();
        if b.len() > 6 && matches!(b[6], '*' | '/') {
            continue;
        }
        let free = line.trim_start();
        if free.is_empty()
            || free.starts_with("*>")
            || free.starts_with(">>")
            || free.starts_with('$')
            || free.starts_with('*')
        {
            continue;
        }
        // columns 1-6 of fixed format are a sequence number, not code
        let fixed = b.len() > 7 && b[..6].iter().all(|c| c.is_ascii_digit()) && b[6] == ' ';
        let code: String = if fixed {
            b[7..].iter().collect()
        } else {
            line.to_string()
        };
        if let Some(w) = code.split_whitespace().next() {
            return w.trim_end_matches('.').to_ascii_uppercase();
        }
    }
    String::new()
}

pub fn load_source(text: &str, name: &str, loader: &mut dyn CopyLoader, ext: &Extensions) -> Loaded {
    let first = first_word(text);
    // a program can also start with a COPY or a REPLACE; look for its header then
    let program = matches!(
        first.as_str(),
        "IDENTIFICATION" | "ID" | "PROGRAM-ID" | "FUNCTION-ID" | "CONTROL" | "CBL" | "PROCESS"
    ) || text.to_ascii_uppercase().lines().any(|l| {
        let l = l.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ');
        l.starts_with("PROGRAM-ID") || l.starts_with("IDENTIFICATION DIVISION") || l.starts_with("ID DIVISION")
    });
    let mut opts = Options {
        ext: ext.clone(),
        ..Default::default()
    };
    if program {
        let mut l = Loader {
            book: None,
            inner: loader,
            read: vec![],
        };
        let parsed = cobfront::parse_source(text, name, &mut l, &opts);
        let texts = texts(&parsed, name, text, &l.read);
        return Loaded {
            name: name.into(),
            parsed,
            copybook: false,
            texts,
        };
    }
    // a copybook: put a program around a COPY of it, so positions stay its own
    opts.resolve_names = false;
    opts.read.format = None;
    let level: Option<u8> = first.parse().ok();
    let body = match level {
        Some(1) | Some(77) | Some(78) => format!("WORKING-STORAGE SECTION.\n       COPY \"{BOOK}\".\n"),
        Some(n) if n <= 49 => {
            let top = name
                .rsplit(['/', '\\'])
                .next()
                .unwrap_or(name)
                .split('.')
                .next()
                .unwrap_or("RECORD")
                .to_ascii_uppercase();
            let top: String = top
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
                .collect();
            format!(
                "WORKING-STORAGE SECTION.\n       01  {}.\n       COPY \"{BOOK}\".\n",
                word(&top)
            )
        }
        _ if matches!(first.as_str(), "FD" | "SD") => format!("FILE SECTION.\n       COPY \"{BOOK}\".\n"),
        _ => format!("PROCEDURE DIVISION.\n       COPY \"{BOOK}\".\n"),
    };
    // the wrapper is written in the format the copybook is in, because a copybook is
    // read in the format in force at its COPY
    let free = matches!(guess_format(text, false), cobfront::source::SourceFormat::Free);
    let mut wrapper =
        format!("       IDENTIFICATION DIVISION.\n       PROGRAM-ID. COPYBOOK.\n       DATA DIVISION.\n       {body}");
    if body.starts_with("PROCEDURE") {
        wrapper = wrapper.replace("       DATA DIVISION.\n", "");
    }
    if free {
        wrapper = format!("       >>SOURCE FORMAT IS FREE\n{wrapper}");
    }
    let mut l = Loader {
        book: Some((name.to_string(), text.to_string())),
        inner: loader,
        read: vec![],
    };
    let parsed = cobfront::parse_source(&wrapper, name, &mut l, &opts);
    let mut read = l.read;
    read.push((name.to_string(), text.to_string()));
    let texts = texts(&parsed, name, text, &read);
    Loaded {
        name: name.into(),
        parsed,
        copybook: true,
        texts,
    }
}

/// A data name that isn't a number: `05REC` is, `05` isn't.
fn word(s: &str) -> String {
    if s.chars().any(|c| c.is_ascii_alphabetic()) {
        s.trim_matches('-').to_string()
    } else {
        "RECORD-1".into()
    }
}

fn texts(p: &Parsed, name: &str, main: &str, read: &[(String, String)]) -> Vec<String> {
    p.pre
        .files
        .iter()
        .map(|f| {
            read.iter().find(|r| r.0 == *f).map(|r| r.1.clone()).unwrap_or_else(|| {
                if f == name {
                    main.to_string()
                } else {
                    String::new()
                }
            })
        })
        .collect()
}

pub fn load_file(path: &Path, include_dirs: &[PathBuf], ext: &Extensions) -> std::io::Result<Loaded> {
    let text = decode(&std::fs::read(path)?);
    let mut fs = FsLoader {
        include_dirs: include_dirs.to_vec(),
        ..Default::default()
    };
    Ok(load_source(&text, &path.display().to_string(), &mut fs, ext))
}

impl Loaded {
    pub fn place(&self, p: Pos) -> Place {
        Place {
            file: self.parsed.pre.files.get(p.file as usize).cloned().unwrap_or_default(),
            line: p.line,
        }
    }

    /// The source text from one position to another (token starts), on one line.
    pub fn text_between(&self, from: Pos, mut until: impl FnMut(&Token, bool) -> bool) -> String {
        let toks = &self.parsed.pre.tokens;
        let Some(start) = toks.iter().position(|t| t.pos == from) else {
            return String::new();
        };
        let mut s = String::new();
        for (n, t) in toks[start..].iter().enumerate() {
            if until(t, n == 0) {
                break;
            }
            let piece = if t.kind == TokKind::Exec {
                format!(
                    "EXEC {} {} END-EXEC",
                    t.up,
                    t.value.split_whitespace().collect::<Vec<_>>().join(" ")
                )
            } else {
                t.text.clone()
            };
            let glue = matches!(t.kind, TokKind::RParen | TokKind::Period | TokKind::Colon)
                || s.ends_with(['(', ':'])
                || (t.kind == TokKind::LParen && !t.ws);
            if !s.is_empty() && !glue {
                s.push(' ');
            }
            s += &piece;
        }
        s
    }
}
