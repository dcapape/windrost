//! Las funciones del registro que hacen con una sola llamada lo que otras en varias, y las
//! de guardar y cargar partes del registro como un archivo, que no se puede.

use super::*;
use crate::environment::ExpandEnvironmentStringsW;
use crate::module::{FreeLibrary, LoadLibraryExW};
use crate::resource::{FindResourceW, LoadResource, SizeofResource};
use core::ptr;

const CURRENT_USER: u64 = 0xFFFF_FFFF_8000_0001;
const NO_MORE_ITEMS: u32 = 259;
const READ: u32 = 0x2_0019;
const WRITE: u32 = 0x2_0006;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegOpenCurrentUser(access: u32, result: *mut u64) -> u32 {
    unsafe { RegOpenKeyExW(CURRENT_USER, ptr::null(), 0, access, result) }
}

/// Solo está el registro de este equipo.
unsafe fn connect(machine: Option<Vec<u16>>, key: u64, result: *mut u64) -> u32 {
    const BAD_NET_PATH: u32 = 53;
    if result.is_null() {
        return error::INVALID_PARAMETER;
    }
    let name = String::from_utf16_lossy(&machine.unwrap_or_default());
    let name = name.trim_start_matches('\\');
    if !name.is_empty() && !name.eq_ignore_ascii_case(crate::system::COMPUTER) {
        return BAD_NET_PATH;
    }
    unsafe { *result = key };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegConnectRegistryW(
    machine: *const u16,
    key: u64,
    result: *mut u64,
) -> u32 {
    unsafe { connect(given(machine), key, result) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegConnectRegistryA(
    machine: *const u8,
    key: u64,
    result: *mut u64,
) -> u32 {
    unsafe { connect(narrow(machine), key, result) }
}

#[unsafe(no_mangle)]
pub extern "system" fn RegDisablePredefinedCacheEx() -> u32 {
    0
}

/// Una clave por otra para todo el programa.
#[unsafe(no_mangle)]
pub extern "system" fn RegOverridePredefKey(_key: u64, _new: u64) -> u32 {
    error::NOT_SUPPORTED
}

/// Hace falta un privilegio que nadie tiene, como en Windows sin ser administrador.
macro_rules! need_privilege {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            const PRIVILEGE_NOT_HELD: u32 = 1314;
            PRIVILEGE_NOT_HELD
        }
    )* };
}

need_privilege! { RegLoadKeyW RegUnLoadKeyW RegSaveKeyW RegSaveKeyExW RegRestoreKeyW }

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteTreeA(key: u64, path: *const u8) -> u32 {
    let mut path = unsafe { narrow(path) }.unwrap_or_default();
    path.push(0);
    unsafe { RegDeleteTreeW(key, path.as_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegDeleteKeyValueW(
    key: u64,
    path: *const u16,
    name: *const u16,
) -> u32 {
    unsafe {
        let mut found = 0;
        let status = RegOpenKeyExW(key, path, 0, WRITE, &mut found);
        if status != 0 {
            return status;
        }
        let status = RegDeleteValueW(found, name);
        RegCloseKey(found);
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegSetKeyValueA(
    key: u64,
    path: *const u8,
    name: *const u8,
    kind: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    unsafe {
        let mut found = 0;
        let none = ptr::null_mut();
        let path = if path.is_null() {
            c"".as_ptr().cast()
        } else {
            path
        };
        let status = RegCreateKeyExA(key, path, 0, none, 0, WRITE, 0, &mut found, none.cast());
        if status != 0 {
            return status;
        }
        let status = RegSetValueExA(found, name, 0, kind, data, size);
        RegCloseKey(found);
        status
    }
}

/// Copia los valores y las claves de dentro. Con las dos abiertas.
unsafe fn copy_all(from: u64, to: u64) -> u32 {
    const LONGEST_VALUE: usize = 16_384;
    let none = ptr::null_mut();
    unsafe {
        let mut name = alloc::vec![0; LONGEST_VALUE];
        for index in 0.. {
            let (mut length, mut kind, mut size) = (LONGEST_VALUE as u32, 0, 0);
            let place = name.as_mut_ptr();
            let status = RegEnumValueW(
                from,
                index,
                place,
                &mut length,
                none,
                &mut kind,
                ptr::null_mut(),
                &mut size,
            );
            match status {
                0 | error::MORE_DATA => {}
                NO_MORE_ITEMS => break,
                status => return status,
            }
            let mut data = alloc::vec![0u8; size as usize];
            let bytes = data.as_mut_ptr();
            let status =
                RegQueryValueExW(from, place, ptr::null_mut(), &mut kind, bytes, &mut size);
            if status != 0 {
                return status;
            }
            let status = RegSetValueExW(to, place, 0, kind, bytes, size);
            if status != 0 {
                return status;
            }
        }
        // Todas las claves antes de crear ninguna: la copia puede estar dentro.
        let mut children = Vec::new();
        for index in 0.. {
            let mut length = name.len() as u32;
            let place = name.as_mut_ptr();
            let status = RegEnumKeyExW(
                from,
                index,
                place,
                &mut length,
                none,
                ptr::null_mut(),
                none,
                ptr::null_mut(),
            );
            match status {
                0 => children.push([&name[..length as usize], &[0]].concat()),
                NO_MORE_ITEMS => break,
                status => return status,
            }
        }
        for child in children {
            let (mut source, mut target) = (0, 0);
            let mut status = RegOpenKeyExW(from, child.as_ptr(), 0, READ, &mut source);
            if status != 0 {
                return status;
            }
            status = RegCreateKeyW(to, child.as_ptr(), &mut target);
            if status == 0 {
                status = copy_all(source, target);
                RegCloseKey(target);
            }
            RegCloseKey(source);
            if status != 0 {
                return status;
            }
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegCopyTreeW(from: u64, path: *const u16, to: u64) -> u32 {
    unsafe {
        let mut source = 0;
        let status = RegOpenKeyExW(from, path, 0, READ, &mut source);
        if status != 0 {
            return status;
        }
        let status = copy_all(source, to);
        RegCloseKey(source);
        status
    }
}

/// Un texto de una biblioteca: van de 16 en 16, cada uno con su longitud delante.
unsafe fn text_of(module: u64, number: u32) -> Option<Vec<u16>> {
    const TEXTS: u64 = 6;
    unsafe {
        let group = FindResourceW(module, (number as u64 >> 4) + 1, TEXTS);
        if group == 0 {
            return None;
        }
        let size = SizeofResource(module, group) as usize;
        let mut rest =
            core::slice::from_raw_parts(LoadResource(module, group) as *const u16, size / 2);
        for _ in 0..number & 0xF {
            let (&length, after) = rest.split_first()?;
            rest = after.get(length as usize..)?;
        }
        let (&length, after) = rest.split_first()?;
        (length > 0).then(|| after.get(..length as usize).map(<[u16]>::to_vec))?
    }
}

/// Un valor que puede estar en una biblioteca, para cada idioma: `@archivo,-número`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegLoadMUIStringW(
    key: u64,
    name: *const u16,
    target: *mut u16,
    size: u32,
    needed: *mut u32,
    flags: u32,
    folder: *const u16,
) -> u32 {
    const TRUNCATE: u32 = 1;
    /// Las que llevan variables se dan ya cambiadas.
    const ANY_TEXT: u32 = 2;
    const MISSING_TEXT: u32 = 15_100;
    if target.is_null() && size > 0 {
        return error::INVALID_PARAMETER;
    }
    unsafe {
        let mut length = 0;
        let none = ptr::null_mut();
        let read = |data: *mut u8, length: &mut u32| {
            RegGetValueW(key, ptr::null(), name, ANY_TEXT, none, data, length)
        };
        let status = read(ptr::null_mut(), &mut length);
        if status != 0 {
            return status;
        }
        let mut text = alloc::vec![0u16; length as usize / 2 + 1];
        let status = read(text.as_mut_ptr().cast(), &mut length);
        if status != 0 {
            return status;
        }
        text.truncate(wide(text.as_ptr()).len());
        if let Some(place) = text.strip_prefix(&[b'@' as u16]) {
            let place = String::from_utf16_lossy(place);
            // Detrás del número puede ir un comentario.
            let place = place.split(';').next().unwrap_or_default();
            let Some((file, number)) = place.rsplit_once(",-") else {
                return MISSING_TEXT;
            };
            let mut path = given(folder).unwrap_or_default();
            if !path.is_empty() {
                path.push(b'\\' as u16);
            }
            path.extend(file.encode_utf16().chain([0]));
            let mut whole = [0; 1024];
            ExpandEnvironmentStringsW(path.as_ptr(), whole.as_mut_ptr(), whole.len() as u32);
            const AS_DATA: u32 = 2;
            let module = LoadLibraryExW(whole.as_ptr(), 0, AS_DATA);
            if module == 0 {
                return crate::GetLastError();
            }
            let found = number
                .trim()
                .parse()
                .ok()
                .and_then(|number| text_of(module, number));
            FreeLibrary(module);
            let Some(found) = found else {
                return MISSING_TEXT;
            };
            text = found;
        }
        text.push(0);
        let all = text.len() as u32 * 2;
        if !needed.is_null() {
            *needed = all;
        }
        if size < all {
            if flags & TRUNCATE == 0 || size < 2 {
                return error::MORE_DATA;
            }
            text.truncate(size as usize / 2 - 1);
            text.push(0);
        }
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
    }
    0
}
