//! `exact fix`: applies the machine-applicable edits of a file of records.
//!
//! The run is refused whole only when there is nothing to enumerate: the
//! records file cannot be read as records. Otherwise every edit of every
//! record, consequences included, becomes an item ([`model`]); each file is
//! decided on its own, its items together ([`file`]); and the result is
//! derived from the items and the records.

mod file;
mod model;
mod replace;

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

use exact_diag::{ids, Action, Applicability, Diagnostic, Range};
use exact_op::{every, Outcome as Envelope, Request};
use serde_json::Value;

use model::{File, Item, Outcome, Reason};

const NOTHING_CHANGED: &str = "No file was changed.";

/// The records of an envelope or of an array, and the command that produced
/// them when an envelope's receipt says.
struct Records {
    records: Vec<Diagnostic>,
    producer: Option<Vec<String>>,
}

fn malformed(path: &str, message: String, range: Option<Range>) -> Diagnostic {
    let d = Diagnostic::new(ids::FIX_RECORDS_MALFORMED, message)
        .lost(NOTHING_CHANGED)
        .expected(
            "a result envelope from `exact <verb> --json`, or a JSON array of diagnostic records",
        )
        .fix(super::help::step("fix", "See what `fix` reads"));
    match range {
        Some(range) => d.range(range),
        None => d.actual(format!("`{path}`")),
    }
}

fn parse_records(path: &str, bytes: &[u8]) -> Result<Records, Box<Diagnostic>> {
    let value: Value = serde_json::from_slice(bytes).map_err(|e| {
        let text = String::from_utf8_lossy(bytes);
        let offset = text
            .split_inclusive('\n')
            .take(e.line().saturating_sub(1))
            .map(str::len)
            .sum::<usize>()
            + e.column().saturating_sub(1);
        let offset = offset.min(text.len());
        let range = Range::in_text(path, &text, offset, offset);
        // The range carries the position; serde's message ends with its own.
        let message = e.to_string();
        let message = message
            .rsplit_once(" at line ")
            .map_or(message.as_str(), |(m, _)| m);
        Box::new(malformed(
            path,
            format!("`{path}` is not JSON: {message}"),
            Some(range),
        ))
    })?;
    let invalid = |message| Box::new(malformed(path, message, None));
    let (items, producer) = match value {
        Value::Array(items) => (items, None),
        Value::Object(mut envelope) => {
            let Some(Value::Array(items)) = envelope.remove("findings") else {
                return Err(invalid(format!("`{path}` is an object without `findings`")));
            };
            let argv = envelope
                .get_mut("receipt")
                .and_then(|r| r.get_mut("argv"))
                .map(Value::take);
            (items, argv.and_then(|a| serde_json::from_value(a).ok()))
        }
        _ => {
            return Err(invalid(format!(
                "`{path}` is neither an envelope nor an array"
            )))
        }
    };
    let mut records = Vec::new();
    for (i, item) in items.into_iter().enumerate() {
        let record = serde_json::from_value(item)
            .map_err(|e| invalid(format!("record {i} of `{path}` is not a record: {e}")))?;
        records.push(record);
    }
    Ok(Records { records, producer })
}

fn read_bytes(reader: impl Read) -> Result<Vec<u8>, String> {
    const LIMIT: usize = 16 * 1024 * 1024;
    let mut buf = Vec::new();
    reader
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| file::io_detail(&e))?;
    if buf.len() > LIMIT {
        return Err(format!("input exceeds {LIMIT} byte limit"));
    }
    Ok(buf)
}

/// Reads the records file (or stdin when `path == "-"`), or refuses the run with the reason.
fn read_records(request: &Request, path: &str) -> Result<Records, Box<Diagnostic>> {
    let bytes = if path == "-" {
        read_bytes(std::io::stdin())
    } else {
        std::fs::File::open(request.cwd.join(path))
            .map_err(|e| file::io_detail(&e))
            .and_then(read_bytes)
    }
    .map_err(|detail| {
        let (line, at) = super::target_at(request);
        let message = match path {
            "-" => "cannot read stdin".into(),
            _ => format!("cannot read `{path}`"),
        };
        Box::new(malformed(path, message, Some(line.token(at))).actual(detail))
    })?;
    parse_records(path, &bytes)
}

/// What a path names: the file it resolves to, or, when it resolves to
/// nothing, the path without `.` parts.
fn identity(cwd: &Path, written: &str) -> PathBuf {
    let joined = cwd.join(written);
    std::fs::canonicalize(&joined).unwrap_or_else(|_| joined.components().collect())
}

/// Visit records depth first, then their fixes and each fix's files. Resolve
/// each spelling once before writing any file. Decide each file at its first
/// machine-applicable edit and skip the edits that need a reader.
fn decide<'a>(records: &[&'a Diagnostic], cwd: &Path, dry_run: bool) -> Vec<Item<'a>> {
    let mut edits = Vec::new();
    let mut paths = BTreeMap::new();
    for (record, d) in records.iter().enumerate() {
        for fix in &d.fixes {
            let Action::Edit { files } = &fix.action else {
                continue;
            };
            for edit in files {
                paths
                    .entry(&edit.file)
                    .or_insert_with(|| identity(cwd, &edit.file));
                edits.push((record, fix, edit));
            }
        }
    }

    let mut groups: BTreeMap<_, (Vec<_>, Option<Outcome>)> = BTreeMap::new();
    for &(_, fix, edit) in &edits {
        if fix.applicability == Applicability::MachineApplicable {
            let (batch, _) = groups.entry(&paths[&edit.file]).or_default();
            batch.push(edit);
        }
    }
    edits
        .into_iter()
        .map(|(record, fix, edit)| {
            let path = &paths[&edit.file];
            let outcome = if fix.applicability == Applicability::MachineApplicable {
                let (batch, decision) = groups.get_mut(path).expect("grouped above");
                decision
                    .get_or_insert_with(|| file::decide(path, batch, dry_run))
                    .clone()
            } else {
                Outcome::Skipped(Reason {
                    id: ids::FIX_NOT_MACHINE_APPLICABLE,
                    detail: fix.applicability.describe().to_string(),
                })
            };
            Item {
                record,
                fix,
                edit,
                file: File {
                    written: edit.file.clone(),
                    identity: path.clone(),
                },
                outcome,
            }
        })
        .collect()
}

pub fn run(request: &Request) -> Envelope {
    let path = request
        .target
        .as_deref()
        .expect("the row requires a target");
    let dry_run = request.flag("dry-run");
    let Records { records, producer } = match read_records(request, path) {
        Ok(records) => records,
        Err(d) => return Envelope::refused(vec![*d]),
    };
    let records: Vec<&Diagnostic> = records.iter().flat_map(every).collect();
    let items = decide(&records, &request.cwd, dry_run);
    let rows = model::rows(&items);
    Envelope {
        result: model::result(&items, &rows, &records, dry_run),
        text: model::text(&items, &rows),
        findings: model::findings(&items, &rows, &records, &producer),
        next: model::next(&records),
        artifacts: model::artifacts(&rows),
    }
}
