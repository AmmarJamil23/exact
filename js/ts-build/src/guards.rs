//! Native bundle inputs only. A global esbuild define would also erase live reads.
use oxc_allocator::Allocator;
use oxc_ast::{
    ast::{BinaryExpression, BinaryOperator, Expression, IdentifierReference, UnaryOperator},
    AstKind,
};
use oxc_parser::Parser;
use oxc_semantic::SemanticBuilder;
use oxc_span::SourceType;
use std::{fs, path::PathBuf};

// The snapshot scanner also uses this to skip scope analysis on unrelated files.
pub(super) fn candidate<'a>(cmp: &'a BinaryExpression<'a>) -> Option<&'a IdentifierReference<'a>> {
    if !cmp.operator.is_equality() {
        return None;
    }
    let (op, lit) = match (
        cmp.left.without_parentheses(),
        cmp.right.without_parentheses(),
    ) {
        (Expression::UnaryExpression(op), Expression::StringLiteral(lit))
        | (Expression::StringLiteral(lit), Expression::UnaryExpression(op)) => (op, lit),
        _ => return None,
    };
    let Expression::Identifier(id) = op.argument.without_parentheses() else {
        return None;
    };
    let name = id.name.as_str();
    (op.operator == UnaryOperator::Typeof
        && lit.value == "undefined"
        && (exact_js_prelude::FORBIDDEN_GLOBALS.contains(&name)
            || exact_js_api::execution_mode::STATELESS_ABSENT.contains(&name)))
    .then_some(id)
}

pub(super) fn fold(inputs: &[(PathBuf, SourceType)]) -> std::io::Result<()> {
    for (path, ty) in inputs {
        let text = fs::read_to_string(path)?;
        if let Some(folded) = rewrite(&text, *ty) {
            fs::write(path, folded)?;
        }
    }
    Ok(())
}

fn rewrite(text: &str, ty: SourceType) -> Option<String> {
    let arena = Allocator::default();
    let parsed = Parser::new(&arena, text, ty).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let built = SemanticBuilder::new()
        .with_build_nodes(true)
        .with_check_syntax_error(true)
        .build(&parsed.program);
    if !built.diagnostics.is_empty() {
        return None;
    }
    let scopes = built.semantic.scoping();
    let mut out = String::new();
    let mut end = 0;
    for node in built.semantic.nodes().iter() {
        let test = match node.kind() {
            AstKind::IfStatement(stmt) => &stmt.test,
            AstKind::ConditionalExpression(expr) => &expr.test,
            AstKind::LogicalExpression(expr) if !expr.operator.is_coalesce() => &expr.left,
            _ => continue,
        };
        let Expression::BinaryExpression(cmp) = test.without_parentheses() else {
            continue;
        };
        let Some(id) = candidate(cmp) else {
            continue;
        };
        if built.semantic.is_reference_to_global_variable(id)
            && !scopes.scope_ancestors(node.scope_id()).any(|scope| {
                let flags = scopes.scope_flags(scope);
                flags.is_with() || flags.contains_direct_eval()
            })
        {
            // Keep line breaks and UTF-16 columns for esbuild's source map.
            // A leading ! also separates the constant from an adjacent return.
            out.push_str(&text[end..cmp.span.start as usize]);
            let equal = matches!(
                cmp.operator,
                BinaryOperator::Equality | BinaryOperator::StrictEquality
            );
            let mut literal = if equal { "!0" } else { "!1" }.chars();
            for c in cmp.span.source_text(text).chars() {
                match c {
                    '\n' | '\r' | '\u{2028}' | '\u{2029}' => out.push(c),
                    _ => out.extend((0..c.len_utf16()).map(|_| literal.next().unwrap_or(' '))),
                }
            }
            end = cmp.span.end as usize;
        }
    }
    (end != 0).then(|| {
        out.push_str(&text[end..]);
        out
    })
}

#[cfg(test)]
#[path = "guards_tests.rs"]
mod tests;
