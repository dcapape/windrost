//! Enlaces simbólicos a archivos y a carpetas. Los sigue el núcleo; aquí se crean y se leen.

use crate::file::{Request, open};
use crate::native::*;
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, SetLastError, error, fail, finish};
use alloc::vec::Vec;
use comun::nt::{IoStatus, Status, UnicodeString, file, link};
use core::ptr;

/// La clase de punto de reanálisis que es algo con estos atributos.
pub fn tag(attributes: u32) -> u32 {
    match attributes & file::ATTRIBUTE_REPARSE_POINT {
        0 => 0,
        _ => link::TAG,
    }
}

/// `path` como la entiende el núcleo.
fn to_nt(path: &[u16]) -> Result<Vec<u16>, Status> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut name = UnicodeString {
        length: 0,
        maximum_length: 0,
        buffer: ptr::null_mut(),
    };
    // SAFETY: la ruta acaba en nulo, y el resultado se copia antes de liberarlo.
    unsafe {
        if RtlDosPathNameToNtPathName_U(path.as_ptr(), &mut name, ptr::null_mut(), 0) == 0 {
            return Err(Status::OBJECT_PATH_NOT_FOUND);
        }
        let units = core::slice::from_raw_parts(name.buffer, name.length as usize / 2).to_vec();
        RtlFreeUnicodeString(&mut name);
        Ok(units)
    }
}

/// Lo que guarda un enlace a `shown`.
fn contents(shown: &[u16]) -> Result<Vec<u8>, Status> {
    let is = |at: usize, c: u8| shown.get(at) == Some(&(c as u16));
    // Una ruta que empieza por una sola barra depende de la unidad en la que esté.
    let absolute = is(1, b':') || is(0, b'\\') && is(1, b'\\');
    let target = if absolute {
        to_nt(shown)?
    } else {
        shown.to_vec()
    };
    let (target_length, shown_length) = (target.len() * 2, shown.len() * 2);
    let size = link::HEADER + target_length + shown_length;
    if size > link::MAX_SIZE {
        return Err(Status::OBJECT_NAME_INVALID);
    }
    let header = [
        link::TAG as u16,
        (link::TAG >> 16) as u16,
        (size - link::START) as u16,
        0,
        0,
        target_length as u16,
        target_length as u16,
        shown_length as u16,
        if absolute { 0 } else { link::RELATIVE },
        0,
    ];
    let all = header.iter().chain(&target).chain(shown);
    Ok(all.flat_map(|c| c.to_le_bytes()).collect())
}

fn control(handle: u64, order: u32, input: &[u8]) -> Result<(), Status> {
    let (mut io, size) = (IoStatus::default(), input.len() as u32);
    // SAFETY: los punteros son válidos durante la llamada.
    unsafe {
        let data = input.as_ptr();
        NtFsControlFile(
            handle,
            0,
            0,
            0,
            &mut io,
            order,
            data,
            size,
            ptr::null_mut(),
            0,
        )
    }
    .ok()
    .map(drop)
}

unsafe fn create(path: *const u16, target: &[u16], to_folder: bool) -> Result<(), Status> {
    let contents = contents(target)?;
    let kind = match to_folder {
        true => file::DIRECTORY_FILE,
        false => file::NON_DIRECTORY_FILE,
    };
    let request = Request {
        access: file::WRITE_ATTRIBUTES | file::DELETE,
        attributes: file::ATTRIBUTE_NORMAL,
        share: 0,
        disposition: file::CREATE,
        options: kind | file::OPEN_REPARSE_POINT,
    };
    let (handle, _) = unsafe { open(path, &request) }?;
    control(handle.0, link::SET, &contents).inspect_err(|_| {
        // No se deja algo vacío en su lugar.
        let _ = crate::file::set(handle.0, file::DISPOSITION_INFORMATION, 1_u8);
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSymbolicLinkW(
    path: *const u16,
    target: *const u16,
    flags: u32,
) -> u8 {
    const DIRECTORY: u32 = 1;
    if path.is_null() || target.is_null() || unsafe { *target } == 0 {
        return fail(error::INVALID_PARAMETER) as u8;
    }
    finish(unsafe { create(path, wide(target), flags & DIRECTORY != 0) }) as u8
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSymbolicLinkA(
    path: *const u8,
    target: *const u8,
    flags: u32,
) -> u8 {
    if path.is_null() || target.is_null() {
        return fail(error::INVALID_PARAMETER) as u8;
    }
    unsafe {
        let (path, target) = (to_wide(path), to_wide(target));
        CreateSymbolicLinkW(pointer(&path), pointer(&target), flags)
    }
}

/// De las órdenes para el disco, solo están las de leer y poner enlaces.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DeviceIoControl(
    handle: u64,
    order: u32,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
    returned: *mut u32,
    _overlapped: u64,
) -> Bool {
    if !matches!(order, link::GET | link::SET) {
        return fail(error::NOT_SUPPORTED);
    }
    let mut io = IoStatus::default();
    // SAFETY: los punteros son de quien llama, y el núcleo los comprueba.
    let status = unsafe {
        NtFsControlFile(
            handle,
            0,
            0,
            0,
            &mut io,
            order,
            input,
            input_size,
            output,
            output_size,
        )
    };
    if !returned.is_null() {
        let count = if status.is_failure() {
            0
        } else {
            io.information
        };
        unsafe { *returned = count as u32 };
    }
    SetLastError(0);
    finish(status.ok().map(drop))
}
