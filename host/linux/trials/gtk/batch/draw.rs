//! One instance per fill. Vertex data is writable again after the queue fence.
use super::device::{Gpu, FORMAT};
use super::pool::Pool;
use super::target::{Target, COLOR};
use super::MAX_ITEMS;
use ash::vk;
use gtk4::gdk;
use std::sync::Arc;

type Item = [i32; 10];
pub(super) struct Draw {
    gpu: Arc<Gpu>,
    pool: Pool<Target>,
    vertices: vk::Buffer,
    memory: vk::DeviceMemory,
    commands: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    pipeline: vk::Pipeline,
    layout: vk::PipelineLayout,
    shaders: [vk::ShaderModule; 2],
}

impl Draw {
    pub fn new() -> Option<Self> {
        let gpu = Gpu::open()?;
        let mut draw = Self {
            gpu: gpu.clone(),
            pool: Pool::default(),
            vertices: vk::Buffer::null(),
            memory: vk::DeviceMemory::null(),
            commands: vk::CommandPool::null(),
            cmd: vk::CommandBuffer::null(),
            fence: vk::Fence::null(),
            pipeline: vk::Pipeline::null(),
            layout: vk::PipelineLayout::null(),
            shaders: [vk::ShaderModule::null(); 2],
        };
        let d = &gpu.device;
        let pool = vk::CommandPoolCreateInfo::default().queue_family_index(gpu.family);
        let size = (MAX_ITEMS * size_of::<Item>()) as u64;
        let buffer = vk::BufferCreateInfo::default()
            .size(size)
            .usage(vk::BufferUsageFlags::VERTEX_BUFFER);
        // Use a single queue and a primary buffer from its family. The owning
        // object destroys every successfully created resource on any exit.
        unsafe {
            draw.commands = d.create_command_pool(&pool, None).ok()?;
            let info = vk::CommandBufferAllocateInfo::default()
                .command_buffer_count(1)
                .command_pool(draw.commands);
            draw.cmd = d.allocate_command_buffers(&info).ok()?[0];
            draw.fence = d.create_fence(&vk::FenceCreateInfo::default(), None).ok()?;
            draw.vertices = d.create_buffer(&buffer, None).ok()?;
            let req = d.get_buffer_memory_requirements(draw.vertices);
            let alloc = gpu.allocation(
                req,
                vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
            )?;
            draw.memory = d.allocate_memory(&alloc, None).ok()?;
            d.bind_buffer_memory(draw.vertices, draw.memory, 0).ok()?;
        }
        draw.create_pipeline()?;
        Some(draw)
    }

    fn create_pipeline(&mut self) -> Option<()> {
        let d = &self.gpu.device;
        let code: [&[u8]; 2] = [
            include_bytes!(concat!(env!("OUT_DIR"), "/vert.spv")),
            include_bytes!(concat!(env!("OUT_DIR"), "/frag.spv")),
        ];
        let vertex = vk::ShaderStageFlags::VERTEX;
        let ranges = [vk::PushConstantRange::default().stage_flags(vertex).size(8)];
        let layout = vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&ranges);
        // These modules are built from this trial's shaders. They consume only
        // the instance attributes and the two viewport dimensions.
        unsafe {
            self.layout = d.create_pipeline_layout(&layout, None).ok()?;
            for (slot, blob) in self.shaders.iter_mut().zip(code) {
                let words = ash::util::read_spv(&mut std::io::Cursor::new(blob)).ok()?;
                let info = vk::ShaderModuleCreateInfo::default().code(&words);
                *slot = d.create_shader_module(&info, None).ok()?;
            }
        }
        let stages = [vertex, vk::ShaderStageFlags::FRAGMENT]
            .into_iter()
            .zip(self.shaders)
            .map(|(stage, module)| {
                vk::PipelineShaderStageCreateInfo::default()
                    .module(module)
                    .stage(stage)
                    .name(c"main")
            })
            .collect::<Vec<_>>();
        let bindings = [vk::VertexInputBindingDescription::default()
            .stride(size_of::<Item>() as u32)
            .input_rate(vk::VertexInputRate::INSTANCE)];
        let full = vk::Format::R32G32B32A32_SINT;
        let attrs = [
            (0, full, 0),
            (1, full, 16),
            (2, vk::Format::R32G32_SINT, 32),
        ]
        .map(|(location, format, offset)| {
            vk::VertexInputAttributeDescription::default()
                .location(location)
                .format(format)
                .offset(offset)
        });
        let input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attrs);
        let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
            .topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewport_count(1)
            .scissor_count(1);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.);
        let ms = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let colors = [vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&colors);
        let dynamic = vk::PipelineDynamicStateCreateInfo::default()
            .dynamic_states(&[vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR]);
        let mut rendering =
            vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&[FORMAT]);
        let info = vk::GraphicsPipelineCreateInfo::default()
            .push_next(&mut rendering)
            .stages(&stages)
            .vertex_input_state(&input)
            .input_assembly_state(&assembly)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&ms)
            .color_blend_state(&blend)
            .dynamic_state(&dynamic)
            .layout(self.layout);
        // All backing arrays and linked structs remain live until the call returns.
        unsafe {
            match d.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) {
                Ok(p) => self.pipeline = p[0],
                Err((partial, _)) => {
                    for p in partial {
                        d.destroy_pipeline(p, None);
                    }
                    return None;
                }
            }
        }
        Some(())
    }
    pub fn render(
        &mut self,
        display: &gdk::Display,
        size: (u32, u32),
        items: &[Item],
    ) -> Result<Option<gdk::Texture>, ()> {
        let (w, h) = size;
        if w == 0
            || h == 0
            || w > self.gpu.limit.width
            || h > self.gpu.limit.height
            || items.len() > MAX_ITEMS
            || items.is_empty()
        {
            return Err(());
        }
        let mut busy = true;
        let slot = self.pool.acquire(
            Target::ready,
            |t| t.size == size,
            || {
                busy = false;
                Target::new(&self.gpu, size)
            },
        );
        let Some(slot) = slot else {
            return if busy { Ok(None) } else { Err(()) };
        };
        let target = Arc::get_mut(slot).ok_or(())?;
        let d = &self.gpu.device;
        let c = self.cmd;
        let (src, dst) = if target.released {
            (vk::QUEUE_FAMILY_FOREIGN_EXT, self.gpu.family)
        } else {
            (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED)
        };
        let write = vk::AccessFlags::COLOR_ATTACHMENT_WRITE;
        let layout = vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL;
        let stage = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT;
        let barrier = vk::ImageMemoryBarrier::default()
            .image(target.image)
            .subresource_range(COLOR);
        // The old contents are discarded on every acquisition.
        let acquire = barrier
            .src_queue_family_index(src)
            .dst_queue_family_index(dst)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(layout)
            .dst_access_mask(write);
        let release = barrier
            .src_queue_family_index(self.gpu.family)
            .dst_queue_family_index(vk::QUEUE_FAMILY_FOREIGN_EXT)
            .old_layout(layout)
            .new_layout(vk::ImageLayout::GENERAL)
            .src_access_mask(write);
        let rect = vk::Rect2D::default().extent(vk::Extent2D {
            width: w,
            height: h,
        });
        let attachment = vk::RenderingAttachmentInfo::default()
            .image_view(target.view)
            .image_layout(layout)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue { float32: [1.; 4] },
            });
        let viewport = vk::Viewport::default()
            .width(w as f32)
            .height(h as f32)
            .max_depth(1.);
        let bytes = bytemuck::cast_slice::<Item, u8>(items);
        // Only this window submits to the queue. Every successful call waits
        // for the complete pass. Any error retires the renderer before retry.
        unsafe {
            let dst = d
                .map_memory(
                    self.memory,
                    0,
                    bytes.len() as u64,
                    vk::MemoryMapFlags::empty(),
                )
                .map_err(|_| ())?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst.cast::<u8>(), bytes.len());
            d.unmap_memory(self.memory);
            d.reset_command_pool(self.commands, vk::CommandPoolResetFlags::empty())
                .map_err(|_| ())?;
            d.begin_command_buffer(
                c,
                &vk::CommandBufferBeginInfo::default()
                    .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
            )
            .map_err(|_| ())?;
            d.cmd_pipeline_barrier(
                c,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                stage,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[acquire],
            );
            d.cmd_begin_rendering(
                c,
                &vk::RenderingInfo::default()
                    .render_area(rect)
                    .layer_count(1)
                    .color_attachments(&[attachment]),
            );
            d.cmd_set_viewport(c, 0, &[viewport]);
            d.cmd_set_scissor(c, 0, &[rect]);
            d.cmd_bind_pipeline(c, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            d.cmd_bind_vertex_buffers(c, 0, &[self.vertices], &[0]);
            d.cmd_push_constants(
                c,
                self.layout,
                vk::ShaderStageFlags::VERTEX,
                0,
                bytemuck::bytes_of(&[w as f32, h as f32]),
            );
            d.cmd_draw(c, 4, items.len() as u32, 0, 0);
            d.cmd_end_rendering(c);
            d.cmd_pipeline_barrier(
                c,
                stage,
                vk::PipelineStageFlags::BOTTOM_OF_PIPE,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[release],
            );
            d.end_command_buffer(c).map_err(|_| ())?;
            d.queue_submit(
                self.gpu.queue,
                &[vk::SubmitInfo::default().command_buffers(&[c])],
                self.fence,
            )
            .map_err(|_| ())?;
            d.wait_for_fences(&[self.fence], true, 1_000_000_000)
                .map_err(|_| ())?;
            d.reset_fences(&[self.fence]).map_err(|_| ())?;
        }
        target.released = true;
        slot.texture(display).map(Some).ok_or(())
    }
}
impl Drop for Draw {
    fn drop(&mut self) {
        let d = &self.gpu.device;
        // Includes partial setup and a failed wait. Exported images hold their
        // own references to the device until their texture readers are done.
        unsafe {
            let _ = d.device_wait_idle();
            d.destroy_command_pool(self.commands, None);
            d.destroy_fence(self.fence, None);
            d.destroy_pipeline(self.pipeline, None);
            for shader in self.shaders {
                d.destroy_shader_module(shader, None);
            }
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_buffer(self.vertices, None);
            d.free_memory(self.memory, None);
        }
    }
}
