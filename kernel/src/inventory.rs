//! What there is in the computer and which driver takes care of each thing, for the programs that ask:
//! the Device Manager and those that use `setupapi`. Each driver says here what it has started; what
//! nobody says anything about has no driver.

use crate::arch::pci::{self, Device as Pci};
use crate::sync::Mutex;
use crate::{limine, serial};
use alloc::vec::Vec;
use comun::device::{Device, function, kind, put_text, state};

/// Those that are always there, and those of each USB controller, by its place.
struct Inventory {
    fixed: Vec<Device>,
    plugged: Vec<(u32, Vec<Device>)>,
}

static ALL: Mutex<Inventory> = Mutex::new(Inventory {
    fixed: Vec::new(),
    plugged: Vec::new(),
});

/// Before any driver starts: it looks at how much each region takes up.
pub fn init() {
    let mut fixed: Vec<Device> = pci::devices().map(describe).collect();
    // What the bootloader has left drawing.
    if let Some(screen) = limine::framebuffer() {
        fixed.push(Device {
            kind: kind::SCREEN,
            state: state::WORKS,
            ..Device::EMPTY
        });
        let place =
            (screen.address as u64).wrapping_sub(crate::memory::phys_to_virt::<u8>(0) as u64);
        let is_it = |device: &&mut Device| {
            const DISPLAY: u32 = 0x03;
            let holds = |region: &comun::device::Region| {
                region.is_ports == 0 && (region.start..region.start + region.size).contains(&place)
            };
            device.class >> 16 == DISPLAY && device.regions.iter().any(holds)
        };
        if let Some(card) = fixed.iter_mut().find(is_it) {
            card.state = state::WORKS;
            card.set_driver("framebuffer");
        }
    }
    ALL.lock().fixed = fixed;
    add_serial(1, serial::is_present());
}

/// The "line" of a device that interrupts with messages: they are negative, as in Windows.
const BY_MESSAGE: u32 = -2_i32 as u32;

fn line_of(device: Pci) -> u32 {
    let line = device.line().filter(|&line| line != 0xFF);
    line.map_or(comun::device::NONE, u32::from)
}

fn describe(device: Pci) -> Device {
    let ((vendor, product), (class, revision)) = (device.id(), device.whole_class());
    Device {
        kind: kind::PCI,
        place: device.number(),
        vendor,
        product,
        class,
        revision: revision.into(),
        subsystem: device.subsystem(),
        line: line_of(device),
        regions: device.regions(),
        behind: device.behind().unwrap_or(comun::device::NONE),
        ..Device::EMPTY
    }
}

/// A driver has started that device.
pub fn attach(device: Pci, driver: &str) {
    set(device, driver, state::WORKS);
}

/// A driver knows that device, and has not been able to start it.
pub fn fail(device: Pci, driver: &str) {
    set(device, driver, state::FAILED);
}

/// The same, with a driver of Windows.
pub fn attach_foreign(device: Pci, driver: &str, has_messages: bool) {
    set(device, driver, state::WORKS);
    set_foreign(device, function::FOREIGN);
    if has_messages {
        set_line(device, BY_MESSAGE);
    }
}

pub fn fail_foreign(device: Pci, driver: &str) {
    set(device, driver, state::FAILED);
    set_foreign(device, function::FOREIGN);
}

/// Its driver has left it.
pub fn detach(device: Pci) {
    set(device, "", state::UNKNOWN);
    set_foreign(device, 0);
    set_line(device, line_of(device));
}

fn set_foreign(device: Pci, functions: u32) {
    change(device, |one| one.functions = functions);
}

fn set_line(device: Pci, line: u32) {
    change(device, |one| one.line = line);
}

fn change(device: Pci, action: impl FnOnce(&mut Device)) {
    let mut all = ALL.lock();
    let is_it = |one: &&mut Device| one.kind == kind::PCI && one.place == device.number();
    if let Some(one) = all.fixed.iter_mut().find(is_it) {
        action(one);
    }
}

/// The PCI device of that place.
pub fn find(place: u32) -> Option<Device> {
    let all = ALL.lock();
    let is_it = |one: &&Device| one.kind == kind::PCI && one.place == place;
    all.fixed.iter().find(is_it).copied()
}

fn set(device: Pci, driver: &str, state: u32) {
    let mut all = ALL.lock();
    let is_it = |one: &&mut Device| one.kind == kind::PCI && one.place == device.number();
    if let Some(one) = all.fixed.iter_mut().find(is_it) {
        one.state = state;
        one.set_driver(driver);
    }
}

/// One of those that are not found on any bus.
pub fn add(kind: u32, driver: &str) {
    add_whole(
        Device {
            kind,
            state: state::WORKS,
            ..Device::EMPTY
        },
        driver,
    );
}

pub fn add_serial(number: u32, is_there: bool) {
    if is_there {
        let port = Device {
            kind: kind::SERIAL,
            state: state::WORKS,
            place: number,
            ..Device::EMPTY
        };
        add_whole(port, "serial");
    }
}

/// The touchpad, with its two numbers.
pub fn add_touchpad(vendor: u16, product: u16) {
    let touchpad = Device {
        kind: kind::TOUCHPAD,
        state: state::WORKS,
        vendor,
        product,
        ..Device::EMPTY
    };
    add_whole(touchpad, "i2c-hid");
}

/// A disk, with the name that it gives itself. Its controller is the one of that driver.
pub fn add_disk(controller: Option<Pci>, name: &[u8], sectors: u64) {
    let mut disk = Device {
        kind: kind::DISK,
        state: state::WORKS,
        controller: controller.map_or(comun::device::NONE, Pci::number),
        size: sectors * crate::fs::SECTOR as u64,
        ..Device::EMPTY
    };
    // They are always written with plain letters.
    let name: alloc::string::String = name
        .iter()
        .map(|&byte| {
            if byte.is_ascii_graphic() {
                byte as char
            } else {
                ' '
            }
        })
        .collect();
    put_text(&mut disk.name, &name);
    add_whole(disk, "disk");
}

fn add_whole(mut device: Device, driver: &str) {
    device.set_driver(driver);
    ALL.lock().fixed.push(device);
}

/// What is plugged into a USB controller now.
pub fn set_plugged(controller: u32, devices: Vec<Device>) {
    let plugged = &mut ALL.lock().plugged;
    plugged.retain(|one| one.0 != controller);
    plugged.push((controller, devices));
}

pub fn all() -> Vec<Device> {
    let all = ALL.lock();
    let plugged = all.plugged.iter().flat_map(|one| &one.1);
    all.fixed.iter().chain(plugged).copied().collect()
}
