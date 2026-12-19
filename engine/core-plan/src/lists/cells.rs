//! A cells list supplies the padding its row's author left unsaid. Compile that
//! decision against the host's metric column once for each row declaration.
use super::*;
#[cfg(exact_core_no_std)]
#[allow(unused_imports)]
use crate::vocab::no_std_prelude::*;
use crate::{RegionLinks, StyleColumn};
use core::any::Any;
use exact_core::keyed::tree::Node;
use exact_core::scene_delta::Field;
use exact_core::style_ir::{StyleOperand, StylePropId as P, StyleRule, StyleValue};
use exact_core_eval::Trap;

const MASK_PAD_ALL: u8 = 0b1110;

pub(crate) fn pads_rows(p: &Plan, parent: NodesId) -> bool {
    bindings(p, parent).any(|b| {
        option(&b, PropId::ListRows) && crate::literal_value(p, &b) == Some(Value::Bool(true))
    })
}

fn parent_flags(p: &Plan, parent: NodesId, host: &crate::Links, has_inset: bool) -> u8 {
    u8::from(enabled(p, parent) && fallback_eager(p, parent, host))
        | (u8::from(has_inset && pads_rows(p, parent)) * MASK_PAD_ALL)
}

fn node_mask(p: &Plan, id: NodesId, mut mask: u8) -> u8 {
    let n = p.node(id);
    if n.node_type == NodeType::TextInput as u8
        || (n.node_type == NodeType::Control as u8 && !crate::sites::button(p, &n))
    {
        mask &= !MASK_PAD_ALL;
    }
    for b in bindings(p, id).filter(|b| b.written && b.kind == BindingKind::Style) {
        mask &= !match StyleId::from_bit(u32::from(b.id)) {
            Some(StyleId::FlexShrink) => 1,
            Some(StyleId::PaddingLeft) => 2,
            Some(StyleId::PaddingRight) => 4,
            Some(StyleId::BoxSizing) => 8,
            _ => 0,
        };
    }
    mask
}

fn host_inset(host: &crate::Links) -> Option<f64> {
    let col = host.style_column.unwrap_or(StyleColumn::Web);
    (col != StyleColumn::Terminal).then(|| crate::vocab::list_row_inset(col).map(f64::from))?
}

pub(crate) fn rules(p: &Plan, id: NodesId, host: &crate::Links, out: &mut Vec<StyleRule>) {
    let Some(parent) = p
        .layout_parent(&p.node(id))
        .filter(|&pid| p.node(pid).node_type == NodeType::List as u8)
    else {
        return;
    };
    let inset = host_inset(host);
    let mask = node_mask(p, id, parent_flags(p, parent, host, inset.is_some()));
    let len = StyleValue::Length((inset.unwrap_or(0.0) * 64.) as i32);
    for (bit, property, v) in [
        (1, P::SHRINK, StyleValue::Factor(0.0f32.to_bits())),
        (2, P::PAD_LEFT, len),
        (4, P::PAD_RIGHT, len),
        (8, P::BOX_SIZING, StyleValue::Keyword(1)),
    ] {
        if mask & bit != 0 {
            out.push(StyleRule {
                selector: Default::default(),
                specificity: 0,
                order: out.len() as u32,
                property,
                operand: StyleOperand::Implied(v),
            });
        }
    }
}
type Program = Box<dyn Any>;
struct Cells {
    program: Program,
    links: RegionLinks,
    inset: f64,
    fields: alloc::boxed::Box<[(u32, u8)]>,
}
impl Cells {
    fn get(program: &dyn Any) -> Result<&Self, Trap> {
        program.downcast_ref().ok_or(Trap::Malformed { pc: 0 })
    }
    fn apply(&self, nodes: &mut [Node<Value>]) {
        for node in nodes {
            if let Ok(at) = self
                .fields
                .binary_search_by_key(&node.declaration, |&(d, _)| d)
            {
                let mask = self.fields[at].1;
                for (bit, prop, val) in [
                    (1, P::SHRINK, Value::Number(0.0)),
                    (2, P::PAD_LEFT, Value::Number(self.inset)),
                    (4, P::PAD_RIGHT, Value::Number(self.inset)),
                    (8, P::BOX_SIZING, Value::str("border-box")),
                ] {
                    if mask & bit != 0 {
                        node.fields.push((Field::Style(prop, false), Some(val)));
                    }
                }
            }
            self.apply(&mut node.children);
        }
    }
}

pub(crate) fn authored(program: &dyn Any) -> &dyn Any {
    program
        .downcast_ref::<Cells>()
        .map_or(program, |c| c.program.as_ref())
}

/// A region's original entries continue to render the authored bindings. Only
/// a region with a cell row links this final application of its implied fields.
pub(crate) fn select(
    p: &Plan,
    host: &crate::Links,
    mut links: RegionLinks,
    program: Program,
) -> (RegionLinks, Program) {
    let inset = host_inset(host);
    let lists: Vec<(u32, u8)> = p
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.node_type == NodeType::List as u8)
        .filter_map(|(i, _)| {
            let f = parent_flags(p, NodesId(i as u32), host, inset.is_some());
            (f != 0).then_some((i as u32, f))
        })
        .collect();
    if lists.is_empty() {
        return (links, program);
    }
    let parent = p.layout_parents();
    let fields: Vec<(u32, u8)> = p
        .nodes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.arm.is_some())
        .filter_map(|(i, node)| {
            let at = lists
                .binary_search_by_key(&parent(&node)?.0, |&(id, _)| id)
                .ok()?;
            let m = node_mask(p, NodesId(i as u32), lists[at].1);
            (m != 0).then_some((i as u32, m))
        })
        .collect();
    if fields.is_empty() {
        return (links, program);
    }
    let cells = Box::new(Cells {
        program,
        links,
        inset: inset.unwrap_or(0.0),
        fields: fields.into_boxed_slice(),
    });
    links.render = |erased, p, scope, previous, writes, hook| {
        let cells = Cells::get(erased)?;
        let (mut nodes, live) =
            (cells.links.render)(&*cells.program, p, scope, previous, writes, hook)?;
        cells.apply(&mut nodes);
        Ok((nodes, live))
    };
    if let Some(k) = links.kept.as_mut() {
        k.rows = |erased| {
            let c = Cells::get(erased).ok()?;
            (c.links.kept?.rows)(&*c.program)
        };
        k.occurrences = |erased, p, region, scope, kept| {
            let c = Cells::get(erased)?;
            (c.links.kept.expect("keyed cell").occurrences)(&*c.program, p, region, scope, kept)
        };
        k.occurrence = |erased,
                        p,
                        region,
                        path,
                        context,
                        scope,
                        previous,
                        writes,
                        live,
                        keyed,
                        index,
                        hook| {
            let c = Cells::get(erased)?;
            let mut row = (c.links.kept.expect("keyed cell").occurrence)(
                &*c.program,
                p,
                region,
                path,
                context,
                scope,
                previous,
                writes,
                live,
                keyed,
                index,
                hook,
            )?;
            c.apply(&mut row.nodes);
            Ok(row)
        };
    }
    (links, cells)
}
