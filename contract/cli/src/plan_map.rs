use super::SourceMap;
use exact_kernel_style::{NodeType, PropId, StyleId};
use exact_plan::{ArmsId, BindingKind, BindingsRow, NodesId, Opcode, Plan, Value as Literal};
use serde_json::{json, Value};

fn place(entry: &mut Value, parent: Option<NodesId>, arm: Option<ArmsId>, order: u32) {
    entry["parent"] = json!(parent.map(|p| p.0));
    entry["arm"] = json!(arm.map(|a| a.0));
    entry["order"] = json!(order);
}

fn literal(plan: &Plan, binding: &BindingsRow) -> Option<Value> {
    let value = exact_core_plan::binding_literal_value(plan, binding)?;
    Some(match value {
        Literal::Number(n) => json!(n),
        Literal::Bool(b) => json!(b),
        Literal::Option(None) => Value::Null,
        text @ exact_plan::str_value!() => json!(text.text()),
        _ => return None,
    })
}

fn direct_prop(plan: &Plan, binding: &BindingsRow) -> Option<u32> {
    let mut ops = exact_plan::bytecode::instructions_of(plan.code_at(binding.expr));
    let load = ops.next()?.ok()?;
    if load.op != Opcode::LoadDerive
        || ops.next()?.ok()?.op != Opcode::Return
        || ops.next().is_some()
    {
        return None;
    }
    let id = load.args[0] as u32;
    plan.component_prop(id).map(|_| id)
}

impl SourceMap {
    /// Add declaration placement and direct binding values to the compiler map.
    pub fn detailed_plan_map(&self, plan: &Plan, bytes: &[u8]) -> String {
        let mut doc: Value =
            serde_json::from_str(&self.map_json(bytes, true)).expect("compiler map is JSON");
        let uses = crate::module_targets::module_uses(plan, self);
        if !uses.is_empty() {
            doc["moduleUses"] = json!(uses);
        }
        let mut style_params = vec![None; plan.derives.len()];
        let mut lines = Default::default();
        let mut tag = |span: contract_syntax::Span| {
            let [a, b] = self.source_range(span, span, &mut lines).ok()?;
            self.sources.texts[span.source_id as usize].get(a as usize..b as usize)
        };
        doc["regions"] = self
            .sites
            .region_spans
            .iter()
            .map(|&(span, _)| {
                json!({
                    "file": self.sources.path(span).to_string_lossy(),
                    "line": span.line, "col": span.col, "tag": tag(span)
                })
            })
            .collect();
        for (i, node) in plan.nodes.iter().enumerate() {
            let entry = &mut doc["nodes"][i];
            place(entry, node.parent, node.arm, node.order);
            entry["node_type"] = json!(NodeType::from_wire(node.node_type).unwrap().name());
            let span = self.sites.nodes[i].span;
            entry["tag"] = json!(tag(span));
            entry["props"] = json!({});
            entry["styles"] = json!({});
            for id in node.bindings.iter() {
                let b = plan.binding(id);
                let (kind, name) = match b.kind {
                    BindingKind::Prop => ("props", PropId::from_wire(b.id).unwrap().name()),
                    BindingKind::Style => {
                        let name = StyleId::from_bit(b.id.into()).unwrap().name();
                        if let Some(param) = direct_prop(plan, &b) {
                            style_params[param as usize] = Some(b);
                            entry["style_params"][name] = json!(param.to_string());
                        }
                        ("styles", name)
                    }
                };
                entry[kind][name] = literal(plan, &b).unwrap_or_else(|| json!({"computed": true}));
            }
        }
        let mut arms = Vec::with_capacity(plan.arms.len());
        for (i, arm) in plan.arms.iter().enumerate() {
            let r = plan.region(arm.region);
            let mut entry = json!({
                "region": arm.region.0, "kind": r.kind.name(), "index": i as u32 - r.arms.start
            });
            place(&mut entry, r.parent, r.arm, r.order);
            arms.push(entry);
        }
        doc["arms"] = Value::Array(arms);
        let mut fills = vec![None; plan.component_uses.len()];
        for frame in &plan.component_use_frames {
            fills[frame.use_id.0 as usize] = frame.slot_arm.map(|a| a.0);
        }
        for (i, &(id, _)) in self.sites.component_map_order.iter().enumerate() {
            let call = plan.component_use(id);
            let entry = &mut doc["component_uses"][i];
            place(entry, call.parent, call.arm, call.order);
            let def = plan.component_def(call.def);
            entry["body"] = json!(def.arm.0);
            entry["slot_arm"] = json!(fills[id.0 as usize]);
            for (param, arg) in def.props.iter().zip(call.args.iter()) {
                let Some(mut binding) = style_params[param.0 as usize] else {
                    continue;
                };
                binding.expr = plan.arg(arg).expr;
                if let Some(value) = literal(plan, &binding) {
                    entry["style_args"][param.0.to_string()] = value;
                }
            }
        }
        let mut slots = Vec::new();
        for slot in &plan.component_slots {
            let mut entry = json!({"body": plan.component_def(slot.def).arm.0});
            place(&mut entry, slot.parent, slot.arm, slot.order);
            slots.push(entry);
        }
        doc["component_slots"] = Value::Array(slots);
        doc.to_string()
    }
}
