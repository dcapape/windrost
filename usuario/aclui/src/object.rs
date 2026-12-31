//! What a program says of its object, ready for the dialogs.

use crate::rules::{Kind, Object};
use comun::access::{self, AUDIT_PART, FILES, FOLDERS, LIST_PART, OWNER_PART};
use comun::nt::file;
use ordenes::descriptor::Descriptor;
use ordenes::registry::Answer;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows::Win32::Security::Authorization::UI::*;
use windows::Win32::Security::{OBJECT_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR};
use windows::core::{BOOL, Error, Interface, PCWSTR, Result};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn GetSecurityDescriptorControl(
        descriptor: *const c_void,
        control: *mut u16,
        revision: *mut u32,
    ) -> i32;
    fn GetSecurityDescriptorLength(descriptor: *const c_void) -> u32;
    fn MakeSelfRelativeSD(descriptor: *const c_void, target: *mut u8, size: *mut u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(block: *mut c_void) -> *mut c_void;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn LoadStringW(module: usize, id: u32, target: *mut u16, size: i32) -> i32;
}

/// How many rows of rights fit in the page.
const MOST_ROWS: usize = 12;
/// `ERROR_INVALID_SECURITY_DESCR`.
const INVALID: u32 = 1338;

pub struct Shown {
    pub information: ISecurityInformation,
    pub title: String,
    name: String,
    pub is_read_only: bool,
    has_audit: bool,
    /// The rights that the page shows.
    pub rows: Vec<(u32, &'static str)>,
    kind: &'static Kind,
}

/// A text, or the number of one of the resources of the program.
///
/// # Safety
/// If it is a text, it ends in a null.
unsafe fn text(module: usize, text: PCWSTR) -> String {
    let at = text.0 as usize;
    if at == 0 {
        return String::new();
    }
    // SAFETY: whoever calls guarantees it. With size zero it gives a pointer to the text itself, which
    // does not end in a null.
    unsafe {
        if at >> 16 != 0 {
            return String::from_utf16_lossy(text.as_wide());
        }
        let mut place: *const u16 = null();
        let size = LoadStringW(module, at as u32, (&raw mut place).cast(), 0);
        match size > 0 && !place.is_null() {
            true => String::from_utf16_lossy(std::slice::from_raw_parts(place, size as usize)),
            false => String::new(),
        }
    }
}

/// The dialogs want what lasts until the end of the program, as what there is of the files and the keys. It
/// is a few hundred bytes for each page that is created.
fn kept<T>(all: Vec<T>) -> &'static [T] {
    Vec::leak(all)
}

fn kept_text(text: String) -> &'static str {
    String::leak(text)
}

/// The code of Windows of an error of COM.
fn code(error: Error) -> u32 {
    let whole = error.code().0 as u32;
    match whole >> 16 {
        0x8007 => whole & 0xFFFF,
        _ => whole,
    }
}

impl Shown {
    pub fn new(information: ISecurityInformation) -> Result<Self> {
        let mut data = SI_OBJECT_INFO::default();
        let (mut rights, mut count, mut usual) = (null_mut(), 0, 0);
        // SAFETY: the pointers are valid during the calls. What the program gives is its own, and is
        // read before calling it again.
        unsafe {
            information.GetObjectInformation(&mut data)?;
            let flags = SECURITY_INFO_PAGE_FLAGS(data.dwFlags.0 & SI_ADVANCED.0);
            let id = match data.dwFlags.0 & SI_OBJECT_GUID as u32 {
                0 => null(),
                _ => &raw const data.guidObjectType,
            };
            information.GetAccessRights(id, flags, &mut rights, &mut count, &mut usual)?;
        }
        let module = data.hInstance.0 as usize;
        let has = |flag: i32| data.dwFlags.0 & flag as u32 != 0;
        let mut all = Vec::new();
        let mut rows = Vec::new();
        let mut usual_rights = access::READ;
        for at in 0..count as usize {
            // SAFETY: there are as many as it has said.
            let (one, name) = unsafe {
                let one = *rights.add(at);
                (one, text(module, one.pszName))
            };
            let name = kept_text(name);
            if at == usual as usize {
                usual_rights = one.mask;
            }
            if one.dwFlags & SI_ACCESS_GENERAL as u32 != 0 && rows.len() < MOST_ROWS {
                rows.push((one.mask, name));
            }
            all.push((one, name));
        }
        // The names of its own, and those of several at once.
        let is_single = |mask: u32| mask.count_ones() == 1;
        let singles = all.iter().filter(|(one, _)| is_single(one.mask));
        let mut single: Vec<(u32, &'static str)> = Vec::new();
        for (one, name) in singles {
            if single.iter().all(|(mask, _)| *mask != one.mask) {
                single.push((one.mask, name));
            }
        }
        let several = all.iter().filter(|(one, _)| !is_single(one.mask));
        let several: Vec<_> = several.map(|(one, name)| (one.mask, *name)).collect();
        // What no name of a single right says is still there to be marked.
        let named = single.iter().fold(0, |sum, one| sum | one.0);
        let whole = all.iter().fold(0, |sum, (one, _)| sum | one.mask);
        for bit in (0..u32::BITS).map(|bit| 1 << bit) {
            if whole & bit & !named != 0 {
                single.push((bit, usual_name(bit)));
            }
        }
        if rows.is_empty() {
            rows = several.iter().chain(&single).copied().collect();
            rows.truncate(MOST_ROWS);
        }

        let name = match data.pszObjectName.is_null() {
            true => String::new(),
            // SAFETY: it is a text, or a number.
            false => unsafe { text(module, PCWSTR(data.pszObjectName.0)) },
        };
        let title = match has(SI_PAGE_TITLE) {
            // SAFETY: as above.
            true => unsafe { text(module, PCWSTR(data.pszPageTitle.0)) },
            false => crate::title().into(),
        };
        let generic = [
            file::GENERIC_READ,
            file::GENERIC_WRITE,
            file::GENERIC_EXECUTE,
            file::GENERIC_ALL,
        ];
        let generic = generic.map(|right| {
            let (mut flags, mut mask) = (0, right);
            // SAFETY: the pointers are valid during the call. If it does not know, it stays as it is.
            let _ = unsafe { information.MapGeneric(null(), &mut flags, &mut mask) };
            (right, mask)
        });
        let map = move |rights: u32| {
            let pairs = generic.iter();
            pairs.fold(rights, |now, (from, to)| match rights & from {
                0 => now,
                _ => now & !from | to,
            })
        };
        let preset = |&(mask, name): &(u32, &'static str)| {
            let width = (name.chars().count() as i16 * 5 + 12).clamp(40, 110);
            (map(mask), name, width)
        };
        let presets: Vec<_> = several.iter().take(3).map(preset).collect();
        let is_read_only = has(SI_READONLY);
        let kind = Kind {
            title: "Permisos del objeto",
            this: "este objeto",
            above: "su contenedor",
            rights: kept(single),
            names: kept(several),
            presets: kept(presets),
            usual: map(usual_rights),
            hidden: 0,
            scopes: scopes(&information, module, has(SI_CONTAINER)),
            widths: [450, 340],
            stops: [40, 230, 345, 375],
            map: Box::leak(Box::new(map)),
            has_owner: has(SI_EDIT_OWNER) && !has(SI_OWNER_READONLY),
            has_inheritance: !has(SI_NO_ACL_PROTECT),
        };
        Ok(Self {
            information,
            title,
            name,
            is_read_only,
            has_audit: has(SI_EDIT_AUDITS.0 as i32),
            rows,
            kind: Box::leak(Box::new(kind)),
        })
    }

    pub fn map(&self, rights: u32) -> u32 {
        (self.kind.map)(rights)
    }
}

/// Those that any object has.
fn usual_name(right: u32) -> &'static str {
    match right {
        file::DELETE => "Eliminar",
        file::READ_CONTROL => "Leer permisos",
        file::WRITE_DAC => "Cambiar permisos",
        file::WRITE_OWNER => "Tomar posesión",
        file::SYNCHRONIZE => "Sincronizar",
        _ => kept_text(format!("Permiso {right:#x}")),
    }
}

fn scopes(
    information: &ISecurityInformation,
    module: usize,
    is_container: bool,
) -> &'static [(u8, &'static str)] {
    const ONLY_THIS: (u8, &str) = (0, "Solo este objeto");
    if !is_container {
        return &[ONLY_THIS];
    }
    let (mut types, mut count) = (null_mut(), 0);
    let mut all = Vec::new();
    // SAFETY: the pointers are valid, and there are as many as it says.
    unsafe {
        if information.GetInheritTypes(&mut types, &mut count).is_ok() {
            for at in 0..count as usize {
                let one = &*types.add(at);
                let name = kept_text(text(module, one.pszName));
                all.push((one.dwFlags.0 as u8, name));
            }
        }
    }
    match all.is_empty() {
        true => &[
            (FILES | FOLDERS, "Este objeto y los que contiene"),
            ONLY_THIS,
        ],
        false => kept(all),
    }
}

impl Object for Shown {
    fn kind(&self) -> &'static Kind {
        self.kind
    }

    fn name(&self) -> String {
        self.name.clone()
    }

    fn read(&self) -> Answer<Descriptor> {
        match self.get(OWNER_PART | LIST_PART)? {
            // It has none: everybody can do everything.
            None => Ok(Descriptor::default()),
            Some(data) => Descriptor::parse(&data).ok_or(INVALID),
        }
    }

    fn write(&self, parts: u32, new: &Descriptor) -> Answer {
        self.set(parts, new.bytes(access::AUTO_INHERITED))
    }

    fn has_audit(&self) -> bool {
        self.has_audit
    }

    fn read_audit(&self) -> Answer<Descriptor> {
        let data = self.get(AUDIT_PART)?;
        let none = Descriptor {
            list: Some(Vec::new()),
            ..Descriptor::default()
        };
        data.map_or(Ok(none), |data| {
            Descriptor::parse_audit(&data).ok_or(INVALID)
        })
    }

    fn write_audit(&self, parts: u32, new: &Descriptor) -> Answer {
        self.set(parts, new.audit_bytes())
    }
}

impl Shown {
    /// Those parts in a single block, if there is any.
    fn get(&self, parts: u32) -> Answer<Option<Vec<u8>>> {
        const SELF_RELATIVE: u16 = 0x8000;
        let mut given = PSECURITY_DESCRIPTOR::default();
        let parts = OBJECT_SECURITY_INFORMATION(parts);
        // The function of the crate takes a `bool`, which is not what goes through.
        let get = Interface::vtable(&self.information).GetSecurity;
        let this = Interface::as_raw(&self.information);
        // SAFETY: the pointers are valid, and what it gives is released once with `LocalFree`.
        unsafe {
            get(this, parts, &mut given, BOOL(0)).ok().map_err(code)?;
            if given.0.is_null() {
                return Ok(None);
            }
            let (mut control, mut revision) = (0, 0);
            GetSecurityDescriptorControl(given.0, &mut control, &mut revision);
            let size = GetSecurityDescriptorLength(given.0);
            let data = match control & SELF_RELATIVE {
                0 => {
                    let mut size = 0;
                    MakeSelfRelativeSD(given.0, null_mut(), &mut size);
                    let mut data = vec![0; size as usize];
                    let done = MakeSelfRelativeSD(given.0, data.as_mut_ptr(), &mut size);
                    if done == 0 { Vec::new() } else { data }
                }
                _ => std::slice::from_raw_parts(given.0.cast(), size as usize).to_vec(),
            };
            LocalFree(given.0);
            Ok(Some(data))
        }
    }

    fn set(&self, parts: u32, mut data: Vec<u8>) -> Answer {
        let descriptor = PSECURITY_DESCRIPTOR(data.as_mut_ptr().cast());
        let parts = OBJECT_SECURITY_INFORMATION(parts);
        // SAFETY: the descriptor is whole and lasts for the call.
        unsafe { self.information.SetSecurity(parts, descriptor) }.map_err(code)
    }
}
