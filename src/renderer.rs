//! Vulkan forward renderer: textured, lit meshes with a depth buffer.
//! Kept simple on purpose (host-visible buffers, one pipeline).

use crate::gfx2d::{Batch2D, Vertex2D};
use crate::math::Mat4;
use crate::mesh::{MeshData, Vertex};
use crate::png::Image;
use ash::vk;
use std::ffi::{CStr, c_void};

const FRAMES_IN_FLIGHT: usize = 2;
const DEPTH_FORMAT: vk::Format = vk::Format::D32_SFLOAT;
const MAX_TEXTURES: u32 = 1024;
static VERT_SPV: &[u8] = include_bytes!("../shaders/mesh.vert.spv");
static FRAG_SPV: &[u8] = include_bytes!("../shaders/mesh.frag.spv");
static SPRITE_VERT_SPV: &[u8] = include_bytes!("../shaders/sprite.vert.spv");
static SPRITE_FRAG_SPV: &[u8] = include_bytes!("../shaders/sprite.frag.spv");

/// Handle to a mesh uploaded to the GPU.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mesh(pub(crate) usize);

/// Handle to a texture uploaded to the GPU. `Texture::WHITE` is a 1x1 white
/// texture, used for flat-colored rectangles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Texture(pub(crate) usize);

impl Texture {
    pub const WHITE: Texture = Texture(0);
}

/// How a texture is sampled when scaled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// Blocky; right for pixel art and Kenney's palette colormaps.
    Nearest,
    /// Smooth; right for UI art and photos.
    Linear,
}

struct TextureEntry {
    image: GpuImage,
    set: vk::DescriptorSet,
    size: (u32, u32),
}

/// Host-visible vertex buffer kept mapped, reused every frame.
struct MappedBuffer {
    buffer: Buffer,
    ptr: *mut u8,
    capacity: usize,
}

struct Buffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
}

struct GpuImage {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

struct GpuMesh {
    vertices: Buffer,
    indices: Buffer,
    index_count: u32,
    texture: Texture,
}

struct Frame {
    cmd: vk::CommandBuffer,
    image_available: vk::Semaphore,
    in_flight: vk::Fence,
}

struct Swapchain {
    handle: vk::SwapchainKHR,
    extent: vk::Extent2D,
    views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    render_done: Vec<vk::Semaphore>,
    depth: GpuImage,
}

pub(crate) struct Renderer {
    _entry: ash::Entry,
    instance: ash::Instance,
    surface_fn: ash::khr::surface::Instance,
    surface: vk::SurfaceKHR,
    pdev: vk::PhysicalDevice,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    device: ash::Device,
    queue: vk::Queue,
    swapchain_fn: ash::khr::swapchain::Device,
    format: vk::SurfaceFormatKHR,
    render_pass: vk::RenderPass,
    swapchain: Option<Swapchain>,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    desc_pool: vk::DescriptorPool,
    /// `[nearest, linear]`, indexed by `Filter as usize`.
    samplers: [vk::Sampler; 2],
    layout_2d: vk::PipelineLayout,
    pipeline_2d: vk::Pipeline,
    /// One per frame in flight, grown on demand.
    sprite_buffers: Vec<Option<MappedBuffer>>,
    textures: Vec<TextureEntry>,
    cmd_pool: vk::CommandPool,
    frames: Vec<Frame>,
    frame: usize,
    meshes: Vec<GpuMesh>,
    /// Set when the swapchain is out of date (e.g. after minimize); the
    /// window size itself never changes at runtime.
    needs_resize: bool,
    pub(crate) clear_color: [f32; 4],
}

impl Renderer {
    pub(crate) fn new(display: *mut c_void, window: std::os::raw::c_ulong, size: (u32, u32)) -> Renderer {
        unsafe { Self::init(display, window, size) }.unwrap_or_else(|e| panic!("feri: Vulkan init failed: {e}"))
    }

    unsafe fn init(display: *mut c_void, window: std::os::raw::c_ulong, size: (u32, u32)) -> Result<Renderer, String> {
        unsafe {
            let entry = ash::Entry::load().map_err(|e| format!("cannot load libvulkan: {e}"))?;
            let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_1);
            let exts = [ash::khr::surface::NAME.as_ptr(), ash::khr::xlib_surface::NAME.as_ptr()];
            let mut layers = Vec::new();
            let validation = c"VK_LAYER_KHRONOS_validation";
            if cfg!(debug_assertions)
                && entry
                    .enumerate_instance_layer_properties()
                    .unwrap_or_default()
                    .iter()
                    .any(|l| CStr::from_ptr(l.layer_name.as_ptr()) == validation)
            {
                layers.push(validation.as_ptr());
            }
            let instance = entry
                .create_instance(
                    &vk::InstanceCreateInfo::default()
                        .application_info(&app)
                        .enabled_extension_names(&exts)
                        .enabled_layer_names(&layers),
                    None,
                )
                .map_err(|e| format!("create_instance: {e}"))?;
            let surface_fn = ash::khr::surface::Instance::new(&entry, &instance);
            let xlib_fn = ash::khr::xlib_surface::Instance::new(&entry, &instance);
            let surface = xlib_fn
                .create_xlib_surface(&vk::XlibSurfaceCreateInfoKHR::default().dpy(display).window(window), None)
                .map_err(|e| format!("create_xlib_surface: {e}"))?;

            // Pick a device with a graphics+present queue, preferring discrete GPUs.
            let mut best: Option<(vk::PhysicalDevice, u32, i32)> = None;
            for pd in instance.enumerate_physical_devices().map_err(|e| e.to_string())? {
                let props = instance.get_physical_device_properties(pd);
                let score = match props.device_type {
                    vk::PhysicalDeviceType::DISCRETE_GPU => 3,
                    vk::PhysicalDeviceType::INTEGRATED_GPU => 2,
                    vk::PhysicalDeviceType::CPU => 0,
                    _ => 1,
                };
                for (i, q) in instance.get_physical_device_queue_family_properties(pd).iter().enumerate() {
                    let present = surface_fn.get_physical_device_surface_support(pd, i as u32, surface).unwrap_or(false);
                    if q.queue_flags.contains(vk::QueueFlags::GRAPHICS) && present && best.is_none_or(|b| score > b.2) {
                        best = Some((pd, i as u32, score));
                    }
                }
            }
            let (pdev, qfi, _) = best.ok_or("no Vulkan device can present to this window")?;
            let name = CStr::from_ptr(instance.get_physical_device_properties(pdev).device_name.as_ptr());
            eprintln!("feri: using GPU {}", name.to_string_lossy());

            let dev_exts = [ash::khr::swapchain::NAME.as_ptr()];
            let prio = [1.0];
            let qinfo = [vk::DeviceQueueCreateInfo::default().queue_family_index(qfi).queue_priorities(&prio)];
            let device = instance
                .create_device(
                    pdev,
                    &vk::DeviceCreateInfo::default().queue_create_infos(&qinfo).enabled_extension_names(&dev_exts),
                    None,
                )
                .map_err(|e| format!("create_device: {e}"))?;
            let queue = device.get_device_queue(qfi, 0);
            let swapchain_fn = ash::khr::swapchain::Device::new(&instance, &device);
            let mem_props = instance.get_physical_device_memory_properties(pdev);

            let formats = surface_fn.get_physical_device_surface_formats(pdev, surface).map_err(|e| e.to_string())?;
            let format = formats
                .iter()
                .copied()
                .find(|f| f.format == vk::Format::B8G8R8A8_SRGB && f.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR)
                .unwrap_or(formats[0]);

            let render_pass = create_render_pass(&device, format.format)?;
            let bindings = [vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
            let set_layout = device
                .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None)
                .map_err(|e| e.to_string())?;
            let push = [vk::PushConstantRange::default()
                .stage_flags(vk::ShaderStageFlags::VERTEX)
                .size(128)];
            let set_layouts = [set_layout];
            let pipeline_layout = device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&push),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let pipeline = create_pipeline(&device, render_pass, pipeline_layout)?;

            let sizes = [vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(MAX_TEXTURES)];
            let desc_pool = device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                        .max_sets(MAX_TEXTURES)
                        .pool_sizes(&sizes),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let make_sampler = |filter: vk::Filter| {
                device.create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(filter)
                        .min_filter(filter)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .max_lod(0.0),
                    None,
                )
            };
            let samplers = [
                make_sampler(vk::Filter::NEAREST).map_err(|e| e.to_string())?,
                make_sampler(vk::Filter::LINEAR).map_err(|e| e.to_string())?,
            ];
            let push_2d = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::VERTEX).size(8)];
            let layout_2d = device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&push_2d),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let pipeline_2d = create_pipeline_2d(&device, render_pass, layout_2d)?;

            let cmd_pool = device
                .create_command_pool(
                    &vk::CommandPoolCreateInfo::default()
                        .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
                        .queue_family_index(qfi),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let cmds = device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default()
                        .command_pool(cmd_pool)
                        .command_buffer_count(FRAMES_IN_FLIGHT as u32),
                )
                .map_err(|e| e.to_string())?;
            let frames = cmds
                .into_iter()
                .map(|cmd| Frame {
                    cmd,
                    image_available: device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).unwrap(),
                    in_flight: device
                        .create_fence(&vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED), None)
                        .unwrap(),
                })
                .collect();

            let mut r = Renderer {
                _entry: entry,
                instance,
                surface_fn,
                surface,
                pdev,
                mem_props,
                device,
                queue,
                swapchain_fn,
                format,
                render_pass,
                swapchain: None,
                set_layout,
                pipeline_layout,
                pipeline,
                desc_pool,
                samplers,
                layout_2d,
                pipeline_2d,
                sprite_buffers: (0..FRAMES_IN_FLIGHT).map(|_| None).collect(),
                textures: Vec::new(),
                cmd_pool,
                frames,
                frame: 0,
                meshes: Vec::new(),
                needs_resize: false,
                clear_color: [0.55, 0.75, 0.95, 1.0],
            };
            r.create_swapchain(size)?;
            let white = r.create_texture(&Image::solid([255; 4]), Filter::Nearest)?;
            debug_assert_eq!(white, Texture::WHITE);
            Ok(r)
        }
    }

    unsafe fn create_swapchain(&mut self, size: (u32, u32)) -> Result<(), String> {
        unsafe {
            let caps = self
                .surface_fn
                .get_physical_device_surface_capabilities(self.pdev, self.surface)
                .map_err(|e| e.to_string())?;
            let extent = if caps.current_extent.width != u32::MAX {
                caps.current_extent
            } else {
                vk::Extent2D {
                    width: size.0.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                    height: size.1.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
                }
            };
            if extent.width == 0 || extent.height == 0 {
                return Ok(()); // minimized: try again later
            }
            let mut count = caps.min_image_count + 1;
            if caps.max_image_count > 0 {
                count = count.min(caps.max_image_count);
            }
            let old = self.swapchain.as_ref().map(|s| s.handle).unwrap_or_default();
            let handle = self
                .swapchain_fn
                .create_swapchain(
                    &vk::SwapchainCreateInfoKHR::default()
                        .surface(self.surface)
                        .min_image_count(count)
                        .image_format(self.format.format)
                        .image_color_space(self.format.color_space)
                        .image_extent(extent)
                        .image_array_layers(1)
                        .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
                        .pre_transform(caps.current_transform)
                        .composite_alpha(vk::CompositeAlphaFlagsKHR::OPAQUE)
                        .present_mode(vk::PresentModeKHR::FIFO)
                        .clipped(true)
                        .old_swapchain(old),
                    None,
                )
                .map_err(|e| format!("create_swapchain: {e}"))?;
            self.destroy_swapchain();

            let images = self.swapchain_fn.get_swapchain_images(handle).map_err(|e| e.to_string())?;
            let views: Vec<_> = images
                .iter()
                .map(|&img| self.create_view(img, self.format.format, vk::ImageAspectFlags::COLOR))
                .collect::<Result<_, _>>()?;
            let depth = self.create_image(
                extent.width,
                extent.height,
                DEPTH_FORMAT,
                vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
                vk::ImageAspectFlags::DEPTH,
            )?;
            let framebuffers = views
                .iter()
                .map(|&v| {
                    let att = [v, depth.view];
                    self.device
                        .create_framebuffer(
                            &vk::FramebufferCreateInfo::default()
                                .render_pass(self.render_pass)
                                .attachments(&att)
                                .width(extent.width)
                                .height(extent.height)
                                .layers(1),
                            None,
                        )
                        .map_err(|e| e.to_string())
                })
                .collect::<Result<_, _>>()?;
            let render_done = views
                .iter()
                .map(|_| self.device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).unwrap())
                .collect();
            self.swapchain = Some(Swapchain { handle, extent, views, framebuffers, render_done, depth });
            Ok(())
        }
    }

    fn destroy_swapchain(&mut self) {
        let Some(s) = self.swapchain.take() else { return };
        unsafe {
            let _ = self.device.device_wait_idle();
            for fb in s.framebuffers {
                self.device.destroy_framebuffer(fb, None);
            }
            for v in s.views {
                self.device.destroy_image_view(v, None);
            }
            for sem in s.render_done {
                self.device.destroy_semaphore(sem, None);
            }
            self.destroy_image(s.depth);
            self.swapchain_fn.destroy_swapchain(s.handle, None);
        }
    }

    fn memory_type(&self, bits: u32, flags: vk::MemoryPropertyFlags) -> Result<u32, String> {
        (0..self.mem_props.memory_type_count)
            .find(|&i| bits & (1 << i) != 0 && self.mem_props.memory_types[i as usize].property_flags.contains(flags))
            .ok_or_else(|| "no suitable memory type".into())
    }

    fn create_buffer(&self, bytes: &[u8], usage: vk::BufferUsageFlags) -> Result<Buffer, String> {
        unsafe {
            let buffer = self
                .device
                .create_buffer(&vk::BufferCreateInfo::default().size(bytes.len().max(4) as u64).usage(usage), None)
                .map_err(|e| e.to_string())?;
            let req = self.device.get_buffer_memory_requirements(buffer);
            let memory = self
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(self.memory_type(
                        req.memory_type_bits,
                        vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
                    )?),
                    None,
                )
                .map_err(|e| e.to_string())?;
            self.device.bind_buffer_memory(buffer, memory, 0).map_err(|e| e.to_string())?;
            let ptr = self.device.map_memory(memory, 0, req.size, vk::MemoryMapFlags::empty()).map_err(|e| e.to_string())?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr.cast(), bytes.len());
            self.device.unmap_memory(memory);
            Ok(Buffer { buffer, memory })
        }
    }

    fn create_view(&self, image: vk::Image, format: vk::Format, aspect: vk::ImageAspectFlags) -> Result<vk::ImageView, String> {
        unsafe {
            self.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(format)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: aspect,
                            level_count: 1,
                            layer_count: 1,
                            ..Default::default()
                        }),
                    None,
                )
                .map_err(|e| e.to_string())
        }
    }

    fn create_image(
        &self,
        w: u32,
        h: u32,
        format: vk::Format,
        usage: vk::ImageUsageFlags,
        aspect: vk::ImageAspectFlags,
    ) -> Result<GpuImage, String> {
        unsafe {
            let image = self
                .device
                .create_image(
                    &vk::ImageCreateInfo::default()
                        .image_type(vk::ImageType::TYPE_2D)
                        .format(format)
                        .extent(vk::Extent3D { width: w, height: h, depth: 1 })
                        .mip_levels(1)
                        .array_layers(1)
                        .samples(vk::SampleCountFlags::TYPE_1)
                        .tiling(vk::ImageTiling::OPTIMAL)
                        .usage(usage),
                    None,
                )
                .map_err(|e| e.to_string())?;
            let req = self.device.get_image_memory_requirements(image);
            let memory = self
                .device
                .allocate_memory(
                    &vk::MemoryAllocateInfo::default()
                        .allocation_size(req.size)
                        .memory_type_index(self.memory_type(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL)?),
                    None,
                )
                .map_err(|e| e.to_string())?;
            self.device.bind_image_memory(image, memory, 0).map_err(|e| e.to_string())?;
            let view = self.create_view(image, format, aspect)?;
            Ok(GpuImage { image, memory, view })
        }
    }

    fn destroy_image(&self, t: GpuImage) {
        unsafe {
            self.device.destroy_image_view(t.view, None);
            self.device.destroy_image(t.image, None);
            self.device.free_memory(t.memory, None);
        }
    }

    fn destroy_buffer(&self, b: Buffer) {
        unsafe {
            self.device.destroy_buffer(b.buffer, None);
            self.device.free_memory(b.memory, None);
        }
    }

    fn upload_texture(&self, img: &Image) -> Result<GpuImage, String> {
        let tex = self.create_image(
            img.width,
            img.height,
            vk::Format::R8G8B8A8_SRGB,
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
        )?;
        self.transfer(tex.image, &img.rgba, 0, img.width, img.height, vk::ImageLayout::UNDEFINED)?;
        Ok(tex)
    }

    /// Copy `bytes` (tightly packed RGBA rows) into `image` at row `y`,
    /// leaving it ready for sampling. Blocks until the GPU is idle, which is
    /// fine for loads and occasional glyph-atlas updates.
    fn transfer(&self, image: vk::Image, bytes: &[u8], y: u32, width: u32, height: u32, from: vk::ImageLayout) -> Result<(), String> {
        if from != vk::ImageLayout::UNDEFINED {
            unsafe { self.device.device_wait_idle().map_err(|e| e.to_string())? };
        }
        let staging = self.create_buffer(bytes, vk::BufferUsageFlags::TRANSFER_SRC)?;
        unsafe {
            let cmd = self
                .device
                .allocate_command_buffers(
                    &vk::CommandBufferAllocateInfo::default().command_pool(self.cmd_pool).command_buffer_count(1),
                )
                .map_err(|e| e.to_string())?[0];
            self.device
                .begin_command_buffer(
                    cmd,
                    &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .map_err(|e| e.to_string())?;
            let range = vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                level_count: 1,
                layer_count: 1,
                ..Default::default()
            };
            let to_dst = vk::ImageMemoryBarrier::default()
                .image(image)
                .old_layout(from)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .src_access_mask(if from == vk::ImageLayout::UNDEFINED { vk::AccessFlags::empty() } else { vk::AccessFlags::SHADER_READ })
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .subresource_range(range);
            self.device.cmd_pipeline_barrier(
                cmd,
                if from == vk::ImageLayout::UNDEFINED { vk::PipelineStageFlags::TOP_OF_PIPE } else { vk::PipelineStageFlags::FRAGMENT_SHADER },
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_dst],
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    layer_count: 1,
                    ..Default::default()
                })
                .image_offset(vk::Offset3D { x: 0, y: y as i32, z: 0 })
                .image_extent(vk::Extent3D { width, height, depth: 1 });
            self.device.cmd_copy_buffer_to_image(
                cmd,
                staging.buffer,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            let to_read = to_dst
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ);
            self.device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_read],
            );
            self.device.end_command_buffer(cmd).map_err(|e| e.to_string())?;
            let cmds = [cmd];
            self.device
                .queue_submit(self.queue, &[vk::SubmitInfo::default().command_buffers(&cmds)], vk::Fence::null())
                .map_err(|e| e.to_string())?;
            self.device.queue_wait_idle(self.queue).map_err(|e| e.to_string())?;
            self.device.free_command_buffers(self.cmd_pool, &cmds);
        }
        self.destroy_buffer(staging);
        Ok(())
    }

    /// Overwrite rows `y..y+height` of a texture (full width `width`).
    pub(crate) fn update_texture_rows(&mut self, t: Texture, y: u32, width: u32, height: u32, rows: &[u8]) -> Result<(), String> {
        let image = self.textures.get(t.0).ok_or("no such texture")?.image.image;
        self.transfer(image, rows, y, width, height, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
    }

    /// Upload an RGBA image as a sampled texture.
    pub(crate) fn create_texture(&mut self, img: &Image, filter: Filter) -> Result<Texture, String> {
        let image = self.upload_texture(img)?;
        let set = unsafe {
            let layouts = [self.set_layout];
            let set = self
                .device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.desc_pool).set_layouts(&layouts),
                )
                .map_err(|e| format!("allocate_descriptor_sets (max {MAX_TEXTURES} textures): {e}"))?[0];
            let info = [vk::DescriptorImageInfo::default()
                .sampler(self.samplers[filter as usize])
                .image_view(image.view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let write = vk::WriteDescriptorSet::default()
                .dst_set(set)
                .dst_binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(&info);
            self.device.update_descriptor_sets(&[write], &[]);
            set
        };
        self.textures.push(TextureEntry { image, set, size: (img.width, img.height) });
        Ok(Texture(self.textures.len() - 1))
    }

    pub(crate) fn texture_size(&self, t: Texture) -> (u32, u32) {
        self.textures.get(t.0).map(|e| e.size).unwrap_or((0, 0))
    }

    pub(crate) fn create_mesh(&mut self, data: &MeshData) -> Result<Mesh, String> {
        // Mesh colormaps are palette swatches: nearest keeps them exact.
        let texture = match &data.texture {
            Some(img) => self.create_texture(img, Filter::Nearest)?,
            None => Texture::WHITE,
        };
        let vbytes = as_bytes(&data.vertices);
        let ibytes = as_bytes(&data.indices);
        let vertices = self.create_buffer(vbytes, vk::BufferUsageFlags::VERTEX_BUFFER)?;
        let indices = self.create_buffer(ibytes, vk::BufferUsageFlags::INDEX_BUFFER)?;
        self.meshes.push(GpuMesh { vertices, indices, index_count: data.indices.len() as u32, texture });
        Ok(Mesh(self.meshes.len() - 1))
    }

    /// Copy this frame's sprite vertices into the frame's mapped buffer.
    fn upload_sprites(&mut self, verts: &[Vertex2D]) -> Result<Option<vk::Buffer>, String> {
        if verts.is_empty() {
            return Ok(None);
        }
        let bytes = as_bytes(verts);
        let slot = self.frame;
        if self.sprite_buffers[slot].as_ref().is_none_or(|b| b.capacity < bytes.len()) {
            if let Some(old) = self.sprite_buffers[slot].take() {
                unsafe { self.device.unmap_memory(old.buffer.memory) };
                self.destroy_buffer(old.buffer);
            }
            let capacity = bytes.len().next_power_of_two().max(64 * 1024);
            let buffer = self.create_buffer(&vec![0u8; capacity], vk::BufferUsageFlags::VERTEX_BUFFER)?;
            let ptr = unsafe {
                self.device
                    .map_memory(buffer.memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty())
                    .map_err(|e| e.to_string())?
                    .cast()
            };
            self.sprite_buffers[slot] = Some(MappedBuffer { buffer, ptr, capacity });
        }
        let b = self.sprite_buffers[slot].as_ref().unwrap();
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), b.ptr, bytes.len()) };
        Ok(Some(b.buffer.buffer))
    }

    /// Draw one frame: every `(mesh, model)` pair with the given
    /// view-projection, then the 2D batch on top.
    pub(crate) fn render(&mut self, view_proj: Mat4, draws: &[(Mesh, Mat4)], sprites: &Batch2D, size: (u32, u32)) {
        unsafe {
            if self.needs_resize || self.swapchain.is_none() {
                self.needs_resize = false;
                if let Err(e) = self.create_swapchain(size) {
                    eprintln!("feri: swapchain: {e}");
                }
            }
            let Some(sc) = &self.swapchain else { return };
            let frame = &self.frames[self.frame];
            let _ = self.device.wait_for_fences(&[frame.in_flight], true, u64::MAX);
            let index = match self.swapchain_fn.acquire_next_image(
                sc.handle,
                u64::MAX,
                frame.image_available,
                vk::Fence::null(),
            ) {
                Ok((i, _)) => i,
                Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                    self.needs_resize = true;
                    return;
                }
                Err(e) => panic!("feri: acquire_next_image: {e}"),
            };
            let _ = self.device.reset_fences(&[frame.in_flight]);
            // Safe to overwrite: this frame slot's fence has signaled.
            let sprite_buf = self.upload_sprites(&sprites.vertices).unwrap_or_else(|e| {
                eprintln!("feri: sprites: {e}");
                None
            });
            let sc = self.swapchain.as_ref().unwrap();
            let frame = &self.frames[self.frame];

            let cmd = frame.cmd;
            let d = &self.device;
            let _ = d.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty());
            let _ = d.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default());
            let clears = [
                vk::ClearValue { color: vk::ClearColorValue { float32: self.clear_color } },
                vk::ClearValue { depth_stencil: vk::ClearDepthStencilValue { depth: 1.0, stencil: 0 } },
            ];
            d.cmd_begin_render_pass(
                cmd,
                &vk::RenderPassBeginInfo::default()
                    .render_pass(self.render_pass)
                    .framebuffer(sc.framebuffers[index as usize])
                    .render_area(vk::Rect2D { offset: vk::Offset2D::default(), extent: sc.extent })
                    .clear_values(&clears),
                vk::SubpassContents::INLINE,
            );
            d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
            d.cmd_set_viewport(
                cmd,
                0,
                &[vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: sc.extent.width as f32,
                    height: sc.extent.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                }],
            );
            d.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D::default(), extent: sc.extent }]);
            for (mesh, model) in draws {
                let Some(m) = self.meshes.get(mesh.0) else { continue };
                let push = [view_proj * *model, *model];
                d.cmd_push_constants(cmd, self.pipeline_layout, vk::ShaderStageFlags::VERTEX, 0, as_bytes(&push));
                let set = self.textures[m.texture.0].set;
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline_layout, 0, &[set], &[]);
                d.cmd_bind_vertex_buffers(cmd, 0, &[m.vertices.buffer], &[0]);
                d.cmd_bind_index_buffer(cmd, m.indices.buffer, 0, vk::IndexType::UINT32);
                d.cmd_draw_indexed(cmd, m.index_count, 1, 0, 0, 0);
            }
            if let Some(buf) = sprite_buf {
                d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline_2d);
                let screen = [sc.extent.width as f32, sc.extent.height as f32];
                d.cmd_push_constants(cmd, self.layout_2d, vk::ShaderStageFlags::VERTEX, 0, as_bytes(&screen));
                d.cmd_bind_vertex_buffers(cmd, 0, &[buf], &[0]);
                for &(tex, first, count) in &sprites.runs {
                    let Some(t) = self.textures.get(tex.0) else { continue };
                    d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.layout_2d, 0, &[t.set], &[]);
                    d.cmd_draw(cmd, count, 1, first, 0);
                }
            }
            d.cmd_end_render_pass(cmd);
            let _ = d.end_command_buffer(cmd);

            let wait = [frame.image_available];
            let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
            let signal = [sc.render_done[index as usize]];
            let cmds = [cmd];
            d.queue_submit(
                self.queue,
                &[vk::SubmitInfo::default()
                    .wait_semaphores(&wait)
                    .wait_dst_stage_mask(&stages)
                    .command_buffers(&cmds)
                    .signal_semaphores(&signal)],
                frame.in_flight,
            )
            .expect("feri: queue_submit");
            let swapchains = [sc.handle];
            let indices = [index];
            match self.swapchain_fn.queue_present(
                self.queue,
                &vk::PresentInfoKHR::default()
                    .wait_semaphores(&signal)
                    .swapchains(&swapchains)
                    .image_indices(&indices),
            ) {
                Ok(false) => {}
                Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.needs_resize = true,
                Err(e) => panic!("feri: queue_present: {e}"),
            }
            self.frame = (self.frame + 1) % FRAMES_IN_FLIGHT;
        }
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            self.destroy_swapchain();
            for m in std::mem::take(&mut self.meshes) {
                self.destroy_buffer(m.vertices);
                self.destroy_buffer(m.indices);
            }
            for t in std::mem::take(&mut self.textures) {
                self.destroy_image(t.image);
            }
            for b in std::mem::take(&mut self.sprite_buffers).into_iter().flatten() {
                self.device.unmap_memory(b.buffer.memory);
                self.destroy_buffer(b.buffer);
            }
            for f in &self.frames {
                self.device.destroy_semaphore(f.image_available, None);
                self.device.destroy_fence(f.in_flight, None);
            }
            self.device.destroy_command_pool(self.cmd_pool, None);
            for s in self.samplers {
                self.device.destroy_sampler(s, None);
            }
            self.device.destroy_pipeline(self.pipeline_2d, None);
            self.device.destroy_pipeline_layout(self.layout_2d, None);
            self.device.destroy_descriptor_pool(self.desc_pool, None);
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_pipeline_layout(self.pipeline_layout, None);
            self.device.destroy_descriptor_set_layout(self.set_layout, None);
            self.device.destroy_render_pass(self.render_pass, None);
            self.device.destroy_device(None);
            self.surface_fn.destroy_surface(self.surface, None);
            self.instance.destroy_instance(None);
        }
    }
}

fn create_render_pass(device: &ash::Device, format: vk::Format) -> Result<vk::RenderPass, String> {
    let attachments = [
        vk::AttachmentDescription::default()
            .format(format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::PRESENT_SRC_KHR),
        vk::AttachmentDescription::default()
            .format(DEPTH_FORMAT)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL),
    ];
    let color_ref = [vk::AttachmentReference { attachment: 0, layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL }];
    let depth_ref = vk::AttachmentReference { attachment: 1, layout: vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL };
    let subpass = [vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&color_ref)
        .depth_stencil_attachment(&depth_ref)];
    let stages = vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS;
    let dep = [vk::SubpassDependency::default()
        .src_subpass(vk::SUBPASS_EXTERNAL)
        .dst_subpass(0)
        .src_stage_mask(stages | vk::PipelineStageFlags::LATE_FRAGMENT_TESTS)
        .dst_stage_mask(stages)
        .src_access_mask(vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE)
        .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE)];
    unsafe {
        device
            .create_render_pass(
                &vk::RenderPassCreateInfo::default().attachments(&attachments).subpasses(&subpass).dependencies(&dep),
                None,
            )
            .map_err(|e| e.to_string())
    }
}

fn shader(device: &ash::Device, spv: &[u8]) -> Result<vk::ShaderModule, String> {
    let words: Vec<u32> = spv.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
    unsafe {
        device
            .create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None)
            .map_err(|e| e.to_string())
    }
}

/// Reinterpret plain-old-data as bytes for upload.
fn as_bytes<T: Copy>(v: &[T]) -> &[u8] {
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast::<u8>(), std::mem::size_of_val(v)) }
}

fn create_pipeline(device: &ash::Device, pass: vk::RenderPass, layout: vk::PipelineLayout) -> Result<vk::Pipeline, String> {
    let attrs = [
        attr(0, vk::Format::R32G32B32_SFLOAT, 0),
        attr(1, vk::Format::R32G32B32_SFLOAT, 12),
        attr(2, vk::Format::R32G32_SFLOAT, 24),
        attr(3, vk::Format::R32G32B32_SFLOAT, 32),
    ];
    build_pipeline(device, pass, layout, VERT_SPV, FRAG_SPV, std::mem::size_of::<Vertex>(), &attrs, false)
}

/// Screen-space sprites: alpha blended, no depth test or write.
fn create_pipeline_2d(device: &ash::Device, pass: vk::RenderPass, layout: vk::PipelineLayout) -> Result<vk::Pipeline, String> {
    let attrs = [
        attr(0, vk::Format::R32G32_SFLOAT, 0),
        attr(1, vk::Format::R32G32_SFLOAT, 8),
        attr(2, vk::Format::R32G32B32A32_SFLOAT, 16),
    ];
    build_pipeline(device, pass, layout, SPRITE_VERT_SPV, SPRITE_FRAG_SPV, std::mem::size_of::<Vertex2D>(), &attrs, true)
}

fn attr(location: u32, format: vk::Format, offset: u32) -> vk::VertexInputAttributeDescription {
    vk::VertexInputAttributeDescription { location, binding: 0, format, offset }
}

#[allow(clippy::too_many_arguments)]
fn build_pipeline(
    device: &ash::Device,
    pass: vk::RenderPass,
    layout: vk::PipelineLayout,
    vert: &[u8],
    frag: &[u8],
    stride: usize,
    attrs: &[vk::VertexInputAttributeDescription],
    overlay: bool,
) -> Result<vk::Pipeline, String> {
    let vs = shader(device, vert)?;
    let fs = shader(device, frag)?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(vs).name(c"main"),
        vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(fs).name(c"main"),
    ];
    let binding = [vk::VertexInputBindingDescription {
        binding: 0,
        stride: stride as u32,
        input_rate: vk::VertexInputRate::VERTEX,
    }];
    let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
        .vertex_binding_descriptions(&binding)
        .vertex_attribute_descriptions(attrs);
    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let viewport = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    // No culling: keeps imported assets visible whatever their winding.
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .cull_mode(vk::CullModeFlags::NONE)
        .line_width(1.0);
    let multisample =
        vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(!overlay)
        .depth_write_enable(!overlay)
        .depth_compare_op(vk::CompareOp::LESS);
    let blend_att = [vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(vk::ColorComponentFlags::RGBA)
        .blend_enable(overlay)
        .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
        .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .color_blend_op(vk::BlendOp::ADD)
        .src_alpha_blend_factor(vk::BlendFactor::ONE)
        .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
        .alpha_blend_op(vk::BlendOp::ADD)];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend_att);
    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);
    let info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_input)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(pass);
    let result = unsafe { device.create_graphics_pipelines(vk::PipelineCache::null(), &[info], None) };
    unsafe {
        device.destroy_shader_module(vs, None);
        device.destroy_shader_module(fs, None);
    }
    result.map(|p| p[0]).map_err(|(_, e)| e.to_string())
}
