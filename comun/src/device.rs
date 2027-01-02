//! The devices of the computer, as the kernel tells them: what `system::DEVICES` answers, one after
//! another. On Windows they are kept by its Plug and Play manager; here `setupapi` and `cfgmgr32` make
//! what the programs see from this (`usuario/kernel32/src/devices`).

use core::fmt::{self, Write};

/// What there is behind a `Device`.
pub mod kind {
    pub const PCI: u32 = 1;
    pub const USB: u32 = 2;
    /// A disk, which hangs from its controller.
    pub const DISK: u32 = 3;
    /// Those of the PS/2 controller.
    pub const KEYBOARD: u32 = 4;
    pub const MOUSE: u32 = 5;
    /// `place` is its number: 1 for COM1.
    pub const SERIAL: u32 = 6;
    /// That of the laptops, through I2C.
    pub const TOUCHPAD: u32 = 7;
    pub const POWER_BUTTON: u32 = 8;
    pub const SCREEN: u32 = 9;
    /// Part of a USB device that programs talk to on their own: one of the collections of an HID
    /// interface, or a whole interface with WinUSB. `line` is the number of the interface, and
    /// `reserved`, not zero if the device has more.
    /// - HID: `functions` has what it is for, with the page in the upper half, and `behind`, which
    ///   collection it is, from one, if there are several. Without a controller, it is not a USB
    ///   device but one of those inside a laptop, through I2C.
    /// - WinUSB: `name` has the GUID that it is found by.
    pub const HID: u32 = 10;
    pub const WINUSB: u32 = 11;
    /// One of the names by which programs open a device, which its driver of Windows has given it.
    /// `name` has its GUID, and `serial`, what goes after it. Of a PCI one, `controller` is its place.
    /// Of a USB one, `reserved` is not zero, and `controller`, `place` and `line` are its own.
    /// Of a `CHILD`, `reserved` is two, and `controller`, its number.
    pub const INTERFACE: u32 = 12;
    /// Some interfaces of a USB device with several, which do something together and windrost does not
    /// use. `line` is the number of the first one, and `class`, that of all of them.
    pub const FUNCTION: u32 = 13;
    /// One that the driver of Windows of another device has found in it. `behind` is its number. `name` has
    /// what it is, and `serial`, which one: its instance ID is both. `controller`, `place`, `line` and
    /// `reserved` say what it is in, as in `INTERFACE`.
    pub const CHILD: u32 = 14;
}

/// How it is.
pub mod state {
    /// There is no driver for it.
    pub const UNKNOWN: u32 = 0;
    pub const WORKS: u32 = 1;
    /// There is one, and it has not been able to start it.
    pub const FAILED: u32 = 2;
    /// Somebody has disabled it, and it is left alone until it is enabled.
    pub const DISABLED: u32 = 3;
}

/// What a USB device is used for. One can be several things.
pub mod function {
    pub const KEYBOARD: u32 = 1 << 0;
    pub const MOUSE: u32 = 1 << 1;
    pub const BLUETOOTH: u32 = 1 << 2;
    pub const STORAGE: u32 = 1 << 3;
    pub const WIFI: u32 = 1 << 4;
    pub const HUB: u32 = 1 << 5;
    /// Its driver is one of Windows.
    pub const FOREIGN: u32 = 1 << 6;
    /// Of those of windrost, PCI or USB: it can be disabled (`driver::control::SWITCH_DEVICE`).
    pub const DISABLEABLE: u32 = 1 << 7;
    /// Of a USB device that is disabled, what programs would use on their own: an HID interface, one
    /// with WinUSB, and whether it has more than one interface. The last one, also of those that only
    /// have `kind::FUNCTION`.
    pub const INPUT: u32 = 1 << 8;
    pub const WINUSB: u32 = 1 << 9;
    pub const COMPOSITE: u32 = 1 << 10;
}

/// What a touch screen is for, in the `functions` of an HID device.
pub const TOUCH_SCREEN: u32 = 0x000D_0004;

/// Without a controller, or without an interrupt line.
pub const NONE: u32 = u32::MAX;

/// Some ports or some memory that a device answers at.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Region {
    pub start: u64,
    /// Zero if it is not known.
    pub size: u64,
    pub is_ports: u64,
}

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Device {
    pub kind: u32,
    pub state: u32,
    /// PCI: the bus, the device and the function, in 8, 5 and 3 bits. USB: the port of the computer in
    /// the low byte and then, in four bits each, those of the hubs.
    pub place: u32,
    /// The `place` of the PCI device it is plugged into.
    pub controller: u32,
    pub vendor: u16,
    pub product: u16,
    pub subsystem: u32,
    /// The three numbers of its class, one byte each.
    pub class: u32,
    pub revision: u32,
    pub line: u32,
    pub functions: u32,
    /// The bus on the other side, if it is a bridge to another PCI bus.
    pub behind: u32,
    pub reserved: u32,
    /// In bytes, if it is a disk.
    pub size: u64,
    pub regions: [Region; 6],
    /// The driver, by its name in the kernel.
    pub driver: [u8; 16],
    /// What it says of itself, if it does.
    pub maker: [u16; 32],
    pub name: [u16; 64],
    pub serial: [u16; 32],
}

impl Device {
    pub const EMPTY: Self = Self {
        kind: 0,
        state: state::UNKNOWN,
        place: 0,
        controller: NONE,
        vendor: 0,
        product: 0,
        subsystem: 0,
        class: 0,
        revision: 0,
        line: NONE,
        functions: 0,
        behind: NONE,
        reserved: 0,
        size: 0,
        regions: [Region {
            start: 0,
            size: 0,
            is_ports: 0,
        }; 6],
        driver: [0; 16],
        maker: [0; 32],
        name: [0; 64],
        serial: [0; 32],
    };

    pub fn set_driver(&mut self, name: &str) {
        self.driver = [0; 16];
        let size = name.len().min(self.driver.len());
        self.driver[..size].copy_from_slice(&name.as_bytes()[..size]);
    }

    pub fn driver(&self) -> &str {
        let end = self.driver.iter().position(|&byte| byte == 0);
        let name = &self.driver[..end.unwrap_or(self.driver.len())];
        core::str::from_utf8(name).unwrap_or_default()
    }
}

/// Copies a text without the spaces around it, up to where it fits.
pub fn put_text(target: &mut [u16], text: &str) {
    target.fill(0);
    let units = text.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    let room = target.len().saturating_sub(1);
    for (to, unit) in target[..room].iter_mut().zip(units.encode_utf16()) {
        *to = unit;
    }
}

/// `GUID_DEVINTERFACE_HID`.
pub const HID_INTERFACE: &str = "{4d1e55b2-f16f-11cf-88cb-001111000030}";

/// The instance ID of what is plugged in through USB, of its parts, and of a `kind::CHILD`. The kernel makes with it the
/// name by which programs open them, so it has to be the same on both sides.
pub struct Id<'a>(pub &'a Device);

/// The same, of the interface of a USB device with several.
pub struct InterfaceId<'a>(pub &'a Device);

impl fmt::Display for InterfaceId<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let one = self.0;
        write!(
            f,
            r"USB\VID_{:04X}&PID_{:04X}&MI_{:02X}\6&{:X}&{:X}&{:X}",
            one.vendor, one.product, one.line, one.controller, one.place, one.line
        )
    }
}

impl fmt::Display for Id<'_> {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let one = self.0;
        let (vendor, product) = (one.vendor, one.product);
        if one.kind == kind::CHILD {
            let text = |units: &[u16], f: &mut fmt::Formatter| {
                let units = units.iter().copied().take_while(|&unit| unit != 0);
                char::decode_utf16(units).try_for_each(|c| f.write_char(c.unwrap_or('_')))
            };
            text(&one.name, f)?;
            f.write_char('\\')?;
            return text(&one.serial, f);
        }
        if one.kind == kind::HID {
            write!(f, r"HID\VID_{vendor:04X}&PID_{product:04X}")?;
            if one.reserved != 0 {
                write!(f, "&MI_{:02X}", one.line)?;
            }
            if one.behind != 0 {
                write!(f, "&COL{:02X}", one.behind)?;
            }
            return write!(
                f,
                r"\7&{:X}&{:X}&{:X}&{:04X}",
                one.controller, one.place, one.line, one.behind
            );
        }
        if one.kind == kind::FUNCTION || one.kind == kind::WINUSB && one.reserved != 0 {
            return InterfaceId(one).fmt(f);
        }
        write!(f, r"USB\VID_{vendor:04X}&PID_{product:04X}\")?;
        if one.serial[0] == 0 {
            return write!(f, "5&{:X}&0&{:X}", one.controller, one.place);
        }
        // Neither spaces nor bars, and in capital letters.
        let units = one.serial.iter().copied().take_while(|&unit| unit != 0);
        for c in char::decode_utf16(units) {
            f.write_char(match c.unwrap_or('_') {
                c @ '!'..='~' if !matches!(c, '\\' | ',' | '&' | '#') => c.to_ascii_uppercase(),
                _ => '_',
            })?;
        }
        Ok(())
    }
}
