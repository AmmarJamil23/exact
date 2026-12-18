//! Shape literals take the declared default of each field they omit.

use crate::ast::{Expr, File, Node, Stmt};
use std::collections::BTreeMap;

pub(super) fn fill_shape_field_defaults(file: &mut File) {
    let Some(vn) = file.names.vnext() else {
        return;
    };
    if vn.field_defaults.is_empty() {
        return;
    }
    let defaults = vn.field_defaults.clone();
    let shapes: BTreeMap<String, Vec<String>> = file
        .shapes
        .iter()
        .map(|s| {
            (
                s.name.clone(),
                s.fields.iter().map(|f| f.name.clone()).collect(),
            )
        })
        .collect();
    for f in &mut file.fns {
        fill_defaults_in_expr(&mut f.body, &shapes, &defaults);
    }
    for c in &mut file.components {
        for s in &mut c.states {
            fill_defaults_in_expr(&mut s.expr, &shapes, &defaults);
        }
        for d in &mut c.derives {
            fill_defaults_in_expr(&mut d.expr, &shapes, &defaults);
        }
        for r in &mut c.resources {
            for a in &mut r.args {
                fill_defaults_in_expr(a, &shapes, &defaults);
            }
            if let Some(g) = &mut r.gate {
                fill_defaults_in_expr(g, &shapes, &defaults);
            }
        }
        for a in &mut c.actions {
            fill_defaults_in_stmts(&mut a.body, &shapes, &defaults);
        }
        fill_defaults_in_nodes(&mut c.view, &shapes, &defaults);
    }
}

fn fill_defaults_in_stmts(
    stmts: &mut [Stmt],
    shapes: &BTreeMap<String, Vec<String>>,
    defaults: &BTreeMap<(String, String), Expr>,
) {
    for stmt in stmts {
        match stmt {
            Stmt::Assign { expr, .. } | Stmt::Let { expr, .. } => {
                fill_defaults_in_expr(expr, shapes, defaults);
            }
            Stmt::Send { args, .. } | Stmt::Call { args, .. } | Stmt::Command { args, .. } => {
                for a in args {
                    fill_defaults_in_expr(a, shapes, defaults);
                }
            }
            Stmt::If {
                cond,
                then,
                otherwise,
                ..
            } => {
                fill_defaults_in_expr(cond, shapes, defaults);
                fill_defaults_in_stmts(then, shapes, defaults);
                fill_defaults_in_stmts(otherwise, shapes, defaults);
            }
            Stmt::Match {
                subject,
                some,
                none,
                ..
            } => {
                fill_defaults_in_expr(subject, shapes, defaults);
                fill_defaults_in_stmts(&mut some.1, shapes, defaults);
                fill_defaults_in_stmts(none, shapes, defaults);
            }
            Stmt::MatchArms { subject, arms, .. } => {
                fill_defaults_in_expr(subject, shapes, defaults);
                for arm in arms {
                    fill_defaults_in_stmts(&mut arm.body, shapes, defaults);
                }
            }
            _ => {}
        }
    }
}

fn fill_defaults_in_nodes(
    nodes: &mut [Node],
    shapes: &BTreeMap<String, Vec<String>>,
    defaults: &BTreeMap<(String, String), Expr>,
) {
    for node in nodes {
        match node {
            Node::Element {
                positional,
                attrs,
                children,
                ..
            } => {
                for e in positional {
                    fill_defaults_in_expr(e, shapes, defaults);
                }
                for a in attrs {
                    fill_defaults_in_expr(&mut a.value, shapes, defaults);
                }
                fill_defaults_in_nodes(children, shapes, defaults);
            }
            Node::Use { args, children, .. } => {
                for a in args {
                    fill_defaults_in_expr(&mut a.value, shapes, defaults);
                }
                fill_defaults_in_nodes(children, shapes, defaults);
            }
            Node::When {
                cond,
                then,
                otherwise,
                ..
            } => {
                fill_defaults_in_expr(cond, shapes, defaults);
                fill_defaults_in_nodes(then, shapes, defaults);
                fill_defaults_in_nodes(otherwise, shapes, defaults);
            }
            Node::Each {
                list, key, body, ..
            } => {
                fill_defaults_in_expr(list, shapes, defaults);
                fill_defaults_in_expr(key, shapes, defaults);
                fill_defaults_in_nodes(body, shapes, defaults);
            }
            Node::Match {
                subject,
                some,
                none,
                ..
            } => {
                fill_defaults_in_expr(subject, shapes, defaults);
                fill_defaults_in_nodes(&mut some.1, shapes, defaults);
                fill_defaults_in_nodes(none, shapes, defaults);
            }
            Node::MatchArms { subject, arms, .. } => {
                fill_defaults_in_expr(subject, shapes, defaults);
                for arm in arms {
                    fill_defaults_in_nodes(&mut arm.body, shapes, defaults);
                }
            }
            Node::Let { value, body, .. } => {
                fill_defaults_in_expr(value, shapes, defaults);
                fill_defaults_in_nodes(body, shapes, defaults);
            }
            Node::WithStyle { attrs, body, .. } | Node::Section { attrs, body, .. } => {
                for a in attrs {
                    fill_defaults_in_expr(&mut a.value, shapes, defaults);
                }
                fill_defaults_in_nodes(body, shapes, defaults);
            }
            Node::Children { .. } | Node::Empty(_) | Node::Hole(_) | Node::Slot { .. } => {}
        }
    }
}

fn fill_defaults_in_expr(
    expr: &mut Expr,
    shapes: &BTreeMap<String, Vec<String>>,
    defaults: &BTreeMap<(String, String), Expr>,
) {
    match expr {
        Expr::Call(name, args, span) => {
            for a in args.iter_mut() {
                fill_defaults_in_expr(a, shapes, defaults);
            }
            if let Some(fields) = shapes.get(name.as_str()) {
                let has_base = args
                    .first()
                    .is_some_and(|a| !matches!(a, Expr::NamedArg(..)));
                if !has_base {
                    for fname in fields {
                        let present = args
                            .iter()
                            .any(|a| matches!(a, Expr::NamedArg(n, _, _) if n == fname));
                        if !present {
                            if let Some(def) = defaults.get(&(name.clone(), fname.clone())) {
                                args.push(Expr::NamedArg(
                                    fname.clone(),
                                    Box::new(def.clone()),
                                    *span,
                                ));
                            }
                        }
                    }
                }
            }
        }
        Expr::NamedArg(_, v, _)
        | Expr::Some(v, _)
        | Expr::Unary(_, v, _)
        | Expr::Member(v, _, _) => {
            fill_defaults_in_expr(v, shapes, defaults);
        }
        Expr::List(xs, _) | Expr::EnumVariant { args: xs, .. } => {
            for x in xs {
                fill_defaults_in_expr(x, shapes, defaults);
            }
        }
        Expr::Binary(_, l, r, _) => {
            fill_defaults_in_expr(l, shapes, defaults);
            fill_defaults_in_expr(r, shapes, defaults);
        }
        Expr::Ternary(c, t, f, _) => {
            fill_defaults_in_expr(c, shapes, defaults);
            fill_defaults_in_expr(t, shapes, defaults);
            fill_defaults_in_expr(f, shapes, defaults);
        }
        Expr::Match {
            subject,
            some,
            none,
            ..
        } => {
            fill_defaults_in_expr(subject, shapes, defaults);
            fill_defaults_in_expr(some, shapes, defaults);
            fill_defaults_in_expr(none, shapes, defaults);
        }
        Expr::EnumMatch { subject, arms, .. } => {
            fill_defaults_in_expr(subject, shapes, defaults);
            for arm in arms {
                fill_defaults_in_expr(&mut arm.body, shapes, defaults);
            }
        }
        Expr::RecordUpdate { base, fields, .. } => {
            fill_defaults_in_expr(base, shapes, defaults);
            for f in fields {
                fill_defaults_in_expr(f, shapes, defaults);
            }
        }
        Expr::Arrow { body, .. } | Expr::Let { body, .. } | Expr::Typed(body, ..) => {
            fill_defaults_in_expr(body, shapes, defaults);
        }
        Expr::ParseId { expr: inner, .. } | Expr::OutcomeIs { subject: inner, .. } => {
            fill_defaults_in_expr(inner, shapes, defaults);
        }
        _ => {}
    }
}
