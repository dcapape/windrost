//! Los archivos que se sueltan en una ventana o van en el portapapeles (`HDROP`): un
//! bloque con una cabecera y, detrás, las rutas.

use crate::text::wide;
use alloc::string::String;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalFree(block: u64) -> u64;
    fn GlobalLock(block: u64) -> *const u8;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

/// `DROPFILES`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    /// Dónde empiezan las rutas.
    files: u32,
    point: [i32; 2],
    /// El punto es de la pantalla, no de dentro de la ventana.
    outside: i32,
    wide: i32,
}

/// Lee un bloque sin salirse de él.
unsafe fn read<T>(drop: u64, action: impl FnOnce(&Header, &[u8]) -> T) -> Option<T> {
    unsafe {
        let start = GlobalLock(drop);
        if start.is_null() {
            return None;
        }
        let data = core::slice::from_raw_parts(start, GlobalSize(drop));
        let result = (data.len() >= size_of::<Header>()).then(|| {
            let header = start.cast::<Header>().read_unaligned();
            let files = data.get(header.files as usize..).unwrap_or(&[]);
            action(&header, files)
        });
        GlobalUnlock(drop);
        result
    }
}

/// Las rutas, separadas por nulos y con uno más al final.
fn files(header: &Header, data: &[u8]) -> Vec<Vec<u16>> {
    if header.wide == 0 {
        let names = data.split(|&byte| byte == 0);
        let names = names.take_while(|name| !name.is_empty());
        return names
            .map(|name| wide(&String::from_utf8_lossy(name)))
            .collect();
    }
    let units = data.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|&unit| u16::from_le_bytes(unit)).collect();
    let names = units.split(|&unit| unit == 0);
    let names = names.take_while(|name| !name.is_empty());
    names.map(<[u16]>::to_vec).collect()
}

/// Con el número `0xFFFFFFFF` dice cuántos hay. Si no, copia una ruta y devuelve lo que
/// mide; sin sitio donde copiarla, lo que haría falta.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryFileW(
    drop: u64,
    index: u32,
    target: *mut u16,
    size: u32,
) -> u32 {
    let files = unsafe { read(drop, files) }.unwrap_or_default();
    if index == u32::MAX {
        return files.len() as u32;
    }
    let Some(file) = files.get(index as usize) else {
        return 0;
    };
    if target.is_null() {
        return file.len() as u32;
    }
    if size == 0 {
        return 0;
    }
    let length = file.len().min(size as usize - 1);
    unsafe { crate::text::put(target, &file[..length]) };
    length as u32
}

/// Devuelve si se soltaron dentro de la zona de dibujo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryPoint(drop: u64, target: *mut [i32; 2]) -> i32 {
    let found = unsafe { read(drop, |header, _| (header.point, header.outside)) };
    let Some((point, outside)) = found else {
        return 0;
    };
    if !target.is_null() {
        unsafe { *target = point };
    }
    (outside == 0) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragFinish(drop: u64) {
    if drop != 0 {
        unsafe { GlobalFree(drop) };
    }
}
