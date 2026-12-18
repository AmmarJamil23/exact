//! Plan predicates for AppKit products, independent of host and archive configuration.
pub use exact_core_plan::native_tables::{
    node_has, plan_uses_menu_placement, plan_uses_window_links,
};
use exact_plan::Plan;
use exact_schema::{NodeType, PropId};

pub fn plan_uses_form_controls(plan: &Plan) -> bool {
    plan.nodes.iter().any(|n| {
        if n.node_type != NodeType::Control as u8 {
            return false;
        }
        let ty = crate::admit::last_prop(plan, &n, PropId::Type)
            .and_then(|b| super::literal_string(plan, b.expr));
        !matches!(ty, Some("button" | "progress"))
    })
}

// The scene carries the role and selection, but no per-node appearance override.
// A custom face excludes only its own family, so custom radios can coexist with plain tabs.
pub fn plan_uses_segments(plan: &Plan, group: &str, item: &str, state: PropId) -> bool {
    use exact_plan::BindingKind;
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
            if name.is_none_or(|role| role == group || role == item) {
                if node.bindings.iter().any(|id| {
                    let b = plan.binding(id);
                    b.kind == BindingKind::Style
                        && b.id == exact_schema::StyleId::Appearance as u16
                        && super::literal_string(plan, b.expr) != Some("auto")
                }) {
                    return false;
                }
                has_group |= name != Some(item);
            }
        }
    }
    has_group
}

// An action prop can forward a press through several component uses.
// Only the shortest bound prefix for each action can expose a trailing parameter.
pub fn takes_mouse_record(plan: &Plan) -> bool {
    let mut pending: Vec<_> = plan
        .handlers
        .iter()
        .filter(|h| h.event == exact_plan::EventKind::Press)
        .map(|h| (h.action, h.args.len))
        .collect();
    let mut seen = std::collections::BTreeMap::new();
    while let Some((action, bound)) = pending.pop() {
        if seen.get(&action.0).is_some_and(|&prior| prior <= bound) {
            continue;
        }
        seen.insert(action.0, bound);
        if let Some((def, slot)) = plan.component_action_prop(action) {
            for frame in plan.component_use_frames.iter() {
                if plan.component_use(frame.use_id).def == def {
                    if let Some(id) = frame.action_args.iter().nth(slot as usize) {
                        let arg = plan.component_use_action(id);
                        pending.push((arg.target, bound.saturating_add(arg.curried.len)));
                    }
                }
            }
        } else if plan.action(action).params.len > bound {
            return true;
        }
    }
    false
}

pub fn motion(plan: &Plan) -> (bool, bool, bool) {
    let uses_timing = |id: exact_schema::StyleId| {
        plan.bindings.iter().any(|b| {
            b.kind == exact_plan::BindingKind::Style
                && b.id == id as u16
                && !exact_core_plan::literal_value(plan, &b)
                    .is_some_and(|v| v.as_str().is_some_and(|s| s.trim() == "none"))
        })
    };
    let layout_transitions = uses_timing(exact_schema::StyleId::LayoutTransition);
    let transitions = layout_transitions || uses_timing(exact_schema::StyleId::Transition);
    let transform = transitions || exact_core_link::plan_uses_translate(plan)
        || plan.bindings.iter().any(|b| {
            exact_core_plan::presentation::planar_rotation(plan, &b).map_or_else(
                || exact_core_plan::presentation::rotates(&b) && exact_core_plan::literal_value(plan, &b).is_none(),
                |angle| angle % 360. != 0.,
            )
                || (b.kind == exact_plan::BindingKind::Style
                    && b.id == exact_schema::StyleId::Scale as u16
                    && !matches!(exact_core_plan::literal_value(plan, &b), Some(exact_plan::Value::Number(n)) if n as f32 == 1.0))
        });
    (layout_transitions, transitions, transform)
}
