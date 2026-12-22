// SPDX-License-Identifier: MIT
//! cobsem: a semantic diff for COBOL.
//!
//! ```text
//! old, new --load--> Parsed --model--> items laid out, references resolved
//!   --data--> which item became which, and what that did to every record
//!   --canon--> statements with formatting, renames and spelling taken out
//!   --procedure--> which statements changed --report--> text, Markdown, JSON
//! ```
pub mod canon;
pub mod data;
pub mod diff;
#[allow(clippy::all)] // cobls's file, kept as it is
#[rustfmt::skip]
pub mod layout;
pub mod load;
pub mod model;
pub mod procedure;
pub mod report;
pub mod tree;

pub use diff::{diff, Options};
pub use load::{load_file, load_source, Loaded};
pub use report::{Change, Impact, Report};
