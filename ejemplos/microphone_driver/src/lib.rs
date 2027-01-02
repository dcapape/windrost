//! `microphone_driver.sys`: the driver of the microphones of AMD (`drivers/amd_microphone`) with a made-up
//! coprocessor, because no virtual machine has one. It only records if everything that the real one needs has
//! been said, and in order. What it gives are numbers that go up, so that whoever records sees what is missing.
//! It is not installed: `microphone_test.exe` loads it as a service.

#![no_std]

#[path = "../../../drivers/amd_microphone/src/acp.rs"]
mod acp;
#[path = "../../test_driver/src/ntoskrnl.rs"]
#[allow(
    dead_code,
    unused_macros,
    reason = "it is shared with those of the tests"
)]
mod ntoskrnl;
#[path = "../../../drivers/amd_microphone/src/offer.rs"]
mod offer;

use acp::{Bus, Chip, PAGE, REGISTERS, Raw, SIZE};
use core::cell::Cell;
use core::ptr::null_mut;
use ntoskrnl::*;
use offer::Recorder;

const FRAME: u64 = size_of::<Raw>() as u64;
/// What its count says at first: it soon needs more than 32 bits.
const FIRST: u64 = 0xFFFF_0000;

#[link(name = "ntoskrnl.exe", kind = "raw-dylib", modifiers = "+verbatim")]
unsafe extern "win64" {
    fn KeQueryInterruptTime() -> u64;
    fn MmAllocateContiguousMemory(size: u64, highest: u64) -> *mut u8;
    fn MmFreeContiguousMemory(memory: *mut u8);
    fn MmGetPhysicalAddress(memory: *const u8) -> u64;
}

/// What the real one would do with each register.
struct MadeUp {
    registers: [Cell<u32>; REGISTERS / 4],
    data: *mut Raw,
    /// When it started to record, in units of 100 ns.
    since: Cell<u64>,
    /// How many frames it has written since then, and in all.
    written: Cell<u64>,
    count: Cell<u64>,
}

impl MadeUp {
    fn at(&self, register: usize) -> u32 {
        self.registers[register / 4].get()
    }

    fn set(&self, register: usize, value: u32) {
        self.registers[register / 4].set(value);
    }

    /// Whether it knows everything that it needs to record.
    fn is_ready(&self) -> bool {
        let is_on = self.at(0x1028) == 0 && self.at(0x1004) == 1 && self.at(0x102C) == 3;
        let is_out_of_reset = self.at(0x1000) == 0;
        let sees_table = self.at(0x0C04) == 0x8380_0000 && self.at(0x0C00) == 2;
        let has_ring = self.at(0x2C0C) == 0x0400_0000 && self.at(0x2C10) == SIZE as u32;
        let has_format = self.at(0x2C28) == 0 && self.at(0x2C2C) == 2 && self.at(0x2C60) == 7;
        let has_pages = (0..SIZE / PAGE).all(|page| {
            let entry = 0x1_0000 + page * 8;
            let place = u64::from(self.at(entry + 4)) << 32 | u64::from(self.at(entry));
            let own = self.data.cast::<u8>().wrapping_add(page * PAGE);
            place == unsafe { MmGetPhysicalAddress(own) } | 1 << 63
        });
        let is_listening = self.at(0x2C04) == 1 && self.at(0x0C40) == 1;
        is_on
            && is_out_of_reset
            && sees_table
            && has_ring
            && has_format
            && has_pages
            && is_listening
    }

    /// Writes what it has heard until now.
    fn go_on(&self) {
        const IS_COPYING: u32 = 2;
        if self.at(0x2C08) & IS_COPYING == 0 {
            return;
        }
        let passed = unsafe { KeQueryInterruptTime() } - self.since.get();
        let now = passed * 48_000 / 10_000_000;
        for index in self.written.get()..now {
            // Never a silence.
            let own = (index % 30_000) as i32 + 1;
            let place = (index % (SIZE as u64 / FRAME)) as usize;
            // What is under the 16 bits that are kept is not looked at.
            let frame = [own << 16 | 0x1234, -own << 16 | 0x1234];
            unsafe { self.data.add(place).write_volatile(frame) };
        }
        let new = now - self.written.replace(now);
        self.count.set(self.count.get() + new * FRAME);
    }
}

// SAFETY: windrost calls one at a time.
unsafe impl Bus for MadeUp {
    fn read(&self, register: usize) -> u32 {
        match register {
            0x2C18 => {
                self.go_on();
                (self.count.get() >> 32) as u32
            }
            0x2C1C => self.count.get() as u32,
            _ => self.at(register),
        }
    }

    fn write(&self, register: usize, value: u32) {
        match register {
            // Each thing forgets what it had to.
            0x1000 if value == 1 => {
                self.registers[0x2C04 / 4..]
                    .iter()
                    .for_each(|one| one.set(0));
                self.set(0x1000, 0x0001_0001);
            }
            0x1024 if value == 1 => self.set(0x1028, 0),
            0x2C08 if value == 1 => {
                let is_ready = self.is_ready();
                self.set(0x2C08, if is_ready { 3 } else { 1 });
                self.since.set(unsafe { KeQueryInterruptTime() });
                self.written.set(0);
            }
            0x2C08 => {
                self.go_on();
                self.set(0x2C08, 0);
            }
            _ => self.set(register, value),
        }
    }

    fn wait(&self, _: u32) {}
}

struct Own {
    recorder: Recorder<MadeUp>,
    microphone: u64,
}

// The one that `core` asks for, which is never called.
core::arch::global_asm!(".globl rust_eh_personality", "rust_eh_personality:", "ud2");

#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(0xE2, 0, 0, 0, 0) };
    loop {}
}

static mut OWN: *mut Own = null_mut();

unsafe extern "win64" fn unload(_: *mut Driver) {
    unsafe {
        offer::let_go((*OWN).microphone);
        MmFreeContiguousMemory((*OWN).recorder.data.cast_mut().cast());
        MmFreeContiguousMemory(OWN.cast());
    }
}

/// Where it starts.
///
/// # Safety
///
/// Only the kernel calls it, once.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(driver: *mut Driver, _: *const UnicodeString) -> i32 {
    unsafe {
        let data = MmAllocateContiguousMemory(SIZE as u64, u32::MAX.into());
        let own =
            MmAllocateContiguousMemory(size_of::<Own>() as u64, u32::MAX.into()).cast::<Own>();
        if data.is_null() || own.is_null() {
            return INSUFFICIENT_RESOURCES;
        }
        let bus = MadeUp {
            registers: [const { Cell::new(0) }; REGISTERS / 4],
            data: data.cast(),
            since: Cell::new(0),
            written: Cell::new(0),
            count: Cell::new(FIRST),
        };
        // It is turned off, and its pins are for microphones.
        bus.set(0x1028, 2);
        bus.set(0x1440, 4);
        own.write(Own {
            recorder: Recorder {
                chip: Chip::new(bus, MmGetPhysicalAddress(data)),
                data: data.cast_const().cast(),
            },
            microphone: 0,
        });
        let result = match (*own).recorder.chip.has_microphones() {
            Ok(true) => offer::offer(&raw mut (*own).recorder),
            _ => Err(DEVICE_NOT_READY),
        };
        match result {
            Ok(id) => (*own).microphone = id,
            Err(status) => {
                MmFreeContiguousMemory(data);
                MmFreeContiguousMemory(own.cast());
                return status;
            }
        }
        OWN = own;
        (*driver).unload = Some(unload);
    }
    SUCCESS
}
