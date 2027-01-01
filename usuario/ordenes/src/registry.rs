//! The registry, for `autoria`, `reg.exe` and `regedit.exe`: the Windows functions with Rust types,
//! the names of the keys and how the data is shown.

use crate::descriptor::{self, Descriptor};
use comun::access;
use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};

/// A Win32 error.
pub type Answer<T = ()> = std::result::Result<T, u32>;

pub const FILE_NOT_FOUND: u32 = 2;
pub const ACCESS_DENIED: u32 = 5;
const INVALID_DATA: u32 = 13;
const MORE_DATA: u32 = 234;
const NO_MORE_ITEMS: u32 = 259;

pub const READ: u32 = 0x2_0019;
pub const WRITE: u32 = 0x2_0006;

pub const NONE: u32 = 0;
pub const SZ: u32 = 1;
pub const EXPAND_SZ: u32 = 2;
pub const BINARY: u32 = 3;
pub const DWORD: u32 = 4;
pub const DWORD_BIG_ENDIAN: u32 = 5;
pub const MULTI_SZ: u32 = 7;
pub const QWORD: u32 = 11;

const KINDS: [(u32, &str); 12] = [
    (NONE, "REG_NONE"),
    (SZ, "REG_SZ"),
    (EXPAND_SZ, "REG_EXPAND_SZ"),
    (BINARY, "REG_BINARY"),
    (DWORD, "REG_DWORD"),
    (DWORD_BIG_ENDIAN, "REG_DWORD_BIG_ENDIAN"),
    (6, "REG_LINK"),
    (MULTI_SZ, "REG_MULTI_SZ"),
    (8, "REG_RESOURCE_LIST"),
    (9, "REG_FULL_RESOURCE_DESCRIPTOR"),
    (10, "REG_RESOURCE_REQUIREMENTS_LIST"),
    (QWORD, "REG_QWORD"),
];

/// The maximum length of the name of a value, with its null.
const LONGEST: usize = 16384;

type RawKey = usize;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> *const c_void;
    fn LocalFree(block: *mut c_void) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(k: RawKey, path: *const u16, options: u32, access: u32, r: *mut RawKey)
    -> u32;
    fn RegCreateKeyExW(
        key: RawKey,
        path: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const c_void,
        result: *mut RawKey,
        disposition: *mut u32,
    ) -> u32;
    fn RegCloseKey(key: RawKey) -> u32;
    fn RegEnumKeyExW(
        key: RawKey,
        index: u32,
        name: *mut u16,
        size: *mut u32,
        reserved: *const u32,
        class: *mut u16,
        class_size: *mut u32,
        modified: *mut u64,
    ) -> u32;
    fn RegEnumValueW(
        key: RawKey,
        index: u32,
        name: *mut u16,
        size: *mut u32,
        reserved: *const u32,
        kind: *mut u32,
        data: *mut u8,
        data_size: *mut u32,
    ) -> u32;
    fn RegQueryInfoKeyW(
        key: RawKey,
        class: *mut u16,
        class_size: *mut u32,
        reserved: *const u32,
        children: *mut u32,
        longest_child: *mut u32,
        longest_class: *mut u32,
        values: *mut u32,
        longest_name: *mut u32,
        longest_data: *mut u32,
        security: *mut u32,
        modified: *mut u64,
    ) -> u32;
    fn RegQueryValueExW(
        key: RawKey,
        name: *const u16,
        reserved: *const u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegSetValueExW(
        key: RawKey,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegDeleteValueW(key: RawKey, name: *const u16) -> u32;
    fn RegDeleteTreeW(key: RawKey, path: *const u16) -> u32;
    fn RegDeleteKeyExW(key: RawKey, path: *const u16, view: u32, reserved: u32) -> u32;
    fn RegGetKeySecurity(key: RawKey, parts: u32, target: *mut u8, size: *mut u32) -> u32;
    fn SetSecurityInfo(
        object: RawKey,
        kind: u32,
        parts: u32,
        owner: *const u8,
        group: *const u8,
        list: *const u8,
        audit: *const u8,
    ) -> u32;
    fn RegRenameKey(key: RawKey, path: *const u16, name: *const u16) -> u32;
    fn ConvertStringSidToSidW(text: *const u16, sid: *mut *mut c_void) -> i32;
    fn LookupAccountSidW(
        system: *const u16,
        sid: *const c_void,
        name: *mut u16,
        name_size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
}

/// `MiosRegQueryAuthors`, from `kernel32/src/registry/mod.rs`. It is looked up when used because
/// these programs also open in Windows, which does not have it.
type QueryAuthors = unsafe extern "system" fn(
    key: RawKey,
    name: *const u16,
    times: *mut [u64; 2],
    texts: *mut u16,
    size: *mut u32,
) -> u32;

fn query_authors() -> Option<QueryAuthors> {
    // SAFETY: the names end in a null, and the function is of that type.
    unsafe {
        let module = GetModuleHandleA(c"kernel32.dll".as_ptr());
        let address = GetProcAddress(module, c"MiosRegQueryAuthors".as_ptr());
        std::mem::transmute::<*const c_void, Option<QueryAuthors>>(address)
    }
}

/// Is it recorded here who changes the registry? In Windows, no.
pub fn has_authors() -> bool {
    query_authors().is_some()
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

pub fn until_null(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

fn check(code: u32) -> Answer {
    match code {
        0 => Ok(()),
        code => Err(code),
    }
}

/// An open key.
pub struct Key {
    raw: RawKey,
    /// The predefined ones are not closed.
    is_root: bool,
}

impl Drop for Key {
    fn drop(&mut self) {
        if !self.is_root {
            // SAFETY: `open` or `create` opened it.
            unsafe { RegCloseKey(self.raw) };
        }
    }
}

pub struct Value {
    /// Empty for the default one.
    pub name: String,
    pub kind: u32,
    pub data: Vec<u8>,
}

/// When something was done, with which program and which user (their SID). Zero and empty if not
/// known.
#[derive(Clone, Default, PartialEq)]
pub struct Mark {
    pub time: u64,
    pub program: String,
    pub user: String,
}

#[derive(Clone, Default)]
pub struct Authors {
    pub created: Mark,
    pub modified: Mark,
}

/// The keys that paths start with: their short name, the long one and their number.
pub const ROOTS: [(&str, &str, u32); 5] = [
    ("HKCR", "HKEY_CLASSES_ROOT", 0x8000_0000),
    ("HKCU", "HKEY_CURRENT_USER", 0x8000_0001),
    ("HKLM", "HKEY_LOCAL_MACHINE", 0x8000_0002),
    ("HKU", "HKEY_USERS", 0x8000_0003),
    ("HKCC", "HKEY_CURRENT_CONFIG", 0x8000_0005),
];

/// A path written by someone.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    root: usize,
    /// What follows, without backslashes at the beginning or at the end. Empty if it is the root
    /// itself.
    pub rest: String,
}

impl Path {
    /// `None` if it does not start with one of the roots. In brush it is more convenient to write
    /// it with `/`, but a name can also contain it: it only counts if there is no `\`.
    pub fn parse(text: &str) -> Option<Self> {
        let text = match text.contains('\\') {
            true => text.to_owned(),
            false => text.replace('/', "\\"),
        };
        let (root, rest) = text.split_once('\\').unwrap_or((&text, ""));
        let same = |name: &str| name.eq_ignore_ascii_case(root);
        let root = ROOTS.iter().position(|(a, b, _)| same(a) || same(b))?;
        let rest = rest.trim_matches('\\').to_owned();
        Some(Self { root, rest })
    }

    pub fn root(&self) -> Key {
        Key {
            raw: ROOTS[self.root].2 as RawKey,
            is_root: true,
        }
    }

    pub fn open(&self, access: u32) -> Answer<Key> {
        self.root().open(&self.rest, access)
    }

    pub fn create(&self, access: u32) -> Answer<(Key, bool)> {
        self.root().create(&self.rest, access)
    }

    pub fn child(&self, name: &str) -> Self {
        let rest = match self.rest.is_empty() {
            true => name.to_owned(),
            false => format!(r"{}\{name}", self.rest),
        };
        Self { rest, ..*self }
    }

    /// The one that contains it and its name inside it, if it is not a root.
    pub fn split(&self) -> Option<(Self, &str)> {
        if self.rest.is_empty() {
            return None;
        }
        let (parent, name) = self.rest.rsplit_once('\\').unwrap_or(("", &self.rest));
        let parent = Self {
            rest: parent.to_owned(),
            ..*self
        };
        Some((parent, name))
    }

    pub fn same(&self, other: &Self) -> bool {
        self.root == other.root && self.rest.to_lowercase() == other.rest.to_lowercase()
    }
}

/// With the long name of the root.
impl std::fmt::Display for Path {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(ROOTS[self.root].1)?;
        match self.rest.is_empty() {
            true => Ok(()),
            false => write!(f, r"\{}", self.rest),
        }
    }
}

impl Key {
    pub fn open(&self, path: &str, access: u32) -> Answer<Self> {
        let mut raw = 0;
        // SAFETY: the pointers are valid during the call.
        check(unsafe { RegOpenKeyExW(self.raw, wide(path).as_ptr(), 0, access, &mut raw) })?;
        Ok(Self {
            raw,
            is_root: false,
        })
    }

    /// Opens it, creating it if missing. Also returns whether it is new.
    pub fn create(&self, path: &str, access: u32) -> Answer<(Self, bool)> {
        const CREATED: u32 = 1;
        let (mut raw, mut disposition) = (0, 0);
        // SAFETY: the pointers are valid during the call, or null because they are of no interest.
        check(unsafe {
            let path = wide(path);
            RegCreateKeyExW(
                self.raw,
                path.as_ptr(),
                0,
                null(),
                0,
                access,
                null(),
                &mut raw,
                &mut disposition,
            )
        })?;
        let key = Self {
            raw,
            is_root: false,
        };
        Ok((key, disposition == CREATED))
    }

    /// The names of the keys inside.
    pub fn children(&self) -> Answer<Vec<String>> {
        let mut names = Vec::new();
        // The longest one has 255 letters.
        let mut name = [0; 512];
        for index in 0.. {
            let mut size = name.len() as u32;
            // SAFETY: the pointers are valid during the call, or null.
            let code = unsafe {
                let (no, size) = (null_mut(), &mut size);
                RegEnumKeyExW(
                    self.raw,
                    index,
                    name.as_mut_ptr(),
                    size,
                    null(),
                    null_mut(),
                    no,
                    null_mut(),
                )
            };
            match code {
                0 => names.push(String::from_utf16_lossy(&name[..size as usize])),
                NO_MORE_ITEMS => break,
                code => return Err(code),
            }
        }
        Ok(names)
    }

    /// How many keys it has inside and the date of its last change.
    pub fn information(&self) -> Answer<(u32, u64)> {
        let (mut children, mut modified, no) = (0, 0, null_mut());
        // SAFETY: the pointers are valid during the call, or null.
        check(unsafe {
            RegQueryInfoKeyW(
                self.raw,
                null_mut(),
                no,
                null(),
                &mut children,
                no,
                no,
                no,
                no,
                no,
                no,
                &mut modified,
            )
        })?;
        Ok((children, modified))
    }

    /// The values, in the order in which they were created.
    pub fn values(&self) -> Answer<Vec<Value>> {
        let mut values = Vec::new();
        let (mut name, mut data) = (vec![0; LONGEST], vec![0; 4096]);
        let mut index = 0;
        loop {
            let (mut size, mut data_size) = (LONGEST as u32, data.len() as u32);
            let mut kind = 0;
            // SAFETY: the pointers are valid during the call, and the sizes are theirs.
            let code = unsafe {
                RegEnumValueW(
                    self.raw,
                    index,
                    name.as_mut_ptr(),
                    &mut size,
                    null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut data_size,
                )
            };
            match code {
                0 => {
                    values.push(Value {
                        name: String::from_utf16_lossy(&name[..size as usize]),
                        kind,
                        data: data[..data_size as usize].to_vec(),
                    });
                    index += 1;
                }
                MORE_DATA => data.resize((data_size as usize).max(2 * data.len()), 0),
                NO_MORE_ITEMS => return Ok(values),
                code => return Err(code),
            }
        }
    }

    pub fn value(&self, name: &str) -> Answer<Value> {
        let wide_name = wide(name);
        let mut data = vec![0; 1024];
        loop {
            let (mut kind, mut size) = (0, data.len() as u32);
            // SAFETY: the pointers are valid during the call, and the size is its own.
            let code = unsafe {
                RegQueryValueExW(
                    self.raw,
                    wide_name.as_ptr(),
                    null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut size,
                )
            };
            match code {
                0 => {
                    data.truncate(size as usize);
                    let name = name.to_owned();
                    return Ok(Value { name, kind, data });
                }
                MORE_DATA => data.resize((size as usize).max(2 * data.len()), 0),
                code => return Err(code),
            }
        }
    }

    pub fn set(&self, name: &str, kind: u32, data: &[u8]) -> Answer {
        let size = u32::try_from(data.len()).map_err(|_| INVALID_DATA)?;
        // SAFETY: the pointers are valid during the call, and the size is its own.
        check(unsafe {
            RegSetValueExW(self.raw, wide(name).as_ptr(), 0, kind, data.as_ptr(), size)
        })
    }

    pub fn delete_value(&self, name: &str) -> Answer {
        // SAFETY: the name ends in a null.
        check(unsafe { RegDeleteValueW(self.raw, wide(name).as_ptr()) })
    }

    /// Renames a value. Windows has no means for it: it is another value, with the same data.
    pub fn rename_value(&self, name: &str, new: &str) -> Answer {
        let value = self.value(name)?;
        self.set(new, value.kind, &value.data)?;
        self.delete_value(name)
    }

    /// Its owner and its list, as a descriptor. It needs `READ_CONTROL`.
    pub fn security(&self) -> Answer<Descriptor> {
        let data = self.descriptor(access::OWNER_PART | access::LIST_PART)?;
        Descriptor::parse(&data).ok_or(INVALID_DATA)
    }

    /// The rules of its audit, in the place of its list. It needs `SYSTEM_SECURITY`.
    pub fn audit(&self) -> Answer<Descriptor> {
        let data = self.descriptor(access::AUDIT_PART)?;
        Descriptor::parse_audit(&data).ok_or(INVALID_DATA)
    }

    pub fn set_audit(&self, parts: u32, new: &Descriptor) -> Answer {
        let list = descriptor::list(new.list.as_deref().unwrap_or_default());
        self.pass_on(parts, [null(), null(), list.as_ptr()])
    }

    fn descriptor(&self, parts: u32) -> Answer<Vec<u8>> {
        const BUFFER_TOO_SMALL: u32 = 122;
        let mut data = vec![0; 1024];
        loop {
            let mut size = data.len() as u32;
            // SAFETY: the size is that of the block.
            match unsafe { RegGetKeySecurity(self.raw, parts, data.as_mut_ptr(), &mut size) } {
                0 => return Ok(data),
                BUFFER_TOO_SMALL if size as usize > data.len() => data.resize(size as usize, 0),
                code => return Err(code),
            }
        }
    }

    /// The keys inside inherit the changes. The parts are its owner, its list and that of its audit.
    fn pass_on(&self, parts: u32, [owner, list, audit]: [*const u8; 3]) -> Answer {
        /// `SE_REGISTRY_KEY`.
        const KEY: u32 = 4;
        // SAFETY: those that `parts` says are whole.
        check(unsafe { SetSecurityInfo(self.raw, KEY, parts, owner, null(), list, audit) })
    }

    pub fn set_security(&self, parts: u32, new: &Descriptor) -> Answer {
        let list = new.list.as_deref().map(descriptor::list);
        let list = list.as_ref().map_or(null(), |list| list.as_ptr());
        self.pass_on(parts, [new.owner.as_ptr(), list, null()])
    }

    /// Renames a key inside it.
    pub fn rename(&self, name: &str, new: &str) -> Answer {
        // SAFETY: the texts end in a null.
        check(unsafe { RegRenameKey(self.raw, wide(name).as_ptr(), wide(new).as_ptr()) })
    }

    /// Whose the key is or, if its name is given, a value. In Windows only the date of the last
    /// change of the keys is known.
    pub fn authors(&self, name: Option<&str>) -> Answer<Authors> {
        let Some(query) = query_authors() else {
            let mut authors = Authors::default();
            if name.is_none() {
                authors.modified.time = self.information()?.1;
            }
            return Ok(authors);
        };
        let name = name.map(wide);
        let name = name.as_ref().map_or(null(), |name| name.as_ptr());
        let (mut times, mut texts, mut size) = ([0; 2], vec![0; 1024], 1024);
        loop {
            // SAFETY: the name ends in a null, and the size is that of the buffer.
            match unsafe { query(self.raw, name, &mut times, texts.as_mut_ptr(), &mut size) } {
                0 => break,
                // Another program may change it in between to an even longer one.
                MORE_DATA => texts.resize(size as usize, 0),
                code => return Err(code),
            }
        }
        let mut texts = texts.split(|&c| c == 0).map(String::from_utf16_lossy);
        let mut next = || texts.next().unwrap_or_default();
        let programs = [next(), next()];
        let users = [next(), next()];
        let [created, modified] = programs;
        let [creator, modifier] = users;
        let mark = |time, program, user| Mark {
            time,
            program,
            user,
        };
        Ok(Authors {
            created: mark(times[0], created, creator),
            modified: mark(times[1], modified, modifier),
        })
    }
}

/// Deletes a key with everything inside it. `view` is 0, or the 32-bit or 64-bit view.
pub fn delete(path: &Path, view: u32) -> Answer {
    const DELETE: u32 = 0x1_0000;
    let Some((parent, name)) = path.split() else {
        return Err(ACCESS_DENIED);
    };
    let parent = parent.open(READ | WRITE | view)?;
    let key = parent.open(name, READ | WRITE | DELETE | view)?;
    // SAFETY: the name ends in a null, and without it the key itself is emptied.
    unsafe {
        check(RegDeleteTreeW(key.raw, null()))?;
        check(RegDeleteKeyExW(parent.raw, wide(name).as_ptr(), view, 0))
    }
}

/// Name of a user, or their SID if they no longer exist.
pub fn account(sid: &str) -> String {
    let (mut name, mut domain) = ([0; 260], [0; 260]);
    let (mut name_size, mut domain_size, mut kind) = (260, 260, 0);
    let mut binary = null_mut();
    // SAFETY: the pointers are valid during the calls, and the SID is freed at the end.
    let found = unsafe {
        if ConvertStringSidToSidW(wide(sid).as_ptr(), &mut binary) == 0 {
            return sid.to_owned();
        }
        let found = LookupAccountSidW(
            null(),
            binary,
            name.as_mut_ptr(),
            &mut name_size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        );
        LocalFree(binary);
        found != 0
    };
    match found {
        true => format!(r"{}\{}", until_null(&domain), until_null(&name)),
        false => sid.to_owned(),
    }
}

// --- Types and data ---

/// Name of a type, if it is one of those that have one.
pub fn kind_name(kind: u32) -> Option<&'static str> {
    KINDS
        .iter()
        .find(|(k, _)| *k == kind)
        .map(|(_, name)| *name)
}

pub fn units(data: &[u8]) -> Vec<u16> {
    let unit = |pair: &[u8]| u16::from_le_bytes([pair[0], *pair.get(1).unwrap_or(&0)]);
    data.chunks(2).map(unit).collect()
}

/// A text as it is stored, with its null.
pub fn text_data(text: &str) -> Vec<u8> {
    wide(text).into_iter().flat_map(u16::to_le_bytes).collect()
}

/// And several.
pub fn multi_data<'a>(texts: impl IntoIterator<Item = &'a str>) -> Vec<u8> {
    let mut data: Vec<u8> = texts.into_iter().flat_map(text_data).collect();
    if data.is_empty() {
        data.extend([0; 2]);
    }
    data.extend([0; 2]);
    data
}

/// The texts of a value with several.
pub fn multi_texts(data: &[u8]) -> Vec<String> {
    let units = units(data);
    let mut texts: Vec<String> = units
        .split(|&c| c == 0)
        .map(String::from_utf16_lossy)
        .collect();
    while texts.last().is_some_and(String::is_empty) {
        texts.pop();
    }
    texts
}

/// The number a value contains, if it is of a numeric type and has its size.
pub fn number(kind: u32, data: &[u8]) -> Option<u64> {
    match (kind, data.len()) {
        (DWORD, 4) => Some(u32::from_le_bytes(data.try_into().ok()?).into()),
        (DWORD_BIG_ENDIAN, 4) => Some(u32::from_be_bytes(data.try_into().ok()?).into()),
        (QWORD, 8) => Some(u64::from_le_bytes(data.try_into().ok()?)),
        _ => None,
    }
}

pub fn is_text(kind: u32) -> bool {
    matches!(kind, SZ | EXPAND_SZ | MULTI_SZ)
}

/// Reads bytes written in hexadecimal, without separators.
pub fn parse_bytes(text: &str) -> Option<Vec<u8>> {
    if !text.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    // If a digit is missing, it is a zero at the beginning.
    let digits = match text.len() % 2 {
        0 => text.to_owned(),
        _ => format!("0{text}"),
    };
    let byte = |at| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    (0..digits.len()).step_by(2).map(byte).collect()
}

/// Number of a type by its name.
pub fn parse_kind(name: &str) -> Option<u32> {
    let name = name.to_uppercase();
    match &name[..] {
        "REG_DWORD_LITTLE_ENDIAN" => Some(DWORD),
        _ => KINDS
            .iter()
            .find(|(_, n)| *n == name)
            .map(|(kind, _)| *kind),
    }
}
