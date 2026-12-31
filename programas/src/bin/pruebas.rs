//! Goes through the `kernel32` API and writes what it gets. The same executable must give the same
//! result on Windows and on windrost: `cargo xtask test` checks it.

#![no_std]
#![no_main]

use comun::nt::{IoStatus, ObjectAttributes, Status, UnicodeString};
use core::arch::asm;
use core::ptr;
use programas::{Text, say, show, show_valid, w};

programas::comun::crt!();

const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;
const APPEND_DATA: u32 = 4;
const CREATE_NEW: u32 = 1;
const CREATE_ALWAYS: u32 = 2;
const OPEN_EXISTING: u32 = 3;
const OPEN_ALWAYS: u32 = 4;
const TRUNCATE_EXISTING: u32 = 5;
const DELETE_ON_CLOSE: u32 = 0x0400_0000;
const BACKUP_SEMANTICS: u32 = 0x0200_0000;
const UTF8: u32 = 65001;

#[repr(C)]
struct FindData {
    attributes: u32,
    times: [u32; 6],
    size: [u32; 2],
    reserved: [u32; 2],
    name: [u16; 260],
    short_name: [u16; 14],
}

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtQueryInformationByName(
        attributes: *const ObjectAttributes,
        io: *mut IoStatus,
        buffer: *mut [u64; 9],
        length: u32,
        class: u32,
    ) -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CopyFileW(from: *const u16, to: *const u16, keep: i32) -> i32;
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn CreateFileA(p: *const u8, a: u32, s: u32, sec: u64, c: u32, f: u32, t: u64) -> u64;
    fn CreateFileW(p: *const u16, a: u32, s: u32, sec: u64, c: u32, f: u32, t: u64) -> u64;
    fn CreateFileMappingW(f: u64, s: u64, p: u32, high: u32, low: u32, n: *const u16) -> u64;
    fn DeleteFileW(path: *const u16) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn FileTimeToSystemTime(time: *const i64, target: *mut [u16; 8]) -> i32;
    fn ExpandEnvironmentStringsW(text: *const u16, buffer: *mut u16, size: u32) -> u32;
    fn FindClose(handle: u64) -> i32;
    fn FindFirstFileW(path: *const u16, data: *mut FindData) -> u64;
    fn FindNextFileW(handle: u64, data: *mut FindData) -> i32;
    fn GetCommandLineA() -> *const u8;
    fn GetCommandLineW() -> *const u16;
    fn GetCurrentDirectoryW(size: u32, buffer: *mut u16) -> u32;
    fn GetEnvironmentVariableW(name: *const u16, buffer: *mut u16, size: u32) -> u32;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn GetFileInformationByHandle(handle: u64, information: *mut [u32; 13]) -> i32;
    fn GetFileSize(handle: u64, high: *mut u32) -> u32;
    fn GetFileSizeEx(handle: u64, size: *mut i64) -> i32;
    fn GetDateFormatW(
        l: u32,
        f: u32,
        t: *const [u16; 8],
        p: *const u16,
        b: *mut u16,
        n: i32,
    ) -> i32;
    fn GetTimeFormatW(
        l: u32,
        f: u32,
        t: *const [u16; 8],
        p: *const u16,
        b: *mut u16,
        n: i32,
    ) -> i32;
    fn HeapQueryInformation(h: u64, c: u32, b: *mut u32, n: usize, r: *mut usize) -> i32;
    fn GetFileTime(handle: u64, created: *mut i64, accessed: *mut i64, written: *mut i64) -> i32;
    fn GetFinalPathNameByHandleW(handle: u64, buffer: *mut u16, size: u32, flags: u32) -> u32;
    fn GetFileType(handle: u64) -> u32;
    fn GetFullPathNameW(p: *const u16, size: u32, buffer: *mut u16, part: *mut *mut u16) -> u32;
    fn GetLastError() -> u32;
    fn GetModuleFileNameW(module: u64, buffer: *mut u16, size: u32) -> u32;
    fn GetModuleHandleA(name: *const u8) -> u64;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn GetProcessHeap() -> u64;
    fn GetStdHandle(which: u32) -> u64;
    fn GetSystemTimeAsFileTime(time: *mut i64);
    fn GetTickCount64() -> u64;
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
    fn HeapReAlloc(heap: u64, flags: u32, block: *mut u8, size: usize) -> *mut u8;
    fn HeapSize(heap: u64, flags: u32, block: *mut u8) -> usize;
    fn LoadLibraryA(name: *const u8) -> u64;
    fn MapViewOfFile(mapping: u64, access: u32, high: u32, low: u32, size: usize) -> u64;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn MultiByteToWideChar(cp: u32, f: u32, s: *const u8, n: i32, t: *mut u16, size: i32) -> i32;
    fn QueryPerformanceCounter(counter: *mut i64) -> i32;
    fn QueryPerformanceFrequency(frequency: *mut i64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn RemoveDirectoryW(path: *const u16) -> i32;
    fn SetCurrentDirectoryW(path: *const u16) -> i32;
    fn SetEndOfFile(handle: u64) -> i32;
    fn SetEnvironmentVariableW(name: *const u16, value: *const u16) -> i32;
    fn SetErrorMode(mode: u32) -> u32;
    fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
    fn SetFilePointer(handle: u64, low: i32, high: *mut i32, method: u32) -> u32;
    fn SetFilePointerEx(handle: u64, distance: i64, new: *mut i64, method: u32) -> i32;
    fn Sleep(ms: u32);
    fn SystemTimeToFileTime(time: *const [u16; 8], target: *mut i64) -> i32;
    fn UnmapViewOfFile(address: u64) -> i32;
    fn VirtualAlloc(address: u64, size: u64, kind: u32, protection: u32) -> u64;
    fn VirtualFree(address: u64, size: u64, kind: u32) -> i32;
    fn VirtualProtect(address: u64, size: u64, protection: u32, old: *mut u32) -> i32;
    fn VirtualQuery(address: u64, information: *mut [u64; 6], size: usize) -> usize;
    fn WideCharToMultiByte(
        cp: u32,
        f: u32,
        s: *const u16,
        n: i32,
        t: *mut u8,
        size: i32,
        d: u64,
        used: u64,
    ) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
}

/// Without the not-indexed attribute, which on Windows is inherited from the folder.
unsafe fn attributes_of(path: *const u16) -> u32 {
    match unsafe { GetFileAttributesW(path) } {
        u32::MAX => u32::MAX,
        attributes => attributes & !0x2000,
    }
}

unsafe fn open(path: &str, access: u32, share: u32, creation: u32, flags: u32) -> u64 {
    unsafe { CreateFileW(w(path).ptr(), access, share, 0, creation, flags, 0) }
}

unsafe fn write(file: u64, data: &[u8]) -> (i32, u32) {
    let mut count = 99;
    let done = unsafe { WriteFile(file, data.as_ptr(), data.len() as u32, &mut count, 0) };
    (done, count)
}

unsafe fn read(file: u64, buffer: &mut [u8]) -> (i32, u32) {
    let mut count = 99;
    let size = buffer.len() as u32;
    let done = unsafe { ReadFile(file, buffer.as_mut_ptr(), size, &mut count, 0) };
    (done, count)
}

unsafe fn files() {
    unsafe {
        say!("-- Archivos");
        show!("crear carpeta", CreateDirectoryW(w("zona").ptr(), 0));
        show!("repetirla", CreateDirectoryW(w("zona").ptr(), 0));
        show!(
            "sin la superior",
            CreateDirectoryW(w(r"nada\zona").ptr(), 0)
        );
        show!("entrar", SetCurrentDirectoryW(w("zona").ptr()));
        show!("entrar en nada", SetCurrentDirectoryW(w("nada").ptr()));
        let mut buffer = [0; 300];
        let length = GetCurrentDirectoryW(300, buffer.as_mut_ptr()) as usize;
        say!("carpeta actual: …{}", Text(&buffer[length - 5..length]));

        let both = GENERIC_READ | GENERIC_WRITE;
        show_valid!(
            "abrir lo que no hay",
            open("a.txt", GENERIC_READ, 0, OPEN_EXISTING, 0)
        );
        show_valid!(
            "ruta que no hay",
            open(r"x\a.txt", GENERIC_READ, 0, OPEN_EXISTING, 0)
        );
        show_valid!("nombre no válido", open("a?.txt", both, 0, CREATE_NEW, 0));
        show_valid!("modo no válido", open("a.txt", both, 0, 9, 0));
        let file = show_valid!("crear", open("a.txt", both, 0, CREATE_NEW, 0));
        show!("tipo", GetFileType(file));
        say!("escribir: {:?}", write(file, b"0123456789"));
        say!("escribir nada: {:?}", write(file, b""));
        show!("posición", SetFilePointer(file, 0, ptr::null_mut(), 1));
        show!("al principio", SetFilePointer(file, 3, ptr::null_mut(), 0));
        let mut data = [b'.'; 20];
        say!(
            "leer: {:?} {:?}",
            read(file, &mut data),
            core::str::from_utf8(&data)
        );
        say!("leer al final: {:?}", read(file, &mut data));
        show!(
            "antes del inicio",
            SetFilePointer(file, -50, ptr::null_mut(), 1)
        );
        show!(
            "método no válido",
            SetFilePointer(file, 0, ptr::null_mut(), 7)
        );
        let mut position = 0;
        show!("más allá", SetFilePointerEx(file, 20, &mut position, 2));
        say!("posición {position}, escribir: {:?}", write(file, b"fin"));
        show!("tamaño", GetFileSize(file, ptr::null_mut()));
        show!("retroceder", SetFilePointer(file, -13, ptr::null_mut(), 2));
        data = [b'.'; 20];
        say!("hueco: {:?} {:?}", read(file, &mut data), data);
        show!("a 5", SetFilePointer(file, 5, ptr::null_mut(), 0));
        show!("cortar", SetEndOfFile(file));
        let mut size = 0;
        show!("tamaño", GetFileSizeEx(file, &mut size));
        say!("mide {size}");
        show_valid!(
            "abierto en exclusiva",
            open("a.txt", GENERIC_READ, 7, OPEN_EXISTING, 0)
        );
        show!("borrar abierto", DeleteFileW(w("a.txt").ptr()));
        show!("cerrar", CloseHandle(file));
        show!("cerrar otra vez", CloseHandle(file));
        say!(
            "escribir cerrado: {:?}, error {}",
            write(file, b"x"),
            GetLastError()
        );

        show_valid!("crear lo que hay", open("a.txt", both, 0, CREATE_NEW, 0));
        let file = show_valid!(
            "solo leer",
            open("a.txt", GENERIC_READ, 1, OPEN_EXISTING, 0)
        );
        say!(
            "escribir: {:?}, error {}",
            write(file, b"x"),
            GetLastError()
        );
        show!("cortar", SetEndOfFile(file));
        let second = show_valid!(
            "compartir",
            open("A.TXT", GENERIC_READ, 1, OPEN_EXISTING, 0)
        );
        show!("cerrar", CloseHandle(second));
        show!("cerrar", CloseHandle(file));
        let file = show_valid!("añadir", open("a.txt", APPEND_DATA, 0, OPEN_ALWAYS, 0));
        say!("escribir: {:?}", write(file, b"++"));
        say!(
            "leer: {:?}, error {}",
            read(file, &mut data),
            GetLastError()
        );
        show!("cerrar", CloseHandle(file));
        let file = CreateFileA(c"a.txt".as_ptr().cast(), both, 0, 0, OPEN_EXISTING, 0, 0);
        data = [b'.'; 20];
        say!(
            "contenido: {:?} {:?}",
            read(file, &mut data),
            core::str::from_utf8(&data)
        );
        show!("cerrar", CloseHandle(file));
        show_valid!(
            "vaciar sin permiso",
            open("a.txt", GENERIC_READ, 0, TRUNCATE_EXISTING, 0)
        );
        let file = show_valid!("reemplazar", open("a.txt", both, 0, CREATE_ALWAYS, 0));
        say!("tamaño {}", GetFileSize(file, ptr::null_mut()));
        show!("cerrar", CloseHandle(file));
        let file = show_valid!("vaciar", open("a.txt", both, 0, TRUNCATE_EXISTING, 0));
        show!("cerrar", CloseHandle(file));

        show!("atributos", attributes_of(w("a.txt").ptr()));
        show!("solo lectura", SetFileAttributesW(w("a.txt").ptr(), 1));
        show!("atributos", attributes_of(w("a.txt").ptr()));
        show_valid!(
            "escribir en él",
            open("a.txt", GENERIC_WRITE, 0, OPEN_EXISTING, 0)
        );
        show!("borrarlo", DeleteFileW(w("a.txt").ptr()));
        show!("normal", SetFileAttributesW(w("a.txt").ptr(), 0x80));
        show!("atributos", attributes_of(w("a.txt").ptr()));
        show!("borrarlo", DeleteFileW(w("a.txt").ptr()));
        show!("ya no está", attributes_of(w("a.txt").ptr()));
        show!("borrarlo otra vez", DeleteFileW(w("a.txt").ptr()));
        let file = show_valid!("temporal", open("t", both, 7, CREATE_NEW, DELETE_ON_CLOSE));
        show!("está", attributes_of(w("t").ptr()));
        show!("cerrar", CloseHandle(file));
        show!("no está", attributes_of(w("t").ptr()));
        big_file();
    }
}

/// Larger than the chunks in which the kernel copies.
unsafe fn big_file() {
    static mut BLOCK: [u8; 100_000] = [0; 100_000];
    unsafe {
        let block = &raw mut BLOCK;
        let block = &mut *block;
        let both = GENERIC_READ | GENERIC_WRITE;
        let file = show_valid!("grande", open("grande.bin", both, 0, CREATE_ALWAYS, 0));
        for round in 0..5_u32 {
            for (i, byte) in block.iter_mut().enumerate() {
                *byte = (i as u32 * 7 + round * 31 + (i as u32 >> 8)) as u8;
            }
            say!("escribir: {:?}", write(file, block));
        }
        show!("al principio", SetFilePointer(file, 1, ptr::null_mut(), 0));
        let mut hash = 0xCBF2_9CE4_8422_2325_u64;
        loop {
            let (done, count) = read(file, block);
            say!("leer: {done} {count}");
            if count == 0 {
                break;
            }
            for &byte in &block[..count as usize] {
                hash = (hash ^ byte as u64).wrapping_mul(0x100_0000_01B3);
            }
        }
        say!("suma {hash:#x}");
        let (mut created, mut accessed, mut written, mut now) = (0, 0, 0, 0);
        show!(
            "fechas",
            GetFileTime(file, &mut created, &mut accessed, &mut written)
        );
        GetSystemTimeAsFileTime(&mut now);
        // FAT stores dates in steps of two seconds.
        let recent = |time: i64| (now - time).abs() < 60 * 10_000_000;
        say!("recientes: {} {}", recent(created), recent(written));
        show!("cerrar", CloseHandle(file));
        show!("borrar", DeleteFileW(w("grande.bin").ptr()));
    }
}

unsafe fn directories() {
    unsafe {
        say!("-- Carpetas");
        show!("crear", CreateDirectoryW(w("sub").ptr(), 0));
        // In alphabetical order: NTFS sorts them, and FAT leaves them as they were created.
        let names = [
            "alfa.txt",
            "Beta larga con espacios.txt",
            "gamma.dat",
            "ñandú 日本.txt",
        ];
        for (i, name) in names.into_iter().enumerate() {
            let mut path = w(r"sub\");
            for (target, unit) in path.0[4..].iter_mut().zip(name.encode_utf16()) {
                *target = unit;
            }
            let file = CreateFileW(path.ptr(), GENERIC_WRITE, 0, 0, CREATE_NEW, 0, 0);
            say!("{name}: {:?}", write(file, &b"abcdefgh"[..i * 2]));
            CloseHandle(file);
        }
        let patterns = [
            "*",
            "*.*",
            "*.TXT",
            "b*",
            "gamma.dat",
            "*.dat",
            "*nada*",
            "????.txt",
        ];
        for pattern in patterns {
            let mut path = w(r"sub\");
            for (target, unit) in path.0[4..].iter_mut().zip(pattern.encode_utf16()) {
                *target = unit;
            }
            let mut data: FindData = core::mem::zeroed();
            let search = show_valid!(pattern, FindFirstFileW(path.ptr(), &mut data));
            if search == u64::MAX {
                continue;
            }
            loop {
                // NTFS gives folders a size of their own; in FAT it is zero.
                let is_folder = data.attributes & 0x10 != 0;
                let size = if is_folder { 0 } else { data.size[1] };
                say!(
                    "  {} {:#x} {size}",
                    Text(&data.name),
                    data.attributes & !0x2000
                );
                if FindNextFileW(search, &mut data) == 0 {
                    say!("  fin, error {}", GetLastError());
                    break;
                }
            }
            show!("cerrar", FindClose(search));
        }
        let mut data: FindData = core::mem::zeroed();
        show_valid!("en nada", FindFirstFileW(w(r"nada\*").ptr(), &mut data));
        show_valid!("sin patrón", FindFirstFileW(w(r"sub\").ptr(), &mut data));

        show!("atributos", attributes_of(w("sub").ptr()));
        show_valid!("abrirla", open("sub", GENERIC_READ, 7, OPEN_EXISTING, 0));
        let flags = BACKUP_SEMANTICS;
        let folder = show_valid!(
            "abrirla bien",
            open("sub", GENERIC_READ, 7, OPEN_EXISTING, flags)
        );
        show!("cerrar", CloseHandle(folder));
        show!("borrarla como archivo", DeleteFileW(w("sub").ptr()));
        show!("borrarla llena", RemoveDirectoryW(w("sub").ptr()));
        show!(
            "borrar archivo como carpeta",
            RemoveDirectoryW(w(r"sub\alfa.txt").ptr())
        );
        show!(
            "archivo como carpeta",
            attributes_of(w(r"sub\alfa.txt\x").ptr())
        );
        show!(
            "con puntos",
            attributes_of(w(r"sub\..\.\sub/ALFA.TXT").ptr())
        );
        for name in names {
            let mut path = w(r"sub\");
            for (target, unit) in path.0[4..].iter_mut().zip(name.encode_utf16()) {
                *target = unit;
            }
            show!(name, DeleteFileW(path.ptr()));
        }
        show!("borrarla vacía", RemoveDirectoryW(w("sub").ptr()));
        show!("salir", SetCurrentDirectoryW(w("..").ptr()));
        show!("borrar la zona", RemoveDirectoryW(w("zona").ptr()));
    }
}

/// Creates a file with that content.
unsafe fn create(path: &str, data: &[u8]) {
    unsafe {
        let file = open(path, GENERIC_WRITE, 0, CREATE_ALWAYS, 0);
        say!("{path}: {:?}", write(file, data));
        CloseHandle(file);
    }
}

unsafe fn contents(path: &str) {
    unsafe {
        let mut data = [b'.'; 12];
        let file = open(path, GENERIC_READ, 7, OPEN_EXISTING, 0);
        let result = read(file, &mut data);
        say!("{path}: {result:?} {:?}", core::str::from_utf8(&data));
        CloseHandle(file);
    }
}

unsafe fn moving() {
    unsafe {
        say!("-- Mover, copiar y proyectar");
        let rename = |from, to, flags| MoveFileExW(w(from).ptr(), w(to).ptr(), flags);
        let copy = |from, to, keep| CopyFileW(w(from).ptr(), w(to).ptr(), keep);
        CreateDirectoryW(w("mover").ptr(), 0);
        SetCurrentDirectoryW(w("mover").ptr());
        create("uno", b"primero");
        create("dos", b"segundo");
        show!("mover", rename("uno", "Un nombre largo.texto", 0));
        show!("ya no está", attributes_of(w("uno").ptr()));
        contents("un nombre largo.texto");
        show!("sobre otro", rename("dos", "un nombre largo.texto", 0));
        show!("reemplazar", rename("dos", "un nombre largo.texto", 1));
        contents("un nombre largo.texto");
        show!("lo que no hay", rename("dos", "tres", 0));
        show!("a donde no hay", rename("un nombre largo.texto", r"x\y", 0));
        CreateDirectoryW(w("sub").ptr(), 0);
        CreateDirectoryW(w(r"sub\otra").ptr(), 0);
        show!(
            "a otra carpeta",
            rename("un nombre largo.texto", r"sub\uno", 0)
        );
        show!("mover carpeta", rename(r"sub\otra", "Otra", 0));
        show!("dentro de sí", rename("sub", r"sub\dentro", 0));
        show!("mover la llena", rename("sub", r"otra\sub", 0));
        contents(r"otra\sub\uno");
        show!("con puntos", attributes_of(w(r"otra\sub\..\..\otra").ptr()));
        show!("copiar", copy(r"otra\sub\uno", "copia", 1));
        show!("otra vez", copy(r"otra\sub\uno", "copia", 1));
        show!("encima", copy(r"otra\sub\uno", "copia", 0));
        show!("copiar nada", copy("nada", "copia", 0));
        contents("copia");

        let both = GENERIC_READ | GENERIC_WRITE;
        let file = open("copia", both, 7, OPEN_EXISTING, 0);
        let mut information = [0; 13];
        show!("datos", GetFileInformationByHandle(file, &mut information));
        say!(
            "tamaño {:?}, enlaces {}",
            &information[8..10],
            information[10]
        );
        let mut buffer = [0; 300];
        let length = GetFinalPathNameByHandleW(file, buffer.as_mut_ptr(), 300, 0) as usize;
        say!("ruta: …{}", Text(&buffer[length - 11..length]));
        let mapping = show_valid!(
            "proyectar",
            CreateFileMappingW(file, 0, 4, 0, 100, ptr::null())
        );
        show!("crece", GetFileSize(file, ptr::null_mut()));
        let view = show_valid!("verlo", MapViewOfFile(mapping, 6, 0, 0, 0));
        let bytes = core::slice::from_raw_parts_mut(view as *mut u8, 100);
        say!("{:?} {}", core::str::from_utf8(&bytes[..7]), bytes[99]);
        bytes[..3].copy_from_slice(b"SEG");
        show!("cerrar", CloseHandle(mapping));
        show!("soltar", UnmapViewOfFile(view));
        show!("soltar otra vez", UnmapViewOfFile(view));
        CloseHandle(file);
        contents("copia");
        for path in ["copia", r"otra\sub\uno"] {
            show!(path, DeleteFileW(w(path).ptr()));
        }
        for path in [r"otra\sub", "otra"] {
            show!(path, RemoveDirectoryW(w(path).ptr()));
        }
        SetCurrentDirectoryW(w("..").ptr());
        show!("borrar", RemoveDirectoryW(w("mover").ptr()));

        let set = |name, value: &str| SetEnvironmentVariableW(w(name).ptr(), w(value).ptr());
        show!("variable", set("MI_VARIABLE", "un valor"));
        ExpandEnvironmentStringsW(
            w("<%mi_variable%> %NO_HAY% 100%").ptr(),
            buffer.as_mut_ptr(),
            300,
        );
        say!("{}", Text(&buffer));
        show!("vacía", set("MI_VARIABLE", ""));
        show!(
            "leerla",
            GetEnvironmentVariableW(w("MI_VARIABLE").ptr(), buffer.as_mut_ptr(), 300)
        );
        let name = w("MI_VARIABLE");
        show!("quitarla", SetEnvironmentVariableW(name.ptr(), ptr::null()));
        let again = SetEnvironmentVariableW(name.ptr(), ptr::null());
        say!("quitarla otra vez: {again}, error {}", GetLastError());
        show!(
            "leerla",
            GetEnvironmentVariableW(name.ptr(), buffer.as_mut_ptr(), 300)
        );

        let base = VirtualAlloc(0, 0x5000, 0x2000, 4);
        VirtualAlloc(base + 0x1000, 0x2000, 0x1000, 4);
        let mut region = [0; 6];
        for offset in [0, 0x1800, 0x2000, 0x3000] {
            show!("consultar", VirtualQuery(base + offset, &mut region, 48));
            say!(
                "  {:#x} {:#x} {:#x} {:#x} {:#x}",
                region[0] - base,
                region[1] - base,
                region[3],
                region[4],
                region[5] as u32
            );
        }
        VirtualFree(base, 0, 0x8000);
    }
}

/// Data of a file without opening it, by its name in an open folder.
unsafe fn by_name() {
    const STAT: u32 = 68;
    unsafe {
        say!("-- Por su nombre");
        create("datos.txt", b"0123456789");
        let folder = open(".", GENERIC_READ, 7, OPEN_EXISTING, BACKUP_SEMANTICS);
        for (path, length, class) in [
            ("datos.txt", 72, STAT),
            ("no-está.txt", 72, STAT),
            ("datos.txt", 71, STAT),
            ("datos.txt", 72, 1),
        ] {
            let path_wide = w(path);
            let bytes = path.encode_utf16().count() as u16 * 2;
            let name = UnicodeString {
                length: bytes,
                maximum_length: bytes,
                buffer: path_wide.ptr().cast_mut(),
            };
            let attributes = ObjectAttributes {
                length: size_of::<ObjectAttributes>() as u32,
                root_directory: folder,
                object_name: &name,
                attributes: 0,
                security_descriptor: 0,
                security_quality_of_service: 0,
            };
            let mut io = IoStatus::default();
            let mut data = [0; 9];
            let status = NtQueryInformationByName(&attributes, &mut io, &mut data, length, class);
            // The size, the attributes, the names it has and whether there are a number and dates.
            let known = data[..5].iter().all(|&value| value != 0);
            // As in `attributes_of`, not counting whether Windows indexes the folder.
            let (attributes, links) = (data[7] as u32 & !0x2000, data[8] as u32);
            say!(
                "{path}: {:#x} {} {attributes:#x} {links} {known}",
                status.0,
                data[6]
            );
        }
        CloseHandle(folder);
        DeleteFileW(w("datos.txt").ptr());
    }
}

unsafe fn paths() {
    unsafe {
        say!("-- Rutas");
        for path in [
            r"C:\a\b.txt",
            r"C:\a\..\b",
            r"C:\..\..\x",
            "C:/a/./b//c",
            r"C:\a\b\",
            r"C:\",
            r"C:\a.",
            r"C:\a. .\b",
            r"C:\a\..",
            r"C:\a\...",
            // The devices.
            "CONOUT$",
            "conin$ ",
            "NUL:",
            "com1",
            r"C:\no\nul.",
            r"C:\no\con",
            r"C:\no\nul.txt",
            r"\\.\CONOUT$",
            "//./pipe/uno",
            r"\\?\C:\a\..\b",
        ] {
            let mut buffer = [0; 300];
            let mut part = ptr::null_mut();
            let length = GetFullPathNameW(w(path).ptr(), 300, buffer.as_mut_ptr(), &mut part);
            let offset = if part.is_null() {
                -1
            } else {
                part.offset_from(buffer.as_ptr())
            };
            say!("{path} -> {} ({length}, {offset})", Text(&buffer));
        }
        let path = w(r"C:\carpeta\archivo");
        show!(
            "sin sitio",
            GetFullPathNameW(path.ptr(), 5, [0; 5].as_mut_ptr(), ptr::null_mut())
        );
        show!(
            "vacía",
            GetFullPathNameW(w("").ptr(), 5, [0; 5].as_mut_ptr(), ptr::null_mut())
        );
    }
}

unsafe fn text() {
    unsafe {
        say!("-- Texto");
        let mut wide = [0; 40];
        let mut bytes = [0_u8; 40];
        let source = c"año €𝄞";
        let start = source.as_ptr().cast();
        let units = wide.as_mut_ptr();
        show!(
            "tamaño",
            MultiByteToWideChar(UTF8, 0, start, -1, ptr::null_mut(), 0)
        );
        show!(
            "convertir",
            MultiByteToWideChar(UTF8, 0, start, -1, units, 40)
        );
        say!("{:x?}", &wide[..9]);
        show!(
            "sin sitio",
            MultiByteToWideChar(UTF8, 0, start, -1, units, 3)
        );
        show!("vacío", MultiByteToWideChar(UTF8, 0, start, 0, units, 40));
        for bad in [
            &b"a\xFFb"[..],
            b"\xE2\x82",
            b"\xE2\x82z",
            b"\xC0\x80",
            b"\xED\xA0\x80",
        ] {
            let (start, length) = (bad.as_ptr(), bad.len() as i32);
            let count = show!(
                "dañado",
                MultiByteToWideChar(UTF8, 0, start, length, units, 40)
            );
            say!("{:x?}", &wide[..count as usize]);
            show!(
                "estricto",
                MultiByteToWideChar(UTF8, 8, start, length, units, 40)
            );
        }
        let units = [0x61, 0xF1, 0x20AC, 0xD834, 0xDD1E, 0xD800, 0x62, 0];
        let (start, target) = (units.as_ptr(), bytes.as_mut_ptr());
        show!(
            "tamaño",
            WideCharToMultiByte(UTF8, 0, start, -1, ptr::null_mut(), 0, 0, 0)
        );
        let count = show!(
            "convertir",
            WideCharToMultiByte(UTF8, 0, start, -1, target, 40, 0, 0)
        );
        say!("{:x?}", &bytes[..count as usize]);
        show!(
            "estricto",
            WideCharToMultiByte(UTF8, 0x80, start, -1, target, 40, 0, 0)
        );
        show!(
            "sin sitio",
            WideCharToMultiByte(UTF8, 0, start, -1, target, 4, 0, 0)
        );
        show!(
            "parte",
            WideCharToMultiByte(UTF8, 0, start, 2, target, 40, 0, 0)
        );
    }
}

unsafe fn heap_and_memory() {
    unsafe {
        say!("-- Memoria");
        let heap = GetProcessHeap();
        let block = HeapAlloc(heap, 8, 100);
        let slice = core::slice::from_raw_parts_mut(block, 100);
        say!("a cero: {}", slice.iter().all(|&b| b == 0));
        slice.fill(7);
        let block = HeapReAlloc(heap, 8, block, 50_000);
        let slice = core::slice::from_raw_parts(block, 50_000);
        say!("crece: {}", slice[..100].iter().all(|&b| b == 7));
        say!("nuevo a cero: {}", slice[100..].iter().all(|&b| b == 0));
        show!("tamaño", HeapSize(heap, 0, block));
        show!("liberar", HeapFree(heap, 0, block));
        // Many blocks at once, without them overwriting each other.
        let mut blocks = [ptr::null_mut::<u8>(); 200];
        for round in 0..20_usize {
            for (i, slot) in blocks.iter_mut().enumerate() {
                if (i + round).is_multiple_of(3) || slot.is_null() {
                    HeapFree(heap, 0, *slot);
                    let size = 1 + i * 37 % 900;
                    *slot = HeapAlloc(heap, 0, size);
                    slot.write_bytes(i as u8, size);
                }
            }
        }
        let intact = blocks.iter().enumerate().all(|(i, &block)| {
            let bytes = core::slice::from_raw_parts(block, 1 + i * 37 % 900);
            (block as usize).is_multiple_of(16) && bytes.iter().all(|&b| b == i as u8)
        });
        say!("bloques intactos: {intact}");
        blocks
            .iter()
            .for_each(|&block| assert!(HeapFree(heap, 0, block) != 0));

        let base = show_valid!("reservar", VirtualAlloc(0, 0x5000, 0x2000, 4));
        say!("alineado: {}", base.is_multiple_of(0x1_0000));
        show_valid!("usar", VirtualAlloc(base + 0x1234, 0x1000, 0x1000, 4));
        *((base + 0x1000) as *mut u32) = 5;
        let mut old = 0;
        show!(
            "proteger",
            VirtualProtect(base + 0x1000, 0x2000, 2, &mut old)
        );
        say!("antes {old:#x}, valor {}", *((base + 0x1000) as *const u32));
        show!(
            "sin usar",
            VirtualProtect(base + 0x3000, 0x1000, 2, &mut old)
        );
        show!(
            "protección no válida",
            VirtualProtect(base + 0x1000, 0x1000, 3, &mut old)
        );
        show!("liberar mal", VirtualFree(base, 0x5000, 0x8000));
        show!("liberar", VirtualFree(base, 0, 0x8000));
        show_valid!("tamaño cero", VirtualAlloc(0, 0, 0x3000, 4));
    }
}

unsafe fn modules() {
    unsafe {
        say!("-- Módulos");
        let name = |text: &core::ffi::CStr| text.as_ptr().cast::<u8>();
        let kernel32 = GetModuleHandleA(name(c"kernel32"));
        say!(
            "iguales: {}",
            kernel32 == GetModuleHandleW(w("KERNEL32.DLL").ptr())
        );
        say!(
            "ya cargada: {}",
            kernel32 == LoadLibraryA(name(c"kernel32.dll"))
        );
        let program = GetModuleHandleW(ptr::null());
        say!(
            "cabecera: {:?}",
            core::slice::from_raw_parts(program as *const u8, 2)
        );
        show_valid!("no cargada", GetModuleHandleA(name(c"nada.dll")));
        show_valid!("no existe", LoadLibraryA(name(c"nada.dll")));
        show_valid!("función", GetProcAddress(kernel32, name(c"NoExiste")));
        let address = show_valid!("función", GetProcAddress(kernel32, name(c"SetLastError")));
        let function: extern "system" fn(u32) = core::mem::transmute(address);
        function(1234);
        say!("llamada: {}", GetLastError());
        let ntdll = GetModuleHandleA(name(c"ntdll"));
        show_valid!("ntdll", GetProcAddress(ntdll, name(c"NtClose")));

        let mut buffer = [0; 300];
        let length = GetModuleFileNameW(0, buffer.as_mut_ptr(), 300) as usize;
        say!("programa: …{}", Text(&buffer[length - 12..length]));
        show!("cortado", GetModuleFileNameW(0, buffer.as_mut_ptr(), 4));
        say!("{}, error {}", Text(&buffer), GetLastError());
        show!(
            "variable",
            GetEnvironmentVariableW(w("NO_EXISTE").ptr(), buffer.as_mut_ptr(), 300)
        );
        show!(
            "variable",
            GetEnvironmentVariableW(w("systemroot").ptr(), buffer.as_mut_ptr(), 300)
        );
        say!("{}", w("").0[0] == 0 && buffer[1] == b':' as u16);
    }
}

const ENGLISH: u32 = 0x409;

fn say_wide(text: &[u16]) {
    use core::fmt::Write;
    let end = text.iter().position(|&unit| unit == 0).unwrap_or(0);
    for c in char::decode_utf16(text[..end].iter().copied()) {
        let _ = write!(programas::Output, "{}", c.unwrap_or('?'));
    }
    say!("");
}

unsafe fn formats() {
    unsafe {
        say!("-- Fechas y horas escritas");
        let none = ptr::null();
        let mut text = [0u16; 80];
        let to = text.as_mut_ptr();
        // The day of the week is wrong on purpose.
        let date = [2024, 2, 1, 29, 0, 5, 9, 0];
        let night = [2024, 2, 1, 29, 23, 45, 6, 0];
        let long = w("dddd d 'de' MMMM, ddd dd MMM MM y yy yyyy 'l''a'");
        let clock = w("h hh H HH m mm s ss t tt 'h'");
        for (flags, picture) in [(1, none), (2, none), (0, long.ptr())] {
            show!(
                "fecha",
                GetDateFormatW(ENGLISH, flags, &date, picture, to, 80)
            );
            say_wide(&text);
        }
        for (flags, picture) in [
            (0, none),
            (1, none),
            (2, none),
            (4, none),
            (8, none),
            (0, clock.ptr()),
        ] {
            for time in [&date, &night] {
                show!(
                    "hora",
                    GetTimeFormatW(ENGLISH, flags, time, picture, to, 80)
                );
                say_wide(&text);
            }
        }
        show!("medir", GetDateFormatW(ENGLISH, 0, &date, none, to, 0));
        show!("no cabe", GetDateFormatW(ENGLISH, 0, &date, none, to, 5));
        let wrong = [2023, 2, 0, 29, 24, 0, 0, 0];
        show!(
            "no existe",
            GetDateFormatW(ENGLISH, 0, &wrong, none, to, 80)
        );
        show!(
            "no existe",
            GetTimeFormatW(ENGLISH, 0, &wrong, none, to, 80)
        );

        let (mut kind, mut needed) = (0, 0);
        let heap = GetProcessHeap();
        show!(
            "montón",
            HeapQueryInformation(heap, 0, &mut kind, 4, &mut needed)
        );
        say!("{kind} {needed}");
        show!(
            "no cabe",
            HeapQueryInformation(heap, 0, &mut kind, 2, &mut needed)
        );
    }
}

unsafe fn times() {
    unsafe {
        say!("-- Tiempo");
        let mut time = [0; 8];
        for units in [0, 125_963_874_151_234_567, 133_535_520_000_000_000, -1] {
            show!("fecha", FileTimeToSystemTime(&units, &mut time));
            say!("{time:?}");
        }
        let mut units = 0;
        for date in [
            [2024, 2, 9, 29, 23, 59, 59, 999],
            [2023, 2, 0, 29, 0, 0, 0, 0],
            [2024, 13, 0, 1, 0, 0, 0, 0],
            [1600, 1, 0, 1, 0, 0, 0, 0],
        ] {
            units = 0;
            show!("al revés", SystemTimeToFileTime(&date, &mut units));
            say!("{units}");
        }
        let (mut frequency, mut start, mut end) = (0, 0, 0);
        show!(
            "frecuencia",
            (QueryPerformanceFrequency(&mut frequency) != 0) as u32
        );
        let ticks = GetTickCount64();
        QueryPerformanceCounter(&mut start);
        Sleep(60);
        QueryPerformanceCounter(&mut end);
        let ms = (end - start) * 1000 / frequency;
        // With the system under load it may take quite a bit longer, but never less.
        say!("dormir 60 ms: {}", (59..5000).contains(&ms));
        say!(
            "según los tics: {}",
            (40..5000).contains(&(GetTickCount64() - ticks))
        );
        say!("el reloj avanza: {}", {
            GetSystemTimeAsFileTime(&mut units);
            units > 0
        });
    }
}

#[inline(never)]
fn recurse(depth: u64) -> u64 {
    let mut space = [depth; 64];
    core::hint::black_box(&mut space);
    if depth == u64::MAX {
        0
    } else {
        recurse(depth + 1) + space[(depth % 64) as usize]
    }
}

/// What follows the program's name on the command line.
unsafe fn arguments<'a>() -> &'a [u16] {
    unsafe {
        let start = GetCommandLineW();
        let length = (0..).find(|&i| *start.add(i) == 0).unwrap_or(0);
        let line = core::slice::from_raw_parts(start, length);
        let quote = b'"' as u16;
        let end = if line.first() == Some(&quote) {
            line[1..].iter().position(|&c| c == quote).map(|i| i + 2)
        } else {
            line.iter().position(|&c| c == b' ' as u16)
        };
        let rest = &line[end.unwrap_or(length)..];
        let spaces = rest.iter().take_while(|&&c| c == b' ' as u16).count();
        &rest[spaces..]
    }
}

#[unsafe(no_mangle)]
extern "system" fn inicio() -> u32 {
    // SAFETY: each test passes valid pointers, except when it seeks an error.
    unsafe {
        // Makes a crash end the process without notifying anyone.
        SetErrorMode(3);
        let arguments = arguments();
        let is = |mode: &str| arguments.iter().copied().eq(mode.encode_utf16());
        match () {
            _ if is("files") => {
                files();
                directories();
                moving();
            }
            _ if is("api") => {
                paths();
                by_name();
                text();
                heap_and_memory();
                modules();
                times();
                formats();
                let mut data = [0; 4];
                say!(
                    "entrada vacía: {:?}",
                    read(GetStdHandle(-10_i32 as u32), &mut data)
                );
            }
            _ if is("access") => {
                say!("escribo en la dirección 16");
                asm!("mov dword ptr [{}], 1", in(reg) 16_u64);
            }
            _ if is("division") => {
                say!("divido entre cero");
                asm!("div {0:e}", in(reg) 0_u32, inout("eax") 1 => _, inout("edx") 0 => _);
            }
            _ if is("stack") => {
                say!("agoto la pila");
                say!("{}", recurse(0));
            }
            _ if is("breakpoint") => {
                say!("punto de interrupción");
                asm!("int3");
            }
            _ if is("instruction") => {
                say!("instrucción no válida");
                asm!("ud2");
            }
            _ => {
                let ansi = GetCommandLineA();
                let has_text = *ansi != 0;
                say!("argumentos: «{}», {has_text}", Text(arguments));
                ExitProcess(arguments.len() as u32 + 100);
            }
        }
    }
    // Returning from the entry point also ends the process.
    33
}
