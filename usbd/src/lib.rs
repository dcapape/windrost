//! `usbd.sys`: the functions that the drivers of USB devices find in Windows apart from the kernel, as
//! `usbdlib.h` of Microsoft's public driver kit describes them. Almost all of them only read the
//! descriptors of the device, or prepare a request. As `wdfldr.sys`, it is loaded when a driver asks
//! for it, and it only uses what the kernel offers to all of them.

#![no_std]
#![allow(
    unsafe_op_in_unsafe_fn,
    reason = "all of it is between a driver and the kernel"
)]
#![allow(
    clippy::missing_safety_doc,
    reason = "the safety of each function is that of the documentation of Microsoft"
)]
#![allow(non_snake_case, reason = "they are the names that they have")]

extern crate alloc;

#[allow(dead_code, reason = "`kmdf` uses the rest")]
#[path = "../../kmdf/src/nt.rs"]
mod nt;

use core::alloc::{GlobalAlloc, Layout};
use core::ffi::c_void;
use core::ptr::null_mut;
use nt::*;

core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2",);

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    /// `BUGCODE_USB_DRIVER`.
    const USB_DRIVER: u32 = 0xFE;
    let line = info.location().map_or(0, |place| place.line());
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(USB_DRIVER, 0, line.into(), 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

const TAG: u32 = u32::from_le_bytes(*b"USBD");

struct Pool;

#[global_allocator]
static POOL: Pool = Pool;

// SAFETY: the memory of the kernel is aligned to 16 bytes, and nothing here asks for more.
unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ExAllocatePoolWithTag(NON_PAGED, layout.size(), TAG)
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        ExFreePoolWithTag(block, TAG);
    }
}

/// It is not started as the others: it is loaded for its functions.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(_: *mut Driver, _: *const UnicodeString) -> i32 {
    SUCCESS
}

// --- The descriptors ---

/// The kinds of descriptors, and how much the ones that are looked at have at least.
const CONFIGURATION: u8 = 2;
const INTERFACE: u8 = 4;
const ENDPOINT: u8 = 5;
const INTERFACE_SIZE: usize = 9;
const ENDPOINT_SIZE: usize = 7;

/// Any of them.
const ANY: i32 = -1;

unsafe fn word(at: *const u8) -> usize {
    at.cast::<u16>().read_unaligned().into()
}

/// The end of a configuration.
unsafe fn end_of(configuration: *const u8) -> *const u8 {
    configuration.add(word(configuration.add(2)))
}

/// The one that is there, if it is whole.
unsafe fn whole(at: *const u8, end: *const u8) -> Option<usize> {
    let room = (end as usize).checked_sub(at as usize)?;
    if room < 2 {
        return None;
    }
    let size = usize::from(*at);
    (2..=room).contains(&size).then_some(size)
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_ParseDescriptors(
    buffer: *const u8,
    size: u32,
    start: *const u8,
    kind: i32,
) -> *const u8 {
    let (mut at, end) = (start, buffer.add(size as usize));
    while let Some(size) = whole(at, end) {
        if i32::from(*at.add(1)) == kind {
            return at;
        }
        at = at.add(size);
    }
    core::ptr::null()
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_ParseConfigurationDescriptorEx(
    configuration: *const u8,
    start: *const u8,
    number: i32,
    setting: i32,
    class: i32,
    subclass: i32,
    protocol: i32,
) -> *const u8 {
    let (mut at, end) = (start, end_of(configuration));
    while let Some(size) = whole(at, end) {
        // Of each one, where it is and what it has to be.
        let wanted = [
            (2, number),
            (3, setting),
            (5, class),
            (6, subclass),
            (7, protocol),
        ];
        let is_it =
            |(place, value): (usize, i32)| value == ANY || i32::from(*at.add(place)) == value;
        if *at.add(1) == INTERFACE && size >= INTERFACE_SIZE && wanted.into_iter().all(is_it) {
            return at;
        }
        at = at.add(size);
    }
    core::ptr::null()
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_ParseConfigurationDescriptor(
    configuration: *const u8,
    number: u8,
    setting: u8,
) -> *const u8 {
    let (number, setting) = (number.into(), setting.into());
    USBD_ParseConfigurationDescriptorEx(
        configuration,
        configuration,
        number,
        setting,
        ANY,
        ANY,
        ANY,
    )
}

/// That of an interface, with everything that follows it up to the next one.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_GetInterfaceLength(interface: *const u8, end: *const u8) -> u32 {
    let mut at = interface;
    while let Some(size) = whole(at, end) {
        if at != interface && *at.add(1) == INTERFACE {
            break;
        }
        at = at.add(size);
    }
    (at as usize - interface as usize) as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_ValidateConfigurationDescriptor(
    configuration: *const u8,
    size: u32,
    _level: u16,
    offset: *mut *const u8,
    _tag: u32,
) -> u32 {
    const BAD_CONFIGURATION: u32 = 0xC010_0000;
    const BAD_INTERFACE: u32 = 0xC010_0003;
    const BAD_ENDPOINT: u32 = 0xC010_0004;
    const HEAD: usize = 9;
    let result = |at: *const u8, status: u32| {
        if !offset.is_null() {
            *offset = at;
        }
        status
    };
    let size = size as usize;
    let is_good = size >= HEAD
        && usize::from(*configuration) >= HEAD
        && *configuration.add(1) == CONFIGURATION
        && (HEAD..=size).contains(&word(configuration.add(2)));
    if !is_good {
        return result(configuration, BAD_CONFIGURATION);
    }
    let (mut at, end) = (configuration, end_of(configuration));
    while at < end {
        let Some(size) = whole(at, end) else {
            return result(at, BAD_CONFIGURATION);
        };
        match *at.add(1) {
            INTERFACE if size < INTERFACE_SIZE => return result(at, BAD_INTERFACE),
            ENDPOINT if size < ENDPOINT_SIZE => return result(at, BAD_ENDPOINT),
            _ => {}
        }
        at = at.add(size);
    }
    result(null_mut(), 0)
}

// --- Choosing a configuration ---

/// `USBD_INTERFACE_LIST_ENTRY`. The last one has no descriptor.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Chosen {
    descriptor: *const u8,
    /// Where it is in the request.
    interface: *mut Interface,
}

/// `USBD_INTERFACE_INFORMATION`, without its endpoints.
#[repr(C)]
pub struct Interface {
    size: u16,
    number: u8,
    setting: u8,
    class: [u8; 3],
    reserved: u8,
    handle: u64,
    count: u32,
}

/// `USBD_PIPE_INFORMATION`.
#[repr(C)]
struct Pipe {
    packet: u16,
    address: u8,
    interval: u8,
    kind: u32,
    handle: u64,
    maximum: u32,
    flags: u32,
}

/// `_URB_SELECT_CONFIGURATION`, without its interfaces.
#[repr(C)]
pub struct Select {
    size: u16,
    function: u16,
    status: u32,
    device: u64,
    flags: u32,
    configuration: *const u8,
    handle: u64,
}

const _: () = assert!(size_of::<Interface>() == 24 && size_of::<Pipe>() == 24);
const _: () = assert!(size_of::<Select>() == 40);

/// `USBD_DEFAULT_MAXIMUM_TRANSFER_SIZE`.
const MAXIMUM: u32 = 0xFFFF_FFFF;

/// A request with those interfaces, which whoever asks for it has to free. Null without memory.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_CreateConfigurationRequestEx(
    configuration: *const u8,
    list: *mut Chosen,
) -> *mut Select {
    let count_of = |descriptor: *const u8| usize::from(*descriptor.add(4));
    let size_for = |descriptor| size_of::<Interface>() + count_of(descriptor) * size_of::<Pipe>();
    let mut size = size_of::<Select>();
    let mut one = list;
    while !(*one).descriptor.is_null() {
        size += size_for((*one).descriptor);
        one = one.add(1);
    }
    let Ok(short) = u16::try_from(size) else {
        return null_mut();
    };
    let block = ExAllocatePoolWithTag(NON_PAGED, size, TAG);
    if block.is_null() {
        return null_mut();
    }
    block.write_bytes(0, size);
    let request = block.cast::<Select>();
    // `URB_FUNCTION_SELECT_CONFIGURATION` is zero.
    (*request).size = short;
    (*request).configuration = configuration;
    let mut place = request.add(1).cast::<u8>();
    one = list;
    while !(*one).descriptor.is_null() {
        let descriptor = (*one).descriptor;
        let (interface, count) = (place.cast::<Interface>(), count_of(descriptor));
        interface.write(Interface {
            size: size_for(descriptor) as u16,
            number: *descriptor.add(2),
            setting: *descriptor.add(3),
            class: [5, 6, 7].map(|at| *descriptor.add(at)),
            reserved: 0,
            handle: 0,
            count: count as u32,
        });
        let pipes = interface.add(1).cast::<Pipe>();
        for at in 0..count {
            (*pipes.add(at)).maximum = MAXIMUM;
        }
        (*one).interface = interface;
        place = place.add(size_for(descriptor));
        one = one.add(1);
    }
    request
}

/// The same with the first setting of each interface. The ones from before Windows 2000 use it.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_CreateConfigurationRequest(
    configuration: *const u8,
    size: *mut u16,
) -> *mut Select {
    let count = usize::from(*configuration.add(4));
    let none = Chosen {
        descriptor: core::ptr::null(),
        interface: null_mut(),
    };
    let mut list = alloc::vec![none; count + 1];
    let (mut found, mut at) = (0, configuration);
    while found < count {
        at = USBD_ParseConfigurationDescriptorEx(configuration, at, ANY, 0, ANY, ANY, ANY);
        if at.is_null() {
            break;
        }
        list[found].descriptor = at;
        found += 1;
        at = at.add(usize::from(*at));
    }
    let request = USBD_CreateConfigurationRequestEx(configuration, list.as_mut_ptr());
    if !size.is_null() {
        *size = if request.is_null() {
            0
        } else {
            (*request).size
        };
    }
    request
}

// --- The rest ---

/// `USBD_VERSION_INFORMATION`: that of the interface, and that of USB.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_GetUSBDIVersion(target: *mut [u32; 2]) {
    if !target.is_null() {
        *target = [0x600, 0x300];
    }
}

/// A value of the `Device Parameters` of a device. The sizes are in bytes.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_GetPdoRegistryParameter(
    device: *mut Device,
    target: *mut c_void,
    size: u32,
    name: *const u16,
    name_size: u32,
) -> i32 {
    const OF_DEVICE: u32 = 1;
    const READ: u32 = 0x2_0019;
    const PARTIAL: u32 = 2;
    /// Before the data of `KEY_VALUE_PARTIAL_INFORMATION`.
    const HEAD: usize = 12;
    let units = core::slice::from_raw_parts(name, name_size as usize / 2);
    let mut text: alloc::vec::Vec<u16> = units
        .iter()
        .copied()
        .take_while(|&unit| unit != 0)
        .collect();
    text.push(0);
    let mut key = 0;
    let status = IoOpenDeviceRegistryKey(device, OF_DEVICE, READ, &mut key);
    if !is_good(status) {
        return status;
    }
    let mut answer = alloc::vec![0u32; (HEAD + size as usize).div_ceil(4)];
    let room = (answer.len() * 4) as u32;
    let mut needed = 0;
    let status = ZwQueryValueKey(
        key,
        &UnicodeString::of(&text),
        PARTIAL,
        answer.as_mut_ptr().cast(),
        room,
        &mut needed,
    );
    ZwClose(key);
    if !is_good(status) {
        return status;
    }
    if answer[2] > size {
        return BUFFER_OVERFLOW;
    }
    let data = answer.as_ptr().cast::<u8>().add(HEAD);
    target
        .cast::<u8>()
        .copy_from_nonoverlapping(data, answer[2] as usize);
    SUCCESS
}

/// It is asked of the device of a root hub, which the drivers of windrost do not see: the interface of
/// the bus of each device has the same.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_QueryBusTime(_device: *mut Device, _target: *mut u32) -> i32 {
    NOT_SUPPORTED
}

/// Of those that put themselves over the controller. In Windows it does nothing either.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn USBD_RegisterHcFilter(_device: *mut Device, _filter: *mut Device) {}
