//! Shape literals take the declared default of each field they omit.

use super::{walk, Rewriter, Scope};
use crate::ast::{Expr, File};
use std::collections::{BTreeMap, BTreeSet};

type Defaults<'a> = BTreeMap<&'a str, Vec<(&'a str, &'a Expr)>>;

pub(crate) fn fill(file: &mut File) {
    let Some(vn) = file.names.vnext.as_deref_mut() else {
        return;
    };
    if vn.field_defaults.is_empty() {
        return;
    }
    let fields = std::mem::take(&mut vn.field_defaults);
    let mut defaults = Defaults::new();
    for ((shape, field), value) in &fields {
        defaults.entry(shape).or_default().push((field, value));
    }
    let fill = |expr: &mut Expr| fill_defaults_in_expr(expr, &defaults);
    // Follow the same expression sites as name resolution, after merging files.
    let scope = Scope::default();
    let mut rewriter = Rewriter::new(&scope, None);
    rewriter.expression = Some(&fill);
    walk(file, rewriter).expect("an empty scope refuses nothing");
    file.names.vnext_mut().field_defaults = fields;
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
