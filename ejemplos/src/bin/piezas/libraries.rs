//! Apuntar una biblioteca de tipos en el registro y encontrarla por su número.

use crate::{check, wide};
use std::mem::transmute_copy;

type Guid = [u8; 16];

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateTypeLib2(system: u32, file: *const u16, target: *mut u64) -> i32;
    fn LoadTypeLibEx(file: *const u16, how: u32, target: *mut u64) -> i32;
    fn RegisterTypeLib(library: u64, path: *const u16, help: *const u16) -> i32;
    fn UnRegisterTypeLib(
        id: *const Guid,
        major: u16,
        minor: u16,
        language: u32,
        system: u32,
    ) -> i32;
    fn LoadRegTypeLib(
        id: *const Guid,
        major: u16,
        minor: u16,
        language: u32,
        target: *mut u64,
    ) -> i32;
    fn QueryPathOfRegTypeLib(
        id: *const Guid,
        major: u16,
        minor: u16,
        language: u32,
        target: *mut *const u16,
    ) -> i32;
    fn SysStringLen(text: *const u16) -> u32;
}

const WINDOWS_64: u32 = 3;
const NO_REGISTER: u32 = 2;
const LIBRARY: Guid = *b"mi-os biblioteca";
const INTERFACE: Guid = *b"mi-os interfaces";

/// Una función de un objeto de COM, por su lugar en la tabla.
unsafe fn method<F: Copy>(object: u64, index: usize) -> F {
    unsafe { transmute_copy(&*(*(object as *const *const u64)).add(index)) }
}

type One = unsafe extern "system" fn(u64, u64) -> i32;
type Two = unsafe extern "system" fn(u64, u64, u64) -> i32;

unsafe fn release(object: u64) {
    type Release = unsafe extern "system" fn(u64) -> u32;
    if object != 0 {
        unsafe { method::<Release>(object, 2)(object) };
    }
}

pub fn run() {
    const DISPATCH: u32 = 4;
    let path = std::env::temp_dir().join("piezas.tlb");
    let path = wide(&path.to_string_lossy());
    // SAFETY: se llama a cada función con lo que pide.
    unsafe {
        let mut making = 0;
        CreateTypeLib2(WINDOWS_64, path.as_ptr(), &mut making);
        method::<One>(making, 4)(making, wide("Piezas").as_ptr() as u64);
        method::<Two>(making, 5)(making, 2, 1);
        method::<One>(making, 6)(making, LIBRARY.as_ptr() as u64);
        type Create = unsafe extern "system" fn(u64, *const u16, u32, *mut u64) -> i32;
        let mut kind = 0;
        method::<Create>(making, 3)(making, wide("IPieza").as_ptr(), DISPATCH, &mut kind);
        method::<One>(kind, 3)(kind, INTERFACE.as_ptr() as u64);
        release(kind);
        // `SaveAllChanges`.
        let saved = method::<unsafe extern "system" fn(u64) -> i32>(making, 12)(making);
        release(making);
        check("una biblioteca de tipos se guarda", saved, 0);

        let mut library = 0;
        let loaded = LoadTypeLibEx(path.as_ptr(), NO_REGISTER, &mut library);
        check("y se vuelve a leer", loaded, 0);
        let find = |major, minor| {
            let mut found = 0;
            let done = LoadRegTypeLib(&LIBRARY, major, minor, 0, &mut found);
            release(found);
            done == 0
        };
        check("sin apuntarla no se encuentra", !find(2, 1), true);
        let done = RegisterTypeLib(library, path.as_ptr(), std::ptr::null());
        check("se apunta en el registro", done == 0, true);
        check("y se encuentra", find(2, 1), true);
        check(
            "pidiendo una versión algo anterior, también",
            find(2, 0),
            true,
        );
        check(
            "pero no una posterior ni de otro número",
            !find(2, 2) && !find(3, 0),
            true,
        );
        let mut own = std::ptr::null();
        let done = QueryPathOfRegTypeLib(&LIBRARY, 2, 1, 0, &mut own);
        let own = match done {
            0 => std::slice::from_raw_parts(own, SysStringLen(own) as usize),
            _ => &[],
        };
        let expected = &path[..path.len() - 1];
        let same = String::from_utf16_lossy(own)
            .trim_end_matches('\0')
            .to_lowercase()
            == String::from_utf16_lossy(expected).to_lowercase();
        check("con su ruta", same, true);
        release(library);
        let done = UnRegisterTypeLib(&LIBRARY, 2, 1, 0, WINDOWS_64);
        check("se quita", done == 0 && !find(2, 1), true);
    }
}
