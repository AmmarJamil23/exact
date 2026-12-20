//! Shared `ReorderDrop` validation and dispatch in `CoreEngine` (`LLP 1215.004` D3, P13).

use super::*;
use exact_core::scene_delta::{columns::Value as ColValue, ReaderProjection, StringProperty};
use exact_core::scene_delta::{Properties, TextNode};
use exact_core::SlotId;
use exact_core_plan::vocab::{NodeType, PropId};
use exact_plan::Value;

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
        if self
            .navigable(target, exact_scene::NativeEvent::ReorderDrop)
            .is_none()
        {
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
    ) -> Option<(SlotId, [Value; 3])> {
        let session = self.session.as_ref()?;
        let target_id = session.shown_target(&self.view.numbers, node, generation)?;
        session.handler(target_id, exact_plan::EventKind::Reorderdrop)?;
        let reader = session.reader();
        let names_list = |row: &TextNode, id: &str| {
            let site = self.view.sites.site(session.core(), row.id);
            site.is_some_and(|(_, site)| site.node_type == NodeType::List as u8)
                && authored(row).as_deref() == Some(id)
                && slot_live(&reader, row.id)
        };
        let target = reader.get(target_id)?;
        if !names_list(&target, &p.to_list_id) {
            return None;
        }
        let source_id = if p.from_list_id == p.to_list_id {
            target_id
        } else {
            let group =
                carried_str(&target.properties, PropId::ReorderGroup).filter(|s| !s.is_empty())?;
            let mut sources = mounted(&reader).filter(|row| {
                names_list(row, &p.from_list_id)
                    && carried_str(&row.properties, PropId::ReorderGroup).as_ref() == Some(&group)
            });
            let source = sources.next()?;
            if sources.next().is_some() {
                return None;
            }
            source.id
        };

        if session.list_total_count(target_id).is_none() {
            let rows = section_rows(session.core(), &reader, target_id, &p.to_list_id)?;
            let index = rows.iter().position(|r| r.key == p.item_key)?;
            if source_id != target_id
                || !slot_live(&reader, rows[index].grip)
                || p.before_key
                    .as_deref()
                    .is_some_and(|key| !rows.iter().any(|r| r.key == key))
                || rows.get(index + 1).map(|r| r.key) == p.before_key.as_deref()
            {
                return None;
            }
        } else {
            // The full index retains the source even after it scrolls out of view.
            let item = format!("s:{}", p.item_key);
            let before = p.before_key.as_deref().map(|b| format!("s:{b}"));
            let next = session.list_reorder_next_key(source_id, &item)?;
            if before
                .as_ref()
                .is_some_and(|b| !session.list_reorder_has_key(target_id, b))
                || (source_id == target_id && next == before)
                || (source_id != target_id && session.list_reorder_has_key(target_id, &item))
            {
                return None;
            }
            let session = self.session.as_mut()?;
            session.list_remember_reorder_drop(target_id, item.clone(), before);
            if source_id != target_id {
                session.list_remember_reorder_drop(source_id, item, None);
            }
        }

        let item_val = Value::str(&p.item_key);
        let before_val = p
            .before_key
            .as_deref()
            .map_or(Value::NONE, |b| Value::some(Value::str(b)));
        let record_val =
            Value::record(vec![Value::str(&p.from_list_id), Value::str(&p.to_list_id)]);
        Some((target_id, [item_val, before_val, record_val]))
    }
}

fn authored(row: &TextNode) -> Option<String> {
    row.properties.owned(StringProperty::Id).ok().flatten()
}

fn mounted(reader: &ReaderProjection) -> impl Iterator<Item = TextNode> + '_ {
    (0..reader.len()).filter_map(|i| reader.node_at(i))
}

struct SectionRow<'a> {
    grip: SlotId,
    row: SlotId,
    key: &'a str,
}

// The section's card wraps its repeated rows. Read in presentation order,
// including at drop time, so edits during a drag cannot supply stale keys.
fn section_rows<'a>(
    core: &'a exact_core::CoreSession,
    reader: &ReaderProjection,
    list: SlotId,
    id: &str,
) -> Option<Vec<SectionRow<'a>>> {
    let parent = |slot| reader.get(slot)?.layout?.parent;
    let mut keys = alloc::collections::BTreeSet::new();
    let mut card = None;
    let mut rows = Vec::new();
    for entry in reader.preorder(&[list]) {
        let (grip, _) = entry.ok()?;
        if carried_str(&grip.properties, PropId::ReorderFor).as_deref() != Some(id) {
            continue;
        }
        let row = reader.ancestor(grip.id, |slot| {
            parent(slot).and_then(parent).and_then(parent) == Some(list)
        })?;
        let key = exact_core_plan::lists::section_key(core, row)?;
        if *card.get_or_insert(parent(row)?) != parent(row)? || !keys.insert(key) {
            return None;
        }
        rows.push(SectionRow {
            grip: grip.id,
            row,
            key,
        });
    }
    Some(rows)
}

fn slot_live(reader: &ReaderProjection, id: SlotId) -> bool {
    reader
        .ancestor(id, |slot| {
            reader.get(slot).is_none_or(|row| {
                row.layout
                    .is_some_and(|l| l.display == exact_core::style_ir::Display::None)
                    || disabled(&row.properties)
            })
        })
        .is_none()
}

fn disabled(props: &Properties) -> bool {
    props.carried().is_some_and(|set| {
        [PropId::Disabled, PropId::Inert]
            .into_iter()
            .any(|prop| matches!(set.get(prop as u16), Some(ColValue::Bool(true))))
    })
}

fn carried_str(props: &Properties, prop: PropId) -> Option<String> {
    match props.carried()?.get(prop as u16) {
        Some(ColValue::Str(s)) => s.try_string().ok(),
        _ => None,
    }
}

fn carried_num(props: &Properties, prop: PropId) -> Option<f64> {
    match props.carried()?.get(prop as u16) {
        Some(ColValue::Int(n)) => Some(*n as f64),
        Some(ColValue::Float(bits)) => Some(f64::from_bits(*bits)),
        _ => None,
    }
}

#[cfg(exact_native)]
pub(super) fn publish_reorder(
    core: &exact_core_plan::paint::Reader<'_>,
    reader: &ReaderProjection,
    numbers: &exact_core::scene_names::NodeNumbers,
    site_of: impl Fn(SlotId) -> Option<(exact_scene::Kind, exact_core_plan::Site)>,
    sides: &mut exact_scene::Sides,
) {
    use exact_scene::Reorder;
    collect_reorder(
        core,
        reader,
        numbers,
        |id| site_of(id).is_some_and(|(_, s)| s.node_type == NodeType::List as u8),
        |part| {
            let (record, text) = match part {
                ReorderPart::List {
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
                ReorderPart::Row {
                    node,
                    list,
                    index,
                    key,
                } => (Reorder::new(node, 1, list, node, 0, index, 0, 0.), key),
                ReorderPart::Handle {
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
    is_list: impl Fn(SlotId) -> bool,
    mut emit: impl FnMut(ReorderPart),
) {
    let mut lists_with_handles = alloc::collections::BTreeSet::new();
    let mut handles = Vec::new();
    for grip in mounted(reader) {
        let Some(id) = carried_str(&grip.properties, PropId::ReorderFor).filter(|s| !s.is_empty())
        else {
            continue;
        };
        let Some(node) = numbers.held(grip.id) else {
            continue;
        };
        let handle = grip.id;
        let mut item = None;
        let mut blocked = false;
        let mut ancestor = Some(grip);
        while let Some(row) = ancestor {
            blocked |= disabled(&row.properties);
            if item.is_none()
                && carried_str(&row.properties, PropId::ListItemKey)
                    .is_some_and(|s| s.starts_with("s:"))
            {
                item = numbers.held(row.id);
            }
            if row.id != handle && is_list(row.id) && authored(&row).as_ref() == Some(&id) {
                if let Some(list) = numbers.held(row.id) {
                    lists_with_handles.insert(row.id);
                    if let Some(row) = item {
                        handles.push(ReorderPart::Handle {
                            node,
                            list,
                            row,
                            disabled: blocked,
                            id,
                        });
                    }
                }
                break;
            }
            ancestor = row.layout.and_then(|l| reader.get(l.parent?));
        }
    }

    let mut active_lists = alloc::collections::BTreeMap::new();
    for row in mounted(reader).filter(|row| is_list(row.id)) {
        let Some(id) = authored(&row).filter(|s| !s.is_empty()) else {
            continue;
        };
        let group = carried_str(&row.properties, PropId::ReorderGroup).unwrap_or_default();
        if group.is_empty() && !lists_with_handles.contains(&row.id) {
            continue;
        }
        let Some(list_node) = numbers.held(row.id) else {
            continue;
        };
        let Some(total_count) = core.list_total_count(row.id) else {
            let Some(rows) = section_rows(core, reader, row.id, &id) else {
                continue;
            };
            emit(ReorderPart::List {
                node: list_node,
                count: rows.len() as u32,
                first_y: 0.,
                id: id.clone(),
                group,
            });
            for (index, r) in rows.into_iter().enumerate() {
                let (Some(node), Some(grip)) = (numbers.held(r.row), numbers.held(r.grip)) else {
                    continue;
                };
                emit(ReorderPart::Row {
                    node,
                    list: list_node,
                    index: index as u32,
                    key: r.key.to_owned(),
                });
                emit(ReorderPart::Handle {
                    node: grip,
                    list: list_node,
                    row: node,
                    disabled: !slot_live(reader, r.grip),
                    id: id.clone(),
                });
            }
            continue;
        };
        // An empty destination has no mounted wrapper to supply the release target.
        let first_y = if total_count == 0 {
            core.scroll_port(row.id)
                .map_or(0., |port| port.top + port.padding[0])
        } else {
            0.
        };
        emit(ReorderPart::List {
            node: list_node,
            count: total_count,
            first_y,
            id,
            group,
        });
        active_lists.insert(row.id, list_node);
    }

    for row in mounted(reader) {
        let Some(raw_key) = carried_str(&row.properties, PropId::ListItemKey)
            .and_then(|s| s.strip_prefix("s:").map(ToOwned::to_owned))
        else {
            continue;
        };
        let Some(parent_slot) = row.layout.and_then(|l| l.parent) else {
            continue;
        };
        let Some(&list_node) = active_lists.get(&parent_slot) else {
            continue;
        };
        let Some(row_node) = numbers.held(row.id) else {
            continue;
        };
        let logical_index = carried_num(&row.properties, PropId::AccessibilityPosInSet)
            .map(|v| (v as i64).saturating_sub(1).max(0) as u32)
            .unwrap_or(0);
        emit(ReorderPart::Row {
            node: row_node,
            list: list_node,
            index: logical_index,
            key: raw_key,
        });
    }
    handles.into_iter().for_each(emit);
}

#[cfg(all(test, exact_native))]
mod tests;
