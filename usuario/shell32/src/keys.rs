//! Los atajos de `shlwapi` para el registro: cada uno abre la clave, hace una cosa y la
//! cierra.

use core::ptr::{null, null_mut};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn RegCloseKey(key: u64) -> u32;
    fn RegCreateKeyExW(
        key: u64,
        path: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: *const u8,
        target: *mut u64,
        disposition: *mut u32,
    ) -> u32;
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
    fn RegDeleteValueW(key: u64, name: *const u16) -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn RegOpenKeyExW(
        key: u64,
        path: *const u16,
        options: u32,
        access: u32,
        target: *mut u64,
    ) -> u32;
    fn RegSetValueExW(
        key: u64,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
}

const SET_VALUE: u32 = 2;

/// Los textos con variables se dan ya con lo que valen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetValueW(
    key: u64,
    path: *const u16,
    name: *const u16,
    kind: *mut u32,
    data: *mut u8,
    size: *mut u32,
) -> u32 {
    const ANY_KIND: u32 = 0xFFFF;
    unsafe {
        if !kind.is_null() {
            *kind = 0;
        }
        RegGetValueW(key, path, name, ANY_KIND, kind, data.cast(), size)
    }
}

/// Crea la clave si hace falta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHSetValueW(
    key: u64,
    path: *const u16,
    name: *const u16,
    kind: u32,
    data: *const u8,
    size: u32,
) -> u32 {
    let mut opened = 0;
    unsafe {
        let error = RegCreateKeyExW(
            key,
            path,
            0,
            null(),
            0,
            SET_VALUE,
            null(),
            &mut opened,
            null_mut(),
        );
        if error != 0 {
            return error;
        }
        let error = RegSetValueExW(opened, name, 0, kind, data, size);
        RegCloseKey(opened);
        error
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteValueW(key: u64, path: *const u16, name: *const u16) -> u32 {
    let mut opened = 0;
    unsafe {
        let error = RegOpenKeyExW(key, path, 0, SET_VALUE, &mut opened);
        if error != 0 {
            return error;
        }
        let error = RegDeleteValueW(opened, name);
        RegCloseKey(opened);
        error
    }
}

/// Con todo lo que tenga dentro.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHDeleteKeyW(key: u64, path: *const u16) -> u32 {
    unsafe { RegDeleteTreeW(key, path) }
}
