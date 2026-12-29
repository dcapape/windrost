//! The windows that are drawn on. When one changes its size, the drivers of Windows answer that its
//! images are no longer valid, and lavapipe does not: here the size it had is noted, and it is
//! answered for it.

use crate::{Function, MISSING, SUCCESS};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ffi::{CStr, c_void};
use core::mem::transmute;
use core::ptr;
use core::sync::atomic::{AtomicPtr, Ordering};

const OUT_OF_DATE: i32 = -1_000_001_004;

#[link(name = "user32")]
unsafe extern "system" {
    fn GetClientRect(window: u64, area: *mut [i32; 4]) -> i32;
}

static ACQUIRE: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static ACQUIRE_2: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static CREATE_IMAGES: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static CREATE_SURFACE: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static DESTROY_IMAGES: AtomicPtr<c_void> = AtomicPtr::new(MISSING);
static DESTROY_SURFACE: AtomicPtr<c_void> = AtomicPtr::new(MISSING);

/// Those of the driver that are replaced here, with their names.
pub fn replaced() -> [(&'static AtomicPtr<c_void>, &'static str); 6] {
    [
        (&ACQUIRE, "vkAcquireNextImageKHR\0"),
        (&ACQUIRE_2, "vkAcquireNextImage2KHR\0"),
        (&CREATE_IMAGES, "vkCreateSwapchainKHR\0"),
        (&CREATE_SURFACE, "vkCreateWin32SurfaceKHR\0"),
        (&DESTROY_IMAGES, "vkDestroySwapchainKHR\0"),
        (&DESTROY_SURFACE, "vkDestroySurfaceKHR\0"),
    ]
}

/// The one of here with that name, or null.
pub fn corrected(name: &CStr) -> Function {
    match name.to_bytes() {
        b"vkAcquireNextImageKHR" => vkAcquireNextImageKHR as Function,
        b"vkAcquireNextImage2KHR" => vkAcquireNextImage2KHR as Function,
        b"vkCreateSwapchainKHR" => vkCreateSwapchainKHR as Function,
        b"vkCreateWin32SurfaceKHR" => vkCreateWin32SurfaceKHR as Function,
        b"vkDestroySwapchainKHR" => vkDestroySwapchainKHR as Function,
        b"vkDestroySurfaceKHR" => vkDestroySurfaceKHR as Function,
        _ => ptr::null_mut(),
    }
}

/// The images of a window, and the size it had when they were created.
struct Images {
    id: u64,
    window: u64,
    size: [i32; 2],
}

struct Known {
    /// Each surface, with its window.
    surfaces: Vec<(u64, u64)>,
    images: Vec<Images>,
}

static KNOWN: Lock<Known> = Lock::new(Known {
    surfaces: Vec::new(),
    images: Vec::new(),
});

/// The size of the inside of a window. Minimized it has none, and without a window neither.
fn size_of_window(window: u64) -> Option<[i32; 2]> {
    let mut area = [0; 4];
    // SAFETY: it only writes there.
    let is_there = unsafe { GetClientRect(window, &mut area) } != 0;
    let size = [area[2], area[3]];
    (is_there && !size.contains(&0)).then_some(size)
}

/// Whether the window has another size than when the images were created.
fn is_out_of_date(images: u64) -> bool {
    let known = KNOWN
        .lock()
        .images
        .iter()
        .find(|one| one.id == images)
        .map(|one| (one.window, one.size));
    known.is_some_and(|(window, size)| size_of_window(window).is_some_and(|now| now != size))
}

/// `VkWin32SurfaceCreateInfoKHR`.
#[repr(C)]
pub struct SurfaceInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    program: u64,
    window: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateWin32SurfaceKHR(
    instance: *mut c_void,
    information: *const SurfaceInfo,
    allocator: *const c_void,
    surface: *mut u64,
) -> i32 {
    type Create =
        unsafe extern "system" fn(*mut c_void, *const SurfaceInfo, *const c_void, *mut u64) -> i32;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let create = transmute::<Function, Create>(CREATE_SURFACE.load(Ordering::Relaxed));
        let result = create(instance, information, allocator, surface);
        if result == SUCCESS {
            let new = (*surface, (*information).window);
            KNOWN.lock().surfaces.push(new);
        }
        result
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroySurfaceKHR(
    instance: *mut c_void,
    surface: u64,
    allocator: *const c_void,
) {
    type Destroy = unsafe extern "system" fn(*mut c_void, u64, *const c_void);
    KNOWN.lock().surfaces.retain(|&(id, _)| id != surface);
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let destroy = transmute::<Function, Destroy>(DESTROY_SURFACE.load(Ordering::Relaxed));
        destroy(instance, surface, allocator);
    }
}

/// The beginning of `VkSwapchainCreateInfoKHR`.
#[repr(C)]
pub struct ImagesInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    surface: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkCreateSwapchainKHR(
    device: *mut c_void,
    information: *const ImagesInfo,
    allocator: *const c_void,
    images: *mut u64,
) -> i32 {
    type Create =
        unsafe extern "system" fn(*mut c_void, *const ImagesInfo, *const c_void, *mut u64) -> i32;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let surface = (*information).surface;
        let window = KNOWN
            .lock()
            .surfaces
            .iter()
            .find(|one| one.0 == surface)
            .map(|one| one.1);
        // Before creating them: if it changes meanwhile, it will be noticed.
        let size = window.and_then(size_of_window);
        let create = transmute::<Function, Create>(CREATE_IMAGES.load(Ordering::Relaxed));
        let result = create(device, information, allocator, images);
        if let (SUCCESS, Some(window), Some(size)) = (result, window, size) {
            let id = *images;
            KNOWN.lock().images.push(Images { id, window, size });
        }
        result
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkDestroySwapchainKHR(
    device: *mut c_void,
    images: u64,
    allocator: *const c_void,
) {
    type Destroy = unsafe extern "system" fn(*mut c_void, u64, *const c_void);
    KNOWN.lock().images.retain(|one| one.id != images);
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let destroy = transmute::<Function, Destroy>(DESTROY_IMAGES.load(Ordering::Relaxed));
        destroy(device, images, allocator);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkAcquireNextImageKHR(
    device: *mut c_void,
    images: u64,
    timeout: u64,
    semaphore: u64,
    fence: u64,
    index: *mut u32,
) -> i32 {
    type Acquire = unsafe extern "system" fn(*mut c_void, u64, u64, u64, u64, *mut u32) -> i32;
    if is_out_of_date(images) {
        return OUT_OF_DATE;
    }
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        let acquire = transmute::<Function, Acquire>(ACQUIRE.load(Ordering::Relaxed));
        acquire(device, images, timeout, semaphore, fence, index)
    }
}

/// The beginning of `VkAcquireNextImageInfoKHR`.
#[repr(C)]
pub struct AcquireInfo {
    kind: u32,
    next: *const c_void,
    images: u64,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn vkAcquireNextImage2KHR(
    device: *mut c_void,
    information: *const AcquireInfo,
    index: *mut u32,
) -> i32 {
    type Acquire = unsafe extern "system" fn(*mut c_void, *const AcquireInfo, *mut u32) -> i32;
    // SAFETY: it is that function of the driver, with the caller's parameters.
    unsafe {
        if is_out_of_date((*information).images) {
            return OUT_OF_DATE;
        }
        let acquire = transmute::<Function, Acquire>(ACQUIRE_2.load(Ordering::Relaxed));
        acquire(device, information, index)
    }
}
