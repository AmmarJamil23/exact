//! Safe direct string-prop tint admission for self-contained `<svg>`/`<path>` components
//! (`LLP 1191` S4a, `LLP 1243.002` D4).
//!
//! Pure-display components like `Icon(size, color)` / `ShellIcon(size, color)` carry constant
//! baked vector geometry (`svg` + `path`/SVG primitives, no conditional children) and bind a
//! direct `Ty::String` prop to `color` (`StyleId::TextColor`). This module isolates the strict
//! eligibility and per-caller argument proof predicates so all other literal checks stay strict
//! and any unproved caller or use falls back cleanly to inline expansion.

use contract_syntax::{Attr, Component, Expr, Node};
use contract_types::Ty;
use exact_kernel_style::StyleId;
use std::collections::{BTreeMap, BTreeSet};

/// SVG geometry child tags allowed inside a self-contained static `<svg>` component.
const SVG_STATIC_INNER_TAGS: &[&str] =
    &["g", "path", "circle", "rect", "line", "polyline", "polygon"];

/// Vector-baking geometry attributes that must stay literal string constants so baked vector
/// geometry is preserved unchanged.
const LITERAL_SVG_GEOMETRY_ATTRS: &[&str] = &["viewBox", "preserveAspectRatio", "d", "points"];

/// Whether `c` is a single self-contained stateless `<svg>` component with static SVG geometry
/// (no conditional children, nested uses, slots, or dynamic vector geometry attributes).
pub(crate) fn is_self_contained_svg_component(c: &Component) -> bool {
    if !c.states.is_empty() || !c.actions.is_empty() || c.view.len() != 1 {
        return false;
    }
    let Node::Element {
        tag,
        attrs,
        children,
        ..
    } = &c.view[0]
    else {
        return false;
    };
    if tag != "svg" || !geometry_attrs_literal(attrs) {
        return false;
    }
    Node::walk(children).all(|node| match node {
        Node::Element {
            tag, attrs: inner, ..
        } => SVG_STATIC_INNER_TAGS.contains(&tag.as_str()) && geometry_attrs_literal(inner),
        _ => false,
    })
}

fn geometry_attrs_literal(attrs: &[Attr]) -> bool {
    attrs.iter().all(|a| {
        !LITERAL_SVG_GEOMETRY_ATTRS.contains(&a.name.as_str()) || matches!(a.value, Expr::Str(..))
    })
}

/// If `a` is an unprefixed `color=<prop>` (`StyleId::TextColor`) on a `svg` or `path` element
/// inside a single self-contained `<svg>`/`<path>` component, where `<prop>` directly names a
/// `Ty::String` prop not shadowed by a component derive, return that prop's name.
pub(crate) fn direct_svg_tint_prop<'a>(
    c: &'a Component,
    node_tag: &str,
    a: &'a Attr,
    rows: &[StyleId],
    props: &BTreeMap<&str, &Ty>,
    derives: &BTreeMap<&str, &Expr>,
) -> Option<&'a str> {
    if a.name != "color" || rows != [StyleId::TextColor] {
        return None;
    }
    if !matches!(node_tag, "svg" | "path") || !is_self_contained_svg_component(c) {
        return None;
    }
    let Expr::Ident(prop_name, _) = strip_typed(&a.value) else {
        return None;
    };
    if derives.contains_key(prop_name.as_str()) {
        return None;
    }
    props
        .get(prop_name.as_str())
        .is_some_and(|ty| matches!(**ty, Ty::String))
        .then_some(prop_name.as_str())
}

/// Strip transparent `Expr::Typed` wrappers inserted by `ascribe_use_args`.
fn strip_typed(mut e: &Expr) -> &Expr {
    while let Expr::Typed(inner, ..) = e {
        e = inner;
    }
    e
}

/// Whether a caller's tint argument expression is proved to evaluate exclusively to static
/// color string leaves (literal hex, design token, `light-dark(...)`, `currentColor`, role,
/// or conditional branches over them) with no unrewritten composite `var(...)` call.
pub(crate) fn proved_tint_expr(expr: &Expr) -> bool {
    let mut saw_leaf = false;
    let mut pending = vec![strip_typed(expr)];
    while let Some(cur) = pending.pop() {
        match strip_typed(cur) {
            Expr::Ternary(_, yes, no, _)
            | Expr::Match {
                some: yes,
                none: no,
                ..
            } => {
                pending.push(no);
                pending.push(yes);
            }
            Expr::Let { body, .. } => pending.push(body),
            Expr::Str(text, _) => {
                // Unrewritten composite `var(--...)` (e.g. `light-dark(var(--brand), #fff)`)
                // relies on `var_tokens::carry` over expanded element attributes; keep that
                // call site inline so token rewriting and fallback warnings stay identical.
                if text
                    .as_bytes()
                    .windows(4)
                    .any(|w| w.eq_ignore_ascii_case(b"var("))
                {
                    return false;
                }
                saw_leaf = true;
            }
            _ => return false,
        }
    }
    saw_leaf
}

/// Whether all admitted SVG tint props of `name` have proved caller argument expressions in `args`.
pub(crate) fn use_tint_proved(
    name: &str,
    args: &[Attr],
    svg_tint_props: &BTreeMap<String, BTreeSet<String>>,
) -> bool {
    let Some(required) = svg_tint_props.get(name) else {
        return true;
    };
    required.iter().all(|prop| {
        args.iter()
            .find(|a| a.name == *prop)
            .is_some_and(|a| proved_tint_expr(&a.value))
    })
}

/// Whether inlining a non-compiled self-contained `<svg>` child into a compiled parent body
/// would introduce a non-proved `color=<prop>` binding inside that parent.
pub(crate) fn has_inline_unproved_svg_tint(target: &Component, args: &[Attr]) -> bool {
    if !is_self_contained_svg_component(target) {
        return false;
    }
    let prop_names: BTreeSet<&str> = target.props.iter().map(|p| p.name.as_str()).collect();
    Node::walk(&target.view).any(|node| {
        let Node::Element { tag, attrs, .. } = node else {
            return false;
        };
        if !matches!(tag.as_str(), "svg" | "path") {
            return false;
        }
        attrs.iter().any(|a| {
            a.name == "color"
                && matches!(strip_typed(&a.value), Expr::Ident(p, _) if prop_names.contains(p.as_str())
                    && !args
                        .iter()
                        .find(|arg| arg.name == *p)
                        .is_some_and(|arg| proved_tint_expr(&arg.value)))
        })
    })
}
