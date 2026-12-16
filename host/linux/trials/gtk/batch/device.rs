//! Device and queue ownership for a window. The last exported image can
//! outlive the window and keeps the device and loader alive with it.
use ash::{vk, Device, Entry, Instance};
use std::sync::Arc;

pub(super) const FORMAT: vk::Format = vk::Format::B8G8R8A8_UNORM;
pub(super) const DMA: vk::ExternalMemoryHandleTypeFlags =
    vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT;
const EXTENSIONS: [&std::ffi::CStr; 4] = [
    ash::khr::external_memory_fd::NAME,
    ash::ext::external_memory_dma_buf::NAME,
    ash::ext::image_drm_format_modifier::NAME,
    ash::ext::queue_family_foreign::NAME,
];

struct Driver {
    _entry: Entry,
    instance: Instance,
}
impl Drop for Driver {
    fn drop(&mut self) {
        // No device survives its driver.
        unsafe {
            self.instance.destroy_instance(None);
        }
    }
}

pub(super) struct Gpu {
    _driver: Driver,
    pub device: Device,
    pub export: ash::khr::external_memory_fd::Device,
    pub queue: vk::Queue,
    pub family: u32,
    pub limit: vk::Extent3D,
    memory: vk::PhysicalDeviceMemoryProperties,
}

fn supports(i: &Instance, gpu: vk::PhysicalDevice) -> Option<(u32, vk::Extent3D)> {
    // All queries use a physical device enumerated from this live instance.
    unsafe {
        let props = i.get_physical_device_properties(gpu);
        if props.api_version < vk::API_VERSION_1_3
            || !matches!(
                props.device_type,
                vk::PhysicalDeviceType::INTEGRATED_GPU | vk::PhysicalDeviceType::DISCRETE_GPU
            )
        {
            return None;
        }
        let extensions = i.enumerate_device_extension_properties(gpu).ok()?;
        if !EXTENSIONS.iter().all(|name| {
            extensions
                .iter()
                .any(|ext| ext.extension_name_as_c_str().ok() == Some(*name))
        }) {
            return None;
        }
        let family =
            i.get_physical_device_queue_family_properties(gpu)
                .iter()
                .position(|q| q.queue_flags.contains(vk::QueueFlags::GRAPHICS))? as u32;
        let mut feature = vk::PhysicalDeviceDynamicRenderingFeatures::default();
        i.get_physical_device_features2(
            gpu,
            &mut vk::PhysicalDeviceFeatures2::default().push_next(&mut feature),
        );
        if feature.dynamic_rendering == 0 {
            return None;
        }
        let mut linear =
            vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default().drm_format_modifier(0);
        let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(DMA);
        let query = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(FORMAT)
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .push_next(&mut linear)
            .push_next(&mut external);
        let mut export = vk::ExternalImageFormatProperties::default();
        let mut result = vk::ImageFormatProperties2::default().push_next(&mut export);
        i.get_physical_device_image_format_properties2(gpu, &query, &mut result)
            .ok()?;
        let mut extent = result.image_format_properties.max_extent;
        if !export
            .external_memory_properties
            .external_memory_features
            .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
        {
            return None;
        }
        extent.width = extent.width.min(props.limits.max_framebuffer_width);
        extent.height = extent.height.min(props.limits.max_framebuffer_height);
        Some((family, extent))
    }
}

impl Gpu {
    pub fn open() -> Option<Arc<Self>> {
        // The loader, instance and device stay together for all dispatch calls.
        unsafe {
            let entry = Entry::load().ok()?;
            if entry.try_enumerate_instance_version().ok()?? < vk::API_VERSION_1_3 {
                return None;
            }
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
            let instance = entry
                .create_instance(
                    &vk::InstanceCreateInfo::default().application_info(&app),
                    None,
                )
                .ok()?;
            let driver = Driver {
                _entry: entry,
                instance,
            };
            let i = &driver.instance;
            for gpu in i.enumerate_physical_devices().ok()? {
                let Some((family, limit)) = supports(i, gpu) else {
                    continue;
                };
                let queues = [vk::DeviceQueueCreateInfo::default()
                    .queue_family_index(family)
                    .queue_priorities(&[1.0])];
                let names = EXTENSIONS.map(|s| s.as_ptr());
                let mut rendering =
                    vk::PhysicalDeviceDynamicRenderingFeatures::default().dynamic_rendering(true);
                let config = vk::DeviceCreateInfo::default()
                    .queue_create_infos(&queues)
                    .enabled_extension_names(&names)
                    .push_next(&mut rendering);
                let Ok(device) = i.create_device(gpu, &config, None) else {
                    continue;
                };
                return Some(Arc::new(Self {
                    queue: device.get_device_queue(family, 0),
                    memory: i.get_physical_device_memory_properties(gpu),
                    export: ash::khr::external_memory_fd::Device::new(i, &device),
                    family,
                    device,
                    limit,
                    _driver: driver,
                }));
            }
        }
        None
    }

    pub fn allocation(
        &self,
        req: vk::MemoryRequirements,
        flags: vk::MemoryPropertyFlags,
    ) -> Option<vk::MemoryAllocateInfo<'static>> {
        let index = (0..self.memory.memory_type_count).find(|&i| {
            req.memory_type_bits & (1 << i) != 0
                && self.memory.memory_types[i as usize]
                    .property_flags
                    .contains(flags)
        })?;
        Some(
            vk::MemoryAllocateInfo::default()
                .allocation_size(req.size)
                .memory_type_index(index),
        )
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        // Queue work is drained by the renderer before dropping its device reference.
        unsafe {
            self.device.destroy_device(None);
        }
    }
}
