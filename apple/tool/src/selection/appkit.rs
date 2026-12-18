//! Plan predicates for AppKit products, independent of host and archive configuration.
use exact_plan::{Opcode, Plan};
use exact_schema::{NodeType, PropId};

// An empty set requests the full range for computed weights. For literals
// include body and heading defaults, and bound the amount of work at launch.
pub fn worker_font_weights(plan: &Plan) -> Vec<u32> {
    let mut weights = std::collections::BTreeSet::from([400, 700]);
    for b in plan.bindings.iter().filter(|b| {
        b.kind == exact_plan::BindingKind::Style && b.id == exact_schema::StyleId::FontWeight as u16
    }) {
        let Some(choices) = exact_core_plan::literal_numbers(plan, &b) else {
            return Vec::new();
        };
        weights.extend(choices.into_iter().map(|n| (n as u32).clamp(100, 900)));
        if weights.len() > 9 {
            return Vec::new();
        }
    }
    weights.into_iter().collect()
}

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
    if !plan_uses_prop(plan, state) {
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

// Only internal links send Navigate to Core. A computed href or target can
// start opening windows after launch, so only rule out known literals here.
pub fn plan_uses_window_links(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        let mut internal = false;
        let mut target = None;
        let mut settings = false;
        for binding in node.bindings.iter().map(|id| plan.binding(id)) {
            if binding.kind != exact_plan::BindingKind::Prop {
                continue;
            }
            if binding.id == PropId::Href as u16 {
                internal = super::literal_string(plan, binding.expr)
                    .is_none_or(|url| url.starts_with('/') && !url.starts_with("//"));
            } else if binding.id == PropId::Target as u16 {
                target = Some(
                    super::literal_string(plan, binding.expr).is_none_or(|value| {
                        value.eq_ignore_ascii_case("_blank")
                            || value.starts_with("_exact_")
                            || exact_core_plan::native_tables::appkit_window_name(value)
                    }),
                );
            } else if binding.id == PropId::AccessibilityKeyShortcuts as u16 {
                settings = super::literal_string(plan, binding.expr)
                    .is_none_or(exact_core_plan::native_tables::appkit_settings_shortcut);
            }
        }
        internal && target.unwrap_or(settings)
    })
}

pub fn plan_uses_menu_placement(plan: &Plan, token: &str) -> bool {
    plan.bindings.iter().any(|binding| {
        if binding.kind != exact_plan::BindingKind::Prop
            || binding.id != PropId::MenuPlacement as u16
        {
            return false;
        }
        let Some(value) = super::literal_string(plan, binding.expr) else {
            return true;
        };
        // A custom title can itself contain a placement token.
        let (before, after) = match value.split_once("menu(") {
            Some((head, title)) => (head, title.split_once(')').map_or("", |(_, tail)| tail)),
            None => (value, ""),
        };
        before
            .split_whitespace()
            .chain(after.split_whitespace())
            .any(|id| id == token)
    })
}

pub fn uses_shared_editor(plan: &Plan) -> bool {
    plan.nodes.iter().any(|node| {
        node.node_type == NodeType::TextInput as u8
            && !node.bindings.iter().any(|id| {
                let b = plan.binding(id);
                if b.kind != exact_plan::BindingKind::Prop {
                    return false;
                }
                match PropId::from_wire(b.id) {
                    Some(PropId::SemanticTag) => {
                        super::literal_string(plan, b.expr) == Some("textarea")
                    }
                    Some(PropId::Type) => super::literal_string(plan, b.expr) == Some("password"),
                    Some(PropId::Multiple) => true,
                    _ => false,
                }
            })
    })
}

pub fn plan_uses_prop(plan: &Plan, prop: PropId) -> bool {
    plan.bindings
        .iter()
        .any(|b| b.kind == exact_plan::BindingKind::Prop && b.id == prop as u16)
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

pub fn node_has(plan: &Plan, kind: NodeType, prop: PropId) -> bool {
    plan.nodes.iter().any(|n| {
        n.node_type == kind as u8
            && n.bindings.iter().any(|id| {
                let b = plan.binding(id);
                b.kind == exact_plan::BindingKind::Prop
                    && PropId::from_wire(b.id) == Some(prop)
                    && (prop != PropId::Markup
                        || super::literal_string(plan, b.expr) != Some("none"))
                    && (prop != PropId::Multiple
                        || plan.read_code(plan.code(b.expr)).0
                            != [Opcode::Bool as u8, 0, Opcode::Return as u8])
            })
    })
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
