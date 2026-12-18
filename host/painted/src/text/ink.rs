//! Conservative ink selection for painting an already shaped paragraph.
use super::catalog::{subpixel, Catalog, FaceKey, GlyphKey};
use super::lines::{LayoutGlyph, Lines};
use super::{GlyphRun, Paragraph, RunPaint, TextEngine};
use std::mem::size_of;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use tiny_skia::{Mask, Pixmap, PixmapPaint, Transform};

pub(super) const MAX_BYTES: usize = 8 * 1024 * 1024;
const ENVELOPES: usize = 256;
pub(super) const GLYPHS_PER_CHUNK: usize = 128;
// Beyond this range float/integer conversion and inversion use the full path.
const COORD_LIMIT: f64 = 16_777_216.0;

#[derive(Clone, Copy, Debug)]
pub(super) struct Bounds {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
}
impl Bounds {
    const EMPTY: Self = Self {
        x0: f64::INFINITY,
        y0: f64::INFINITY,
        x1: f64::NEG_INFINITY,
        y1: f64::NEG_INFINITY,
    };
    const ALL: Self = Self {
        x0: f64::NEG_INFINITY,
        y0: f64::NEG_INFINITY,
        x1: f64::INFINITY,
        y1: f64::INFINITY,
    };
    fn finite(self) -> bool {
        [self.x0, self.y0, self.x1, self.y1]
            .iter()
            .all(|v| v.is_finite())
    }
    fn empty(self) -> bool {
        self.x0 > self.x1 || self.y0 > self.y1
    }
    fn union(self, b: Self) -> Self {
        Self {
            x0: self.x0.min(b.x0),
            y0: self.y0.min(b.y0),
            x1: self.x1.max(b.x1),
            y1: self.y1.max(b.y1),
        }
    }
    fn translated(self, x: f64, y: f64) -> Self {
        if self.empty() {
            return self;
        }
        if !x.is_finite() || !y.is_finite() {
            return Self::ALL;
        }
        Self {
            x0: self.x0 + x,
            y0: self.y0 + y,
            x1: self.x1 + x,
            y1: self.y1 + y,
        }
    }
    fn expand(self, x: f64, y: f64) -> Self {
        Self {
            x0: self.x0 - x,
            y0: self.y0 - y,
            x1: self.x1 + x,
            y1: self.y1 + y,
        }
    }
    fn overlaps(self, b: Self) -> bool {
        !self.empty()
            && !b.empty()
            && self.x0 <= b.x1
            && self.x1 >= b.x0
            && self.y0 <= b.y1
            && self.y1 >= b.y0
    }
}

// Numeric canonical-key envelopes shared by index builds in this catalog only.
// The weak generation never pins fonts, glyph images, sources, or old indices.
#[derive(Default)]
pub(super) struct Envelopes {
    catalog: Weak<()>,
    pub(super) entries: Vec<(GlyphKey, Bounds)>,
}
impl Envelopes {
    fn prepare(&mut self, catalog: &Rc<()>) -> Option<()> {
        let token = Rc::downgrade(catalog);
        if !self.catalog.ptr_eq(&token) {
            self.entries.clear();
            self.catalog = token;
        }
        if self.entries.capacity() < ENVELOPES {
            self.entries
                .try_reserve_exact(ENVELOPES - self.entries.len())
                .ok()?;
        }
        Some(())
    }
}

#[derive(Default)]
pub(super) struct Cache {
    catalog: Weak<()>,
    scale: u32,
    pub index: Option<IndexOwner>,
    previous: Weak<Paragraph>,
}
impl Cache {
    /// Attach numeric worker output; the UI catalog Weak stays local.
    pub fn from_index(catalog: &Rc<()>, scale: f32, layout: Arc<super::transfer::Layout>) -> Self {
        Self {
            catalog: Rc::downgrade(catalog),
            scale: scale.to_bits(),
            index: Some(IndexOwner::Prepared(layout)),
            previous: Weak::new(),
        }
    }

    pub fn matches(&self, catalog: &Rc<()>, scale: f32) -> bool {
        self.scale == scale.to_bits() && self.catalog.ptr_eq(&Rc::downgrade(catalog))
    }
    pub fn reset(&mut self, catalog: &Rc<()>, scale: f32) {
        self.index = None; // Release this owner before allocation; siblings may pin it.
        self.catalog = Rc::downgrade(catalog);
        self.scale = scale.to_bits();
    }
    pub fn prepare(&mut self, catalog: &mut Catalog, paragraph: &Paragraph, scale: f32) -> bool {
        if self.matches(&catalog.ink_catalog, scale) {
            return false;
        }
        let previous = std::mem::take(&mut self.previous).upgrade();
        self.reset(&catalog.ink_catalog, scale);
        let cache = previous.as_ref().map(|old| old.ink.borrow());
        let prior = previous
            .as_deref()
            .zip(cache.as_deref())
            .and_then(|(old, ink)| {
                ink.index
                    .as_deref()
                    .filter(|_| ink.matches(&catalog.ink_catalog, scale))
                    .map(|index| (old, index))
            });
        self.index = Index::replacing(catalog, paragraph, scale, MAX_BYTES, prior).map(Into::into);
        true
    }
    pub fn bytes(&self) -> usize {
        self.index.as_ref().map_or(0, |index| index.bytes())
    }
}

// The UI cache owns its prepared backing, not merely cloned arrays. This is
// what keeps the source's weak slot usable after CompletedText is consumed.
// Reset affects only this cache; sibling numeric indices remain immutable.
pub(super) enum IndexOwner {
    Local(Index),
    Prepared(Arc<super::transfer::Layout>),
}
impl From<Index> for IndexOwner {
    fn from(index: Index) -> Self {
        Self::Local(index)
    }
}
impl std::ops::Deref for IndexOwner {
    type Target = Index;
    fn deref(&self) -> &Index {
        match self {
            Self::Local(index) => index,
            Self::Prepared(layout) => &layout.index,
        }
    }
}

impl TextEngine {
    pub(crate) fn physical_glyph_runs(
        &mut self,
        paragraph: &Paragraph,
        palette: &[RunPaint],
        origin: (f32, f32),
        scale: f32,
        clip: Option<(Transform, [f32; 4])>,
    ) -> Vec<GlyphRun> {
        self.clipped_glyph_runs(paragraph, palette, origin, scale, clip, |g, baseline| {
            exact_ink::glyph::position(g.x, g.y, baseline, origin, scale)
        })
    }

    pub(crate) fn clipped_glyph_runs(
        &mut self,
        paragraph: &Paragraph,
        palette: &[RunPaint],
        origin: (f32, f32),
        scale: f32,
        clip: Option<(Transform, [f32; 4])>,
        position: impl Fn(&LayoutGlyph, f32) -> (f32, f32),
    ) -> Vec<GlyphRun> {
        let mut cache = paragraph.ink.borrow_mut();
        let visible = clip
            .filter(|_| paragraph.layouts().glyphs.len() > GLYPHS_PER_CHUNK)
            .and_then(|(transform, [x, y, w, h])| {
                cache.prepare(&mut paragraph.source.catalog.borrow_mut(), paragraph, scale);
                let index = cache.index.as_deref()?;
                Some((
                    index,
                    index.viewport(origin, scale, transform, (x, y, w, h))?,
                ))
            });
        Self::glyph_runs_mapped(paragraph, palette, visible, position)
    }
}

impl Paragraph {
    /// The previous frame owns the old field while this one paints. A
    /// deferred paint need not keep its paragraph or build an index.
    pub(crate) fn reuse_field_ink(&self, old: &Rc<Self>) {
        let spec = &self.source.spec;
        if !std::ptr::eq(self, old.as_ref())
            && old.ink.borrow().index.is_some()
            && self.ink.borrow().index.is_none()
            && self.remake.is_some()
            && self.remake == old.remake
            && matches!(spec.runs.as_slice(), [run] if run.edges.is_empty() && run.clone_edges.is_empty() && run.inline.is_none())
            && super::cache::same_style(spec, &old.source.spec)
        {
            self.ink.borrow_mut().previous = Rc::downgrade(old);
        }
    }

    /// Shaped glyph ink in paragraph points, including raster placement rounding.
    pub(crate) fn paint_bounds(&self, scale: f32) -> Option<(f32, f32, f32, f32)> {
        let mut catalog = self.source.catalog.borrow_mut();
        let mut cache = self.ink.borrow_mut();
        cache.prepare(&mut catalog, self, scale);
        let index = cache.index.as_ref()?;
        let bounds = index.spans[1];
        if bounds.empty() {
            return Some((0., 0., 0., 0.));
        }
        if !bounds.finite() || index.max_input > COORD_LIMIT {
            return None;
        }
        let s = f64::from(scale);
        let b = bounds.expand(1., 1.);
        Some((
            (b.x0 / s) as f32,
            (b.y0 / s) as f32,
            ((b.x1 - b.x0) / s) as f32,
            ((b.y1 - b.y0) / s) as f32,
        ))
    }
}

#[cfg(target_arch = "aarch64")]
#[inline(always)]
fn has_neon() -> bool {
    #[cfg(target_vendor = "apple")]
    {
        true
    }
    #[cfg(not(target_vendor = "apple"))]
    {
        std::arch::is_aarch64_feature_detected!("neon")
    }
}

/// Blit one glyph at integer device coordinates, matching tiny-skia 0.12's
/// highp `SourceOver` (+ optional `MaskU8`) byte-for-byte without compiling a
/// raster pipeline per glyph. Skips transparent pixels and copies opaque ones.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[allow(clippy::too_many_arguments)]
pub(super) fn blit_glyph_identity(
    target: &mut tiny_skia::Pixmap,
    glyph: &tiny_skia::Pixmap,
    gx: i32,
    gy: i32,
    rect_clip: Option<[i32; 4]>,
    clip_core: Option<[i32; 4]>,
    mask: Option<&tiny_skia::Mask>,
    height: u32,
    rows: &mut std::ops::Range<u32>,
) -> bool {
    #[cfg(target_arch = "aarch64")]
    if !has_neon() {
        return false;
    }
    let tw = target.width() as i32;
    let th = target.height() as i32;
    if mask.is_some_and(|m| m.width() != target.width() || m.height() != target.height()) {
        return false;
    }
    let [cl, ct, cr, cb] = rect_clip.unwrap_or([0, 0, tw, th]);
    let gw = glyph.width() as i32;
    let gh = glyph.height() as i32;
    let x0 = i64::from(gx).max(i64::from(cl)).max(0);
    let y0 = i64::from(gy).max(i64::from(ct)).max(0);
    let x1 = (i64::from(gx) + i64::from(gw))
        .min(i64::from(cr))
        .min(i64::from(tw));
    let y1 = (i64::from(gy) + i64::from(gh))
        .min(i64::from(cb))
        .min(i64::from(th));
    if x0 >= x1 || y0 >= y1 {
        return true;
    }
    let x0 = x0 as i32;
    let y0 = y0 as i32;
    let x1 = x1 as i32;
    let y1 = y1 as i32;
    let start = (i64::from(y0) - 1).clamp(0, i64::from(height)) as u32;
    let end = (i64::from(y1) + 1).clamp(0, i64::from(height)) as u32;
    if start < end {
        *rows = if rows.start >= rows.end {
            start..end
        } else {
            rows.start.min(start)..rows.end.max(end)
        };
    }
    let src_stride = gw as usize * 4;
    let dst_stride = tw as usize * 4;
    let mask_stride = tw as usize;
    let src_data = glyph.data();
    let dst_data = target.data_mut();
    let sx0 = (x0 - gx) as usize;
    let sy0 = (y0 - gy) as usize;
    let count = (x1 - x0) as usize;
    let dx0 = x0 as usize;
    let effective_mask = mask.filter(|_| {
        !clip_core.is_some_and(|[cl, ct, cr, cb]| x0 >= cl && y0 >= ct && x1 <= cr && y1 <= cb)
    });
    match effective_mask {
        None => {
            for row in 0..(y1 - y0) as usize {
                let s_off = (sy0 + row) * src_stride + sx0 * 4;
                let d_off = (y0 as usize + row) * dst_stride + dx0 * 4;
                let src_row = &src_data[s_off..s_off + count * 4];
                let dst_row = &mut dst_data[d_off..d_off + count * 4];
                #[cfg(target_arch = "aarch64")]
                // SAFETY: `blit_glyph_identity` verified `has_neon()` at entry.
                let i = {
                    #[allow(unsafe_code)]
                    unsafe {
                        blit_row_highp_neon(dst_row, src_row, count)
                    }
                };
                #[cfg(not(target_arch = "aarch64"))]
                let i = 0;
                for (dst_px, src_px) in dst_row[i * 4..]
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src_row[i * 4..].as_chunks::<4>().0)
                {
                    if u32::from_ne_bytes(*src_px) == 0 {
                        continue;
                    }
                    if src_px[3] == 255 {
                        *dst_px = *src_px;
                    } else {
                        blend_highp_pixel(dst_px, *src_px, 255);
                    }
                }
            }
        }
        Some(mask) => {
            let mask_data = mask.data();
            for row in 0..(y1 - y0) as usize {
                let s_off = (sy0 + row) * src_stride + sx0 * 4;
                let d_off = (y0 as usize + row) * dst_stride + dx0 * 4;
                let m_off = (y0 as usize + row) * mask_stride + dx0;
                let src_row = &src_data[s_off..s_off + count * 4];
                let dst_row = &mut dst_data[d_off..d_off + count * 4];
                let mask_row = &mask_data[m_off..m_off + count];
                for ((dst_px, src_px), &cov) in dst_row
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(src_row.as_chunks::<4>().0)
                    .zip(mask_row)
                {
                    if cov == 0 || u32::from_ne_bytes(*src_px) == 0 {
                        continue;
                    }
                    if cov == 255 && src_px[3] == 255 {
                        *dst_px = *src_px;
                    } else {
                        blend_highp_pixel(dst_px, *src_px, cov);
                    }
                }
            }
        }
    }
    true
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
#[allow(unsafe_code)]
unsafe fn blit_row_highp_neon(dst_row: &mut [u8], src_row: &[u8], count: usize) -> usize {
    use std::arch::aarch64::*;
    let mut i = 0;
    let factor = vdupq_n_f32(1.0 / 255.0);
    let one = vdupq_n_f32(1.0);
    let zero = vdupq_n_f32(0.0);
    let scale255 = vdupq_n_f32(255.0);
    let zero16 = vdup_n_u16(0);
    let to_f32 = |v: uint8x8_t| {
        let u32x4 = vmovl_u16(vget_low_u16(vmovl_u8(v)));
        vmulq_f32(vcvtq_f32_u32(u32x4), factor)
    };
    let to_u8 = |v: float32x4_t| {
        let clamped = vminq_f32(vmaxq_f32(v, zero), one);
        let u32x4 = vcvtnq_u32_f32(vmulq_f32(clamped, scale255));
        vqmovn_u16(vcombine_u16(vqmovn_u32(u32x4), zero16))
    };
    while i + 4 <= count {
        let s_ptr = src_row.as_ptr().add(i * 4);
        let d_ptr = dst_row.as_mut_ptr().add(i * 4);
        let src_raw = vld1q_u8(s_ptr);
        if vmaxvq_u32(vreinterpretq_u32_u8(src_raw)) == 0 {
            i += 4;
            continue;
        }
        let sr_sb = vuzp1q_u8(src_raw, src_raw);
        let sg_sa = vuzp2q_u8(src_raw, src_raw);
        let sa_u8 = vuzp2_u8(vget_low_u8(sg_sa), vget_low_u8(sg_sa));
        if vminv_u8(sa_u8) == 255 {
            vst1q_u8(d_ptr, src_raw);
            i += 4;
            continue;
        }
        let sr = to_f32(vuzp1_u8(vget_low_u8(sr_sb), vget_low_u8(sr_sb)));
        let sb = to_f32(vuzp2_u8(vget_low_u8(sr_sb), vget_low_u8(sr_sb)));
        let sg = to_f32(vuzp1_u8(vget_low_u8(sg_sa), vget_low_u8(sg_sa)));
        let sa = to_f32(sa_u8);
        let dst_raw = vld1q_u8(d_ptr);
        let dr_db = vuzp1q_u8(dst_raw, dst_raw);
        let dg_da = vuzp2q_u8(dst_raw, dst_raw);
        let dr = to_f32(vuzp1_u8(vget_low_u8(dr_db), vget_low_u8(dr_db)));
        let db = to_f32(vuzp2_u8(vget_low_u8(dr_db), vget_low_u8(dr_db)));
        let dg = to_f32(vuzp1_u8(vget_low_u8(dg_da), vget_low_u8(dg_da)));
        let da = to_f32(vuzp2_u8(vget_low_u8(dg_da), vget_low_u8(dg_da)));
        let inv = vsubq_f32(one, sa);
        let ur = to_u8(vaddq_f32(vmulq_f32(dr, inv), sr));
        let ug = to_u8(vaddq_f32(vmulq_f32(dg, inv), sg));
        let ub = to_u8(vaddq_f32(vmulq_f32(db, inv), sb));
        let ua = to_u8(vaddq_f32(vmulq_f32(da, inv), sa));
        let rg = vreinterpret_u16_u8(vzip1_u8(ur, ug));
        let ba = vreinterpret_u16_u8(vzip1_u8(ub, ua));
        let out = vreinterpretq_u8_u16(vcombine_u16(vzip1_u16(rg, ba), vzip2_u16(rg, ba)));
        vst1q_u8(d_ptr, out);
        i += 4;
    }
    i
}

#[cfg(target_arch = "aarch64")]
#[target_feature(enable = "neon")]
#[allow(unsafe_code)]
unsafe fn blend_highp_pixel_neon(dst: &mut [u8; 4], src: [u8; 4], cov: u8) {
    use std::arch::aarch64::*;
    let factor = vdupq_n_f32(1.0 / 255.0);
    let load = |px: [u8; 4]| {
        let u8x8 = vreinterpret_u8_u32(vdup_n_u32(u32::from_ne_bytes(px)));
        let u32x4 = vmovl_u16(vget_low_u16(vmovl_u8(u8x8)));
        vmulq_f32(vcvtq_f32_u32(u32x4), factor)
    };
    let mut s = load(src);
    if cov != 255 {
        s = vmulq_f32(s, vdupq_n_f32(cov as f32 / 255.0));
    }
    let inv = vsubq_f32(vdupq_n_f32(1.0), vdupq_laneq_f32::<3>(s));
    let res = vaddq_f32(vmulq_f32(load(*dst), inv), s);
    let res = vminq_f32(vmaxq_f32(res, vdupq_n_f32(0.0)), vdupq_n_f32(1.0));
    let u32x4 = vcvtnq_u32_f32(vmulq_f32(res, vdupq_n_f32(255.0)));
    let u16x4 = vqmovn_u32(u32x4);
    let u8x8 = vqmovn_u16(vcombine_u16(u16x4, u16x4));
    *dst = vget_lane_u32::<0>(vreinterpret_u32_u8(u8x8)).to_ne_bytes();
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[inline(always)]
fn blend_highp_pixel(dst: &mut [u8; 4], src: [u8; 4], cov: u8) {
    #[cfg(target_arch = "aarch64")]
    {
        // SAFETY: `blit_glyph_identity` verified `has_neon()` at entry.
        #[allow(unsafe_code)]
        unsafe {
            blend_highp_pixel_neon(dst, src, cov);
        }
    }
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::*;
        // SSE2 is baseline on x86-64. Matches tiny-skia highp rounding.
        #[allow(unsafe_code)]
        unsafe {
            let zero = _mm_setzero_si128();
            let factor = _mm_set1_ps(1.0 / 255.0);
            let load = |px: [u8; 4]| {
                let rgba = _mm_cvtsi32_si128(i32::from_ne_bytes(px));
                let rgba = _mm_unpacklo_epi16(_mm_unpacklo_epi8(rgba, zero), zero);
                _mm_mul_ps(_mm_cvtepi32_ps(rgba), factor)
            };
            let mut s = load(src);
            if cov != 255 {
                s = _mm_mul_ps(s, _mm_set1_ps(cov as f32 / 255.0));
            }
            let inv = _mm_sub_ps(_mm_set1_ps(1.0), _mm_shuffle_ps::<255>(s, s));
            let res = _mm_add_ps(_mm_mul_ps(load(*dst), inv), s);
            let res = _mm_min_ps(_mm_max_ps(res, _mm_setzero_ps()), _mm_set1_ps(1.0));
            let res = _mm_cvtps_epi32(_mm_mul_ps(res, _mm_set1_ps(255.0)));
            let res = _mm_packus_epi16(_mm_packs_epi32(res, zero), zero);
            *dst = _mm_cvtsi128_si32(res).to_ne_bytes();
        }
    }
}

/// Blit one glyph clipped against an integer device rectangle without a mask.
#[cfg(not(target_arch = "x86_64"))]
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_glyph_rect_clipped(
    target: &mut tiny_skia::Pixmap,
    glyph: &tiny_skia::Pixmap,
    gx: i32,
    gy: i32,
    rect_clip: [i32; 4],
    paint: &tiny_skia::PixmapPaint,
    glyph_ts: tiny_skia::Transform,
    height: u32,
    rows: &mut std::ops::Range<u32>,
    scratch: &mut Vec<u8>,
) {
    let [cl, ct, cr, cb] = rect_clip;
    let gw = glyph.width() as i32;
    let gh = glyph.height() as i32;
    let x0 = gx.max(cl);
    let y0 = gy.max(ct);
    let x1 = (gx + gw).min(cr);
    let y1 = (gy + gh).min(cb);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let start = (i64::from(y0) - 1).clamp(0, i64::from(height)) as u32;
    let end = (i64::from(y1) + 1).clamp(0, i64::from(height)) as u32;
    if start < end {
        *rows = if rows.start >= rows.end {
            start..end
        } else {
            rows.start.min(start)..rows.end.max(end)
        };
    }
    if x0 == gx && y0 == gy && x1 == gx + gw && y1 == gy + gh {
        target.draw_pixmap(gx, gy, glyph.as_ref(), paint, glyph_ts, None);
    } else if x0 == gx && x1 == gx + gw {
        let sy0 = (y0 - gy) as usize;
        let sy1 = (y1 - gy) as usize;
        let stride = gw as usize * 4;
        if let Some(sub) = tiny_skia::PixmapRef::from_bytes(
            &glyph.data()[sy0 * stride..sy1 * stride],
            gw as u32,
            (sy1 - sy0) as u32,
        ) {
            target.draw_pixmap(gx, y0, sub, paint, glyph_ts, None);
        }
    } else {
        let sx0 = (x0 - gx) as usize;
        let sy0 = (y0 - gy) as usize;
        let cw = (x1 - x0) as usize;
        let ch = (y1 - y0) as usize;
        let src_stride = gw as usize * 4;
        let dst_stride = cw * 4;
        scratch.resize(dst_stride * ch, 0);
        let src = glyph.data();
        for row in 0..ch {
            let off = (sy0 + row) * src_stride + sx0 * 4;
            scratch[row * dst_stride..(row + 1) * dst_stride]
                .copy_from_slice(&src[off..off + dst_stride]);
        }
        if let Some(sub) = tiny_skia::PixmapRef::from_bytes(scratch, cw as u32, ch as u32) {
            target.draw_pixmap(x0, y0, sub, paint, glyph_ts, None);
        }
    }
}

#[derive(Clone)]
pub(super) enum FaceSlots {
    Inline([u32; 4], usize),
    Heap(Vec<u32>),
}

impl std::ops::Index<usize> for FaceSlots {
    type Output = u32;
    fn index(&self, i: usize) -> &u32 {
        match self {
            Self::Inline(arr, len) => &arr[..*len][i],
            Self::Heap(vec) => &vec[i],
        }
    }
}

/// Each face of `lines` as this catalog's raster slot.
pub(super) fn slots(catalog: &mut Catalog, lines: &Lines) -> FaceSlots {
    if lines.faces.len() <= 4 {
        let mut arr = [0u32; 4];
        for (slot, f) in arr.iter_mut().zip(&lines.faces) {
            *slot = catalog.slot(
                &f.font,
                &FaceKey {
                    face: f.id(),
                    coords: f.coords.clone(),
                    skew: f.skew,
                },
            );
        }
        FaceSlots::Inline(arr, lines.faces.len())
    } else {
        FaceSlots::Heap(
            lines
                .faces
                .iter()
                .map(|f| {
                    catalog.slot(
                        &f.font,
                        &FaceKey {
                            face: f.id(),
                            coords: f.coords.clone(),
                            skew: f.skew,
                        },
                    )
                })
                .collect(),
        )
    }
}

/// A glyph's raster key and whole-pixel origin at `scale`, the pen at
/// `offset` (device pixels): x in quarter-pixel phases, y rounded down to
/// its pixel row.
pub(super) fn physical(
    g: &LayoutGlyph,
    slot: u32,
    offset: (f32, f32),
    scale: f32,
) -> (GlyphKey, i32, i32) {
    let (x, x_bin) = subpixel(g.x.mul_add(scale, offset.0));
    let (y, y_bin) = subpixel(g.y.mul_add(scale, offset.1).floor());
    (
        GlyphKey {
            slot,
            glyph: g.glyph_id as u16,
            size_bits: (g.font_size * scale).to_bits(),
            x_bin,
            y_bin,
        },
        x,
        y,
    )
}

pub(super) struct Index {
    #[cfg(test)]
    pub(super) lifetime: std::sync::Arc<()>,
    spans: Vec<Bounds>,
    // Only long lines need a map from chunks to (visual line, first glyph).
    chunks: Vec<(usize, usize)>,
    chunk_count: usize,
    per_leaf: usize,
    leaves: usize,
    // Bounds on inputs to the CPU's f32 baseline arithmetic, not CSS line boxes.
    max_input: f64,
    // Keep each leaf's contribution so an edit can remove the old maximum.
    leaf_inputs: Vec<f32>,
}

fn storage(count: usize, limit: usize) -> Option<(usize, usize)> {
    let leaves = count.max(1).checked_next_power_of_two()?;
    let nodes = leaves.checked_mul(2)?;
    let bytes = nodes.checked_mul(size_of::<Bounds>())?;
    (bytes <= limit).then_some((leaves, nodes))
}

/// How a build finds a glyph's envelope: the catalog's kept placements
/// first, rendering a missing phase without keeping it.
type EnvelopeOf = fn(&mut Catalog, GlyphKey) -> Bounds;

impl Index {
    pub fn build(engine: &mut Catalog, p: &Paragraph, scale: f32) -> Option<Self> {
        Self::with_limit(engine, p, scale, MAX_BYTES)
    }
    pub(super) fn with_limit(
        engine: &mut Catalog,
        p: &Paragraph,
        scale: f32,
        limit: usize,
    ) -> Option<Self> {
        Self::replacing(engine, p, scale, limit, None)
    }

    fn replacing(
        engine: &mut Catalog,
        p: &Paragraph,
        scale: f32,
        limit: usize,
        previous: Option<(&Paragraph, &Index)>,
    ) -> Option<Self> {
        #[cfg(test)]
        count(|n| n.attempts += 1);
        engine.envelopes.prepare(&engine.ink_catalog)?;
        let mut envelopes = std::mem::take(&mut engine.envelopes.entries);
        let result = Self::build_with(engine, p, scale, limit, &mut envelopes, envelope, previous);
        engine.envelopes.entries = envelopes;
        result
    }

    fn build_with(
        engine: &mut Catalog,
        p: &Paragraph,
        scale: f32,
        limit: usize,
        envelopes: &mut Vec<(GlyphKey, Bounds)>,
        envelope_of: EnvelopeOf,
        previous: Option<(&Paragraph, &Index)>,
    ) -> Option<Self> {
        if !scale.is_finite() || scale <= 0.0 {
            return None;
        }
        let lines = p.layouts();
        if p.baselines.len() != lines.lines.len() {
            return None;
        }
        let chunked = lines
            .lines
            .iter()
            .any(|line| line.glyph_count() > GLYPHS_PER_CHUNK);
        let chunk_count = if chunked {
            lines.lines.iter().try_fold(0usize, |n, line| {
                n.checked_add(line.glyph_count().div_ceil(GLYPHS_PER_CHUNK))
            })?
        } else {
            0
        };
        // The tree rounds up to a power of two. Group adjacent chunks when
        // indexing each one would leave the painter drawing the whole document.
        let budget = limit.checked_sub(chunk_count.checked_mul(size_of::<(usize, usize)>())?)?;
        let total_chunks = if chunked {
            chunk_count
        } else {
            lines.lines.len()
        };
        let capacity = budget / (2 * size_of::<Bounds>() + size_of::<f32>());
        let per_leaf = total_chunks.div_ceil(1 << capacity.checked_ilog2()?).max(1);
        let leaf_count = total_chunks.div_ceil(per_leaf);
        let (leaves, nodes) = storage(
            leaf_count,
            budget.checked_sub(leaf_count.checked_mul(size_of::<f32>())?)?,
        )?;
        // One matching line cannot establish that the rest of a group is unchanged.
        let previous = previous.filter(|(_, old)| per_leaf == 1 && old.per_leaf == 1);
        let mut result = Self {
            #[cfg(test)]
            lifetime: std::sync::Arc::new(()),
            spans: Vec::new(),
            chunks: Vec::new(),
            chunk_count: total_chunks,
            per_leaf,
            leaves,
            max_input: 0.0,
            leaf_inputs: Vec::new(),
        };
        result.spans.try_reserve_exact(nodes).ok()?;
        result.chunks.try_reserve_exact(chunk_count).ok()?;
        result.leaf_inputs.try_reserve_exact(leaf_count).ok()?;
        if result.bytes() > limit {
            return None;
        }
        result.spans.resize(nodes, Bounds::EMPTY);
        result.leaf_inputs.resize(leaf_count, 0.);
        let slots = slots(engine, lines);
        let mut same_hard = None;
        for (line_no, line) in lines.lines.iter().enumerate() {
            let baseline = p.baselines[line_no];
            let reusable = previous.and_then(|(old, index)| {
                let old_lines = old.layouts();
                let other = old_lines.lines.get(line_no)?;
                if line_no == 0 || lines.lines[line_no - 1].hard != line.hard {
                    // For a single styled run, shaping and wrapping start
                    // afresh at each hard break. Compare its source once
                    // for all its visual lines, regardless of glyph count.
                    let a = &p.source.data.lines[line.hard as usize].shape;
                    let b = &old.source.data.lines[other.hard as usize].shape;
                    same_hard = ((line_no == 0 || old_lines.lines[line_no - 1].hard != other.hard)
                        && (line.hard == 0) == (other.hard == 0)
                        && !(line.hard == 0
                            && p.source.spec.text_wrap_style
                                == exact_kernel::TextWrapStyle::Balance)
                        && (Arc::ptr_eq(a, b) || a.text == b.text))
                        .then_some(other.hard);
                }
                (same_hard == Some(other.hard)
                    && baseline.to_bits() == old.baselines[line_no].to_bits()
                    && line.glyph_count() == other.glyph_count())
                .then_some(index)
            });
            if let Some(old) = reusable.filter(|old| !chunked && old.chunks.is_empty()) {
                result.spans[leaves + line_no] = old.spans[old.leaves + line_no];
                result.leaf_inputs[line_no] = old.leaf_inputs[line_no];
                continue;
            }
            for (chunk, glyphs) in lines.glyphs_of(line).chunks(GLYPHS_PER_CHUNK).enumerate() {
                let first = chunk * GLYPHS_PER_CHUNK;
                let leaf = (if chunked {
                    result.chunks.push((line_no, first));
                    result.chunks.len() - 1
                } else {
                    line_no
                }) / per_leaf;
                if let Some((old, i)) =
                    reusable.and_then(|old| Some((old, old.leaf(line_no, first)?)))
                {
                    result.spans[leaves + leaf] = old.spans[old.leaves + i];
                    result.leaf_inputs[leaf] = old.leaf_inputs[i];
                    continue;
                }
                let mut span = Bounds::EMPTY;
                let mut max_input = 0.0f32;
                for glyph in glyphs {
                    #[cfg(test)]
                    count(|n| n.glyphs += 1);
                    let (x, y) = (glyph.x, glyph.y);
                    if !x.is_finite() || !y.is_finite() || !baseline.is_finite() {
                        span = Bounds::ALL;
                        continue;
                    }
                    max_input = max_input.max(x.abs()).max(y.abs()).max(baseline.abs());
                    let (mut key, _, _) =
                        physical(glyph, slots[glyph.face as usize], (0.0, 0.0), scale);
                    key.x_bin = 0;
                    key.y_bin = 0;
                    let bound = match envelopes.binary_search_by_key(&key, |(k, _)| *k) {
                        Ok(i) => envelopes[i].1,
                        Err(_) => {
                            let bound = envelope_of(engine, key);
                            if envelopes.len() == ENVELOPES {
                                envelopes.clear();
                            }
                            let i = envelopes
                                .binary_search_by_key(&key, |(k, _)| *k)
                                .unwrap_err();
                            envelopes.insert(i, (key, bound));
                            bound
                        }
                    };
                    span = span.union(bound.translated(
                        f64::from(x) * f64::from(scale),
                        (f64::from(baseline) + f64::from(y)) * f64::from(scale),
                    ));
                }
                result.spans[leaves + leaf] = result.spans[leaves + leaf].union(span);
                result.leaf_inputs[leaf] = result.leaf_inputs[leaf].max(max_input);
            }
        }
        for i in (1..leaves).rev() {
            result.spans[i] = result.spans[2 * i].union(result.spans[2 * i + 1]);
        }
        result.max_input = f64::from(result.leaf_inputs.iter().copied().fold(0., f32::max));
        Some(result)
    }

    fn leaf(&self, line: usize, first: usize) -> Option<usize> {
        if self.chunks.is_empty() {
            return (first == 0 && line < self.chunk_count).then_some(line);
        }
        self.chunks.binary_search(&(line, first)).ok()
    }

    pub(super) fn bytes(&self) -> usize {
        self.spans.capacity() * size_of::<Bounds>()
            + self.chunks.capacity() * size_of::<(usize, usize)>()
            + self.leaf_inputs.capacity() * size_of::<f32>()
    }

    pub fn glyphs<'a>(&self, p: &'a Paragraph, chunk: usize) -> (&'a [LayoutGlyph], f32, u32) {
        let (line, first) = self.chunks.get(chunk).copied().unwrap_or((chunk, 0));
        let glyphs = p.layouts().glyphs_of(&p.layouts().lines[line]);
        (
            &glyphs[first..(first + GLYPHS_PER_CHUNK).min(glyphs.len())],
            p.baselines[line],
            p.layouts().lines[line].run_base,
        )
    }

    /// Bounds in the same pre-transform device-pixel coordinates as our spans.
    /// All uncertain arithmetic fails open. The deliberately generous error
    /// envelope includes CPU baseline mul/add rounding, quantization, integer
    /// rectangle conversion, and f32 affine arithmetic in tiny-skia.
    pub fn viewport(
        &self,
        origin: (f32, f32),
        scale: f32,
        ts: Transform,
        clip: (f32, f32, f32, f32),
    ) -> Option<Bounds> {
        let root = self.spans[1];
        if root.empty() {
            return Some(Bounds::EMPTY);
        }
        let [sx, kx, ky, sy, tx, ty] = [ts.sx, ts.kx, ts.ky, ts.sy, ts.tx, ts.ty].map(f64::from);
        let (ox, oy) = (
            f64::from(origin.0) * f64::from(scale),
            f64::from(origin.1) * f64::from(scale),
        );
        let (x, y, w, h) = (
            f64::from(clip.0),
            f64::from(clip.1),
            f64::from(clip.2),
            f64::from(clip.3),
        );
        if !root.finite()
            || ![sx, kx, ky, sy, tx, ty, ox, oy, x, y, w, h]
                .iter()
                .all(|n| n.is_finite())
        {
            return None;
        }
        if w <= 0.0 || h <= 0.0 {
            return Some(Bounds::EMPTY);
        }
        let magnitude = ox.abs()
            + oy.abs()
            + self.max_input * f64::from(scale)
            + root
                .x0
                .abs()
                .max(root.x1.abs())
                .max(root.y0.abs())
                .max(root.y1.abs())
            + 1.0;
        if magnitude > COORD_LIMIT {
            return None;
        }
        let eps = f64::from(f32::EPSILON);
        let pixel_error = 4.0 + 16.0 * eps * magnitude;
        let dx = 4.0 + 16.0 * eps * ((sx.abs() + kx.abs()) * (magnitude + pixel_error) + tx.abs());
        let dy = 4.0 + 16.0 * eps * ((ky.abs() + sy.abs()) * (magnitude + pixel_error) + ty.abs());
        let det = sx * sy - kx * ky;
        let norm = sx.abs().max(kx.abs()).max(ky.abs()).max(sy.abs());
        if !det.is_finite() || det.abs() <= norm * norm * 1e-8 {
            return None;
        }
        let mut result = Bounds::EMPTY;
        for (px, py) in [
            (x - dx, y - dy),
            (x + w + dx, y - dy),
            (x - dx, y + h + dy),
            (x + w + dx, y + h + dy),
        ] {
            let (px, py) = (px - tx, py - ty);
            let (qx, qy) = (
                (sy * px - kx * py) / det - ox,
                (sx * py - ky * px) / det - oy,
            );
            result = result.union(Bounds {
                x0: qx,
                y0: qy,
                x1: qx,
                y1: qy,
            });
        }
        result = result.expand(pixel_error, pixel_error);
        result.finite().then_some(result)
    }

    pub fn visit(&self, query: Bounds, mut draw: impl FnMut(usize)) -> usize {
        fn walk(index: &Index, node: usize, query: Bounds, draw: &mut impl FnMut(usize)) -> usize {
            if !index.spans[node].overlaps(query) {
                return 1;
            }
            if node >= index.leaves {
                let start = (node - index.leaves) * index.per_leaf;
                for chunk in start..(start + index.per_leaf).min(index.chunk_count) {
                    draw(chunk);
                }
                1
            } else {
                1 + walk(index, node * 2, query, draw) + walk(index, node * 2 + 1, query, draw)
            }
        }
        walk(self, 1, query, &mut draw)
    }
}

/// The union of a glyph's ink over the four x phases. The CPU places every
/// finite glyph on a whole-pixel row (y rounded down): the y phase is
/// always zero. Tiny-skia applies transforms after this raster choice.
fn envelope(engine: &mut Catalog, mut key: GlyphKey) -> Bounds {
    if !f32::from_bits(key.size_bits).is_finite() {
        return Bounds::ALL;
    }
    let mut result = Bounds::EMPTY;
    for bin in 0..4 {
        key.x_bin = bin;
        #[cfg(test)]
        count(|n| n.raster_phases += 1);
        // Reuse only an existing exact-key placement; do not retain extra
        // phases. A kept None is no ink, distinct from an absent entry.
        let placement = if engine.has_placement(&key) {
            #[cfg(test)]
            count(|n| n.cached_placements += 1);
            engine.placement(key)
        } else {
            #[cfg(test)]
            count(|n| n.uncached_calls += 1);
            engine.placement_uncached(key)
        };
        if let Some(p) = placement {
            if p.width != 0 && p.height != 0 {
                result = result.union(Bounds {
                    x0: f64::from(p.left),
                    y0: -f64::from(p.top),
                    x1: f64::from(p.left) + f64::from(p.width),
                    y1: -f64::from(p.top) + f64::from(p.height),
                });
            }
        }
    }
    result
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct BuildWork {
    pub attempts: usize,
    pub glyphs: usize,
    pub raster_phases: usize,
    pub uncached_calls: usize,
    pub cached_placements: usize,
}
#[cfg(test)]
thread_local! { static BUILD_WORK: std::cell::Cell<BuildWork> = const {
    std::cell::Cell::new(BuildWork { attempts: 0, glyphs: 0, raster_phases: 0, uncached_calls: 0, cached_placements: 0 })
}; }
#[cfg(test)]
pub(super) fn build_work() -> BuildWork {
    BUILD_WORK.with(std::cell::Cell::get)
}
#[cfg(test)]
fn count(f: impl FnOnce(&mut BuildWork)) {
    BUILD_WORK.with(|c| {
        let mut value = c.get();
        f(&mut value);
        c.set(value);
    });
}

// Test-only formula without the catalog's shared envelopes or kept
// placements: every phase rendered fresh, envelopes scratch to this build.
#[cfg(test)]
impl Index {
    pub(super) fn uncached_oracle(
        engine: &mut Catalog,
        p: &Paragraph,
        scale: f32,
        limit: usize,
    ) -> Option<Self> {
        let mut envelopes = Vec::new();
        envelopes.try_reserve_exact(ENVELOPES).ok()?;
        Self::build_with(
            engine,
            p,
            scale,
            limit,
            &mut envelopes,
            uncached_envelope_oracle,
            None,
        )
    }

    pub(super) fn assert_same_numeric(&self, other: &Self) {
        assert_eq!(self.leaves, other.leaves);
        assert_eq!(self.max_input.to_bits(), other.max_input.to_bits());
        assert_eq!(self.bytes(), other.bytes());
        let bits = |b: &Bounds| [b.x0, b.y0, b.x1, b.y1].map(f64::to_bits);
        assert_eq!(
            self.spans.iter().map(bits).collect::<Vec<_>>(),
            other.spans.iter().map(bits).collect::<Vec<_>>()
        );
        assert_eq!(self.chunks, other.chunks);
        assert_eq!(self.leaf_inputs, other.leaf_inputs);
    }
}
#[cfg(test)]
fn uncached_envelope_oracle(engine: &mut Catalog, mut key: GlyphKey) -> Bounds {
    if !f32::from_bits(key.size_bits).is_finite() {
        return Bounds::ALL;
    }
    let mut result = Bounds::EMPTY;
    for bin in 0..4 {
        key.x_bin = bin;
        if let Some(p) = engine.render_placement(key) {
            if p.width != 0 && p.height != 0 {
                result = result.union(Bounds {
                    x0: f64::from(p.left),
                    y0: -f64::from(p.top),
                    x1: f64::from(p.left) + f64::from(p.width),
                    y1: -f64::from(p.top) + f64::from(p.height),
                });
            }
        }
    }
    result
}

impl TextEngine {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_clipped_rect(
        &mut self,
        target: &mut Pixmap,
        paragraph: &Paragraph,
        palette: &[RunPaint],
        origin: (f32, f32),
        scale: f32,
        transform: Transform,
        mask: Option<&Mask>,
        rect_clip: Option<[i32; 4]>,
        clip_core: Option<[i32; 4]>,
        clip: (f32, f32, f32, f32),
    ) -> std::ops::Range<u32> {
        self.paint_clipped_impl(
            target, paragraph, palette, origin, scale, transform, mask, None, rect_clip, clip_core,
            clip,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn paint_clipped_lazy(
        &mut self,
        target: &mut Pixmap,
        paragraph: &Paragraph,
        palette: &[RunPaint],
        origin: (f32, f32),
        scale: f32,
        transform: Transform,
        rect_clip: Option<[i32; 4]>,
        clip_core: Option<[i32; 4]>,
        clip: (f32, f32, f32, f32),
        resolve_mask: &mut dyn FnMut() -> Option<Rc<Mask>>,
    ) -> std::ops::Range<u32> {
        self.paint_clipped_impl(
            target,
            paragraph,
            palette,
            origin,
            scale,
            transform,
            None,
            Some(resolve_mask),
            rect_clip,
            clip_core,
            clip,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_clipped_impl(
        &mut self,
        target: &mut Pixmap,
        paragraph: &Paragraph,
        palette: &[RunPaint],
        origin: (f32, f32),
        scale: f32,
        transform: Transform,
        mask: Option<&Mask>,
        mut resolve_mask: Option<&mut dyn FnMut() -> Option<Rc<Mask>>>,
        rect_clip: Option<[i32; 4]>,
        clip_core: Option<[i32; 4]>,
        clip: (f32, f32, f32, f32),
    ) -> std::ops::Range<u32> {
        // Glyph positions already carry device scale.
        let glyph_ts = transform.pre_scale(1.0 / scale, 1.0 / scale);
        let height = target.height();
        let mut rows = if glyph_ts.is_identity() {
            0..0
        } else {
            0..height
        };
        paragraph.layouts();
        let mut catalog = paragraph.source.catalog.borrow_mut();
        let mut cache = paragraph.ink.borrow_mut();
        let _rebuilt = cache.prepare(&mut catalog, paragraph, scale);
        #[cfg(test)]
        if _rebuilt {
            self.ink_builds += 1;
        }
        let paint = PixmapPaint::default();
        let slots = slots(&mut catalog, paragraph.layouts());
        #[cfg(not(target_arch = "x86_64"))]
        let mut scratch = Vec::new();
        let glyph_identity = glyph_ts.is_identity();
        let mut resolved_mask: Option<Option<Rc<Mask>>> = None;
        let mut draw = |g: &LayoutGlyph, baseline: f32, ink: RunPaint| {
            #[cfg(test)]
            {
                self.ink_visits += 1;
            }
            if ink.color[3] == 0 {
                return;
            }
            let (key, x, y) = physical(
                g,
                slots[g.face as usize],
                (origin.0 * scale, (origin.1 + baseline) * scale),
                scale,
            );
            let Some(glyph) = catalog.glyph(key, ink.color) else {
                return;
            };
            let gx = x + glyph.left;
            let gy = y - glyph.top;
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            if glyph_identity {
                let gw = i64::from(glyph.pixmap.width());
                let gh = i64::from(glyph.pixmap.height());
                let gx64 = i64::from(gx);
                let gy64 = i64::from(gy);
                let [rl, rt, rr, rb] = rect_clip
                    .map(|[l, t, r, b]| [i64::from(l), i64::from(t), i64::from(r), i64::from(b)])
                    .unwrap_or([0, 0, i64::from(target.width()), i64::from(target.height())]);
                let vis_x0 = gx64.max(rl).max(0);
                let vis_y0 = gy64.max(rt).max(0);
                let vis_x1 = (gx64 + gw).min(rr).min(i64::from(target.width()));
                let vis_y1 = (gy64 + gh).min(rb).min(i64::from(target.height()));
                if vis_x0 >= vis_x1 || vis_y0 >= vis_y1 {
                    return;
                }
                let inside_core = clip_core.is_some_and(|[cl, ct, cr, cb]| {
                    vis_x0 >= i64::from(cl)
                        && vis_y0 >= i64::from(ct)
                        && vis_x1 <= i64::from(cr)
                        && vis_y1 <= i64::from(cb)
                });
                let glyph_mask: Option<&Mask> = if inside_core {
                    None
                } else if mask.is_some() {
                    mask
                } else if let Some(ref mut f) = resolve_mask {
                    resolved_mask.get_or_insert_with(f).as_deref()
                } else {
                    None
                };
                if blit_glyph_identity(
                    target,
                    &glyph.pixmap,
                    gx,
                    gy,
                    rect_clip,
                    clip_core,
                    glyph_mask,
                    height,
                    &mut rows,
                ) {
                    return;
                }
            }
            let fallback_mask: Option<&Mask> = if mask.is_some() {
                mask
            } else if let Some(ref mut f) = resolve_mask {
                resolved_mask.get_or_insert_with(f).as_deref()
            } else {
                None
            };
            #[cfg(not(target_arch = "x86_64"))]
            if let Some(rect_clip) = rect_clip {
                draw_glyph_rect_clipped(
                    target,
                    &glyph.pixmap,
                    gx,
                    gy,
                    rect_clip,
                    &paint,
                    glyph_ts,
                    height,
                    &mut rows,
                    &mut scratch,
                );
                return;
            }
            if glyph_identity {
                let start = (i64::from(gy) - 1).clamp(0, i64::from(height)) as u32;
                let end = (i64::from(gy) + i64::from(glyph.pixmap.height()) + 1)
                    .clamp(0, i64::from(height)) as u32;
                if start < end {
                    rows = if rows.is_empty() {
                        start..end
                    } else {
                        rows.start.min(start)..rows.end.max(end)
                    };
                }
            }
            target.draw_pixmap(
                gx,
                gy,
                glyph.pixmap.as_ref(),
                &paint,
                glyph_ts,
                fallback_mask,
            );
        };
        if let Some((index, query)) = cache.index.as_ref().and_then(|index| {
            index
                .viewport(origin, scale, glyph_ts, clip)
                .map(|query| (index, query))
        }) {
            let _nodes = index.visit(query, |chunk| {
                let (glyphs, baseline, base) = index.glyphs(paragraph, chunk);
                for g in glyphs {
                    draw(g, baseline, palette[g.run(base)]);
                }
            });
            #[cfg(test)]
            {
                self.ink_nodes += _nodes;
            }
        } else {
            for (g, baseline, ink) in paragraph.paint_glyphs(palette) {
                draw(g, baseline, ink);
            }
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn array_budget_and_checked_dimensions_refuse_before_allocation() {
        assert!(storage(usize::MAX, MAX_BYTES).is_none());
        assert!(storage(200_000, MAX_BYTES).is_none());
        assert!(storage(1_000, 64).is_none());
        assert!(storage(1_000, MAX_BYTES).is_some());
    }
    #[test]
    fn unknown_span_keeps_original_order_without_hiding_known_neighbors() {
        let index = Index {
            lifetime: std::sync::Arc::new(()),
            spans: vec![Bounds::EMPTY, Bounds::ALL, Bounds::ALL, Bounds::ALL],
            chunks: Vec::new(),
            chunk_count: 2,
            per_leaf: 1,
            leaves: 2,
            max_input: 0.0,
            leaf_inputs: vec![0.; 2],
        };
        let mut order = Vec::new();
        index.visit(
            Bounds {
                x0: 0.0,
                y0: 0.0,
                x1: 1.0,
                y1: 1.0,
            },
            |line| order.push(line),
        );
        assert_eq!(order, [0, 1]);
    }
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    #[test]
    fn blit_glyph_identity_matches_tiny_skia_with_rect_clip_core_and_mask() {
        #[cfg(target_arch = "aarch64")]
        if !has_neon() {
            return;
        }
        use tiny_skia::{Color, FillRule, PathBuilder, Rect};
        let mut glyph = Pixmap::new(19, 17).unwrap();
        for (i, p) in glyph.pixels_mut().iter_mut().enumerate() {
            let a = match i % 7 {
                0 => 0,
                1 => 255,
                _ => ((i * 53) % 256) as u8,
            };
            *p = Color::from_rgba8((i * 29) as u8, (i * 71) as u8, (i * 113) as u8, a)
                .premultiply()
                .to_color_u8();
        }
        let mut full_mask = Mask::new(64, 48).unwrap();
        for (i, cov) in full_mask.data_mut().iter_mut().enumerate() {
            let x = i % 64;
            let y = i / 64;
            *cov = if (16..48).contains(&x) && (12..36).contains(&y) {
                255
            } else {
                ((x * 13 + y * 29) % 256) as u8
            };
        }
        let mut rect_mask = Mask::new(64, 48).unwrap();
        rect_mask.fill_path(
            &PathBuilder::from_rect(Rect::from_ltrb(8.0, 6.0, 54.0, 40.0).unwrap()),
            FillRule::Winding,
            false,
            Transform::identity(),
        );
        for (gx, gy) in [(-5, -4), (4, 3), (20, 14), (50, 35), (70, 50)] {
            let mut base = Pixmap::new(64, 48).unwrap();
            for (i, p) in base.pixels_mut().iter_mut().enumerate() {
                *p = Color::from_rgba8(
                    (i * 17) as u8,
                    (i * 31) as u8,
                    (i * 43) as u8,
                    (i * 11) as u8,
                )
                .premultiply()
                .to_color_u8();
            }
            for mode in 0..3 {
                let mut actual = base.clone();
                let mut expected = base.clone();
                let mut rows = 0..0;
                match mode {
                    0 => {
                        assert!(blit_glyph_identity(
                            &mut actual,
                            &glyph,
                            gx,
                            gy,
                            None,
                            None,
                            None,
                            48,
                            &mut rows
                        ));
                        expected.draw_pixmap(
                            gx,
                            gy,
                            glyph.as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            None,
                        );
                    }
                    1 => {
                        assert!(blit_glyph_identity(
                            &mut actual,
                            &glyph,
                            gx,
                            gy,
                            Some([8, 6, 54, 40]),
                            None,
                            None,
                            48,
                            &mut rows
                        ));
                        expected.draw_pixmap(
                            gx,
                            gy,
                            glyph.as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            Some(&rect_mask),
                        );
                    }
                    _ => {
                        assert!(blit_glyph_identity(
                            &mut actual,
                            &glyph,
                            gx,
                            gy,
                            None,
                            Some([16, 12, 48, 36]),
                            Some(&full_mask),
                            48,
                            &mut rows
                        ));
                        expected.draw_pixmap(
                            gx,
                            gy,
                            glyph.as_ref(),
                            &PixmapPaint::default(),
                            Transform::identity(),
                            Some(&full_mask),
                        );
                    }
                }
                assert_eq!(
                    actual.data(),
                    expected.data(),
                    "mode={mode} gx={gx} gy={gy}"
                );
            }
        }
    }
}
