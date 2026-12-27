//! Archivos enteros en memoria.

use crate::Result;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
    fn GetLastError() -> u32;
    fn WriteFile(file: u64, data: *const u8, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

/// `None` si no se puede leer o es demasiado grande para tener una firma.
pub unsafe fn read(name: *const u16) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    // SAFETY: quien llama da un nombre acabado en nulo, y lo demás es de aquí.
    unsafe {
        let file = CreateFileW(name, GENERIC_READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let data = read_open(file);
        CloseHandle(file);
        data
    }
}

/// Lo que queda por leer de uno ya abierto.
pub unsafe fn read_open(file: u64) -> Option<Vec<u8>> {
    const MAXIMUM: i64 = 256 << 20;
    let (mut size, mut read) = (0, 0);
    // SAFETY: quien llama da un archivo abierto, y se dice cuánto cabe.
    unsafe {
        if GetFileSizeEx(file, &mut size) == 0 || size > MAXIMUM {
            return None;
        }
        let mut data = alloc::vec![0; size as usize];
        let done = ReadFile(file, data.as_mut_ptr(), size as u32, &mut read, 0) != 0;
        data.truncate(read as usize);
        done.then_some(data)
    }
}

pub fn write_to(file: u64, data: &[u8]) -> Result {
    let mut done = 0;
    // SAFETY: el tamaño es el suyo.
    unsafe {
        match WriteFile(file, data.as_ptr(), data.len() as u32, &mut done, 0) {
            0 => Err(GetLastError()),
            _ => Ok(()),
        }
    }
}

/// `name` acaba en nulo.
pub fn write(name: &[u16], data: &[u8]) -> Result {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    // SAFETY: el nombre acaba en nulo, y el archivo se cierra.
    unsafe {
        let file = CreateFileW(name.as_ptr(), GENERIC_WRITE, 0, 0, CREATE_ALWAYS, 0, 0);
        if file == u64::MAX {
            return Err(GetLastError());
        }
        let result = write_to(file, data);
        CloseHandle(file);
        result
    }
}
