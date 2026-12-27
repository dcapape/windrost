//! `SHBrowseForFolderW`: elegir una carpeta. Abre el mismo cuadro que los programas de ahora.

use crate::items::SHSimpleIDListFromPath;
use crate::object::{method, release};
use crate::text::{MAX_PATH, put, units};
use core::ptr::null_mut;

#[link(name = "combase")]
unsafe extern "system" {
    fn CoCreateInstance(
        class: *const u8,
        outer: u64,
        context: u32,
        interface: *const u8,
        target: *mut u64,
    ) -> i32;
    fn CoInitialize(reserved: u64) -> i32;
    fn CoTaskMemFree(block: *mut u8);
    fn CoUninitialize();
}

/// `BROWSEINFOW`. Lo que no se usa es la carpeta de la que no se puede salir y la función con
/// la que el programa sigue lo que se va eligiendo.
#[repr(C)]
pub struct Asked {
    owner: u64,
    root: *const u8,
    name: *mut u16,
    title: *const u16,
    flags: u32,
    callback: u64,
    data: u64,
    image: i32,
}

/// `CLSID_FileOpenDialog` e `IID_IFileOpenDialog`, como están en memoria.
const OPEN_DIALOG: [u8; 16] = *b"\x9C\x5A\x1C\xDC\x8A\xE8\xDE\x4D\xA5\xA1\x60\xF8\x2A\x20\xAE\xF7";
const OPEN: [u8; 16] = *b"\x88\x72\x7C\xD5\xAD\xD4\x68\x47\xBE\x02\x9D\x96\x95\x32\xD9\x60";

type Get = unsafe extern "system" fn(u64, *mut u64) -> i32;

/// La carpeta elegida, o `None` si se cancela.
unsafe fn choose(asked: &Asked) -> Option<*mut u16> {
    type Show = unsafe extern "system" fn(u64, u64) -> i32;
    type SetOptions = unsafe extern "system" fn(u64, u32) -> i32;
    type SetTitle = unsafe extern "system" fn(u64, *const u16) -> i32;
    type GetName = unsafe extern "system" fn(u64, u32, *mut *mut u16) -> i32;
    const IN_PROCESS: u32 = 1;
    /// Elegir carpetas, y solo las del disco.
    const OPTIONS: u32 = 0x20 | 0x40;
    const PATH: u32 = 0x8005_8000;
    let (mut dialog, mut item, mut path) = (0, 0, null_mut());
    // SAFETY: cada función está en ese puesto de su interfaz.
    unsafe {
        let (class, interface) = (OPEN_DIALOG.as_ptr(), OPEN.as_ptr());
        if CoCreateInstance(class, 0, IN_PROCESS, interface, &mut dialog) < 0 {
            return None;
        }
        method::<SetOptions>(dialog, 9)(dialog, OPTIONS);
        if !units(asked.title).is_empty() {
            method::<SetTitle>(dialog, 17)(dialog, asked.title);
        }
        let done = method::<Show>(dialog, 3)(dialog, asked.owner) >= 0
            && method::<Get>(dialog, 20)(dialog, &mut item) >= 0
            && method::<GetName>(item, 5)(item, PATH, &mut path) >= 0;
        release(item);
        release(dialog);
        (done && !path.is_null()).then_some(path)
    }
}

/// Da la lista de identificadores de la carpeta, que borra quien llama.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHBrowseForFolderW(asked: *mut Asked) -> *mut u8 {
    if asked.is_null() {
        return null_mut();
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let is_ready = CoInitialize(0) >= 0;
        let mut list = null_mut();
        if let Some(path) = choose(&*asked) {
            list = SHSimpleIDListFromPath(path);
            let name = (*asked).name;
            if !name.is_null() {
                let path = units(path);
                let start = crate::paths::name_start(path);
                let shown = &path[start..];
                put(name, &shown[..shown.len().min(MAX_PATH - 1)]);
            }
            CoTaskMemFree(path.cast());
        }
        if is_ready {
            CoUninitialize();
        }
        list
    }
}
