//! La parte del protocolo de arranque Limine que usa el núcleo.
//! Especificación: https://github.com/limine-bootloader/limine-protocol

use crate::memory::PAGE_SIZE;
use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char};
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering};

/// Memoria que el arrancador modifica antes de saltar al núcleo.
#[repr(transparent)]
struct BootCell<T>(UnsafeCell<T>);

// SAFETY: solo la escribe el arrancador, antes de que se ejecute el núcleo.
unsafe impl<T> Sync for BootCell<T> {}

impl<T: Copy> BootCell<T> {
    fn read(&self) -> T {
        // SAFETY: volátil, para que el compilador no suponga el valor inicial.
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
    /// Bytes por línea; puede ser mayor que `width * bpp / 8`.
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

/// Un procesador. Los que no arrancan el sistema están parados, mirando `entry`.
#[repr(C)]
pub struct ProcessorInfo {
    id: u32,
    pub apic_id: u32,
    reserved: u64,
    entry: AtomicUsize,
    argument: u64,
}

impl ProcessorInfo {
    /// Hace que siga por esa función, en una pila propia de 64 KiB.
    pub fn start(&self, entry: unsafe extern "C" fn(*const Self) -> !) {
        self.entry.store(entry as usize, Ordering::SeqCst);
    }
}

pub const MEMORY_USABLE: u64 = 0;
/// El núcleo y los archivos que ha cargado Limine.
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

/// La única con un campo de más: admite que los APIC locales usen el modo x2APIC.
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

/// El arrancador pone a cero el tercer valor si admite la revisión pedida.
pub fn base_revision_supported() -> bool {
    BASE_REVISION.read()[2] == 0
}

pub fn framebuffer() -> Option<&'static Framebuffer> {
    // SAFETY: si el puntero no es nulo, Limine garantiza una respuesta válida que
    // sigue en memoria mientras el núcleo no reutilice la del arrancador.
    unsafe {
        let response = FRAMEBUFFER.read().response.as_ref()?;
        if response.count == 0 {
            return None;
        }
        (*response.framebuffers).as_ref()
    }
}

/// Texto de la opción `cmdline` de `limine.conf`.
pub fn command_line() -> &'static str {
    // SAFETY: igual que en `framebuffer`.
    unsafe {
        match COMMAND_LINE.read().response.as_ref() {
            Some(response) => text(response.text),
            None => "",
        }
    }
}

/// # Safety
/// Debe ser nulo o un texto de Limine, que acaba en un byte nulo.
unsafe fn text(pointer: *const c_char) -> &'static str {
    if pointer.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(pointer) }
        .to_str()
        .unwrap_or_default()
}

/// Diferencia entre una dirección física y la virtual por la que se accede a ella.
pub fn physical_offset() -> Option<u64> {
    // SAFETY: igual que en `framebuffer`.
    unsafe { PHYSICAL_OFFSET.read().response.as_ref() }.map(|r| r.offset)
}

/// Estructura `RSDP`, por la que se llega a las tablas ACPI, si el firmware las tiene.
pub fn acpi() -> Option<*const u8> {
    // SAFETY: igual que en `framebuffer`.
    unsafe { ACPI.read().response.as_ref() }.map(|r| r.address)
}

pub fn memory_map() -> impl Iterator<Item = &'static MemoryRegion> {
    // SAFETY: igual que en `framebuffer`; `count` es la longitud de la lista.
    let regions = unsafe {
        match MEMORY_MAP.read().response.as_ref() {
            Some(r) => core::slice::from_raw_parts(r.regions, r.count as usize),
            None => &[],
        }
    };
    regions.iter().copied()
}

/// Todos los procesadores, incluido el que ha arrancado el sistema.
pub fn processors() -> impl Iterator<Item = &'static ProcessorInfo> {
    // SAFETY: igual que en `framebuffer`; `count` es la longitud de la lista.
    let processors = unsafe {
        match PROCESSORS.read().request.response.as_ref() {
            Some(r) => core::slice::from_raw_parts(r.processors, r.count as usize),
            None => &[],
        }
    };
    processors.iter().copied()
}

/// Archivos que vienen en la imagen: dónde se instala cada uno y su contenido, que empieza al
/// principio de una página.
pub fn modules() -> impl Iterator<Item = (&'static str, &'static [u8])> {
    // SAFETY: igual que en `framebuffer`; `count` es la longitud de la lista.
    let modules = unsafe {
        match MODULES.read().response.as_ref() {
            Some(r) => core::slice::from_raw_parts(r.modules, r.count as usize),
            None => &[],
        }
    };
    modules.iter().flat_map(|&module| {
        // SAFETY: Limine garantiza que cada módulo es válido.
        unpack(unsafe {
            let module = &*module;
            core::slice::from_raw_parts(module.address, module.size as usize)
        })
    })
}

/// Los archivos que `cargo xtask` ha juntado en un módulo (ver `packs`, en `xtask/src/main.rs`).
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
