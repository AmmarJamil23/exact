//! Instanced opaque fills on a Wayland subsurface (LLP 1231.000 D3).
use super::*;
use crate::paint::{self, Quad};
#[path = "batch/draw.rs"]
mod draw;

pub(super) const MAX_ITEMS: usize = 8192;

pub(super) fn eligible(fills: &[Quad], (w, h): (u32, u32)) -> bool {
    if w.min(h) == 0
        || u64::from(w) * u64::from(h) > 4194304
        || w.max(h) > 8192
        || !(128..=MAX_ITEMS).contains(&fills.len())
    {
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
#[path = "batch/device.rs"]
mod device;
#[path = "batch/pool.rs"]
mod pool;
#[path = "batch/target.rs"]
mod target;

struct Output {
    picture: gtk4::Picture,
    child: gtk4::GraphicsOffload,
    draw: draw::Draw,
    items: Vec<[i32; 10]>,
}
impl Drop for Output {
    fn drop(&mut self) {
        self.child.unparent();
    }
}

impl Output {
    fn open(parent: &Ground) -> Option<Self> {
        let native = parent.native()?;
        let surface = native.surface()?;
        let display = surface.display();
        if surface.scale() != 1.0
            || !display.backend().is_wayland()
            || native.renderer()?.is::<gsk::CairoRenderer>()
            || !display.dmabuf_formats().contains(target::XR24, 0)
        {
            return None;
        }
        let draw = draw::Draw::new()?;
        let picture = gtk4::Picture::new();
        picture.set_can_shrink(true);
        picture.set_content_fit(gtk4::ContentFit::Fill);
        picture.set_can_target(false);
        picture.set_accessible_role(gtk4::AccessibleRole::Presentation);
        let child = gtk4::GraphicsOffload::new(Some(&picture));
        child.set_can_target(false);
        child.set_accessible_role(gtk4::AccessibleRole::Presentation);
        child.set_parent(parent);
        Some(Self {
            picture,
            child,
            draw,
            items: Vec::new(),
        })
    }

    fn update(&mut self, fills: &[Quad], size: (u32, u32)) -> Result<(), ()> {
        self.items.clear();
        self.items.extend(fills.iter().map(|q| {
            let r = q.rect;
            let c = q.clip;
            [
                r.x,
                r.y,
                r.w,
                r.h,
                c.x,
                c.y,
                c.w,
                c.h,
                i32::from(q.radius),
                q.rgba as i32,
            ]
        }));
        let texture = self.draw.render(&self.child.display(), size, &self.items)?;
        self.picture.set_paintable(texture.as_ref());
        Ok(())
    }
}

pub(super) struct Layer {
    input: Sender<Action>,
    output: Option<Output>,
    fills: Vec<Quad>,
    size: (u32, u32),
    refused: bool,
}

impl Layer {
    pub(super) fn new(parent: &Ground, input: &Sender<Action>) -> Self {
        Self {
            input: input.clone(),
            output: Output::open(parent),
            fills: Vec::new(),
            size: (0, 0),
            refused: false,
        }
    }
    pub(super) fn update(&mut self, fills: Vec<Quad>, size: (u32, u32)) {
        self.fills = fills;
        self.size = size;
        if let Some(output) = &mut self.output {
            if output.update(&self.fills, size).is_ok() {
                return;
            }
            self.output.take();
        }
        if !self.refused {
            let _ = self.input.send(Action::DisableBatch);
            self.refused = true;
        }
    }
    pub(super) fn allocate(&self, w: i32, h: i32) {
        if let Some(output) = &self.output {
            output.child.allocate(w, h, -1, None);
        }
    }

    #[cfg(test)]
    pub(super) fn image(&self) -> Option<gdk::Texture> {
        self.output.as_ref()?.picture.paintable()?.downcast().ok()
    }

    pub(super) fn snapshot(&self, parent: &Ground, snapshot: &gtk4::Snapshot) {
        let (w, h) = self.size;
        if let Some(output) = &self.output {
            if parent.width() == w as i32
                && parent.height() == h as i32
                && parent.scale_factor() == 1
                && output.picture.paintable().is_some()
            {
                parent.snapshot_child(&output.child, snapshot);
                return;
            }
        }
        // A resize may precede the next receipt, or every plane may still be
        // in use. Replay exactly the fills that belong to this snapshot.
        let mut frame = crate::Frame::new(w, h, paint::GROUND);
        for q in &self.fills {
            q.rasterize(&mut frame);
        }
        let pixels = frame
            .pixels
            .into_iter()
            .flat_map(u32::to_ne_bytes)
            .collect();
        snapshot.append_node(&Ground::background(pixels, self.size));
    }
}
