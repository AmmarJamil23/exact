//! Compiler admission for state waits; the engine evaluates the resulting bytecode.
use crate::api::Until;
use contract_syntax::{BinOp, Expr, Lexer, TokenKind};
use std::path::Path;

pub fn compile(app: &Path, expression: &str) -> Result<Until, String> {
    compile_checked(app, expression, true)
}

fn compile_checked(app: &Path, expression: &str, boolean: bool) -> Result<Until, String> {
    let path = app.join("app.contract");
    let source = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
    // Parse the one expression first, so it cannot introduce declarations.
    let probe =
        format!("component Probe\n  derive observation = {expression}\n  view\n    text \"\"\n");
    let file = contract_syntax::parse(&probe).map_err(|e| e.to_string())?;
    let root = &file.components[0];
    if root.derives.len() != 1 || !root.states.is_empty() || root.view.len() != 1 {
        return Err("give one Contract expression".into());
    }
    let mut expressions = vec![expression.to_string()];
    if let Expr::Binary(
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge,
        left,
        right,
        _,
    ) = &root.derives[0].expr
    {
        if expression.trim().contains('\n') {
            return Err("give a single-line state expression".into());
        }
        for operand in [left, right] {
            let (first, last) = file
                .names
                .expression(operand)
                .ok_or("compiler comparison has no operand range")?;
            expressions.push(probe[crate::edit::byte_range(&probe, first, last)].to_owned());
        }
    }
    let parsed = contract_syntax::parse(&source).map_err(|e| e.to_string())?;
    // Put the observations beside the root's first member. The next declaration
    // may be a type or style, and the root chooses its own indentation.
    let root = parsed.components.first().ok_or("no root component")?;
    let tokens = Lexer::tokenize(&source, 1).map_err(|e| e.message)?;
    let member = tokens
        .windows(2)
        .find(|w| w[0].span.line > root.span.line && w[0].kind == TokenKind::Indent)
        .ok_or("no root component body")?[1]
        .span;
    let indent = " ".repeat(member.col as usize - 1);
    let offset = source
        .split_inclusive('\n')
        .take(member.line as usize - 1)
        .map(str::len)
        .sum::<usize>();
    let mut names = vec![];
    let mut declarations = String::new();
    for (i, expr) in expressions.iter().enumerate() {
        let name = format!("sessionWaitObservation{i}");
        if source.contains(&name) {
            return Err(format!("reserved observation name `{name}`; rename it"));
        }
        declarations += &format!("{indent}derive {name} = {expr}\n");
        names.push(name);
    }
    let augmented = format!("{}{}{}", &source[..offset], declarations, &source[offset..]);
    let plan = contract::compile_path_source(&path, &augmented).map_err(|e| e.to_string())?;
    let derive = plan
        .derives
        .iter()
        .find(|d| plan.str(d.name) == names[0])
        .ok_or("compiler omitted the state expression")?;
    let kind = plan.type_(derive.ty).kind;
    if boolean && kind != exact_plan::TypeKind::Bool {
        return Err(format!(
            "state expression `{expression}` must be boolean; has {}",
            format!("{kind:?}").to_lowercase()
        ));
    }
    let schema = exact_plan_observe::state_schema(&plan)?;
    let plan = plan.encode();
    let paths = crate::observed::paths(&plan, &names)?;
    Ok(Until::State {
        expression: expression.into(),
        read: exact_session_host::StateRead { paths, schema },
        plan,
        names,
    })
}

/// Whether the expression holds over a host's (or the session engine's) answer for its
/// paths: what satisfied it, or the last value seen.
pub fn evaluate(until: &Until, answer: Result<Vec<String>, String>) -> Result<String, String> {
    let Until::State { expression, .. } = until else {
        return Err("not a state wait".into());
    };
    observation(expression, values(until, answer)?)
}

/// The expression and its operands evaluated over an answer; a refusal names its cause.
pub fn values(until: &Until, answer: Result<Vec<String>, String>) -> Result<Vec<String>, String> {
    let Until::State {
        expression,
        plan,
        names,
        read,
    } = until
    else {
        return Err("not a state wait".into());
    };
    answer
        .and_then(|values| crate::observed::observed(plan, names, &read.paths, &values))
        .map_err(|e| format!("state expression `{expression}`: {e}"))
}

pub fn observation(expression: &str, values: Vec<String>) -> Result<String, String> {
    let value = values
        .first()
        .ok_or_else(|| format!("`{expression}` has no last value"))?;
    let mut seen = format!("`{expression}` = {value}");
    if values.len() == 3 {
        seen += &format!("; left = {}; right = {}", values[1], values[2]);
    }
    match value.as_str() {
        "true" => Ok(seen),
        _ => Err(seen),
    }
}

pub fn presented(
    engine: u64,
    applied: u64,
    presented: u64,
    wanted: u64,
    hostless: bool,
) -> Result<String, String> {
    let mut seen = format!(
        "revisions engine {engine} applied {applied} presented {presented}; wanted {wanted}"
    );
    if hostless {
        seen += "; presented equals applied on the session's engine";
    }
    if presented >= wanted {
        Ok(seen)
    } else {
        Err(seen)
    }
}

#[cfg(test)]
#[path = "condition_tests.rs"]
mod tests;
