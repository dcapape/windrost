//! What there is in the computer and which driver takes care of each thing, for the programs that ask:
//! the Device Manager and those that use `setupapi`. Each driver says here what it has started; what
//! nobody says anything about has no driver.

use crate::arch::pci::{self, Device as Pci};
use crate::sync::Mutex;
use crate::{kept, limine, serial};
use ::usb::Place;
use alloc::vec::Vec;
use comun::device::{Device, function, kind, put_text, state};
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Those that are always there, and those of each USB controller, by its place.
struct Inventory {
    fixed: Vec<Device>,
    plugged: Vec<(u32, Vec<Device>)>,
}

static ALL: Mutex<Inventory> = Mutex::new(Inventory {
    fixed: Vec::new(),
    plugged: Vec::new(),
});

/// Those that somebody has disabled, whether they are plugged in or not. Only what they are known by
/// counts.
static DISABLED: Mutex<Vec<Device>> = Mutex::new(Vec::new());

/// How many times something has changed in them.
static CHANGES: AtomicU64 = AtomicU64::new(0);

/// Another number each time that a device comes, goes, or is in another state.
pub fn changes() -> u64 {
    CHANGES.load(Relaxed)
}

/// Where they are kept.
const NAME: &str = "dispositivos";

/// The drivers that know how to leave their device.
#[derive(Clone, Copy, PartialEq)]
pub enum Group {
    Network,
    Sound,
    Usb,
}

pub fn group(device: &Device) -> Option<Group> {
    match device.driver() {
        _ if device.functions & function::FOREIGN != 0 => None,
        "e1000" | "rtl8169" | "virtio-net" | "pcnet" => Some(Group::Network),
        "hda" | "ac97" => Some(Group::Sound),
        "xhci" => Some(Group::Usb),
        _ => None,
    }
}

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

/// What is kept of each one: the kind, the place, the controller, who it is, the driver and the serial
/// number.
const NUMBERS: usize = 24;

/// Whether both are the same one, as programs tell them apart: by their serial number or, without one,
/// by where they are.
fn is_same(one: &Device, other: &Device) -> bool {
    let what = |one: &Device| (one.kind, one.vendor, one.product, one.serial);
    let place = |one: &Device| (one.place, one.controller);
    what(one) == what(other) && (one.serial[0] != 0 || place(one) == place(other))
}

fn to_numbers(one: &Device) -> Vec<u32> {
    let who = u32::from(one.vendor) | u32::from(one.product) << 16;
    let mut all = alloc::vec![one.kind, one.place, one.controller, who];
    let driver = one.driver.as_chunks().0.iter();
    all.extend(driver.map(|&four| u32::from_le_bytes(four)));
    let serial = one.serial.as_chunks().0.iter();
    all.extend(serial.map(|&[a, b]| u32::from(a) | u32::from(b) << 16));
    all
}

fn from_numbers(numbers: &[u32; NUMBERS]) -> Device {
    let [kind, place, controller, who, rest @ ..] = numbers;
    let mut one = Device {
        kind: *kind,
        place: *place,
        controller: *controller,
        vendor: *who as u16,
        product: (*who >> 16) as u16,
        ..Device::EMPTY
    };
    let (driver, serial) = rest.split_at(one.driver.len() / 4);
    for (to, from) in one.driver.as_chunks_mut::<4>().0.iter_mut().zip(driver) {
        *to = from.to_le_bytes();
    }
    for (to, from) in one.serial.as_chunks_mut::<2>().0.iter_mut().zip(serial) {
        *to = [*from as u16, (*from >> 16) as u16];
    }
    one
}

/// Those that were disabled the last time. The disk has to be there, and none of the drivers that can
/// leave their device, yet.
pub fn restore() {
    let numbers = kept::read(NAME).unwrap_or_default();
    let disabled: Vec<Device> = numbers.as_chunks().0.iter().map(from_numbers).collect();
    for one in &mut ALL.lock().fixed {
        if let Some(known) = disabled.iter().find(|known| is_same(known, one)) {
            one.driver = known.driver;
            one.state = state::DISABLED;
            one.functions |= function::DISABLEABLE;
        }
    }
    *DISABLED.lock() = disabled;
}

pub fn is_disabled(device: &Device) -> bool {
    DISABLED.lock().iter().any(|one| is_same(one, device))
}

/// Whether its driver can start that one.
pub fn is_usable(device: &Pci) -> bool {
    find(device.number()).is_none_or(|one| one.state != state::DISABLED)
}

/// Notes down whether somebody wants it, also for the next time. Without a disk, it is only for now.
pub fn set_disabled(device: &Device, is_disabled: bool) {
    let mut all = DISABLED.lock();
    all.retain(|one| !is_same(one, device));
    if is_disabled {
        all.push(*device);
    }
    let numbers: Vec<u32> = all.iter().flat_map(to_numbers).collect();
    _ = kept::write(NAME, &numbers);
}

/// Its driver has left that one, because it is disabled.
pub fn disable(place: u32) {
    change(place, |one| one.state = state::DISABLED);
}

/// The opposite, before it is known whether its driver wants it.
pub fn enable(place: u32) {
    change(place, |one| {
        one.state = state::UNKNOWN;
        one.set_driver("");
        one.functions = 0;
    });
}

/// The disks of the computer are not going to be used: their controllers have a driver, which is not
/// started.
pub fn leave_disks() {
    for one in &mut ALL.lock().fixed {
        let driver = match (one.kind, one.class >> 8) {
            (kind::PCI, 0x0101) => "ide",
            (kind::PCI, 0x0106) => "ahci",
            (kind::PCI, 0x0108) => "nvme",
            _ => continue,
        };
        one.state = state::DISABLED;
        one.set_driver(driver);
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
    change(device.number(), |one| one.functions = functions);
}

fn set_line(device: Pci, line: u32) {
    change(device.number(), |one| one.line = line);
}

fn change(place: u32, action: impl FnOnce(&mut Device)) {
    let mut all = ALL.lock();
    let is_it = |one: &&mut Device| one.kind == kind::PCI && one.place == place;
    if let Some(one) = all.fixed.iter_mut().find(is_it) {
        let before = *one;
        action(one);
        if *one != before {
            CHANGES.fetch_add(1, Relaxed);
        }
    }
}

/// The PCI device of that place.
pub fn find(place: u32) -> Option<Device> {
    let all = ALL.lock();
    let is_it = |one: &&Device| one.kind == kind::PCI && one.place == place;
    all.fixed.iter().find(is_it).copied()
}

fn set(device: Pci, driver: &str, state: u32) {
    change(device.number(), |one| {
        one.state = state;
        one.set_driver(driver);
        one.functions = match group(one) {
            Some(_) => function::DISABLEABLE,
            None => 0,
        };
    });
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

/// Each part of a device through I2C that programs use on their own.
pub fn add_parts(parts: &[Device]) {
    parts.iter().for_each(|&part| add_whole(part, "i2c-hid"));
}

/// They no longer answer.
pub fn remove_parts(parts: &[Device]) {
    let is_same = |one: &Device, other: &Device| {
        (one.kind, one.controller, one.place) == (other.kind, other.controller, other.place)
    };
    let fixed = &mut ALL.lock().fixed;
    fixed.retain(|one| !parts.iter().any(|part| is_same(one, part)));
}

/// Whether there is a touch screen, of any kind.
pub fn has_touch_screen() -> bool {
    let all = ALL.lock();
    let plugged = all.plugged.iter().flat_map(|one| &one.1);
    let mut every = all.fixed.iter().chain(plugged);
    every.any(|one| one.kind == kind::HID && one.functions == comun::device::TOUCH_SCREEN)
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
    CHANGES.fetch_add(1, Relaxed);
}

/// What is plugged into a USB controller now.
pub fn set_plugged(controller: u32, devices: Vec<Device>) {
    let plugged = &mut ALL.lock().plugged;
    let before = plugged.iter().position(|one| one.0 == controller);
    let before = before.map_or(Vec::new(), |at| plugged.swap_remove(at).1);
    if before != devices {
        CHANGES.fetch_add(1, Relaxed);
    }
    plugged.push((controller, devices));
}

pub fn all() -> Vec<Device> {
    let all = ALL.lock();
    let plugged = all.plugged.iter().flat_map(|one| &one.1);
    let mut all: Vec<Device> = all.fixed.iter().chain(plugged).copied().collect();
    keep_keyboards(&mut all);
    all
}

/// As in Windows, a keyboard cannot be disabled, nor can what it is plugged into: there might be no way
/// to go back.
fn keep_keyboards(all: &mut [Device]) {
    let place = |one: &Device| Place {
        port: one.place as u8,
        route: one.place >> u8::BITS,
        translator: None,
    };
    let is_keyboard =
        |one: &&Device| one.kind == kind::USB && one.functions & function::KEYBOARD != 0;
    let keyboards: Vec<_> = all.iter().filter(is_keyboard).copied().collect();
    for keyboard in keyboards.iter().filter(|one| one.state != state::DISABLED) {
        let own = place(keyboard);
        for one in all.iter_mut() {
            let holds = match one.kind {
                kind::PCI => one.place == keyboard.controller,
                kind::USB if one.controller == keyboard.controller => {
                    own.is_same(&place(one)) || own.is_behind(&place(one))
                }
                _ => false,
            };
            if holds {
                one.functions &= !function::DISABLEABLE;
            }
        }
    }
}
