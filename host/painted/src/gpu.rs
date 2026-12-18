//! The GPU painter encodes shapes, images and glyph runs in a Vello scene.
//! Desktop hosts read the final frame from an `Rgba8Unorm` texture. Android
//! can present the scene directly. Both paths read back just the visible
//! patch for each backdrop filter.
//!
//! The painter creates the device and compiles pipelines at boot. Drivers
//! with a persistent pipeline cache can reuse those shaders on later launches.
//!
//! @ref LLP 1015 §2 and §7, LLP 1009 D1 and D5

#![allow(unsafe_code)]

use crate::image::Bitmap;
use crate::paint::border::BorderFill;
use crate::paint::{bezier_outline as shape, bezier_path as bez, Backend, Rect4, Shape, POINTER};
use crate::text::{Paragraph, RunPaint, TextEngine};
mod backdrop;
mod images;
mod mask;
#[cfg(target_os = "android")]
mod present;
mod rows;
use crate::paint::GradientPaint;
use exact_kernel::gradient::Geometry;
use images::ImageCache;
#[cfg(target_os = "android")]
pub use present::{current_window, set_window};
use std::num::NonZeroUsize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tiny_skia::{IntSize, Pixmap, Transform};
use vello::kurbo::{Affine, BezPath, Rect, Stroke};
use vello::peniko::{Color, Fill, Gradient, ImageBrush, Mix};
use vello::{AaConfig, AaSupport, RenderParams, Renderer, RendererOptions};

/// The vello backend on one device.
pub struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    /// Shared with Android's present thread (`gpu/present.rs`), which renders
    /// while the next frame is painted.
    renderer: Arc<std::sync::Mutex<Renderer>>,
    image_refused: bool,
    /// The page's colour ([`Backend::page`]); white until one is told.
    page: Option<[u8; 4]>,
    scene: vello::Scene,
    scale: f32,
    width: f32,
    height: f32,
    target: Option<wgpu::TextureView>,
    readback: Option<wgpu::Buffer>,
    /// Image brushes by the picture's address, each entry holding the
    /// picture so the address cannot be reused while the brush is cached.
    images: ImageCache,
    /// 2D canvas snapshots as image brushes, by snapshot identity (LLP 1056
    /// D7): a new revision is a new `Arc`, so a new upload.
    canvas_brushes: std::collections::HashMap<usize, (Arc<Pixmap>, vello::peniko::ImageBrush)>,
    /// The clip and opacity layers open in the scene (a backdrop flush
    /// pushes them again, LLP 1053.000 D2).
    layers: Vec<backdrop::Layer>,
    /// The most recent backdrop snapshot. Later filters replace its texture.
    backdrop: Option<vello::peniko::ImageData>,
    rows: rows::Rows,
    /// The adapter's name.
    pub adapter: String,
    /// The wgpu backend's name (`Vulkan`, `Metal`, …).
    pub api: String,
    /// Instance, adapter, and device, milliseconds.
    pub device_ms: f64,
    /// vello's renderer — the shaders — milliseconds.
    pub shaders_ms: f64,
    /// Whether a pipeline cache file for this adapter was found and handed
    /// to the driver (whether it was used shows in `shaders_ms`).
    pub cached: bool,
    /// The last frame's encode, render, and readback, milliseconds.
    pub last_ms: (f64, f64),
    /// The window frames are presented to instead of read back (Android).
    #[cfg(target_os = "android")]
    present: Option<present::Presenting>,
    /// Images retired while a frame that may draw them is still rendering
    /// on the present thread; it unregisters them after its next render.
    #[cfg(target_os = "android")]
    retired: Vec<vello::peniko::ImageData>,
}

/// Run a future to completion on this thread (wgpu's requests complete
/// synchronously on native backends).
fn block_on<F: std::future::Future>(f: F) -> F::Output {
    use std::task::{Context, Poll, RawWaker, RawWakerVTable, Waker};
    fn noop(_: *const ()) {}
    fn clone(p: *const ()) -> RawWaker {
        RawWaker::new(p, &VTABLE)
    }
    static VTABLE: RawWakerVTable = RawWakerVTable::new(clone, noop, noop, noop);
    // SAFETY: the vtable's functions do nothing and the data pointer is null and never read.
    let waker = unsafe { Waker::from_raw(RawWaker::new(std::ptr::null(), &VTABLE)) };
    let mut cx = Context::from_waker(&waker);
    let mut f = std::pin::pin!(f);
    loop {
        if let Poll::Ready(v) = f.as_mut().poll(&mut cx) {
            return v;
        }
        std::thread::yield_now();
    }
}

// Vello 0.10's coarse pass binds eight storage buffers and uses 16 KiB
// of workgroup memory; the scan passes use 256 threads. Area AA's fine
// pass binds two sampled textures and one storage texture (vello/src/shaders.rs).
fn requested_limits(available: wgpu::Limits) -> Result<wgpu::Limits, String> {
    let limits = wgpu::Limits::default().or_worse_values_from(&available);
    let needed = wgpu::Limits {
        max_bind_groups: 1,
        max_bindings_per_bind_group: 9,
        max_storage_buffers_per_shader_stage: 8,
        max_uniform_buffers_per_shader_stage: 1,
        max_sampled_textures_per_shader_stage: 2,
        max_storage_textures_per_shader_stage: 1,
        max_compute_workgroup_storage_size: 16384,
        max_compute_invocations_per_workgroup: 256,
        max_compute_workgroup_size_x: 256,
        max_compute_workgroup_size_y: 16,
        max_compute_workgroup_size_z: 1,
        ..limits.clone()
    };
    let mut error = None;
    needed.check_limits_with_fail_fn(&limits, true, |name, need, have| {
        error = Some(format!(
            "Vello needs {name} >= {need}, adapter offers {have}"
        ));
    });
    error.map_or(Ok(limits), Err)
}

/// Use the configured cache directory or the user's default cache.
fn cache_path(key: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("EXACT_CACHE")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("XDG_CACHE_HOME").map(|d| PathBuf::from(d).join("exact")))
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/exact")))?;
    let safe: String = key
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    Some(dir.join(format!("pipelines-{safe}.bin")))
}

impl Gpu {
    /// Create the device and vello's renderer; `Err` names why there is no
    /// GPU (no adapter, no device, a renderer that failed).
    pub fn new() -> Result<Gpu, String> {
        let t0 = Instant::now();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        #[cfg(target_os = "android")]
        let window = present::surface(&instance)?;
        #[cfg(target_os = "android")]
        let compatible_surface = window.as_ref().map(|w| &w.0);
        #[cfg(not(target_os = "android"))]
        let compatible_surface = None;
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface,
            ..Default::default()
        }))
        .map_err(|e| format!("no adapter: {e}"))?;
        let info = adapter.get_info();
        let caching = adapter.features().contains(wgpu::Features::PIPELINE_CACHE);
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("exact"),
            required_limits: requested_limits(adapter.limits())?,
            required_features: if caching {
                wgpu::Features::PIPELINE_CACHE
            } else {
                wgpu::Features::empty()
            },
            ..Default::default()
        }))
        .map_err(|e| format!("no device: {e}"))?;
        let device_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = Instant::now();
        let path = if caching {
            wgpu::util::pipeline_cache_key(&info).and_then(|k| cache_path(&k))
        } else {
            None
        };
        let data = path.as_ref().and_then(|p| std::fs::read(p).ok());
        let cached = data.is_some();
        let cache = if caching {
            // SAFETY: the bytes are what this driver's cache wrote earlier on
            // this machine (or nothing); wgpu validates the header and
            // `fallback` makes a mismatch an empty cache, never a crash.
            Some(unsafe {
                device.create_pipeline_cache(&wgpu::PipelineCacheDescriptor {
                    label: Some("exact"),
                    data: data.as_deref(),
                    fallback: true,
                })
            })
        } else {
            None
        };
        let renderer = Renderer::new(
            &device,
            RendererOptions {
                use_cpu: false,
                antialiasing_support: AaSupport::area_only(),
                num_init_threads: if cfg!(target_os = "macos") {
                    NonZeroUsize::new(1)
                } else {
                    None
                },
                pipeline_cache: cache.clone(),
            },
        )
        .map_err(|e| format!("vello: {e}"))?;
        let renderer = Arc::new(std::sync::Mutex::new(renderer));
        let shaders_ms = t1.elapsed().as_secs_f64() * 1000.0;
        #[cfg(target_os = "android")]
        let present = window
            .map(|(surface, w, h)| {
                present::Presenting::new(surface, (w, h), &adapter, &device, &queue, &renderer)
            })
            .transpose()?;
        if let (Some(cache), Some(path)) = (cache.as_ref(), path) {
            if let Some(bytes) = cache.get_data() {
                if data.as_deref() != Some(bytes.as_slice()) {
                    // Whole or absent, never truncated: written beside and
                    // renamed into place, so a crash mid-write or two
                    // launches at once leave the old file or none.
                    if let Some(dir) = path.parent() {
                        let _ = std::fs::create_dir_all(dir);
                    }
                    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
                    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, &path).is_err()
                    {
                        let _ = std::fs::remove_file(&tmp);
                    }
                }
            }
        }
        Ok(Gpu {
            device,
            queue,
            renderer,
            image_refused: false,
            page: None,
            scene: vello::Scene::new(),
            scale: 1.0,
            width: 1.0,
            height: 1.0,
            target: None,
            readback: None,
            images: ImageCache::default(),
            canvas_brushes: Default::default(),
            layers: Vec::new(),
            backdrop: None,
            rows: rows::Rows::default(),
            adapter: info.name.clone(),
            api: format!("{:?}", info.backend),
            device_ms,
            shaders_ms,
            cached,
            last_ms: (0.0, 0.0),
            #[cfg(target_os = "android")]
            present,
            #[cfg(target_os = "android")]
            retired: Vec::new(),
        })
    }

    /// The frame's size in device pixels.
    fn frame_size(&self) -> (u32, u32) {
        (
            ((self.width * self.scale).round() as u32).max(1),
            ((self.height * self.scale).round() as u32).max(1),
        )
    }

    fn render_to_target(&mut self, scene: &vello::Scene) -> Result<wgpu::Texture, String> {
        let (width, height) = self.frame_size();
        let view = self.target(width, height);
        let [r, g, b, a] = self.page.unwrap_or([255; 4]);
        self.renderer
            .lock()
            .unwrap()
            .render_to_texture(
                &self.device,
                &self.queue,
                scene,
                &view,
                &RenderParams {
                    base_color: Color::from_rgba8(r, g, b, a),
                    width,
                    height,
                    antialiasing_method: AaConfig::Area,
                },
            )
            .map_err(|e| format!("vello render: {e}"))?;
        Ok(view.texture().clone())
    }

    /// Render `scene` and read it back: the frame's pixels.
    fn render_scene(&mut self, scene: &vello::Scene) -> Result<Pixmap, String> {
        let t0 = Instant::now();
        let texture = self.render_to_target(scene)?;
        let (width, height) = (texture.width(), texture.height());
        let encode_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let t1 = Instant::now();
        let data = self.read_back(&texture, (0, 0, width, height))?;
        self.last_ms = (encode_ms, t1.elapsed().as_secs_f64() * 1000.0);
        IntSize::from_wh(width, height)
            .and_then(|s| Pixmap::from_vec(data, s))
            .ok_or_else(|| "readback: not a pixmap".to_string())
    }

    /// Copy a device-pixel rectangle into tightly packed RGBA rows.
    fn read_back(
        &mut self,
        texture: &wgpu::Texture,
        (x, y, w, h): (u32, u32, u32, u32),
    ) -> Result<Vec<u8>, String> {
        let padded = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let size = u64::from(padded) * u64::from(h);
        if self.readback.as_ref().is_none_or(|b| b.size() < size) {
            self.readback = Some(self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("exact readback"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }));
        }
        let buffer = self.readback.as_ref().unwrap();
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit([encoder.finish()]);
        let slice = buffer.slice(..size);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            })
            .map_err(|e| format!("poll: {e}"))?;
        rx.recv()
            .map_err(|_| "readback: no answer".to_string())?
            .map_err(|e| format!("readback: {e}"))?;
        let data = slice.get_mapped_range().map(|mapped| {
            let mut bytes = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h as usize {
                let at = row * padded as usize;
                bytes.extend_from_slice(&mapped[at..at + (w * 4) as usize]);
            }
            bytes
        });
        buffer.unmap();
        data.map_err(|e| format!("readback: {e}"))
    }

    fn affine(&self, ts: Transform) -> Affine {
        let origin = self.rows.origin();
        Affine::translate((
            -origin.0 as f64 * self.scale as f64,
            -origin.1 as f64 * self.scale as f64,
        )) * Affine::scale(self.scale as f64)
            * Affine::new([
                ts.sx as f64,
                ts.ky as f64,
                ts.kx as f64,
                ts.sy as f64,
                ts.tx as f64,
                ts.ty as f64,
            ])
    }

    fn target(&mut self, width: u32, height: u32) -> wgpu::TextureView {
        if let Some(view) = &self.target {
            if view.texture().width() == width && view.texture().height() == height {
                return view.clone();
            }
            self.readback = None;
        }
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("exact frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        self.target = Some(view.clone());
        view
    }

    fn brush(&mut self, image: &Arc<Bitmap>) -> Option<ImageBrush> {
        if let Some(c) = self.rows.capture.last_mut() {
            c.images.push(image.clone());
        }
        let renderer = self.renderer.clone();
        let device = &self.device;
        let queue = &self.queue;
        self.images.brush(image, |data, pixels| {
            let size = wgpu::Extent3d {
                width: pixels.width(),
                height: pixels.height(),
                depth_or_array_layers: 1,
            };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("exact raster"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            // Borrow charged pixels directly. No Exact-owned staging Vec or
            // Blob copy; GPU texture/atlas and wgpu internal staging are separate.
            queue.write_texture(
                texture.as_image_copy(),
                pixels.as_ref(),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pixels.width() * 4),
                    rows_per_image: Some(pixels.height()),
                },
                size,
            );
            renderer.lock().unwrap().override_image(
                data,
                Some(wgpu::TexelCopyTextureInfoBase {
                    texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                }),
            );
        })
    }
}

fn color(c: [u8; 4]) -> Color {
    Color::from_rgba8(c[0], c[1], c[2], c[3])
}

impl Backend for Gpu {
    fn name(&self) -> &'static str {
        "gpu"
    }
    fn needs_geometry_paint(&self) -> bool {
        false
    }

    fn page(&mut self, color: [u8; 4]) {
        self.page = Some(color);
    }

    fn begin(&mut self, width: f32, height: f32, scale: f32) {
        self.scale = scale;
        self.width = width;
        self.height = height;
        self.scene.reset();
        self.layers.clear();
        #[cfg(target_os = "android")]
        if self.presents() {
            let retired = &mut self.retired;
            self.images.begin(|image| retired.push(image));
            retired.extend(self.backdrop.take());
            self.image_refused = false;
            return;
        }
        let renderer = self.renderer.clone();
        self.images
            .begin(|image| renderer.lock().unwrap().unregister_texture(image));
        if let Some(image) = self.backdrop.take() {
            renderer.lock().unwrap().unregister_texture(image);
        }
        self.image_refused = false;
    }

    fn fill(&mut self, s: &Shape, c: [u8; 4], ts: Transform) {
        if s.rect.2 <= 0.0 || s.rect.3 <= 0.0 {
            return;
        }
        let a = self.affine(ts);
        self.scene.fill(Fill::NonZero, a, color(c), None, &shape(s));
    }

    // @ref LLP 1055 D4 — an SVG shape: fill under stroke.
    fn svg_path(&mut self, s: &crate::paint::SvgPaint<'_>, ts: Transform) {
        let p = crate::paint::svg_bezier_path(s.path);
        let a = self.affine(ts);
        // @ref LLP 1055.000 D7 — a gradient is a peniko brush in the path's
        // space, interpolated unpremultiplied as Chrome's SVG gradients are.
        let brush = |ink: &crate::paint::Ink<'_>| -> (vello::peniko::Brush, Option<Affine>) {
            match ink {
                crate::paint::Ink::Solid(c) => (color(*c).into(), None),
                // @ref LLP 1055.000 D7 — a pattern's tile as a repeating image brush.
                crate::paint::Ink::Pattern {
                    tile,
                    transform: t,
                    opacity,
                } => {
                    struct Pixels(std::sync::Arc<tiny_skia::Pixmap>);
                    impl AsRef<[u8]> for Pixels {
                        fn as_ref(&self) -> &[u8] {
                            self.0.data()
                        }
                    }
                    let image = vello::peniko::ImageBrush::new(vello::peniko::ImageData {
                        data: vello::peniko::Blob::new(std::sync::Arc::new(Pixels(tile.clone()))),
                        format: vello::peniko::ImageFormat::Rgba8,
                        alpha_type: vello::peniko::ImageAlphaType::AlphaPremultiplied,
                        width: tile.width(),
                        height: tile.height(),
                    })
                    .with_extend(vello::peniko::Extend::Repeat)
                    .with_alpha(*opacity);
                    let m = Affine::new([t[0], t[1], t[2], t[3], t[4], t[5]].map(|v| v as f64));
                    (image.into(), Some(m))
                }
                crate::paint::Ink::Gradient {
                    server,
                    stops,
                    transform,
                } => {
                    use exact_kernel::svg::server::{ServerKind, Spread};
                    use vello::peniko::{Extend, Gradient, InterpolationAlphaSpace};
                    let g = match server.kind {
                        ServerKind::Linear { x1, y1, x2, y2 } => {
                            Gradient::new_linear((x1 as f64, y1 as f64), (x2 as f64, y2 as f64))
                        }
                        ServerKind::Radial {
                            cx,
                            cy,
                            r,
                            fx,
                            fy,
                            fr,
                        } => Gradient::new_two_point_radial(
                            (fx as f64, fy as f64),
                            fr,
                            (cx as f64, cy as f64),
                            r,
                        ),
                    };
                    let stops: Vec<(f32, vello::peniko::color::DynamicColor)> =
                        stops.iter().map(|(o, c)| (*o, color(*c).into())).collect();
                    let mut g = g
                        .with_extend(match server.spread {
                            Spread::Pad => Extend::Pad,
                            Spread::Reflect => Extend::Reflect,
                            Spread::Repeat => Extend::Repeat,
                        })
                        .with_stops(stops.as_slice());
                    g.interpolation_alpha_space = InterpolationAlphaSpace::Unpremultiplied;
                    let t = transform;
                    let m = Affine::new([t[0], t[1], t[2], t[3], t[4], t[5]].map(|v| v as f64));
                    (g.into(), Some(m))
                }
            }
        };
        for part in s.order {
            match part {
                0 => {
                    if let Some(ink) = &s.fill {
                        let rule = if s.even_odd {
                            Fill::EvenOdd
                        } else {
                            Fill::NonZero
                        };
                        let (b, m) = brush(ink);
                        self.scene.fill(rule, a, &b, m, &p);
                    }
                }
                1 => {
                    if let (Some(ink), true) = (&s.stroke, s.width > 0.0) {
                        use vello::kurbo::{Cap, Join};
                        let mut stroke = Stroke::new(s.width as f64)
                            .with_caps([Cap::Butt, Cap::Round, Cap::Square][s.cap.min(2) as usize])
                            .with_join(
                                [Join::Miter, Join::Round, Join::Bevel][s.join.min(2) as usize],
                            )
                            .with_miter_limit(s.miter as f64);
                        if !s.dash.is_empty() {
                            stroke = stroke
                                .with_dashes(s.phase as f64, s.dash.iter().map(|d| *d as f64));
                        }
                        let (b, m) = brush(ink);
                        self.scene.stroke(&stroke, a, &b, m, &p);
                    }
                }
                _ => {}
            }
        }
    }

    fn fill_gradient(&mut self, s: &Shape, g: &GradientPaint, ts: Transform) {
        if s.rect.2 <= 0.0 || s.rect.3 <= 0.0 {
            return;
        }
        // Vello mixes premultiplied by default, as CSS does: the stops as given.
        let stops: Vec<(f32, Color)> = g
            .stops
            .iter()
            .map(|&(at, c)| (at, color(crate::paint::rgba(c))))
            .collect();
        let (brush, placed) = match g.geometry {
            Geometry::Linear { start, end } => (Gradient::new_linear(start, end), None),
            // The unit circle, scaled to the ellipse.
            Geometry::Radial { center, radii } => (
                Gradient::new_radial((0.0, 0.0), 1.0),
                Some(Affine::new([
                    radii.0 as f64,
                    0.0,
                    0.0,
                    radii.1 as f64,
                    center.0 as f64,
                    center.1 as f64,
                ])),
            ),
            // A whole turn, turned to start where CSS's `from` does.
            Geometry::Conic { center, from } => (
                Gradient::new_sweep((0.0, 0.0), 0.0, std::f32::consts::TAU),
                Some(
                    Affine::translate((center.0 as f64, center.1 as f64))
                        * Affine::rotate(((from - 90.0) as f64).to_radians()),
                ),
            ),
        };
        let a = self.affine(ts);
        // Vello samples the ramp at integer device coordinates; CSS uses
        // pixel centres. Shift the repeating or radial brush, not its
        // clipped shape.
        let centre = a.inverse() * Affine::translate((-0.5, -0.5)) * a;
        let placed = match (g.repeat, g.geometry) {
            (true, _) => Some(centre),
            (false, Geometry::Radial { .. }) => placed.map(|p| centre * p),
            _ => placed,
        };
        self.scene.fill(
            Fill::NonZero,
            a,
            &brush.with_stops(stops.as_slice()).with_extend(if g.repeat {
                vello::peniko::Extend::Repeat
            } else {
                vello::peniko::Extend::Pad
            }),
            placed,
            &shape(s),
        );
    }

    fn fill_border(&mut self, part: &BorderFill, ts: Transform) {
        let a = self.affine(ts);
        if let Some(ring) = &part.ring_clip {
            self.scene.push_clip_layer(Fill::EvenOdd, a, &bez(ring));
        }
        if let Some(clip) = &part.clip {
            self.scene.push_clip_layer(Fill::NonZero, a, &bez(clip));
        }
        self.scene.fill(
            Fill::EvenOdd,
            a,
            color(part.color),
            None,
            &bez(&part.region),
        );
        if part.clip.is_some() {
            self.scene.pop_layer();
        }
        if part.ring_clip.is_some() {
            self.scene.pop_layer();
        }
    }

    fn image(
        &mut self,
        image: &Arc<Bitmap>,
        dst: Rect4,
        clips: &[Shape],
        ts: Transform,
        tint: Option<[u8; 4]>,
        rendering: exact_kernel::ImageRendering,
    ) {
        if rendering == exact_kernel::ImageRendering::Pixelated && !self.rows.capture.is_empty() {
            // Visible tiles depend on the replay's viewport, row offset and layer transform.
            self.record(rows::Op::Pixelated {
                image: image.clone(),
                dst,
                clips: clips.to_vec(),
                ts: self.record_transform(ts),
                tint,
            });
            return;
        }
        let a = self.affine(ts);
        let bounds = shape(&Shape::rect(dst));
        let mut isolated = false;
        let tiled = crate::image::sampling::pixelated(
            image.pixels(),
            dst,
            Transform::from_scale(self.scale, self.scale).pre_concat(ts),
            [self.width * self.scale, self.height * self.scale],
            rendering,
            |pixels, tile, core| {
                if !isolated {
                    self.scene
                        .push_layer(Fill::NonZero, Mix::Normal, 1.0, a, &bounds);
                    isolated = true;
                }
                let mut clips = clips.to_vec();
                clips.push(core);
                // Adjacent antialiased tile clips partition coverage. Add their
                // premultiplied pixels before compositing the image as a whole.
                self.scene.push_layer(
                    Fill::NonZero,
                    vello::peniko::BlendMode {
                        mix: Mix::Normal,
                        compose: vello::peniko::Compose::Plus,
                    },
                    1.0,
                    a,
                    &bounds,
                );
                self.canvas(&pixels, tile, &clips, ts);
                self.scene.pop_layer();
            },
        );
        if tiled {
            if isolated {
                if let Some(tint) = tint {
                    self.scene.push_layer(
                        Fill::NonZero,
                        vello::peniko::BlendMode {
                            mix: Mix::Normal,
                            compose: vello::peniko::Compose::SrcIn,
                        },
                        1.0,
                        a,
                        &bounds,
                    );
                    self.scene
                        .fill(Fill::NonZero, a, color(tint), None, &bounds);
                    self.scene.pop_layer();
                }
                self.scene.pop_layer();
            }
            return;
        }
        let (nw, nh) = (image.width() as f64, image.height() as f64);
        if nw <= 0.0 || nh <= 0.0 || dst.2 <= 0.0 || dst.3 <= 0.0 {
            return;
        }
        let Some(mut brush) = self.brush(image) else {
            self.image_refused = true;
            return;
        };
        if rendering == exact_kernel::ImageRendering::CrispEdges {
            brush.sampler.quality = vello::peniko::ImageQuality::Low;
        }
        let a = self.affine(ts);
        for c in clips {
            self.scene.push_clip_layer(Fill::NonZero, a, &shape(c));
        }
        let place = a
            * Affine::translate((dst.0 as f64, dst.1 as f64))
            * Affine::scale_non_uniform(dst.2 as f64 / nw, dst.3 as f64 / nh);
        // Source-in replaces only the picture's RGB, retaining its alpha.
        let bounds = Rect::new(
            dst.0 as f64,
            dst.1 as f64,
            (dst.0 + dst.2) as f64,
            (dst.1 + dst.3) as f64,
        );
        if tint.is_some() {
            self.scene
                .push_layer(Fill::NonZero, Mix::Normal, 1.0, a, &bounds);
        }
        self.scene.draw_image(&brush, place);
        if let Some(tint) = tint {
            self.scene.push_layer(
                Fill::NonZero,
                vello::peniko::BlendMode {
                    mix: Mix::Normal,
                    compose: vello::peniko::Compose::SrcIn,
                },
                1.0,
                a,
                &bounds,
            );
            self.scene
                .fill(Fill::NonZero, a, color(tint), None, &bounds);
            self.scene.pop_layer();
            self.scene.pop_layer();
        }
        for _ in clips {
            self.scene.pop_layer();
        }
    }

    fn canvas(&mut self, image: &Arc<Pixmap>, dst: Rect4, clips: &[Shape], ts: Transform) {
        struct Pixels(Arc<Pixmap>);
        impl AsRef<[u8]> for Pixels {
            fn as_ref(&self) -> &[u8] {
                self.0.data()
            }
        }
        let (nw, nh) = (image.width() as f64, image.height() as f64);
        if nw <= 0.0 || nh <= 0.0 || dst.2 <= 0.0 || dst.3 <= 0.0 {
            return;
        }
        // The entry and its brush's Pixels each own an Arc. Cloned blobs
        // share Pixels, so only counts above two have another snapshot owner.
        self.canvas_brushes
            .retain(|_, (pixels, _)| Arc::strong_count(pixels) > 2);
        let brush = self
            .canvas_brushes
            .entry(Arc::as_ptr(image) as usize)
            .or_insert_with(|| {
                let brush = vello::peniko::ImageBrush::new(vello::peniko::ImageData {
                    data: vello::peniko::Blob::new(Arc::new(Pixels(image.clone()))),
                    format: vello::peniko::ImageFormat::Rgba8,
                    alpha_type: vello::peniko::ImageAlphaType::AlphaPremultiplied,
                    width: image.width(),
                    height: image.height(),
                });
                (image.clone(), brush)
            })
            .1
            .clone();
        let a = self.affine(ts);
        for c in clips {
            self.scene.push_clip_layer(Fill::NonZero, a, &shape(c));
        }
        let place = a
            * Affine::translate((dst.0 as f64, dst.1 as f64))
            * Affine::scale_non_uniform(dst.2 as f64 / nw, dst.3 as f64 / nh);
        self.scene.draw_image(&brush, place);
        for _ in clips {
            self.scene.pop_layer();
        }
    }

    /// Glyphs draw sharp here: only a painter that blurs them as it draws
    /// them takes the sigma (LLP 1077 D15).
    fn text_blur(&mut self, _sigma: f32) {}

    fn surface_image(&mut self, image: Arc<Pixmap>, dst: Rect4) {
        self.island_image(image, dst, Transform::identity(), 0);
    }

    // @ref LLP 1055.000 D14 — an island in its element's user space.
    fn supports_island_image(&self) -> bool {
        true
    }

    fn max_island_side(&self) -> u32 {
        // The side of vello's image atlas at its largest
        // (`vello_encoding::image_cache`), on a device that has a texture
        // of it: vello leaves out an image it cannot place.
        self.device.limits().max_texture_dimension_2d.min(8192)
    }

    fn island_image(&mut self, image: Arc<Pixmap>, dst: Rect4, ts: Transform, mode: u8) {
        if dst.2 <= 0.0 || dst.3 <= 0.0 {
            return;
        }
        self.draw_island(&backdrop::brush(image), dst, ts, mode);
    }

    fn text(
        &mut self,
        text: &mut TextEngine,
        paragraph: &Paragraph,
        palette: &[RunPaint],
        origin: (f32, f32),
        ts: Transform,
    ) {
        #[cfg(target_os = "android")]
        if present::experiment() == Some("notext") {
            return;
        }
        let a = self.affine(ts) * Affine::translate((origin.0 as f64, origin.1 as f64));
        // A retained row can replay elsewhere. Only cull glyphs drawn directly
        // into this frame, before Vello expands their outlines into the scene.
        let clip = self.rows.capture.is_empty().then(|| {
            let scale = self.scale;
            let transform = Transform::from_scale(scale, scale)
                .pre_concat(ts)
                .pre_scale(1. / scale, 1. / scale);
            (transform, [0., 0., self.width * scale, self.height * scale])
        });
        for run in text.clipped_glyph_runs(
            paragraph,
            palette,
            origin,
            self.scale,
            clip,
            |g, baseline| (g.x, baseline + g.y),
        ) {
            if run.paint.color[3] == 0 {
                continue;
            }
            self.scene
                .draw_glyphs(&run.font)
                .normalized_coords(&run.coords)
                .font_size(run.size)
                .brush(color(run.paint.color))
                .transform(a)
                .glyph_transform(
                    run.synthetic_italic
                        .then(|| Affine::skew(14_f64.to_radians().tan(), 0.0)),
                )
                .hint(!cfg!(target_os = "android"))
                .draw(
                    Fill::NonZero,
                    run.glyphs.iter().map(|(id, x, y)| vello::Glyph {
                        id: *id,
                        x: *x,
                        y: *y,
                    }),
                );
        }
    }

    fn push_clip(&mut self, s: &Shape, ts: Transform) {
        let a = self.affine(ts);
        let clip = if s.rect.2 <= 0.0 || s.rect.3 <= 0.0 {
            vello::kurbo::Shape::to_path(&Rect::ZERO, 0.1)
        } else {
            shape(s)
        };
        self.push_recorded(backdrop::Layer::Clip(Fill::NonZero, a, clip));
    }

    fn backdrop_filter(
        &mut self,
        s: &Shape,
        filter: &exact_kernel::style::BackdropFilter,
        ts: Transform,
    ) {
        self.filter_backdrop(s, filter, ts);
    }

    fn push_css_clip(&mut self, path: &exact_kernel::clip::ClipPath, ts: Transform) -> bool {
        let mut b = BezPath::new();
        for (op, v) in path.commands() {
            let point = |i: usize| (v[i] as f64, v[i + 1] as f64);
            match op {
                'M' => b.move_to(point(0)),
                'L' => b.line_to(point(0)),
                'Q' => b.quad_to(point(0), point(2)),
                'C' => b.curve_to(point(0), point(2), point(4)),
                'Z' => b.close_path(),
                _ => unreachable!("validated CSS path"),
            }
        }
        let rule = match path.rule() {
            exact_kernel::FillRule::Evenodd => Fill::EvenOdd,
            exact_kernel::FillRule::Nonzero => Fill::NonZero,
        };
        let a = self.affine(ts);
        self.push_recorded(backdrop::Layer::Clip(rule, a, b));
        true
    }

    // @ref LLP 1055.000 D10 — children union under their own rules;
    // a clip on the clipPath itself intersects that union.
    fn push_svg_clip(&mut self, clip: &exact_kernel::svg::scene::Clip, ts: Transform) -> usize {
        let a = self.affine(ts);
        let mut pushed = 0;
        let mut level = Some(clip);
        while let Some(c) = level {
            self.push_recorded(backdrop::Layer::svg_clip(c, a));
            pushed += 1;
            level = c.then.as_deref();
        }
        pushed
    }

    fn pop_clip(&mut self) {
        self.pop_recorded();
    }

    fn push_opacity(&mut self, alpha: f32) {
        self.push_recorded(backdrop::Layer::Opacity(alpha));
    }

    fn pop_opacity(&mut self) {
        self.pop_recorded();
    }

    fn push_mask(&mut self, s: &Shape, ts: Transform) {
        let a = self.affine(ts);
        self.push_recorded(backdrop::Layer::Group(a, shape(s)));
    }

    fn pop_mask(&mut self, shape: &Shape, mask: &Result<GradientPaint, [u8; 4]>, ts: Transform) {
        self.pop_masked(shape, mask, ts);
    }

    fn pointer(&mut self, x: f32, y: f32) {
        let mut path = BezPath::new();
        for (i, (px, py)) in POINTER.iter().enumerate() {
            if i == 0 {
                path.move_to((*px as f64, *py as f64));
            } else {
                path.line_to((*px as f64, *py as f64));
            }
        }
        path.close_path();
        let a = self.affine(Transform::from_translate(x, y));
        self.scene.fill(Fill::NonZero, a, Color::WHITE, None, &path);
        self.scene
            .stroke(&Stroke::new(1.0), a, Color::BLACK, None, &path);
    }

    fn last_frame_ms(&self) -> Option<(f64, f64)> {
        Some(self.last_ms)
    }

    fn finish(&mut self) -> Result<Pixmap, String> {
        if self.image_refused {
            return Err("GPU image descriptor capacity exceeded".into());
        }
        #[cfg(target_os = "android")]
        if self.presents() {
            return self.present_frame();
        }
        let scene = std::mem::take(&mut self.scene);
        let result = self.render_scene(&scene);
        self.scene = scene;
        result
    }

    fn rows(&self) -> bool {
        true
    }
    fn rows_through(&self) -> bool {
        true
    }
    fn row_reusable(&self, id: u32, origin: (f32, f32)) -> bool {
        self.reusable(id, origin)
    }
    fn row_begin(&mut self, id: u32, origin: (f32, f32), _: Option<u32>) {
        self.record_row(id, origin);
    }
    fn row_end(&mut self, _: Rect4) -> u32 {
        self.keep_row()
    }
    fn row_draw(&mut self, id: u32, origin: (f32, f32), _: Rect4) {
        self.draw_row(id, origin);
    }
    fn row_draw_through(&mut self, id: u32, ts: Transform, _: Rect4) {
        self.draw_row_through(id, ts);
    }
    fn row_free(&mut self, id: u32) {
        self.rows.kept.remove(&id);
    }
    fn row_culled(&self, bounds: Rect4) -> bool {
        self.culled(bounds)
    }
    fn slot_begin(&mut self, id: exact_kernel::ViewId) {
        self.record_slot(id);
    }
    fn slot_end(&mut self) {
        self.keep_slot();
    }
    fn slot_again(&mut self, row: u32, id: exact_kernel::ViewId) -> bool {
        self.replace_slot(row, id)
    }
    fn layer_begin(
        &mut self,
        key: u64,
        ts: Transform,
        pivot: (f32, f32),
        _reference: (f32, f32),
        base: [f32; 8],
    ) -> bool {
        self.record_layer(key, ts, pivot, base);
        true
    }
    fn layer_recolored(&mut self) { /* Each layer_begin records the current colour. */
    }
    fn layer_end(&mut self) {
        self.keep_layer();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrolled_text_matches_a_complete_row_without_encoding_the_whole_field() {
        let Some(mut gpu) = crate::test_device(Gpu::new()) else {
            return;
        };
        let mut text = crate::text::fixtures::engine();
        let palette = [RunPaint {
            color: [0, 0, 0, 255],
            source: 1,
        }];
        for (value, width) in [
            ("abc אבג é W ".repeat(800), None),
            ("abc אבג é W\n".repeat(800), Some(200.)),
        ] {
            let spec = crate::paint::text_spec(&Default::default(), &value);
            let paragraph = text.paragraph(&spec, width);
            let mut draw = |origin, keep| {
                gpu.begin(200., 64., 1.25);
                if keep {
                    gpu.record_row(1, (0., 0.));
                }
                gpu.text(
                    &mut text,
                    &paragraph,
                    &palette,
                    origin,
                    Transform::identity(),
                );
                if keep {
                    let row = gpu.keep_row();
                    gpu.draw_row(row, (0., 0.));
                }
                let count = gpu.scene.encoding().resources.glyphs.len();
                (count, gpu.finish().unwrap())
            };
            for offset in [0., 0.5, 1.] {
                let origin = if width.is_some() {
                    (3., 0.25 - (paragraph.height - 64.) * offset)
                } else {
                    (0.25 - (paragraph.width - 200.) * offset, 5.)
                };
                let (full, expected) = draw(origin, true);
                let (visible, actual) = draw(origin, false);
                assert!(
                    visible > 0 && visible < full / 10,
                    "encoded {visible}/{full} glyphs"
                );
                assert!(actual.pixels().iter().any(|p| p.red() < 200));
                assert!(
                    actual
                        .data()
                        .iter()
                        .zip(expected.data())
                        .all(|(a, b)| a.abs_diff(*b) <= 1),
                    "pixels differ at {origin:?}"
                );
            }
        }
    }

    #[test]
    fn weak_adapter_limits_preserve_vello_compute_or_name_the_missing_capacity() {
        // Mesa cdc6a0bf: v3dv_device.c:get_device_properties and v3d_limits.h.
        // https://gitlab.freedesktop.org/mesa/mesa/-/tree/cdc6a0bfed71b22cfbb5ce7f6b778ee3fdedf409/src/broadcom
        let mut available = wgpu::Limits {
            max_texture_dimension_1d: 4096,
            max_texture_dimension_2d: 4096,
            max_color_attachments: 4,
            max_inter_stage_shader_variables: 15, // wgpu: 64 / 4 - 1 for position
            max_compute_workgroup_storage_size: 32768,
            max_compute_invocations_per_workgroup: 256,
            max_compute_workgroup_size_x: 256,
            max_compute_workgroup_size_y: 256,
            max_compute_workgroup_size_z: 256,
            ..Default::default()
        };
        let requested = requested_limits(available.clone()).unwrap();
        assert!(requested.check_limits(&available));
        assert!(requested.max_storage_buffers_per_shader_stage >= 8);
        assert!(requested.max_compute_invocations_per_workgroup >= 256);
        assert!(requested.max_compute_workgroup_storage_size >= 16384);
        available.max_storage_buffers_per_shader_stage = 4;
        assert_eq!(
            requested_limits(available.clone()).unwrap_err(),
            "Vello needs max_storage_buffers_per_shader_stage >= 8, adapter offers 4"
        );
        available.max_storage_buffers_per_shader_stage = 8;
        available.max_compute_invocations_per_workgroup = 128;
        assert_eq!(
            requested_limits(available).unwrap_err(),
            "Vello needs max_compute_invocations_per_workgroup >= 256, adapter offers 128"
        );
    }

    #[test]
    #[ignore = "requires a native GPU adapter; run explicitly in native validation"]
    fn canvas_brushes_release_replaced_snapshots_and_reuse_live_ones() {
        let mut gpu = Gpu::new().expect("native GPU adapter");
        let live = Arc::new(Pixmap::new(8, 8).unwrap());
        let live_key = Arc::as_ptr(&live) as usize;
        let mut snapshots = Vec::new();
        let mut live_brush = None;
        for _ in 0..100 {
            gpu.begin(16., 8., 1.);
            gpu.canvas(&live, (0., 0., 8., 8.), &[], Transform::identity());
            let brush = gpu.canvas_brushes[&live_key].1.image.data.id();
            assert_eq!(*live_brush.get_or_insert(brush), brush);

            let snapshot = Arc::new(Pixmap::new(8, 8).unwrap());
            snapshots.push(Arc::downgrade(&snapshot));
            gpu.canvas(&snapshot, (8., 0., 8., 8.), &[], Transform::identity());
        }
        gpu.begin(16., 8., 1.);
        gpu.canvas(&live, (0., 0., 8., 8.), &[], Transform::identity());
        assert_eq!(gpu.canvas_brushes.len(), 1);
        assert!(snapshots
            .iter()
            .all(|snapshot| snapshot.upgrade().is_none()));
        assert_eq!(
            gpu.canvas_brushes[&live_key].1.image.data.id(),
            live_brush.unwrap()
        );
    }
}
