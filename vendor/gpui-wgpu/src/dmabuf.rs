// ducktape: frames another process renders into dmabufs (CEF's web pages), copied on the GPU into
// a texture this renderer owns and handed out as an image's atlas tile (`WgpuAtlas`), so they draw
// with no upload. README.ducktape.md has the whole change.
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::CStr;
use std::fmt;
use std::io::{Seek as _, SeekFrom};
use std::os::fd::{AsRawFd as _, BorrowedFd, IntoRawFd as _};
use std::os::unix::fs::MetadataExt as _;
use std::rc::{Rc, Weak};
use std::sync::{Arc, LazyLock};

use anyhow::{Context as _, Result, anyhow, bail};
use ash::{ext, khr, vk};
use gpui::{ImageId, RenderImage};
use parking_lot::Mutex;
use wgpu::hal::{self, api::Vulkan};

use crate::{GpuContext, WgpuContext};

const IMPORT: [&CStr; 4] = [
    khr::external_memory_fd::NAME,
    ext::external_memory_dma_buf::NAME,
    ext::image_drm_format_modifier::NAME,
    ext::queue_family_foreign::NAME,
];
const IMPORT_NEEDS: [&CStr; 4] = [
    khr::external_memory::NAME,
    khr::image_format_list::NAME,
    khr::bind_memory2::NAME,
    khr::get_memory_requirements2::NAME,
];

thread_local! {
    static CONTEXT: RefCell<Weak<RefCell<Option<WgpuContext>>>> = RefCell::default();
}

static IMAGES: LazyLock<Mutex<HashMap<ImageId, wgpu::Texture>>> = LazyLock::new(Default::default);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmabufFormat {
    Bgra8,
    Rgba8,
}

pub struct DmabufPlane<'a> {
    pub fd: BorrowedFd<'a>,
    pub offset: u64,
    pub stride: u32,
}

/// A frame in a dmabuf: its buffer's size, the part of it that is the frame, and its planes.
pub struct Dmabuf<'a> {
    pub width: u32,
    pub height: u32,
    pub visible: DmabufRect,
    pub format: DmabufFormat,
    pub modifier: u64,
    pub planes: &'a [DmabufPlane<'a>],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmabufRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Why the device does not take a frame's dmabuf, by its own answer for the frame's layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DmabufRefusal {
    /// The device offers no such modifier for the frame's format.
    ModifierNotOffered { modifier: u64 },
    /// The modifier lays its image out in other planes than the frame has.
    PlaneCount {
        modifier: u64,
        offered: u32,
        given: usize,
    },
    /// The modifier's images can't be copied from.
    NotCopiedFrom { modifier: u64 },
    /// The device can't import a dmabuf image of this format, modifier and size.
    NotImportable { modifier: u64 },
    /// The image needs more memory than its dmabuf holds.
    BufferTooSmall { needed: u64, held: u64 },
}

impl fmt::Display for DmabufRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ModifierNotOffered { modifier } => {
                write!(f, "the device offers no modifier {modifier:#018x} for the format")
            }
            Self::PlaneCount {
                modifier,
                offered,
                given,
            } => write!(
                f,
                "modifier {modifier:#018x} lays out {offered} planes, the frame gives {given}"
            ),
            Self::NotCopiedFrom { modifier } => {
                write!(f, "modifier {modifier:#018x}'s images can't be copied from")
            }
            Self::NotImportable { modifier } => write!(
                f,
                "the device can't import a dmabuf image of modifier {modifier:#018x} at this size"
            ),
            Self::BufferTooSmall { needed, held } => {
                write!(f, "the image needs {needed} bytes and its dmabuf holds {held}")
            }
        }
    }
}

impl std::error::Error for DmabufRefusal {}

/// A texture of this renderer's that `image` draws from wherever it is painted.
pub struct DmabufImage {
    image: Arc<RenderImage>,
    texture: wgpu::Texture,
    device: Arc<wgpu::Device>,
}

impl DmabufImage {
    pub fn image(&self) -> &Arc<RenderImage> {
        &self.image
    }

    fn fits(
        &self,
        context: &WgpuContext,
        size: wgpu::Extent3d,
        format: wgpu::TextureFormat,
    ) -> bool {
        let same_device = Arc::ptr_eq(&self.device, &context.device);
        let same_size = self.texture.size() == size;
        let same_format = self.texture.format() == format;
        same_device & same_size & same_format
    }
}

impl Drop for DmabufImage {
    fn drop(&mut self) {
        IMAGES.lock().remove(&self.image.id);
    }
}

pub(crate) fn remember(context: &GpuContext) {
    CONTEXT.with_borrow_mut(|remembered| *remembered = Rc::downgrade(context));
}

pub(crate) fn texture(image: ImageId) -> Option<wgpu::Texture> {
    IMAGES.lock().get(&image).cloned()
}

fn context() -> Option<WgpuContext> {
    let shared = CONTEXT.with_borrow(Weak::upgrade)?;
    let context = shared.borrow().clone();
    context
}

/// Whether frames in dmabufs can be copied in: the renderer runs on Vulkan with the device
/// extensions that import them.
pub fn imports_dmabufs() -> bool {
    context().is_some_and(|context| imports(&context.device))
}

fn imports(device: &wgpu::Device) -> bool {
    // SAFETY: only the extension list is read while the guard is held
    let Some(device) = (unsafe { device.as_hal::<Vulkan>() }) else {
        return false;
    };
    let enabled = device.enabled_device_extensions();
    IMPORT.iter().all(|name| enabled.contains(name))
}

/// Copies `frame` into `into`'s texture, first making it (and its image, `placeholder`) when
/// there is none of the frame's size and format on the current device, and returns once the GPU
/// has read the dmabuf, so its owner may reuse it.
pub fn copy_dmabuf(
    frame: &Dmabuf,
    into: &mut Option<DmabufImage>,
    placeholder: impl FnOnce() -> Arc<RenderImage>,
) -> Result<()> {
    let context = context().context("no GPU context yet")?;
    if context.device_lost() {
        bail!("the renderer's GPU device is lost");
    }
    if into.is_none() {
        let adapter = context.adapter.get_info();
        log::info!("a page's first web frame: {}", described(frame, &adapter));
    }
    let format = match frame.format {
        DmabufFormat::Bgra8 => wgpu::TextureFormat::Bgra8Unorm,
        DmabufFormat::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
    };
    let (source, image) = import(&context.device, frame, format)?;
    let visible = wgpu::Extent3d {
        width: frame.visible.width,
        height: frame.visible.height,
        depth_or_array_layers: 1,
    };
    let fits = into
        .as_ref()
        .is_some_and(|image| image.fits(&context, visible, format));
    if !fits {
        *into = None;
        let texture = context.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("web frame"),
            size: visible,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let image = placeholder();
        IMAGES.lock().insert(image.id, texture.clone());
        *into = Some(DmabufImage {
            image,
            texture,
            device: context.device.clone(),
        });
    }
    let target = into
        .as_ref()
        .map(|image| &image.texture)
        .context("no target")?;
    let acquire = ownership(&context.device, image, Ownership::Acquire)?;
    let mut encoder = context
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("web frame copy"),
        });
    let mut from = source.as_image_copy();
    from.origin = wgpu::Origin3d {
        x: frame.visible.x,
        y: frame.visible.y,
        z: 0,
    };
    encoder.copy_texture_to_texture(from, target.as_image_copy(), visible);
    let release = ownership(&context.device, image, Ownership::Release)?;
    let submitted = context
        .queue
        .submit([acquire, encoder.finish(), release])
        .context("the frame copy was not submitted")?;
    context
        .device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(submitted),
            timeout: None,
        })
        .map_err(|error| anyhow!("waiting for the frame copy: {error}"))?;
    Ok(())
}

#[derive(Clone, Copy)]
enum Ownership {
    Acquire,
    Release,
}

fn ownership(
    device: &wgpu::Device,
    image: vk::Image,
    moves: Ownership,
) -> Result<wgpu::CommandBuffer> {
    let (raw, family) = {
        // SAFETY: the raw device and queue family are only read while the guard is held
        let hal_device =
            unsafe { device.as_hal::<Vulkan>() }.context("the renderer is not on Vulkan")?;
        (
            hal_device.raw_device().clone(),
            hal_device.queue_family_index(),
        )
    };
    let range = vk::ImageSubresourceRange::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .level_count(1)
        .layer_count(1);
    let barrier = vk::ImageMemoryBarrier::default()
        .image(image)
        .subresource_range(range);
    let (barrier, from, to) = match moves {
        Ownership::Acquire => (
            barrier
                .src_queue_family_index(vk::QUEUE_FAMILY_FOREIGN_EXT)
                .dst_queue_family_index(family)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ),
            vk::PipelineStageFlags::TOP_OF_PIPE,
            vk::PipelineStageFlags::TRANSFER,
        ),
        Ownership::Release => (
            barrier
                .src_queue_family_index(family)
                .dst_queue_family_index(vk::QUEUE_FAMILY_FOREIGN_EXT)
                .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .src_access_mask(vk::AccessFlags::TRANSFER_READ),
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::BOTTOM_OF_PIPE,
        ),
    };
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("dmabuf ownership"),
    });
    // SAFETY: the barrier is the encoder's only command, on a live image of this device that wgpu
    // holds in `COPY_SRC`'s layout from the acquire to the release
    let recorded = unsafe {
        encoder.as_hal_mut::<Vulkan, _, _>(|hal| {
            let hal = hal?;
            raw.cmd_pipeline_barrier(
                hal.raw_handle(),
                from,
                to,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[barrier],
            );
            Some(())
        })
    };
    recorded.context("the frame copy's encoder is invalid")?;
    Ok(encoder.finish())
}

fn import(
    device: &wgpu::Device,
    frame: &Dmabuf,
    format: wgpu::TextureFormat,
) -> Result<(wgpu::Texture, vk::Image)> {
    let size = wgpu::Extent3d {
        width: frame.width,
        height: frame.height,
        depth_or_array_layers: 1,
    };
    let inside_width = frame.visible.x.saturating_add(frame.visible.width) <= frame.width;
    let inside_height = frame.visible.y.saturating_add(frame.visible.height) <= frame.height;
    if !(inside_width & inside_height) {
        bail!("the frame's visible part leaves its buffer");
    }
    let (hal_texture, image) = {
        // SAFETY: the raw device outlives the image: the drop callback destroys it first
        let hal_device =
            unsafe { device.as_hal::<Vulkan>() }.context("the renderer is not on Vulkan")?;
        let (image, memory) = image_from(&hal_device, frame, vk_format(frame.format))?;
        let raw = hal_device.raw_device().clone();
        let release: hal::DropCallback = Box::new(move || {
            // SAFETY: wgpu calls this once, after the GPU is done with the image
            unsafe {
                raw.destroy_image(image, None);
                raw.free_memory(memory, None);
            }
        });
        let descriptor = hal::TextureDescriptor {
            label: Some("dmabuf"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUses::COPY_SRC,
            memory_flags: hal::MemoryFlags::empty(),
            view_formats: Vec::new(),
            texture_binding_view_dimension: None,
        };
        // SAFETY: `image` is bound to its memory, and the callback releases both
        let texture = unsafe {
            hal_device.texture_from_raw(
                image,
                &descriptor,
                Some(release),
                hal::vulkan::TextureMemory::External,
            )
        };
        (texture, image)
    };
    // SAFETY: the hal texture was made on this device and holds the frame, which `ownership`'s
    // acquire, submitted ahead of every use, brings into `COPY_SRC`'s layout. It is `cleared`, so
    // that wgpu does not wipe the frame before the copy reads it
    let texture = unsafe {
        device.create_texture_from_hal::<Vulkan>(
            hal_texture,
            &wgpu::TextureDescriptor {
                label: Some("dmabuf"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            },
            wgpu::TextureUses::COPY_SRC,
            true,
        )
    };
    Ok((texture, image))
}

fn vk_format(format: DmabufFormat) -> vk::Format {
    match format {
        DmabufFormat::Bgra8 => vk::Format::B8G8R8A8_UNORM,
        DmabufFormat::Rgba8 => vk::Format::R8G8B8A8_UNORM,
    }
}

fn image_from(
    device: &hal::vulkan::Device,
    frame: &Dmabuf,
    format: vk::Format,
) -> Result<(vk::Image, vk::DeviceMemory)> {
    let first = frame.planes.first().context("a dmabuf without planes")?;
    device_takes(device, frame, format)?;
    let buffers = frame
        .planes
        .iter()
        .map(|plane| buffer_of(plane.fd))
        .collect::<Result<Vec<_>>>()?;
    let one_buffer = buffers.iter().all(|buffer| *buffer == buffers[0]);
    if !one_buffer {
        bail!("a dmabuf whose planes are in different buffers");
    }
    let layouts: Vec<vk::SubresourceLayout> = frame
        .planes
        .iter()
        .map(|plane| vk::SubresourceLayout {
            offset: plane.offset,
            size: 0,
            row_pitch: u64::from(plane.stride),
            array_pitch: 0,
            depth_pitch: 0,
        })
        .collect();
    let mut modifier = vk::ImageDrmFormatModifierExplicitCreateInfoEXT::default()
        .drm_format_modifier(frame.modifier)
        .plane_layouts(&layouts);
    let mut external = vk::ExternalMemoryImageCreateInfo::default()
        .handle_types(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(format)
        .extent(vk::Extent3D {
            width: frame.width,
            height: frame.height,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::TRANSFER_SRC)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .push_next(&mut external)
        .push_next(&mut modifier);
    let raw = device.raw_device();
    // SAFETY: `info` and what it chains outlive the call
    let image = unsafe { raw.create_image(&info, None) }?;
    match memory_for(device, image, first.fd) {
        Ok(memory) => Ok((image, memory)),
        Err(error) => {
            // SAFETY: the image was made above and nothing else holds it
            unsafe { raw.destroy_image(image, None) };
            Err(error)
        }
    }
}

fn buffer_of(fd: BorrowedFd) -> Result<(u64, u64)> {
    let file = std::fs::File::from(fd.try_clone_to_owned()?);
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

fn buffer_len(fd: BorrowedFd) -> Result<u64> {
    let mut file = std::fs::File::from(fd.try_clone_to_owned()?);
    Ok(file.seek(SeekFrom::End(0))?)
}

fn device_takes(device: &hal::vulkan::Device, frame: &Dmabuf, format: vk::Format) -> Result<()> {
    let instance = device.shared_instance().raw_instance();
    let physical = device.raw_physical_device();
    let modifiers = offered_modifiers(instance, physical, format);
    modifier_offered(frame.modifier, frame.planes.len(), &modifiers)?;
    let extent = vk::Extent3D {
        width: frame.width,
        height: frame.height,
        depth: 1,
    };
    let answer = image_format(instance, physical, frame.modifier, format);
    image_importable(frame.modifier, extent, answer)?;
    Ok(())
}

fn offered_modifiers(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    format: vk::Format,
) -> Vec<vk::DrmFormatModifierPropertiesEXT> {
    let mut counted = vk::DrmFormatModifierPropertiesListEXT::default();
    let mut properties = vk::FormatProperties2::default().push_next(&mut counted);
    // SAFETY: `properties` and the list it chains outlive the call
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut properties) };
    let count = counted.drm_format_modifier_count as usize;
    let mut offered = vec![vk::DrmFormatModifierPropertiesEXT::default(); count];
    let mut listed =
        vk::DrmFormatModifierPropertiesListEXT::default().drm_format_modifier_properties(&mut offered);
    let mut properties = vk::FormatProperties2::default().push_next(&mut listed);
    // SAFETY: `properties` and the list it chains, with room for `count` modifiers, outlive the call
    unsafe { instance.get_physical_device_format_properties2(physical, format, &mut properties) };
    let written = listed.drm_format_modifier_count as usize;
    offered.truncate(written);
    offered
}

fn image_format(
    instance: &ash::Instance,
    physical: vk::PhysicalDevice,
    modifier: u64,
    format: vk::Format,
) -> Option<(vk::ImageFormatProperties, vk::ExternalMemoryProperties)> {
    let mut external = vk::PhysicalDeviceExternalImageFormatInfo::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT);
    let mut layout = vk::PhysicalDeviceImageDrmFormatModifierInfoEXT::default()
        .drm_format_modifier(modifier)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let info = vk::PhysicalDeviceImageFormatInfo2::default()
        .format(format)
        .ty(vk::ImageType::TYPE_2D)
        .tiling(vk::ImageTiling::DRM_FORMAT_MODIFIER_EXT)
        .usage(vk::ImageUsageFlags::TRANSFER_SRC)
        .push_next(&mut external)
        .push_next(&mut layout);
    let mut memory = vk::ExternalImageFormatProperties::default();
    let mut properties = vk::ImageFormatProperties2::default().push_next(&mut memory);
    // SAFETY: `info`, `properties` and what they chain outlive the call
    let answered = unsafe {
        instance.get_physical_device_image_format_properties2(physical, &info, &mut properties)
    };
    answered.ok()?;
    let image = properties.image_format_properties;
    Some((image, memory.external_memory_properties))
}

fn modifier_offered(
    modifier: u64,
    planes: usize,
    offered: &[vk::DrmFormatModifierPropertiesEXT],
) -> std::result::Result<(), DmabufRefusal> {
    let Some(properties) = offered
        .iter()
        .find(|offered| offered.drm_format_modifier == modifier)
    else {
        return Err(DmabufRefusal::ModifierNotOffered { modifier });
    };
    let offered_planes = properties.drm_format_modifier_plane_count;
    let same_planes = usize::try_from(offered_planes).is_ok_and(|offered| offered == planes);
    if !same_planes {
        return Err(DmabufRefusal::PlaneCount {
            modifier,
            offered: offered_planes,
            given: planes,
        });
    }
    let copied_from = properties
        .drm_format_modifier_tiling_features
        .contains(vk::FormatFeatureFlags::TRANSFER_SRC);
    if !copied_from {
        return Err(DmabufRefusal::NotCopiedFrom { modifier });
    }
    Ok(())
}

fn image_importable(
    modifier: u64,
    extent: vk::Extent3D,
    answer: Option<(vk::ImageFormatProperties, vk::ExternalMemoryProperties)>,
) -> std::result::Result<(), DmabufRefusal> {
    let refused = DmabufRefusal::NotImportable { modifier };
    let Some((image, memory)) = answer else {
        return Err(refused);
    };
    let imports = memory
        .external_memory_features
        .contains(vk::ExternalMemoryFeatureFlags::IMPORTABLE);
    let wide_enough = extent.width <= image.max_extent.width;
    let tall_enough = extent.height <= image.max_extent.height;
    let takes_the_image = imports & wide_enough & tall_enough;
    if !takes_the_image {
        return Err(refused);
    }
    Ok(())
}

fn memory_covered(needed: u64, held: u64) -> std::result::Result<(), DmabufRefusal> {
    if needed > held {
        return Err(DmabufRefusal::BufferTooSmall { needed, held });
    }
    Ok(())
}

fn described(frame: &Dmabuf, adapter: &wgpu::AdapterInfo) -> String {
    let planes = frame
        .planes
        .iter()
        .map(|plane| format!("offset {} stride {}", plane.offset, plane.stride))
        .collect::<Vec<_>>()
        .join(", ");
    let held = match frame.planes.first().map(|plane| buffer_len(plane.fd)) {
        Some(Ok(bytes)) => bytes.to_string(),
        _ => "an unknown number of".to_owned(),
    };
    let visible = frame.visible;
    format!(
        "{}x{} (visible {}x{} at {},{}), {:?}, modifier {:#018x}, {} planes [{}] in a dmabuf of {} bytes, on {} ({}, {})",
        frame.width,
        frame.height,
        visible.width,
        visible.height,
        visible.x,
        visible.y,
        frame.format,
        frame.modifier,
        frame.planes.len(),
        planes,
        held,
        adapter.name,
        adapter.driver,
        adapter.driver_info,
    )
}

fn memory_for(
    device: &hal::vulkan::Device,
    image: vk::Image,
    fd: BorrowedFd,
) -> Result<vk::DeviceMemory> {
    let raw = device.raw_device();
    let instance = device.shared_instance().raw_instance();
    let fds = khr::external_memory_fd::Device::new(instance, raw);
    let held = buffer_len(fd)?;
    let fd = fd.try_clone_to_owned()?;
    let mut properties = vk::MemoryFdPropertiesKHR::default();
    // SAFETY: `fd` is an open dmabuf for the whole call
    unsafe {
        fds.get_memory_fd_properties(
            vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT,
            fd.as_raw_fd(),
            &mut properties,
        )
    }?;
    // SAFETY: `image` is a live image of this device
    let requirements = unsafe { raw.get_image_memory_requirements(image) };
    memory_covered(requirements.size, held)?;
    let types = requirements.memory_type_bits & properties.memory_type_bits;
    if types == 0 {
        bail!("no memory type takes this dmabuf");
    }
    let mut dedicated = vk::MemoryDedicatedAllocateInfo::default().image(image);
    let mut imported = vk::ImportMemoryFdInfoKHR::default()
        .handle_type(vk::ExternalMemoryHandleTypeFlags::DMA_BUF_EXT)
        .fd(fd.as_raw_fd());
    let allocation = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(types.trailing_zeros())
        .push_next(&mut imported)
        .push_next(&mut dedicated);
    // SAFETY: `allocation` and what it chains outlive the call
    let memory = unsafe { raw.allocate_memory(&allocation, None) }?;
    let _owned_by_vulkan = fd.into_raw_fd();
    // SAFETY: the memory was made for this image, whole, at offset 0
    let bound = unsafe { raw.bind_image_memory(image, memory, 0) };
    if let Err(error) = bound {
        // SAFETY: the memory was allocated above and is bound to nothing
        unsafe { raw.free_memory(memory, None) };
        return Err(error.into());
    }
    Ok(memory)
}

/// Opens `adapter`'s device as `request_device` would, with the extensions that import dmabufs
/// besides; `None` where the adapter is not Vulkan or does not offer them.
pub(crate) fn open_device(
    adapter: &wgpu::Adapter,
    descriptor: &wgpu::DeviceDescriptor,
) -> Option<(wgpu::Device, wgpu::Queue)> {
    let open = {
        // SAFETY: the hal adapter is only used inside this block
        let hal_adapter = unsafe { adapter.as_hal::<Vulkan>() }?;
        let instance = hal_adapter.shared_instance().raw_instance();
        // SAFETY: the physical device is the adapter's own
        let offered = unsafe {
            instance.enumerate_device_extension_properties(hal_adapter.raw_physical_device())
        }
        .ok()?;
        let offers = |name: &CStr| {
            offered
                .iter()
                .any(|extension| extension.extension_name_as_c_str() == Ok(name))
        };
        if !IMPORT.iter().all(|name| offers(name)) {
            return None;
        }
        let wanted: Vec<&'static CStr> = IMPORT
            .into_iter()
            .chain(IMPORT_NEEDS.into_iter().filter(|name| offers(name)))
            .collect();
        let callback: Box<hal::vulkan::CreateDeviceCallback> =
            Box::new(move |arguments: hal::vulkan::CreateDeviceCallbackArgs| {
                for name in wanted {
                    if !arguments.extensions.contains(&name) {
                        arguments.extensions.push(name);
                    }
                }
            });
        // SAFETY: the features and limits are the descriptor's, as `create_device_from_hal` wants
        let opened = unsafe {
            hal_adapter.open_with_callback(
                descriptor.required_features,
                &descriptor.required_limits,
                &descriptor.memory_hints,
                Some(callback),
            )
        };
        match opened {
            Ok(open) => open,
            Err(error) => {
                log::warn!("opening the Vulkan device with dmabuf import: {error}");
                return None;
            }
        }
    };
    // SAFETY: `open` was opened on this adapter with the descriptor's features and limits
    match unsafe { adapter.create_device_from_hal(open, descriptor) } {
        Ok(opened) => Some(opened),
        Err(error) => {
            log::warn!("wrapping the Vulkan device with dmabuf import: {error}");
            None
        }
    }
}

#[cfg(test)]
mod tests;
