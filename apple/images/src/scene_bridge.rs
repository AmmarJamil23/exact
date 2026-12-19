//! CoreEngine-backed companion image/vector scene publisher for Apple image archives.
use exact_apple_session::CoreEngine;
use exact_engine_api::*;
use exact_image_api::ImageSize;
use exact_scene as scene;
use std::collections::BTreeMap;

/// Thin wrapper around `exact_scene_images::Producer` exposing `snapshot()`.
pub struct ImageProducer {
    inner: scene::Producer,
    generation: u32,
    pub(super) taken: bool,
}

impl ImageProducer {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            inner: scene::Producer::new(session, 1)?,
            generation: 1,
            taken: false,
        })
    }

    pub fn snapshot(&self) -> &scene::Snapshot {
        self.inner.snapshot()
    }
}

/// Companion image/vector publisher synchronized with [`CoreEngine`].
pub struct CoreImageScene {
    pub producer: ImageProducer,
    inner_flight: Option<Acknowledgement>,
    inner_shown: Option<(u64, u64)>,
    applied_sizes: BTreeMap<u32, (f32, f32)>,
    bridge_meta: BridgeMeta,
}

impl CoreImageScene {
    pub fn new(session: u64) -> Result<Self, String> {
        Ok(Self {
            producer: ImageProducer::new(session)?,
            inner_flight: None,
            inner_shown: None,
            applied_sizes: BTreeMap::new(),
            bridge_meta: BridgeMeta::new(),
        })
    }

    #[cfg(test)]
    pub fn applied_size(&self, node: u32) -> Option<(f32, f32)> {
        self.applied_sizes.get(&node).copied()
    }

    fn session(&self) -> u64 {
        self.producer.inner.session()
    }

    // Unlike input observations, commands belong only to an accepted image frame.
    pub(super) fn command_receipt(&self, mut ack: Acknowledgement) -> Option<Acknowledgement> {
        let h = self.producer.snapshot().header;
        if self.producer.taken
            || !self.producer.inner.based()
            || ack != Acknowledgement::new(h.session, h.revision, h.generation)
        {
            return None;
        }
        ack.revision = self.inner_revision(ack.revision)?;
        Some(ack)
    }

    pub(super) fn inner_revision(&self, outer: u64) -> Option<u64> {
        self.inner_shown
            .filter(|&(shown_outer, _)| shown_outer == outer)
            .map(|(_, inner)| inner)
            .or_else(|| {
                self.inner_flight
                    .filter(|_| self.producer.snapshot().header.revision == outer)
                    .map(|ack| ack.revision)
            })
    }

    pub fn take(&mut self, engine: &mut CoreEngine) -> Result<Option<scene::Revision>, String> {
        self.take_with_access(engine, false)
    }

    pub fn project_live(&self, engine: &CoreEngine) -> Result<Option<scene::Tables>, String> {
        let Some(core_tables) = engine.project_tables()? else {
            return Ok(None);
        };
        let (images, vectors) = engine.image_and_vector_rows()?;
        convert_tables(&self.bridge_meta, core_tables, &images, &vectors, true).map(Some)
    }

    pub fn take_with_access(
        &mut self,
        engine: &mut CoreEngine,
        accessible: bool,
    ) -> Result<Option<scene::Revision>, String> {
        self.take_inner(engine, accessible, false)
    }

    #[cfg(feature = "reports")]
    pub fn take_paired_with_access(
        &mut self,
        engine: &mut CoreEngine,
        accessible: bool,
    ) -> Result<Option<scene::Revision>, String> {
        self.take_inner(engine, accessible, true)
    }

    fn take_inner(
        &mut self,
        engine: &mut CoreEngine,
        accessible: bool,
        paired: bool,
    ) -> Result<Option<scene::Revision>, String> {
        if self.producer.taken {
            return Ok(None);
        }
        let inner = engine.take_revision()?.map(|rev| {
            let h = rev.header;
            Acknowledgement::new(h.session, h.revision, h.generation)
        });
        if let Some(ack) = inner {
            if self.producer.generation != ack.generation {
                self.producer.inner = scene::Producer::new(ack.session, ack.generation)?;
                self.producer.generation = ack.generation;
            }
        } else if self.producer.snapshot().header.revision != 0 {
            return Ok(None);
        }
        let Some((core_tables, images, vectors, list_parents)) =
            engine.project_companion_snapshot()?
        else {
            return Ok(None);
        };
        let tables = convert_tables(
            &self.bridge_meta,
            core_tables,
            &images,
            &vectors,
            accessible,
        )?;
        #[allow(unused_mut)]
        let mut rev = match self.producer.inner.walked(tables)? {
            Some(rev) => rev,
            #[cfg(exact_native)]
            None if engine.has_in_flight_commands() => self.producer.inner.effect_revision()?,
            None => {
                if let Some(ack) = inner {
                    let _ = engine.acknowledge(ack);
                    self.inner_shown =
                        Some((self.producer.snapshot().header.revision, ack.revision));
                }
                return Ok(None);
            }
        };
        #[cfg(feature = "reports")]
        if paired && rev.header.whole == 0 && !rev.removals.is_empty() && !list_parents.is_empty() {
            if let Some(held) = self.producer.inner.acknowledged_tables() {
                rev.replaces =
                    scene::row_pairs::collect_from_revision(held, &rev, &list_parents, None);
            }
        }
        #[cfg(not(feature = "reports"))]
        let _ = (paired, list_parents);
        self.inner_flight = inner;
        self.producer.taken = true;
        Ok(Some(rev))
    }

    fn check_flight(&self, a: Acknowledgement) -> Result<(), Verdict> {
        if a.session != self.session() {
            return Err(Verdict::WrongSession);
        }
        let h = self.producer.snapshot().header;
        let generation = self
            .inner_flight
            .map_or(h.generation, |inner| inner.generation);
        if !self.producer.taken || a.revision != h.revision || a.generation != generation {
            return Err(Verdict::OutOfOrder);
        }
        Ok(())
    }

    fn acknowledge_with<T: Default>(
        &mut self,
        a: Acknowledgement,
        apply: impl FnOnce(Acknowledgement) -> Result<T, Verdict>,
    ) -> Result<T, Verdict> {
        self.check_flight(a)?;
        let scene_ack = scene::Acknowledgement::new(a.session, a.revision, a.generation);
        self.producer
            .inner
            .acknowledge(&scene_ack)
            .map_err(|_| Verdict::OutOfOrder)?;
        let value = if let Some(inner) = self.inner_flight {
            let value = apply(inner)?;
            self.inner_shown = Some((a.revision, inner.revision));
            self.inner_flight = None;
            value
        } else {
            T::default()
        };
        self.producer.taken = false;
        Ok(value)
    }

    pub fn acknowledge(&mut self, engine: &mut CoreEngine, a: Acknowledgement) -> Verdict {
        self.acknowledge_with(a, |inner| match engine.acknowledge(inner) {
            Verdict::Accepted => Ok(()),
            other => Err(other),
        })
        .err()
        .unwrap_or(Verdict::Accepted)
    }

    #[cfg(exact_native)]
    pub fn acknowledge_dialogs(
        &mut self,
        engine: &mut CoreEngine,
        a: Acknowledgement,
    ) -> Result<Vec<DialogCommand>, Verdict> {
        self.acknowledge_with(a, |inner| engine.acknowledge_dialogs(inner))
    }

    #[cfg(exact_native)]
    pub fn set_presented_dialogs(&mut self, engine: &mut CoreEngine, open: &[Node]) {
        engine.set_presented_dialogs(open);
    }

    pub fn refuse(&mut self, engine: &mut CoreEngine, a: Acknowledgement) -> Verdict {
        if let Err(v) = self.check_flight(a) {
            return v;
        }
        if let Some(inner) = self.inner_flight {
            let v = engine.refuse(inner);
            if v != Verdict::Accepted {
                return v;
            }
            self.inner_flight = None;
        }
        self.producer.inner.refused();
        self.producer.taken = false;
        Verdict::Accepted
    }

    pub fn sizes<const SEED: u8>(
        &mut self,
        engine: &mut CoreEngine,
        sizes: &[ImageSize],
    ) -> Verdict {
        if sizes.is_empty() {
            return Verdict::Idle;
        }
        let header = self.producer.snapshot().header;
        if sizes.iter().any(|s| s.session != header.session) {
            return Verdict::WrongSession;
        }
        let verdict =
            engine.image_sizes_for_scene(header.session, header.revision, header.generation, sizes);
        if verdict == Verdict::Accepted {
            for size in sizes {
                if size.source.is_empty() {
                    self.applied_sizes.remove(&size.node);
                } else {
                    self.applied_sizes
                        .insert(size.node, (size.width, size.height));
                }
            }
        }
        verdict
    }

    pub fn dispatch_shown(
        &self,
        engine: &mut CoreEngine,
        shown: ShownIdentity,
        target: exact_core_scene::Target,
        event: Event,
        #[cfg(exact_native)] secure: bool,
    ) -> Verdict {
        if shown.construction.session != self.session() {
            return Verdict::WrongSession;
        }
        let held = scene::Target::new(target.revision, target.node, target.generation);
        let live_ok = self.producer.snapshot().resolve(&held).is_ok()
            && engine.node_generation(target.node) == Some(target.generation);
        #[cfg(exact_native)]
        let use_shown = secure
            || matches!(
                event,
                Event::Native { .. } | Event::Submit { .. } | Event::Observed { .. }
            );
        #[cfg(not(exact_native))]
        let use_shown = matches!(event, Event::Observed { .. });
        if !use_shown {
            if engine.posted_len() != 0 {
                return Verdict::OutOfOrder;
            }
            if !live_ok {
                return Verdict::Dropped;
            }
            let posted = engine.post(event);
            if posted != Verdict::Queued {
                return posted;
            }
            return engine.run();
        }
        let Some(inner_rev) = self.inner_revision(target.revision) else {
            return Verdict::Dropped;
        };
        #[cfg(exact_native)]
        let mut event = event;
        #[cfg(exact_native)]
        if let Event::Native { target, .. } | Event::Submit { target } = &mut event {
            target.revision = inner_rev;
        }
        #[cfg(exact_native)]
        let input: ShownInput = match event {
            Event::Text { node, text } => ShownInput::text(node, text, secure),
            Event::Native {
                target: inner_target,
                kind: exact_core_scene::NativeEvent::Key,
                value,
                ..
            } => ShownInput::key(inner_target, value, secure),
            other => ShownInput::from(other),
        };
        #[cfg(not(exact_native))]
        let input = ShownInput::from(event);
        let posted = engine.post_shown(shown, inner_rev, target.generation, input);
        if posted != Verdict::Queued {
            return posted;
        }
        engine.run()
    }

    #[cfg(any(feature = "reports", test))]
    pub fn scroll_target<const ALLOW_OLD: bool>(
        &self,
        engine: &CoreEngine,
        t: exact_core_scene::Target,
    ) -> Result<bool, String> {
        let shown = self.producer.snapshot();
        if !(t.revision == shown.header.revision
            || ALLOW_OLD && t.revision != 0 && t.revision < shown.header.revision)
            || shown.inert(t.node)
            || !shown.item(t.node).is_some_and(|item| {
                item.node.generation == t.generation && item.node.flags & scene::flag::SCROLLS != 0
            })
        {
            return Ok(false);
        }
        let Some(core_tables) = engine.project_tables()? else {
            return Ok(false);
        };
        if ALLOW_OLD {
            return Ok(true);
        }
        if !engine.image_scroll_visible(t.node, t.generation) {
            return Ok(false);
        }
        // Earlier actions in this flush can change an unrelated label. Check
        // the scroller and its rows in preorder without rebuilding image tables.
        let mut items = core_tables
            .items
            .iter()
            .skip_while(|item| item.node.node != t.node);
        let mut remaining = 1;
        while remaining != 0 {
            let Some(item) = items.next() else {
                return Ok(false);
            };
            let Some(presented) = shown.item(item.node.node) else {
                return Ok(false);
            };
            if item.node.generation != presented.node.generation
                || item.children != presented.children
                || item.node.width != presented.node.width
                || item.node.height != presented.node.height
                || core_tables
                    .sides
                    .scroll_extents
                    .get(&u64::from(item.node.node))
                    .map(|(r, _)| (r.width, r.height))
                    != shown
                        .row::<scene::ScrollExtent>(item.node.node)
                        .map(|(r, _)| (r.width, r.height))
            {
                return Ok(false);
            }
            remaining = remaining - 1 + item.children.len();
        }
        Ok(true)
    }
}

impl exact_apple_session::LifecyclePublisher<CoreEngine> for CoreImageScene {
    type Publication = scene::Revision;
    const SCOPED_INPUT: bool = false;

    fn run(&mut self, engine: &mut CoreEngine) -> Verdict {
        engine.run()
    }

    fn take(&mut self, engine: &mut CoreEngine) -> Result<Option<Self::Publication>, String> {
        self.take_with_access(engine, false)
    }

    fn acknowledge(&mut self, engine: &mut CoreEngine, shown: Acknowledgement) -> Verdict {
        CoreImageScene::acknowledge(self, engine, shown)
    }

    fn refuse(&mut self, engine: &mut CoreEngine, shown: Acknowledgement) -> Verdict {
        CoreImageScene::refuse(self, engine, shown)
    }
}

struct BridgeMeta {
    kind_lut: [u32; 128],
    table_map: [Option<(u32, &'static exact_core_scene::RecordLayout)>; 128],
    compatible: bool,
}

fn layouts_equal(a: &exact_core_scene::RecordLayout, b: &scene::RecordLayout) -> bool {
    a.stride == b.stride
        && a.align == b.align
        && a.padding == b.padding
        && a.fields.len() == b.fields.len()
        && a.fields
            .iter()
            .zip(b.fields)
            .all(|(x, y)| x.name == y.name && x.offset == y.offset && x.width == y.width)
}

impl BridgeMeta {
    fn new() -> Self {
        let kind_lut = std::array::from_fn(|i| {
            exact_core_scene::Kind::of(i as u32)
                .and_then(|c| scene::Kind::named(c.name()))
                .map_or(i as u32, |s| s as u32)
        });
        let mut compatible = exact_core_scene::RECORD_LAYOUTS.iter().all(|src| {
            scene::RECORD_LAYOUTS
                .iter()
                .find(|d| d.name == src.name)
                .is_none_or(|dst| layouts_equal(src, dst))
        });
        let mut table_map = [None; 128];
        if compatible {
            struct Collect<'a>(
                &'a mut [Option<(u32, &'static exact_core_scene::RecordLayout)>; 128],
                &'a mut bool,
            );
            impl exact_core_scene::Visit for Collect<'_> {
                fn side<R: exact_core_scene::Side>(&mut self) {
                    let (idx, name) = (R::TABLE as usize, R::TABLE.name());
                    let Some(dst) = scene::Table::named(name) else {
                        return;
                    };
                    match exact_core_scene::RECORD_LAYOUTS
                        .iter()
                        .find(|l| l.name == name)
                    {
                        Some(l) if idx < self.0.len() => self.0[idx] = Some((dst as u32, l)),
                        _ => *self.1 = false,
                    }
                }
            }
            exact_core_scene::each_side(&mut Collect(&mut table_map, &mut compatible));
        }
        Self {
            kind_lut,
            table_map,
            compatible,
        }
    }
}

#[cold]
fn convert_sides_json(core_sides: &exact_core_scene::Sides) -> Result<scene::Sides, String> {
    let mut base = serde_json::to_value(scene::Sides::default()).map_err(|e| e.to_string())?;
    let src = serde_json::to_value(core_sides).map_err(|e| e.to_string())?;
    if let (Some(dst_map), Some(src_map)) = (base.as_object_mut(), src.as_object()) {
        for (k, v) in src_map {
            if dst_map.contains_key(k) {
                dst_map.insert(k.clone(), v.clone());
            }
        }
    }
    serde_json::from_value(base).map_err(|e| e.to_string())
}

fn convert_sides(
    meta: &BridgeMeta,
    mut core_sides: exact_core_scene::Sides,
) -> Result<scene::Sides, String> {
    if !meta.compatible {
        return convert_sides_json(&core_sides);
    }
    let mut dst_sides = scene::Sides::default();
    struct Transfer<'a>(
        &'a BridgeMeta,
        &'a mut exact_core_scene::Sides,
        &'a mut scene::Sides,
    );
    impl exact_core_scene::Visit for Transfer<'_> {
        fn side<R: exact_core_scene::Side>(&mut self) {
            let src_rows = R::of_mut(self.1);
            if src_rows.is_empty() {
                return;
            }
            let Some((dst_table, layout)) = self.0.table_map[R::TABLE as usize] else {
                return;
            };
            struct CopyInto<'a, R: exact_core_scene::Side>(
                u32,
                &'static exact_core_scene::RecordLayout,
                &'a mut exact_core_scene::Rows<R>,
                &'a mut scene::Sides,
            );
            impl<R: exact_core_scene::Side> scene::Visit for CopyInto<'_, R> {
                fn side<S: scene::Side>(&mut self) {
                    if S::TABLE as u32 != self.0 {
                        return;
                    }
                    let dst_rows = S::of_mut(self.3);
                    let (no_pad, stride, fields) = (
                        self.1.padding.is_empty(),
                        std::mem::size_of::<R>(),
                        self.1.fields,
                    );
                    for (&key, (src_row, text)) in self.2.iter_mut() {
                        let mut dst_row = S::default();
                        let (sp, dp) = (
                            (src_row as *const R).cast::<u8>(),
                            (&mut dst_row as *mut S).cast::<u8>(),
                        );
                        // SAFETY: `BridgeMeta::new()` verified identical `#[repr(C)]` stride,
                        // alignment, padding, and field layouts for all shared records.
                        unsafe {
                            if no_pad {
                                std::ptr::copy_nonoverlapping(sp, dp, stride);
                            } else {
                                for f in fields {
                                    std::ptr::copy_nonoverlapping(
                                        sp.add(f.offset),
                                        dp.add(f.offset),
                                        f.width,
                                    );
                                }
                            }
                        }
                        dst_rows.insert(key, (dst_row, std::mem::take(text)));
                    }
                }
            }
            scene::each_side(&mut CopyInto(dst_table, layout, src_rows, self.2));
        }
    }
    exact_core_scene::each_side(&mut Transfer(meta, &mut core_sides, &mut dst_sides));
    Ok(dst_sides)
}

fn convert_tables(
    meta: &BridgeMeta,
    core: exact_core_scene::Tables,
    images: &[exact_apple_session::ImageNodeRow],
    vectors: &[exact_apple_session::VectorNodeRow],
    accessible: bool,
) -> Result<scene::Tables, String> {
    let mut sides = convert_sides(meta, core.sides)?;
    if !accessible {
        for (authored, _) in sides.roles.values_mut() {
            (authored.state, authored.value) = (0, 0);
        }
    }
    let mut image_flags: Vec<(u32, bool)> = images.iter().map(|r| (r.node, r.lazy)).collect();
    image_flags.sort_unstable_by_key(|&(n, _)| n);
    let mut items = Vec::with_capacity(core.items.len());
    for item in core.items {
        let s = item.node;
        let mut node = scene::Node {
            node: s.node,
            generation: s.generation,
            kind: s.kind,
            flags: s.flags,
            x: s.x,
            y: s.y,
            width: s.width,
            height: s.height,
            children_offset: s.children_offset,
            children_count: s.children_count,
        };
        if let Ok(idx) = image_flags.binary_search_by_key(&node.node, |&(n, _)| n) {
            node.kind = scene::Kind::Image as u32;
            node.flags |= scene::Kind::Image.flags();
            if image_flags[idx].1 {
                node.flags |= scene::flag::IMAGELAZY;
            }
        } else {
            node.kind = meta
                .kind_lut
                .get(node.kind as usize)
                .copied()
                .unwrap_or_else(|| {
                    exact_core_scene::Kind::of(node.kind)
                        .and_then(|k| scene::Kind::named(k.name()))
                        .map_or(node.kind, |k| k as u32)
                });
        }
        items.push(scene::Item {
            node,
            children: item.children,
        });
    }
    for row in images {
        sides.images.insert(
            u64::from(row.node),
            (
                scene::ImageSource::new(row.node, row.kind),
                row.source.clone(),
            ),
        );
        if let Some(style) = scene::ImageStyle::for_image(
            row.node,
            row.fit,
            row.extend,
            row.tint,
            if row.kind == 2 {
                row.tint_role.unwrap_or(0).into()
            } else {
                0
            },
            row.symbol_rendering,
            row.palette.as_deref().unwrap_or_default(),
        ) {
            sides
                .imagery
                .insert(u64::from(row.node), (style, String::new()));
        }
    }
    #[cfg(exact_vectors)]
    for row in vectors {
        // Keep the parsed path from the same core revision as the projected paint.
        let path = sides
            .vectors
            .remove(&u64::from(row.node))
            .map(|(_, path)| path)
            .unwrap_or_default();
        sides.vectors.insert(
            u64::from(row.node),
            (
                scene::VectorPaint::new(
                    row.node,
                    row.site,
                    row.current.0,
                    row.current.1,
                    row.current.2,
                    row.fill.0,
                    row.fill.1,
                    row.fill.2,
                    row.stroke.0,
                    row.stroke.1,
                    row.stroke.2,
                    f32::from_bits(row.metrics[0]),
                    f32::from_bits(row.metrics[1]),
                    f32::from_bits(row.metrics[2]),
                ),
                path,
            ),
        );
    }
    #[cfg(not(exact_vectors))]
    let _ = vectors;
    Ok(scene::Tables {
        roots: core.roots,
        items,
        sides,
    })
}

#[cfg(all(test, feature = "reports"))]
mod row_pairs_tests {
    use super::*;

    struct Fixed;
    impl Platform for Fixed {
        fn measure(&self, text: &str, size: f32, _: f32) -> Metrics {
            Metrics::new((text.len() as f32) * (size / 2.), size, size * 0.75)
        }
    }

    #[test]
    fn take_paired_emits_image_list_pairs_while_take_with_access_emits_none_and_fields_stay_unpaired(
    ) {
        let cards_src = include_str!("../../tool/tests/list/row_recycle/cards.contract");
        let cards_plan = contract::compile(cards_src).unwrap().encode();
        let viewport = Viewport {
            width: 390.,
            height: 844.,
            font: 17.,
        };
        let mut engine =
            exact_apple_session::core_engine(&cards_plan, 77, Box::new(Fixed), viewport).unwrap();
        assert_eq!(engine.open("/").unwrap(), "/");
        let mut companion = CoreImageScene::new(77).unwrap();

        // First revision is whole: 0 pairs.
        let whole = companion
            .take_paired_with_access(&mut engine, false)
            .unwrap()
            .expect("initial image scene");
        assert_eq!(whole.header.whole, 1);
        assert!(whole.replaces.is_empty());
        let h = whole.header;
        assert_eq!(
            companion.acknowledge(
                &mut engine,
                Acknowledgement::new(h.session, h.revision, h.generation)
            ),
            Verdict::Accepted
        );

        // Scroll to swap rows: `take_paired_with_access` must emit pairs over `Kind::Image` subtrees.
        let list_id = companion
            .producer
            .snapshot()
            .tables()
            .items
            .iter()
            .find(|i| i.node.flags & scene::flag::SCROLLS != 0)
            .expect("list scroller")
            .node
            .node;
        let list_gen = companion
            .producer
            .snapshot()
            .item(list_id)
            .unwrap()
            .node
            .generation;
        let value = "640".as_bytes().to_vec();
        let record = exact_core_scene::Observation {
            session: h.session,
            revision: h.revision,
            generation: h.generation,
            node: list_id,
            node_generation: list_gen,
            interaction: 0,
            kind: exact_core_scene::Observed::Scroll as u32,
            phase: exact_core_scene::Phase::Changed as u32,
            value_offset: 0,
            value_count: value.len() as u32,
        };
        assert_eq!(
            engine.post(Event::Observed { record, value }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);

        let delta = companion
            .take_paired_with_access(&mut engine, false)
            .unwrap()
            .expect("paired image delta");
        assert_eq!(delta.header.whole, 0);
        assert!(
            !delta.replaces.is_empty(),
            "CoreImageScene::take_paired_with_access must emit row pairs for cards.contract"
        );
        assert!(
            delta
                .nodes
                .iter()
                .any(|n| n.kind == scene::Kind::Image as u32),
            "companion revision must carry Kind::Image nodes"
        );
        let dh = delta.header;
        assert_eq!(
            companion.acknowledge(
                &mut engine,
                Acknowledgement::new(dh.session, dh.revision, dh.generation)
            ),
            Verdict::Accepted
        );

        // Unpaired `take_with_access` must emit 0 pairs on the next scroll.
        let list_gen2 = companion
            .producer
            .snapshot()
            .item(list_id)
            .unwrap()
            .node
            .generation;
        let value2 = "1280".as_bytes().to_vec();
        let record2 = exact_core_scene::Observation {
            session: dh.session,
            revision: dh.revision,
            generation: dh.generation,
            node: list_id,
            node_generation: list_gen2,
            interaction: 0,
            kind: exact_core_scene::Observed::Scroll as u32,
            phase: exact_core_scene::Phase::Changed as u32,
            value_offset: 0,
            value_count: value2.len() as u32,
        };
        assert_eq!(
            engine.post(Event::Observed {
                record: record2,
                value: value2,
            }),
            Verdict::Queued
        );
        assert_eq!(engine.run(), Verdict::Accepted);
        let unpaired = companion
            .take_with_access(&mut engine, false)
            .unwrap()
            .expect("unpaired image delta");
        assert_eq!(unpaired.header.whole, 0);
        assert!(
            unpaired.replaces.is_empty(),
            "unpaired take_with_access must emit 0 pairs"
        );
    }
}
