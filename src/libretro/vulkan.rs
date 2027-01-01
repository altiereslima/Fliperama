//! Renderização Vulkan para núcleos que exigem Vulkan (ares_n64).
//!
//! Modo "headless": não há swapchain. O núcleo desenha na sua imagem e chama
//! `set_image`; no fim do quadro copiamos essa imagem para um buffer visível
//! pela CPU e enviamos à textura OpenGL — assim o caminho de apresentação, os
//! filtros e o menu são os mesmos de todos os outros sistemas.

use ash::vk::{self, Handle};
use std::ffi::{c_void, CStr};
use std::os::raw::{c_char, c_int, c_uint};

const IFACE_VULKAN: c_int = 0;
const IFACE_VERSION: c_uint = 5;
const NEGOTIATION_VERSION: c_uint = 2;
const SYNC_SLOTS: usize = 2;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RetroVulkanImage {
    pub image_view: vk::ImageView,
    pub image_layout: vk::ImageLayout,
    pub create_info: vk::ImageViewCreateInfo<'static>,
}

pub struct VideoFrame<'a> {
    pub rgba: &'a [u8],
    pub width: u32,
    pub height: u32,
    pub source: crate::gfx::FrameSource,
}

fn component(swizzle: vk::ComponentSwizzle, index: usize) -> (&'static str, usize) {
    match swizzle {
        vk::ComponentSwizzle::R => ("r", 0),
        vk::ComponentSwizzle::G => ("g", 1),
        vk::ComponentSwizzle::B => ("b", 2),
        vk::ComponentSwizzle::A => ("a", 3),
        vk::ComponentSwizzle::ZERO => ("zero", 4),
        vk::ComponentSwizzle::ONE => ("one", 5),
        _ => ("identity", index),
    }
}

#[repr(C)]
#[derive(Default)]
struct RetroVulkanContext {
    gpu: vk::PhysicalDevice,
    device: vk::Device,
    queue: vk::Queue,
    queue_family_index: u32,
    presentation_queue: vk::Queue,
    presentation_queue_family_index: u32,
}

type InstanceWrapper = unsafe extern "C" fn(*mut c_void, *const vk::InstanceCreateInfo<'static>) -> vk::Instance;
type DeviceWrapper = unsafe extern "C" fn(vk::PhysicalDevice, *mut c_void, *const vk::DeviceCreateInfo<'static>) -> vk::Device;

#[repr(C)]
struct NegotiationVulkan {
    interface_type: c_int,
    interface_version: c_uint,
    get_application_info: Option<unsafe extern "C" fn() -> *const vk::ApplicationInfo<'static>>,
    create_device: Option<
        unsafe extern "C" fn(
            *mut RetroVulkanContext,
            vk::Instance,
            vk::PhysicalDevice,
            vk::SurfaceKHR,
            vk::PFN_vkGetInstanceProcAddr,
            *const *const c_char,
            c_uint,
            *const *const c_char,
            c_uint,
            *const vk::PhysicalDeviceFeatures,
        ) -> bool,
    >,
    destroy_device: Option<unsafe extern "C" fn()>,
    create_instance: Option<unsafe extern "C" fn(vk::PFN_vkGetInstanceProcAddr, *const vk::ApplicationInfo<'static>, InstanceWrapper, *mut c_void) -> vk::Instance>,
    create_device2: Option<
        unsafe extern "C" fn(*mut RetroVulkanContext, vk::Instance, vk::PhysicalDevice, vk::SurfaceKHR, vk::PFN_vkGetInstanceProcAddr, DeviceWrapper, *mut c_void) -> bool,
    >,
}

#[repr(C)]
struct HwRenderInterfaceVulkan {
    interface_type: c_int,
    interface_version: c_uint,
    handle: *mut c_void,
    instance: vk::Instance,
    gpu: vk::PhysicalDevice,
    device: vk::Device,
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    queue: vk::Queue,
    queue_index: c_uint,
    set_image: unsafe extern "C" fn(*mut c_void, *const RetroVulkanImage, u32, *const vk::Semaphore, u32),
    get_sync_index: unsafe extern "C" fn(*mut c_void) -> u32,
    get_sync_index_mask: unsafe extern "C" fn(*mut c_void) -> u32,
    set_command_buffers: unsafe extern "C" fn(*mut c_void, u32, *const vk::CommandBuffer),
    wait_sync_index: unsafe extern "C" fn(*mut c_void),
    lock_queue: unsafe extern "C" fn(*mut c_void),
    unlock_queue: unsafe extern "C" fn(*mut c_void),
    set_signal_semaphore: unsafe extern "C" fn(*mut c_void, vk::Semaphore),
}

static mut NEGOTIATION: *const NegotiationVulkan = std::ptr::null();

pub unsafe fn set_negotiation(data: *mut c_void) {
    NEGOTIATION = data as *const NegotiationVulkan;
}

pub unsafe fn negotiation_support(data: *mut c_void) -> bool {
    #[repr(C)]
    struct Q {
        t: c_int,
        v: c_uint,
    }
    let q = &mut *(data as *mut Q);
    q.v = if q.t == IFACE_VULKAN { NEGOTIATION_VERSION } else { 0 };
    true
}

struct Slot {
    fence: vk::Fence,
    cmd: vk::CommandBuffer,
    buf: vk::Buffer,
    mem: vk::DeviceMemory,
    ptr: *mut u8,
    size: u64,
    submitted: bool,
}

pub struct VulkanHw {
    _entry: ash::Entry,
    instance: ash::Instance,
    device: ash::Device,
    gpu: vk::PhysicalDevice,
    queue: vk::Queue,
    qfamily: u32,
    pool: vk::CommandPool,
    slots: Vec<Slot>,
    index: usize,
    iface: HwRenderInterfaceVulkan,
    image: Option<RetroVulkanImage>,
    waits: Vec<vk::Semaphore>,
    src_family: u32,
    core_cmds: Vec<vk::CommandBuffer>,
    signal: vk::Semaphore,
    lock: parking_lot::Mutex<()>,
    owns_device: bool,
    staging: Vec<u8>,
    unsupported_format: Option<vk::Format>,
    mem_props: vk::PhysicalDeviceMemoryProperties,
}

static mut ENTRY_FOR_WRAPPER: Option<ash::Entry> = None;

unsafe extern "C" fn instance_wrapper(_opaque: *mut c_void, info: *const vk::InstanceCreateInfo<'static>) -> vk::Instance {
    #[allow(static_mut_refs)]
    let Some(entry) = ENTRY_FOR_WRAPPER.as_ref() else { return vk::Instance::null() };
    match entry.create_instance(&*info, None) {
        Ok(i) => i.handle(),
        Err(e) => {
            log::error!("vkCreateInstance falhou: {e:?}");
            vk::Instance::null()
        }
    }
}

static mut INSTANCE_FOR_WRAPPER: Option<ash::Instance> = None;

unsafe extern "C" fn device_wrapper(gpu: vk::PhysicalDevice, _opaque: *mut c_void, info: *const vk::DeviceCreateInfo<'static>) -> vk::Device {
    #[allow(static_mut_refs)]
    let Some(inst) = INSTANCE_FOR_WRAPPER.as_ref() else { return vk::Device::null() };
    match inst.create_device(gpu, &*info, None) {
        Ok(d) => d.handle(),
        Err(e) => {
            log::error!("vkCreateDevice falhou: {e:?}");
            vk::Device::null()
        }
    }
}

// --- callbacks da interface ---
unsafe fn me(h: *mut c_void) -> &'static mut VulkanHw {
    &mut *(h as *mut VulkanHw)
}
unsafe extern "C" fn cb_set_image(h: *mut c_void, img: *const RetroVulkanImage, n: u32, sems: *const vk::Semaphore, src_family: u32) {
    let s = me(h);
    s.waits.clear();
    if img.is_null() {
        s.image = None;
        return;
    }
    let mut i = *img;
    i.create_info.p_next = std::ptr::null();
    s.image = Some(i);
    s.src_family = src_family;
    if n > 0 && !sems.is_null() {
        s.waits.extend_from_slice(std::slice::from_raw_parts(sems, n as usize));
    }
}
unsafe extern "C" fn cb_get_sync_index(h: *mut c_void) -> u32 {
    me(h).index as u32
}
unsafe extern "C" fn cb_get_sync_index_mask(_h: *mut c_void) -> u32 {
    (1 << SYNC_SLOTS) - 1
}
unsafe extern "C" fn cb_set_command_buffers(h: *mut c_void, n: u32, cmds: *const vk::CommandBuffer) {
    let s = me(h);
    s.core_cmds.clear();
    if n > 0 && !cmds.is_null() {
        s.core_cmds.extend_from_slice(std::slice::from_raw_parts(cmds, n as usize));
    }
}
unsafe extern "C" fn cb_wait_sync_index(h: *mut c_void) {
    let s = me(h);
    let i = s.index;
    s.wait_slot(i);
}
unsafe extern "C" fn cb_lock_queue(h: *mut c_void) {
    std::mem::forget(me(h).lock.lock());
}
unsafe extern "C" fn cb_unlock_queue(h: *mut c_void) {
    me(h).lock.force_unlock();
}
unsafe extern "C" fn cb_set_signal_semaphore(h: *mut c_void, sem: vk::Semaphore) {
    me(h).signal = sem;
}

impl VulkanHw {
    pub fn create(max_w: u32, max_h: u32) -> anyhow::Result<Box<VulkanHw>> {
        unsafe {
            let entry = ash::Entry::load()?;
            ENTRY_FOR_WRAPPER = Some(entry.clone());
            let neg = if NEGOTIATION.is_null() { None } else { Some(&*NEGOTIATION) };
            let mut app = vk::ApplicationInfo::default()
                .application_name(c"Fliperama")
                .engine_name(c"Fliperama")
                .api_version(vk::API_VERSION_1_1);
            if let Some(n) = neg {
                if let Some(f) = n.get_application_info {
                    let p = f();
                    if !p.is_null() {
                        app = *p;
                        if app.api_version < vk::API_VERSION_1_1 {
                            app.api_version = vk::API_VERSION_1_1;
                        }
                    }
                }
            }
            let gipa = entry.static_fn().get_instance_proc_addr;
            // Instância (o núcleo pode querer criá-la: negociação v2)
            let mut instance_handle = vk::Instance::null();
            if let Some(n) = neg {
                if n.interface_version >= 2 {
                    if let Some(ci) = n.create_instance {
                        instance_handle = ci(gipa, &app, instance_wrapper, std::ptr::null_mut());
                    }
                }
            }
            let instance = if instance_handle != vk::Instance::null() {
                ash::Instance::load(entry.static_fn(), instance_handle)
            } else {
                entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app), None)?
            };
            INSTANCE_FOR_WRAPPER = Some(instance.clone());
            // GPU: prefere dedicada
            let gpus = instance.enumerate_physical_devices()?;
            let mut gpu = *gpus.first().ok_or_else(|| anyhow::anyhow!(crate::i18n::tr("nenhuma GPU Vulkan").to_owned()))?;
            for g in &gpus {
                if instance.get_physical_device_properties(*g).device_type == vk::PhysicalDeviceType::DISCRETE_GPU {
                    gpu = *g;
                    break;
                }
            }
            let families = instance.get_physical_device_queue_family_properties(gpu);
            let mut qfamily = families.iter().position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS)).unwrap_or(0) as u32;
            // Dispositivo
            let mut ctx = RetroVulkanContext::default();
            let mut created_by_core = false;
            if let Some(n) = neg {
                let ok = if n.interface_version >= 2 && n.create_device2.is_some() {
                    (n.create_device2.unwrap())(&mut ctx, instance.handle(), gpu, vk::SurfaceKHR::null(), gipa, device_wrapper, std::ptr::null_mut())
                } else if let Some(cd) = n.create_device {
                    let feats = vk::PhysicalDeviceFeatures::default();
                    cd(&mut ctx, instance.handle(), gpu, vk::SurfaceKHR::null(), gipa, std::ptr::null(), 0, std::ptr::null(), 0, &feats)
                } else {
                    false
                };
                if ok && ctx.device != vk::Device::null() && ctx.queue != vk::Queue::null() {
                    created_by_core = true;
                    gpu = ctx.gpu;
                    qfamily = ctx.queue_family_index;
                } else {
                    log::warn!("negociação Vulkan do núcleo falhou, criando dispositivo padrão");
                }
            }
            let device = if created_by_core {
                ash::Device::load(instance.fp_v1_0(), ctx.device)
            } else {
                let prio = [1.0f32];
                let qi = [vk::DeviceQueueCreateInfo::default().queue_family_index(qfamily).queue_priorities(&prio)];
                instance.create_device(gpu, &vk::DeviceCreateInfo::default().queue_create_infos(&qi), None)?
            };
            let queue = if created_by_core { ctx.queue } else { device.get_device_queue(qfamily, 0) };
            let props = instance.get_physical_device_properties(gpu);
            log::info!(
                "Vulkan: {} (dispositivo criado pelo {})",
                CStr::from_ptr(props.device_name.as_ptr()).to_string_lossy(),
                if created_by_core { "núcleo" } else { "frontend" }
            );
            let pool = device.create_command_pool(
                &vk::CommandPoolCreateInfo::default().queue_family_index(qfamily).flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )?;
            let mem_props = instance.get_physical_device_memory_properties(gpu);
            let gdpa = instance.fp_v1_0().get_device_proc_addr;
            let mut hw = Box::new(VulkanHw {
                _entry: entry,
                instance,
                device,
                gpu,
                queue,
                qfamily,
                pool,
                slots: Vec::new(),
                index: 0,
                iface: HwRenderInterfaceVulkan {
                    interface_type: IFACE_VULKAN,
                    interface_version: IFACE_VERSION,
                    handle: std::ptr::null_mut(),
                    instance: vk::Instance::null(),
                    gpu,
                    device: vk::Device::null(),
                    get_device_proc_addr: gdpa,
                    get_instance_proc_addr: gipa,
                    queue,
                    queue_index: qfamily,
                    set_image: cb_set_image,
                    get_sync_index: cb_get_sync_index,
                    get_sync_index_mask: cb_get_sync_index_mask,
                    set_command_buffers: cb_set_command_buffers,
                    wait_sync_index: cb_wait_sync_index,
                    lock_queue: cb_lock_queue,
                    unlock_queue: cb_unlock_queue,
                    set_signal_semaphore: cb_set_signal_semaphore,
                },
                image: None,
                waits: Vec::new(),
                src_family: vk::QUEUE_FAMILY_IGNORED,
                core_cmds: Vec::new(),
                signal: vk::Semaphore::null(),
                lock: parking_lot::Mutex::new(()),
                owns_device: true,
                staging: Vec::new(),
                unsupported_format: None,
                mem_props,
            });
            hw.iface.handle = &mut *hw as *mut VulkanHw as *mut c_void;
            hw.iface.instance = hw.instance.handle();
            hw.iface.device = hw.device.handle();
            hw.alloc_slots((max_w.max(640) as u64) * (max_h.max(480) as u64) * 4)?;
            Ok(hw)
        }
    }

    unsafe fn alloc_slots(&mut self, size: u64) -> anyhow::Result<()> {
        let cmds = self.device.allocate_command_buffers(
            &vk::CommandBufferAllocateInfo::default().command_pool(self.pool).level(vk::CommandBufferLevel::PRIMARY).command_buffer_count(SYNC_SLOTS as u32),
        )?;
        for cmd in cmds {
            let fence = self.device.create_fence(&vk::FenceCreateInfo::default(), None)?;
            let (buf, mem, ptr) = self.make_buffer(size)?;
            self.slots.push(Slot { fence, cmd, buf, mem, ptr, size, submitted: false });
        }
        Ok(())
    }

    unsafe fn make_buffer(&self, size: u64) -> anyhow::Result<(vk::Buffer, vk::DeviceMemory, *mut u8)> {
        let buf = self.device.create_buffer(&vk::BufferCreateInfo::default().size(size).usage(vk::BufferUsageFlags::TRANSFER_DST), None)?;
        let req = self.device.get_buffer_memory_requirements(buf);
        let want = vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT;
        let mut ti = None;
        // prefere memória em cache (leitura rápida pela CPU)
        for pass in 0..2 {
            for i in 0..self.mem_props.memory_type_count {
                let t = self.mem_props.memory_types[i as usize];
                let ok = req.memory_type_bits & (1 << i) != 0 && t.property_flags.contains(want);
                let cached = t.property_flags.contains(vk::MemoryPropertyFlags::HOST_CACHED);
                if ok && (pass == 1 || cached) {
                    ti = Some(i);
                    break;
                }
            }
            if ti.is_some() {
                break;
            }
        }
        let ti = ti.ok_or_else(|| anyhow::anyhow!("sem memória host-visible"))?;
        let mem = self.device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(ti), None)?;
        self.device.bind_buffer_memory(buf, mem, 0)?;
        let ptr = self.device.map_memory(mem, 0, size, vk::MemoryMapFlags::empty())? as *mut u8;
        Ok((buf, mem, ptr))
    }

    pub fn interface_ptr(&mut self) -> *const c_void {
        &self.iface as *const HwRenderInterfaceVulkan as *const c_void
    }

    unsafe fn wait_slot(&mut self, i: usize) {
        let s = &mut self.slots[i];
        if s.submitted {
            let _ = self.device.wait_for_fences(&[s.fence], true, 2_000_000_000);
            let _ = self.device.reset_fences(&[s.fence]);
            s.submitted = false;
        }
    }

    /// Antes de `retro_run`: avança o índice de sincronização.
    pub fn begin_frame(&mut self) {
        unsafe {
            self.index = (self.index + 1) % SYNC_SLOTS;
            let i = self.index;
            self.wait_slot(i);
            self.core_cmds.clear();
            self.signal = vk::Semaphore::null();
        }
    }

    /// Chamado no video_refresh com HW_FRAME_BUFFER_VALID: copia a imagem do
    /// núcleo para a CPU e devolve RGBA.
    pub fn read_frame(&mut self, w: u32, h: u32) -> Option<VideoFrame<'_>> {
        unsafe {
            let img = self.image?;
            let image = img.create_info.image;
            if image == vk::Image::null() || w == 0 || h == 0 {
                return None;
            }
            let format = img.create_info.format;
            let (format_name, bgra) = match format {
                vk::Format::R8G8B8A8_UNORM => ("VK_FORMAT_R8G8B8A8_UNORM", false),
                vk::Format::R8G8B8A8_SRGB => ("VK_FORMAT_R8G8B8A8_SRGB", false),
                vk::Format::B8G8R8A8_UNORM => ("VK_FORMAT_B8G8R8A8_UNORM", true),
                vk::Format::B8G8R8A8_SRGB => ("VK_FORMAT_B8G8R8A8_SRGB", true),
                vk::Format::A8B8G8R8_UNORM_PACK32 => ("VK_FORMAT_A8B8G8R8_UNORM_PACK32", false),
                vk::Format::A8B8G8R8_SRGB_PACK32 => ("VK_FORMAT_A8B8G8R8_SRGB_PACK32", false),
                _ => {
                    if self.unsupported_format != Some(format) {
                        log::warn!("formato de vídeo Vulkan não suportado: {format:?}");
                        self.unsupported_format = Some(format);
                    }
                    return None;
                }
            };
            let pitch = (w as usize).checked_mul(4)?;
            let n = pitch.checked_mul(h as usize)?;
            if n > isize::MAX as usize {
                return None;
            }
            let need = n as u64;
            let i = self.index;
            if need > self.slots[i].size {
                // realoca buffer da vaga
                self.device.device_wait_idle().ok();
                let (b, m, p) = self.make_buffer(need).ok()?;
                let s = &mut self.slots[i];
                self.device.destroy_buffer(s.buf, None);
                self.device.free_memory(s.mem, None);
                s.buf = b;
                s.mem = m;
                s.ptr = p;
                s.size = need;
            }
            let s = &self.slots[i];
            let d = &self.device;
            d.reset_command_buffer(s.cmd, vk::CommandBufferResetFlags::empty()).ok()?;
            d.begin_command_buffer(s.cmd, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)).ok()?;
            let mip_level = img.create_info.subresource_range.base_mip_level;
            let array_layer = img.create_info.subresource_range.base_array_layer;
            let range = vk::ImageSubresourceRange::default().aspect_mask(vk::ImageAspectFlags::COLOR)
                .base_mip_level(mip_level).level_count(1).base_array_layer(array_layer).layer_count(1);
            let (src_q, dst_q) = if self.src_family != vk::QUEUE_FAMILY_IGNORED && self.src_family != self.qfamily {
                (self.src_family, self.qfamily)
            } else {
                (vk::QUEUE_FAMILY_IGNORED, vk::QUEUE_FAMILY_IGNORED)
            };
            let to_src = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_WRITE)
                .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
                .old_layout(img.image_layout)
                .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .src_queue_family_index(src_q)
                .dst_queue_family_index(dst_q)
                .image(image)
                .subresource_range(range);
            d.cmd_pipeline_barrier(s.cmd, vk::PipelineStageFlags::ALL_COMMANDS, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &[to_src]);
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers::default().aspect_mask(vk::ImageAspectFlags::COLOR)
                    .mip_level(mip_level).base_array_layer(array_layer).layer_count(1))
                .image_extent(vk::Extent3D { width: w, height: h, depth: 1 });
            d.cmd_copy_image_to_buffer(s.cmd, image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, s.buf, &[region]);
            let back = vk::ImageMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_READ)
                .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE | vk::AccessFlags::SHADER_READ)
                .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                .new_layout(img.image_layout)
                .src_queue_family_index(dst_q)
                .dst_queue_family_index(src_q)
                .image(image)
                .subresource_range(range);
            d.cmd_pipeline_barrier(s.cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::ALL_COMMANDS, vk::DependencyFlags::empty(), &[], &[], &[back]);
            let buf_barrier = vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(s.buf)
                .size(vk::WHOLE_SIZE);
            d.cmd_pipeline_barrier(s.cmd, vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[], &[buf_barrier], &[]);
            d.end_command_buffer(s.cmd).ok()?;
            let mut cmds = self.core_cmds.clone();
            cmds.push(s.cmd);
            let stages = vec![vk::PipelineStageFlags::ALL_COMMANDS; self.waits.len()];
            let signals: Vec<vk::Semaphore> = if self.signal != vk::Semaphore::null() { vec![self.signal] } else { vec![] };
            let submit = vk::SubmitInfo::default().wait_semaphores(&self.waits).wait_dst_stage_mask(&stages).command_buffers(&cmds).signal_semaphores(&signals);
            {
                let _g = self.lock.lock();
                d.queue_submit(self.queue, &[submit], s.fence).ok()?;
            }
            let fence = s.fence;
            self.waits.clear();
            self.core_cmds.clear();
            self.signal = vk::Semaphore::null();
            d.wait_for_fences(&[fence], true, 2_000_000_000).ok()?;
            d.reset_fences(&[fence]).ok()?;
            self.slots[i].submitted = false;
            self.staging.resize(n, 0);
            std::ptr::copy_nonoverlapping(self.slots[i].ptr, self.staging.as_mut_ptr(), n);
            // A cópia lê os bytes da imagem. A ordem e os componentes da
            // view precisam ser aplicados antes do upload RGBA no OpenGL.
            let view = img.create_info.components;
            let mapping = [component(view.r, 0), component(view.g, 1), component(view.b, 2), component(view.a, 3)];
            let indices = mapping.map(|(_, index)| index);
            if bgra || indices != [0, 1, 2, 3] {
                for p in self.staging.chunks_exact_mut(4) {
                    let mut rgba = [p[0], p[1], p[2], p[3], 0, 255];
                    if bgra {
                        rgba.swap(0, 2);
                    }
                    p.copy_from_slice(&indices.map(|index| rgba[index]));
                }
            }
            Some(VideoFrame {
                rgba: &self.staging,
                width: w,
                height: h,
                source: crate::gfx::FrameSource::Vulkan {
                    pixel_format: format_name,
                    transfer_pitch_bytes: pitch,
                    mip_level,
                    array_layer,
                    components: mapping.map(|(name, _)| name),
                },
            })
        }
    }
}

impl Drop for VulkanHw {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            for s in self.slots.drain(..) {
                self.device.destroy_fence(s.fence, None);
                self.device.destroy_buffer(s.buf, None);
                self.device.free_memory(s.mem, None);
            }
            self.device.destroy_command_pool(self.pool, None);
            // Ordem igual à do RetroArch: o núcleo libera os recursos dele,
            // depois o frontend destrói o dispositivo e só então a instância.
            // (Destruir a instância com o dispositivo vivo é comportamento
            // indefinido e corrompia o driver da NVIDIA para o próximo núcleo.)
            if !NEGOTIATION.is_null() {
                if let Some(dd) = (*NEGOTIATION).destroy_device {
                    dd();
                }
            }
            let _ = self.device.device_wait_idle();
            self.device.destroy_device(None);
            self.instance.destroy_instance(None);
            NEGOTIATION = std::ptr::null();
            INSTANCE_FOR_WRAPPER = None;
            ENTRY_FOR_WRAPPER = None;
            let _ = self.gpu;
        }
    }
}
