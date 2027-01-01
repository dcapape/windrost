//! What the programs, `services.exe` and the kernel say to each other about the drivers.
//!
//! The kernel does not know the registry, and the drivers read their settings there: what they ask
//! for waits in a queue for `services.exe` to do it and answer, with the same `Request` as the
//! folders of other computers (`crate::redirector`).

/// What `DRIVER_CONTROL` does. Names are paths like `\Registry\Machine\System\CurrentControlSet\
/// Services\Name`, in a `UNICODE_STRING`.
pub mod control {
    /// (*name). `NtLoadDriver`. Only for administrators, as all of them.
    pub const LOAD: u32 = 0;
    /// (*name). `NtUnloadDriver`. If something still uses it, it ends later.
    pub const UNLOAD: u32 = 1;
    /// (*name, *state). See `state`.
    pub const STATE: u32 = 2;
    /// (*request, size, *needed). Waits for the next request. Only for `services.exe`.
    pub const NEXT: u32 = 3;
    /// (number, status, *answer, size). Only for `services.exe`.
    pub const REPLY: u32 = 4;
    /// (*name, *instance ID, *key of the driver, place). The driver of that service takes charge of a
    /// PCI device, whose `place` is that of `crate::device::Device`. The key is the one of its class.
    pub const START_DEVICE: u32 = 5;
    /// (place). It leaves it. It fails if something has it open.
    pub const STOP_DEVICE: u32 = 6;
    /// (kind, place, controller, whether it is enabled). Of a device that windrost drives itself, with
    /// the numbers of `crate::device::Device`. It is remembered. Disabling it fails with
    /// `NOT_SUPPORTED` if it is not one of those that can be, and with `DEVICE_BUSY` if something has
    /// it open.
    pub const SWITCH_DEVICE: u32 = 7;
}

/// The bits that say how a driver is. None if it is not loaded.
pub mod state {
    pub const LOADED: u32 = 1;
    pub const CAN_UNLOAD: u32 = 2;
    /// It has been told to end, and something still uses it.
    pub const ENDING: u32 = 4;
}

/// What is asked for about the registry. The data has the path of the key, the name of the value and
/// what is written, one after another; the first two `values` are the sizes of the path and the
/// name. `root` is the type of what is written. Texts are in UTF-8.
pub mod registry {
    /// Whether the key exists.
    pub const OPEN: u32 = 1;
    /// 1 comes back if it did not exist, and 0 if it did.
    pub const CREATE: u32 = 2;
    /// An `Entry` comes back, without a name.
    pub const VALUE: u32 = 3;
    pub const SET: u32 = 4;
    pub const DELETE_VALUE: u32 = 5;
    pub const DELETE: u32 = 6;
    /// An `Entry` for each one.
    pub const VALUES: u32 = 7;
    /// The same, for the keys that are inside. They only have a name.
    pub const KEYS: u32 = 8;
}

/// What comes before a name and its data.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Entry {
    pub kind: u64,
    pub name: u64,
    pub data: u64,
}

// SAFETY: it is made of integers, each one in its place.
unsafe impl crate::redirector::Plain for Entry {}

impl Entry {
    /// The first one, with its name and its data, and what comes next.
    #[expect(clippy::type_complexity, reason = "it has no other use")]
    pub fn split(data: &[u8]) -> Option<((u32, &str, &[u8]), &[u8])> {
        let (own, rest) = <Self as crate::redirector::Plain>::split(data)?;
        let (name, rest) = rest.split_at_checked(own.name as usize)?;
        let (data, rest) = rest.split_at_checked(own.data as usize)?;
        let name = core::str::from_utf8(name).ok()?;
        Some(((own.kind as u32, name, data), rest))
    }
}
