//! Shared `ReorderDrop` validation and dispatch in `CoreEngine` (`LLP 1215.004` D3, P13).

use super::*;
use crate::carried::owned_text;
use exact_core::scene_delta::{
    columns::Value as ColValue, ReaderProjection, StringProperty, TextNode,
};
use exact_core::SlotId;
use exact_core_plan::vocab::{NodeType, PropId};
use exact_plan::Value;
#[cfg(exact_native)]
use exact_scene::NativeEvent;
use ReorderPart::{Handle, List, Row};

impl<const DATA: bool, const EDITS: bool, const ROUTES: bool, const SELECT: u32>
    CoreEngine<DATA, EDITS, ROUTES, SELECT>
where
    Self: DataPath,
{
    #[cfg(exact_native)]
    pub(super) fn dispatch_native_reorder_drop(
        &mut self,
        target: exact_scene::Target,
        value: &str,
        writes: &mut Vec<Write>,
    ) -> Verdict {
        let Some(p) = exact_scene::parse_reorder_drop_payload(value) else {
            return Verdict::AppRefused;
        };
        if self.navigable(target, NativeEvent::ReorderDrop).is_none() {
            return Verdict::Dropped;
        }
        let Some((id, args)) = self.prepare_drop(target.node, target.generation, p) else {
            return Verdict::Dropped;
        };
        self.deliver_action_args(id, exact_plan::EventKind::Reorderdrop, &args, writes)
    }

    pub(super) fn prepare_drop(
        &mut self,
        node: u32,
        generation: u32,
        p: exact_scene::ReorderDropPayload,
    ) -> Option<(exact_core::SlotId, [Value; 3])> {
        let session = self.session.as_ref()?;
        let target_id = session.shown_target(&self.view.numbers, node, generation)?;
        session.handler(target_id, exact_plan::EventKind::Reorderdrop)?;
        let reader = session.reader();
        let live_list = |row: &TextNode, id: &str| {
            let site = self.view.sites.site(session.core(), row.id);
            site.is_some_and(|(_, site)| site.node_type == NodeType::List as u8)
                && named(row, id)
                && enabled(&reader, row.id, false)
        };
        let target = reader
            .get(target_id)
            .filter(|r| live_list(r, &p.to_list_id))?;
        let target_group = owned_text(&target.properties, PropId::ReorderGroup);
        let source_id = if p.from_list_id == p.to_list_id {
            target_id
        } else {
            let group = target_group.as_deref().filter(|g| !g.is_empty())?;
            only(mounted(&reader).filter(|row| {
                live_list(row, &p.from_list_id)
                    && owned_text(&row.properties, PropId::ReorderGroup).as_deref() == Some(group)
            }))?
            .id
        };

        let core = session.style_reader();
        if core.list_total_count(target_id).is_none() {
            if source_id != target_id || target_group.is_some() {
                return None;
            }
            let rows = section_rows(&core, &reader, target_id, &p.to_list_id)?;
            let at = rows
                .iter()
                .position(|r| r.key == p.item_key && !r.disabled)?;
            let before = p.before_key.as_deref();
            if before == rows.get(at + 1).map(|r| r.key)
                || before.is_some_and(|b| !rows.iter().any(|r| r.key == b))
            {
                return None;
            }
        } else {
            let item_ident = format!("s:{}", p.item_key);
            let before_ident = p.before_key.as_deref().map(|b| format!("s:{b}"));

            // The full index retains the source even after it scrolls out of view.
            let current_next = session.list_reorder_next_key(source_id, &item_ident)?;
            let same_list = source_id == target_id;
            if before_ident
                .as_ref()
                .is_some_and(|b| !session.list_reorder_has_key(target_id, b))
                || (same_list && current_next == before_ident)
                || (!same_list && session.list_reorder_has_key(target_id, &item_ident))
            {
                return None;
            }

            // Record PendingDrop anchor exclusion before running the action.
            let session = self.session.as_mut().expect("mounted session");
            session.list_remember_reorder_drop(target_id, item_ident.clone(), before_ident);
            if source_id != target_id {
                session.list_remember_reorder_drop(source_id, item_ident, None);
            }
        }

        let before = |key: &str| Value::some(Value::str(key));
        let next = p.before_key.as_deref().map_or(Value::NONE, before);
        let event = Value::record(vec![Value::str(&p.from_list_id), Value::str(&p.to_list_id)]);
        Some((target_id, [Value::str(&p.item_key), next, event]))
    }
}

fn named(row: &TextNode, id: &str) -> bool {
    row.properties
        .string(StringProperty::Id)
        .is_some_and(|s| s == id)
}

fn only<T>(mut values: impl Iterator<Item = T>) -> Option<T> {
    let first = values.next()?;
    values.next().is_none().then_some(first)
}

fn mounted(reader: &ReaderProjection) -> impl Iterator<Item = TextNode> + '_ {
    (0..reader.len()).filter_map(|i| reader.node_at(i))
}

fn enabled(reader: &ReaderProjection, id: SlotId, section_grip: bool) -> bool {
    use exact_core::style_ir::Display;
    reader
        .ancestor(id, |slot| {
            let Some(row) = reader.get(slot) else {
                return true;
            };
            let on = |prop: PropId| row.properties.flag(prop as u16) == Some(true);
            row.layout.is_some_and(|l| l.display == Display::None)
                || on(PropId::Disabled)
                || on(PropId::Inert)
                || (section_grip && on(PropId::AccessibilityDisabled))
        })
        .is_none()
}

fn carried_num(props: &exact_core::scene_delta::Properties, prop: PropId) -> Option<f64> {
    match props.carried()?.get(prop as u16) {
        Some(ColValue::Int(n)) => Some(*n as f64),
        Some(ColValue::Float(bits)) => Some(f64::from_bits(*bits)),
        _ => None,
    }
}

struct SectionRow<'a> {
    row: SlotId,
    grip: SlotId,
    key: &'a str,
    disabled: bool,
}

fn children(reader: &ReaderProjection, parent: SlotId) -> impl Iterator<Item = SlotId> {
    let order = reader.child_order(parent);
    (0..order.len()).filter_map(move |i| order.get(i))
}

// The grouped sheet puts the row loop alone in its card. Resolve the card
// once, then read only its direct children in current scene order.
fn section_rows<'a>(
    core: &'a exact_core_plan::paint::Reader<'_>,
    reader: &ReaderProjection,
    list: SlotId,
    id: &str,
) -> Option<Vec<SectionRow<'a>>> {
    let grip = |row| {
        children(reader, row).find(|&child| {
            reader.get(child).is_some_and(|r| {
                owned_text(&r.properties, PropId::ReorderFor).as_deref() == Some(id)
            })
        })
    };
    let cards = children(reader, list)
        .flat_map(|section| children(reader, section))
        .filter(|&card| children(reader, card).next().and_then(grip).is_some());
    children(reader, only(cards)?)
        .map(|row| {
            let grip = grip(row)?;
            Some(SectionRow {
                row,
                grip,
                key: core.row_string_key(row)?,
                disabled: !enabled(reader, grip, true),
            })
        })
        .collect()
}

#[cfg(exact_native)]
pub(super) fn publish_reorder(
    core: &exact_core_plan::paint::Reader<'_>,
    reader: &ReaderProjection,
    numbers: &exact_core::scene_names::NodeNumbers,
    site_of: impl Fn(exact_core::SlotId) -> Option<(exact_scene::Kind, exact_core_plan::Site)>,
    sides: &mut exact_scene::Sides,
) {
    use exact_scene::Reorder;
    collect_reorder(
        core,
        reader,
        numbers,
        |id| site_of(id).map(|(_, site)| site),
        |part| {
            let (record, text) = match part {
                List {
                    node,
                    count,
                    first_y,
                    mut id,
                    group,
                } => {
                    let len = u32::try_from(id.len()).unwrap_or(u32::MAX);
                    id.push_str(&group);
                    (Reorder::new(node, 0, 0, 0, 0, count, len, first_y), id)
                }
                Row {
                    node,
                    list,
                    index,
                    key,
                } => (Reorder::new(node, 1, list, node, 0, index, 0, 0.), key),
                Handle {
                    node,
                    list,
                    row,
                    disabled,
                    id,
                } => (
                    Reorder::new(node, 2, list, row, u32::from(disabled), 0, 0, 0.),
                    id,
                ),
            };
            crate::publication::insert(sides, record, text);
        },
    );
}

#[derive(Clone, Debug, PartialEq)]
pub enum ReorderPart {
    List {
        node: u32,
        count: u32,
        first_y: f32,
        id: String,
        group: String,
    },
    Row {
        node: u32,
        list: u32,
        index: u32,
        key: String,
    },
    Handle {
        node: u32,
        list: u32,
        row: u32,
        disabled: bool,
        id: String,
    },
}

pub(super) fn collect_reorder(
    core: &exact_core_plan::paint::Reader<'_>,
    reader: &ReaderProjection,
    numbers: &exact_core::scene_names::NodeNumbers,
    site_of: impl Fn(SlotId) -> Option<exact_core_plan::Site>,
    mut emit: impl FnMut(ReorderPart),
) {
    let list_site = |slot| site_of(slot).filter(|site| site.node_type == NodeType::List as u8);
    let mut handles = alloc::collections::BTreeMap::<_, Vec<_>>::new();
    let window_handle = |handle: TextNode| {
        let id = owned_text(&handle.properties, PropId::ReorderFor).filter(|s| !s.is_empty())?;
        let node = numbers.held(handle.id)?;
        let mut row = None;
        let mut disabled = false;
        let mut current = handle;
        loop {
            let props = &current.properties;
            disabled |= props.flag(PropId::Disabled as u16) == Some(true)
                || props.flag(PropId::Inert as u16) == Some(true);
            if row.is_none()
                && owned_text(props, PropId::ListItemKey).is_some_and(|s| s.starts_with("s:"))
            {
                row = numbers.held(current.id);
            }
            if list_site(current.id).is_some() && named(&current, &id) {
                let list = numbers.held(current.id)?;
                let handle = Handle {
                    node,
                    list,
                    row: row?,
                    disabled,
                    id,
                };
                return Some((current.id, handle));
            }
            current = reader.get(current.layout?.parent?)?;
        }
    };
    for (list, handle) in mounted(reader).filter_map(window_handle) {
        handles.entry(list).or_default().push(handle);
    }

    let lists = mounted(reader).filter_map(|row| {
        let site = list_site(row.id)?;
        let id = row
            .properties
            .owned(StringProperty::Id)
            .ok()?
            .filter(|s| !s.is_empty())?;
        let group = owned_text(&row.properties, PropId::ReorderGroup).unwrap_or_default();
        Some((row.id, numbers.held(row.id)?, site, id, group))
    });
    for (slot, list, site, id, group) in lists {
        let (count, section) = match core.list_total_count(slot) {
            Some(n) if !group.is_empty() || handles.contains_key(&slot) => (n, None),
            None if core.has_reorder_drop(site.declaration) => {
                let Some(rows) = section_rows(core, reader, slot, &id) else {
                    continue;
                };
                (rows.len() as u32, Some(rows))
            }
            _ => continue,
        };
        // An empty destination has no mounted wrapper to supply the release target.
        let empty = (count == 0).then(|| core.scroll_port(slot)).flatten();
        let first_y = empty.map_or(0., |port| port.top + port.padding[0]);
        emit(List {
            node: list,
            count,
            first_y,
            id: id.clone(),
            group,
        });
        if let Some(rows) = section {
            for (index, member) in rows.into_iter().enumerate() {
                if let (Some(node), Some(grip)) =
                    (numbers.held(member.row), numbers.held(member.grip))
                {
                    emit(Row {
                        node,
                        list,
                        index: index as u32,
                        key: member.key.to_owned(),
                    });
                    emit(Handle {
                        node: grip,
                        list,
                        row: node,
                        disabled: member.disabled,
                        id: id.clone(),
                    });
                }
            }
        } else {
            for part in children(reader, slot).filter_map(|slot| {
                let props = reader.get(slot)?.properties;
                let key = owned_text(&props, PropId::ListItemKey)?;
                let index = carried_num(&props, PropId::AccessibilityPosInSet).unwrap_or(1.) as u32;
                Some(Row {
                    node: numbers.held(slot)?,
                    list,
                    index: index.saturating_sub(1),
                    key: key.strip_prefix("s:")?.to_owned(),
                })
            }) {
                emit(part);
            }
            if let Some(parts) = handles.remove(&slot) {
                parts.into_iter().for_each(&mut emit);
            }
        }
    }
}

#[cfg(all(test, exact_native))]
mod tests;
