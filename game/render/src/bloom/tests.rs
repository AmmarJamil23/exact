use super::*;
use exact_gpu::{fixture, Gpu};

fn texture(gpu: &Gpu, size: (u32, u32), format: wgpu::TextureFormat) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bloom equivalence"),
        size: wgpu::Extent3d {
            width: size.0,
            height: size.1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn read_bytes(gpu: &Gpu, texture: &wgpu::Texture, bytes_per_pixel: u32) -> Vec<u8> {
    let row = (texture.width() * bytes_per_pixel).div_ceil(256) * 256;
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bloom readback"),
        size: u64::from(row) * u64::from(texture.height()),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |r| tx.send(r).unwrap());
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    rx.recv().unwrap().unwrap();
    let mapped = buffer.slice(..).get_mapped_range().unwrap();
    let width_bytes = (texture.width() * bytes_per_pixel) as usize;
    mapped
        .chunks_exact(row as usize)
        .flat_map(|r| r[..width_bytes].iter().copied())
        .collect()
}

fn read_f16(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<u16> {
    read_bytes(gpu, texture, 8)
        .as_chunks::<2>()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .collect()
}

fn read_rg11b10(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<u32> {
    read_bytes(gpu, texture, 4)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect()
}

fn read_f32(gpu: &Gpu, texture: &wgpu::Texture) -> Vec<f32> {
    read_bytes(gpu, texture, 16)
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

fn check_bright_equivalence(gpu: &Gpu, expected_format: wgpu::TextureFormat) {
    let pipelines = Pipelines::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(pipelines.bloom.format, expected_format);
    let shader = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("original 13-tap bloom oracle"),
            source: wgpu::ShaderSource::Wgsl(crate::pipeline::shader_sources()[4].clone().into()),
        });
    let reference = crate::pipeline::make_pipeline(
        &gpu.device,
        None,
        &shader,
        "bloom oracle",
        "vs",
        Some("bright_reference"),
        &[Some(&pipelines.bloom_layout)],
        &[],
        None,
        1,
        expected_format,
        None,
        &[],
        false,
        true,
    );
    let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bloom test frame"),
        size: (crate::frame::FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut frame = [0.; crate::frame::FLOATS];
    frame[77] = 1.;
    gpu.queue
        .write_buffer(&uniform, 0, crate::buffers::bytes(&frame));
    // The physical target deliberately exceeds the logical image. Padding is
    // bright poison: reading it instead of clamping the logical edge is visible.
    let physical = (280, 180);
    let source = texture(gpu, physical, wgpu::TextureFormat::Rgba16Float);
    let source_view = source.create_view(&Default::default());
    let targets = BloomTargets::new(&gpu.device, physical, &pipelines, &uniform, &source_view);
    for view in targets.levels.iter().chain(&targets.split) {
        assert_eq!(view.texture().format(), expected_format);
    }
    let cases = (1..=17).flat_map(|w| (1..=17).map(move |h| (w, h))).chain([
        (31, 32),
        (32, 31),
        (33, 33),
        (127, 65),
        (256, 128),
        (257, 129),
    ]);
    let values = [
        0x0000_u16, 0x3800, 0x3bff, 0x3c00, 0x3c01, 0x4000, 0x4c00, 0x7bfe, 0xc000, 0x7bff, 0x7c00,
        0xfc00, 0x7e00,
    ];
    // Alternate bounded HDR and pathological HDR so bright neighbors cannot
    // hide threshold/soft-knee differences in every test image.
    for (case, (width, height)) in cases.enumerate() {
        let values = if case % 2 == 0 {
            &values[..7]
        } else {
            &values[..]
        };
        let mut bytes = Vec::with_capacity((physical.0 * physical.1 * 8) as usize);
        for y in 0..physical.1 {
            for x in 0..physical.0 {
                for channel in 0..4 {
                    let half = if x >= width || y >= height {
                        0x7bfe
                    } else {
                        values[((x * 17 + y * 31 + channel * 7) as usize) % values.len()]
                    };
                    bytes.extend_from_slice(&half.to_le_bytes());
                }
            }
        }
        gpu.queue.write_texture(
            source.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(physical.0 * 8),
                rows_per_image: None,
            },
            source.size(),
        );
        gpu.queue.write_buffer(
            &targets.sampling,
            0,
            crate::buffers::bytes(&[width as f32, height as f32, 0., 0.]),
        );
        let size = ((width / 2).max(1), (height / 2).max(1));
        let actual = texture(gpu, size, expected_format);
        let expected = texture(gpu, size, expected_format);
        let actual_view = actual.create_view(&Default::default());
        let expected_view = expected.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        targets.bright(
            &mut encoder,
            &pipelines,
            None,
            (width, height),
            &actual_view,
        );
        {
            let attachments = [Some(wgpu::RenderPassColorAttachment {
                view: &expected_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_pipeline(&reference);
            pass.set_bind_group(0, &targets.source, &[0]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        match expected_format {
            wgpu::TextureFormat::Rgba16Float => {
                for (index, (a, b)) in read_f16(gpu, &actual)
                    .into_iter()
                    .zip(read_f16(gpu, &expected))
                    .enumerate()
                {
                    assert_ne!(
                        a & 0x7c00,
                        0x7c00,
                        "nonfinite output at {width}x{height} channel {index}"
                    );
                    // Compare before tonemapping, allowing at most two representable
                    // half-float steps for GPU arithmetic contraction.
                    assert!(
                        a.abs_diff(b) <= 2,
                        "{width}x{height} channel {index}: {a:04x} != {b:04x}"
                    );
                }
            }
            wgpu::TextureFormat::Rg11b10Ufloat => {
                for (pixel, (a, b)) in read_rg11b10(gpu, &actual)
                    .into_iter()
                    .zip(read_rg11b10(gpu, &expected))
                    .enumerate()
                {
                    let unpack = |v: u32| [v & 0x7ff, (v >> 11) & 0x7ff, (v >> 22) & 0x3ff];
                    let [ra, ga, ba] = unpack(a);
                    let [rb, gb, bb] = unpack(b);
                    for (channel, (va, limit)) in [(ra, 0x7c0), (ga, 0x7c0), (ba, 0x3e0)]
                        .into_iter()
                        .enumerate()
                    {
                        assert!(
                            va < limit,
                            "nonfinite Rg11b10Ufloat output at {width}x{height} pixel {pixel} channel {channel}: {va:#x}"
                        );
                    }
                    // Allow at most two representable steps per unsigned-float channel
                    // for intermediate split-target quantization and contraction.
                    for (channel, (va, vb)) in
                        [(ra, rb), (ga, gb), (ba, bb)].into_iter().enumerate()
                    {
                        assert!(
                            va.abs_diff(vb) <= 2,
                            "{width}x{height} pixel {pixel} channel {channel}: {va:#x} != {vb:#x}"
                        );
                    }
                }
            }
            other => unreachable!("unexpected bloom format {other:?}"),
        }
    }
}

#[test]
fn bright_matches_its_reference_at_edges_odd_sizes_and_nonfinite_inputs() {
    let Some(gpu) = fixture::device_or_skip(fixture::device()) else {
        return;
    };
    let granted = gpu
        .device
        .features()
        .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE);
    check_bright_equivalence(
        &gpu,
        if granted {
            wgpu::TextureFormat::Rg11b10Ufloat
        } else {
            wgpu::TextureFormat::Rgba16Float
        },
    );
    if granted {
        let fallback = fixture::device_without(wgpu::Features::RG11B10UFLOAT_RENDERABLE).unwrap();
        assert!(!fallback
            .device
            .features()
            .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE));
        check_bright_equivalence(&fallback, wgpu::TextureFormat::Rgba16Float);
    }
}

/// Inspect raw bloom level texels and `sampling` uniform slots directly on the GPU
/// without altering production texture/buffer usages.
const INSPECT_SHADER: &str = "
@group(0) @binding(1) var source: texture_2d<f32>;
@group(0) @binding(3) var<uniform> sampling: vec4<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4(p * 2.0 - 1.0, 0.0, 1.0);
}
@fragment fn copy_level(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(source, vec2<i32>(p.xy), 0);
}
@fragment fn copy_sampling() -> @location(0) vec4<f32> {
    return sampling;
}
";

fn inspect_pipeline(
    device: &wgpu::Device,
    shader: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    entry: &str,
) -> wgpu::RenderPipeline {
    crate::pipeline::make_pipeline(
        device,
        None,
        shader,
        entry,
        "vs",
        Some(entry),
        &[Some(layout)],
        &[],
        None,
        1,
        wgpu::TextureFormat::Rgba32Float,
        None,
        &[],
        false,
        true,
    )
}

fn check_full_chain_finite(gpu: &Gpu, expected_format: wgpu::TextureFormat) {
    let pipelines = Pipelines::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(pipelines.bloom.format, expected_format);
    let inspect = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bloom inspect"),
            source: wgpu::ShaderSource::Wgsl(INSPECT_SHADER.into()),
        });
    let copy_level = inspect_pipeline(&gpu.device, &inspect, &pipelines.bloom_layout, "copy_level");
    let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bloom chain frame"),
        size: (crate::frame::FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    // Threshold 0 (default zeroed field), radius 1: worst-case saturation across all six octaves.
    let mut frame = [0.0_f32; crate::frame::FLOATS];
    frame[79] = 1.0;
    gpu.queue
        .write_buffer(&uniform, 0, crate::buffers::bytes(&frame));
    // 512x512 runs all six octaves (256 -> 128 -> 64 -> 32 -> 16 -> 8): 11 octave
    // passes plus the split bright pass = 12 passes.
    let size = (512, 512);
    let source = texture(gpu, size, wgpu::TextureFormat::Rgba16Float);
    let source_view = source.create_view(&Default::default());
    let mut targets = BloomTargets::new(&gpu.device, size, &pipelines, &uniform, &source_view);
    let readback = texture(
        gpu,
        (size.0 / 2, size.1 / 2),
        wgpu::TextureFormat::Rgba32Float,
    );
    let readback_view = readback.create_view(&Default::default());

    // 1. Uniform +Inf/65504 maximizes additive upsample energy across all 6 octaves,
    //    specifically testing that 10-bit blue (max 64512) never overflows.
    // 2. Mixed pathological values (65024, 65472, 65504, negative, +/-Inf, NaN, zero).
    let patterns: [&[u16]; 2] = [
        &[0x7bff, 0x7c00],
        &[
            0x0000, 0x7bf0, 0x7bfe, 0x7bff, 0xc000, 0x7c00, 0xfc00, 0x7e00,
        ],
    ];
    for (case, values) in patterns.into_iter().enumerate() {
        let mut bytes = Vec::with_capacity((size.0 * size.1 * 8) as usize);
        for y in 0..size.1 {
            for x in 0..size.0 {
                for channel in 0..4 {
                    let half = values[((x * 13 + y * 29 + channel * 5) as usize) % values.len()];
                    bytes.extend_from_slice(&half.to_le_bytes());
                }
            }
        }
        gpu.queue.write_texture(
            source.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(size.0 * 8),
                rows_per_image: None,
            },
            source.size(),
        );
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        let passes = targets.encode(&gpu.queue, &mut encoder, &pipelines, None, size);
        assert_eq!(
            passes, 12,
            "expected all six octaves and split bright pass, got {passes}"
        );
        {
            let attachments = [Some(wgpu::RenderPassColorAttachment {
                view: &readback_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_pipeline(&copy_level);
            pass.set_bind_group(0, &targets.binds[0], &[0]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        let raw = read_f32(gpu, &readback);
        let mut max_channel = [0.0_f32; 3];
        for (pixel, rgba) in raw.as_chunks::<4>().0.iter().enumerate() {
            for (channel, &value) in rgba[..3].iter().enumerate() {
                assert!(
                    value.is_finite() && (0.0..=64512.0).contains(&value),
                    "case {case} format {expected_format:?} pixel {pixel} channel {channel}: {value}"
                );
                max_channel[channel] = max_channel[channel].max(value);
            }
        }
        let min_expected = if case == 0 { 31744.0 } else { 1000.0 };
        for (channel, value) in max_channel.into_iter().enumerate() {
            assert!(
                value > min_expected,
                "case {case} format {expected_format:?} channel {channel}: produced {value}, expected > {min_expected}"
            );
        }
    }
}

#[test]
fn full_bloom_chain_stays_finite_across_all_six_octaves() {
    let Some(gpu) = fixture::device_or_skip(fixture::device()) else {
        return;
    };
    let granted = gpu
        .device
        .features()
        .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE);
    check_full_chain_finite(
        &gpu,
        if granted {
            wgpu::TextureFormat::Rg11b10Ufloat
        } else {
            wgpu::TextureFormat::Rgba16Float
        },
    );
    if granted {
        let fallback = fixture::device_without(wgpu::Features::RG11B10UFLOAT_RENDERABLE).unwrap();
        check_full_chain_finite(&fallback, wgpu::TextureFormat::Rgba16Float);
    }
}

#[test]
fn sampling_ubo_skips_steady_frame_uploads_and_reuploads_on_resize() {
    let Some(gpu) = fixture::device_or_skip(fixture::device()) else {
        return;
    };
    let pipelines = Pipelines::new(&gpu.device, wgpu::TextureFormat::Rgba8Unorm);
    let inspect = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bloom sampling inspect"),
            source: wgpu::ShaderSource::Wgsl(INSPECT_SHADER.into()),
        });
    let copy_sampling = inspect_pipeline(
        &gpu.device,
        &inspect,
        &pipelines.bloom_layout,
        "copy_sampling",
    );
    let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("bloom cache frame"),
        size: (crate::frame::FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let physical = (256, 128);
    let source = texture(&gpu, physical, wgpu::TextureFormat::Rgba16Float);
    let source_view = source.create_view(&Default::default());
    let slot_target = texture(&gpu, (1, 1), wgpu::TextureFormat::Rgba32Float);
    let slot_view = slot_target.create_view(&Default::default());
    let read_slot = |targets: &BloomTargets, slot: u32| -> [f32; 4] {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let attachments = [Some(wgpu::RenderPassColorAttachment {
                view: &slot_view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_pipeline(&copy_sampling);
            pass.set_bind_group(0, &targets.binds[0], &[slot * 256]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        read_f32(&gpu, &slot_target)[..4].try_into().unwrap()
    };
    let encode_once = |targets: &mut BloomTargets, size: (u32, u32)| {
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        targets.encode(&gpu.queue, &mut encoder, &pipelines, None, size);
        gpu.queue.submit([encoder.finish()]);
    };

    let mut targets = BloomTargets::new(&gpu.device, physical, &pipelines, &uniform, &source_view);
    encode_once(&mut targets, (256, 128));
    assert_eq!(read_slot(&targets, 0), [256.0, 128.0, 0.0, 0.0]);
    assert_eq!(read_slot(&targets, 1), [128.0, 64.0, 0.0, 0.0]);
    assert_eq!(read_slot(&targets, 6), [64.0, 32.0, 0.0, 0.0]);

    // Overwrite slot 0 with an in-bounds sentinel; a steady frame at (256, 128)
    // must skip writing `sampling` and leave the sentinel intact.
    let sentinel = [200.0_f32, 100.0, 0.0, 0.0];
    gpu.queue
        .write_buffer(&targets.sampling, 0, crate::buffers::bytes(&sentinel));
    encode_once(&mut targets, (256, 128));
    assert_eq!(read_slot(&targets, 0), sentinel);

    // Changing logical size invalidates the cache and re-uploads both down and up slots.
    encode_once(&mut targets, (128, 64));
    assert_eq!(read_slot(&targets, 0), [128.0, 64.0, 0.0, 0.0]);
    assert_eq!(read_slot(&targets, 1), [64.0, 32.0, 0.0, 0.0]);
    assert_eq!(read_slot(&targets, 6), [32.0, 16.0, 0.0, 0.0]);

    // Resizing back re-uploads again.
    encode_once(&mut targets, (256, 128));
    assert_eq!(read_slot(&targets, 0), [256.0, 128.0, 0.0, 0.0]);
    assert_eq!(read_slot(&targets, 6), [64.0, 32.0, 0.0, 0.0]);

    // Recreating BloomTargets starts uncached and uploads on its first encode.
    let mut fresh = BloomTargets::new(&gpu.device, physical, &pipelines, &uniform, &source_view);
    encode_once(&mut fresh, (256, 128));
    assert_eq!(read_slot(&fresh, 0), [256.0, 128.0, 0.0, 0.0]);
    assert_eq!(read_slot(&fresh, 6), [64.0, 32.0, 0.0, 0.0]);
}
