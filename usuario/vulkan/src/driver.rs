//! Which driver draws. Those of the graphics cards are tried first, and lavapipe, which draws with the
//! CPU, stays for when none works.

use crate::{Find, Function, SUCCESS};
use core::ffi::{CStr, c_char, c_void};
use core::mem::transmute;
use core::ptr;

/// That of AMD cards: RADV, from Mesa.
const RADV: &CStr = c"vulkan_radeon.dll";
/// The one that sends the work outside a virtual machine: Venus, from Mesa.
const VENUS: &CStr = c"vulkan_virtio.dll";
/// They are searched for like any DLL: the one installed by `gestor` takes precedence.
const SOFTWARE: &CStr = c"vulkan_lvp.dll";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn FreeLibrary(module: *mut c_void) -> i32;
    fn GetModuleHandleA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(module: *mut c_void, name: *const c_char) -> *mut c_void;
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
}

/// The function with which the chosen driver gives all the others, or null if there is none.
pub fn choose() -> Function {
    // SAFETY: the names end in a null, and that function has the form of `Find`.
    unsafe {
        for name in for_the_cards().into_iter().flatten() {
            let library = LoadLibraryA(name.as_ptr());
            if !library.is_null() {
                let found = entry(library);
                if !found.is_null() && has_card(transmute::<Function, Find>(found)) {
                    return found;
                }
                FreeLibrary(library);
            }
        }
        match LoadLibraryA(SOFTWARE.as_ptr()) {
            library if library.is_null() => ptr::null_mut(),
            library => entry(library),
        }
    }
}

unsafe fn entry(library: *mut c_void) -> Function {
    unsafe { GetProcAddress(library, c"vk_icdGetInstanceProcAddr".as_ptr()) }
}

/// The drivers of the cards of this computer that the kernel can use.
fn for_the_cards() -> [Option<&'static CStr>; 2] {
    [has_radeon().then_some(RADV), has_venus().then_some(VENUS)]
}

/// Whether the kernel has started `amdgpu`.
fn has_radeon() -> bool {
    type Open = unsafe extern "system" fn(*mut u64) -> i32;
    // SAFETY: `ntdll.dll` is always loaded, and that function of windrost has this form.
    unsafe {
        let library = GetModuleHandleA(c"ntdll.dll".as_ptr());
        let open = GetProcAddress(library, c"NtOpenDrm".as_ptr());
        let mut card = 0;
        let is_there =
            transmute::<Function, Option<Open>>(open).is_some_and(|open| open(&mut card) == 0);
        if is_there {
            CloseHandle(card);
        }
        is_there
    }
}

/// Whether the card is that of a virtual machine which passes on what is drawn with Vulkan.
fn has_venus() -> bool {
    use comun::nt::{GpuInformation, gpu};
    type Open = unsafe extern "system" fn(*mut u64, *mut GpuInformation, *mut u8, u32) -> i32;
    // SAFETY: `ntdll.dll` is always loaded, and that function of windrost has this form.
    unsafe {
        let library = GetModuleHandleA(c"ntdll.dll".as_ptr());
        let open = GetProcAddress(library, c"NtOpenGpu".as_ptr());
        let Some(open) = transmute::<Function, Option<Open>>(open) else {
            return false;
        };
        let (mut card, mut information) = (0, GpuInformation::default());
        if open(&mut card, &mut information, ptr::null_mut(), 0) != 0 {
            return false;
        }
        CloseHandle(card);
        information.kind == gpu::VENUS
    }
}

/// `VkInstanceCreateInfo`.
#[repr(C)]
struct InstanceInfo {
    kind: u32,
    next: *const c_void,
    flags: u32,
    application: *const c_void,
    layer_count: u32,
    layers: *const *const c_char,
    extension_count: u32,
    extensions: *const *const c_char,
}

/// Whether a driver finds any card to draw with. It may be loaded and not understand the one there is.
unsafe fn has_card(find: Find) -> bool {
    const INSTANCE_INFO: u32 = 1;
    type Create =
        unsafe extern "system" fn(*const InstanceInfo, *const c_void, *mut *mut c_void) -> i32;
    type Cards = unsafe extern "system" fn(*mut c_void, *mut u32, *mut *mut c_void) -> i32;
    type Destroy = unsafe extern "system" fn(*mut c_void, *const c_void);
    let information = InstanceInfo {
        kind: INSTANCE_INFO,
        next: ptr::null(),
        flags: 0,
        application: ptr::null(),
        layer_count: 0,
        layers: ptr::null(),
        extension_count: 0,
        extensions: ptr::null(),
    };
    // SAFETY: they are those functions of the driver, with valid parameters.
    unsafe {
        let create = find(ptr::null_mut(), c"vkCreateInstance".as_ptr());
        let Some(create) = transmute::<Function, Option<Create>>(create) else {
            return false;
        };
        let mut instance = ptr::null_mut();
        if create(&information, ptr::null(), &mut instance) != SUCCESS {
            return false;
        }
        let mut count = 0;
        let cards = find(instance, c"vkEnumeratePhysicalDevices".as_ptr());
        let is_there = transmute::<Function, Option<Cards>>(cards)
            .is_some_and(|cards| cards(instance, &mut count, ptr::null_mut()) == SUCCESS);
        let destroy = find(instance, c"vkDestroyInstance".as_ptr());
        if let Some(destroy) = transmute::<Function, Option<Destroy>>(destroy) {
            destroy(instance, ptr::null());
        }
        is_there && count > 0
    }
}
