//! The devices of the computer, as the kernel tells them: what `system::DEVICES` answers, one after
//! another. On Windows they are kept by its Plug and Play manager; here `setupapi` and `cfgmgr32` make
//! what the programs see from this (`usuario/kernel32/src/devices`).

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
}

/// How it is.
pub mod state {
    /// There is no driver for it.
    pub const UNKNOWN: u32 = 0;
    pub const WORKS: u32 = 1;
    /// There is one, and it has not been able to start it.
    pub const FAILED: u32 = 2;
}

/// What a USB device is used for. One can be several things.
pub mod function {
    pub const KEYBOARD: u32 = 1 << 0;
    pub const MOUSE: u32 = 1 << 1;
    pub const BLUETOOTH: u32 = 1 << 2;
    pub const STORAGE: u32 = 1 << 3;
    pub const WIFI: u32 = 1 << 4;
    pub const HUB: u32 = 1 << 5;
}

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
