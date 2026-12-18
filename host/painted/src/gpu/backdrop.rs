//! CSS `backdrop-filter` on the GPU painter (LLP 1053.000 D2).
//!
//! Vello draws a frame in one pass and cannot read what it has drawn, so a
//! backdrop flushes the scene into a texture. Only the patch under the
//! border box returns to the CPU for blur and saturation (`exact_svg_raster`).
//! The scene restarts from the texture with the open layers restored and
//! the filtered patch clipped to the box. Each flush costs one render and
//! composites the preceding content of an opacity group early (LLP 1053.000 §3).

use super::{shape, Gpu, Rect4};
use crate::paint::Shape;
use exact_kernel::style::{BackdropFilter, BackdropOp};
use std::sync::Arc;
use tiny_skia::{IntSize, Pixmap, Transform};
use vello::kurbo::{Affine, BezPath, Rect, Shape as _};
use vello::peniko::{
    BlendMode, Color, Compose, Fill, ImageAlphaType, ImageBrush, ImageData, ImageFormat, Mix,
};

/// A layer open in the scene, as pushed, so a flush can push it again.
#[derive(Clone)]
pub(super) enum Layer {
    Clip(Fill, Affine, BezPath),
    Union(Affine, Vec<(Fill, BezPath)>, Rect),
    Opacity(f32),
    /// An isolated group clipped to a path: a mask's (LLP 1077 D2).
    Group(Affine, BezPath),
}

impl Layer {
    pub(super) fn svg_clip(clip: &exact_kernel::svg::scene::Clip, a: Affine) -> Self {
        let mut paths = Vec::new();
        for shape in &clip.shapes {
            let mut b = BezPath::new();
            for seg in &shape.path.0 {
                match *seg {
                    exact_kernel::svg::Seg::Move(x, y) => b.move_to((x as f64, y as f64)),
                    exact_kernel::svg::Seg::Line(x, y) => b.line_to((x as f64, y as f64)),
                    exact_kernel::svg::Seg::Cubic(p, q, r, s, x, y) => b.curve_to(
                        (p as f64, q as f64),
                        (r as f64, s as f64),
                        (x as f64, y as f64),
                    ),
                    exact_kernel::svg::Seg::Close => b.close_path(),
                }
            }
            let rule = if shape.even_odd {
                Fill::EvenOdd
            } else {
                Fill::NonZero
            };
            paths.push((rule, b));
        }
        if paths.len() <= 1 {
            let (rule, path) = paths.pop().unwrap_or((Fill::NonZero, BezPath::new()));
            Self::Clip(rule, a, path)
        } else {
            let bounds = paths
                .iter()
                .map(|(_, p)| p.bounding_box())
                .reduce(|a, b| a.union(b))
                .unwrap();
            Self::Union(a, paths, bounds)
        }
    }

    pub(super) fn bounds(&self) -> Option<Rect> {
        match self {
            Self::Clip(_, a, path) | Self::Group(a, path) => {
                Some(a.transform_rect_bbox(path.bounding_box()))
            }
            Self::Union(a, _, bounds) => Some(a.transform_rect_bbox(*bounds)),
            Self::Opacity(_) => None,
        }
    }

    fn pop(&self, scene: &mut vello::Scene) {
        if let Self::Union(a, paths, bounds) = self {
            // Union each child's coverage before masking the isolated content.
            scene.push_layer(
                Fill::NonZero,
                BlendMode::new(Mix::Normal, Compose::DestIn),
                1.0,
                *a,
                bounds,
            );
            for (rule, path) in paths {
                scene.fill(*rule, *a, Color::WHITE, None, path);
            }
            scene.pop_layer();
        }
        scene.pop_layer();
    }
}

struct Pixels(Arc<Pixmap>);
impl AsRef<[u8]> for Pixels {
    fn as_ref(&self) -> &[u8] {
        self.0.data()
    }
}

pub(super) fn brush(p: Arc<Pixmap>) -> ImageBrush {
    let (width, height) = (p.width(), p.height());
    ImageBrush::new(ImageData {
        data: vello::peniko::Blob::new(Arc::new(Pixels(p))),
        format: ImageFormat::Rgba8,
        alpha_type: ImageAlphaType::AlphaPremultiplied,
        width,
        height,
    })
}

impl Gpu {
    pub(super) fn push_recorded(&mut self, layer: Layer) {
        if !self.record(super::rows::Op::Push(layer.clone())) {
            self.push_layer(&layer);
        }
        self.layers.push(layer);
    }

    pub(super) fn push_layer(&mut self, layer: &Layer) {
        match layer {
            Layer::Clip(fill, a, path) => self.scene.push_clip_layer(*fill, *a, path),
            Layer::Union(a, _, bounds) => {
                self.scene
                    .push_layer(Fill::NonZero, Mix::Normal, 1.0, *a, bounds)
            }
            Layer::Group(a, path) => {
                self.scene
                    .push_layer(Fill::NonZero, Mix::Normal, 1.0, *a, path)
            }
            Layer::Opacity(alpha) => {
                let whole = Rect::new(
                    0.0,
                    0.0,
                    (self.width * self.scale) as f64,
                    (self.height * self.scale) as f64,
                );
                self.scene
                    .push_layer(Fill::NonZero, Mix::Normal, *alpha, Affine::IDENTITY, &whole);
            }
        }
    }

    pub(super) fn pop_recorded(&mut self) {
        if let Some(layer) = self.layers.pop() {
            if !self.record(super::rows::Op::Pop) {
                layer.pop(&mut self.scene);
            }
        }
    }

    pub(super) fn draw_island(&mut self, brush: &ImageBrush, dst: Rect4, ts: Transform, mode: u8) {
        if mode != 0 && !self.rows.capture.is_empty() {
            let ts = self.record_transform(ts);
            self.record(super::rows::Op::BlendIsland(brush.clone(), dst, ts, mode));
            return;
        }
        let place = self.affine(ts)
            * Affine::translate((f64::from(dst.0), f64::from(dst.1)))
            * Affine::scale_non_uniform(
                f64::from(dst.2) / f64::from(brush.image.width),
                f64::from(dst.3) / f64::from(brush.image.height),
            );
        if mode == 0 {
            self.scene.draw_image(brush, place);
            return;
        }
        use vello::peniko::Mix as M;
        let mix = [
            M::Normal,
            M::Multiply,
            M::Screen,
            M::Overlay,
            M::Darken,
            M::Lighten,
            M::ColorDodge,
            M::ColorBurn,
            M::HardLight,
            M::SoftLight,
            M::Difference,
            M::Exclusion,
            M::Hue,
            M::Saturation,
            M::Color,
            M::Luminosity,
        ][mode.min(15) as usize];
        self.blend_island(brush, place, mix);
    }

    /// Draw `brush` at `place`, blended by `mix` with what the innermost
    /// opacity or mask group holds under it (LLP 1055.000 D19).
    fn blend_island(&mut self, brush: &ImageBrush, place: Affine, mix: Mix) {
        let layers = std::mem::take(&mut self.layers);
        let first_clip = layers
            .iter()
            .rposition(|layer| matches!(layer, Layer::Opacity(_) | Layer::Group(..)))
            .map_or(0, |i| i + 1);
        let clips = &layers[first_clip..];
        // Vello isolates the edge tiles of a clip and all tiles of a union.
        // Put the clips inside the blend so they mask the source, not its backdrop.
        // Draws before and after the island composite a shared antialiased clip
        // edge separately, as the CPU painter's per-draw masks do.
        for clip in clips.iter().rev() {
            clip.pop(&mut self.scene);
        }
        let whole = Rect::new(
            0.,
            0.,
            (self.width * self.scale) as f64,
            (self.height * self.scale) as f64,
        );
        self.scene
            .push_layer(Fill::NonZero, mix, 1., Affine::IDENTITY, &whole);
        for clip in clips {
            self.push_layer(clip);
        }
        self.scene.draw_image(brush, place);
        for clip in clips.iter().rev() {
            clip.pop(&mut self.scene);
        }
        self.scene.pop_layer();
        for clip in clips {
            self.push_layer(clip);
        }
        self.layers = layers;
    }

    pub(super) fn filter_backdrop(&mut self, s: &Shape, filter: &BackdropFilter, ts: Transform) {
        let ts = self.record_transform(ts);
        if self.record(super::rows::Op::Backdrop(*s, filter.clone(), ts)) {
            return;
        }
        if s.rect.2 <= 0.0 || s.rect.3 <= 0.0 || self.image_refused {
            return;
        }
        let (fw, fh) = self.frame_size();
        let a = self.affine(ts);
        let b = a.transform_rect_bbox(Rect::new(
            s.rect.0 as f64,
            s.rect.1 as f64,
            (s.rect.0 + s.rect.2) as f64,
            (s.rect.1 + s.rect.3) as f64,
        ));
        let (x0, y0) = (b.x0.floor().max(0.0), b.y0.floor().max(0.0));
        let (x1, y1) = (
            b.x1.ceil().min(f64::from(fw)),
            b.y1.ceil().min(f64::from(fh)),
        );
        if !(x0 < x1 && y0 < y1) {
            return;
        }
        let mut snapshot = self.scene.clone();
        for layer in self.layers.iter().rev() {
            layer.pop(&mut snapshot);
        }
        let Ok(texture) = self.render_to_target(&snapshot) else {
            return;
        };
        let (w, h) = ((x1 - x0) as u32, (y1 - y0) as u32);
        let Ok(mut pixels) = self.read_back(&texture, (x0 as u32, y0 as u32, w, h)) else {
            return;
        };

        // This render consumed the previous snapshot. Reuse its texture as
        // the next target and its atlas entry for the new snapshot.
        let frame = self.backdrop.get_or_insert_with(|| ImageData {
            data: vello::peniko::Blob::new(Arc::new(&[])),
            format: ImageFormat::Rgba8,
            alpha_type: ImageAlphaType::AlphaPremultiplied,
            width: fw,
            height: fh,
        });
        let previous = self.renderer.lock().unwrap().override_image(
            frame,
            Some(wgpu::TexelCopyTextureInfoBase {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            }),
        );
        self.target = previous.map(|source| source.texture.create_view(&Default::default()));
        self.scene.reset();
        self.scene
            .draw_image(&ImageBrush::new(frame.clone()), Affine::IDENTITY);
        let open = std::mem::take(&mut self.layers);
        for layer in &open {
            self.push_layer(layer);
        }
        self.layers = open;
        let k = a.determinant().abs().sqrt() as f32;
        for op in &filter.0 {
            match op {
                BackdropOp::Blur(sigma) => {
                    exact_svg_raster::backdrop_blur(&mut pixels, w as usize, h as usize, sigma * k)
                }
                BackdropOp::Saturate(amount) => {
                    exact_svg_raster::backdrop_saturate(&mut pixels, *amount)
                }
            }
        }
        let Some(patch) = IntSize::from_wh(w, h).and_then(|s| Pixmap::from_vec(pixels, s)) else {
            return;
        };
        self.scene.push_clip_layer(Fill::NonZero, a, &shape(s));
        self.scene
            .draw_image(&brush(Arc::new(patch)), Affine::translate((x0, y0)));
        self.scene.pop_layer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exact_kernel::svg::scene::{Clip, ClipShape};
    use vello::kurbo::Point;

    fn clip(children: &[(&str, bool)]) -> Clip {
        Clip {
            shapes: children
                .iter()
                .map(|(d, even_odd)| ClipShape {
                    path: exact_kernel::svg::parse_d_whole(d).unwrap(),
                    even_odd: *even_odd,
                })
                .collect(),
            then: None,
        }
    }

    fn covers(layer: &Layer, point: Point) -> bool {
        let filled = |rule, path: &BezPath, a: Affine| {
            let winding = path.winding(a.inverse() * point);
            match rule {
                Fill::NonZero => winding != 0,
                Fill::EvenOdd => winding % 2 != 0,
            }
        };
        match layer {
            Layer::Clip(rule, a, path) => filled(*rule, path, *a),
            Layer::Union(a, paths, _) => paths.iter().any(|(rule, path)| filled(*rule, path, *a)),
            _ => panic!("expected a clip"),
        }
    }

    #[test]
    fn svg_clip_children_union_without_cancelling_windings_or_holes() {
        let transform = Affine::translate((7., 9.)) * Affine::scale(2.);
        let cases = [
            // Opposite windings under different rules still cover the triangle.
            vec![("M0 0 H80 L0 80 Z", false), ("M0 0 V80 L80 0 Z", true)],
            // Evenodd belongs to each child; their overlap stays filled.
            vec![("M0 0 H80 V80 H0 Z", true), ("M10 10 H90 V90 H10 Z", true)],
            // A nonzero sibling must not fill the evenodd child's hole.
            vec![
                ("M0 0 H90 V90 H0 Z M10 10 H40 V40 H10 Z", true),
                ("M60 60 H80 V80 H60 Z", false),
            ],
        ];
        for (i, children) in cases.iter().enumerate() {
            let layer = Layer::svg_clip(&clip(children), transform);
            assert_eq!(
                covers(&layer, transform * Point::new(20., 20.)),
                i != 2,
                "clip {i} at its overlap or hole",
            );
            assert!(covers(&layer, transform * Point::new(5., 5.)));
            assert!(!covers(&layer, transform * Point::new(95., 95.)));
        }
        assert!(!covers(
            &Layer::svg_clip(&clip(&[]), transform),
            Point::ZERO
        ));
    }

    #[test]
    fn blended_islands_read_through_clips_but_not_opacity_groups() {
        use crate::paint::Backend;

        let Some(mut gpu) = crate::test_device(Gpu::new()) else {
            return;
        };
        let mut red = Pixmap::new(100, 100).unwrap();
        red.fill(tiny_skia::Color::from_rgba8(255, 0, 0, 255));
        let red = Arc::new(red);
        let identity = Transform::identity();
        let page = Shape::rect((0., 0., 100., 100.));
        let rect = Shape::rect((19., 21., 56., 52.));
        let union = clip(&[
            ("M19 21 H75 V55 H19 Z", false),
            ("M19 51 H53 V73 H19 Z", false),
        ]);
        let green = [0, 255, 0, 255];
        let black = [0, 0, 0, 255];
        let blue = [0, 0, 255, 255];
        let mut failures = Vec::new();

        gpu.begin(100., 100., 1.);
        gpu.row_begin(1, (110., 120.), None);
        gpu.island_image(red.clone(), (110., 120., 100., 100.), identity, 1);
        gpu.row_end((110., 120., 100., 100.));
        gpu.finish().unwrap();

        for (svg, kept, isolated) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, true, false),
            (false, false, true),
        ] {
            gpu.begin(100., 100., 1.);
            gpu.fill(&page, green, identity);
            if isolated {
                gpu.push_opacity(0.5);
            }
            if svg {
                assert_eq!(gpu.push_svg_clip(&union, identity), 1);
            } else {
                gpu.push_clip(&rect, identity);
            }
            if kept {
                let scaled = Transform::from_row(0.8, 0., 0., 0.8, 10., 10.);
                gpu.row_draw_through(1, scaled, page.rect);
            } else {
                gpu.island_image(red.clone(), page.rect, identity, 1);
            }
            if !isolated {
                gpu.fill(&Shape::rect((10., 40., 80., 2.)), blue, identity);
            }
            gpu.pop_clip();
            if isolated {
                gpu.pop_opacity();
            }
            let frame = gpu.finish().unwrap();
            let blend = if isolated { [128, 127, 0, 255] } else { black };
            let mut samples = vec![
                (19, 48, blend),
                (18, 48, green),
                (74, 48, blend),
                (75, 48, green),
                (36, 21, blend),
                (36, 20, green),
                (36, 72, blend),
                (36, 73, green),
                (40, 48, blend),
            ];
            if svg {
                samples.extend([
                    (52, 66, black),
                    (53, 66, green),
                    (64, 54, black),
                    (64, 55, green),
                ]);
            }
            if !isolated {
                samples.extend([(19, 40, blue), (18, 40, green)]);
            }
            for (x, y, expected) in samples {
                let actual = frame.pixel(x, y).unwrap();
                let actual = [actual.red(), actual.green(), actual.blue(), actual.alpha()];
                let tolerance = u8::from(isolated);
                if actual
                    .iter()
                    .zip(expected)
                    .any(|(&a, e)| a.abs_diff(e) > tolerance)
                {
                    failures.push(format!("svg={svg}, kept={kept}, isolated={isolated}, ({x}, {y}): {actual:?}, expected {expected:?}"));
                }
            }
        }
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    }

    #[test]
    fn successive_backdrops_reuse_one_gpu_image_and_read_only_the_patch() {
        use crate::paint::Backend;
        use vello::low_level::vello_encoding::Patch;

        let Some(mut gpu) = crate::test_device(Gpu::new()) else {
            return;
        };
        let gray = BackdropFilter(vec![BackdropOp::Saturate(0.)]);
        let mut first = None;
        gpu.begin(160., 48., 1.);
        gpu.backdrop_filter(
            &Shape::rect((160., 0., 10., 10.)),
            &gray,
            Transform::identity(),
        );
        assert!(gpu.target.is_none() && gpu.backdrop.is_none());
        for x in [11., 55., 99.] {
            let ts = Transform::from_translate(x, 17.);
            gpu.fill(&Shape::rect((0., 0., 32., 18.)), [255, 0, 0, 255], ts);
            gpu.backdrop_filter(&Shape::rect((0., 0., 23., 13.)), &gray, ts);

            let [Patch::Image { image: frame, .. }, Patch::Image { image: patch, .. }] =
                gpu.scene.encoding().resources.patches.as_slice()
            else {
                panic!("expected the frame and its filtered patch");
            };
            assert!(frame.data.is_empty(), "the frame must stay on the GPU");
            assert_eq!(patch.data.len(), 23 * 13 * 4);
            let previous = first.get_or_insert_with(|| frame.clone());
            assert_eq!(
                previous.data.id(),
                frame.data.id(),
                "one override per frame"
            );
        }
        // Each row occupies one aligned block, even though it has only 92 bytes.
        assert_eq!(gpu.readback.as_ref().unwrap().size(), 13 * 256);
        let frame = gpu.finish().unwrap();
        for x in [11, 55, 99] {
            let inside = frame.pixel(x + 22, 29).unwrap();
            assert_eq!([inside.red(), inside.green(), inside.blue()], [54; 3]);
            let outside = frame.pixel(x + 23, 29).unwrap();
            assert_eq!(
                [outside.red(), outside.green(), outside.blue()],
                [255, 0, 0]
            );
        }
        gpu.begin(160., 48., 1.);
        assert!(gpu
            .renderer
            .lock()
            .unwrap()
            .override_image(&first.unwrap(), None)
            .is_none());
    }

    #[test]
    #[ignore = "requires a native GPU adapter; run explicitly in native validation"]
    fn svg_clip_union_intersects_and_restores_through_rows_and_backdrops() {
        use crate::paint::Backend;

        let mut gpu = Gpu::new().expect("native GPU adapter");
        let mut clip = clip(&[("M0 0 H80 L0 80 Z", false), ("M0 0 V80 L80 0 Z", true)]);
        clip.then = Some(Box::new(self::clip(&[("M0 0 H40 V80 H0 Z", false)])));
        for scale in [1., 2.] {
            for retained in [false, true] {
                gpu.page([0, 0, 255, 255]);
                gpu.begin(120., 120., scale);
                if retained {
                    gpu.row_begin(1, (10., 10.), None);
                }
                let ts = Transform::from_translate(10., 10.);
                let depth = gpu.push_svg_clip(&clip, ts);
                gpu.fill(&Shape::rect((0., 0., 80., 80.)), [255, 0, 0, 255], ts);
                gpu.backdrop_filter(
                    &Shape::rect((12., 12., 20., 20.)),
                    &BackdropFilter(vec![BackdropOp::Saturate(1.)]),
                    ts,
                );
                for _ in 0..depth {
                    gpu.pop_clip();
                }
                let (x, y) = if retained {
                    gpu.row_end((10., 10., 80., 80.));
                    gpu.row_draw(1, (30., 20.), (30., 20., 80., 80.));
                    (30., 20.)
                } else {
                    (10., 10.)
                };
                gpu.fill(
                    &Shape::rect((100., 100., 10., 10.)),
                    [0, 255, 0, 255],
                    Transform::identity(),
                );
                assert!(gpu.layers.is_empty());
                let frame = gpu.finish().unwrap();
                for (px, py, color) in [
                    (x + 20., y + 20., [255, 0, 0, 255]),
                    (x + 50., y + 20., [0, 0, 255, 255]),
                    (x + 30., y + 60., [0, 0, 255, 255]),
                    (105., 105., [0, 255, 0, 255]),
                ] {
                    assert_eq!(
                        frame
                            .pixel((px * scale) as u32, (py * scale) as u32)
                            .unwrap(),
                        tiny_skia::PremultipliedColorU8::from_rgba(
                            color[0], color[1], color[2], color[3],
                        )
                        .unwrap(),
                        "scale={scale}, retained={retained}, point=({px}, {py})",
                    );
                }
            }
        }
    }
}
