use super::{listens, literal_string, names_role};
use exact_core_plan::{native_tables::listeners, node_bindings, BindingKey};
use exact_plan::{EventKind, Plan};
use exact_schema::PropId;

/// An ordinary separator uses the accessibility presenter. Its adjustment
/// needs the key route too when the handler can stop propagation.
pub(crate) fn window_keys(plan: &Plan) -> bool {
    listeners(plan, EventKind::Keycapture).next().is_some()
        || listeners(plan, EventKind::Key).any(|(_, node)| {
            !node_bindings(plan, &node).any(|b| {
                b.is_prop(PropId::AccessibilityRole)
                    && literal_string(plan, b.expr) == Some("separator")
            })
        })
        || (listens(plan, EventKind::Key)
            && exact_core_plan::any_command(plan, |name, _| name == "stopPropagation"))
}

// Keyboard-backed separators have no text editor. Select a key receiver without
// bringing in the editing window or field handlers for a standalone divider.
pub(crate) fn separator_keys(plan: &Plan) -> bool {
    listeners(plan, EventKind::Key).any(|(_, node)| {
        node_bindings(plan, &node).any(|b| {
            b.is_prop(PropId::AccessibilityRole) && names_role(plan, b.expr, &["separator"])
        })
    })
}

#[test]
fn separator_keys_follow_the_authored_handler_without_selecting_fields() {
    use super::{accessibility, field_handles};
    let plan = |body| {
        contract::compile(&format!(
            "component App:\n  state last = \"\"\n  action move(k: string):\n    last = k\n  view:\n    column:\n      {body}\n"
        )).unwrap()
    };
    let passive = plan(r#"view role="separator" aria-label="Resize""#);
    assert!(accessibility(&passive));
    assert!(!separator_keys(&passive));
    let active = plan(r#"view role="separator" tabindex=0 keydown=move"#);
    assert!(separator_keys(&active));
    assert!(!window_keys(&active));
    assert!(!field_handles(&active, exact_plan::EventKind::Key));
    assert!(separator_keys(&plan("view role=last keydown=move")));
    assert!(!separator_keys(&plan(
        "view role=\"separator\"\n      input aria-label=\"Edit\" keydown=move"
    )));
    let region = plan(r#"view role="region" keydown=move"#);
    assert!(!separator_keys(&region));
    assert!(window_keys(&region));
}
