//! Plan predicates for AppKit products, independent of host and archive configuration.
pub use exact_core_plan::native_tables::{
    node_has, plan_uses_menu_placement, plan_uses_window_links,
};
use exact_core_plan::{literal_value, presentation};
use exact_plan::{BindingKind, Plan, Value};
use exact_schema::{NodeType, PropId, StyleId};

pub fn plan_uses_form_controls(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| {
        n.node_type == NodeType::Control as u8
            && !matches!(
                crate::admit::last_prop(plan, &n, PropId::Type)
                    .and_then(|b| super::literal_string(plan, b.expr)),
                Some("button" | "progress")
            )
    })
}

// The scene carries the role and selection, but no per-node appearance override.
// A custom face excludes only its own family, so custom radios can coexist with plain tabs.
pub fn plan_uses_segments(plan: &Plan, group: &str, item: &str, state: PropId) -> bool {
    if !super::native_property(plan, &[state]) {
        return false;
    }
    let mut has_group = false;
    for node in plan.nodes.iter() {
        for role in node
            .bindings
            .iter()
            .map(|id| plan.binding(id))
            .filter(|b| b.kind == BindingKind::Prop && b.id == PropId::AccessibilityRole as u16)
        {
            let name = super::literal_string(plan, role.expr);
            if name.is_none_or(|r| r == group || r == item) {
                let custom = node.bindings.iter().map(|id| plan.binding(id)).any(|b| {
                    b.kind == BindingKind::Style
                        && b.id == StyleId::Appearance as u16
                        && super::literal_string(plan, b.expr) != Some("auto")
                });
                if custom {
                    return false;
                }
                has_group |= name != Some(item);
            }
        }
    }
    has_group
}

pub fn motion(plan: &Plan) -> (bool, bool, bool) {
    let uses_timing = |id: StyleId| {
        plan.bindings.iter().any(|b| {
            b.kind == BindingKind::Style
                && b.id == id as u16
                && !literal_value(plan, &b)
                    .is_some_and(|v| v.as_str().is_some_and(|s| s.trim() == "none"))
        })
    };
    let layout = uses_timing(StyleId::LayoutTransition);
    let transitions = layout || uses_timing(StyleId::Transition);
    let transform = transitions
        || exact_core_link::plan_uses_translate(plan)
        || plan.bindings.iter().any(|b| {
            presentation::planar_rotation(plan, &b).map_or_else(
                || presentation::rotates(&b) && literal_value(plan, &b).is_none(),
                |angle| angle % 360. != 0.,
            ) || (b.kind == BindingKind::Style
                && b.id == StyleId::Scale as u16
                && !matches!(literal_value(plan, &b), Some(Value::Number(n)) if n as f32 == 1.0))
        });
    (layout, transitions, transform)
}
