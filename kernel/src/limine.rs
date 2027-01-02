//! The part of the Limine boot protocol that the kernel uses. Specification:
//! https://github.com/limine-bootloader/limine-protocol

use crate::memory::PAGE_SIZE;
use crate::radeon;
use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char};
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering};

/// Memory that the bootloader modifies before jumping to the kernel.
#[repr(transparent)]
struct BootCell<T>(UnsafeCell<T>);

// SAFETY: only the bootloader writes it, before the kernel runs.
unsafe impl<T> Sync for BootCell<T> {}

impl<T: Copy> BootCell<T> {
    fn read(&self) -> T {
        // SAFETY: volatile, so that the compiler does not assume the initial value.
        unsafe { ptr::read_volatile(self.0.get()) }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Request<R> {
    id: [u64; 4],
    revision: u64,
    response: *const R,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct FramebufferResponse {
    revision: u64,
    count: u64,
    framebuffers: *const *const Framebuffer,
}

#[repr(C)]
pub struct Framebuffer {
    pub address: *mut u8,
    pub width: u64,
    pub height: u64,
    /// Bytes per line; it can be greater than `width * bpp / 8`.
    pub pitch: u64,
    pub bpp: u16,
    pub memory_model: u8,
    pub red_mask_size: u8,
    pub red_mask_shift: u8,
    pub green_mask_size: u8,
    pub green_mask_shift: u8,
    pub blue_mask_size: u8,
    pub blue_mask_shift: u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct CommandLineResponse {
    revision: u64,
    text: *const c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct PhysicalOffsetResponse {
    revision: u64,
    offset: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct AcpiResponse {
    revision: u64,
    address: *const u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MemoryMapResponse {
    revision: u64,
    count: u64,
    regions: *const &'static MemoryRegion,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ModulesResponse {
    revision: u64,
    count: u64,
    modules: *const *const Module,
}

/// The kernel, as it was in the image.
#[repr(C)]
#[derive(Clone, Copy)]
struct KernelResponse {
    revision: u64,
    file: *const Module,
}

#[repr(C)]
struct Module {
    revision: u64,
    address: *const u8,
    size: u64,
    path: *const c_char,
    text: *const c_char,
}

#[repr(C)]
pub struct MemoryRegion {
    pub base: u64,
    pub length: u64,
    pub kind: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ProcessorsRequest {
    request: Request<ProcessorsResponse>,
    flags: u64,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct ProcessorsResponse {
    revision: u64,
    flags: u32,
    first_apic_id: u32,
    count: u64,
    processors: *const &'static ProcessorInfo,
}

/// A processor. Those that do not boot the system are stopped, watching `entry`.
#[repr(C)]
pub struct ProcessorInfo {
    id: u32,
    pub apic_id: u32,
    reserved: u64,
    entry: AtomicUsize,
    argument: u64,
}

impl ProcessorInfo {
    /// Makes it continue at that function, on a 64 KiB stack of its own.
    pub fn start(&self, entry: unsafe extern "C" fn(*const Self) -> !) {
        self.entry.store(entry as usize, Ordering::SeqCst);
    }
}

pub const MEMORY_USABLE: u64 = 0;
/// The kernel and the files that Limine has loaded.
pub const MEMORY_MODULES: u64 = 6;

const REVISION: u64 = 6;

#[used]
#[unsafe(link_section = ".requests_start")]
static START_MARKER: [u64; 4] = [
    0xf6b8f4b39de7d1ae,
    0xfab91a6940fcb9cf,
    0x785c6ed015d3e316,
    0x181e920a7852b9d9,
];

#[used]
#[unsafe(link_section = ".requests")]
static BASE_REVISION: BootCell<[u64; 3]> = BootCell(UnsafeCell::new([
    0xf9562b2d5c95a6c8,
    0x6a7b384944536bdc,
    REVISION,
]));

#[used]
#[unsafe(link_section = ".requests")]
static FRAMEBUFFER: BootCell<Request<FramebufferResponse>> =
    request(0x9d5827dcd881dd75, 0xa3148604f6fab11b);

#[used]
#[unsafe(link_section = ".requests")]
static COMMAND_LINE: BootCell<Request<CommandLineResponse>> =
    request(0x4b161536e598651e, 0xb390ad4a2f1f303a);

#[used]
#[unsafe(link_section = ".requests")]
static PHYSICAL_OFFSET: BootCell<Request<PhysicalOffsetResponse>> =
    request(0x48dcf1cb8ad2b852, 0x63984e959a98244b);

#[used]
#[unsafe(link_section = ".requests")]
static MEMORY_MAP: BootCell<Request<MemoryMapResponse>> =
    request(0x67cf3d9d378a806f, 0xe304acdfc50c3c62);

#[used]
#[unsafe(link_section = ".requests")]
static ACPI: BootCell<Request<AcpiResponse>> = request(0xc5e77b6b397e7b43, 0x27637845accdcf3c);

/// Where the table that describes the computer (SMBIOS) starts: that of the first versions, and that of
/// the third.
#[repr(C)]
#[derive(Clone, Copy)]
struct ComputerResponse {
    revision: u64,
    old: u64,
    new: u64,
}

#[used]
#[unsafe(link_section = ".requests")]
static COMPUTER: BootCell<Request<ComputerResponse>> =
    request(0x9e9046f11e095391, 0xaa4a520fefbde5ee);

/// The only one with an extra field: it accepts that the local APICs use x2APIC mode.
#[used]
#[unsafe(link_section = ".requests")]
static PROCESSORS: BootCell<ProcessorsRequest> = BootCell(UnsafeCell::new(ProcessorsRequest {
    request: new_request(0x95a67b819a1b857e, 0xa0b61b723b6a73e0),
    flags: 1,
}));

#[used]
#[unsafe(link_section = ".requests_end")]
static END_MARKER: [u64; 2] = [0xadc0e0531bb10d03, 0x9572709f31764c62];

#[used]
#[unsafe(link_section = ".requests")]
static MODULES: BootCell<Request<ModulesResponse>> =
    request(0x3e7e279702be32af, 0xca1c4f3bd1280cee);

#[used]
#[unsafe(link_section = ".requests")]
static KERNEL: BootCell<Request<KernelResponse>> = request(0xad97e90e83f1ed67, 0x31eb5d1c5ff23b69);

#[repr(C)]
#[derive(Clone, Copy)]
struct EfiTableResponse {
    revision: u64,
    address: *const u8,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct EfiMapResponse {
    revision: u64,
    map: *const u8,
    size: u64,
    step: u64,
    version: u32,
}

#[used]
#[unsafe(link_section = ".requests")]
static EFI_TABLE: BootCell<Request<EfiTableResponse>> =
    request(0x5ceba5163eaaf6d6, 0x0a6981610cf65fcc);

#[used]
#[unsafe(link_section = ".requests")]
static EFI_MAP: BootCell<Request<EfiMapResponse>> = request(0x7df62a431d6872d5, 0xa4fcdfb3e57306c8);

const fn request<R>(id_high: u64, id_low: u64) -> BootCell<Request<R>> {
    BootCell(UnsafeCell::new(new_request(id_high, id_low)))
}

const fn new_request<R>(id_high: u64, id_low: u64) -> Request<R> {
    Request {
        id: [0xc7b1dd30df4c8b88, 0x0a82e883a194f07b, id_high, id_low],
        revision: 0,
        response: ptr::null(),
    }
}

/// The bootloader sets the third value to zero if it supports the requested revision.
pub fn base_revision_supported() -> bool {
    BASE_REVISION.read()[2] == 0
}

pub fn framebuffer() -> Option<&'static Framebuffer> {
    // SAFETY: if the pointer is not null, Limine guarantees a valid response that stays in memory
    // as long as the kernel does not reuse the memory of the bootloader.
    unsafe {
        let response = FRAMEBUFFER.read().response.as_ref()?;
        if response.count == 0 {
            return None;
        }
        (*response.framebuffers).as_ref()
    }
}

/// `C:` is kept in memory and no disk is touched, nor the clock of the computer. For computers with
/// something else on their disks.
pub const IN_MEMORY: &str = "memory";
/// The timer is measured as if the computer did not have the oldest clock.
pub const WITHOUT_PIT: &str = "no-pit";
/// What is found is shown before going on, for computers without a serial port.
pub const REPORT: &str = "report";
/// Followed by the commit it has been built from.
pub const COMMIT: &str = "commit=";
/// Followed by the serial number, in hexadecimal, of the volume for records that is in the same image.
pub const RECORDS: &str = "records=";
/// The first sound card is discarded as if it only had the output of the screen, and it is started again
/// as if it were another one.
pub const TWO_CARDS: &str = "two-cards";
/// windrost is put on a disk, and nothing else is done: there is no `C:`.
pub const INSTALL: &str = "install";
/// Followed by the identifier of the partition of `C:`, in a system that starts from its own disk. No
/// other one is looked for.
pub const PARTITION: &str = "partition=";
const OPTIONS: [&str; 8] = [
    IN_MEMORY,
    WITHOUT_PIT,
    REPORT,
    TWO_CARDS,
    INSTALL,
    radeon::ALLOWED,
    radeon::PRETEND,
    radeon::SCREEN,
];

/// Whether it has been started with one of the `OPTIONS`, which go before what to run.
pub fn has(option: &str) -> bool {
    let (options, _) = split_options(whole_command_line());
    options.split(' ').any(|one| one == option)
}

/// What follows an option such as `COMMIT`.
pub fn option(start: &str) -> Option<&'static str> {
    let (options, _) = split_options(whole_command_line());
    options.split(' ').find_map(|one| one.strip_prefix(start))
}

/// What to run, without the options.
pub fn command_line() -> &'static str {
    split_options(whole_command_line()).1
}

fn split_options(line: &'static str) -> (&'static str, &'static str) {
    let mut rest = line;
    while let Some((option, after)) = rest.split_once(' ').or(Some((rest, "")))
        && (OPTIONS.contains(&option)
            || [COMMIT, RECORDS, PARTITION]
                .iter()
                .any(|start| option.starts_with(start)))
    {
        rest = after;
    }
    line.split_at(line.len() - rest.len())
}

/// Text of the `cmdline` option of `limine.conf`.
fn whole_command_line() -> &'static str {
    // SAFETY: as in `framebuffer`.
    unsafe {
        match COMMAND_LINE.read().response.as_ref() {
            Some(response) => text(response.text),
            None => "",
        }
    }
}

/// # Safety
/// It must be null or a Limine text, which ends in a null byte.
unsafe fn text(pointer: *const c_char) -> &'static str {
    if pointer.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .unwrap_or_default()
}

/// Difference between a physical address and the virtual one through which it is accessed.
pub fn physical_offset() -> Option<u64> {
    // SAFETY: as in `framebuffer`.
    unsafe { PHYSICAL_OFFSET.read().response.as_ref() }.map(|r| r.offset)
}

/// `RSDP` structure, which leads to the ACPI tables, if the firmware has them.
pub fn acpi() -> Option<*const u8> {
    // SAFETY: as in `framebuffer`.
    unsafe { ACPI.read().response.as_ref() }.map(|r| r.address)
}

/// The physical address of the start of the SMBIOS table, if there is one: the newest one that it has.
pub fn computer() -> Option<u64> {
    // SAFETY: as in `framebuffer`.
    let response = unsafe { COMPUTER.read().response.as_ref() }?;
    let address = [response.new, response.old]
        .into_iter()
        .find(|&one| one != 0)?;
    // According to the version, it is given as it is or as it is seen through the direct map.
    let offset = physical_offset().unwrap_or_default();
    Some(address.checked_sub(offset).unwrap_or(address))
}

/// `EFI_SYSTEM_TABLE`, if the firmware is UEFI.
pub fn efi_table() -> Option<*const u8> {
    // SAFETY: as in `framebuffer`.
    let response = unsafe { EFI_TABLE.read().response.as_ref() };
    response
        .map(|response| response.address)
        .filter(|address| !address.is_null())
}

/// The memory map of UEFI: where it is, how long it is and how long each region is.
pub fn efi_map() -> Option<(*const u8, usize, usize)> {
    // SAFETY: as in `framebuffer`.
    let response = unsafe { EFI_MAP.read().response.as_ref() }?;
    Some((response.map, response.size as usize, response.step as usize))
}

pub fn memory_map() -> impl Iterator<Item = &'static MemoryRegion> {
    // SAFETY: as in `framebuffer`; `count` is the length of the list.
    let regions = unsafe {
        match MEMORY_MAP.read().response.as_ref() {
            Some(r) => core::slice::from_raw_parts(r.regions, r.count as usize),
            None => &[],
        }
    };
    regions.iter().copied()
}

/// All the processors, including the one that has booted the system.
pub fn processors() -> impl Iterator<Item = &'static ProcessorInfo> {
    // SAFETY: as in `framebuffer`; `count` is the length of the list.
    let processors = unsafe {
        match PROCESSORS.read().request.response.as_ref() {
            Some(r) => core::slice::from_raw_parts(r.processors, r.count as usize),
            None => &[],
        }
    };
    processors.iter().copied()
}

/// The file of the kernel itself.
pub fn kernel() -> Option<&'static [u8]> {
    // SAFETY: as in `framebuffer`, and as with the modules.
    unsafe {
        let file = KERNEL.read().response.as_ref()?.file.as_ref()?;
        Some(core::slice::from_raw_parts(
            file.address,
            file.size as usize,
        ))
    }
}

/// Files that come in the image: where each one is installed and its contents, which start at the
/// beginning of a page.
pub fn modules() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    // SAFETY: as in `framebuffer`; `count` is the length of the list.
    let modules = unsafe {
        match MODULES.read().response.as_ref() {
            Some(r) => core::slice::from_raw_parts(r.modules, r.count as usize),
            None => &[],
        }
    };
    modules.iter().flat_map(|&module| {
        // SAFETY: Limine guarantees that each module is valid.
        unpack(unsafe {
            let module = &*module;
            core::slice::from_raw_parts(module.address, module.size as usize)
        })
    })
}

/// The files that `cargo xtask` has joined into one module (see `packs`, in `xtask/src/main.rs`).
fn unpack(pack: &'static [u8]) -> impl Iterator<Item = (&'static str, &'static [u8])> {
    const PAGE: usize = PAGE_SIZE as usize;
    let end = pack.iter().position(|&byte| byte == 0);
    let end = end.expect("módulo sin lista de archivos");
    let list = str::from_utf8(&pack[..end]).expect("lista de archivos no válida");
    let mut next = (end + 1).next_multiple_of(PAGE);
    list.lines().map(move |line| {
        let (size, path) = line.split_once(' ').expect("archivo sin tamaño");
        let size: usize = size.parse().expect("tamaño no válido");
        let data = &pack[next..][..size];
        next += size.next_multiple_of(PAGE);
        (path, data)
    })
}
