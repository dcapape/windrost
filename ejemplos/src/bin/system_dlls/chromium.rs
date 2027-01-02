//! What Chromium, V8 and .NET ask of the system before anything else.

use crate::check;
use std::ptr;

const RESERVE: u32 = 0x2000;
const COMMIT: u32 = 0x1000;
const RELEASE: u32 = 0x8000;
const RESERVE_PLACEHOLDER: u32 = 0x4_0000;
const REPLACE_PLACEHOLDER: u32 = 0x4000;
const COALESCE: u32 = 1;
const PRESERVE: u32 = 2;
const NO_ACCESS: u32 = 1;
const READ_WRITE: u32 = 4;
const PAGE: u64 = 4096;

#[link(name = "kernelbase", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc2(
        process: u64,
        address: u64,
        size: u64,
        kind: u32,
        protection: u32,
        parameters: u64,
        count: u32,
    ) -> u64;
    fn MapViewOfFile3(
        mapping: u64,
        process: u64,
        address: u64,
        offset: u64,
        size: u64,
        kind: u32,
        protection: u32,
        parameters: u64,
        count: u32,
    ) -> u64;
    fn UnmapViewOfFile2(process: u64, address: u64, flags: u32) -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn VirtualAlloc(address: u64, size: u64, kind: u32, protection: u32) -> u64;
    fn VirtualFree(address: u64, size: u64, kind: u32) -> i32;
    fn CreateFileMappingW(
        file: u64,
        security: u64,
        protection: u32,
        high: u32,
        low: u32,
        name: u64,
    ) -> u64;
    fn CloseHandle(handle: u64) -> i32;
    fn GetCurrentThreadId() -> u32;
    fn GetCurrentProcess() -> u64;
}

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn LdrLockLoaderLock(flags: u32, state: *mut u32, cookie: *mut u64) -> i32;
    fn LdrUnlockLoaderLock(flags: u32, cookie: u64) -> i32;
    fn RtlGetCurrentPeb() -> *const u64;
    fn RtlGetVersion(version: *mut u32) -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetProcessWindowStation() -> u64;
    fn SetProcessWindowStation(station: u64) -> i32;
    fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, security: u64) -> u64;
    fn CloseWindowStation(station: u64) -> i32;
    fn CreateDesktopW(
        name: *const u16,
        device: u64,
        mode: u64,
        flags: u32,
        access: u32,
        security: u64,
    ) -> u64;
    fn OpenDesktopW(name: *const u16, flags: u32, inherit: i32, access: u32) -> u64;
    fn CloseDesktop(desktop: u64) -> i32;
    fn GetUserObjectInformationW(
        object: u64,
        what: i32,
        target: *mut u16,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

unsafe fn placeholders() {
    unsafe {
        let kind = RESERVE | RESERVE_PLACEHOLDER;
        let place = VirtualAlloc2(0, 0, 16 * PAGE, kind, NO_ACCESS, 0, 0);
        check("sitio guardado", place != 0, true);
        let split = VirtualFree(place + 4 * PAGE, 4 * PAGE, RELEASE | PRESERVE);
        check("partirlo", split, 1);
        let kind = RESERVE | COMMIT | REPLACE_PLACEHOLDER;
        let other = VirtualAlloc2(0, place + 4 * PAGE, 8 * PAGE, kind, READ_WRITE, 0, 0);
        check("llenar más de una parte", other, 0);
        let memory = VirtualAlloc2(0, place + 4 * PAGE, 4 * PAGE, kind, READ_WRITE, 0, 0);
        check("llenar una parte", memory, place + 4 * PAGE);
        (memory as *mut u64).write_volatile(42);
        check("y usarla", (memory as *const u64).read_volatile(), 42);

        let file = CreateFileMappingW(u64::MAX, 0, READ_WRITE, 0, 4 * PAGE as u32, 0);
        let process = GetCurrentProcess();
        let kind = REPLACE_PLACEHOLDER;
        let first = MapViewOfFile3(file, process, place, 0, 4 * PAGE, kind, READ_WRITE, 0, 0);
        check("memoria compartida en otra parte", first, place);
        check(
            "quitarla y guardar el sitio",
            UnmapViewOfFile2(process, place, PRESERVE),
            1,
        );
        CloseHandle(file);

        let whole = VirtualFree(place, 16 * PAGE, RELEASE | COALESCE);
        check("juntarlo con algo dentro", whole, 0);
        check(
            "vaciar la parte",
            VirtualFree(memory, 4 * PAGE, RELEASE | PRESERVE),
            1,
        );
        check(
            "juntarlo",
            VirtualFree(place, 16 * PAGE, RELEASE | COALESCE),
            1,
        );
        check("devolverlo", VirtualFree(place, 0, RELEASE), 1);
    }
}

/// The kinds of memory that Delphi and V8 use.
unsafe fn kinds_of_memory() {
    const TOP_DOWN: u32 = 0x10_0000;
    const RESET: u32 = 0x8_0000;
    /// `PAGE_EXECUTE_READWRITE`, with `PAGE_TARGETS_INVALID`.
    const GUARDED_CODE: u32 = 0x4000_0040;
    unsafe {
        let high = VirtualAlloc(0, 4 * PAGE, COMMIT | TOP_DOWN, READ_WRITE);
        check("memoria desde arriba", high != 0, true);
        check(
            "que ya no importa",
            VirtualAlloc(high, PAGE, RESET, READ_WRITE),
            high,
        );
        check("devolverla", VirtualFree(high, 0, RELEASE), 1);
        let code = VirtualAlloc(0, PAGE, RESERVE | COMMIT, GUARDED_CODE);
        check("código con CFG", code != 0, true);
        check("devolverlo", VirtualFree(code, 0, RELEASE), 1);
    }
}

unsafe fn process_block() {
    unsafe {
        let (mut state, mut cookie) = (0, 0);
        LdrLockLoaderLock(0, &mut state, &mut cookie);
        // `PEB.LoaderLock`, and in it, `OwningThread`.
        let lock = RtlGetCurrentPeb().add(0x110 / 8).read() as *const u64;
        let owner = if lock.is_null() {
            0
        } else {
            lock.add(2).read_volatile()
        };
        LdrUnlockLoaderLock(0, cookie);
        check(
            "quién tiene el cerrojo del cargador",
            owner,
            GetCurrentThreadId() as u64,
        );
        // Process Explorer gives a size that is not any of the two.
        let mut version = [0x1234_5678; 71];
        check(
            "RtlGetVersion con cualquier tamaño",
            RtlGetVersion(version.as_mut_ptr()),
            0,
        );
        check("y la versión", version[1..4].to_vec(), vec![10, 0, 19045]);
    }
}

unsafe fn desktops() {
    const NAME: i32 = 2;
    unsafe {
        let own = GetProcessWindowStation();
        let station = CreateWindowStationW(ptr::null(), 0, 0x8000_0008, 0);
        check("otra estación", station != 0 && station != own, true);
        check("entrar en ella", SetProcessWindowStation(station), 1);
        let name: Vec<u16> = "sbox_test\0".encode_utf16().collect();
        let desktop = CreateDesktopW(name.as_ptr(), 0, 0, 0, 0x1000_0000, 0);
        check("salir de ella", SetProcessWindowStation(own), 1);
        let (mut found, mut needed) = ([0; 32], 0);
        GetUserObjectInformationW(desktop, NAME, found.as_mut_ptr(), 64, &mut needed);
        check("otro escritorio", &found[..name.len()], &name[..]);
        check("que es de la otra", OpenDesktopW(name.as_ptr(), 0, 0, 0), 0);
        let closed = (CloseDesktop(desktop), CloseWindowStation(station));
        check("cerrarlos", closed, (1, 1));
    }
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn OpenProcessToken(process: u64, access: u32, token: *mut u64) -> i32;
    fn GetTokenInformation(
        token: u64,
        class: u32,
        target: *mut u64,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: u64, text: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        target: *mut u64,
        size: *mut u32,
    ) -> i32;
}

/// The permissions that the installer of Chromium puts on its temporary folder.
unsafe fn permissions() {
    const OWNER: u32 = 4;
    unsafe {
        let (mut token, mut needed) = (0, 0);
        OpenProcessToken(GetCurrentProcess(), 8, &mut token);
        let asked = GetTokenInformation(token, OWNER, ptr::null_mut(), 0, &mut needed);
        let error = std::io::Error::last_os_error().raw_os_error();
        check(
            "cuánto ocupa el dueño",
            (asked, error, needed > 8),
            (0, Some(122), true),
        );
        let mut owner = vec![0_u64; 32];
        let found = GetTokenInformation(token, OWNER, owner.as_mut_ptr(), needed, &mut needed);
        check("el dueño", found, 1);
        let mut text = ptr::null_mut();
        check("en letras", ConvertSidToStringSidW(owner[0], &mut text), 1);
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        let who = String::from_utf16_lossy(std::slice::from_raw_parts(text, length));
        let rules = format!(
            "D:PAI(A;;FA;;;BA)(A;OIIOCI;GA;;;BA)(A;;FA;;;SY)(A;OIIOCI;GA;;;SY)(A;OIIOCI;GA;;;CO)\
             (A;;FA;;;{who})\0"
        );
        let rules: Vec<u16> = rules.encode_utf16().collect();
        let mut made = 0;
        let (rules, size) = (rules.as_ptr(), ptr::null_mut());
        let is_made =
            ConvertStringSecurityDescriptorToSecurityDescriptorW(rules, 1, &mut made, size);
        check("los permisos", is_made, 1);
        CloseHandle(token);
    }
}

pub fn run() {
    // SAFETY: the pointers are valid during each call, and what is reserved is only used while it is there.
    unsafe {
        placeholders();
        kinds_of_memory();
        process_block();
        desktops();
        permissions();
    }
}
