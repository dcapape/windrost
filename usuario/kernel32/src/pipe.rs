use crate::native::{NtCreateAnonymousPipe, NtPeekPipe};
use crate::{Bool, FALSE, error, fail, finish};
use comun::nt::Status;

/// `SECURITY_ATTRIBUTES`.
#[repr(C)]
pub struct SecurityAttributes {
    length: u32,
    descriptor: u64,
    inherit: Bool,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreatePipe(
    reader: *mut u64,
    writer: *mut u64,
    security: *const SecurityAttributes,
    _size: u32,
) -> Bool {
    let inherit = unsafe { security.as_ref() }.is_some_and(|s| s.inherit != FALSE);
    finish(
        unsafe { NtCreateAnonymousPipe(reader, writer, inherit as u32) }
            .ok()
            .map(drop),
    )
}

/// Los datos no van en mensajes: nunca queda ninguno a medias.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PeekNamedPipe(
    pipe: u64,
    target: *mut u8,
    size: u32,
    copied: *mut u32,
    available: *mut u32,
    left: *mut u32,
) -> Bool {
    let size = if target.is_null() { 0 } else { size };
    match unsafe { NtPeekPipe(pipe, target, size, copied, available) }.ok() {
        Ok(_) => {
            if !left.is_null() {
                unsafe { *left = 0 };
            }
            finish(Ok(()))
        }
        // Lo que no es una canalización no admite la operación.
        Err(Status::OBJECT_TYPE_MISMATCH) => fail(error::INVALID_FUNCTION),
        Err(status) => finish(Err(status)),
    }
}
