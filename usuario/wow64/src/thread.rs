//! What 32-bit code sees of its thread and of its process: their environment blocks, which FS points to,
//! and its thread-local storage.

use crate::gateway::call_32;
use crate::{low, read, write};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::nt::{Peb, ProcessParameters, Teb, UnicodeString};
use comun::user::Lock;
use comun::wow64::{PEB_32, TEB_32};
use core::arch::asm;

/// Positions of `TEB` in 32 bits.
pub mod teb {
    pub const EXCEPTIONS: u32 = 0;
    pub const STACK_BASE: u32 = 4;
    pub const STACK_LIMIT: u32 = 8;
    pub const FIBER: u32 = 0x10;
    pub const ITSELF: u32 = 0x18;
    pub const PROCESS: u32 = 0x20;
    pub const THREAD: u32 = 0x24;
    pub const TLS: u32 = 0x2C;
    pub const PEB: u32 = 0x30;
    pub const LAST_ERROR: u32 = 0x34;
    /// The first 64 of `TlsAlloc`: some programs go straight there.
    pub const SLOTS: u32 = 0xE10;
}

/// End of the list of exception handlers.
pub const NOBODY: u32 = u32::MAX;
const FIRST_SLOTS: u32 = 64;
/// Images with TLS that fit.
const IMAGES: usize = 1024;

pub fn teb_64() -> *mut Teb {
    let teb: u64;
    // SAFETY: GS always points to the environment block of the thread.
    unsafe {
        asm!("mov {}, gs:[0x30]", out(reg) teb, options(nostack, readonly, preserves_flags));
    }
    teb as *mut Teb
}

pub fn teb_32() -> u32 {
    low(teb_64() as u64 + TEB_32)
}

/// Where the stack of this thread ends, upwards.
pub fn stack_top() -> u32 {
    let top: u64;
    // SAFETY: it is a field of the block of the thread.
    unsafe { asm!("mov {}, gs:[8]", out(reg) top, options(nostack, readonly, preserves_flags)) };
    low(top)
}

pub fn id() -> u32 {
    // SAFETY: the block is always valid.
    unsafe { (*teb_64()).thread_id as u32 }
}

struct Template {
    start: u32,
    initialized: usize,
    size: usize,
    align: usize,
}

/// A live thread, with what it is given and is freed when it ends.
struct Thread {
    /// Its environment block.
    block: u32,
    /// What `TLS` points to: the address of its block of each image.
    table: Vec<u32>,
    rooms: Vec<(usize, Vec<u8>)>,
}

struct State {
    threads: Vec<Thread>,
    /// By number. Those of the images that are no longer loaded leave their place.
    templates: Vec<Option<Template>>,
}

static STATE: Lock<State> = Lock::new(State {
    threads: Vec::new(),
    templates: Vec::new(),
});

impl Template {
    /// A new block, and where it starts in the memory that holds it.
    unsafe fn block(&self) -> (Vec<u8>, u32) {
        let mut room = alloc::vec![0u8; self.size + self.align];
        let at = low(room.as_mut_ptr() as u64).next_multiple_of(self.align as u32);
        let (from, to) = (self.start as u64 as *const u8, at as u64 as *mut u8);
        // SAFETY: they are the first bytes of a block that is this large.
        unsafe { to.copy_from_nonoverlapping(from, self.initialized) };
        (room, at)
    }
}

impl Thread {
    /// Its block of the image with that number.
    unsafe fn add(&mut self, image: usize, template: &Template) {
        let (room, at) = unsafe { template.block() };
        self.rooms.push((image, room));
        // Volatile: who reads it is the code of the program.
        unsafe { self.table.as_mut_ptr().add(image).write_volatile(at) };
    }
}

/// Prepares the block of the current thread. The first time, also that of the process.
pub unsafe extern "system" fn attach() {
    let teb_64 = teb_64();
    let block = teb_32();
    unsafe {
        let peb = low((*teb_64).peb + PEB_32);
        let set = |at: u32, value: u32| write(block + at, value);
        set(teb::EXCEPTIONS, NOBODY);
        set(teb::FIBER, 0x1E00);
        set(teb::ITSELF, block);
        set(teb::PROCESS, (*teb_64).process_id as u32);
        set(teb::THREAD, (*teb_64).thread_id as u32);
        set(teb::PEB, peb);
        let mut thread = Thread {
            block,
            table: alloc::vec![0; IMAGES],
            rooms: Vec::new(),
        };
        let mut state = STATE.lock();
        for (image, template) in state.templates.iter().enumerate() {
            if let Some(template) = template {
                thread.add(image, template);
            }
        }
        set(teb::TLS, low(thread.table.as_ptr() as u64));
        if state.threads.is_empty() && read::<u32>(peb + 8) == 0 {
            fill_process(peb, &*((*teb_64).peb as *const Peb));
        }
        state.threads.push(thread);
        // The usual precision of Windows: 53 bits, and nothing raises an exception.
        let control = 0x27Fu16;
        asm!("fninit", "fldcw word ptr [{}]", in(reg) &control, options(nostack));
    }
    show_error();
}

/// The last thing of a thread: no more 32-bit code runs in it.
pub unsafe extern "system" fn detach() {
    let block = teb_32();
    unsafe { write(block + teb::TLS, 0u32) };
    STATE.lock().threads.retain(|thread| thread.block != block);
}

/// The environment block of the process.
unsafe fn fill_process(peb: u32, own: &Peb) {
    /// `PEB_LDR_DATA`, with its three lists empty.
    fn modules() -> u32 {
        let lists: &mut [u32] = alloc::vec![0u32; 12].leak();
        let start = low(lists.as_ptr() as u64);
        lists[0] = 0x30;
        lists[1] = 1;
        for index in 0..3 {
            let list = 3 + index * 2;
            lists[list] = start + list as u32 * 4;
            lists[list + 1] = start + list as u32 * 4;
        }
        start
    }
    unsafe {
        let field = |at: u64| (own as *const Peb as u64 + at) as *const u32;
        write(peb + 2, (own.flags >> 16) as u8);
        write(peb + 4, NOBODY);
        write(peb + 8, low(own.image_base));
        write(peb + 0x0C, modules());
        write(peb + 0x10, parameters(&*own.parameters));
        write(peb + 0x18, low(own.process_heap));
        write(peb + 0x64, field(Peb::PROCESSORS).read_unaligned());
        // The version and the subsystem go one after another in both.
        for index in 0..6 {
            write(
                peb + 0xA4 + index * 4,
                field(0x118 + index as u64 * 4).read_unaligned(),
            );
        }
    }
}

/// `RTL_USER_PROCESS_PARAMETERS`, for who reads it directly.
unsafe fn parameters(own: &ProcessParameters) -> u32 {
    let block: &mut [u32] = alloc::vec![0u32; 0x2A0 / 4].leak();
    let mut text = |at: usize, text: &UnicodeString| {
        block[at / 4] = text.length as u32 | (text.maximum_length as u32) << 16;
        block[at / 4 + 1] = low(text.buffer as u64);
    };
    text(0x24, &own.current_directory);
    text(0x30, &own.dll_path);
    text(0x38, &own.image_path);
    text(0x40, &own.command_line);
    block[0] = 0x2A0;
    block[1] = 0x2A0;
    // The addresses are already whole.
    block[2] = 1;
    block[4] = own.console as u32;
    block[6] = own.standard_input as u32;
    block[7] = own.standard_output as u32;
    block[8] = own.standard_error as u32;
    block[0x48 / 4] = low(own.environment as u64);
    low(block.as_ptr() as u64)
}

/// Some read the last error directly, and the limits of the stack change as it grows.
pub fn show_error() {
    let own = teb_64();
    let block = teb_32();
    // SAFETY: both blocks are of this thread.
    unsafe {
        write(block + teb::LAST_ERROR, (*own).last_error);
        write(block + teb::STACK_BASE, low((*own).stack_base));
        write(block + teb::STACK_LIMIT, low((*own).stack_limit));
    }
}

/// From `IMAGE_TLS_DIRECTORY32`: start, end, index, functions, zeros and alignment.
pub unsafe extern "system" fn add_tls(directory: u64) {
    let [start, end, index, _, zeros, flags] = unsafe { *(directory as *const [u32; 6]) };
    let initialized = (end - start) as usize;
    let template = Template {
        start,
        initialized,
        size: initialized + zeros as usize,
        align: match flags >> 20 & 15 {
            0 => 16,
            power => (1 << (power - 1)).max(16),
        },
    };
    let mut state = STATE.lock();
    let State { threads, templates } = &mut *state;
    let free = templates.iter().position(Option::is_none);
    let new = free.unwrap_or(templates.len());
    assert!(new < IMAGES, "demasiadas imágenes con TLS");
    for thread in threads {
        // SAFETY: the threads in the list are alive, and their table has room.
        unsafe { thread.add(new, &template) };
    }
    match free {
        Some(_) => templates[new] = Some(template),
        None => templates.push(Some(template)),
    }
    unsafe { write(index, new as u32) };
}

/// The image at that address is going away.
fn remove_tls(base: u32) {
    const HEADERS: u32 = 0x3C;
    const SIZE: u32 = 0x50;
    // SAFETY: it is still loaded.
    let size: u32 = unsafe { read(base + read::<u32>(base + HEADERS) + SIZE) };
    let mut state = STATE.lock();
    let State { threads, templates } = &mut *state;
    for (image, place) in templates.iter_mut().enumerate() {
        let is_its_own = |one: &Template| (base..base + size).contains(&one.start);
        if place.as_ref().is_some_and(is_its_own) {
            *place = None;
            for thread in &mut *threads {
                thread.rooms.retain(|(of, _)| *of != image);
            }
        }
    }
}

pub unsafe extern "system" fn notify(
    base: u64,
    entry: u64,
    callbacks: u64,
    reason: u32,
    reserved: u64,
) -> i32 {
    let arguments = [low(base), reason, reserved as u32];
    unsafe {
        let mut callback = low(callbacks);
        while callback != 0 && read::<u32>(callback) != 0 {
            call_32(read(callback), &arguments);
            callback += 4;
        }
        let result = match entry {
            0 => 1,
            _ => (call_32(low(entry), &arguments) as u8 != 0) as i32,
        };
        const PROCESS_DETACH: u32 = 0;
        // Not when the whole process is the one that ends.
        if reason == PROCESS_DETACH && reserved == 0 {
            remove_tls(low(base));
        }
        result
    }
}

/// The start of the program receives the block of the process, like in Windows.
pub unsafe extern "system" fn run(entry: u64) -> u32 {
    unsafe {
        crate::exports::start();
        let peb = read::<u32>(teb_32() + teb::PEB);
        call_32(low(entry), &[peb]) as u32
    }
}

/// Where a slot of `TlsAlloc` is, if it is one of the first ones.
pub fn slot(index: u32) -> Option<u32> {
    (index < FIRST_SLOTS).then(|| teb_32() + teb::SLOTS + index * 4)
}

/// Those of all the threads start at zero.
pub fn clear_slot(index: u32) {
    if index < FIRST_SLOTS {
        for thread in &STATE.lock().threads {
            // SAFETY: the threads in the list are alive.
            unsafe { write(thread.block + teb::SLOTS + index * 4, 0u32) };
        }
    }
}

/// Something that lasts as long as the process.
pub fn forever<T>(value: T) -> u32 {
    low(Box::leak(Box::new(value)) as *const T as u64)
}
