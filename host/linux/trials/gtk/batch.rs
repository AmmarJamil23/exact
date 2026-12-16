//! Instanced opaque fills on a Wayland subsurface (LLP 1231.000 D3).
use super::*;
use crate::paint::{self, Quad};
#[path = "instances.rs"]
mod instances;

pub(super) const MAX_ITEMS: usize = 8192;

pub(super) fn eligible(fills: &[Quad], (w, h): (u32, u32)) -> bool {
    if w.max(h) > 8192 || !(128..=MAX_ITEMS).contains(&fills.len()) {
        return false;
    }
    // Only the clipped fragments run the shader. Charge rectangles too.
    let mut left = (32 * u64::from(w) * u64::from(h)).min(1 << 24);
    for q in fills {
        let area = q.clip.w as u64 * q.clip.h as u64;
        if q.glyph.is_some() || q.rgba & 255 != 255 || area > left {
            return false;
        }
        left -= area;
    }
    true
}

struct Output {
    child: gtk4::GraphicsOffload,
    area: gtk4::GLArea,
    painted: Rc<Cell<bool>>,
}

impl Drop for Output {
    fn drop(&mut self) {
        self.child.unparent();
    }
}

pub(super) struct Layer {
    input: Sender<Action>,
    output: Option<Output>,
    fills: Rc<RefCell<Vec<Quad>>>,
    size: Cell<(u32, u32)>,
    refused: Cell<bool>,
}

impl Layer {
    pub(super) fn new(parent: &Ground, input: &Sender<Action>) -> Self {
        let fills = Rc::new(RefCell::new(Vec::new()));
        let output = Output::open(parent, fills.clone());
        Self {
            input: input.clone(),
            output,
            fills,
            size: Cell::default(),
            refused: Cell::default(),
        }
    }

    #[cfg(test)]
    pub(super) fn image(&self) -> gsk::RenderNode {
        let output = self.output.as_ref().expect("no GL area");
        assert!(output.painted.get());
        // A compositor subsurface appears as a hole in a window readback.
        let copy = gtk4::Snapshot::new();
        output.child.snapshot_child(&output.area, &copy);
        copy.to_node().unwrap()
    }

    pub(super) fn update(&self, fills: Vec<Quad>, size: (u32, u32)) {
        self.fills.replace(fills);
        self.size.set(size);
        if let Some(output) = &self.output {
            output.painted.set(false);
            output.area.queue_render();
        }
    }

    pub(super) fn allocate(&self, w: i32, h: i32) {
        if let Some(output) = &self.output {
            output.child.allocate(w, h, -1, None);
        }
    }

    pub(super) fn snapshot(&self, parent: &Ground, snapshot: &gtk4::Snapshot) {
        let (w, h) = self.size.get();
        let current = (parent.width(), parent.height()) == (w as i32, h as i32);
        if current {
            if let Some(node) = self.output.as_ref().and_then(|out| out.node(parent)) {
                snapshot.append_node(&node);
                return;
            }
            if !self.refused.replace(true) {
                let _ = self.input.send(Action::DisableBatch);
            }
        }
        // A resize can precede its new frame. Cover only the delivered viewport.
        // On a permanent failure paint this receipt here and future ones on the worker.
        let mut frame = crate::Frame::new(w, h, paint::GROUND);
        for fill in self.fills.borrow().iter() {
            fill.rasterize(&mut frame);
        }
        let pixels = frame
            .pixels
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect();
        snapshot.append_node(&Ground::background(pixels, (w, h)));
    }
}

impl Output {
    fn open(parent: &Ground, fills: Rc<RefCell<Vec<Quad>>>) -> Option<Self> {
        let native = parent.native()?;
        let surface = native.surface()?;
        let display = surface.display();
        if surface.scale() != 1.0
            || !display.backend().is_wayland()
            || native.renderer()?.is::<gsk::CairoRenderer>()
            || display.dmabuf_formats().n_formats() == 0
        {
            return None;
        }
        let area = gtk4::GLArea::builder()
            .auto_render(false)
            .allowed_apis(gdk::GLAPI::GL)
            .can_target(false)
            .accessible_role(gtk4::AccessibleRole::Presentation)
            .build();
        area.set_required_version(3, 3);
        let painted = Rc::new(Cell::new(false));
        let ready = painted.clone();
        let state = Rc::new(RefCell::new(instances::Pipeline::default()));
        let pipeline = state.clone();
        area.connect_render(move |area, _| {
            ready.set(pipeline.borrow_mut().draw(area, &fills.borrow()));
            glib::Propagation::Stop
        });
        area.connect_unrealize(move |area| {
            let pipeline = state.take();
            if area.error().is_none() && area.context().is_some() {
                area.make_current();
                if gdk::GLContext::current() == area.context() {
                    pipeline.release();
                }
            }
        });
        let child = gtk4::GraphicsOffload::new(Some(&area));
        child.set_can_target(false);
        child.set_accessible_role(gtk4::AccessibleRole::Presentation);
        child.set_parent(parent);
        Some(Self {
            child,
            area,
            painted,
        })
    }

    fn node(&self, parent: &Ground) -> Option<gsk::RenderNode> {
        if parent.native()?.surface()?.scale() != 1.0 || self.area.error().is_some() {
            return None;
        }
        // A failed render must not expose the previous contents of the GL area.
        let attempt = gtk4::Snapshot::new();
        parent.snapshot_child(&self.child, &attempt);
        let node = attempt.to_node()?;
        self.painted.get().then_some(node)
    }
}
