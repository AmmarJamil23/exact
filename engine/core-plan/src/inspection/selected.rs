//! Admission helpers for per-node binding checks and repeated box-style summaries.
use super::*;
use exact_core::layout_seam::eligibility::{BoxKind, BoxStyle, BoxSummary};

pub(super) const PAGE: usize = 65536;

#[derive(Default, PartialEq)]
pub(super) struct CheckedBinding {
    pub(super) rule_idx: u32,
    pub(super) literal: Option<translate::Binding>,
    pub(super) computed: bool,
    pub(super) themed_display: bool,
    pub(super) block_choice: Option<bool>,
    pub(super) check_press_target: bool,
    pub(super) percent_block_offset: bool,
    pub(super) border: u8,
    pub(super) written: bool,
    pub(super) node_check: bool,
    pub(super) refused_layout: bool,
    pub(super) refused_axis: Option<&'static str>,
}

pub(super) struct BindingPage {
    pub(super) indices: Vec<u16>,
    pub(super) rows: Vec<CheckedBinding>,
}

const BOX_SLOTS: usize = 512;

pub(super) struct BoxCache {
    slots: [u16; BOX_SLOTS],
    entries: Vec<(u8, Vec<u32>, BoxStyle, Vec<String>)>,
}

impl BoxCache {
    pub(super) fn new() -> Self {
        Self {
            slots: [0; BOX_SLOTS],
            entries: Vec::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn inspect_or_cached(
        &mut self,
        cacheable: bool,
        kind: BoxKind,
        direct_child: bool,
        sig: &[u32],
        zero_minima: bool,
        mut record_gap: impl FnMut(&str),
        build: impl FnOnce(BoxKind, &mut dyn FnMut(String)) -> BoxStyle,
    ) -> BoxSummary {
        let kind_bits = u8::from(kind.text)
            | (u8::from(kind.button) << 1)
            | (u8::from(kind.button_box) << 2)
            | (u8::from(kind.control) << 3)
            | (u8::from(kind.field) << 4)
            | (u8::from(kind.image) << 5)
            | (u8::from(kind.metadata) << 6)
            | (u8::from(kind.image && direct_child) << 7);
        let mut pos = 0;
        if cacheable {
            let h = sig.iter().fold(u64::from(kind_bits), |h, &id| {
                (h ^ u64::from(id)).wrapping_mul(0xbf58_476d_1ce4_e5b9)
            });
            pos = ((h ^ (h >> 31)) as usize) & (BOX_SLOTS - 1);
            while self.slots[pos] != 0 {
                let entry = &self.entries[self.slots[pos] as usize - 1];
                if entry.0 == kind_bits && entry.1 == sig {
                    entry.3.iter().for_each(|key| record_gap(key));
                    return entry.2.summary(zero_minima);
                }
                pos = (pos + 1) & (BOX_SLOTS - 1);
            }
        }
        let store = cacheable && self.entries.len() < BOX_SLOTS / 2;
        let mut gaps = Vec::new();
        let style = build(kind, &mut |key| {
            record_gap(&key);
            if store {
                gaps.push(key);
            }
        });
        let summary = style.summary(zero_minima);
        if store {
            self.slots[pos] = self.entries.len() as u16 + 1;
            self.entries.push((kind_bits, sig.to_vec(), style, gaps));
        }
        summary
    }
}

pub(super) fn needs_node_check<const SELECT: u32>(
    p: &Plan,
    b: &exact_plan::BindingsRow,
    rule: Option<Lower>,
    computed: bool,
) -> bool {
    use vocab::StyleId as S;
    if b.kind == BindingKind::Prop {
        return b.id == vocab::PropId::TransformDragFor as u16;
    }
    const ALWAYS: &[S] = &[
        S::ControlSize,
        S::ClipRule,
        S::FieldSizing,
        S::Resize,
        S::BackgroundImage,
        S::TransformOrigin,
        S::SymbolRendering,
        S::SymbolPalette,
        S::Rotate,
        S::RotateAxis,
        S::LayoutTransition,
    ];
    let sid = S::from_bit(u32::from(b.id));
    #[cfg(any(not(exact_core_product), exact_vectors))]
    if sid == Some(S::Transform) {
        return rule.is_some();
    }
    sid.is_some_and(|s| ALWAYS.contains(&s))
        || (sid == Some(S::FlexDirection) && sites::reverses_scroll(p, b))
        || (SELECT & BOUND_STYLE != 0
            && computed
            && matches!(
                sid,
                Some(S::OverflowX | S::GridTemplateColumns | S::Display)
            ))
        || (const { SELECT & support::PLAIN_TEXT_NONE != 0 }
            && rule.is_some()
            && style_selection::opt_out_row(b.id))
        || (SELECT & HIDDEN_TEXT != 0 && visibility::declaration(b))
}

pub(super) fn valid_clip_rule(
    p: &Plan,
    n: &exact_plan::NodesRow,
    b: &exact_plan::BindingsRow,
) -> bool {
    (n.node_type == vocab::NodeType::Svg as u8 || sites::svg_part(n))
        && literal_value(p, b).is_some_and(|v| matches!(v.as_str(), Some("nonzero" | "evenodd")))
}

#[cfg(not(any(exact_native, exact_core_no_std)))]
pub(super) fn check_sheet_rows(p: &Plan, apple: bool, a: &mut Admission) {
    if !a.used.contains_key("prop.navigationDetent")
        && !a.used.contains_key("prop.navigationGrabber")
    {
        return;
    }
    for node in p.nodes.iter() {
        for b in node.bindings.iter().map(|id| p.binding(id)) {
            if b.kind == BindingKind::Prop {
                native_tables::check_sheet(p, &node, &b, apple, a);
            }
        }
    }
}

pub(super) fn check_window_slots(
    p: &Plan,
    links: &Links,
    a: &mut Admission,
    site: &mut impl FnMut(AdmissionSite, &str),
) {
    let mut filled = alloc::collections::BTreeSet::new();
    let windows = lists::window_arms(p, links, &mut filled);
    for slot in p.component_slots.rows() {
        if let Some(list) = slot
            .arm
            .and_then(|a| windows.get(a.0 as usize).copied().flatten())
            .filter(|_| filled.contains(&slot.def))
        {
            site(AdmissionSite::Node(list), "list.window-slot");
            a.count_str("list.window-slot", 1, false);
        }
    }
}
