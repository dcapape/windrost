//! What the drivers of the devices that work with memory have in common: their registers, the memory
//! they read and write on their own, and waiting for them.

use crate::arch::pci::Device;
use crate::arch::{cpu, lines, messages};
use crate::memory::paging::{self, NO_CACHE, NO_EXECUTE, WRITE};
use crate::memory::{DEVICES_BASE, OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use crate::scheduler::{self, WaitFor};
use crate::time;
use alloc::boxed::Box;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering};

/// Where the registers of the next device go.
static NEXT: AtomicU64 = AtomicU64::new(DEVICES_BASE);

/// A region of registers in memory.
#[derive(Clone, Copy)]
pub struct Registers(u64);

impl Registers {
    /// Maps part of one of the regions of a device. It is for good.
    pub fn map(
        device: Device,
        bar: u8,
        offset: u64,
        size: u64,
    ) -> Result<Option<Self>, OutOfMemory> {
        let Some(region) = device.memory(bar) else {
            return Ok(None);
        };
        Self::map_at(region + offset, size).map(Some)
    }

    /// Maps those of a device that is always in the same place. It is for good.
    pub fn map_at(start: u64, size: u64) -> Result<Self, OutOfMemory> {
        let within = start % PAGE_SIZE;
        let length = (within + size).next_multiple_of(PAGE_SIZE);
        let place = NEXT.fetch_add(length, Ordering::Relaxed);
        for at in (0..length).step_by(PAGE_SIZE as usize) {
            paging::map(
                paging::current_root(),
                place + at,
                start - within + at,
                WRITE | NO_EXECUTE | NO_CACHE,
            )?;
        }
        Ok(Self(place + within))
    }

    /// Those that start further on.
    pub fn from(self, offset: u64) -> Self {
        Self(self.0 + offset)
    }

    pub fn read<T: Copy>(self, register: u64) -> T {
        // SAFETY: `map` has mapped them, and each driver only asks for those of its device.
        unsafe { ptr::read_volatile((self.0 + register) as *const T) }
    }

    pub fn write<T: Copy>(self, register: u64, value: T) {
        // SAFETY: as in `read`.
        unsafe { ptr::write_volatile((self.0 + register) as *mut T, value) };
    }

    /// In two halves: not all the devices take the eight bytes at once.
    pub fn write_long(self, register: u64, value: u64) {
        self.write(register, value as u32);
        self.write(register + 4, (value >> 32) as u32);
    }
}

/// Maps the registers of a device in a place that is always the same. Those of another one may have been
/// there before, which is no longer used.
pub fn map_in_place(base: u64, start: u64, size: u64) -> Result<(), OutOfMemory> {
    let root = paging::current_root();
    for offset in (0..size).step_by(PAGE_SIZE as usize) {
        let (virt, phys) = (base + offset, start + offset);
        match paging::translate(root, virt) {
            Some(known) if known == phys => continue,
            // SAFETY: whoever used the other one has finished with it.
            Some(_) => _ = unsafe { paging::unmap(root, virt) },
            None => {}
        }
        paging::map(root, virt, phys, WRITE | NO_EXECUTE | NO_CACHE)?;
    }
    Ok(())
}

/// Memory in a row that a device reads and writes. It is only given back with `free`: the device may
/// still be touching it.
#[derive(Clone, Copy)]
pub struct Shared {
    pub address: u64,
    size: usize,
}

impl Shared {
    pub fn new(size: usize) -> Result<Self, OutOfMemory> {
        let pages = size.div_ceil(PAGE_SIZE as usize);
        Ok(Self {
            address: frames::allocate_together(pages)?,
            size: pages * PAGE_SIZE as usize,
        })
    }

    /// Gives it back.
    ///
    /// # Safety
    /// Neither the device nor any copy of this touches it again.
    pub unsafe fn free(self) {
        // SAFETY: it was allocated in `new`, and the caller guarantees the rest.
        unsafe { frames::free_together(self.address, self.size / PAGE_SIZE as usize) };
    }

    /// Whether the devices with 32-bit addresses can reach it.
    pub fn is_low(&self) -> bool {
        self.address + self.size as u64 <= 1 << 32
    }

    fn place<T>(&self, offset: usize) -> *mut T {
        assert!(offset + size_of::<T>() <= self.size, "fuera de la memoria");
        phys_to_virt::<u8>(self.address + offset as u64).cast()
    }

    pub fn read<T: Copy>(&self, offset: usize) -> T {
        // SAFETY: it is within the memory, and what is there is made of integers.
        unsafe { self.place::<T>(offset).read_volatile() }
    }

    pub fn write<T: Copy>(&self, offset: usize, value: T) {
        // SAFETY: as in `read`.
        unsafe { self.place::<T>(offset).write_volatile(value) };
    }

    pub fn fill(&self, offset: usize, data: &[u8]) {
        assert!(offset + data.len() <= self.size, "fuera de la memoria");
        // SAFETY: it fits, and the device has finished with it.
        unsafe {
            self.place::<u8>(offset)
                .copy_from_nonoverlapping(data.as_ptr(), data.len())
        };
    }

    pub fn copy_to(&self, offset: usize, target: &mut [u8]) {
        assert!(offset + target.len() <= self.size, "fuera de la memoria");
        // SAFETY: as in `fill`.
        unsafe {
            self.place::<u8>(offset)
                .copy_to_nonoverlapping(target.as_mut_ptr(), target.len())
        };
    }
}

/// How the interrupts of a device arrive.
#[derive(Clone, Copy)]
enum Source {
    Line(u8),
    Message(messages::Message),
}

impl Source {
    /// Whether they are known to arrive.
    fn works(self) -> bool {
        match self {
            Self::Line(line) => lines::works(line),
            Self::Message(message) => message.works(),
        }
    }
}

/// The interrupts of a device that is given something to do and waited for.
pub struct Bell {
    source: Option<Source>,
    /// How many times it has rung.
    count: &'static AtomicU64,
}

impl Bell {
    /// `attend` says whether the device has interrupted, and makes it stop until it is asked again.
    pub fn new(device: Device, attend: impl Fn() -> bool + Send + 'static) -> Self {
        let (count, ring) = Self::counter();
        let attend = move || {
            let is_own = attend();
            if is_own {
                ring();
            }
            is_own
        };
        Self {
            source: lines::listen(device, Box::new(attend)).map(Source::Line),
            count,
        }
    }

    /// For a device that can interrupt with messages, which are only its own. `None` if it cannot: then
    /// `new` has to be used.
    pub fn with_messages(
        device: Device,
        attend: impl Fn() + Send + 'static,
    ) -> Result<Option<Self>, OutOfMemory> {
        let (count, ring) = Self::counter();
        let attend = move || {
            attend();
            ring();
        };
        let message = messages::listen(device, Box::new(attend))?;
        Ok(message.map(|message| Self {
            source: Some(Source::Message(message)),
            count,
        }))
    }

    fn counter() -> (&'static AtomicU64, impl Fn() + Send + 'static) {
        // As long as the system: nobody stops listening to a device.
        let count: &AtomicU64 = Box::leak(Box::new(AtomicU64::new(0)));
        let ring = move || {
            count.fetch_add(1, Ordering::Relaxed);
            scheduler::wake(count.as_ptr() as usize);
        };
        (count, ring)
    }

    /// For whoever waits for something that another thread has already seen done.
    pub fn ring(&self) {
        self.count.fetch_add(1, Ordering::Relaxed);
        scheduler::wake(self.count.as_ptr() as usize);
    }

    /// Like the function `wait`, but resting until the device interrupts, if it is known that its
    /// interrupts arrive. `ask` makes it interrupt when it finishes, or right away if it already has.
    pub fn wait(&self, ms: u64, ask: impl Fn(), mut is_done: impl FnMut() -> bool) -> bool {
        /// An interrupt may be lost: with this one, it is only noticed as a delay.
        const LONGEST: u64 = scheduler::TICKS_PER_SECOND / 10;
        if hurry(&mut is_done) {
            return true;
        }
        let Some(source) = self.source.filter(|_| cpu::interrupts_enabled()) else {
            return wait(ms, is_done);
        };
        let limit = scheduler::deadline(ms);
        loop {
            let seen = self.count.load(Ordering::Relaxed);
            ask();
            if is_done() {
                return true;
            }
            if !source.works() {
                return wait(ms, is_done);
            }
            let now = scheduler::ticks();
            if now >= limit {
                return false;
            }
            let key = WaitFor::Key(self.count.as_ptr() as usize);
            scheduler::block(key, Some(limit.min(now + LONGEST)), || {
                self.count.load(Ordering::Relaxed) == seen
            });
        }
    }
}

/// Insists for a moment: most things take less than giving up the CPU.
fn hurry(is_done: &mut impl FnMut() -> bool) -> bool {
    const HURRY: i64 = 1000; // 100 µs
    let start = time::uptime();
    while time::uptime() - start < HURRY {
        if is_done() {
            return true;
        }
        core::hint::spin_loop();
    }
    false
}

/// Waits for a device to do something, up to a time. Returns whether it has done it.
///
/// They usually take less than giving up the CPU, and it is given up if they do not.
pub fn wait(ms: u64, mut is_done: impl FnMut() -> bool) -> bool {
    const TURNS: usize = 200;
    let start = time::uptime();
    if hurry(&mut is_done) {
        return true;
    }
    if !cpu::interrupts_enabled() {
        // Nobody else can work meanwhile.
        const UNITS_PER_MS: i64 = 10_000;
        while time::uptime() - start < ms as i64 * UNITS_PER_MS {
            if is_done() {
                return true;
            }
            core::hint::spin_loop();
        }
        return is_done();
    }
    for _ in 0..TURNS {
        if is_done() {
            return true;
        }
        scheduler::yield_now();
    }
    let limit = scheduler::deadline(ms);
    while scheduler::ticks() < limit {
        if is_done() {
            return true;
        }
        scheduler::sleep_ms(1);
    }
    is_done()
}
