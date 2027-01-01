//! The devices, as `setupapi` and `cfgmgr32` tell them. Everything here is of Windows, so what uses it
//! also works there.
//!
//! What uses this crate must not link `setupapi` or `cfgmgr32` with `raw-dylib` on its own: the linker of
//! MinGW only keeps one of the two tables, and the functions of the other one are not found.

use crate::either;
use crate::registry::{until_null, wide};
use std::ptr::{null, null_mut};

/// `GUID`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Guid(pub u32, pub u16, pub u16, pub [u8; 8]);

/// `DEVPROPKEY`.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key(pub Guid, pub u32);

/// `SP_DEVINFO_DATA`.
#[repr(C)]
pub struct Info {
    size: u32,
    pub class: Guid,
    pub number: u32,
    reserved: usize,
}

impl Info {
    fn new() -> Self {
        Self {
            size: size_of::<Self>() as u32,
            class: Guid::default(),
            number: 0,
            reserved: 0,
        }
    }
}

impl std::fmt::Display for Guid {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let [a, b, rest @ ..] = self.3;
        write!(
            f,
            "{{{:08x}-{:04x}-{:04x}-{a:02x}{b:02x}-",
            self.0, self.1, self.2
        )?;
        rest.iter().try_for_each(|byte| write!(f, "{byte:02x}"))?;
        f.write_str("}")
    }
}

#[link(name = "setupapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn SetupDiGetClassDevsW(
        class: *const Guid,
        from: *const u16,
        window: usize,
        flags: u32,
    ) -> usize;
    fn SetupDiCreateDeviceInfoList(class: *const Guid, window: usize) -> usize;
    fn SetupDiDestroyDeviceInfoList(list: usize) -> i32;
    fn SetupDiEnumDeviceInfo(list: usize, at: u32, target: *mut Info) -> i32;
    fn SetupDiOpenDeviceInfoW(
        list: usize,
        id: *const u16,
        window: usize,
        flags: u32,
        target: *mut Info,
    ) -> i32;
    fn SetupDiGetDeviceInstanceIdW(
        list: usize,
        info: *const Info,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetupDiGetDevicePropertyW(
        list: usize,
        info: *const Info,
        key: *const Key,
        kind: *mut u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
        flags: u32,
    ) -> i32;
    fn SetupDiGetDeviceRegistryPropertyW(
        list: usize,
        info: *const Info,
        property: u32,
        kind: *mut u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetupDiGetClassDescriptionW(
        class: *const Guid,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetupDiClassNameFromGuidW(
        class: *const Guid,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetupDiBuildClassInfoList(flags: u32, target: *mut Guid, size: u32, needed: *mut u32)
    -> i32;
}

#[link(name = "cfgmgr32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CM_Locate_DevNodeW(device: *mut u32, id: *const u16, flags: u32) -> u32;
    fn CM_Get_DevNode_Status(status: *mut u32, problem: *mut u32, device: u32, flags: u32) -> u32;
    fn CM_Get_Parent(found: *mut u32, device: u32, flags: u32) -> u32;
    fn CM_Get_Device_IDW(device: u32, target: *mut u16, size: u32, flags: u32) -> u32;
    fn CM_Get_First_Log_Conf(target: *mut usize, device: u32, flags: u32) -> u32;
    fn CM_Free_Log_Conf_Handle(handle: usize) -> u32;
    fn CM_Get_Next_Res_Des(
        target: *mut usize,
        from: usize,
        wanted: u32,
        found: *mut u32,
        flags: u32,
    ) -> u32;
    fn CM_Free_Res_Des_Handle(handle: usize) -> u32;
    fn CM_Get_Res_Des_Data_Size(size: *mut u32, handle: usize, flags: u32) -> u32;
    fn CM_Get_Res_Des_Data(handle: usize, target: *mut u8, size: u32, flags: u32) -> u32;
    fn CM_Get_Device_Interface_List_SizeW(
        size: *mut u32,
        class: *const Guid,
        device: *const u16,
        flags: u32,
    ) -> u32;
    fn CM_Get_Device_Interface_ListW(
        class: *const Guid,
        device: *const u16,
        target: *mut u16,
        size: u32,
        flags: u32,
    ) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
}

/// The bits of `CM_Get_DevNode_Status` that count here.
pub mod status {
    pub const HAS_PROBLEM: u32 = 0x400;
    pub const DISABLEABLE: u32 = 0x2000;
    pub const HIDDEN: u32 = 0x4000_0000;
}

/// The problems that are not the fault of the device.
pub mod problem {
    pub const DISABLED: u32 = 22;
    pub const NOT_PLUGGED: u32 = 45;
}

/// The keys of `devpkey.h`, without the start of its name.
pub mod key {
    use super::{Guid, Key};

    const DEVICE: Guid = Guid(
        0xA45C_254E,
        0xDF1C,
        0x4EFD,
        [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    );
    const STATE: Guid = Guid(
        0x4340_A6C5,
        0x93FA,
        0x4706,
        [0x97, 0x2C, 0x7B, 0x64, 0x80, 0x08, 0xA5, 0xA7],
    );
    const PRESENCE: Guid = Guid(
        0x540B_947E,
        0x8B40,
        0x45BC,
        [0xA8, 0xA2, 0x6A, 0x0B, 0x89, 0x4C, 0xBD, 0xA2],
    );
    const DRIVER: Guid = Guid(
        0xA8B8_65DD,
        0x2E3D,
        0x4094,
        [0xAD, 0x97, 0xE5, 0x93, 0xA7, 0x0C, 0x75, 0xD6],
    );
    const DATES: Guid = Guid(
        0x83DA_6326,
        0x97A6,
        0x4088,
        [0x94, 0x53, 0xA1, 0x92, 0x3F, 0x57, 0x3B, 0x29],
    );

    pub const DESCRIPTION: Key = Key(DEVICE, 2);
    pub const HARDWARE: Key = Key(DEVICE, 3);
    pub const COMPATIBLE: Key = Key(DEVICE, 4);
    pub const SERVICE: Key = Key(DEVICE, 6);
    pub const CLASS_NAME: Key = Key(DEVICE, 9);
    pub const CLASS: Key = Key(DEVICE, 10);
    pub const DRIVER_KEY: Key = Key(DEVICE, 11);
    pub const CONFIGURATION: Key = Key(DEVICE, 12);
    pub const MAKER: Key = Key(DEVICE, 13);
    pub const NAME: Key = Key(DEVICE, 14);
    pub const LOCATION: Key = Key(DEVICE, 15);
    pub const OBJECT: Key = Key(DEVICE, 16);
    pub const ABILITIES: Key = Key(DEVICE, 17);
    pub const UPPER: Key = Key(DEVICE, 19);
    pub const LOWER: Key = Key(DEVICE, 20);
    pub const BUS: Key = Key(DEVICE, 23);
    pub const ENUMERATOR: Key = Key(DEVICE, 24);
    pub const ADDRESS: Key = Key(DEVICE, 30);
    pub const PATHS: Key = Key(DEVICE, 37);
    pub const STATUS: Key = Key(STATE, 2);
    pub const PROBLEM: Key = Key(STATE, 3);
    pub const PARENT: Key = Key(STATE, 8);
    pub const CHILDREN: Key = Key(STATE, 9);
    pub const SIBLINGS: Key = Key(STATE, 10);
    pub const REPORTED: Key = Key(PRESENCE, 4);
    pub const DRIVER_DATE: Key = Key(DRIVER, 2);
    pub const DRIVER_VERSION: Key = Key(DRIVER, 3);
    pub const DRIVER_DESCRIPTION: Key = Key(DRIVER, 4);
    pub const DRIVER_FILE: Key = Key(DRIVER, 5);
    pub const DRIVER_SECTION: Key = Key(DRIVER, 6);
    pub const DRIVER_MATCH: Key = Key(DRIVER, 8);
    pub const DRIVER_PROVIDER: Key = Key(DRIVER, 9);
    pub const INSTALLED: Key = Key(DATES, 100);
    pub const FIRST_INSTALLED: Key = Key(DATES, 101);
    pub const ARRIVED: Key = Key(DATES, 102);
    pub const REMOVED: Key = Key(DATES, 103);
    pub const INSTANCE: Key = Key(
        Guid(
            0x78C3_4FC8,
            0x104A,
            0x4ACA,
            [0x9E, 0xA4, 0x52, 0x4D, 0x52, 0x99, 0x6E, 0x57],
        ),
        256,
    );
}

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Text(String),
    Texts(Vec<String>),
    Number(u32),
    Id(Guid),
    Truth(bool),
    /// In units of 100 ns since 1601.
    Time(u64),
}

/// A list of devices of `setupapi`.
pub struct List(pub usize);

impl Drop for List {
    fn drop(&mut self) {
        // SAFETY: it is from here, and nobody else has it.
        unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

pub fn last_error() -> u32 {
    // SAFETY: it has no requirements.
    unsafe { GetLastError() }
}

fn units(bytes: &[u8]) -> Vec<u16> {
    let pairs = bytes.as_chunks::<2>().0.iter();
    pairs.map(|&pair| u16::from_le_bytes(pair)).collect()
}

impl List {
    /// All of them, or only those that are there.
    fn all(has_absent: bool) -> Option<Self> {
        const PRESENT: u32 = 2;
        const ALL_CLASSES: u32 = 4;
        let flags = ALL_CLASSES | if has_absent { 0 } else { PRESENT };
        // SAFETY: without a class or a bus, it asks for all of them.
        let list = unsafe { SetupDiGetClassDevsW(null(), null(), 0, flags) };
        (list != usize::MAX).then_some(Self(list))
    }

    /// With only one device.
    pub fn with(id: &str) -> Result<(Self, Info), u32> {
        // SAFETY: the text ends in a null, and the structure says its size.
        unsafe {
            let list = SetupDiCreateDeviceInfoList(null(), 0);
            if list == usize::MAX {
                return Err(last_error());
            }
            let (list, mut info) = (Self(list), Info::new());
            match SetupDiOpenDeviceInfoW(list.0, wide(id).as_ptr(), 0, 0, &mut info) {
                0 => Err(last_error()),
                _ => Ok((list, info)),
            }
        }
    }

    fn at(&self, at: u32) -> Option<Info> {
        let mut info = Info::new();
        // SAFETY: the structure says its size.
        let is_one = unsafe { SetupDiEnumDeviceInfo(self.0, at, &mut info) } != 0;
        is_one.then_some(info)
    }

    fn id(&self, info: &Info) -> String {
        const LONGEST: usize = 512;
        let mut id = vec![0; LONGEST];
        // SAFETY: the size is that of the buffer.
        unsafe {
            let size = id.len() as u32;
            SetupDiGetDeviceInstanceIdW(self.0, info, id.as_mut_ptr(), size, null_mut());
        }
        until_null(&id)
    }

    fn get(&self, info: &Info, key: &Key) -> Option<Value> {
        let value = self.get_new(info, key);
        value.or_else(|| self.get_old(info, key))
    }

    /// As before Windows Vista, when they were numbers. It is what Wine has.
    fn get_old(&self, info: &Info, key: &Key) -> Option<Value> {
        // The first one that has a number, `SPDRP_DEVICEDESC`.
        const FIRST: u32 = key::DESCRIPTION.1;
        if key.0 != key::DESCRIPTION.0 {
            return None;
        }
        let (mut kind, mut data) = (0, vec![0; 4096]);
        // SAFETY: the size is that of the buffer.
        let is_done = unsafe {
            let (size, property) = (data.len() as u32, key.1 - FIRST);
            let (kind, data) = (&mut kind, data.as_mut_ptr());
            SetupDiGetDeviceRegistryPropertyW(self.0, info, property, kind, data, size, null_mut())
        };
        (is_done != 0).then(|| decode_old(kind, &data))?
    }

    fn get_new(&self, info: &Info, key: &Key) -> Option<Value> {
        let ask = |target: &mut [u8]| {
            let (mut kind, mut size) = (0, 0);
            let room = target.len() as u32;
            let data = match target {
                [] => null_mut(),
                _ => target.as_mut_ptr(),
            };
            // SAFETY: the size is that of the buffer.
            let is_done = unsafe {
                SetupDiGetDevicePropertyW(self.0, info, key, &mut kind, data, room, &mut size, 0)
            };
            (is_done != 0, kind, size as usize)
        };
        let mut data = vec![0; ask(&mut []).2];
        if data.is_empty() {
            return None;
        }
        let (true, kind, _) = ask(&mut data) else {
            return None;
        };
        decode(kind, &data)
    }

    fn text(&self, info: &Info, key: &Key) -> String {
        match self.get(info, key) {
            Some(Value::Text(text)) => text,
            _ => String::new(),
        }
    }
}

/// The same one, by its type of the registry.
fn decode_old(kind: u32, data: &[u8]) -> Option<Value> {
    const TEXT: u32 = 1;
    const NUMBER: u32 = 4;
    const TEXTS: u32 = 7;
    match kind {
        TEXT => decode(0x12, data),
        NUMBER => decode(0x07, data),
        TEXTS => decode(0x2012, data),
        _ => None,
    }
}

/// What a property brings, by its `DEVPROP_TYPE`.
fn decode(kind: u32, data: &[u8]) -> Option<Value> {
    let number = || Some(u32::from_le_bytes(*data.first_chunk()?));
    Some(match kind {
        0x07 | 0x17 | 0x18 => Value::Number(number()?),
        0x05 => Value::Number(u16::from_le_bytes(*data.first_chunk()?).into()),
        0x03 => Value::Number(data[0].into()),
        0x0D => {
            let (start, rest) = data.split_first_chunk::<4>()?;
            let (b, rest) = rest.split_first_chunk::<2>()?;
            let (c, rest) = rest.split_first_chunk::<2>()?;
            Value::Id(Guid(
                u32::from_le_bytes(*start),
                u16::from_le_bytes(*b),
                u16::from_le_bytes(*c),
                *rest.first_chunk()?,
            ))
        }
        0x10 => Value::Time(u64::from_le_bytes(*data.first_chunk()?)),
        0x11 => Value::Truth(data[0] != 0),
        0x12 | 0x19 => Value::Text(until_null(&units(data))),
        0x2012 => {
            let units = units(data);
            let texts = units.split(|&unit| unit == 0).filter(|one| !one.is_empty());
            Value::Texts(texts.map(String::from_utf16_lossy).collect())
        }
        _ => return None,
    })
}

#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    pub id: String,
    /// The ID of the one it hangs from.
    pub parent: String,
    pub name: String,
    /// `None` without a driver.
    pub class: Option<Guid>,
    pub status: u32,
    /// Zero if it has none.
    pub problem: u32,
    pub is_present: bool,
}

impl Device {
    pub fn is_disabled(&self) -> bool {
        self.problem == problem::DISABLED
    }

    pub fn can_disable(&self) -> bool {
        self.is_present && !self.is_disabled() && self.status & status::DISABLEABLE != 0
    }

    /// Whether it has something to say of it.
    pub fn is_wrong(&self) -> bool {
        self.is_present && self.problem != 0 && !self.is_disabled()
    }

    pub fn is_hidden(&self) -> bool {
        !self.is_present || self.status & status::HIDDEN != 0
    }
}

/// The ID of the one above, and how one is. `None` if it is not plugged in.
fn place(number: u32) -> (String, Option<(u32, u32)>) {
    const LONGEST: usize = 512;
    let (mut status, mut problem, mut parent) = (0, 0, 0);
    let mut id = vec![0; LONGEST];
    // SAFETY: the pointers are valid, and the size is that of the buffer.
    unsafe {
        let is_there = CM_Get_DevNode_Status(&mut status, &mut problem, number, 0) == 0;
        if CM_Get_Parent(&mut parent, number, 0) == 0 {
            CM_Get_Device_IDW(parent, id.as_mut_ptr(), LONGEST as u32 - 1, 0);
        }
        (
            until_null(&id),
            is_there.then_some((status, problem & 0xFFFF)),
        )
    }
}

/// Those that there are, and also those that there were, with `has_absent`.
pub fn list(has_absent: bool) -> Vec<Device> {
    let Some(list) = List::all(has_absent) else {
        return Vec::new();
    };
    let read = |info: Info| {
        let mut name = list.text(&info, &key::NAME);
        for other in [key::DESCRIPTION, key::REPORTED] {
            if name.is_empty() {
                name = list.text(&info, &other);
            }
        }
        if name.is_empty() {
            name = either!("Dispositivo desconocido", "Unknown device").into();
        }
        let (parent, state) = place(info.number);
        let (status, problem) = state.unwrap_or((0, problem::NOT_PLUGGED));
        Device {
            id: list.id(&info),
            parent,
            name,
            class: (info.class != Guid::default()).then_some(info.class),
            status,
            problem: if state.is_none() || status & status::HAS_PROBLEM != 0 {
                problem
            } else {
                0
            },
            is_present: state.is_some(),
        }
    };
    (0..).map_while(|at| list.at(at)).map(read).collect()
}

/// The number of each device, with its state and its problem if it is there.
pub type Outline = Vec<(u32, Option<(u32, u32)>)>;

/// Enough to know whether something has changed, which is much faster than reading it all.
pub fn outline(has_absent: bool) -> Outline {
    let Some(list) = List::all(has_absent) else {
        return Vec::new();
    };
    let all = (0..).map_while(|at| list.at(at));
    all.map(|info| {
        let (mut status, mut problem) = (0, 0);
        // SAFETY: the pointers are valid.
        let is_there =
            unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, info.number, 0) } == 0;
        (info.number, is_there.then_some((status, problem)))
    })
    .collect()
}

/// The path by which a device is opened, if it has that interface.
pub fn interface(id: &str, class: &Guid) -> Option<String> {
    let (id, mut size) = (wide(id), 0);
    // SAFETY: the texts end in a null, and the size is that of the buffer.
    unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut size, class, id.as_ptr(), 0) != 0 {
            return None;
        }
        let mut list = vec![0; size as usize];
        let target = list.as_mut_ptr();
        if CM_Get_Device_Interface_ListW(class, id.as_ptr(), target, size, 0) != 0 {
            return None;
        }
        Some(until_null(&list)).filter(|path| !path.is_empty())
    }
}

/// The properties of a device, by its ID.
pub struct Sheet(Result<(List, Info), u32>);

impl Sheet {
    pub fn open(id: &str) -> Self {
        Self(List::with(id))
    }

    pub fn get(&self, key: &Key) -> Option<Value> {
        let (list, info) = self.0.as_ref().ok()?;
        list.get(info, key)
    }

    pub fn text(&self, key: &Key) -> String {
        match self.get(key) {
            Some(Value::Text(text)) => text,
            _ => String::new(),
        }
    }
}

// --- The classes ---

type OfClass = unsafe extern "system" fn(*const Guid, *mut u16, u32, *mut u32) -> i32;

fn class_text(class: &Guid, ask: OfClass) -> String {
    let mut text = vec![0; 256];
    // SAFETY: the size is that of the buffer.
    unsafe { ask(class, text.as_mut_ptr(), text.len() as u32, null_mut()) };
    until_null(&text)
}

/// As it is shown, in the language of the system.
pub fn class_words(class: Option<&Guid>) -> String {
    let words = class.map(|class| class_text(class, SetupDiGetClassDescriptionW));
    // Not all of them have a description.
    let words = [words.unwrap_or_default(), class_name(class)];
    let found = words.into_iter().find(|words| !words.is_empty());
    found.unwrap_or_else(|| either!("Otros dispositivos", "Other devices").into())
}

/// The short one, which is always in English.
pub fn class_name(class: Option<&Guid>) -> String {
    let name = class.map(|class| class_text(class, SetupDiClassNameFromGuidW));
    name.unwrap_or_default()
}

/// Those that are not hidden. If it cannot be known, none is.
pub fn shown_classes() -> Option<Vec<Guid>> {
    const WITHOUT_HIDDEN: u32 = 2;
    let mut all = vec![Guid::default(); 512];
    let mut count = 0;
    // SAFETY: the size is that of the buffer.
    let is_done = unsafe {
        let size = all.len() as u32;
        SetupDiBuildClassInfoList(WITHOUT_HIDDEN, all.as_mut_ptr(), size, &mut count) != 0
    };
    all.truncate(count as usize);
    (is_done && count > 0).then_some(all)
}

// --- What they have reserved ---

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Resource {
    /// From the first one to the last one.
    Ports(u64, u64),
    Line(u32),
    Memory(u64, u64),
    Dma(u32),
}

/// `MEM_DES`, `IO_DES`, `IRQ_DES` or `DMA_DES`.
fn decode_resource(kind: u32, data: &[u8]) -> Option<Resource> {
    let number = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let long = |at: usize| Some(u64::from_le_bytes(*data.get(at..)?.first_chunk()?));
    Some(match kind {
        1 | 7 => Resource::Memory(long(8)?, long(16)?),
        2 => Resource::Ports(long(8)?, long(16)?),
        3 => Resource::Dma(number(12)?),
        4 => Resource::Line(number(12)?),
        _ => return None,
    })
}

pub fn resources(id: &str) -> Vec<Resource> {
    const GIVEN: u32 = 2;
    const BY_FIRMWARE: u32 = 3;
    const ALL: u32 = 0;
    let mut found = Vec::new();
    // SAFETY: the pointers are valid, the sizes are those of the buffers and each handle is let go of.
    unsafe {
        let (mut device, mut given) = (0, 0);
        if CM_Locate_DevNodeW(&mut device, wide(id).as_ptr(), 0) != 0
            || [GIVEN, BY_FIRMWARE]
                .iter()
                .all(|&which| CM_Get_First_Log_Conf(&mut given, device, which) != 0)
        {
            return found;
        }
        let mut last = given;
        loop {
            let (mut next, mut kind, mut size) = (0, 0, 0);
            let result = CM_Get_Next_Res_Des(&mut next, last, ALL, &mut kind, 0);
            if last != given {
                CM_Free_Res_Des_Handle(last);
            }
            if result != 0 {
                break;
            }
            last = next;
            CM_Get_Res_Des_Data_Size(&mut size, next, 0);
            let mut data = vec![0; size as usize];
            if CM_Get_Res_Des_Data(next, data.as_mut_ptr(), size, 0) == 0 {
                found.extend(decode_resource(kind, &data));
            }
        }
        CM_Free_Log_Conf_Handle(given);
    }
    found.sort();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn properties() {
        let bytes = |text: &str| -> Vec<u8> {
            let units = text.encode_utf16();
            units.flat_map(u16::to_le_bytes).collect()
        };
        assert_eq!(
            decode(0x12, &bytes("uno\0")),
            Some(Value::Text("uno".into()))
        );
        let texts = Value::Texts(vec!["uno".into(), "dos".into()]);
        assert_eq!(decode(0x2012, &bytes("uno\0dos\0\0")), Some(texts));
        assert_eq!(decode(0x07, &[1, 2, 0, 0]), Some(Value::Number(0x201)));
        assert_eq!(decode(0x07, &[1]), None);
        assert_eq!(decode(0x11, &[0xFF]), Some(Value::Truth(true)));
    }

    #[test]
    fn reserved() {
        let mut data = [0; 32];
        data[8] = 0x60;
        data[16] = 0x64;
        assert_eq!(decode_resource(2, &data), Some(Resource::Ports(0x60, 0x64)));
        data[12] = 9;
        assert_eq!(decode_resource(4, &data), Some(Resource::Line(9)));
        assert_eq!(decode_resource(1, &data[..10]), None);
    }
}
