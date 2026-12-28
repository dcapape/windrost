//! `wininet.dll`: bajar cosas de Internet, como lo hacía Internet Explorer. HTTP y HTTPS
//! son de verdad; el cifrado lo pone `secur32.dll`. No hay FTP, ni páginas guardadas en el
//! disco, ni servidores intermedios.

mod absent;
mod channel;
mod cookies;
pub mod dates;
mod exchange;
mod handles;
mod leftover;
mod narrow;
mod options;
mod requests;

use handles::Thing;
pub use requests::{HttpQueryInfoW, InternetOpenUrlW, InternetOpenW, InternetReadFile};

/// Los errores propios (`ERROR_INTERNET_*` y `ERROR_HTTP_*`).
pub mod error {
    pub const FILE_NOT_FOUND: u32 = 2;
    pub const NOT_ENOUGH_MEMORY: u32 = 8;
    pub const NOT_SUPPORTED: u32 = 50;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const INSUFFICIENT_BUFFER: u32 = 122;
    pub const NO_MORE_ITEMS: u32 = 259;
    pub const IO_PENDING: u32 = 997;
    pub const TIMEOUT: u32 = 12002;
    pub const NAME_NOT_RESOLVED: u32 = 12007;
    pub const INVALID_OPTION: u32 = 12009;
    pub const OPERATION_CANCELLED: u32 = 12017;
    pub const INCORRECT_HANDLE_TYPE: u32 = 12018;
    pub const INCORRECT_HANDLE_STATE: u32 = 12019;
    pub const CANNOT_CONNECT: u32 = 12029;
    pub const CONNECTION_ABORTED: u32 = 12030;
    pub const CERTIFICATE_DATE: u32 = 12037;
    pub const CERTIFICATE_NAME: u32 = 12038;
    pub const CERTIFICATE_AUTHORITY: u32 = 12045;
    pub const HEADER_NOT_FOUND: u32 = 12150;
    pub const INVALID_RESPONSE: u32 = 12152;
    pub const REDIRECT_FAILED: u32 = 12156;
    pub const SECURITY_CHANNEL: u32 = 12157;
}

pub type Result<T = ()> = core::result::Result<T, u32>;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetLastError(error: u32);
}

/// Como avisan todas.
fn finish(result: Result) -> i32 {
    // SAFETY: solo cambia el error del hilo.
    unsafe { SetLastError(result.err().unwrap_or(0)) };
    result.is_ok() as i32
}

fn finish_handle(result: Result<u64>) -> u64 {
    // SAFETY: igual que arriba.
    unsafe { SetLastError(result.err().unwrap_or(0)) };
    result.unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetCloseHandle(handle: u64) -> i32 {
    finish(handles::close(handle))
}

/// Pide los datos que ha dado el programa con cada cosa, para avisarle.
fn find(handle: u64) -> Result<alloc::sync::Arc<Thing>> {
    handles::find(handle)
}
