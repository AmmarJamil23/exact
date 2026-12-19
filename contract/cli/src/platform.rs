//! Direct comparisons in a component's own view (LLP 1258.003 D4).
use crate::{CompileError, MODULE_TARGETS};
use contract_syntax::{inline, BinOp, Expr, File, Node, Span};
use std::collections::BTreeMap;

pub(crate) fn comparison(node: &Node) -> Option<(&str, &str, Span, bool)> {
    let Node::When { cond, .. } = node else {
        return None;
    };
    let Expr::Binary(op @ (BinOp::Eq | BinOp::Ne), a, b, _) = cond else {
        return None;
    };
    let (base, field, word, span) = match (&**a, &**b) {
        (Expr::Member(base, field, _), Expr::Str(word, span))
        | (Expr::Str(word, span), Expr::Member(base, field, _)) => (base, field, word, span),
        _ => return None,
    };
    let Expr::Ident(name, _) = &**base else {
        return None;
    };
    (field == "platform").then_some((name, word, *span, *op == BinOp::Eq))
}

type Sites = BTreeMap<Span, (&'static str, bool)>;

pub(crate) fn sites(file: &File) -> Result<Sites, CompileError> {
    let mut sites = BTreeMap::new();
    let source = exact_plan_analysis::page::SOURCE;
    if file.modules.iter().any(|m| m.name == source)
        || file.sources.iter().any(|s| s.name == source)
    {
        return Ok(sites);
    }
    for c in &file.components {
        for page in c
            .resources
            .iter()
            .filter(|r| r.source == source && inline::reads_device(r))
        {
            let mut pending = vec![c.view.as_slice()];
            while let Some(nodes) = pending.pop() {
                for node in nodes {
                    pending.extend(
                        node.scoped_child_lists()
                            .filter(|(list, binds)| !list.is_empty() && !binds.contains(&page.name))
                            .map(|(list, _)| list),
                    );
                    let Some((name, word, literal, equal)) = comparison(node) else {
                        continue;
                    };
                    if page.name != name {
                        continue;
                    }
                    let Some(&target) = MODULE_TARGETS.iter().find(|&&h| h == word) else {
                        return Err(contract_types::TypeError::new(
                            "type-page-platform",
                            format!(
                                "Unknown page platform {word:?}. Compare with one of {}.",
                                MODULE_TARGETS.join(", ")
                            ),
                            literal,
                        )
                        .into());
                    };
                    sites.insert(node.span(), (target, equal));
                }
            }
        }
    }
    Ok(sites)
}

pub(crate) fn select(file: &mut File, sites: &Sites, host: &str, roots: &mut Vec<String>) {
    let mut pending: Vec<_> = file.components.iter_mut().map(|c| &mut c.view).collect();
    while let Some(nodes) = pending.pop() {
        let mut todo = std::mem::take(nodes);
        todo.reverse();
        while let Some(node) = todo.pop() {
            match node {
                Node::When {
                    then,
                    otherwise,
                    span,
                    ..
                } if sites.contains_key(&span) => {
                    let (target, equal) = sites[&span];
                    let arm = if (target == host) == equal {
                        then
                    } else {
                        otherwise
                    };
                    todo.extend(arm.into_iter().rev());
                }
                other => nodes.push(other),
            }
        }
        for node in nodes {
            pending.extend(node.scoped_child_lists_mut().map(|(list, _)| list));
        }
    }
    inline::discard_unrendered_fills(file);
    if let Some(routes) = &file.routes {
        roots.extend(routes.rows.iter().filter_map(|r| r.component.clone()));
        for field in routes
            .fields
            .iter()
            .chain(routes.rows.iter().flat_map(|r| &r.fields))
        {
            if let Expr::Ident(name, _) = &field.value {
                roots.push(name.clone());
            }
        }
    }
}
