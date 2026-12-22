// SPDX-License-Identifier: MIT
// From cobls (https://github.com/cobolverse/cobls), src/layout.rs at 364233d, unchanged below
// these lines (tools/layout-same.sh). cobls checks it against GnuCOBOL. Not run through rustfmt.
//! Storage layout: where each data item sits in its record and how many bytes
//! it takes. cobfront leaves storage sizes to the compiler, so this module
//! decides them the way GnuCOBOL does (checked against cobc by
//! `tools/layout-vs-cobc.sh`); the one dialect choice that moves offsets,
//! the size of BINARY/COMP items, is a setting.

use cobfront::ast::{DataItem, Occurs, PicCategory, Picture, SignClause, Usage};
use cobfront::Pos;

/// How many bytes a BINARY / COMP / COMP-4 / COMP-5 item gets for its digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BinarySize {
    /// GnuCOBOL's default and Micro Focus `-std=mf`: 1, 2, 4 or 8 bytes.
    #[default]
    B1248,
    /// IBM: 2, 4 or 8 bytes.
    B248,
    /// The fewest bytes that hold the digits (`binary-size: 1--8`).
    B1to8,
}

impl BinarySize {
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim() {
            "1-2-4-8" | "default" | "gnucobol" => Some(BinarySize::B1248),
            "2-4-8" | "ibm" => Some(BinarySize::B248),
            "1--8" | "1-8" => Some(BinarySize::B1to8),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            BinarySize::B1248 => "1-2-4-8",
            BinarySize::B248 => "2-4-8",
            BinarySize::B1to8 => "1--8",
        }
    }
    pub fn bytes(self, digits: u32, signed: bool) -> u32 {
        let d = digits.max(1);
        match self {
            BinarySize::B1248 => match d {
                1..=2 => 1,
                3..=4 => 2,
                5..=9 => 4,
                _ => 8,
            },
            BinarySize::B248 => match d {
                1..=4 => 2,
                5..=9 => 4,
                _ => 8,
            },
            BinarySize::B1to8 => {
                // the fewest bytes whose range holds 10^d - 1
                let max = 10f64.powi(d as i32) - 1.0;
                (1..=8u32)
                    .find(|n| {
                        let bits = 8 * n - if signed { 1 } else { 0 };
                        2f64.powi(bits as i32) > max
                    })
                    .unwrap_or(8)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Group,
    Elementary,
    /// Level 88: no storage of its own.
    Condition,
    /// Level 66: an alias over a range of its record.
    Renames,
    /// Level 78 or `CONSTANT AS`: no storage.
    Constant,
}

/// One data item, laid out. Items come out in source order (a preorder walk),
/// so a record's items follow it.
#[derive(Debug, Clone)]
pub struct Laid {
    pub level: u8,
    pub name: Option<String>,
    pub pos: Pos,
    pub kind: Kind,
    /// Index of the parent in the same list.
    pub parent: Option<usize>,
    /// Index of the record (level 01/77) this item belongs to; itself for a record.
    pub record: usize,
    /// Offset of the (first occurrence of the) item from the start of its record.
    pub offset: u32,
    /// Bytes of one occurrence.
    pub size: u32,
    /// Product of this item's own OCCURS maxima (1 without OCCURS).
    pub occurs: u32,
    /// The effective usage (inherited from a group).
    pub usage: Option<Usage>,
    /// Some(name) when this item REDEFINES another.
    pub redefines: Option<String>,
    /// True when the size could not be worked out (no PICTURE, an unknown USAGE).
    pub unknown: bool,
    /// Things the size depends on that we do not model (SYNC, ODO...).
    pub notes: Vec<String>,
    /// Index names declared by this item's OCCURS.
    pub index_names: Vec<String>,
    pub picture: Option<Picture>,
    pub sign: Option<SignClause>,
    /// The OCCURS clauses, outermost first.
    pub occurs_clauses: Vec<Occurs>,
    /// Subscripts a reference needs: OCCURS clauses on this item and above it.
    pub dims: u32,
    /// The size changes at run time (OCCURS DEPENDING ON here or below):
    /// `size` is the largest.
    pub variable: bool,
}

impl Laid {
    /// Bytes of every occurrence together.
    pub fn total(&self) -> u32 {
        self.size * self.occurs
    }
}

/// Lay out a section's worth of top-level entries (WORKING-STORAGE, LINKAGE,
/// an FD's records...). Each 01/77 starts a record at offset 0.
pub fn lay_out(items: &[DataItem], bin: BinarySize) -> Vec<Laid> {
    let mut out = vec![];
    let mut cursor = 0u32;
    let mut siblings: Vec<(String, usize)> = vec![];
    for it in items {
        // a top-level entry is a record of its own unless it is a level 66/88
        // following one (cobfront makes those children, but be safe)
        let start = if matches!(it.level, 1 | 77) || out.is_empty() {
            0
        } else {
            cursor
        };
        let idx = place(it, None, None, start, None, bin, &mut out, &mut siblings);
        cursor = start + out[idx].total();
        siblings.clear();
    }
    resolve_renames(items, &mut out);
    out
}

#[allow(clippy::too_many_arguments)]
fn place(
    it: &DataItem,
    parent: Option<usize>,
    record: Option<usize>,
    offset: u32,
    inherited: Option<&Usage>,
    bin: BinarySize,
    out: &mut Vec<Laid>,
    siblings: &mut Vec<(String, usize)>,
) -> usize {
    let idx = out.len();
    let record = record.unwrap_or(idx);
    let usage = it.usage.clone().or_else(|| inherited.cloned());
    let kind = if it.level == 88 {
        Kind::Condition
    } else if it.level == 66 {
        Kind::Renames
    } else if it.level == 78 || it.constant.is_some() {
        Kind::Constant
    } else if it.children.iter().any(|c| !matches!(c.level, 66 | 88)) {
        Kind::Group
    } else {
        Kind::Elementary
    };
    // REDEFINES: same offset as the item it redefines
    let offset = match &it.redefines {
        Some(r) if it.level != 1 => siblings
            .iter()
            .rev()
            .find(|(n, _)| n == r)
            .map(|(_, i)| out[*i].offset)
            .unwrap_or(offset),
        Some(_) => 0,
        None => offset,
    };
    let mut occurs = 1u32;
    let mut notes = vec![];
    let mut index_names = vec![];
    for o in it.occurs.iter().chain(it.inner_occurs.iter()) {
        occurs = occurs.saturating_mul(o.max.max(1));
        note_occurs(o, &mut notes);
        index_names.extend(o.indexed_by.iter().cloned());
    }
    if it.synchronized {
        notes.push("SYNCHRONIZED: alignment slack is not counted".into());
    }
    out.push(Laid {
        level: it.level,
        name: it.name.clone(),
        pos: it.pos,
        kind,
        parent,
        record,
        offset,
        size: 0,
        occurs,
        usage: usage.clone(),
        redefines: it.redefines.clone(),
        unknown: false,
        notes,
        index_names,
        picture: it.picture.clone(),
        sign: it.sign.clone(),
        occurs_clauses: it.occurs.iter().chain(it.inner_occurs.iter()).cloned().collect(),
        dims: parent.map(|p| out[p].dims).unwrap_or(0) + it.occurs.iter().count() as u32 + it.inner_occurs.len() as u32,
        variable: it.occurs.iter().chain(it.inner_occurs.iter()).any(|o| o.depending_on.is_some()),
    });
    match kind {
        Kind::Elementary => {
            let (size, unknown, note) = elementary_size(it.picture.as_ref(), usage.as_ref(), it.sign.as_ref().is_some_and(|s| s.separate), bin);
            out[idx].size = size;
            out[idx].unknown = unknown;
            if let Some(n) = note {
                out[idx].notes.push(n);
            }
            if float_edited(it.picture.as_ref()) {
                out[idx].notes.push(format!(
                    "GnuCOBOL 3.1 gives a floating-point edited item one byte less than its PICTURE ({} here)",
                    size.saturating_sub(1)
                ));
            }
            for c in &it.children {
                let mut sib = vec![];
                place(c, Some(idx), Some(record), offset, usage.as_ref(), bin, out, &mut sib);
            }
        }
        Kind::Group => {
            let mut cur = offset;
            let mut end = offset;
            let mut sib: Vec<(String, usize)> = vec![];
            for c in &it.children {
                if matches!(c.level, 66 | 88) {
                    let mut s2 = vec![];
                    place(c, Some(idx), Some(record), offset, usage.as_ref(), bin, out, &mut s2);
                    continue;
                }
                let ci = place(c, Some(idx), Some(record), cur, usage.as_ref(), bin, out, &mut sib);
                let c_end = out[ci].offset + out[ci].total();
                if c.redefines.is_none() {
                    cur = c_end.max(cur);
                }
                end = end.max(c_end).max(cur);
                if out[ci].unknown {
                    out[idx].unknown = true;
                }
                if out[ci].variable {
                    out[idx].variable = true;
                }
                if let Some(n) = &c.name {
                    sib.push((n.clone(), ci));
                }
            }
            out[idx].size = end - offset;
        }
        Kind::Condition | Kind::Constant => {
            if let Some(p) = parent {
                out[idx].offset = out[p].offset;
                out[idx].size = out[p].size;
            }
        }
        Kind::Renames => {}
    }
    if let Some(n) = &it.name {
        siblings.push((n.clone(), idx));
    }
    idx
}

/// A floating-point edited PICTURE (`+9.9(8)E+99`).
pub fn float_edited(p: Option<&Picture>) -> bool {
    p.is_some_and(|p| p.category == PicCategory::NumericEdited && p.expanded.contains('E'))
}

fn note_occurs(o: &Occurs, notes: &mut Vec<String>) {
    if let Some(d) = &o.depending_on {
        notes.push(format!(
            "OCCURS {} TO {} DEPENDING ON {}: sizes and later offsets use the maximum",
            o.min, o.max, d.name
        ));
    }
}

/// (bytes, unknown?, note)
pub fn elementary_size(
    pic: Option<&Picture>,
    usage: Option<&Usage>,
    sign_separate: bool,
    bin: BinarySize,
) -> (u32, bool, Option<String>) {
    let digits = pic.map(|p| p.digits).unwrap_or(0);
    let signed = pic.is_some_and(|p| p.signed);
    let national = pic.is_some_and(|p| matches!(p.category, PicCategory::National | PicCategory::NationalEdited));
    let display = |p: &Picture| {
        let mut n = p.size;
        if national {
            n *= 2;
        }
        // S takes no storage unless SIGN ... SEPARATE gives it a byte
        if sign_separate && p.signed {
            n += 1;
        }
        n
    };
    match usage {
        None | Some(Usage::Display) => match pic {
            Some(p) => (display(p), false, None),
            None => (0, true, Some("no PICTURE".into())),
        },
        Some(Usage::Binary) => (bin.bytes(digits, signed), pic.is_none(), None),
        Some(Usage::NativeBinary { word }) => {
            // COMP-X on an alphanumeric picture: one byte per X
            if pic.is_some_and(|p| matches!(p.category, PicCategory::Alphanumeric)) {
                (pic.map(|p| p.size).unwrap_or(0), false, None)
            } else if word.contains('X') || word.contains('N') {
                (BinarySize::B1to8.bytes(digits, signed), pic.is_none(), None)
            } else {
                (bin.bytes(digits, signed), pic.is_none(), None)
            }
        }
        Some(Usage::Packed) => (digits / 2 + 1, pic.is_none(), None),
        Some(Usage::PackedUnsigned) => ((digits + 1) / 2, pic.is_none(), None),
        Some(Usage::Float { word }) => match float_size(word) {
            Some(n) => (n, false, None),
            None => (0, true, Some(format!("unknown float usage {word}"))),
        },
        Some(Usage::FixedBinary { word, .. }) => match fixed_binary_size(word) {
            Some(n) => (n, false, None),
            None => (0, true, Some(format!("unknown binary usage {word}"))),
        },
        Some(Usage::Index) => (4, false, None),
        Some(Usage::Pointer { .. }) => (8, false, Some("a pointer is 8 bytes on a 64-bit platform".into())),
        Some(Usage::National) => match pic {
            Some(p) => (p.size * 2, false, None),
            None => (0, true, Some("no PICTURE".into())),
        },
        Some(Usage::Other { word }) => match pic {
            Some(p) => (display(p), true, Some(format!("USAGE {word} is not modelled; sized as DISPLAY"))),
            None => (0, true, Some(format!("USAGE {word} is not modelled"))),
        },
    }
}

fn float_size(word: &str) -> Option<u32> {
    let w = word.to_ascii_uppercase();
    Some(match w.as_str() {
        "COMP-1" | "COMPUTATIONAL-1" | "FLOAT-SHORT" | "FLOAT-BINARY-32" | "FLOAT" => 4,
        "COMP-2" | "COMPUTATIONAL-2" | "FLOAT-LONG" | "FLOAT-BINARY-64" | "FLOAT-DECIMAL-16" => 8,
        "FLOAT-EXTENDED" | "FLOAT-BINARY-128" | "FLOAT-DECIMAL-34" => 16,
        _ => return None,
    })
}

fn fixed_binary_size(word: &str) -> Option<u32> {
    let w = word.to_ascii_uppercase();
    let w = w.trim_end_matches(" SIGNED").trim_end_matches(" UNSIGNED");
    Some(match w {
        "BINARY-CHAR" => 1,
        "BINARY-SHORT" => 2,
        "BINARY-LONG" | "BINARY-INT" => 4,
        "BINARY-DOUBLE" | "BINARY-LONG-LONG" | "BINARY-C-LONG" => 8,
        _ => return None,
    })
}

fn resolve_renames(items: &[DataItem], out: &mut [Laid]) {
    // level 66 entries name a range of the record they follow
    let mut flat = vec![];
    fn walk<'a>(its: &'a [DataItem], v: &mut Vec<&'a DataItem>) {
        for it in its {
            v.push(it);
            walk(&it.children, v);
        }
    }
    walk(items, &mut flat);
    for (i, it) in flat.iter().enumerate() {
        let Some((from, thru)) = &it.renames else { continue };
        let rec = out[i].record;
        let find = |name: &str, out: &[Laid]| {
            out.iter()
                .enumerate()
                .find(|(_, l)| l.record == rec && l.name.as_deref() == Some(name))
                .map(|(j, _)| j)
        };
        let Some(a) = find(&from.name, out) else {
            out[i].unknown = true;
            continue;
        };
        let start = out[a].offset;
        let end = match thru.as_ref().and_then(|t| find(&t.name, out)) {
            Some(b) => out[b].offset + out[b].total(),
            None => out[a].offset + out[a].total(),
        };
        out[i].offset = start;
        out[i].size = end.saturating_sub(start);
    }
}

/// A readable USAGE name.
pub fn usage_name(u: Option<&Usage>) -> String {
    match u {
        None | Some(Usage::Display) => "DISPLAY".into(),
        Some(Usage::Binary) => "BINARY".into(),
        Some(Usage::NativeBinary { word }) => word.clone(),
        Some(Usage::Packed) => "COMP-3".into(),
        Some(Usage::PackedUnsigned) => "COMP-6".into(),
        Some(Usage::Float { word }) => word.clone(),
        Some(Usage::FixedBinary { word, .. }) => word.clone(),
        Some(Usage::Index) => "INDEX".into(),
        Some(Usage::Pointer { word }) => word.clone(),
        Some(Usage::National) => "NATIONAL".into(),
        Some(Usage::Other { word }) => word.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::BinarySize::*;

    #[test]
    fn binary_sizes() {
        let t = |b: super::BinarySize, s: bool| (1..=18).map(|d| b.bytes(d, s)).collect::<Vec<_>>();
        assert_eq!(t(B1248, false), [1, 1, 2, 2, 4, 4, 4, 4, 4, 8, 8, 8, 8, 8, 8, 8, 8, 8]);
        assert_eq!(t(B248, true), [2, 2, 2, 2, 4, 4, 4, 4, 4, 8, 8, 8, 8, 8, 8, 8, 8, 8]);
        // GnuCOBOL's binary-size 1--8 (checked against cobc -std=mf)
        assert_eq!(t(B1to8, false), [1, 1, 2, 2, 3, 3, 3, 4, 4, 5, 5, 5, 6, 6, 7, 7, 8, 8]);
        assert_eq!(t(B1to8, true), [1, 1, 2, 2, 3, 3, 4, 4, 4, 5, 5, 6, 6, 6, 7, 7, 8, 8]);
    }
}
