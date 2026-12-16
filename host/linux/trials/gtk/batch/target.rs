//! Each export owns one linear plane. Reuse requires both GTK release and
//! completion of any remaining implicit readers of the buffer.
use super::device::{Gpu, DMA, FORMAT};
use ash::vk;
use gtk4::{gdk, prelude::*};
use rustix::event::{poll, PollFd, PollFlags, Timespec};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Arc;

pub(super) const XR24: u32 = u32::from_le_bytes(*b"XR24");
pub(super) const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange {
    aspect_mask: vk::ImageAspectFlags::COLOR,
    base_mip_level: 0,
    level_count: 1,
    base_array_layer: 0,
    layer_count: 1,
};

pub(super) struct Target {
    gpu: Arc<Gpu>,
    memory: vk::DeviceMemory,
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub size: (u32, u32),
    pub released: bool,
    fd: Option<OwnedFd>,
    stride: u32,
    offset: u32,
}

impl Target {
    pub fn new(gpu: &Arc<Gpu>, size: (u32, u32)) -> Option<Self> {
        let mut target = Self {
            gpu: gpu.clone(),
            memory: vk::DeviceMemory::null(),
            image: vk::Image::null(),
            view: vk::ImageView::null(),
            size,
            released: false,
            fd: None,
            stride: 0,
            offset: 0,
        };
        let (w, h) = size;
        let extent = vk::Extent3D {
            width: w,
            height: h,
            depth: 1,
        };
        let mut external = vk::ExternalMemoryImageCreateInfo::default().handle_types(DMA);
        let mut linear =
            vk::ImageDrmFormatModifierListCreateInfoEXT::default().drm_format_modifiers(&[0]);
        let info = vk::ImageCreateInfo::default()
            .push_next(&mut external)
            .push_next(&mut linear)
            .format(FORMAT)
            .extent(extent)
            .image_type(vk::ImageType::TYPE_2D)
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT);
        let d = &gpu.device;
        // Every handle belongs to this device. Drop also cleans partial creations.
        unsafe {
            target.image = d.create_image(&info, None).ok()?;
            let req = d.get_image_memory_requirements(target.image);
            let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(target.image);
            let mut export = vk::ExportMemoryAllocateInfo::default().handle_types(DMA);
            let alloc = gpu
                .allocation(req, vk::MemoryPropertyFlags::DEVICE_LOCAL)?
                .push_next(&mut dedicated)
                .push_next(&mut export);
            target.memory = d.allocate_memory(&alloc, None).ok()?;
            d.bind_image_memory(target.image, target.memory, 0).ok()?;
            let layout = d.get_image_subresource_layout(
                target.image,
                vk::ImageSubresource::default()
                    .aspect_mask(vk::ImageAspectFlags::MEMORY_PLANE_0_EXT),
            );
            target.offset = layout.offset.try_into().ok()?;
            target.stride = layout.row_pitch.try_into().ok()?;
            let view = vk::ImageViewCreateInfo::default()
                .image(target.image)
                .format(FORMAT)
                .view_type(vk::ImageViewType::TYPE_2D)
                .subresource_range(COLOR);
            target.view = d.create_image_view(&view, None).ok()?;
            let info = vk::MemoryGetFdInfoKHR::default()
                .memory(target.memory)
                .handle_type(DMA);
            target.fd = Some(OwnedFd::from_raw_fd(gpu.export.get_memory_fd(&info).ok()?));
        }
        Some(target)
    }

    pub fn ready(&self) -> bool {
        let Some(fd) = &self.fd else { return false };
        let mut fds = [PollFd::new(fd, PollFlags::OUT)];
        matches!(poll(&mut fds, Some(&Timespec::default())), Ok(1))
            && fds[0].revents() == PollFlags::OUT
    }

    pub fn texture(self: &Arc<Self>, display: &gdk::Display) -> Option<gdk::Texture> {
        let fd = self.fd.as_ref()?.as_raw_fd();
        let builder = gdk::DmabufTextureBuilder::new()
            .set_display(display)
            .set_width(self.size.0)
            .set_height(self.size.1)
            .set_fourcc(XR24)
            .set_modifier(0)
            .set_n_planes(1)
            .set_stride(0, self.stride)
            .set_offset(0, self.offset);
        // GTK borrows this fd. Attach the strong reference only on success,
        // before returning the fresh texture to any reader.
        unsafe {
            let texture = builder.set_fd(0, fd).build().ok()?;
            texture.set_data("exact-fill-plane", self.clone());
            Some(texture)
        }
    }
}
impl Drop for Target {
    fn drop(&mut self) {
        // The queue fence completed before export, or a failed submission
        // is drained before the renderer gives up the pool.
        unsafe {
            let d = &self.gpu.device;
            d.destroy_image_view(self.view, None);
            d.destroy_image(self.image, None);
            d.free_memory(self.memory, None);
        }
    }
}
