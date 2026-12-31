//! The calls of windrost with which the Vulkan drivers talk to the graphics card. Only in windrost. Without a
//! card it says so and is fine: the machines of VirtualBox have none that it can use.

use std::ffi::c_void;
use std::process::ExitCode;
use std::ptr::null_mut;

const VENUS: u32 = 1;
const VISIBLE: u32 = 1;
const NO_SUCH_DEVICE: u32 = 0xC000_000E;
const NOT_SUPPORTED: u32 = 0xC000_00BB;
const TIMEOUT: u32 = 0x102;
const ITSELF: isize = -1;

#[repr(C)]
#[derive(Default, Debug)]
struct Information {
    kind: u32,
    protocol_size: u32,
    visible: u64,
}

#[repr(C)]
struct Fence {
    ring: u32,
    reserved: u32,
    value: u64,
}

#[repr(C)]
#[derive(Default)]
struct Memory {
    id: u64,
    size: u64,
    flags: u32,
    resource: u32,
    orders: u64,
    orders_size: u32,
    reserved: u32,
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtClose(handle: isize) -> u32;
    fn NtCreateGpuMemory(memory: *mut isize, gpu: isize, request: *mut Memory) -> u32;
    fn NtMapGpuMemory(memory: isize, address: *mut *mut c_void) -> u32;
    fn NtOpenGpu(gpu: *mut isize, about: *mut Information, protocol: *mut u8, size: u32) -> u32;
    fn NtSubmitGpu(gpu: isize, ring: u32, orders: *const u8, size: u32, fence: *mut u64) -> u32;
    fn NtUnmapViewOfSection(process: isize, address: *mut c_void) -> u32;
    fn NtWaitGpu(gpu: isize, fences: *const Fence, count: u32, any: u8, until: *const i64) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(library: isize, name: *const u8) -> *const c_void;
    fn LoadLibraryA(name: *const u8) -> isize;
}

type Result<T = ()> = std::result::Result<T, String>;

fn check(what: &str, status: u32) -> Result {
    match status {
        0 => Ok(()),
        _ => Err(format!("{what}: 0x{status:08X}")),
    }
}

/// Orders with nothing inside: the card has to say that it has got to them.
fn send(card: isize, ring: u32) -> Result {
    const SECOND: i64 = -10_000_000;
    let mut value = 0;
    let status = unsafe { NtSubmitGpu(card, ring, null_mut(), 0, &mut value) };
    check("send", status)?;
    let fence = Fence {
        ring,
        reserved: 0,
        value,
    };
    let status = unsafe { NtWaitGpu(card, &fence, 1, 0, &(10 * SECOND)) };
    if status == TIMEOUT {
        return Err("the card does not answer".into());
    }
    check("wait", status)
}

/// Memory that both the card and the program see.
fn share(card: isize, size: usize) -> Result {
    let mut request = Memory {
        size: size as u64,
        flags: VISIBLE,
        ..Memory::default()
    };
    let mut memory = 0;
    let status = unsafe { NtCreateGpuMemory(&mut memory, card, &mut request) };
    check("create memory", status)?;
    let mut address = null_mut();
    let status = unsafe { NtMapGpuMemory(memory, &mut address) };
    check("see the memory", status)?;
    // It lasts as long as it is seen.
    check("close", unsafe { NtClose(memory) })?;
    let words = size / size_of::<u32>();
    // SAFETY: it has just been put there, with that size, and nobody else uses it.
    let content = unsafe { std::slice::from_raw_parts_mut(address.cast::<u32>(), words) };
    let value = |index: usize| (index as u32).wrapping_mul(0x9E37_79B9);
    for (index, word) in content.iter_mut().enumerate() {
        *word = value(index);
    }
    let is_kept = content
        .iter()
        .enumerate()
        .all(|(i, &word)| word == value(i));
    let status = unsafe { NtUnmapViewOfSection(ITSELF, address) };
    check("stop seeing the memory", status)?;
    is_kept
        .then_some(())
        .ok_or("the memory loses things".into())
}

/// Whether the driver of the card can be loaded. It is not in all the ISOs.
fn load_driver() -> Result {
    let library = unsafe { LoadLibraryA(c"vulkan_virtio.dll".as_ptr().cast()) };
    if library == 0 {
        println!("driver: {}", std::io::Error::last_os_error());
        return Ok(());
    }
    let name = c"vk_icdGetInstanceProcAddr".as_ptr().cast();
    match unsafe { GetProcAddress(library, name) }.is_null() {
        true => Err("the driver has no entry".into()),
        false => {
            println!("driver: loaded");
            Ok(())
        }
    }
}

fn run() -> Result<String> {
    load_driver()?;
    let mut card = 0;
    let mut about = Information::default();
    let mut protocol = [0u8; 256];
    let status = unsafe {
        NtOpenGpu(
            &mut card,
            &mut about,
            protocol.as_mut_ptr(),
            protocol.len() as u32,
        )
    };
    if [NO_SUCH_DEVICE, NOT_SUPPORTED].contains(&status) {
        return Ok("none".into());
    }
    check("open", status)?;
    if about.kind != VENUS {
        return Err(format!("unknown protocol: {about:?}"));
    }
    let version = u32::from_le_bytes(protocol[..4].try_into().unwrap());
    if version == 0 {
        return Err("the protocol says nothing of itself".into());
    }
    for _ in 0..100 {
        send(card, 0)?;
    }
    for size in [4096, 65536, 1 << 20, 16 << 20] {
        share(card, size)?;
    }
    // More than there is room for if it were not returned.
    let rounds = (2 * about.visible / (16 << 20)).min(256);
    for _ in 0..rounds {
        share(card, 16 << 20)?;
    }
    check("close", unsafe { NtClose(card) })?;
    Ok(format!("Venus, {} MiB visible", about.visible >> 20))
}

fn main() -> ExitCode {
    match run() {
        Ok(what) => {
            println!("graphics card: {what}");
            println!("[ok] graphics card");
            ExitCode::SUCCESS
        }
        Err(error) => {
            println!("[error] graphics card: {error}");
            ExitCode::FAILURE
        }
    }
}
