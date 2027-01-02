//! The cards that go inside the computer, by PCI Express or by PCI.

use crate::device::Found;
use crate::{host, say};
use core::ffi::c_void;
use core::sync::atomic::{Ordering, fence};
use wifi::apart::{NO_WINDOW, Opened, Wanted, code};
use wifi_card::{Clock, Slot};

/// Some registers of the card, or memory of its own.
#[derive(Clone, Copy)]
pub struct Window {
    address: u64,
    pub size: u64,
}

impl Window {
    pub fn read<T: Copy>(&self, at: u32) -> T {
        // SAFETY: the kernel has mapped them, and the libraries only ask for those of their card.
        unsafe { ((self.address + u64::from(at)) as *const T).read_volatile() }
    }

    /// Everything that has been stored is seen by the card before this.
    pub fn write<T: Copy>(&mut self, at: u32, value: T) {
        fence(Ordering::SeqCst);
        // SAFETY: as in `read`.
        unsafe { ((self.address + u64::from(at)) as *mut T).write_volatile(value) };
    }
}

/// A card, with what it shares with the computer. When it is dropped, the card can no longer reach it.
pub struct Board {
    device: *mut c_void,
    opened: Opened,
    size: usize,
    pub registers: Window,
}

// SAFETY: only one thread has it at a time, and the kernel waits for all of them before it lets go of
// the device.
unsafe impl Send for Board {}

impl Board {
    /// With so much memory, and with so many of its registers, which are in one of its windows. `second`:
    /// another window, which is wanted whole.
    pub fn open(
        found: &Found,
        memory: usize,
        window: u8,
        registers: u64,
        second: Option<u8>,
    ) -> Option<Self> {
        let wanted = Wanted {
            memory,
            registers,
            window,
            second: second.unwrap_or(NO_WINDOW),
        };
        let mut opened = Opened::default();
        // SAFETY: both last until it returns.
        match unsafe { (host::get().open_pci)(found.device, &wanted, &mut opened) } {
            code::DONE => Some(Self {
                device: found.device,
                opened,
                size: memory,
                registers: Window {
                    address: opened.registers,
                    size: registers,
                },
            }),
            code::NO_MEMORY => {
                say!("Wifi: no hay memoria para la tarjeta");
                None
            }
            _ => {
                say!("Wifi: la tarjeta no dice dónde están sus registros");
                None
            }
        }
    }

    pub fn second(&self) -> Window {
        Window {
            address: self.opened.second,
            size: self.opened.second_size,
        }
    }

    pub fn configuration(&self, at: u8) -> u32 {
        // SAFETY: the device lasts longer than this.
        unsafe { (host::get().configuration)(self.device, at) }
    }

    pub fn set_configuration(&mut self, at: u8, value: u32) {
        // SAFETY: as above.
        unsafe { (host::get().set_configuration)(self.device, at, value) };
    }

    /// What its card needs, of `wifi::apart::need`.
    pub fn prepare(&self, what: u32) {
        // SAFETY: as above.
        unsafe { (host::get().prepare)(self.device, what) };
    }

    fn place<T>(&self, at: usize, size: usize) -> *mut T {
        assert!(
            at.checked_add(size).is_some_and(|end| end <= self.size),
            "fuera de la memoria"
        );
        (self.opened.memory + at as u64) as *mut T
    }
}

impl Drop for Board {
    fn drop(&mut self) {
        // SAFETY: nobody else has it.
        unsafe { (host::get().close_pci)(self.device, &self.opened) };
    }
}

impl Slot for Board {
    fn read(&mut self, register: u32) -> u32 {
        self.registers.read(register)
    }

    fn write(&mut self, register: u32, value: u32) {
        self.registers.write(register, value);
    }

    fn address(&self) -> u32 {
        // It is among the first four gigabytes.
        self.opened.address as u32
    }

    fn word(&mut self, at: usize) -> u32 {
        // SAFETY: it is within the memory.
        let value = unsafe { self.place::<u32>(at, 4).read_volatile() };
        fence(Ordering::SeqCst);
        value
    }

    fn set_word(&mut self, at: usize, value: u32) {
        fence(Ordering::SeqCst);
        // SAFETY: it is within the memory.
        unsafe { self.place::<u32>(at, 4).write_volatile(value) };
    }

    fn load(&mut self, at: usize, target: &mut [u8]) {
        // SAFETY: it is within the memory, and the card has finished with it.
        unsafe {
            self.place::<u8>(at, target.len())
                .copy_to_nonoverlapping(target.as_mut_ptr(), target.len())
        };
    }

    fn store(&mut self, at: usize, data: &[u8]) {
        // SAFETY: as in `load`.
        unsafe {
            self.place::<u8>(at, data.len())
                .copy_from_nonoverlapping(data.as_ptr(), data.len())
        };
    }
}

impl Clock for Board {
    fn now(&self) -> u64 {
        host::now()
    }

    fn rest(&mut self, waited: u64) {
        host::rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        host::sleep(milliseconds);
    }
}

/// For a type of a driver that has a `Board` as its first field: the libraries of some makers want more
/// than others of the place where a card is.
#[macro_export]
macro_rules! slot {
    ($type:ty) => {
        impl wifi_card::Slot for $type {
            fn read(&mut self, register: u32) -> u32 {
                self.0.read(register)
            }

            fn write(&mut self, register: u32, value: u32) {
                self.0.write(register, value);
            }

            fn address(&self) -> u32 {
                self.0.address()
            }

            fn word(&mut self, at: usize) -> u32 {
                self.0.word(at)
            }

            fn set_word(&mut self, at: usize, value: u32) {
                self.0.set_word(at, value);
            }

            fn load(&mut self, at: usize, target: &mut [u8]) {
                self.0.load(at, target);
            }

            fn store(&mut self, at: usize, data: &[u8]) {
                self.0.store(at, data);
            }
        }

        $crate::clock!($type);
    };
}

#[macro_export]
macro_rules! clock {
    ($type:ty) => {
        impl wifi_card::Clock for $type {
            fn now(&self) -> u64 {
                $crate::now()
            }

            fn rest(&mut self, waited: u64) {
                $crate::rest(waited);
            }

            fn sleep(&mut self, milliseconds: u64) {
                $crate::sleep(milliseconds);
            }
        }
    };
}
