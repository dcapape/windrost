//! `vulkan-1.dll` of windrost. In Windows it finds the drivers of each graphics card and distributes
//! the work; here there is only one, lavapipe, the part of Mesa that draws with the CPU, and almost
//! everything goes directly to it. What changes is four things of its own that do not work well. The
//! first two are not offered to programs:
//!
//! - It shows windows of the formats that start with red with red and blue swapped. In Windows too.
//! - `VK_EXT_graphics_pipeline_library`: with it DXVK waits forever when drawing with Direct3D 9.
//! - It fails if a view reads as an input attachment an image that was not created for that. DXVK does
//!   it when a window only shows what has changed, so here all those drawn on are created for that.
//! - It never says that the window has another size, and vkd3d-proton waits for that to change that
//!   of its images.

#![no_std]
#![allow(non_snake_case, non_upper_case_globals)]
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

use alloc::vec;
use alloc::vec::Vec;
use core::arch::naked_asm;
use core::ffi::{CStr, c_char, c_void};
use core::mem::{offset_of, transmute};
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering::Relaxed};

mod windows;

comun::runtime!();

const SUCCESS: i32 = 0;
const INCOMPLETE: i32 = 5;
const INITIALIZATION_FAILED: i32 = -3;
const LAYER_NOT_PRESENT: i32 = -6;
const INCOMPATIBLE_DRIVER: i32 = -9;

/// The driver. It is searched for like any DLL: the one installed by `gestor` takes precedence.
const DRIVER: &CStr = c"vulkan_lvp.dll";
const HIDDEN_EXTENSION: &CStr = c"VK_EXT_graphics_pipeline_library";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
}

type Function = *mut c_void;
type Find = unsafe extern "system" fn(*mut c_void, *const c_char) -> Function;

/// `VkExtensionProperties`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Extension {
    name: [u8; 256],
    version: u32,
}

/// `VkSurfaceFormatKHR`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Format {
    format: u32,
    color_space: u32,
}

/// `VkSurfaceFormat2KHR`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Format2 {
    kind: u32,
    next: *mut c_void,
    format: Format,
}

/// The function with which the driver gives all the others.
fn driver() -> Option<Find> {
    static FOUND: AtomicPtr<c_void> = AtomicPtr::new(ptr::null_mut());
    let mut found = FOUND.load(Relaxed);
    if found.is_null() {
        // SAFETY: the texts end in a null. If two threads arrive at once, they find the same thing.
        found = unsafe {
            let library = LoadLibraryA(DRIVER.as_ptr());
            if library.is_null() {
                return None;
            }
            GetProcAddress(library, c"vk_icdGetInstanceProcAddr".as_ptr())
        };
        FOUND.store(found, Relaxed);
    }
    // SAFETY: that function has this form, and a null pointer is `None`.
    unsafe { transmute::<Function, Option<Find>>(found) }
}

/// A function of the driver, or null.
unsafe fn find(instance: *mut c_void, name: &CStr) -> Function {
    driver().map_or(ptr::null_mut(), |find| unsafe {
        find(instance, name.as_ptr())
    })
}

/// What the functions that lavapipe does not have, or that are used too early, do.
extern "system" fn missing() -> i32 {
    INITIALIZATION_FAILED
}

const MISSING: Function = missing as extern "system" fn() -> i32 as Function;

/// Functions that jump to those of the driver. It only gives them once there is an instance, but
/// they work for all of them: each one checks whose object it receives.
macro_rules! forwarded {
    ($($name:ident)*) => {
        #[repr(C)]
        struct Forwarded { $($name: AtomicPtr<c_void>,)* }

        static FORWARDED: Forwarded = Forwarded { $($name: AtomicPtr::new(MISSING),)* };

        $(
            #[unsafe(no_mangle)]
            #[unsafe(naked)]
            pub extern "system" fn $name() {
                naked_asm!(
                    "jmp qword ptr [rip + {table} + {offset}]",
                    table = sym FORWARDED,
                    offset = const offset_of!(Forwarded, $name),
                )
            }
        )*

        unsafe fn fill(instance: *mut c_void) {
            $( unsafe { keep(&FORWARDED.$name, instance, concat!(stringify!($name), "\0")) }; )*
        }
    };
}

/// An instance may lack the functions of an extension it has not requested: then the existing one
/// stays.
unsafe fn keep(place: &AtomicPtr<c_void>, instance: *mut c_void, name: &str) {
    let name = CStr::from_bytes_with_nul(name.as_bytes()).unwrap_or_default();
    let found = unsafe { find(instance, name) };
    if !found.is_null() {
        place.store(found, Relaxed);
    }
}

forwarded! {
    vkAllocateCommandBuffers
    vkAllocateDescriptorSets vkAllocateMemory vkBeginCommandBuffer vkBindBufferMemory
    vkBindBufferMemory2 vkBindImageMemory vkBindImageMemory2 vkCmdBeginQuery
    vkCmdBeginRenderPass vkCmdBeginRenderPass2 vkCmdBeginRendering vkCmdBindDescriptorSets
    vkCmdBindDescriptorSets2 vkCmdBindIndexBuffer vkCmdBindIndexBuffer2 vkCmdBindPipeline
    vkCmdBindVertexBuffers vkCmdBindVertexBuffers2 vkCmdBlitImage vkCmdBlitImage2
    vkCmdClearAttachments vkCmdClearColorImage vkCmdClearDepthStencilImage vkCmdCopyBuffer
    vkCmdCopyBuffer2 vkCmdCopyBufferToImage vkCmdCopyBufferToImage2 vkCmdCopyImage
    vkCmdCopyImage2 vkCmdCopyImageToBuffer vkCmdCopyImageToBuffer2 vkCmdCopyQueryPoolResults
    vkCmdDispatch vkCmdDispatchBase vkCmdDispatchIndirect vkCmdDraw vkCmdDrawIndexed
    vkCmdDrawIndexedIndirect vkCmdDrawIndexedIndirectCount vkCmdDrawIndirect
    vkCmdDrawIndirectCount vkCmdEndQuery vkCmdEndRenderPass vkCmdEndRenderPass2
    vkCmdEndRendering vkCmdExecuteCommands vkCmdFillBuffer vkCmdNextSubpass
    vkCmdNextSubpass2 vkCmdPipelineBarrier vkCmdPipelineBarrier2 vkCmdPushConstants
    vkCmdPushConstants2 vkCmdPushDescriptorSet vkCmdPushDescriptorSet2
    vkCmdPushDescriptorSetWithTemplate vkCmdPushDescriptorSetWithTemplate2 vkCmdResetEvent
    vkCmdResetEvent2 vkCmdResetQueryPool vkCmdResolveImage vkCmdResolveImage2
    vkCmdSetBlendConstants vkCmdSetCullMode vkCmdSetDepthBias vkCmdSetDepthBiasEnable
    vkCmdSetDepthBounds vkCmdSetDepthBoundsTestEnable vkCmdSetDepthCompareOp
    vkCmdSetDepthTestEnable vkCmdSetDepthWriteEnable vkCmdSetDeviceMask vkCmdSetEvent
    vkCmdSetEvent2 vkCmdSetFrontFace vkCmdSetLineStipple vkCmdSetLineWidth
    vkCmdSetPrimitiveRestartEnable vkCmdSetPrimitiveTopology vkCmdSetRasterizerDiscardEnable
    vkCmdSetRenderingAttachmentLocations vkCmdSetRenderingInputAttachmentIndices
    vkCmdSetScissor vkCmdSetScissorWithCount vkCmdSetStencilCompareMask vkCmdSetStencilOp
    vkCmdSetStencilReference vkCmdSetStencilTestEnable vkCmdSetStencilWriteMask
    vkCmdSetViewport vkCmdSetViewportWithCount vkCmdUpdateBuffer vkCmdWaitEvents
    vkCmdWaitEvents2 vkCmdWriteTimestamp vkCmdWriteTimestamp2 vkCopyImageToImage
    vkCopyImageToMemory vkCopyMemoryToImage vkCreateBuffer vkCreateBufferView
    vkCreateCommandPool vkCreateComputePipelines vkCreateDescriptorPool
    vkCreateDescriptorSetLayout vkCreateDescriptorUpdateTemplate vkCreateDevice
    vkCreateDisplayModeKHR vkCreateDisplayPlaneSurfaceKHR vkCreateEvent vkCreateFence
    vkCreateFramebuffer vkCreateGraphicsPipelines vkCreateHeadlessSurfaceEXT
    vkCreateImageView vkCreatePipelineCache vkCreatePipelineLayout vkCreatePrivateDataSlot
    vkCreateQueryPool vkCreateRenderPass vkCreateRenderPass2 vkCreateSampler
    vkCreateSamplerYcbcrConversion vkCreateSemaphore vkCreateShaderModule
    vkCreateSharedSwapchainsKHR vkDestroyBuffer
    vkDestroyBufferView vkDestroyCommandPool vkDestroyDescriptorPool
    vkDestroyDescriptorSetLayout vkDestroyDescriptorUpdateTemplate vkDestroyDevice
    vkDestroyEvent vkDestroyFence vkDestroyFramebuffer vkDestroyImage vkDestroyImageView
    vkDestroyInstance vkDestroyPipeline vkDestroyPipelineCache vkDestroyPipelineLayout
    vkDestroyPrivateDataSlot vkDestroyQueryPool vkDestroyRenderPass vkDestroySampler
    vkDestroySamplerYcbcrConversion vkDestroySemaphore vkDestroyShaderModule
    vkDeviceWaitIdle vkEndCommandBuffer
    vkEnumerateDeviceLayerProperties vkEnumeratePhysicalDeviceGroups
    vkEnumeratePhysicalDevices vkFlushMappedMemoryRanges vkFreeCommandBuffers
    vkFreeDescriptorSets vkFreeMemory vkGetBufferDeviceAddress vkGetBufferMemoryRequirements
    vkGetBufferMemoryRequirements2 vkGetBufferOpaqueCaptureAddress
    vkGetDescriptorSetLayoutSupport vkGetDeviceBufferMemoryRequirements
    vkGetDeviceGroupPeerMemoryFeatures vkGetDeviceGroupPresentCapabilitiesKHR
    vkGetDeviceGroupSurfacePresentModesKHR vkGetDeviceImageMemoryRequirements
    vkGetDeviceImageSparseMemoryRequirements vkGetDeviceImageSubresourceLayout
    vkGetDeviceMemoryCommitment vkGetDeviceMemoryOpaqueCaptureAddress
    vkGetDeviceQueue vkGetDeviceQueue2 vkGetDisplayModeProperties2KHR
    vkGetDisplayModePropertiesKHR vkGetDisplayPlaneCapabilities2KHR
    vkGetDisplayPlaneCapabilitiesKHR vkGetDisplayPlaneSupportedDisplaysKHR vkGetEventStatus
    vkGetFenceStatus vkGetImageMemoryRequirements vkGetImageMemoryRequirements2
    vkGetImageSparseMemoryRequirements vkGetImageSparseMemoryRequirements2
    vkGetImageSubresourceLayout vkGetImageSubresourceLayout2
    vkGetPhysicalDeviceDisplayPlaneProperties2KHR
    vkGetPhysicalDeviceDisplayPlanePropertiesKHR vkGetPhysicalDeviceDisplayProperties2KHR
    vkGetPhysicalDeviceDisplayPropertiesKHR vkGetPhysicalDeviceExternalBufferProperties
    vkGetPhysicalDeviceExternalFenceProperties
    vkGetPhysicalDeviceExternalSemaphoreProperties vkGetPhysicalDeviceFeatures
    vkGetPhysicalDeviceFeatures2 vkGetPhysicalDeviceFormatProperties
    vkGetPhysicalDeviceFormatProperties2 vkGetPhysicalDeviceImageFormatProperties
    vkGetPhysicalDeviceImageFormatProperties2 vkGetPhysicalDeviceMemoryProperties
    vkGetPhysicalDeviceMemoryProperties2 vkGetPhysicalDevicePresentRectanglesKHR
    vkGetPhysicalDeviceProperties vkGetPhysicalDeviceProperties2
    vkGetPhysicalDeviceQueueFamilyProperties vkGetPhysicalDeviceQueueFamilyProperties2
    vkGetPhysicalDeviceSparseImageFormatProperties
    vkGetPhysicalDeviceSparseImageFormatProperties2
    vkGetPhysicalDeviceSurfaceCapabilities2KHR vkGetPhysicalDeviceSurfaceCapabilitiesKHR
    vkGetPhysicalDeviceSurfacePresentModesKHR vkGetPhysicalDeviceSurfaceSupportKHR
    vkGetPhysicalDeviceToolProperties vkGetPhysicalDeviceWin32PresentationSupportKHR
    vkGetPipelineCacheData vkGetPrivateData vkGetQueryPoolResults vkGetRenderAreaGranularity
    vkGetRenderingAreaGranularity vkGetSemaphoreCounterValue vkGetSwapchainImagesKHR
    vkInvalidateMappedMemoryRanges vkMapMemory vkMapMemory2 vkMergePipelineCaches
    vkQueueBindSparse vkQueuePresentKHR vkQueueSubmit vkQueueSubmit2 vkQueueWaitIdle
    vkResetCommandBuffer vkResetCommandPool vkResetDescriptorPool vkResetEvent vkResetFences
    vkResetQueryPool vkSetEvent vkSetPrivateData vkSignalSemaphore vkTransitionImageLayout
    vkTrimCommandPool vkUnmapMemory vkUnmapMemory2 vkUpdateDescriptorSetWithTemplate
    vkUpdateDescriptorSets vkWaitForFences vkWaitSemaphores
}

// Those of the driver that are corrected here.
static CREATE_IMAGE: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static DEVICE_FUNCTIONS: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static EXTENSIONS: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static FORMATS: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static FORMATS_2: AtomicPtr<c_void> = AtomicPtr::new(MISSING);

/// Requests a list as in Vulkan, first how many there are and then which, and removes the unwanted
/// ones.
fn filtered<T: Clone>(
    empty: T,
    ask: impl Fn(&mut u32, *mut T) -> i32,
    wanted: impl Fn(&T) -> bool,
) -> Result<Vec<T>, i32> {
    let mut count = 0;
    let result = ask(&mut count, ptr::null_mut());
    if result < SUCCESS {
        return Err(result);
    }
    let mut items = vec![empty; count as usize];
    let result = ask(&mut count, items.as_mut_ptr());
    if result < SUCCESS {
        return Err(result);
    }
    items.truncate(count as usize);
    items.retain(wanted);
    Ok(items)
}

/// Answers with a list: how many there are, if no space is given, or those that fit.
unsafe fn answer<T, U>(
    items: Result<Vec<T>, i32>,
    count: *mut u32,
    target: *mut U,
    put: impl Fn(&T, &mut U),
) -> i32 {
    let items = match items {
        Ok(items) => items,
        Err(error) => return error,
    };
    unsafe {
        if target.is_null() {
            *count = items.len() as u32;
            return SUCCESS;
        }
        let fits = items.len().min(*count as usize);
        for (index, item) in items[..fits].iter().enumerate() {
            put(item, &mut *target.add(index));
        }
        *count = fits as u32;
        if fits < items.len() {
            INCOMPLETE
        } else {
            SUCCESS
        }
    }
}

/// Whether lavapipe shows windows of this format properly.
fn is_shown_well(format: &Format) -> bool {
    const B8G8R8A8_UNORM: u32 = 44;
    const B8G8R8A8_SRGB: u32 = 50;
    [B8G8R8A8_UNORM, B8G8R8A8_SRGB].contains(&format.format)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateDeviceExtensionProperties(
    device: *mut c_void,
    layer: *const c_char,
    count: *mut u32,
    target: *mut Extension,
) -> i32 {
    type Ask =
        unsafe extern "system" fn(*mut c_void, *const c_char, *mut u32, *mut Extension) -> i32;
    let empty = Extension {
        name: [0; 256],
        version: 0,
    };
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let ask = transmute::<Function, Ask>(EXTENSIONS.load(Relaxed));
        let wanted = |extension: &Extension| {
            CStr::from_bytes_until_nul(&extension.name) != Ok(HIDDEN_EXTENSION)
        };
        let items = filtered(
            empty,
            |count, items| ask(device, layer, count, items),
            wanted,
        );
        answer(items, count, target, |item, target| *target = *item)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceFormatsKHR(
    device: *mut c_void,
    surface: u64,
    count: *mut u32,
    target: *mut Format,
) -> i32 {
    type Ask = unsafe extern "system" fn(*mut c_void, u64, *mut u32, *mut Format) -> i32;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let ask = transmute::<Function, Ask>(FORMATS.load(Relaxed));
        let ask = |count: &mut u32, items| ask(device, surface, count, items);
        let items = filtered(Format::default(), ask, is_shown_well);
        answer(items, count, target, |item, target| *target = *item)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetPhysicalDeviceSurfaceFormats2KHR(
    device: *mut c_void,
    surface: *const c_void,
    count: *mut u32,
    target: *mut Format2,
) -> i32 {
    type Ask = unsafe extern "system" fn(*mut c_void, *const c_void, *mut u32, *mut Format2) -> i32;
    const SURFACE_FORMAT_2: u32 = 1_000_119_002;
    let empty = Format2 {
        kind: SURFACE_FORMAT_2,
        next: ptr::null_mut(),
        format: Format::default(),
    };
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let ask = transmute::<Function, Ask>(FORMATS_2.load(Relaxed));
        let ask = |count: &mut u32, items| ask(device, surface, count, items);
        let items = filtered(empty, ask, |item| is_shown_well(&item.format));
        // The program may have linked other structures of its own after it.
        answer(items, count, target, |item, target| {
            target.format = item.format
        })
    }
}

/// `VkImageCreateInfo`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ImageInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    image_type: u32,
    format: u32,
    size: [u32; 3],
    levels: u32,
    layers: u32,
    samples: u32,
    tiling: u32,
    usage: u32,
    sharing: u32,
    family_count: u32,
    families: *const u32,
    layout: u32,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateImage(
    device: *mut c_void,
    information: *const ImageInfo,
    allocator: *const c_void,
    image: *mut u64,
) -> i32 {
    type Create =
        unsafe extern "system" fn(*mut c_void, *const ImageInfo, *const c_void, *mut u64) -> i32;
    const COLOR_ATTACHMENT: u32 = 0x10;
    const INPUT_ATTACHMENT: u32 = 0x80;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let mut information = *information;
        if information.usage & COLOR_ATTACHMENT != 0 {
            information.usage |= INPUT_ATTACHMENT;
        }
        let create = transmute::<Function, Create>(CREATE_IMAGE.load(Relaxed));
        create(device, &information, allocator, image)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetDeviceProcAddr(
    device: *mut c_void,
    name: *const c_char,
) -> Function {
    // SAFETY: it is that function of the driver, with the caller's parameters, and the name ends in
    // a null.
    unsafe {
        let ask = transmute::<Function, Find>(DEVICE_FUNCTIONS.load(Relaxed));
        let found = ask(device, name);
        let corrected = match CStr::from_ptr(name) == c"vkCreateImage" {
            true => vkCreateImage as Function,
            false => windows::corrected(CStr::from_ptr(name)),
        };
        match found.is_null() || corrected.is_null() {
            true => found,
            false => corrected,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateInstance(
    information: *const c_void,
    allocator: *const c_void,
    instance: *mut *mut c_void,
) -> i32 {
    type Create = unsafe extern "system" fn(*const c_void, *const c_void, *mut *mut c_void) -> i32;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let create = find(ptr::null_mut(), c"vkCreateInstance");
        if create.is_null() {
            return INCOMPATIBLE_DRIVER;
        }
        let result = transmute::<Function, Create>(create)(information, allocator, instance);
        if result == SUCCESS {
            let instance = *instance;
            fill(instance);
            let corrected = [
                (&CREATE_IMAGE, "vkCreateImage\0"),
                (&DEVICE_FUNCTIONS, "vkGetDeviceProcAddr\0"),
                (&EXTENSIONS, "vkEnumerateDeviceExtensionProperties\0"),
                (&FORMATS, "vkGetPhysicalDeviceSurfaceFormatsKHR\0"),
                (&FORMATS_2, "vkGetPhysicalDeviceSurfaceFormats2KHR\0"),
            ];
            for (place, name) in corrected.into_iter().chain(windows::replaced()) {
                keep(place, instance, name);
            }
        }
        result
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateInstanceVersion(version: *mut u32) -> i32 {
    const VERSION_1_0: u32 = 1 << 22;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let ask = find(ptr::null_mut(), c"vkEnumerateInstanceVersion");
        if ask.is_null() {
            *version = VERSION_1_0;
            return SUCCESS;
        }
        transmute::<Function, unsafe extern "system" fn(*mut u32) -> i32>(ask)(version)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateInstanceExtensionProperties(
    layer: *const c_char,
    count: *mut u32,
    target: *mut Extension,
) -> i32 {
    type Ask = unsafe extern "system" fn(*const c_char, *mut u32, *mut Extension) -> i32;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        if !layer.is_null() {
            return LAYER_NOT_PRESENT;
        }
        let ask = find(ptr::null_mut(), c"vkEnumerateInstanceExtensionProperties");
        if ask.is_null() {
            *count = 0;
            return SUCCESS;
        }
        transmute::<Function, Ask>(ask)(layer, count, target)
    }
}

/// Layers are placed between the program and the driver, for debugging. There are none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkEnumerateInstanceLayerProperties(
    count: *mut u32,
    _target: *mut c_void,
) -> i32 {
    unsafe { *count = 0 };
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkGetInstanceProcAddr(
    instance: *mut c_void,
    name: *const c_char,
) -> Function {
    macro_rules! own {
        ($name:expr; $($function:ident)*) => {
            match $name {
                $( name if name == stringify!($function).as_bytes() => $function as Function, )*
                _ => ptr::null_mut(),
            }
        };
    }
    // SAFETY: the name ends in a null.
    let name = unsafe { CStr::from_ptr(name) };
    // These are requested without an instance, and are there even if there is no driver.
    let global = own!(name.to_bytes();
        vkCreateInstance
        vkEnumerateInstanceExtensionProperties
        vkEnumerateInstanceLayerProperties
        vkEnumerateInstanceVersion
        vkGetInstanceProcAddr
    );
    if !global.is_null() {
        return global;
    }
    let found = unsafe { find(instance, name) };
    let corrected = own!(name.to_bytes();
        vkCreateImage
        vkGetDeviceProcAddr
        vkEnumerateDeviceExtensionProperties
        vkGetPhysicalDeviceSurfaceFormats2KHR
        vkGetPhysicalDeviceSurfaceFormatsKHR
    );
    let corrected = match corrected.is_null() {
        true => windows::corrected(name),
        false => corrected,
    };
    // If the instance does not have it, neither is the corrected one there.
    match found.is_null() || corrected.is_null() {
        true => found,
        false => corrected,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_vulkan(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}
