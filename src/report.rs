// SPDX-License-Identifier: MIT
//! What a diff found, and how it is printed.

use serde::Serialize;

/// Who a change can hurt. Ordered: the worst one is a report's verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Impact {
    /// The program does the same thing.
    Safe,
    /// The program itself may do something different.
    Behavior,
    /// Something outside the program must change too: files, callers, copybook users.
    Breaking,
}

impl Impact {
    pub fn name(self) -> &'static str {
        match self {
            Impact::Safe => "safe",
            Impact::Behavior => "behavior",
            Impact::Breaking => "breaking",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub file: String,
    pub line: u32,
}

impl std::fmt::Display for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.file, self.line)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Change {
    pub impact: Impact,
    /// A stable identifier: `field-moved`, `statement-changed`... (docs/CHANGES.md)
    pub kind: &'static str,
    /// The program it is in.
    pub program: String,
    /// The record, file, paragraph or clause it is about; changes are grouped by it.
    pub subject: String,
    /// One sentence.
    pub message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub details: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old: Option<Place>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub new: Option<Place>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub old: String,
    pub new: String,
    pub impact: Impact,
    pub changes: Vec<Change>,
    /// Anything that limits what the diff can promise (an unknown USAGE, SYNC...).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl Report {
    pub fn count(&self, i: Impact) -> usize {
        self.changes.iter().filter(|c| c.impact == i).count()
    }

    pub fn verdict(&self) -> String {
        let n = |i: Impact, what: &str| match self.count(i) {
            0 => None,
            1 => Some(format!("1 {what} change")),
            k => Some(format!("{k} {what} changes")),
        };
        if self.changes.is_empty() {
            return "same meaning".into();
        }
        if let [c] = &self.changes[..] {
            if matches!(c.kind, "program-added" | "copybook-added") {
                return c.message.clone();
            }
        }
        let parts: Vec<String> = [
            n(Impact::Breaking, "breaking"),
            n(Impact::Behavior, "behavior"),
            n(Impact::Safe, "safe"),
        ]
        .into_iter()
        .flatten()
        .collect();
        match self.impact {
            Impact::Safe => format!("same meaning ({})", parts.join(", ")),
            _ => parts.join(", "),
        }
    }

    /// Changes to show, worst first, grouped by program and subject in source order.
    #[allow(clippy::type_complexity)]
    fn groups(&self, all: bool) -> Vec<(Impact, Vec<(String, Vec<&Change>)>)> {
        let mut out = vec![];
        for i in [Impact::Breaking, Impact::Behavior, Impact::Safe] {
            if i == Impact::Safe && !all && self.impact != Impact::Safe {
                continue;
            }
            let mut groups: Vec<(String, Vec<&Change>)> = vec![];
            for c in self.changes.iter().filter(|c| c.impact == i) {
                let key = if self.many_programs() {
                    format!("{}: {}", c.program, c.subject)
                } else {
                    c.subject.clone()
                };
                match groups.iter_mut().find(|g| g.0 == key) {
                    Some(g) => g.1.push(c),
                    None => groups.push((key, vec![c])),
                }
            }
            if !groups.is_empty() {
                out.push((i, groups));
            }
        }
        out
    }

    fn many_programs(&self) -> bool {
        self.changes.windows(2).any(|w| w[0].program != w[1].program)
    }

    fn title(&self) -> String {
        if self.old == self.new {
            self.new.clone()
        } else {
            format!("{} -> {}", self.old, self.new)
        }
    }

    pub fn text(&self, all: bool, color: bool) -> String {
        let paint = |code: &str, s: &str| {
            if color {
                format!("\x1b[{code}m{s}\x1b[0m")
            } else {
                s.to_string()
            }
        };
        let mut s = format!("{}: {}\n", paint("1", &self.title()), self.verdict());
        for (i, groups) in self.groups(all) {
            let (code, what) = match i {
                Impact::Breaking => ("1;31", "BREAKING  other programs, files or callers are affected"),
                Impact::Behavior => ("1;33", "BEHAVIOR  this program may do something different"),
                Impact::Safe => ("1;32", "SAFE  same behavior"),
            };
            s += &format!("\n{}\n", paint(code, what));
            for (g, cs) in groups {
                s += &format!("  {}\n", paint("1", &g));
                for c in cs {
                    let at = c
                        .new
                        .as_ref()
                        .or(c.old.as_ref())
                        .map(|p| format!("  [{}{}]", if c.new.is_none() { "old " } else { "" }, p));
                    s += &format!("    {}{}\n", c.message, paint("2", &at.unwrap_or_default()));
                    for d in &c.details {
                        s += &format!("      {d}\n");
                    }
                }
            }
        }
        let hidden = self.count(Impact::Safe);
        if !all && hidden > 0 && self.impact != Impact::Safe {
            s += &format!(
                "\n{hidden} safe change{} not shown (--all)\n",
                if hidden == 1 { "" } else { "s" }
            );
        }
        for w in &self.warnings {
            s += &format!("note: {w}\n");
        }
        s
    }

    pub fn markdown(&self, all: bool) -> String {
        let mut s = format!("### `{}`: {}\n", self.title(), self.verdict());
        for (i, groups) in self.groups(true) {
            let what = match i {
                Impact::Breaking => "Breaking: other programs, files or callers are affected",
                Impact::Behavior => "Behavior: this program may do something different",
                Impact::Safe => "Safe: same behavior",
            };
            let fold = i == Impact::Safe && !all;
            if fold {
                s += &format!("\n<details><summary>{what} ({})</summary>\n", self.count(i));
            } else {
                s += &format!("\n**{what}**\n");
            }
            for (g, cs) in groups {
                s += &format!("\n- {}\n", md(&g));
                for c in cs {
                    let at = c.new.as_ref().or(c.old.as_ref()).map(|p| {
                        format!(
                            " <sub>{}{}</sub>",
                            if c.new.is_none() { "old " } else { "" },
                            md(&p.to_string())
                        )
                    });
                    s += &format!("  - {}{}\n", md(&c.message), at.unwrap_or_default());
                    for d in &c.details {
                        s += &format!("    - {}\n", md(d));
                    }
                }
            }
            if fold {
                s += "\n</details>\n";
            }
        }
        for w in &self.warnings {
            s += &format!("\n> {}\n", md(w));
        }
        s
    }
}

/// COBOL inside Markdown: `*`, `_`, `<` and friends are text; `@name` pings nobody.
pub(crate) fn md(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        match c {
            '*' | '_' | '`' | '[' | ']' | '\\' | '|' | '#' => {
                o.push('\\');
                o.push(c);
            }
            '<' => o += "&lt;",
            '>' => o += "&gt;",
            '&' => o += "&amp;",
            '@' => o += "&#64;",
            c => o.push(c),
        }
    }
    o
}
