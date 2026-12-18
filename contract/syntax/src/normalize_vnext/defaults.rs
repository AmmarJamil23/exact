//! Shape literals take the declared default of each field they omit.

use super::{rewrite_nodes, rewrite_stmts};
use crate::ast::{Expr, File};
use std::collections::{BTreeMap, BTreeSet};

type Defaults<'a> = BTreeMap<&'a str, Vec<(&'a str, &'a Expr)>>;

pub(super) fn fill_shape_field_defaults(file: &mut File) {
    let Some(vn) = file.names.vnext() else {
        return;
    };
    if vn.field_defaults.is_empty() {
        return;
    }
    let mut defaults = Defaults::new();
    for ((shape, field), value) in &vn.field_defaults {
        defaults.entry(shape).or_default().push((field, value));
    }
    let fill = |expr: &mut Expr| fill_defaults_in_expr(expr, &defaults);
    for f in &mut file.fns {
        fill(&mut f.body);
    }
    for c in &mut file.components {
        for binding in c
            .states
            .iter_mut()
            .chain(&mut c.derives)
            .chain(&mut c.provides)
        {
            fill(&mut binding.expr);
        }
        for r in &mut c.resources {
            for arg in r.args.iter_mut().chain(&mut r.gate) {
                fill(arg);
            }
            if let Some(each) = &mut r.each {
                fill(&mut each.list);
                if let Some(key) = &mut each.key {
                    fill(key);
                }
            }
            if let Some(pages) = &mut r.pages {
                fill(&mut pages.next);
            }
            if let Some(placeholder) = &mut r.placeholder {
                for arg in &mut placeholder.args {
                    fill(arg);
                }
            }
        }
        for action in &mut c.actions {
            rewrite_stmts(&mut action.body, &fill);
        }
        rewrite_nodes(&mut c.view, &fill);
    }
}

fn fill_defaults_in_expr(expr: &mut Expr, defaults: &Defaults<'_>) {
    for child in expr.operands_mut() {
        fill_defaults_in_expr(child, defaults);
    }
    let Expr::Call(name, args, span) = expr else {
        return;
    };
    let Some(fields) = defaults.get(name.as_str()) else {
        return;
    };
    let mut present = BTreeSet::new();
    for arg in args.iter() {
        let Expr::NamedArg(field, ..) = arg else {
            return;
        };
        present.insert(field.as_str());
    }
    let missing: Vec<_> = fields
        .iter()
        .filter(|(name, _)| !present.contains(name))
        .map(|&(name, value)| Expr::NamedArg(name.to_owned(), Box::new(value.clone()), *span))
        .collect();
    args.extend(missing);
}
