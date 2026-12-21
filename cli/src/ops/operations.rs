use exact_op::{Outcome, Request};
use serde_json::{json, Value};

use crate::spec::OpSpec;
use crate::table::{BUDGET, GLOBAL_FLAGS, HOSTS, OPERATIONS};

/// Both `help` and `ops` accept a single verb or describe the whole table.
pub(super) fn describe(
    request: &Request,
    render: impl FnOnce(Option<&OpSpec>) -> Outcome,
) -> Outcome {
    let Some(verb) = request.target.as_deref() else {
        return render(None);
    };
    if let Some(op) = crate::operation(verb) {
        return render(Some(op));
    }
    let (line, at) = super::target_at(request);
    let finding = crate::parse::unknown_verb(&crate::grammar(), &line, at);
    Outcome::refused(vec![finding])
}

/// A row as data, with its schemas.
pub fn row(op: &OpSpec) -> Value {
    json!({
        "verb": op.verb,
        "summary": op.summary,
        "description": op.description,
        "hosts": op.hosts,
        "engine": op.engine,
        "target": op.target,
        "flags": op.flags,
        "args": op.args.iter().map(|a| json!({ "name": a.name, "type": a.kind.word(), "required": a.required, "help": a.help })).collect::<Vec<_>>(),
        "side_effects": op.side_effects.iter().map(|s| s.word()).collect::<Vec<_>>(),
        "progress": op.progress.word(),
        "cancellation": op.cancellation.word(),
        "refusals": op.refusals.iter().map(|id| id.name).collect::<Vec<_>>(),
        "input_schema": crate::schema::input(op),
        "output_schema": crate::schema::output(op),
    })
}

/// One line per operation: its verb, hosts and summary.
fn table_text(rows: &[OpSpec]) -> String {
    let width = rows.iter().map(|o| o.verb.len()).max().unwrap_or(4).max(4);
    let mut out = String::new();
    for op in rows {
        let hosts = if op.hosts.is_empty() {
            ["-", "engine"][op.engine as usize].to_string()
        } else {
            op.hosts.join(",")
        };
        out.push_str(&format!(
            "{:<width$}  {hosts:<8}  {}\n",
            op.verb, op.summary
        ));
    }
    out.push_str("\n`exact help <verb>` or `exact ops --json` gives each row whole.\n");
    out
}

pub fn run(request: &Request) -> Outcome {
    describe(request, |op| {
        let rows = op.map_or(OPERATIONS, std::slice::from_ref);
        let result = json!({
            "hosts": HOSTS,
            "flags": GLOBAL_FLAGS,
            "refusals": crate::help::parser_refusals(),
            "budget": BUDGET,
            "operations": rows.iter().map(row).collect::<Vec<_>>(),
        });
        Outcome::new(result, table_text(rows))
    })
}
