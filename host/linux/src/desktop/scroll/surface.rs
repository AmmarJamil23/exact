//! Paint simple rows in the scroll layer. Keep the mounted identities independent
//! of the layouts used to draw the current viewport.
use super::*;
use exact_scene::Role;

struct Batch {
    controls: std::vec::IntoIter<Control>,
    input: Sender<Action>,
    axis: Adjustment,
}

#[derive(Default)]
pub(super) struct Surface {
    batch: RefCell<Option<Batch>>,
    native: Cell<bool>,
    current: RefCell<Option<Current>>,
    live: RefCell<Vec<(Target, Native)>>,
    slots: RefCell<Vec<Option<Slot>>>,
    sources: RefCell<raster::Sources>,
    mounts: native::Mounts,
    pressed: Cell<Option<Target>>,
    held: glib::WeakRef<Button>,
    pending: RefCell<Option<(Target, glib::SourceId)>>,
}

struct Current {
    row: (Target, Native),
    button: (Target, Native),
}

impl Current {
    fn matches(&self, pair: &[Control]) -> bool {
        self.row.0 == pair[0].target && self.button.0 == pair[1].target
    }

    fn retire(self, layer: &Layer) {
        if self.button.1.widget.is_focus() {
            retire_press(&self.button.1.widget, layer.upcast_ref());
        }
        layer.remove(&self.row.1.widget);
    }
}

struct Slot {
    layout: pango::Layout,
    run: text::Run,
    title: String,
}

fn plain(c: &Control) -> bool {
    #[cfg(feature = "transfers")]
    if c.transfer.is_some() {
        return false;
    }
    #[cfg(all(feature = "commands", feature = "origin"))]
    if c.link.is_some() {
        return false;
    }
    c.enabled
        && !c.hidden
        && !c.modal
        && c.state == 0
        && c.sticky.is_none()
        && c.handle.is_none()
        && c.menu.is_none()
        && c.material.is_none()
        && c.port.is_none()
        && c.meta.opacity == 1.
        && !c.meta.has_hover
        && !c.meta.has_gesture
        && !c.meta.has_key
        && !c.meta.height_owner
        && !c.meta.height_drag
        && c.meta.popover.is_none()
        && !c.meta.toggle
        && !c.meta.pointer_ignored
        && !c.meta.negative_tab_index
        && !c.meta.retain_focus
        && c.meta.href.is_none()
        && c.meta.translation.is_none()
        && c.meta.scale.is_none()
        && c.meta.live.is_none()
        && c.meta.aria_keyshortcuts.is_none()
        && c.meta.dialog_command.is_none()
        && !c.meta.has_submit
        && !c.meta.role_log
}

fn eligible(owner: Target, controls: &[Control]) -> bool {
    let Some(first) = controls.first() else {
        return false;
    };
    let w = first.rect.w;
    let h = first.rect.h;
    if w <= 0 || h <= 0 || controls.len() % 2 != 0 {
        return false;
    }
    let mut y = first.rect.y;
    for pair in controls.chunks_exact(2) {
        let (row, button) = (&pair[0], &pair[1]);
        if row.parent != Some(owner)
            || !native::plain_row(row)
            || !plain(row)
            || row.background.is_some()
            || row.symbol.is_some()
            || row.photo.is_some()
            || row.graphic.is_some()
            || row.rect != crate::Rect::new(0, y, w, h)
            || button.parent != Some(row.target)
            || button.role != Role::Button
            || button.kind != Kind::Pressable
            || button.group
            || !plain(button)
            || button.rect != crate::Rect::new(0, 0, w, h)
            || button.runs.len() != 1
            || !native::plain_caption(button)
            || !native::solid(button).is_some_and(|rgba| rgba & 255 == 255)
        {
            return false;
        }
        let Some(next) = y.checked_add(h) else {
            return false;
        };
        y = next;
    }
    true
}

impl Scroll {
    pub(in crate::desktop) fn collect_rows(&self) -> Vec<(Target, Native)> {
        let layer = self.content.downcast_ref::<Layer>().unwrap();
        layer
            .imp()
            .surface
            .get()
            .map(|s| s.live.take())
            .unwrap_or_default()
    }

    pub(in crate::desktop) fn project_rows(
        &self,
        owner: Target,
        controls: &mut std::vec::IntoIter<Control>,
        input: &Sender<Action>,
        allow: bool,
        old: &mut HashMap<Target, Native>,
    ) {
        let layer = self.content.downcast_ref::<Layer>().unwrap();
        if layer.imp().surface.get().is_some_and(|s| s.native.get()) {
            return;
        }
        if !allow || !eligible(owner, controls.as_slice()) {
            // Reconcile through the same controls as an accessibility request.
            // The click that changed the template can still own keyboard focus.
            layer.realize_rows();
            old.extend(self.collect_rows());
            return;
        }
        let axis = self.window.vadjustment();
        let s = layer.imp().surface.get_or_init(|| {
            let weak = layer.downgrade();
            axis.connect_value_changed(move |_| {
                if let Some(layer) = weak.upgrade().filter(|l| !l.surface().native.get()) {
                    layer.queue_draw();
                }
            });
            layer.listen();
            Box::default()
        });
        if let Some(down) = s.pressed.get() {
            if !controls.as_slice().iter().any(|c| c.target == down) {
                s.pressed.set(None);
            }
        }
        // A newly selected button replaces the current one on this frame.
        // Updating the old button would style it just before removing it.
        let next = s.cancel_focus().filter(|t| {
            layer.is_mapped()
                && controls
                    .as_slice()
                    .chunks_exact(2)
                    .any(|pair| pair[1].target == *t)
        });
        if next.is_none() {
            if let Some(mut cur) = s.current.take() {
                if let Some(pair) = controls.as_slice().chunks_exact(2).find(|p| cur.matches(p)) {
                    cur.row.1.apply(&pair[0], 0, &mut s.sources.borrow_mut());
                    cur.button.1.apply(&pair[1], 0, &mut s.sources.borrow_mut());
                    place(layer.upcast_ref(), &cur.row.1.widget, pair[0].rect);
                    s.current.replace(Some(cur));
                } else {
                    cur.retire(layer);
                }
            }
        }
        s.batch.replace(Some(Batch {
            controls: std::mem::take(controls),
            input: input.clone(),
            axis,
        }));
        if let Some(target) = next {
            layer.focus_selection(target);
        }
        layer.queue_draw();
    }
}

impl Layer {
    fn surface(&self) -> &Surface {
        self.imp().surface.get().expect("list controller")
    }

    pub(super) fn realize_rows(&self) {
        let Some(s) = self.imp().surface.get() else {
            return;
        };
        let Some(batch) = s.batch.take() else { return };
        s.native.set(true);
        let down = s.pressed.take();
        s.slots.borrow_mut().clear();
        let mut current = s.current.take();
        let focus = s.cancel_focus();
        let mut selected = None;
        let mut after = None;
        for pair in batch.controls.as_slice().chunks_exact(2) {
            let item = if current.as_ref().is_some_and(|c| c.matches(pair)) {
                current.take().unwrap()
            } else {
                self.mount_pair(pair, &batch.input)
            };
            if down == Some(item.button.0) {
                // A query can expose this button between pointer down and up.
                // Only that widget can finish the layer's gesture.
                s.held.set(item.button.1.widget.downcast_ref::<Button>());
            }
            if focus == Some(item.button.0) {
                selected = Some(item.button.1.widget.clone());
            }
            let widget = &item.row.1.widget;
            if widget.prev_sibling() != after {
                widget.insert_after(self, after.as_ref());
            }
            after = Some(widget.clone());
            s.live.borrow_mut().extend([item.row, item.button]);
        }
        if let Some(old) = current {
            old.retire(self);
        }
        self.place_rows();
        if let Some(button) = selected {
            button.grab_focus();
        }
    }

    fn mount_pair(&self, pair: &[Control], input: &Sender<Action>) -> Current {
        let s = self.surface();
        let serial = Rc::new(Cell::new(0));
        let create = |c: &Control| {
            let mut n = Native::create(
                c,
                input.clone(),
                serial.clone(),
                &s.mounts,
                #[cfg(feature = "providers")]
                &views::Registry::default(),
            )
            .expect("simple list control");
            n.apply(c, 0, &mut s.sources.borrow_mut());
            n
        };
        let row = create(&pair[0]);
        let button = create(&pair[1]);
        let fixed = row.widget.downcast_ref::<Fixed>().unwrap();
        button.widget.set_parent(fixed);
        self.put(fixed, 0., f64::from(pair[0].rect.y));
        Current {
            row: (pair[0].target, row),
            button: (pair[1].target, button),
        }
    }

    fn place_rows(&self) {
        // Focus must see the displayed document coordinates immediately.
        // A newly attached child otherwise starts at the viewport origin.
        if let Some(layout) = self.layout_manager() {
            layout.allocate(self, self.width(), self.height(), self.baseline());
        }
        self.queue_draw();
    }

    fn focus_selection(&self, target: Target) {
        let s = self.surface();
        if !self.is_mapped() {
            return;
        }
        let Some(batch) = s.batch.take() else { return };
        let item = batch
            .controls
            .as_slice()
            .chunks_exact(2)
            .find(|p| p[1].target == target)
            .map(|pair| self.mount_pair(pair, &batch.input));
        s.batch.replace(Some(batch));
        let Some(item) = item else { return };
        let button = item.button.1.widget.clone().downcast::<Button>().unwrap();
        let old = s.current.replace(Some(item));
        self.place_rows();
        button.grab_focus();
        if let Some(old) = old {
            old.retire(self);
        }
    }

    fn listen(&self) {
        let click = gtk4::GestureClick::new();
        click.set_button(1);
        click.connect_pressed(|click, _, x, y| {
            let Some(layer) = click.widget().and_downcast::<Layer>() else {
                return;
            };
            let s = layer.surface();
            s.held.set(None);
            if s.native.get() {
                return;
            }
            s.pressed.set(None);
            let next = s.hit(x, y);
            if s.current
                .borrow()
                .as_ref()
                .is_some_and(|c| Some(c.button.0) == next)
            {
                return;
            }
            s.pressed.set(next);
        });
        click.connect_released(|click, _, x, y| {
            let Some(layer) = click.widget().and_downcast::<Layer>() else {
                return;
            };
            let s = layer.surface();
            if let Some(button) = s.held.upgrade() {
                s.held.set(None);
                if button.is_sensitive()
                    && layer.pick(x, y, gtk4::PickFlags::DEFAULT).as_ref()
                        == Some(button.upcast_ref())
                {
                    button.grab_focus();
                    button.emit_clicked();
                }
                return;
            }
            let Some(target) = s.pressed.take() else {
                return;
            };
            if s.hit(x, y) != Some(target) {
                return;
            }
            let Some(input) = s.batch.borrow().as_ref().map(|b| b.input.clone()) else {
                return;
            };
            if input.send(Action::Press(target)).is_err() {
                return;
            }
            // Mount on publication. Mounting now paints the previous selection
            // and can postpone the new one by a whole refresh.
            s.cancel_focus();
            let weak = layer.downgrade();
            let interval = layer
                .frame_clock()
                .map(|c| c.refresh_info(glib::monotonic_time()).0)
                .filter(|t| *t > 0)
                .unwrap_or(16667);
            // A press that publishes nothing still needs keyboard focus.
            let id = glib::timeout_add_local_once(
                std::time::Duration::from_micros(interval as u64),
                move || {
                    if let Some(layer) = weak.upgrade() {
                        layer.surface().pending.take();
                        layer.focus_selection(target);
                    }
                },
            );
            s.pending.replace(Some((target, id)));
        });
        click.connect_cancel(|click, _| {
            if let Some(layer) = click.widget().and_downcast::<Layer>() {
                layer.surface().pressed.take();
                layer.surface().held.set(None);
            }
        });
        self.add_controller(click);
    }
}

impl Surface {
    fn cancel_focus(&self) -> Option<Target> {
        let (target, id) = self.pending.take()?;
        id.remove();
        Some(target)
    }

    fn hit(&self, x: f64, y: f64) -> Option<Target> {
        let guard = self.batch.borrow();
        let rows = guard.as_ref()?.controls.as_slice();
        let rect = rows.first()?.rect;
        if !x.is_finite() || !y.is_finite() || x < 0. || x >= rect.w as f64 || y < rect.y as f64 {
            return None;
        }
        let index = ((y - rect.y as f64) / rect.h as f64).floor() as usize;
        Some(rows.get(index.checked_mul(2)?.checked_add(1)?)?.target)
    }

    pub(super) fn paint(&self, layer: &Layer, snapshot: &gtk4::Snapshot) -> bool {
        let batch = self.batch.borrow();
        let Some(batch) = batch.as_ref() else {
            return false;
        };
        let top = layer.imp().rows.visible(&batch.axis);
        let bottom = top + batch.axis.page_size().max(1.);
        let mut slots = self.slots.borrow_mut();
        let rows = batch.controls.as_slice();
        let height = rows[0].rect.h;
        // Keep each overlapping row in its own slot in both directions.
        // A partially clipped row can appear at each edge of the page.
        let needed = ((bottom - top) / f64::from(height)).ceil() as usize + 1;
        let capacity = needed.min(rows.len() / 2);
        slots.resize_with(capacity, || None);
        #[allow(deprecated)]
        let ink = layer.style_context().color();
        for pair in rows.chunks_exact(2) {
            let r = pair[0].rect;
            if f64::from(r.y + r.h) <= top {
                continue;
            }
            if f64::from(r.y) >= bottom {
                break;
            }
            if let Some(widget) = self
                .current
                .borrow()
                .as_ref()
                .filter(|c| c.matches(pair))
                .map(|c| c.row.1.widget.clone())
            {
                layer.snapshot_child(&widget, snapshot);
                continue;
            }
            let c = &pair[1];
            let run = c.runs[0];
            raster::fill(snapshot, r, c.background.unwrap().background_light);
            let index = r.y.div_euclid(height).rem_euclid(capacity as i32) as usize;
            let slot = slots[index].get_or_insert_with(|| {
                let layout = layer.create_pango_layout(None);
                layout.set_ellipsize(pango::EllipsizeMode::End);
                Slot {
                    layout,
                    run,
                    title: String::new(),
                }
            });
            if slot.title != c.title || slot.run != run {
                let attrs = self.sources.borrow_mut().caption(c, Some(run));
                slot.layout.set_attributes(Some(&attrs));
                slot.layout.set_text(&c.title);
                slot.run = run;
                slot.title.clone_from(&c.title);
            }
            text::draw_caption(snapshot, r, &slot.layout, &ink);
        }
        true
    }
}
