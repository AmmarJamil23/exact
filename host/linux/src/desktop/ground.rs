//! Collect the background on the worker and turn it into retained GTK nodes.
use super::*;
use crate::paint;

pub(super) fn background_bytes(
    frame: &crate::Frame,
    shown: Option<&crate::Frame>,
) -> Option<Vec<u8>> {
    if shown == Some(frame) {
        return None;
    }
    let pixels = &frame.pixels;
    if pixels.len() > 1 && pixels[1..] == pixels[..pixels.len() - 1] {
        return Some(pixels[0].to_ne_bytes().to_vec());
    }
    Some(pixels.iter().flat_map(|p| p.to_ne_bytes()).collect())
}

// Large sets cost more to composite than one painted viewport.
pub(super) const MAX_MOVING: usize = 512;

pub(super) fn background(
    frame: &mut crate::Frame,
    mut fills: Vec<paint::Quad>,
    shown: Option<&crate::Frame>,
    #[cfg(feature = "batch-trial")] accelerate: bool,
) -> Option<Background> {
    if !fills.is_empty() {
        #[cfg(feature = "batch-trial")]
        if accelerate && batch::eligible(&fills, (frame.width, frame.height)) {
            return Some(Background::Batch(fills));
        }
        limit_fills(frame, &mut fills);
        if !fills.is_empty() {
            return Some(Background::Fills(fills));
        }
    }
    background_bytes(frame, shown).map(Background::Pixels)
}

pub(super) fn limit_fills(frame: &mut crate::Frame, fills: &mut Vec<paint::Quad>) {
    // Charge the full rounded image even when most of it is clipped.
    let pixels = fills
        .iter()
        .filter(|q| q.radius != 0)
        .map(|q| q.rect.w as u64 * q.rect.h as u64)
        .sum::<u64>();
    let viewport = u64::from(frame.width) * u64::from(frame.height);
    if fills.len() > 2 * MAX_MOVING || pixels > (2 * viewport).min(1 << 20) {
        *frame = crate::Frame::new(frame.width, frame.height, paint::GROUND);
        for fill in fills.drain(..) {
            fill.rasterize(frame);
        }
    }
}

impl Ground {
    pub(super) fn fills(&self, fills: &[crate::paint::Quad], size: (u32, u32)) -> gsk::RenderNode {
        let bounds =
            |r: crate::Rect| graphene::Rect::new(r.x as f32, r.y as f32, r.w as f32, r.h as f32);
        let mut previous = self.imp().shapes.borrow_mut();
        let mut shapes = HashMap::new();
        let mut nodes = Vec::with_capacity(fills.len() + 1);
        nodes.push(Self::background(vec![255; 4], size));
        for &q in fills {
            let rect = q.rect;
            if q.radius == 0 {
                let [r, g, b, _] = q.rgba.to_be_bytes();
                let color = gdk::RGBA::new(r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.);
                nodes.push(gsk::ColorNode::new(&color, &bounds(q.clip)).upcast());
                continue;
            }
            // Position and clip change independently of the rounded image.
            let key = (rect.w, rect.h, q.radius, q.rgba);
            let image = shapes
                .entry(key)
                .or_insert_with(|| previous.remove(&key).unwrap_or_else(|| Self::shape(q)));
            let node = gsk::TextureNode::new(&*image, &bounds(rect));
            nodes.push(if rect == q.clip {
                node.upcast()
            } else {
                gsk::ClipNode::new(&node, &bounds(q.clip)).upcast()
            });
        }
        *previous = shapes;
        gsk::ContainerNode::new(&nodes).upcast()
    }

    fn shape(fill: crate::paint::Quad) -> gdk::MemoryTexture {
        let (width, height) = (fill.rect.w as u32, fill.rect.h as u32);
        let mut image = crate::Frame {
            width,
            height,
            pixels: vec![0; (width * height) as usize],
        };
        let rect = image.bounds();
        crate::paint::Quad {
            rect,
            clip: rect,
            ..fill
        }
        .rasterize(&mut image);
        Self::texture(
            image
                .pixels
                .into_iter()
                .flat_map(u32::to_ne_bytes)
                .collect(),
            (width, height),
        )
    }

    fn texture(pixels: Vec<u8>, size: (u32, u32)) -> gdk::MemoryTexture {
        // The native-endian ARGB words are opaque or transparent black.
        let format = if cfg!(target_endian = "little") {
            gdk::MemoryFormat::B8g8r8a8Premultiplied
        } else {
            gdk::MemoryFormat::A8r8g8b8Premultiplied
        };
        let (w, h) = size;
        gdk::MemoryTexture::new(
            w as i32,
            h as i32,
            format,
            &glib::Bytes::from_owned(pixels),
            w as usize * 4,
        )
    }

    pub(super) fn background(pixels: Vec<u8>, size: (u32, u32)) -> gsk::RenderNode {
        let (w, h) = (size.0 as i32, size.1 as i32);
        // Scrolling can allocate more than the painted viewport.
        let bounds = graphene::Rect::new(0., 0., w as f32, h as f32);
        if let Ok(pixel) = pixels.as_slice().try_into() {
            let [_, r, g, b] = u32::from_ne_bytes(pixel).to_be_bytes();
            let rgb = gdk::RGBA::new(r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.);
            return gsk::ColorNode::new(&rgb, &bounds).upcast();
        }
        let texture = Self::texture(pixels, size);
        gsk::TextureNode::new(&texture, &bounds).upcast()
    }
}
