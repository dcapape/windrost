//! Archivos enteros en memoria.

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
}

/// `None` si no se puede leer o es demasiado grande para tener una firma.
pub unsafe fn read(name: *const u16) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const MAXIMUM: i64 = 256 << 20;
    // SAFETY: quien llama da un nombre acabado en nulo, y lo demás es de aquí.
    unsafe {
        let file = CreateFileW(name, GENERIC_READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let mut size = 0;
        let mut data = Vec::new();
        let mut done = GetFileSizeEx(file, &mut size) != 0 && size <= MAXIMUM;
        if done {
            data.resize(size as usize, 0);
            let mut read = 0;
            done = ReadFile(file, data.as_mut_ptr(), size as u32, &mut read, 0) != 0
                && read as i64 == size;
        }
        CloseHandle(file);
        done.then_some(data)
    }
}
