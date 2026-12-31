//! The stores of the system: the user's and the machine's. They are in the registry, where Windows
//! has them and in its format. Mozilla's roots, which are the ones of windrost, are inside this DLL and
//! nobody can remove them.

use crate::bcrypt::keeper;
use crate::certificate::Data;
use crate::store::{Store, deserialize_one, serialize_one};
use crate::{Result, error, hash};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;
use webpki_root_certs::TLS_SERVER_ROOT_CERTS;

/// The ones that are always there, and what they are called for the user.
pub const STORES: [(&str, &str); 8] = [
    ("MY", "Personal"),
    ("Root", "Entidades de certificación raíz de confianza"),
    ("Trust", "Confianza empresarial"),
    ("CA", "Entidades de certificación intermedias"),
    ("TrustedPublisher", "Editores de confianza"),
    ("Disallowed", "Certificados en los que no se confía"),
    ("AuthRoot", "Entidades de certificación raíz de terceros"),
    ("TrustedPeople", "Personas de confianza"),
];

const PATH: &str = r"SOFTWARE\Microsoft\SystemCertificates";
const VALUE: &str = "Blob";

pub const USER: u64 = 0xFFFF_FFFF_8000_0001;
pub const MACHINE: u64 = 0xFFFF_FFFF_8000_0002;

/// What a program asks for when opening one.
pub mod flag {
    /// Which place it is of.
    pub const PLACE: u32 = 0xFF_0000;
    pub const OF_USER: u32 = 0x1_0000;
    pub const OF_MACHINE: u32 = 0x2_0000;
    pub const DELETE: u32 = 0x10;
    pub const CREATE_NEW: u32 = 0x2000;
    pub const OPEN_EXISTING: u32 = 0x4000;
    pub const READ_ONLY: u32 = 0x8000;
}

const READ: u32 = 0x2_0019;
const NO_MORE_ITEMS: u32 = 259;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RegOpenKeyExW(key: u64, path: *const u16, options: u32, access: u32, new: *mut u64) -> u32;
    fn RegCreateKeyExW(
        key: u64,
        path: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const u8,
        new: *mut u64,
        disposition: *mut u32,
    ) -> u32;
    fn RegCloseKey(key: u64) -> u32;
    fn RegEnumKeyExW(
        key: u64,
        index: u32,
        name: *mut u16,
        size: *mut u32,
        reserved: *const u32,
        class: *mut u16,
        class_size: *mut u32,
        time: *mut u64,
    ) -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegSetKeyValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
    fn RegNotifyChangeKeyValue(key: u64, below: i32, what: u32, event: u64, later: i32) -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct Key(u64);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: it is its own, and nobody uses it afterwards.
        unsafe { RegCloseKey(self.0) };
    }
}

impl Key {
    fn open(root: u64, path: &str) -> Result<Self> {
        let mut key = 0;
        // SAFETY: the path ends in a null.
        match unsafe { RegOpenKeyExW(root, wide(path).as_ptr(), 0, READ, &mut key) } {
            0 => Ok(Self(key)),
            error => Err(error),
        }
    }

    fn create(root: u64, path: &str) -> Result<Self> {
        const WRITE: u32 = 0x2_0006;
        let mut key = 0;
        // SAFETY: likewise, and what is null is optional.
        let result = unsafe {
            RegCreateKeyExW(
                root,
                wide(path).as_ptr(),
                0,
                ptr::null(),
                0,
                READ | WRITE,
                ptr::null(),
                &mut key,
                ptr::null_mut(),
            )
        };
        match result {
            0 => Ok(Self(key)),
            error => Err(error),
        }
    }

    fn names(&self) -> Vec<String> {
        let one = |index| {
            let mut name = [0; 256];
            let mut size = name.len() as u32;
            let none = ptr::null_mut();
            // SAFETY: the sizes are those of the buffers, and the rest is optional.
            let result = unsafe {
                let name = name.as_mut_ptr();
                RegEnumKeyExW(
                    self.0,
                    index,
                    name,
                    &mut size,
                    ptr::null(),
                    none,
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            match result {
                0 => Some(String::from_utf16_lossy(&name[..size as usize])),
                NO_MORE_ITEMS => None,
                _ => None,
            }
        };
        (0..).map_while(one).collect()
    }

    fn bytes(&self, path: &str) -> Option<Vec<u8>> {
        const BINARY: u32 = 0x8;
        let (path, name) = (wide(path), wide(VALUE));
        let mut size = 0;
        let none = ptr::null_mut();
        let read = |data: *mut u8, size: &mut u32| {
            // SAFETY: the texts end in a null and `data` has that room.
            unsafe {
                RegGetValueW(
                    self.0,
                    path.as_ptr(),
                    name.as_ptr(),
                    BINARY,
                    none,
                    data,
                    size,
                )
            }
        };
        if read(ptr::null_mut(), &mut size) != 0 {
            return None;
        }
        let mut data = alloc::vec![0; size as usize];
        if read(data.as_mut_ptr(), &mut size) != 0 {
            return None;
        }
        data.truncate(size as usize);
        Some(data)
    }
}

/// Where a store is saved.
#[derive(Clone)]
pub struct Place {
    root: u64,
    /// The key with its certificates, each in one with its SHA-1 as the name.
    path: String,
}

impl Place {
    fn new(root: u64, store: &str) -> Self {
        Self {
            root,
            path: alloc::format!(r"{PATH}\{store}\Certificates"),
        }
    }

    /// What the user trusts, which only changes if they say so.
    pub fn needs_consent(&self) -> bool {
        let roots = Self::new(self.root, "Root");
        self.path.eq_ignore_ascii_case(&roots.path)
    }

    pub fn load(&self) -> Vec<Arc<Data>> {
        let Ok(key) = Key::open(self.root, &self.path) else {
            return Vec::new();
        };
        let names = key.names().into_iter();
        let all = names.filter_map(|name| {
            let bytes = key.bytes(&name)?;
            Some(deserialize_one(&bytes)?.0)
        });
        let mut all: Vec<_> = all.collect();
        // Any program can write in the registry: only those that the user has accepted count.
        if !all.is_empty() && self.needs_consent() {
            let trusted = keeper::trusted();
            all.retain(|data| {
                let hash = data.hash(hash::SHA256);
                trusted.iter().any(|one| one[..] == hash[..])
            });
        }
        all
    }

    fn of(&self, data: &Data) -> String {
        let hash = data.hash(hash::SHA1);
        let name: String = hash.iter().map(|b| alloc::format!("{b:02X}")).collect();
        alloc::format!(r"{}\{name}", self.path)
    }

    pub fn save(&self, data: &Data) -> Result {
        const BINARY: u32 = 3;
        let bytes = serialize_one(data);
        let (path, name) = (wide(&self.of(data)), wide(VALUE));
        let size = bytes.len() as u32;
        // SAFETY: the texts end in a null and the size is that of the data.
        let result = unsafe {
            let (path, name) = (path.as_ptr(), name.as_ptr());
            RegSetKeyValueW(self.root, path, name, BINARY, bytes.as_ptr(), size)
        };
        match result {
            0 => Ok(()),
            error => Err(0x8007_0000 | error),
        }
    }

    pub fn delete(&self, data: &Data) -> Result {
        // SAFETY: the text ends in a null.
        match unsafe { RegDeleteTreeW(self.root, wide(&self.of(data)).as_ptr()) } {
            // Another program may have done it.
            0 | error::FILE_NOT_FOUND => Ok(()),
            error => Err(0x8007_0000 | error),
        }
    }

    /// Sets `event` the next time something changes in it.
    pub fn notify(&self, event: u64) -> Result<Watch> {
        const NAMES_AND_VALUES: u32 = 1 | 4;
        let key = Key::create(self.root, &self.path)?;
        // SAFETY: the event is given by the program.
        match unsafe { RegNotifyChangeKeyValue(key.0, 1, NAMES_AND_VALUES, event, 1) } {
            0 => Ok(Watch(key)),
            error => Err(error),
        }
    }
}

/// While it is there, its event can still be set.
pub struct Watch(#[expect(dead_code, reason = "it only has to stay open")] Key);

/// The certificates of Mozilla's roots that meet a condition.
pub fn builtin(wanted: impl Fn(&Data) -> bool) -> Vec<Arc<Data>> {
    let all = TLS_SERVER_ROOT_CERTS.iter();
    let all = all.filter_map(|der| Data::parse(der));
    all.filter(|data| wanted(data)).collect()
}

/// Those that someone has put in a store of the system, without those that are always there.
pub fn added(store: &str, only_machine: bool) -> Vec<Arc<Data>> {
    let mut found = Place::new(MACHINE, store).load();
    if !only_machine {
        found.extend(Place::new(USER, store).load());
    }
    found
}

fn exists(root: u64, name: &str) -> bool {
    Key::open(root, &alloc::format!(r"{PATH}\{name}")).is_ok()
}

fn is_usual(name: &str) -> bool {
    STORES.iter().any(|one| one.0.eq_ignore_ascii_case(name))
}

/// The names of the stores of the user or of the machine. Those of the machine can be seen from
/// the user.
pub fn names(root: u64) -> Vec<String> {
    let mut names: Vec<String> = STORES.iter().map(|one| one.0.into()).collect();
    let roots = if root == USER {
        &[USER, MACHINE][..]
    } else {
        &[MACHINE]
    };
    for &root in roots {
        let Ok(key) = Key::open(root, PATH) else {
            continue;
        };
        for name in key.names() {
            if !names.iter().any(|one| one.eq_ignore_ascii_case(&name)) {
                names.push(name);
            }
        }
    }
    names
}

pub fn root_of(flags: u32) -> Option<u64> {
    match flags & flag::PLACE {
        // Not saying it is the user's.
        0 | flag::OF_USER => Some(USER),
        flag::OF_MACHINE => Some(MACHINE),
        _ => None,
    }
}

/// `None` if it was asked to delete it, and it is done. With `only_registry`, what the machine or
/// windrost add does not go inside.
pub fn open(name: &str, flags: u32, only_registry: bool) -> Result<Option<Arc<Store>>> {
    const FILE_EXISTS: u32 = 80;
    if name.is_empty() {
        return Err(error::INVALID_ARGUMENT);
    }
    let read_only = flags & flag::READ_ONLY != 0;
    let Some(root) = root_of(flags) else {
        // Those of the services, of the domain or of its rules. windrost has nothing like that.
        return match flags & (flag::DELETE | flag::CREATE_NEW) {
            0 if is_usual(name) => Ok(Some(Store::joined(Vec::new(), true))),
            0 => Err(error::FILE_NOT_FOUND),
            _ => Err(error::ACCESS_DENIED),
        };
    };
    let path = alloc::format!(r"{PATH}\{name}");
    let there = exists(root, name);
    if flags & flag::DELETE != 0 {
        if !there {
            return Err(error::FILE_NOT_FOUND);
        }
        // SAFETY: the text ends in a null.
        return match unsafe { RegDeleteTreeW(root, wide(&path).as_ptr()) } {
            0 => Ok(None),
            error => Err(error),
        };
    }
    let above = root == USER && !only_registry && exists(MACHINE, name);
    let known = there || above || is_usual(name);
    if known && flags & flag::CREATE_NEW != 0 {
        return Err(FILE_EXISTS);
    }
    if !known {
        if read_only || flags & flag::OPEN_EXISTING != 0 {
            return Err(error::FILE_NOT_FOUND);
        }
        Key::create(root, &path)?;
    }
    let mut children = Vec::from([Store::placed(Place::new(root, name))]);
    if only_registry {
        return Ok(Some(Store::joined(children, read_only)));
    }
    if root == USER {
        children.push(Store::placed(Place::new(MACHINE, name)));
    }
    if ["ROOT", "AUTHROOT"]
        .iter()
        .any(|one| one.eq_ignore_ascii_case(name))
    {
        children.push(Store::fixed(builtin(|_| true)));
    }
    Ok(Some(Store::joined(children, read_only)))
}
