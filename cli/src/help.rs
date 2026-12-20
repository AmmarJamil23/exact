//! `--help` at every level, rendered from the rows of the operation table.

use crate::spec::OpSpec;
use crate::table::{GLOBAL_FLAGS, GLOBAL_REFUSALS, HOSTS, OPERATIONS};

fn push_all(out: &mut String, parts: &[&str]) {
    parts.iter().for_each(|s| out.push_str(s));
}

fn push_spaces(out: &mut String, mut n: usize) {
    while n > 0 {
        let take = n.min(32);
        out.push_str(&"                                "[..take]);
        n -= take;
    }
}

fn push_joined(out: &mut String, prefix: &str, items: impl Iterator<Item = &'static str>) {
    for (i, item) in items.enumerate() {
        push_all(out, &[if i > 0 { ", " } else { "" }, prefix, item]);
    }
}

fn flag_lines(out: &mut String, flags: &[crate::spec::FlagSpec]) {
    let width = flags.iter().map(|f| f.name.len()).max().unwrap_or(0);
    for f in flags {
        push_all(out, &["  --", f.name]);
        push_spaces(out, width - f.name.len() + 2);
        push_all(out, &[f.help, "\n"]);
    }
}

/// `exact help`.
pub fn top() -> String {
    let width = OPERATIONS.iter().map(|o| o.verb.len()).max().unwrap_or(0);
    let mut out = String::with_capacity(OPERATIONS.len() * 72 + 640);
    out.push_str("exact: Exact's one command.\n\nUsage: exact <verb> [host] [target] [--flag]...\n\nVerbs:\n");
    for op in OPERATIONS {
        push_all(&mut out, &["  ", op.verb]);
        push_spaces(&mut out, width - op.verb.len() + 2);
        push_all(&mut out, &[op.summary, "\n"]);
    }
    out.push_str("\nHosts: ");
    push_joined(&mut out, "", HOSTS.iter().copied());
    out.push_str(". Each verb's help names the hosts it runs on.\n\nFlags, for every verb:\n");
    flag_lines(&mut out, GLOBAL_FLAGS);
    out.push_str(
        "\nExit codes: 0 pass, 1 findings, 2 usage, 3 environment, 4 internal error.\n\
         `exact help <verb>` describes a verb; `exact ops` prints the table with its schemas.\n",
    );
    out
}

/// `exact help <verb>`.
pub fn verb(op: &OpSpec) -> String {
    let cap = op.description.len() + op.summary.len() + (op.args.len() + op.flags.len()) * 64 + 384;
    let mut out = String::with_capacity(cap);
    push_all(
        &mut out,
        &["exact ", op.verb, ": ", op.summary, "\n\nUsage: "],
    );
    op.usage_into(&mut out);
    push_all(&mut out, &["\n\n", op.description, "\n\nHosts: "]);
    match (op.hosts.is_empty(), op.engine, op.without_host) {
        (true, false, _) => out.push_str("none; it takes no host.\n"),
        (true, true, _) => out.push_str("the session's engine.\n"),
        (false, false, Some(action)) => {
            push_joined(&mut out, "", op.hosts.iter().copied());
            push_all(&mut out, &["; optional (with none, ", action, ").\n"]);
        }
        (false, engine, _) => {
            let none = [" it needs one", " or none, for the session's engine"][engine as usize];
            push_joined(&mut out, "", op.hosts.iter().copied());
            push_all(&mut out, &[";", none, ".\n"]);
        }
    }
    match &op.target {
        Some(t) => {
            let need = if t.required { "required" } else { "optional" };
            push_all(
                &mut out,
                &["Target: <", t.name, ">, ", need, ". ", t.help, "\n"],
            );
        }
        None => out.push_str("Target: none.\n"),
    }
    if !op.args.is_empty() {
        out.push_str("Arguments:\n");
        for a in op.args {
            let need = if a.required { "required" } else { "optional" };
            let head = if a.positional { "  <" } else { "  --" };
            push_all(&mut out, &[head, a.name]);
            if !a.positional {
                push_all(&mut out, &[" <", a.kind.word()]);
            }
            push_all(&mut out, &[">  ", need, ". ", a.help, "\n"]);
        }
    }
    if !op.flags.is_empty() {
        out.push_str("Flags:\n");
        flag_lines(&mut out, op.flags);
    }
    out.push_str("Global flags: ");
    push_joined(&mut out, "--", GLOBAL_FLAGS.iter().map(|f| f.name));
    out.push_str(".\nSide effects: ");
    if op.side_effects.is_empty() {
        out.push_str("none");
    } else {
        push_joined(&mut out, "", op.side_effects.iter().map(|s| s.word()));
    }
    let (prog, cancel) = (op.progress.word(), op.cancellation.word());
    push_all(
        &mut out,
        &[
            ".\nProgress: ",
            prog,
            ". Cancellation: ",
            cancel,
            ".\nRefusals: ",
        ],
    );
    if !op.refusals.is_empty() {
        push_joined(&mut out, "", op.refusals.iter().map(|id| id.name));
        out.push_str(", and ");
    }
    out.push_str("the parser's.\n`exact explain <id>` explains a refusal.\n");
    out
}

/// The parser's refusals, which every verb can return.
pub fn parser_refusals() -> Vec<&'static str> {
    GLOBAL_REFUSALS.iter().map(|id| id.name).collect()
}

/// The bytes of `exact help` and every `exact help <verb>`, counted
/// against the table's budget (P17).
pub fn total_bytes() -> usize {
    top().len() + OPERATIONS.iter().map(|op| verb(op).len()).sum::<usize>()
}
