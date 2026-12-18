use crate::{
    pipeline::{make_pipeline, Pipelines},
    timing,
};
use exact_gpu::wgpu;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;

pub(crate) struct BloomPipelines {
    /// `Rg11b10Ufloat` when the device grants `RG11B10UFLOAT_RENDERABLE` (4 B/px),
    /// else baseline WebGPU's `Rgba16Float` (8 B/px).
    pub format: wgpu::TextureFormat,
    pub down: wgpu::RenderPipeline,
    pub up: wgpu::RenderPipeline,
    /// The bright pass at an odd size: the reference's (`bright_reference`).
    pub bright: wgpu::RenderPipeline,
    /// The bright pass in two at an even size: its taps on two half-size
    /// grids, then their weighed sum (bloom.wgsl `bright_split`, `bright_join`).
    pub bright_split: wgpu::RenderPipeline,
    pub bright_join: wgpu::RenderPipeline,
}

impl BloomPipelines {
    pub fn new(
        device: &wgpu::Device,
        cache: Option<&wgpu::PipelineCache>,
        shader: &wgpu::ShaderModule,
        bloom_layout: &wgpu::BindGroupLayout,
        bloom_join_layout: &wgpu::BindGroupLayout,
    ) -> Self {
        let format = if device
            .features()
            .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE)
        {
            wgpu::TextureFormat::Rg11b10Ufloat
        } else {
            wgpu::TextureFormat::Rgba16Float
        };
        let additive = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let [down, up] = std::array::from_fn(|i| {
            make_pipeline(
                device,
                cache,
                shader,
                "game bloom",
                "vs",
                Some(["down", "up"][i]),
                &[Some(bloom_layout)],
                &[],
                None,
                1,
                format,
                (i == 1).then_some(wgpu::BlendState {
                    color: additive,
                    alpha: additive,
                }),
                &[],
                false,
                true,
            )
        });
        let bright = make_pipeline(
            device,
            cache,
            shader,
            "game bloom bright",
            "vs",
            Some("bright_reference"),
            &[Some(bloom_layout)],
            &[],
            None,
            1,
            format,
            None,
            &[],
            false,
            true,
        );
        let split_target = Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        });
        let bright_split = crate::perf::pipeline(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("game bloom bright split"),
                layout: Some(
                    &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("game bloom bright split"),
                        bind_group_layouts: &[Some(bloom_layout)],
                        immediate_size: 0,
                    }),
                ),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some("vs"),
                    buffers: &[],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some("bright_split"),
                    targets: &[split_target.clone(), split_target],
                    compilation_options: Default::default(),
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache,
            })
        });
        let bright_join = make_pipeline(
            device,
            cache,
            shader,
            "game bloom bright join",
            "vs",
            Some("bright_join"),
            &[Some(bloom_join_layout)],
            &[],
            None,
            1,
            format,
            None,
            &[],
            false,
            true,
        );
        Self {
            format,
            down,
            up,
            bright,
            bright_split,
            bright_join,
        }
    }
}

#[derive(Clone, Copy)]
struct Sampling {
    size: (u32, u32),
    sizes: [(u32, u32); 6],
    count: usize,
}

pub(crate) struct BloomTargets {
    pub levels: Vec<wgpu::TextureView>,
    pub binds: Vec<wgpu::BindGroup>,
    source: wgpu::BindGroup,
    sampling: wgpu::Buffer,
    /// Last logical size uploaded to `sampling` and its octave dimensions.
    sampling_cache: Option<Sampling>,
    /// The bright taps on odd and on even corners, one texel past the half
    /// size each side (`BloomPipelines::bright_split`), and the join's bindings.
    split: [wgpu::TextureView; 2],
    join: wgpu::BindGroup,
}

impl BloomTargets {
    /// Textures `new` makes: six octaves and the two grids of bright taps.
    pub const TEXTURES: u64 = 8;

    pub fn new(
        device: &wgpu::Device,
        size: (u32, u32),
        pipelines: &Pipelines,
        uniform: &wgpu::Buffer,
        hdr: &wgpu::TextureView,
    ) -> Self {
        let format = pipelines.bloom.format;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("game bloom linear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let sampling = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("game bloom logical sizes"),
            size: 12 * 256,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = |view: &wgpu::TextureView| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("game bloom source"),
                layout: &pipelines.bloom_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: &sampling,
                            offset: 0,
                            size: std::num::NonZeroU64::new(16),
                        }),
                    },
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            })
        };
        let source = bind(hdr);
        let split = ["odd", "even"].map(|_| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("game bloom bright taps"),
                    size: wgpu::Extent3d {
                        width: (size.0 / 2).max(1) + 2,
                        height: (size.1 / 2).max(1) + 2,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        });
        let join = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("game bloom bright join"),
            layout: &pipelines.bloom_join_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &sampling,
                        offset: 0,
                        size: std::num::NonZeroU64::new(16),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&split[0]),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&split[1]),
                },
            ],
        });
        let mut levels = Vec::with_capacity(6);
        let mut binds = Vec::with_capacity(6);
        let (mut width, mut height) = ((size.0 / 2).max(1), (size.1 / 2).max(1));
        loop {
            let view = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("game bloom octave"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            binds.push(bind(&view));
            levels.push(view);
            if levels.len() == 6 {
                break;
            }
            width = (width / 2).max(1);
            height = (height / 2).max(1);
        }
        Self {
            levels,
            binds,
            source,
            sampling,
            sampling_cache: None,
            split,
            join,
        }
    }

    pub fn encode(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        pipelines: &Pipelines,
        timestamps: Option<&wgpu::QuerySet>,
        size: (u32, u32),
    ) -> u32 {
        let Sampling { sizes, count, .. } = match self.sampling_cache {
            Some(cached) if cached.size == size => cached,
            _ => {
                let mut sizes = [(1, 1); 6];
                let mut source = size;
                let mut count = 0;
                let mut data = [0.0_f32; 12 * 64];
                for (i, dest) in sizes.iter_mut().enumerate() {
                    data[i * 64] = source.0 as f32;
                    data[i * 64 + 1] = source.1 as f32;
                    *dest = ((source.0 / 2).max(1), (source.1 / 2).max(1));
                    source = *dest;
                    count += 1;
                    if source.0 / 2 < 8 || source.1 / 2 < 8 {
                        break;
                    }
                }
                for i in 0..count - 1 {
                    data[(6 + i) * 64] = sizes[i + 1].0 as f32;
                    data[(6 + i) * 64 + 1] = sizes[i + 1].1 as f32;
                }
                queue.write_buffer(&self.sampling, 0, crate::buffers::bytes(&data));
                let sampling = Sampling { size, sizes, count };
                self.sampling_cache = Some(sampling);
                sampling
            }
        };
        let split = self.bright(encoder, pipelines, timestamps, size, &self.levels[0]);
        for (i, &size) in sizes.iter().enumerate().take(count).skip(1) {
            let bind = &self.binds[i - 1];
            self.pass(
                encoder,
                &pipelines.bloom.down,
                i,
                bind,
                false,
                timestamps,
                4 + i as u32,
                size,
                i as u32 * 256,
            );
        }
        for i in (0..count - 1).rev() {
            self.pass(
                encoder,
                &pipelines.bloom.up,
                i,
                &self.binds[i + 1],
                true,
                timestamps,
                10 + i as u32,
                sizes[i],
                (6 + i as u32) * 256,
            );
        }
        (count * 2 - 1) as u32 + u32::from(split)
    }

    /// The bright level of a scene of logical `size` into `target`: in two
    /// passes at an even size (`BloomPipelines::bright_split`), else the
    /// reference's single pass. Whether it took two.
    pub(crate) fn bright(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipelines: &Pipelines,
        timestamps: Option<&wgpu::QuerySet>,
        size: (u32, u32),
        target: &wgpu::TextureView,
    ) -> bool {
        let half = ((size.0 / 2).max(1), (size.1 / 2).max(1));
        let draw = |encoder: &mut wgpu::CommandEncoder,
                    targets: &[Option<wgpu::RenderPassColorAttachment<'_>>],
                    pipeline: &wgpu::RenderPipeline,
                    bind: &wgpu::BindGroup,
                    size: (u32, u32),
                    stamps: (bool, bool)| {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("game bloom bright"),
                color_attachments: targets,
                depth_stencil_attachment: None,
                timestamp_writes: timing::span(timestamps, 4, stamps.0, stamps.1),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            crate::renderer::viewport(&mut pass, size);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, bind, &[0]);
            pass.draw(0..3, 0..1);
        };
        let attach = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let split = size.0.is_multiple_of(2) && size.1.is_multiple_of(2);
        if split {
            draw(
                encoder,
                &[attach(&self.split[0]), attach(&self.split[1])],
                &pipelines.bloom.bright_split,
                &self.source,
                (half.0 + 2, half.1 + 2),
                (true, false),
            );
            draw(
                encoder,
                &[attach(target)],
                &pipelines.bloom.bright_join,
                &self.join,
                half,
                (false, true),
            );
        } else {
            draw(
                encoder,
                &[attach(target)],
                &pipelines.bloom.bright,
                &self.source,
                half,
                (true, true),
            );
        }
        split
    }

    #[allow(clippy::too_many_arguments)]
    fn pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        level: usize,
        bind: &wgpu::BindGroup,
        add: bool,
        timestamps: Option<&wgpu::QuerySet>,
        slot: u32,
        size: (u32, u32),
        offset: u32,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(if add {
                "game bloom up"
            } else {
                "game bloom down"
            }),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.levels[level],
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: if add {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: timing::writes(timestamps, slot),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        crate::renderer::viewport(&mut pass, size);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[offset]);
        pass.draw(0..3, 0..1);
    }
}
