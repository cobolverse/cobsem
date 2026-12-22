// SPDX-License-Identifier: MIT
//! cobsem in the browser, with no bindings generator: plain `extern "C"`
//! functions over linear memory. JavaScript calls `cs_alloc(n)`, writes a UTF-8
//! JSON request there, calls `cs_run(ptr, n)`, and reads `cs_out_len()` bytes
//! of JSON from `cs_out_ptr()`.
//!
//! Request: `{"main": "PAYROLL.cbl", "old": {"PAYROLL.cbl": "...", "EMPREC.cpy": "..."},
//!            "new": {...}, "binary_size": "1-2-4-8"}`
//! Reply:   `{"report": {...}, "verdict": "...", "text": "...", "problems": [...],
//!            "records": [...]}`

use std::collections::BTreeMap;

use cobfront::{CopyLoader, Extensions};
use cobsem::layout::BinarySize;
use cobsem::model::Model;
use cobsem::tree::problems;
use cobsem::{data::record_maps, diff, load_source, Loaded, Options};
use serde_json::{json, Value};

static mut OUT: Vec<u8> = Vec::new();

#[no_mangle]
pub extern "C" fn cs_alloc(n: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(n.max(1));
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[no_mangle]
pub extern "C" fn cs_out_ptr() -> *const u8 {
    unsafe { (*std::ptr::addr_of!(OUT)).as_ptr() }
}

#[no_mangle]
pub extern "C" fn cs_out_len() -> usize {
    unsafe { (*std::ptr::addr_of!(OUT)).len() }
}

/// # Safety
/// `p` must come from `cs_alloc(n)` with `n` bytes written; this frees it.
#[no_mangle]
pub unsafe extern "C" fn cs_run(p: *mut u8, n: usize) {
    let bytes = Vec::from_raw_parts(p, n, n.max(1));
    let reply = match serde_json::from_slice::<Value>(&bytes) {
        Ok(req) => run(&req),
        Err(e) => json!({ "problems": [format!("bad request: {e}")] }),
    };
    *std::ptr::addr_of_mut!(OUT) = serde_json::to_vec(&reply).unwrap_or_default();
}

/// The files of one side; COPY finds them by name, with or without an extension.
struct Side(BTreeMap<String, String>);

impl CopyLoader for Side {
    fn load(&mut self, name: &str, _library: Option<&str>, _from: &str) -> Result<(String, Vec<u8>), String> {
        let stem = |s: &str| s.rsplit_once('.').map(|x| x.0).unwrap_or(s).to_ascii_uppercase();
        self.0
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .or_else(|| self.0.iter().find(|(k, _)| stem(k) == stem(name)))
            .map(|(k, v)| (k.clone(), v.clone().into_bytes()))
            .ok_or_else(|| "the files on this side".to_string())
    }
}

fn run(req: &Value) -> Value {
    let main = req["main"].as_str().unwrap_or("PROGRAM.cbl");
    let opts = Options { binary_size: req["binary_size"].as_str().and_then(BinarySize::parse).unwrap_or_default() };
    let load = |side: &str| -> Loaded {
        let files: BTreeMap<String, String> = req[side].as_object().map(|m| m.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string())).collect()).unwrap_or_default();
        let text = files.get(main).cloned().unwrap_or_default();
        load_source(&text, main, &mut Side(files), &Extensions::none())
    };
    let (old, new) = (load("old"), load("new"));
    let bad: Vec<Value> = [("old", &old), ("new", &new)].iter().flat_map(|(side, l)| problems(l).into_iter().map(move |p| json!({ "side": side, "message": p }))).collect();
    if !bad.is_empty() {
        return json!({ "problems": bad });
    }
    let report = diff(&old, &new, &opts);
    let mut records = vec![];
    for n in &new.parsed.unit.programs {
        if let Some(o) = old.parsed.unit.programs.iter().find(|o| o.name == n.name) {
            records.extend(record_maps(&Model::new(o, opts.binary_size, None), &Model::new(n, opts.binary_size, None)));
        }
    }
    json!({ "verdict": report.verdict(), "text": report.text(true, false), "report": report, "records": records, "problems": [] })
}
