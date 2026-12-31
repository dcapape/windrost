//! Goes through `ole32`, `oleaut32`, `shell32` and the user identifiers of `advapi32`. It must give
//! the same result on Windows and on windrost.

#![no_std]
#![no_main]

use core::ptr;
use programas::{Text, say, w};

programas::comun::crt!();

// The `kernel32` of windrost also has what is in `advapi32`: this one goes first so that the linker
// does not take it from there.
#[link(name = "advapi32")]
unsafe extern "system" {
    fn AllocateAndInitializeSid(
        authority: *const [u8; 6],
        count: u8,
        n0: u32,
        n1: u32,
        n2: u32,
        n3: u32,
        n4: u32,
        n5: u32,
        n6: u32,
        n7: u32,
        target: *mut u64,
    ) -> i32;
    fn ConvertSidToStringSidW(sid: u64, target: *mut *mut u16) -> i32;
    fn CopySid(size: u32, target: *mut u8, sid: u64) -> i32;
    fn EqualSid(a: u64, b: u64) -> i32;
    fn FreeSid(sid: u64) -> u64;
    fn GetLengthSid(sid: u64) -> u32;
    fn IsValidSid(sid: u64) -> i32;
    fn IsWellKnownSid(sid: u64, kind: u32) -> i32;
    fn MapGenericMask(access: *mut u32, mapping: *const [u32; 4]);
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateGuid(target: *mut [u8; 16]) -> i32;
    fn CoCreateInstance(
        class: *const [u8; 16],
        outer: u64,
        context: u32,
        interface: *const [u8; 16],
        object: *mut u64,
    ) -> i32;
    fn CoInitializeEx(reserved: u64, mode: u32) -> i32;
    fn CoTaskMemFree(block: *mut u16);
    fn CoUninitialize();
    fn StringFromGUID2(guid: *const [u8; 16], target: *mut u16, size: i32) -> i32;
}

#[link(name = "oleaut32")]
unsafe extern "system" {
    fn SysAllocString(text: *const u16) -> *mut u16;
    fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16;
    fn SysFreeString(text: *mut u16);
    fn SysStringByteLen(text: *const u16) -> u32;
    fn SysStringLen(text: *const u16) -> u32;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn CommandLineToArgvW(line: *const u16, count: *mut i32) -> *mut *mut u16;
    fn SHGetKnownFolderPath(
        id: *const [u8; 16],
        flags: u32,
        token: u64,
        target: *mut *mut u16,
    ) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetBinaryTypeW(path: *const u16, kind: *mut u32) -> i32;
    fn GetLastError() -> u32;
    fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
    fn LocalFree(block: u64) -> u64;
}

unsafe fn text<'a>(start: *const u16) -> Text<'a> {
    unsafe {
        let length = (0..).find(|&i| *start.add(i) == 0).unwrap_or(0);
        Text(core::slice::from_raw_parts(start, length))
    }
}

unsafe fn com() {
    unsafe {
        let guid = [
            0x78, 0x56, 0x34, 0x12, 0xBC, 0x9A, 0xF0, 0xDE, 1, 2, 3, 4, 5, 6, 0xAB, 0xCD,
        ];
        let mut object = 1;
        let mut create = || CoCreateInstance(&guid, 0, 1, &guid, &mut object);
        say!("crear sin iniciar: {:#x}", create());
        say!("iniciar: {:#x}", CoInitializeEx(0, 0));
        say!("repetir: {:#x}", CoInitializeEx(0, 0));
        say!("de otro modo: {:#x}", CoInitializeEx(0, 2));
        say!("crear: {:#x}", create());
        CoUninitialize();
        CoUninitialize();
        say!("de otro modo: {:#x}", CoInitializeEx(0, 2));
        CoUninitialize();
        say!("objeto: {object}");

        let mut target = [0; 39];
        say!("corto: {}", StringFromGUID2(&guid, target.as_mut_ptr(), 38));
        let count = StringFromGUID2(&guid, target.as_mut_ptr(), 39);
        say!("{count}: {}", text(target.as_ptr()));
        let mut new = [0; 16];
        say!("nuevo: {:#x}", CoCreateGuid(&mut new));
        say!("versión: {}, {}", new[7] >> 4, new[8] >> 6);
    }
}

unsafe fn strings() {
    unsafe {
        let string = SysAllocString(w("año").ptr());
        let (units, bytes) = (SysStringLen(string), SysStringByteLen(string));
        say!("{}: {units}, {bytes}", text(string));
        SysFreeString(string);
        let string = SysAllocStringLen(ptr::null(), 5);
        say!("{}, final {}", SysStringLen(string), *string.add(5));
        SysFreeString(string);
        say!("nulo: {}", SysStringLen(ptr::null()));
        SysFreeString(ptr::null_mut());
    }
}

unsafe fn command_lines() {
    let lines = [
        "programa uno dos",
        "\"con espacios.exe\"  uno\tdos  ",
        "\"pegado.exe\"uno dos",
        "sin\"comillas uno.exe\" dos",
        "p \"a b\" c\"d e\"f",
        r#"p a\\b a\"b a\\"b c" a\\\"b"#,
        r#"p "a""b" c "a"""b" c """" d"#,
        r#"p "" "sin cerrar"#,
        r#"p C:\carpeta\ "C:\otra carpeta\\""#,
        " empieza por un espacio",
    ];
    for line in lines {
        let line = w(line);
        let line = line.ptr();
        unsafe {
            let mut count = 0;
            let all = CommandLineToArgvW(line, &mut count);
            say!("«{}»: {count}", text(line));
            for index in 0..count as usize {
                say!("  «{}»", text(*all.add(index)));
            }
            say!("  final {:?}", *all.add(count as usize));
            LocalFree(all as u64);
        }
    }
}

unsafe fn folders() {
    unsafe {
        let mut path = ptr::null_mut();
        let unknown = [7; 16];
        let status = SHGetKnownFolderPath(&unknown, 0, 0, &mut path);
        say!("carpeta desconocida: {status:#x}, {path:?}");
        let windows = [
            0x04, 0xF4, 0x8B, 0xF3, 0x43, 0x1D, 0xF2, 0x42, 0x93, 0x05, 0x67, 0xDE, 0x0B, 0x28,
            0xFC, 0x23,
        ];
        let status = SHGetKnownFolderPath(&windows, 0, 0, &mut path);
        say!("Windows: {status:#x}, {}", text(path).0.len());
        CoTaskMemFree(path);
    }
}

unsafe fn users() {
    unsafe {
        let mut sid = 0;
        let authority = [0, 0, 0, 0, 0, 5];
        let done = AllocateAndInitializeSid(&authority, 2, 32, 544, 0, 0, 0, 0, 0, 0, &mut sid);
        say!("crear: {done}");
        let (valid, length) = (IsValidSid(sid), GetLengthSid(sid));
        say!("válido {valid}, {length} bytes");
        let mut written = ptr::null_mut();
        say!("escribir: {}", ConvertSidToStringSidW(sid, &mut written));
        say!("{}", text(written));
        LocalFree(written as u64);
        let mut copy = [0; 16];
        let short = CopySid(15, copy.as_mut_ptr(), sid);
        say!("copia corta: {short}, error {}", GetLastError());
        let copied = CopySid(16, copy.as_mut_ptr(), sid);
        say!("copia: {copied}, {copy:?}");
        let copy = copy.as_ptr() as u64;
        say!("igual: {}", EqualSid(copy, sid));
        let (administrators, everyone) = (IsWellKnownSid(sid, 26), IsWellKnownSid(sid, 1));
        say!("administradores {administrators}, todos {everyone}");
        say!("soltar: {}", FreeSid(sid));

        let mapping = [0x12_0089, 0x12_0116, 0x12_00A0, 0x1F_01FF];
        for access in [0x8000_0000, 0x4000_0001, 0x2000_0000, 0x1000_0000, 3] {
            let mut mapped = access;
            MapGenericMask(&mut mapped, &mapping);
            say!("{access:#x} es {mapped:#x}");
        }
    }
}

unsafe fn binaries() {
    unsafe {
        let mut path = [0; 300];
        GetModuleFileNameW(0, path.as_mut_ptr(), 300);
        let mut kind = 99;
        let done = GetBinaryTypeW(path.as_ptr(), &mut kind);
        say!("este programa: {done}, {kind}");
        let done = GetBinaryTypeW(w("no existe").ptr(), &mut kind);
        say!("ninguno: {done}, error {}", GetLastError());
    }
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> u32 {
    // SAFETY: each test passes valid pointers.
    unsafe {
        com();
        strings();
        command_lines();
        folders();
        users();
        binaries();
    }
    0
}
