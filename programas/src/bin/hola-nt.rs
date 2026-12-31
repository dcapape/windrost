//! "Hello world" with the native API: it only imports `ntdll.dll`, and works the same on Windows
//! and on windrost.

#![no_std]
#![no_main]

use comun::nt::{IoStatus, Peb, Status};
use core::ptr;
use programas as _;

programas::comun::crt!();

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtWriteFile(
        file: u64,
        event: u64,
        routine: u64,
        context: u64,
        io: *mut IoStatus,
        buffer: *const u8,
        length: u32,
        offset: *const i64,
        key: *const u32,
    ) -> Status;
    fn RtlGetCurrentPeb() -> *mut Peb;
    fn RtlExitUserProcess(status: u32) -> !;
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> ! {
    let text = "Hola, mundo, desde ntdll.dll\r\n";
    let mut io = IoStatus::default();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let output = (*(*RtlGetCurrentPeb()).parameters).standard_output;
        let (data, length) = (text.as_ptr(), text.len() as u32);
        let none = ptr::null();
        let status = NtWriteFile(output, 0, 0, 0, &mut io, data, length, none, ptr::null());
        RtlExitUserProcess(if status == Status::SUCCESS { 5 } else { 1 })
    }
}
