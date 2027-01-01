//! Vulkan for native code, on the graphics card of this computer. The structures of Vulkan lie in memory the same way for ARM64 on a
//! phone and for x86-64 here, and the app's addresses are ours, so most calls go to the driver as they are: what the app gives and
//! what the driver writes back is not copied. SPIR-V, the language of its shaders, is the same everywhere too. What is changed on the way:
//! - Vulkan 1.1, as on a phone with Android 11, whatever the card can do; and only extensions that mean the same here and there
//! - allocators of the app are ARM64 code: the driver gets none, and allocates for itself
//! - windows: an `ANativeWindow` is no window of this computer. A swapchain is a few images of our own; what is presented is fetched
//!   from the card and goes into the window like the pictures of `ANativeWindow_lock` do
//!
//! Only if somebody asks for it (`--vulkan`), the processor does not have to draw, and this computer has a driver for Vulkan. Otherwise there is none,
//! as before, and apps that can do both take OpenGL ES.
use super::hle::*;
use super::proc::*;
use crate::gfx::paint::{Bmp, Fmt};
use crate::vm::*;
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;

#[path = "vktex.rs"]
mod tex;

// ---- results ----
const SUCCESS: i32 = 0;
const INCOMPLETE: i32 = 5;
const OUT_OF_HOST_MEMORY: i32 = -1;
const INITIALIZATION_FAILED: i32 = -3;
const LAYER_NOT_PRESENT: i32 = -6;
const EXTENSION_NOT_PRESENT: i32 = -7;
const INCOMPATIBLE_DRIVER: i32 = -9;
const SURFACE_LOST: i32 = -1_000_000_000;
const SUBOPTIMAL: i32 = 1_000_001_003;
fn res(r: i32) -> NRes { Ok(r as u32 as u64) }

/// 1.1, as Android 11 has it
const VERSION: u32 = 1 << 22 | 1 << 12;
const VERSION_PATCH: u32 = 0xfff;

// ---- the functions ----
/// What happens with a call: to the driver as it is (`A`: without the allocator at that place; `F`: so many floats after the first
/// argument), or something of our own
#[derive(Clone, Copy)]
enum K { P, A(u8), F(u8), S(HleFn), /* ours around that of the driver */ W(HleFn) }


/// Vulkan 1.0 and 1.1, the surface and swapchain of Android, and what the extensions in `DEVICE_EXT` and `INSTANCE_EXT` bring.
/// They are numbered in this order among the native functions.
const FNS: &[(&str, K)] = &[
    // ---- instance ----
    ("vkCreateInstance", K::S(create_instance)), ("vkDestroyInstance", K::S(destroy_instance)),
    ("vkEnumerateInstanceVersion", K::S(instance_version)), ("vkEnumerateInstanceExtensionProperties", K::S(instance_extensions)), ("vkEnumerateInstanceLayerProperties", K::S(no_layers0)),
    ("vkGetInstanceProcAddr", K::S(instance_proc)), ("vkGetDeviceProcAddr", K::S(device_proc)),
    ("vkEnumeratePhysicalDevices", K::P), ("vkEnumeratePhysicalDeviceGroups", K::P), ("vkEnumeratePhysicalDeviceGroupsKHR", K::P),
    ("vkGetPhysicalDeviceFeatures", K::W(tex::features)), ("vkGetPhysicalDeviceFeatures2", K::W(tex::features2)), ("vkGetPhysicalDeviceFeatures2KHR", K::W(tex::features2)),
    ("vkGetPhysicalDeviceProperties", K::S(properties)), ("vkGetPhysicalDeviceProperties2", K::S(properties2)), ("vkGetPhysicalDeviceProperties2KHR", K::S(properties2)),
    ("vkGetPhysicalDeviceFormatProperties", K::W(tex::format_properties)), ("vkGetPhysicalDeviceFormatProperties2", K::W(tex::format_properties)), ("vkGetPhysicalDeviceFormatProperties2KHR", K::W(tex::format_properties)),
    ("vkGetPhysicalDeviceImageFormatProperties", K::W(tex::format_properties)), ("vkGetPhysicalDeviceImageFormatProperties2", K::W(tex::image_format_properties2)), ("vkGetPhysicalDeviceImageFormatProperties2KHR", K::W(tex::image_format_properties2)),
    ("vkGetPhysicalDeviceQueueFamilyProperties", K::P), ("vkGetPhysicalDeviceQueueFamilyProperties2", K::P), ("vkGetPhysicalDeviceQueueFamilyProperties2KHR", K::P),
    ("vkGetPhysicalDeviceMemoryProperties", K::P), ("vkGetPhysicalDeviceMemoryProperties2", K::P), ("vkGetPhysicalDeviceMemoryProperties2KHR", K::P),
    ("vkGetPhysicalDeviceSparseImageFormatProperties", K::P), ("vkGetPhysicalDeviceSparseImageFormatProperties2", K::P), ("vkGetPhysicalDeviceSparseImageFormatProperties2KHR", K::P),
    ("vkGetPhysicalDeviceExternalBufferProperties", K::P), ("vkGetPhysicalDeviceExternalBufferPropertiesKHR", K::P),
    ("vkGetPhysicalDeviceExternalFenceProperties", K::P), ("vkGetPhysicalDeviceExternalFencePropertiesKHR", K::P),
    ("vkGetPhysicalDeviceExternalSemaphoreProperties", K::P), ("vkGetPhysicalDeviceExternalSemaphorePropertiesKHR", K::P),
    ("vkCreateDevice", K::S(create_device)), ("vkDestroyDevice", K::S(destroy_device)),
    ("vkEnumerateDeviceExtensionProperties", K::S(device_extensions)), ("vkEnumerateDeviceLayerProperties", K::S(no_layers1)),
    // ---- surface ----
    ("vkCreateAndroidSurfaceKHR", K::S(create_surface)), ("vkDestroySurfaceKHR", K::S(destroy_surface)),
    ("vkGetPhysicalDeviceSurfaceSupportKHR", K::S(surface_support)), ("vkGetPhysicalDeviceSurfaceCapabilitiesKHR", K::S(surface_caps)),
    ("vkGetPhysicalDeviceSurfaceFormatsKHR", K::S(surface_formats)), ("vkGetPhysicalDeviceSurfacePresentModesKHR", K::S(surface_modes)),
    ("vkGetPhysicalDevicePresentRectanglesKHR", K::S(present_rects)),
    // ---- swapchain ----
    ("vkCreateSwapchainKHR", K::S(create_chain)), ("vkDestroySwapchainKHR", K::S(destroy_chain)), ("vkGetSwapchainImagesKHR", K::S(chain_images)),
    ("vkAcquireNextImageKHR", K::S(acquire)), ("vkAcquireNextImage2KHR", K::S(acquire2)), ("vkQueuePresentKHR", K::S(present)),
    ("vkGetDeviceGroupPresentCapabilitiesKHR", K::S(group_caps)), ("vkGetDeviceGroupSurfacePresentModesKHR", K::S(group_modes)),
    // ---- device ----
    ("vkGetDeviceQueue", K::S(device_queue)), ("vkGetDeviceQueue2", K::S(device_queue2)),
    ("vkQueueSubmit", K::W(tex::submit)), ("vkQueueWaitIdle", K::P), ("vkDeviceWaitIdle", K::P), ("vkQueueBindSparse", K::P),
    ("vkAllocateMemory", K::A(2)), ("vkFreeMemory", K::W(tex::free)), ("vkMapMemory", K::W(tex::map)), ("vkUnmapMemory", K::W(tex::unmap)),
    ("vkFlushMappedMemoryRanges", K::P), ("vkInvalidateMappedMemoryRanges", K::P), ("vkGetDeviceMemoryCommitment", K::P),
    ("vkBindBufferMemory", K::W(tex::bind)), ("vkBindImageMemory", K::P), ("vkBindBufferMemory2", K::W(tex::bind2)), ("vkBindImageMemory2", K::P), ("vkBindBufferMemory2KHR", K::W(tex::bind2)), ("vkBindImageMemory2KHR", K::P),
    ("vkGetBufferMemoryRequirements", K::P), ("vkGetImageMemoryRequirements", K::P), ("vkGetImageSparseMemoryRequirements", K::P),
    ("vkGetBufferMemoryRequirements2", K::P), ("vkGetImageMemoryRequirements2", K::P), ("vkGetImageSparseMemoryRequirements2", K::P),
    ("vkGetBufferMemoryRequirements2KHR", K::P), ("vkGetImageMemoryRequirements2KHR", K::P), ("vkGetImageSparseMemoryRequirements2KHR", K::P),
    ("vkGetDeviceGroupPeerMemoryFeatures", K::P), ("vkGetDeviceGroupPeerMemoryFeaturesKHR", K::P),
    ("vkCreateFence", K::A(2)), ("vkDestroyFence", K::A(2)), ("vkResetFences", K::P), ("vkGetFenceStatus", K::P), ("vkWaitForFences", K::P),
    ("vkCreateSemaphore", K::A(2)), ("vkDestroySemaphore", K::A(2)),
    ("vkGetSemaphoreCounterValueKHR", K::P), ("vkWaitSemaphoresKHR", K::P), ("vkSignalSemaphoreKHR", K::P),
    ("vkCreateEvent", K::A(2)), ("vkDestroyEvent", K::A(2)), ("vkGetEventStatus", K::P), ("vkSetEvent", K::P), ("vkResetEvent", K::P),
    ("vkCreateQueryPool", K::A(2)), ("vkDestroyQueryPool", K::A(2)), ("vkGetQueryPoolResults", K::P), ("vkResetQueryPoolEXT", K::P),
    ("vkCreateBuffer", K::A(2)), ("vkDestroyBuffer", K::W(tex::destroy_buffer)), ("vkCreateBufferView", K::A(2)), ("vkDestroyBufferView", K::A(2)),
    ("vkGetBufferDeviceAddressKHR", K::P), ("vkGetBufferOpaqueCaptureAddressKHR", K::P), ("vkGetDeviceMemoryOpaqueCaptureAddressKHR", K::P),
    ("vkCreateImage", K::W(tex::create_image)), ("vkDestroyImage", K::W(tex::destroy_image)), ("vkGetImageSubresourceLayout", K::P), ("vkCreateImageView", K::W(tex::create_view)), ("vkDestroyImageView", K::A(2)),
    ("vkCreateShaderModule", K::A(2)), ("vkDestroyShaderModule", K::A(2)),
    ("vkCreatePipelineCache", K::A(2)), ("vkDestroyPipelineCache", K::A(2)), ("vkGetPipelineCacheData", K::P), ("vkMergePipelineCaches", K::P),
    ("vkCreateGraphicsPipelines", K::A(4)), ("vkCreateComputePipelines", K::A(4)), ("vkDestroyPipeline", K::A(2)),
    ("vkCreatePipelineLayout", K::A(2)), ("vkDestroyPipelineLayout", K::A(2)), ("vkCreateSampler", K::A(2)), ("vkDestroySampler", K::A(2)),
    ("vkCreateSamplerYcbcrConversion", K::A(2)), ("vkDestroySamplerYcbcrConversion", K::A(2)), ("vkCreateSamplerYcbcrConversionKHR", K::A(2)), ("vkDestroySamplerYcbcrConversionKHR", K::A(2)),
    ("vkCreateDescriptorSetLayout", K::A(2)), ("vkDestroyDescriptorSetLayout", K::A(2)), ("vkGetDescriptorSetLayoutSupport", K::P), ("vkGetDescriptorSetLayoutSupportKHR", K::P),
    ("vkCreateDescriptorPool", K::A(2)), ("vkDestroyDescriptorPool", K::A(2)), ("vkResetDescriptorPool", K::P),
    ("vkAllocateDescriptorSets", K::P), ("vkFreeDescriptorSets", K::P), ("vkUpdateDescriptorSets", K::P),
    ("vkCreateDescriptorUpdateTemplate", K::A(2)), ("vkDestroyDescriptorUpdateTemplate", K::A(2)), ("vkUpdateDescriptorSetWithTemplate", K::P),
    ("vkCreateDescriptorUpdateTemplateKHR", K::A(2)), ("vkDestroyDescriptorUpdateTemplateKHR", K::A(2)), ("vkUpdateDescriptorSetWithTemplateKHR", K::P),
    ("vkCreateFramebuffer", K::A(2)), ("vkDestroyFramebuffer", K::A(2)),
    ("vkCreateRenderPass", K::A(2)), ("vkCreateRenderPass2KHR", K::A(2)), ("vkDestroyRenderPass", K::A(2)), ("vkGetRenderAreaGranularity", K::P),
    ("vkCreateCommandPool", K::A(2)), ("vkDestroyCommandPool", K::W(tex::destroy_pool)), ("vkResetCommandPool", K::W(tex::reset_pool)), ("vkTrimCommandPool", K::P), ("vkTrimCommandPoolKHR", K::P),
    ("vkAllocateCommandBuffers", K::W(tex::allocate_cmds)), ("vkFreeCommandBuffers", K::W(tex::free_cmds)),
    ("vkBeginCommandBuffer", K::W(tex::begin_cmd)), ("vkEndCommandBuffer", K::P), ("vkResetCommandBuffer", K::W(tex::begin_cmd)),
    // ---- commands ----
    ("vkCmdBindPipeline", K::P), ("vkCmdSetViewport", K::P), ("vkCmdSetScissor", K::P), ("vkCmdSetLineWidth", K::F(1)), ("vkCmdSetDepthBias", K::F(3)),
    ("vkCmdSetBlendConstants", K::P), ("vkCmdSetDepthBounds", K::F(2)), ("vkCmdSetStencilCompareMask", K::P), ("vkCmdSetStencilWriteMask", K::P), ("vkCmdSetStencilReference", K::P),
    ("vkCmdBindDescriptorSets", K::P), ("vkCmdBindIndexBuffer", K::P), ("vkCmdBindVertexBuffers", K::P),
    ("vkCmdDraw", K::P), ("vkCmdDrawIndexed", K::P), ("vkCmdDrawIndirect", K::P), ("vkCmdDrawIndexedIndirect", K::P),
    ("vkCmdDrawIndirectCountKHR", K::P), ("vkCmdDrawIndexedIndirectCountKHR", K::P),
    ("vkCmdDispatch", K::P), ("vkCmdDispatchIndirect", K::P), ("vkCmdDispatchBase", K::P), ("vkCmdDispatchBaseKHR", K::P), ("vkCmdSetDeviceMask", K::P), ("vkCmdSetDeviceMaskKHR", K::P),
    ("vkCmdCopyBuffer", K::P), ("vkCmdCopyImage", K::P), ("vkCmdBlitImage", K::P), ("vkCmdCopyBufferToImage", K::W(tex::copy_to_image)), ("vkCmdCopyImageToBuffer", K::P),
    ("vkCmdUpdateBuffer", K::P), ("vkCmdFillBuffer", K::P), ("vkCmdClearColorImage", K::P), ("vkCmdClearDepthStencilImage", K::P), ("vkCmdClearAttachments", K::P), ("vkCmdResolveImage", K::P),
    ("vkCmdSetEvent", K::P), ("vkCmdResetEvent", K::P), ("vkCmdWaitEvents", K::P), ("vkCmdPipelineBarrier", K::P),
    ("vkCmdBeginQuery", K::P), ("vkCmdEndQuery", K::P), ("vkCmdResetQueryPool", K::P), ("vkCmdWriteTimestamp", K::P), ("vkCmdCopyQueryPoolResults", K::P),
    ("vkCmdPushConstants", K::P), ("vkCmdBeginRenderPass", K::P), ("vkCmdNextSubpass", K::P), ("vkCmdEndRenderPass", K::P), ("vkCmdExecuteCommands", K::W(tex::execute)),
    ("vkCmdBeginRenderPass2KHR", K::P), ("vkCmdNextSubpass2KHR", K::P), ("vkCmdEndRenderPass2KHR", K::P),
    ("vkCmdPushDescriptorSetKHR", K::P), ("vkCmdPushDescriptorSetWithTemplateKHR", K::P),
    ("vkCmdSetCullModeEXT", K::P), ("vkCmdSetFrontFaceEXT", K::P), ("vkCmdSetPrimitiveTopologyEXT", K::P), ("vkCmdSetViewportWithCountEXT", K::P), ("vkCmdSetScissorWithCountEXT", K::P),
    ("vkCmdBindVertexBuffers2EXT", K::P), ("vkCmdSetDepthTestEnableEXT", K::P), ("vkCmdSetDepthWriteEnableEXT", K::P), ("vkCmdSetDepthCompareOpEXT", K::P),
    ("vkCmdSetDepthBoundsTestEnableEXT", K::P), ("vkCmdSetStencilTestEnableEXT", K::P), ("vkCmdSetStencilOpEXT", K::P),
];

/// Extensions of the instance that are the same here; the surface of Android is ours
const INSTANCE_EXT: &[&str] = &["VK_KHR_get_physical_device_properties2", "VK_KHR_external_memory_capabilities", "VK_KHR_external_semaphore_capabilities", "VK_KHR_external_fence_capabilities", "VK_KHR_device_group_creation"];
const OUR_INSTANCE_EXT: &[(&str, u32)] = &[("VK_KHR_surface", 25), ("VK_KHR_android_surface", 6)];
/// Extensions of devices that need nothing of this computer, no handles of its system and no window. The swapchain is ours, but the
/// card has to know it too, for the layout that presented images are in. Not timeline semaphores: a thread that waits for one holds the
/// device, and the one that would signal it could not run.
const DEVICE_EXT: &[&str] = &[
    "VK_KHR_swapchain", "VK_KHR_maintenance1", "VK_KHR_maintenance2", "VK_KHR_maintenance3", "VK_KHR_dedicated_allocation", "VK_KHR_get_memory_requirements2",
    "VK_KHR_bind_memory2", "VK_KHR_descriptor_update_template", "VK_KHR_sampler_mirror_clamp_to_edge", "VK_KHR_storage_buffer_storage_class", "VK_KHR_16bit_storage",
    "VK_KHR_8bit_storage", "VK_KHR_shader_float16_int8", "VK_KHR_multiview", "VK_KHR_variable_pointers", "VK_KHR_shader_draw_parameters", "VK_KHR_relaxed_block_layout",
    "VK_KHR_image_format_list", "VK_KHR_create_renderpass2", "VK_KHR_depth_stencil_resolve", "VK_KHR_driver_properties", "VK_KHR_shader_float_controls",
    "VK_KHR_spirv_1_4", "VK_KHR_imageless_framebuffer", "VK_KHR_uniform_buffer_standard_layout", "VK_KHR_separate_depth_stencil_layouts",
    "VK_KHR_shader_subgroup_extended_types", "VK_KHR_draw_indirect_count", "VK_KHR_push_descriptor", "VK_KHR_sampler_ycbcr_conversion", "VK_KHR_shader_atomic_int64",
    "VK_KHR_vulkan_memory_model", "VK_KHR_buffer_device_address", "VK_KHR_shader_non_semantic_info", "VK_KHR_shader_terminate_invocation", "VK_KHR_device_group",
    "VK_EXT_descriptor_indexing", "VK_EXT_scalar_block_layout", "VK_EXT_host_query_reset", "VK_EXT_sampler_filter_minmax", "VK_EXT_vertex_attribute_divisor",
    "VK_EXT_depth_clip_enable", "VK_EXT_index_type_uint8", "VK_EXT_subgroup_size_control", "VK_EXT_shader_demote_to_helper_invocation", "VK_EXT_texel_buffer_alignment",
    "VK_EXT_custom_border_color", "VK_EXT_robustness2", "VK_EXT_extended_dynamic_state", "VK_EXT_4444_formats", "VK_EXT_shader_viewport_index_layer",
    "VK_EXT_separate_stencil_usage", "VK_EXT_memory_budget", "VK_EXT_memory_priority", "VK_EXT_shader_subgroup_ballot", "VK_EXT_shader_subgroup_vote",
];

// ---- the driver ----
type H12 = unsafe extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64, u64) -> u64;
/// A function of the driver with up to 12 numbers or addresses; more than it takes does no harm on x86-64
fn h(f: usize, a: &[u64]) -> u64 {
    let mut x = [0u64; 12];
    x[..a.len()].copy_from_slice(a);
    unsafe { std::mem::transmute::<usize, H12>(f)(x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7], x[8], x[9], x[10], x[11]) }
}

struct Dev { inst: u64, phys: u64, /* the queue that signals what an acquired image waits for, and its family */ queue: u64, family: u32 }
/// A structure that the driver reads, aligned as its pointers and 64-bit numbers want
#[repr(C, align(8))]
struct S8<const N: usize>([u32; N]);
impl<const N: usize> S8<N> { fn p(&self) -> u64 { self.0.as_ptr() as u64 } }
/// Two halves of a 64-bit handle, for `S8`
fn lo(x: u64) -> u32 { x as u32 }
fn hi(x: u64) -> u32 { (x >> 32) as u32 }
struct Vk {
    /// vkGetInstanceProcAddr of the loader of this computer
    gipa: usize,
    /// The instance through which functions are found, and what was found: 0 not looked for yet, 1 there is none
    inst: u64,
    fns: Vec<usize>,
    own: HashMap<&'static CStr, usize>,
    devs: HashMap<u64, Dev>,
    /// Which device and which family a queue belongs to
    queues: HashMap<u64, (u64, u32)>,
    /// Which functions have been said to be missing
    said: Vec<bool>,
}
static mut VK: Option<Box<Vk>> = None;
static mut TRIED: bool = false;
#[allow(static_mut_refs)]
fn st() -> Option<&'static mut Vk> { unsafe { VK.as_deref_mut() } }
/// Has somebody asked for Vulkan (`--vulkan`)? Not by itself in games: cards of computers seldom know the compressed textures of phones
/// (ETC2, ASTC). Of these only ASTC is decoded here (vktex.rs).
static ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn allow(on: bool) { ON.store(on, std::sync::atomic::Ordering::Relaxed); }
/// Is there Vulkan? Asked the first time when an app wants it: there has to be a driver behind the loader, with a card.
#[allow(static_mut_refs)]
fn ready(vm: &mut Vm) -> Option<&'static mut Vk> {
    unsafe {
        if !TRIED {
            TRIED = true;
            if !ON.load(std::sync::atomic::Ordering::Relaxed) { return None; }
            if crate::gl::host::cpu_only() { vm.log(4, "vulkan", "none: the processor draws"); return None; }
            match vm.host.vulkan() {
                Ok(gipa) if gipa != 0 => {
                    let v = Vk { gipa, inst: 0, fns: vec![0; FNS.len()], own: HashMap::new(), devs: HashMap::new(), queues: HashMap::new(), said: vec![false; FNS.len()] };
                    match cards(&v) { 0 => vm.log(4, "vulkan", "none: the loader is there, but no card with a driver for it"), n => { vm.log(4, "vulkan", &format!("{n} graphics card(s) with a driver for it")); VK = Some(Box::new(v)); } }
                }
                Ok(_) => {}
                Err(e) => vm.log(4, "vulkan", &format!("none: {e}")),
            }
        }
        VK.as_deref_mut()
    }
}
/// How many cards an instance of the driver finds
fn cards(v: &Vk) -> u32 {
    let create = v.global(c"vkCreateInstance");
    if create == 0 { return 0; }
    let app: [u64; 6] = [0, 0, 0, 0, 0, (VERSION as u64) << 32];
    let info: [u64; 8] = [1, 0, 0, app.as_ptr() as u64, 0, 0, 0, 0];
    let mut i = 0u64;
    if h(create, &[info.as_ptr() as u64, 0, &mut i as *mut u64 as u64]) as i32 != SUCCESS || i == 0 { return 0; }
    let (list, destroy) = (h(v.gipa, &[i, c"vkEnumeratePhysicalDevices".as_ptr() as u64]) as usize, h(v.gipa, &[i, c"vkDestroyInstance".as_ptr() as u64]) as usize);
    let mut n = 0u32;
    if list != 0 && h(list, &[i, &mut n as *mut u32 as u64, 0]) as i32 != SUCCESS { n = 0; }
    if destroy != 0 { h(destroy, &[i, 0]); }
    n
}
impl Vk {
    fn global(&self, n: &CStr) -> usize { h(self.gipa, &[0, n.as_ptr() as u64]) as usize }
    /// A function that we call ourselves
    fn f(&mut self, n: &'static CStr) -> usize {
        if let Some(p) = self.own.get(n) { return *p; }
        let p = h(self.gipa, &[self.inst, n.as_ptr() as u64]) as usize;
        if p != 0 { self.own.insert(n, p); }
        p
    }
    fn call(&mut self, n: &'static CStr, a: &[u64]) -> u64 { let f = self.f(n); if f == 0 { return INITIALIZATION_FAILED as u32 as u64; } h(f, a) }
    /// A function of the table, for any instance and device: the loader dispatches by the handle
    fn at(&mut self, k: usize) -> usize {
        if self.fns[k] == 0 {
            let n = std::ffi::CString::new(FNS[k].0).unwrap();
            let mut p = h(self.gipa, &[self.inst, n.as_ptr() as u64]) as usize;
            if p == 0 {
                let gdpa = self.f(c"vkGetDeviceProcAddr");
                if let (Some(d), true) = (self.devs.keys().next().copied(), gdpa != 0) { p = h(gdpa, &[d, n.as_ptr() as u64]) as usize; }
            }
            self.fns[k] = if p == 0 { 1 } else { p };
        }
        if self.fns[k] == 1 { 0 } else { self.fns[k] }
    }
    fn forget(&mut self) { self.fns.iter_mut().for_each(|f| *f = 0); self.own.clear(); }
}

/// Which function of the table is it? The number is in the instruction that led here.
fn which(c: &Ctx) -> usize {
    static BASE: std::sync::OnceLock<u16> = std::sync::OnceLock::new();
    let base = *BASE.get_or_init(|| id(FNS[0].0).unwrap());
    let n = (unsafe { *((c.cpu.pc - 4) as usize as *const u32) } >> 5 & 0xffff) as u16;
    (n - base) as usize
}
/// Arguments as ARM64 passes them: eight in registers, the rest on the stack, eight bytes each
fn args(c: &Ctx) -> [u64; 12] {
    let mut a = [0u64; 12];
    a[..8].copy_from_slice(&c.cpu.x[..8]);
    for i in 0..4 { a[8 + i] = r64(c.cpu.sp + i as u64 * 8); }
    a
}
/// A call that goes to the driver as it is
fn pass(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let k = which(c);
    let Some(v) = st() else { return Ok(0) };
    let f = v.at(k);
    if f == 0 {
        if !v.said[k] { v.said[k] = true; vm.log(5, "vulkan", &format!("{}: the driver does not have it", FNS[k].0)); }
        return res(INITIALIZATION_FAILED);
    }
    let mut a = args(c);
    Ok(match FNS[k].1 {
        K::A(i) => { a[i as usize] = 0; h(f, &a) }
        K::F(n) => unsafe {
            let x = |i: usize| f32::from_bits(c.cpu.v[i][0] as u32);
            match n {
                1 => std::mem::transmute::<usize, unsafe extern "C" fn(u64, f32)>(f)(a[0], x(0)),
                2 => std::mem::transmute::<usize, unsafe extern "C" fn(u64, f32, f32)>(f)(a[0], x(0), x(1)),
                _ => std::mem::transmute::<usize, unsafe extern "C" fn(u64, f32, f32, f32)>(f)(a[0], x(0), x(1), x(2)),
            }
            0
        },
        _ => h(f, &a),
    })
}

pub fn functions(r: &mut dyn Table) {
    for (n, k) in FNS { r.f(n, match k { K::S(f) | K::W(f) => *f, _ => pass }); }
}

// ---- lists ----
/// The usual way to give a list: how many there are if there is no place for them, else as many as fit
fn give<T: Copy>(count: u64, to: u64, items: &[T], put: impl Fn(u64, T)) -> NRes {
    if count == 0 { return res(INITIALIZATION_FAILED); }
    if to == 0 { w32(count, items.len() as u32); return res(SUCCESS); }
    let n = (r32(count) as usize).min(items.len());
    for (i, x) in items[..n].iter().enumerate() { put(to + (i * size_of::<T>().max(1)) as u64, *x); }
    w32(count, n as u32);
    res(if n < items.len() { INCOMPLETE } else { SUCCESS })
}
/// VkExtensionProperties: a name of 256 bytes, and its version
fn give_ext(count: u64, to: u64, l: &[(String, u32)]) -> NRes {
    if count == 0 { return res(INITIALIZATION_FAILED); }
    if to == 0 { w32(count, l.len() as u32); return res(SUCCESS); }
    let n = (r32(count) as usize).min(l.len());
    for (i, (name, v)) in l[..n].iter().enumerate() {
        let p = to + i as u64 * 260;
        let b = unsafe { std::slice::from_raw_parts_mut(p as usize as *mut u8, 256) };
        b.fill(0);
        let k = name.len().min(255);
        b[..k].copy_from_slice(&name.as_bytes()[..k]);
        w32(p + 256, *v);
    }
    w32(count, n as u32);
    res(if n < l.len() { INCOMPLETE } else { SUCCESS })
}
/// What the driver lists, by name: of the instance (`phys` 0) or of a device
fn host_ext(v: &mut Vk, phys: u64) -> Vec<(String, u32)> {
    let f = if phys == 0 { v.global(c"vkEnumerateInstanceExtensionProperties") } else { v.f(c"vkEnumerateDeviceExtensionProperties") };
    if f == 0 { return vec![]; }
    let a = |p: u64, q: u64| if phys == 0 { h(f, &[0, p, q]) } else { h(f, &[phys, 0, p, q]) };
    let mut n = 0u32;
    if a(&mut n as *mut u32 as u64, 0) as i32 != SUCCESS { return vec![]; }
    let mut b = vec![0u8; n as usize * 260];
    if (a(&mut n as *mut u32 as u64, b.as_mut_ptr() as u64) as i32) < 0 { return vec![]; }
    b.chunks_exact(260).take(n as usize).map(|e| (CStr::from_bytes_until_nul(&e[..256]).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(), u32::from_le_bytes(e[256..260].try_into().unwrap()))).collect()
}
fn instance_list(v: &mut Vk) -> Vec<(String, u32)> {
    let mut l: Vec<(String, u32)> = host_ext(v, 0).into_iter().filter(|(n, _)| INSTANCE_EXT.contains(&n.as_str())).collect();
    l.extend(OUR_INSTANCE_EXT.iter().map(|(n, s)| (n.to_string(), *s)));
    l
}
fn device_list(v: &mut Vk, phys: u64) -> Vec<(String, u32)> { host_ext(v, phys).into_iter().filter(|(n, _)| DEVICE_EXT.contains(&n.as_str())).collect() }
/// Names out of an array of C strings
fn names(p: u64, n: u32) -> Vec<String> { (0..n as u64).map(|i| unsafe { cstr(r64(p + i * 8)) }).collect() }

// ---- instance ----
fn instance_version(_: &mut Vm, c: &mut Ctx) -> NRes { w32(c.cpu.x[0], VERSION); res(SUCCESS) }
fn no_layers0(_: &mut Vm, c: &mut Ctx) -> NRes { w32(c.cpu.x[0], 0); res(SUCCESS) }
fn no_layers1(_: &mut Vm, c: &mut Ctx) -> NRes { w32(c.cpu.x[1], 0); res(SUCCESS) }
fn instance_extensions(vm: &mut Vm, c: &mut Ctx) -> NRes {
    if c.cpu.x[0] != 0 { return res(LAYER_NOT_PRESENT); }
    let l = match ready(vm) { Some(v) => instance_list(v), None => vec![] };
    give_ext(c.cpu.x[1], c.cpu.x[2], &l)
}
fn create_instance(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(v) = ready(vm) else { return res(INCOMPATIBLE_DRIVER) };
    let (ci, out) = (c.cpu.x[0], c.cpu.x[2]);
    if ci == 0 || out == 0 { return res(INITIALIZATION_FAILED); }
    // VkInstanceCreateInfo: sType, pNext, flags, pApplicationInfo, layers (count, names), extensions (count, names)
    let wanted = names(r64(ci + 56), r32(ci + 48));
    let ours = instance_list(v);
    if let Some(n) = wanted.iter().find(|n| !ours.iter().any(|(o, _)| o == *n)) { vm.log(5, "vulkan", &format!("vkCreateInstance: no {n}")); return res(EXTENSION_NOT_PRESENT); }
    if r32(ci + 32) > 0 { vm.log(4, "vulkan", "vkCreateInstance: layers of the app are left out"); }
    // to the driver: what is the same here, and the surface that swapchains need
    let host = host_ext(v, 0);
    let mut l: Vec<std::ffi::CString> = wanted.iter().filter(|n| INSTANCE_EXT.contains(&n.as_str())).map(|n| std::ffi::CString::new(n.as_str()).unwrap()).collect();
    if host.iter().any(|(n, _)| n == "VK_KHR_surface") { l.push(c"VK_KHR_surface".into()); }
    let ptrs: Vec<u64> = l.iter().map(|s| s.as_ptr() as u64).collect();
    // VkApplicationInfo: what the app is called stays, the version is 1.1
    let mut app = [0u64; 6];
    let a = r64(ci + 24);
    if a != 0 { unsafe { std::ptr::copy_nonoverlapping(a as usize as *const u8, app.as_mut_ptr() as *mut u8, 48); } }
    app[0] = 0;
    app[1] = 0;
    app[5] = app[5] & 0xffff_ffff | (VERSION as u64) << 32;
    let mut info = [0u64; 8];
    info[0] = 1; // VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, and no flags
    info[3] = app.as_ptr() as u64;
    info[6] = ptrs.len() as u64;
    info[7] = ptrs.as_ptr() as u64;
    let f = v.global(c"vkCreateInstance");
    if f == 0 { return res(INCOMPATIBLE_DRIVER); }
    let r = h(f, &[info.as_ptr() as u64, 0, out]) as i32;
    if r != SUCCESS { vm.log(5, "vulkan", &format!("vkCreateInstance: the driver says {r}")); return res(r); }
    if v.inst == 0 { v.inst = r64(out); v.forget(); }
    vm.log(4, "vulkan", "an instance");
    res(SUCCESS)
}
fn destroy_instance(_: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(v) = st() else { return Ok(0) };
    let i = c.cpu.x[0];
    if i == 0 { return Ok(0); }
    let f = h(v.gipa, &[i, c"vkDestroyInstance".as_ptr() as u64]) as usize;
    if f != 0 { h(f, &[i, 0]); }
    v.devs.retain(|_, d| d.inst != i);
    if v.inst == i { v.inst = 0; v.forget(); }
    Ok(0)
}
/// Before there is an instance, only what makes one has an address
fn instance_proc(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let n = unsafe { cstr(c.cpu.x[1]) };
    let global = n == "vkCreateInstance" || n.starts_with("vkEnumerateInstance") || n == "vkGetInstanceProcAddr";
    if c.cpu.x[0] == 0 && !global { return Ok(0); }
    if c.cpu.x[0] != 0 && st().is_none() { return Ok(0); }
    proc(vm, &n, c.cpu.x[0], false)
}
fn device_proc(vm: &mut Vm, c: &mut Ctx) -> NRes { if st().is_none() { return Ok(0); } let n = unsafe { cstr(c.cpu.x[1]) }; proc(vm, &n, c.cpu.x[0], true) }
/// Apps learn from a null whether there is a function. Ours are there when their extension is offered; what goes to the driver only
/// if it has it for this instance or device, with the extensions that were asked for.
fn proc(vm: &mut Vm, n: &str, handle: u64, device: bool) -> NRes {
    let Some(k) = FNS.iter().position(|(f, _)| *f == n) else { return Ok(0) };
    if handle != 0 && !matches!(FNS[k].1, K::S(_)) {
        let Some(v) = st() else { return Ok(0) };
        let name = std::ffi::CString::new(n).unwrap();
        let get = if device { v.f(c"vkGetDeviceProcAddr") } else { v.gipa };
        if get == 0 || h(get, &[handle, name.as_ptr() as u64]) == 0 { return Ok(0); }
    }
    Ok(super::gl::address(vm, n))
}
/// What the card can do, but as a device with Vulkan 1.1
fn cap(p: u64) { if p != 0 { let v = r32(p); if v > VERSION | VERSION_PATCH { w32(p, VERSION | v & VERSION_PATCH); } } }
fn properties(vm: &mut Vm, c: &mut Ctx) -> NRes { pass(vm, c)?; cap(c.cpu.x[1]); Ok(0) }
fn properties2(vm: &mut Vm, c: &mut Ctx) -> NRes { pass(vm, c)?; if c.cpu.x[1] != 0 { cap(c.cpu.x[1] + 16); } Ok(0) }

// ---- device ----
fn device_extensions(vm: &mut Vm, c: &mut Ctx) -> NRes {
    if c.cpu.x[1] != 0 { return res(LAYER_NOT_PRESENT); }
    let l = match st() { Some(v) => device_list(v, c.cpu.x[0]), None => vec![] };
    let _ = vm;
    give_ext(c.cpu.x[2], c.cpu.x[3], &l)
}
fn create_device(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(v) = st() else { return res(INITIALIZATION_FAILED) };
    let (phys, ci, out) = (c.cpu.x[0], c.cpu.x[1], c.cpu.x[3]);
    if ci == 0 || out == 0 { return res(INITIALIZATION_FAILED); }
    // VkDeviceCreateInfo: sType, pNext, flags, queues (count, infos), layers (count, names), extensions (count, names), pEnabledFeatures
    let wanted = names(r64(ci + 56), r32(ci + 48));
    let there = device_list(v, phys);
    if let Some(n) = wanted.iter().find(|n| !there.iter().any(|(o, _)| o == *n)) { vm.log(5, "vulkan", &format!("vkCreateDevice: no {n}")); return res(EXTENSION_NOT_PRESENT); }
    let mut info = [0u64; 9];
    unsafe { std::ptr::copy_nonoverlapping(ci as usize as *const u8, info.as_mut_ptr() as *mut u8, 72); }
    (info[4], info[5]) = (0, 0);
    let mut features = [0u32; 55];
    let hidden = tex::hide(phys, &mut info, &mut features);
    let r = h(v.f(c"vkCreateDevice"), &[phys, info.as_ptr() as u64, 0, out]) as i32;
    for p in hidden { w32(p, 1); }
    if r != SUCCESS { vm.log(5, "vulkan", &format!("vkCreateDevice: the driver says {r}")); return res(r); }
    // the first family that the app wants queues of
    let family = if r32(ci + 20) > 0 { r32(r64(ci + 24) + 20) } else { 0 };
    let d = r64(out);
    v.devs.insert(d, Dev { inst: v.inst, phys, queue: 0, family });
    tex::device(d, phys);
    vm.log(4, "vulkan", &format!("a device, with {}", if wanted.is_empty() { "no extensions".into() } else { wanted.join(" ") }));
    res(SUCCESS)
}
fn destroy_device(_: &mut Vm, c: &mut Ctx) -> NRes {
    let d = c.cpu.x[0];
    tex::destroy_device(d);
    // (the allocator of the app is ARM64 code)
    if let Some(v) = st() { let f = v.f(c"vkDestroyDevice"); if f != 0 && d != 0 { h(f, &[d, 0]); } }
    if let Some(v) = st() { v.devs.remove(&d); v.queues.retain(|_, (x, _)| *x != d); }
    Ok(0)
}
fn device_queue(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let (d, family, out) = (c.cpu.x[0], c.cpu.x[1] as u32, c.cpu.x[3]);
    pass(vm, c)?;
    queue_is(d, family, r64(out));
    Ok(0)
}
fn device_queue2(vm: &mut Vm, c: &mut Ctx) -> NRes {
    // VkDeviceQueueInfo2: sType, pNext, flags, family, index
    let (d, family, out) = (c.cpu.x[0], r32(c.cpu.x[1] + 20), c.cpu.x[2]);
    pass(vm, c)?;
    queue_is(d, family, r64(out));
    Ok(0)
}
fn queue_is(d: u64, family: u32, q: u64) {
    let Some(v) = st() else { return };
    if q == 0 { return; }
    v.queues.insert(q, (d, family));
    if let Some(x) = v.devs.get_mut(&d) { if x.queue == 0 { (x.queue, x.family) = (q, family); } }
}
/// A queue of the device, for signals
fn signaller(v: &mut Vk, d: u64) -> u64 {
    let Some(x) = v.devs.get(&d) else { return 0 };
    if x.queue != 0 { return x.queue; }
    let mut q = 0u64;
    let f = x.family;
    v.call(c"vkGetDeviceQueue", &[d, f as u64, 0, &mut q as *mut u64 as u64]);
    if let Some(x) = v.devs.get_mut(&d) { x.queue = q; }
    q
}

// ---- surface ----
/// A surface is the window of Android that it is for
struct Surface { win: super::ndk::Held }
fn surface(p: u64) -> Option<&'static Surface> { if p == 0 { None } else { Some(unsafe { &*(p as usize as *const Surface) }) } }
fn create_surface(_: &mut Vm, c: &mut Ctx) -> NRes {
    // VkAndroidSurfaceCreateInfoKHR: sType, pNext, flags, window
    let (ci, out) = (c.cpu.x[1], c.cpu.x[3]);
    if ci == 0 || out == 0 || r64(ci + 24) == 0 { return res(SURFACE_LOST); }
    let s = Box::new(Surface { win: super::ndk::Held::new(r64(ci + 24)) });
    w64(out, Box::into_raw(s) as u64);
    res(SUCCESS)
}
fn destroy_surface(_: &mut Vm, c: &mut Ctx) -> NRes { let p = c.cpu.x[1]; if p != 0 { unsafe { drop(Box::from_raw(p as usize as *mut Surface)) } } Ok(0) }
fn size_of_window(s: &Surface) -> (u32, u32) { let (w, h) = super::ndk::window_size(s.win.get()); (w.max(1) as u32, h.max(1) as u32) }
/// Every queue can present: what it does for that is a copy
fn surface_support(_: &mut Vm, c: &mut Ctx) -> NRes { w32(c.cpu.x[3], 1); res(SUCCESS) }
/// What the images of a swapchain can be used for: transfers, sampling, storage, colour and input attachment
const USAGE: u32 = 0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x80;
fn surface_caps(_: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(s) = surface(c.cpu.x[1]) else { return res(SURFACE_LOST) };
    let (w, h) = size_of_window(s);
    // VkSurfaceCapabilitiesKHR: images (min, max), extent now, smallest, largest, layers, transforms (all, now), alpha, usage
    let p = c.cpu.x[2];
    for (i, x) in [2, 4, w, h, 1, 1, 8192, 8192, 1, 1, 1, 1 | 8, USAGE].into_iter().enumerate() { w32(p + i as u64 * 4, x); }
    res(SUCCESS)
}
/// RGBA, as the windows of Android have it, with and without sRGB
const FORMATS: [(u32, u32); 2] = [(37, 0), (43, 0)];
fn surface_formats(_: &mut Vm, c: &mut Ctx) -> NRes { give(c.cpu.x[2], c.cpu.x[3], &FORMATS, |p, (f, s)| { w32(p, f); w32(p + 4, s); }) }
/// FIFO, and MAILBOX, which is the same here: a picture is fetched as soon as it is presented
fn surface_modes(_: &mut Vm, c: &mut Ctx) -> NRes { give(c.cpu.x[2], c.cpu.x[3], &[2u32, 1], |p, m| w32(p, m)) }
fn present_rects(_: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(s) = surface(c.cpu.x[1]) else { return res(SURFACE_LOST) };
    let (w, h) = size_of_window(s);
    give(c.cpu.x[2], c.cpu.x[3], &[[0u32, 0, w, h]], |p, r| for (i, x) in r.into_iter().enumerate() { w32(p + i as u64 * 4, x); })
}
fn group_caps(_: &mut Vm, c: &mut Ctx) -> NRes {
    // VkDeviceGroupPresentCapabilitiesKHR: sType, pNext, presentMask[32], modes: one device, presenting what is its own
    let p = c.cpu.x[1];
    for i in 0..32 { w32(p + 16 + i * 4, (i == 0) as u32); }
    w32(p + 144, 1);
    res(SUCCESS)
}
fn group_modes(_: &mut Vm, c: &mut Ctx) -> NRes { w32(c.cpu.x[2], 1); res(SUCCESS) }

// ---- swapchain ----
/// Images on the card, and a buffer in memory that the processor can read, where a presented one is copied to. `cmds`: for each family
/// of queues that presented, a pool and for each image the commands that copy it.
struct Chain { dev: u64, win: super::ndk::Held, w: u32, h: u32, imgs: Vec<u64>, mems: Vec<u64>, buf: u64, bmem: u64, map: u64, fence: u64, cmds: Vec<(u32, u64, Vec<u64>)>, next: u32, /* when the next picture is due, and how often it waited for the window */ at: u64, tries: u32 }
/// VK_IMAGE_LAYOUT_PRESENT_SRC_KHR
const PRESENT_SRC: u32 = 1_000_001_002;
fn chain(p: u64) -> Option<&'static mut Chain> { if p == 0 { None } else { Some(unsafe { &mut *(p as usize as *mut Chain) }) } }

/// A kind of memory among those that `bits` allows that has all of `want`
fn kind(v: &mut Vk, phys: u64, bits: u32, want: &[u32]) -> Option<u32> {
    // VkPhysicalDeviceMemoryProperties: count, 32 types (flags, heap), count, 16 heaps
    let mut m = vec![0u32; 130];
    v.call(c"vkGetPhysicalDeviceMemoryProperties", &[phys, m.as_mut_ptr() as u64]);
    let n = m[0].min(32) as usize;
    want.iter().find_map(|w| (0..n).find(|i| bits >> i & 1 != 0 && m[1 + i * 2] & w == *w).map(|i| i as u32))
}
/// Memory of a kind for something that needs (size, alignment, which kinds)
fn memory(v: &mut Vk, d: u64, req: &[u64; 3], want: &[u32]) -> Option<u64> {
    let phys = v.devs.get(&d)?.phys;
    let k = kind(v, phys, req[2] as u32, want)?;
    let info: [u64; 4] = [5, 0, req[0], k as u64]; // VkMemoryAllocateInfo
    let mut m = 0u64;
    (v.call(c"vkAllocateMemory", &[d, info.as_ptr() as u64, 0, &mut m as *mut u64 as u64]) as i32 == SUCCESS).then_some(m)
}
fn free_chain(v: &mut Vk, s: &Chain) {
    let d = s.dev;
    for (_, pool, _) in &s.cmds { v.call(c"vkDestroyCommandPool", &[d, *pool, 0]); }
    if s.fence != 0 { v.call(c"vkDestroyFence", &[d, s.fence, 0]); }
    if s.buf != 0 { v.call(c"vkDestroyBuffer", &[d, s.buf, 0]); }
    if s.bmem != 0 { v.call(c"vkFreeMemory", &[d, s.bmem, 0]); }
    for i in &s.imgs { v.call(c"vkDestroyImage", &[d, *i, 0]); }
    for m in &s.mems { v.call(c"vkFreeMemory", &[d, *m, 0]); }
}
fn create_chain(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(v) = st() else { return res(INITIALIZATION_FAILED) };
    let (d, ci, out) = (c.cpu.x[0], c.cpu.x[1], c.cpu.x[3]);
    if ci == 0 || out == 0 { return res(INITIALIZATION_FAILED); }
    let Some(sf) = surface(r64(ci + 24)) else { return res(SURFACE_LOST) };
    // VkSwapchainCreateInfoKHR: sType, pNext, flags, surface, minImageCount, format, colour space, extent, layers, usage, sharing (mode,
    // count, families), transform, alpha, mode, clipped, the old one
    let (flags, count, format, w, hh, layers, usage) = (r32(ci + 16), r32(ci + 32).clamp(2, 4), r32(ci + 36), r32(ci + 44), r32(ci + 48), r32(ci + 52).max(1), r32(ci + 56));
    if w == 0 || hh == 0 { return res(INITIALIZATION_FAILED); }
    // the buffer that pictures come back through has four bytes for each pixel
    if format != 37 && format != 43 { vm.log(5, "vulkan", &format!("vkCreateSwapchainKHR: no format {format}")); return res(INITIALIZATION_FAILED); }
    if v.devs.get(&d).is_none() { return res(INITIALIZATION_FAILED); }
    // a list of formats in the chain stays with the images; MUTABLE_FORMAT is theirs as well
    let mut next = r64(ci + 8);
    let mut list = 0u64;
    while next != 0 { if r32(next) == 1_000_147_000 { list = next; } next = r64(next + 8); }
    // VkImageFormatListCreateInfo, without what follows it in the chain of the swapchain
    let mut formats = [0u64; 4];
    if list != 0 { unsafe { std::ptr::copy_nonoverlapping(list as usize as *const u8, formats.as_mut_ptr() as *mut u8, 32); } formats[1] = 0; list = formats.as_ptr() as u64; }
    let mutable = flags & 4 != 0;
    let mut s = Chain { dev: d, win: super::ndk::Held::new(sf.win.get()), w, h: hh, imgs: vec![], mems: vec![], buf: 0, bmem: 0, map: 0, fence: 0, cmds: vec![], next: 0, at: 0, tries: 0 };
    let fail = |vm: &mut Vm, v: &mut Vk, s: Chain, why: &str| { vm.log(5, "vulkan", &format!("vkCreateSwapchainKHR: no {why}")); free_chain(v, &s); res(OUT_OF_HOST_MEMORY) };
    let pqfi = r64(ci + 72);
    for _ in 0..count {
        // VkImageCreateInfo: 2D, one level, one sample, optimal tiling, and a transfer out of it besides what the app wants
        let i = S8::<22>([14, 0, if mutable { lo(list) } else { 0 }, if mutable { hi(list) } else { 0 }, if mutable { 8 } else { 0 }, 1, format, w, hh, 1, 1, layers, 1, 0, usage | 1, r32(ci + 60), r32(ci + 64), 0, lo(pqfi), hi(pqfi), 0, 0]);
        let mut img = 0u64;
        if v.call(c"vkCreateImage", &[d, i.p(), 0, &mut img as *mut u64 as u64]) as i32 != SUCCESS { return fail(vm, v, s, "image"); }
        s.imgs.push(img);
        let mut req = [0u64; 3];
        v.call(c"vkGetImageMemoryRequirements", &[d, img, req.as_mut_ptr() as u64]);
        let Some(m) = memory(v, d, &req, &[1, 0]) else { return fail(vm, v, s, "memory of an image") };
        s.mems.push(m);
        if v.call(c"vkBindImageMemory", &[d, img, m, 0]) as i32 != SUCCESS { return fail(vm, v, s, "memory of an image"); }
    }
    // the buffer that pictures come back through: VkBufferCreateInfo, for transfers to it
    let size = w as u64 * hh as u64 * 4;
    let b: [u64; 7] = [12, 0, 0, size, 2, 0, 0];
    if v.call(c"vkCreateBuffer", &[d, b.as_ptr() as u64, 0, &mut s.buf as *mut u64 as u64]) as i32 != SUCCESS { return fail(vm, v, s, "buffer"); }
    let mut req = [0u64; 3];
    v.call(c"vkGetBufferMemoryRequirements", &[d, s.buf, req.as_mut_ptr() as u64]);
    // visible to the processor and coherent, best also cached, since it is read
    let Some(m) = memory(v, d, &req, &[2 | 4 | 8, 2 | 4]) else { return fail(vm, v, s, "memory of the buffer") };
    s.bmem = m;
    if v.call(c"vkBindBufferMemory", &[d, s.buf, m, 0]) as i32 != SUCCESS { return fail(vm, v, s, "memory of the buffer"); }
    if v.call(c"vkMapMemory", &[d, m, 0, u64::MAX, 0, &mut s.map as *mut u64 as u64]) as i32 != SUCCESS { return fail(vm, v, s, "mapping"); }
    let f: [u64; 3] = [8, 0, 0];
    if v.call(c"vkCreateFence", &[d, f.as_ptr() as u64, 0, &mut s.fence as *mut u64 as u64]) as i32 != SUCCESS { return fail(vm, v, s, "fence"); }
    vm.log(4, "vulkan", &format!("a swapchain: {count} images of {w}x{hh}, format {format}"));
    w64(out, Box::into_raw(Box::new(s)) as u64);
    res(SUCCESS)
}
fn destroy_chain(_: &mut Vm, c: &mut Ctx) -> NRes {
    let (Some(v), p) = (st(), c.cpu.x[1]) else { return Ok(0) };
    if p == 0 { return Ok(0); }
    let s = unsafe { Box::from_raw(p as usize as *mut Chain) };
    free_chain(v, &s);
    Ok(0)
}
fn chain_images(_: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(s) = chain(c.cpu.x[1]) else { return res(INITIALIZATION_FAILED) };
    give(c.cpu.x[2], c.cpu.x[3], &s.imgs, |p, i| w64(p, i))
}
/// The images take turns, and each one is free when it is acquired: what was presented has been fetched already. Whatever waits for
/// it is signalled on a queue of the device.
fn take(s: &mut Chain, sem: u64, fence: u64, out: u64) -> NRes {
    let Some(v) = st() else { return res(INITIALIZATION_FAILED) };
    let i = s.next;
    s.next = (i + 1) % s.imgs.len() as u32;
    w32(out, i);
    if sem != 0 || fence != 0 {
        let q = signaller(v, s.dev);
        // VkSubmitInfo that only signals
        let sems = [sem];
        let mut info = [0u64; 9];
        info[0] = 4;
        info[7] = 1;
        info[8] = sems.as_ptr() as u64;
        let r = v.call(c"vkQueueSubmit", &[q, (sem != 0) as u64, if sem != 0 { info.as_ptr() as u64 } else { 0 }, fence]) as i32;
        if r != SUCCESS { return res(r); }
    }
    let (w, h) = { let (w, h) = super::ndk::window_size(s.win.get()); (w.max(1) as u32, h.max(1) as u32) };
    res(if (w, h) != (s.w, s.h) { SUBOPTIMAL } else { SUCCESS })
}
fn acquire(_: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(s) = chain(c.cpu.x[1]) else { return res(INITIALIZATION_FAILED) };
    take(s, c.cpu.x[3], c.cpu.x[4], c.cpu.x[5])
}
fn acquire2(_: &mut Vm, c: &mut Ctx) -> NRes {
    // VkAcquireNextImageInfoKHR: sType, pNext, swapchain, timeout, semaphore, fence, deviceMask
    let i = c.cpu.x[1];
    let Some(s) = chain(r64(i + 16)) else { return res(INITIALIZATION_FAILED) };
    take(s, r64(i + 32), r64(i + 40), c.cpu.x[2])
}
/// The commands that copy image `k` into the buffer, for a queue of `family`
fn copier(v: &mut Vk, s: &mut Chain, family: u32, k: usize) -> Option<u64> {
    let d = s.dev;
    if !s.cmds.iter().any(|(f, _, _)| *f == family) {
        let info: [u64; 3] = [39, 0, (family as u64) << 32];
        let mut pool = 0u64;
        if v.call(c"vkCreateCommandPool", &[d, info.as_ptr() as u64, 0, &mut pool as *mut u64 as u64]) as i32 != SUCCESS { return None; }
        let mut cbs = vec![0u64; s.imgs.len()];
        let a: [u64; 4] = [40, 0, pool, (s.imgs.len() as u64) << 32];
        if v.call(c"vkAllocateCommandBuffers", &[d, a.as_ptr() as u64, cbs.as_mut_ptr() as u64]) as i32 != SUCCESS { v.call(c"vkDestroyCommandPool", &[d, pool, 0]); return None; }
        for (i, cb) in cbs.iter().enumerate() {
            let begin: [u64; 4] = [42, 0, 0, 0];
            v.call(c"vkBeginCommandBuffer", &[*cb, begin.as_ptr() as u64]);
            // VkImageMemoryBarrier: from what was presented to what is read by a transfer
            let img = s.imgs[i];
            let bar = |src: u32, dst: u32, old: u32, new: u32| S8::<18>([45, 0, 0, 0, src, dst, old, new, !0, !0, lo(img), hi(img), 1, 0, 1, 0, 1, 0]);
            let to = bar(0x10000, 0x800, PRESENT_SRC, 6);
            v.call(c"vkCmdPipelineBarrier", &[*cb, 0x10000, 0x1000, 0, 0, 0, 0, 0, 1, to.p()]);
            // VkBufferImageCopy: all of the first layer, rows without gaps
            let region = S8::<14>([0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0, s.w, s.h, 1]);
            v.call(c"vkCmdCopyImageToBuffer", &[*cb, img, 6, s.buf, 1, region.p()]);
            // back to where it was, and the buffer to the processor: VkBufferMemoryBarrier
            let back = bar(0x800, 0, 6, PRESENT_SRC);
            let bb = S8::<14>([44, 0, 0, 0, 0x1000, 0x2000, !0, !0, lo(s.buf), hi(s.buf), 0, 0, !0, !0]);
            v.call(c"vkCmdPipelineBarrier", &[*cb, 0x1000, 0x2000 | 0x4000, 0, 0, 0, 1, bb.p(), 1, back.p()]);
            v.call(c"vkEndCommandBuffer", &[*cb]);
        }
        s.cmds.push((family, pool, cbs));
    }
    s.cmds.iter().find(|(f, _, _)| *f == family).map(|(_, _, l)| l[k])
}
fn present(vm: &mut Vm, c: &mut Ctx) -> NRes {
    let Some(v) = st() else { return res(INITIALIZATION_FAILED) };
    let (q, info) = (c.cpu.x[0], c.cpu.x[1]);
    // (VkPresentInfoKHR: sType, pNext, semaphores to wait for (count, list), swapchains (count, list), their images, results)
    // FIFO: a picture for each beat of the screen, as eglSwapBuffers has it. The thread sleeps until then, and comes here again
    if let Some(s) = (0..r32(info + 32) as u64).find_map(|k| chain(r64(r64(info + 40) + k * 8))) {
        let now = vm.host.now();
        let every = vm.ext.fw.pulse.every();
        let surf = super::ndk::window_surface(s.win.get());
        let late = { let w = surf.borrow(); match &w.line { Some(l) => l.full(now), None => w.st == 0 && w.dirty } };
        // a little later than the beat, so that the compositor comes first
        let until = if now < s.at { s.at + 300_000 } else if late && s.tries < 8 { now + 1_000_000 } else { 0 };
        if until > now && until - now < 4 * every { s.tries += (now >= s.at) as u32; vm.t().wake_at = until; return Err(Trap::Block(Wait::Sleep)); }
        s.tries = 0;
    }
    // VkPresentInfoKHR: sType, pNext, semaphores to wait for (count, list), swapchains (count, list), their images, results
    let (nw, waits, n, chains, idx, results) = (r32(info + 16), r64(info + 24), r32(info + 32), r64(info + 40), r64(info + 48), r64(info + 56));
    let mut all = SUCCESS;
    let stages = vec![0x10000u32; nw as usize];
    for k in 0..n as u64 {
        let Some(s) = chain(r64(chains + k * 8)) else { continue };
        let i = r32(idx + k * 4) as usize;
        let family = v.queues.get(&q).map(|x| x.1).or_else(|| v.devs.get(&s.dev).map(|x| x.family)).unwrap_or(0);
        let mut r = match copier(v, s, family, i.min(s.imgs.len() - 1)) {
            None => OUT_OF_HOST_MEMORY,
            Some(cb) => {
                // the semaphores are waited for once, by the first
                let cbs = [cb];
                let mut si = [0u64; 9];
                si[0] = 4;
                if k == 0 && nw > 0 { si[2] = nw as u64; si[3] = waits; si[4] = stages.as_ptr() as u64; }
                si[5] = 1;
                si[6] = cbs.as_ptr() as u64;
                let r = v.call(c"vkQueueSubmit", &[q, 1, si.as_ptr() as u64, s.fence]) as i32;
                if r == SUCCESS {
                    let fences = [s.fence];
                    v.call(c"vkWaitForFences", &[s.dev, 1, fences.as_ptr() as u64, 1, u64::MAX]);
                    v.call(c"vkResetFences", &[s.dev, 1, fences.as_ptr() as u64]);
                    show(vm, s);
                }
                r
            }
        };
        if r == SUCCESS { let (w, h) = super::ndk::window_size(s.win.get()); if (w.max(1) as u32, h.max(1) as u32) != (s.w, s.h) { r = SUBOPTIMAL; } }
        if results != 0 { w32(results + k * 4, r as u32); }
        if r < 0 || all == SUCCESS { all = r; }
    }
    let at = crate::fw::pulse::next(vm);
    for k in 0..n as u64 { if let Some(s) = chain(r64(chains + k * 8)) { s.at = at; } }
    res(all)
}
/// What the buffer holds goes into the window, without alpha: a window of a game is not seen through
fn show(vm: &mut Vm, s: &Chain) {
    let b = Bmp::new(s.w as i32, s.h as i32, Fmt::Rgba);
    {
        let mut px = b.px.borrow_mut();
        let n = px.len().min(s.w as usize * s.h as usize * 4);
        unsafe { std::ptr::copy_nonoverlapping(s.map as usize as *const u8, px.as_mut_ptr(), n); }
        for p in px.chunks_exact_mut(4) { p[3] = 255; }
    }
    b.opaque.set(true);
    let surf = super::ndk::window_surface(s.win.get());
    crate::fw::view::queue(vm, &surf, std::rc::Rc::new(b));
    crate::fw::view::at_once(vm, &surf);
}

/// For the package manager: is there Vulkan for this app, and which version (0: none). It says so as `android.hardware.vulkan.*`.
pub fn register(n: &mut Nats) {
    n.class("Ltinydroid/Pm;");
    n.n("vulkan", |vm, _| Ok(if ready(vm).is_some() { VERSION as u64 } else { 0 }));
}
