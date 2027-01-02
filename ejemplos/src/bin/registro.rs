//! Registry test. Only on windrost: on Windows it ends without touching its registry. With no
//! arguments, it prints what is stored in `xtask/src/registro.txt`, which is what Windows answered.
//! It only uses the `ROOT` key, and deletes it at the end: another process runs the tests, so that
//! it can delete it even if it fails.
//!
//! With `reboot` it checks in three boots that the registry is preserved and that a cut write does
//! not spoil it. With `cut` it writes nonstop until `cargo xtask test` cuts the power.

use std::collections::HashSet;
use std::process::{Command, ExitCode};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use std::{env, fs, io, thread};

const ROOT: &str = r"Software\mi-os-prueba-del-registro";

const CLASSES_ROOT: u64 = 0x8000_0000;
const CURRENT_USER: u64 = 0x8000_0001;
const LOCAL_MACHINE: u64 = 0x8000_0002;
const USERS: u64 = 0x8000_0003;

const READ: u32 = 0x2_0019;
const WRITE: u32 = 0x2_0006;
const ALL_ACCESS: u32 = 0xF_003F;
const VOLATILE: u32 = 1;

const SZ: u32 = 1;
const EXPAND_SZ: u32 = 2;
const BINARY: u32 = 3;
const DWORD: u32 = 4;
const MULTI_SZ: u32 = 7;
const QWORD: u32 = 11;

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCreateKeyExW(
        key: u64,
        path: *const u16,
        reserved: u32,
        class: *const u16,
        options: u32,
        access: u32,
        security: u64,
        result: *mut u64,
        disposition: *mut u32,
    ) -> u32;
    fn RegCreateKeyExA(
        key: u64,
        path: *const u8,
        reserved: u32,
        class: *const u8,
        options: u32,
        access: u32,
        security: u64,
        result: *mut u64,
        disposition: *mut u32,
    ) -> u32;
    fn RegCreateKeyW(key: u64, path: *const u16, result: *mut u64) -> u32;
    fn RegOpenKeyExW(k: u64, path: *const u16, options: u32, access: u32, key: *mut u64) -> u32;
    fn RegOpenKeyExA(k: u64, path: *const u8, options: u32, access: u32, key: *mut u64) -> u32;
    fn RegOpenKeyW(key: u64, path: *const u16, result: *mut u64) -> u32;
    fn RegCloseKey(key: u64) -> u32;
    fn RegFlushKey(key: u64) -> u32;
    fn RegSetValueExW(
        key: u64,
        name: *const u16,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegSetValueExA(
        key: u64,
        name: *const u8,
        reserved: u32,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegSetKeyValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
    fn RegQueryValueExW(
        key: u64,
        name: *const u16,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegQueryValueExA(
        key: u64,
        name: *const u8,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegGetValueA(
        key: u64,
        path: *const u8,
        name: *const u8,
        flags: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegEnumKeyExW(
        key: u64,
        index: u32,
        name: *mut u16,
        size: *mut u32,
        reserved: *mut u32,
        class: *mut u16,
        class_size: *mut u32,
        modified: *mut i64,
    ) -> u32;
    fn RegEnumKeyExA(
        key: u64,
        index: u32,
        name: *mut u8,
        size: *mut u32,
        reserved: *mut u32,
        class: *mut u8,
        class_size: *mut u32,
        modified: *mut i64,
    ) -> u32;
    fn RegEnumValueW(
        key: u64,
        index: u32,
        name: *mut u16,
        name_size: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegEnumValueA(
        key: u64,
        index: u32,
        name: *mut u8,
        name_size: *mut u32,
        reserved: *mut u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegQueryInfoKeyW(
        key: u64,
        class: *mut u16,
        class_size: *mut u32,
        reserved: *mut u32,
        children: *mut u32,
        longest_child: *mut u32,
        longest_class: *mut u32,
        values: *mut u32,
        longest_value: *mut u32,
        longest_data: *mut u32,
        security: *mut u32,
        modified: *mut i64,
    ) -> u32;
    fn RegDeleteKeyW(key: u64, path: *const u16) -> u32;
    fn RegDeleteKeyExW(key: u64, path: *const u16, view: u32, reserved: u32) -> u32;
    fn RegDeleteValueW(key: u64, name: *const u16) -> u32;
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
    fn RegRenameKey(key: u64, path: *const u16, name: *const u16) -> u32;
    fn RegNotifyChangeKeyValue(k: u64, subtree: i32, filter: u32, event: u64, later: i32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(security: u64, manual: i32, signaled: i32, name: u64) -> u64;
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
    fn CloseHandle(object: u64) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn ExitWindowsEx(flags: u32, reason: u32) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A text with its null, as it is saved.
fn stored(text: &str) -> Vec<u8> {
    wide(text).into_iter().flat_map(u16::to_le_bytes).collect()
}

// The functions the tests are written with. The pointers they give are always valid during the
// call, and the sizes are those of their buffers.

fn create(key: u64, path: &str, options: u32, access: u32) -> (u32, u64, u32) {
    let (mut result, mut disposition) = (0, 0);
    // SAFETY: the above.
    let code = unsafe {
        let path = wide(path);
        let (result, disposition) = (&mut result, &mut disposition);
        let class = wide("clase");
        RegCreateKeyExW(
            key,
            path.as_ptr(),
            0,
            class.as_ptr(),
            options,
            access,
            0,
            result,
            disposition,
        )
    };
    (code, result, disposition)
}

fn open(key: u64, path: &str, access: u32) -> (u32, u64) {
    let mut result = 7;
    // SAFETY: the above.
    let code = unsafe { RegOpenKeyExW(key, wide(path).as_ptr(), 0, access, &mut result) };
    (code, result)
}

fn close(key: u64) -> u32 {
    // SAFETY: no recibe punteros.
    unsafe { RegCloseKey(key) }
}

fn set(key: u64, name: &str, kind: u32, data: &[u8]) -> u32 {
    // SAFETY: the above.
    unsafe {
        let size = data.len() as u32;
        RegSetValueExW(key, wide(name).as_ptr(), 0, kind, data.as_ptr(), size)
    }
}

/// Code, type, size and data. With no room for them, it only asks for the size.
type Read = (u32, u32, u32, Vec<u8>);

fn read(room: Option<u32>, ask: impl Fn(*mut u32, *mut u8, *mut u32) -> u32) -> Read {
    let (mut kind, mut size) = (99, room.unwrap_or(77));
    let mut data = vec![0xEE; 64];
    let target = room.map_or(null_mut(), |_| data.as_mut_ptr());
    let code = ask(&mut kind, target, &mut size);
    let filled = if code == 0 && room.is_some() { size } else { 0 };
    data.truncate(filled as usize);
    (code, kind, size, data)
}

fn query(key: u64, name: &str, room: Option<u32>) -> Read {
    let name = wide(name);
    read(room, |kind, data, size| unsafe {
        // SAFETY: the above.
        RegQueryValueExW(key, name.as_ptr(), null_mut(), kind, data, size)
    })
}

fn query_narrow(key: u64, name: &str, room: Option<u32>) -> Read {
    let name = format!("{name}\0");
    read(room, |kind, data, size| unsafe {
        // SAFETY: the above.
        RegQueryValueExA(key, name.as_ptr(), null_mut(), kind, data, size)
    })
}

fn get(key: u64, path: &str, name: &str, flags: u32, room: Option<u32>) -> Read {
    let (path, name) = (wide(path), wide(name));
    read(room, |kind, data, size| unsafe {
        // SAFETY: the above.
        RegGetValueW(key, path.as_ptr(), name.as_ptr(), flags, kind, data, size)
    })
}

fn get_narrow(key: u64, name: &str, flags: u32, room: Option<u32>) -> Read {
    let name = format!("{name}\0");
    read(room, |kind, data, size| unsafe {
        // SAFETY: the above.
        RegGetValueA(key, null(), name.as_ptr(), flags, kind, data, size)
    })
}

fn delete_tree(key: u64, path: &str) -> u32 {
    // SAFETY: the above.
    unsafe { RegDeleteTreeW(key, wide(path).as_ptr()) }
}

fn delete_key(key: u64, path: &str) -> u32 {
    // SAFETY: the above.
    unsafe { RegDeleteKeyW(key, wide(path).as_ptr()) }
}

fn delete_value(key: u64, name: &str) -> u32 {
    // SAFETY: the above.
    unsafe { RegDeleteValueW(key, wide(name).as_ptr()) }
}

/// The names of the subkeys, with the code that ends the list.
fn children(key: u64) -> (Vec<String>, u32) {
    let mut names = Vec::new();
    loop {
        let (mut name, mut size) = ([0; 300], 300);
        let nothing = null_mut();
        // SAFETY: the above.
        let code = unsafe {
            let (name, index) = (name.as_mut_ptr(), names.len() as u32);
            RegEnumKeyExW(
                key,
                index,
                name,
                &mut size,
                nothing,
                null_mut(),
                nothing,
                null_mut(),
            )
        };
        if code != 0 {
            return (names, code);
        }
        names.push(String::from_utf16_lossy(&name[..size as usize]));
    }
}

/// The values, in alphabetical order: the one Windows follows is not documented.
fn values(key: u64) -> (Vec<(String, u32, u32)>, u32) {
    let mut found = Vec::new();
    loop {
        let (mut name, mut name_size) = ([0; 300], 300);
        let (mut kind, mut size) = (0, 0);
        // SAFETY: the above.
        let code = unsafe {
            RegEnumValueW(
                key,
                found.len() as u32,
                name.as_mut_ptr(),
                &mut name_size,
                null_mut(),
                &mut kind,
                null_mut(),
                &mut size,
            )
        };
        if code != 0 {
            found.sort();
            return (found, code);
        }
        let name = String::from_utf16_lossy(&name[..name_size as usize]);
        found.push((name, kind, size));
    }
}

fn information(key: u64) -> (u32, [u32; 6]) {
    let mut found = [99; 6];
    let [children, child, class, values, value, data] = &mut found;
    let mut modified = 0;
    // SAFETY: the above.
    let code = unsafe {
        RegQueryInfoKeyW(
            key,
            null_mut(),
            null_mut(),
            null_mut(),
            children,
            child,
            class,
            values,
            value,
            data,
            null_mut(),
            &mut modified,
        )
    };
    // The longest of the names, on Windows, does not go down when a key is deleted.
    println!("  modificada: {}", modified != 0);
    (code, found)
}

fn keys(root: u64) {
    println!("-- claves");
    for path in ["a\\b\\c", "A\\B", "a\\", "x\\\\y", "\\x", "Ñandú\\é"] {
        let (code, key, disposition) = create(root, path, 0, ALL_ACCESS);
        println!("crear {path:?}: {code} {disposition}");
        if code == 0 {
            close(key);
        }
    }
    for path in [
        "a",
        "a\\B\\",
        "a\\\\b",
        "\\a",
        "no",
        "a\\no",
        "ñANDÚ\\É",
        "",
    ] {
        let (code, key) = open(root, path, READ);
        println!("abrir {path:?}: {code} {}", key != 0);
        close(key);
    }
    println!("sin permisos: {:?}", open(root, "a", 0).0);
    println!("cerrada: {}", close(0x1234));
    println!("predefinida: {}", close(CURRENT_USER));
    // The predefined key, sign-extended.
    let extended = CURRENT_USER as u32 as i32 as u64;
    let (code, key) = open(extended, "Software", READ);
    println!("con signo: {code} {}", close(key));
    let long = |length| "n".repeat(length);
    println!("nombre de 255: {}", create(root, &long(255), 0, READ).0);
    println!("borrarla: {}", delete_key(root, &long(255)));
    println!("nombre de 300: {}", create(root, &long(300), 0, READ).0);

    // SAFETY: the pointers are valid, or null on purpose.
    unsafe {
        let (path, mut key) = (wide("a"), 0);
        println!(
            "sin resultado: {}",
            RegOpenKeyExW(root, path.as_ptr(), 0, READ, null_mut())
        );
        println!("sin ruta: {}", RegCreateKeyW(root, null(), &mut key));
        println!(
            "ruta vacía: {}",
            RegCreateKeyW(root, wide("").as_ptr(), &mut key)
        );
        println!(
            "la misma: {} {}",
            RegOpenKeyW(root, null(), &mut key),
            key == root
        );
        println!(
            "otra: {} {}",
            RegOpenKeyExW(root, null(), 0, READ, &mut key),
            key == root
        );
        println!("cerrarla: {}", RegCloseKey(key));
        let code = RegOpenKeyExA(root, c"a\\b".as_ptr().cast(), 0, READ, &mut key);
        println!("abrir con A: {code} {}", RegCloseKey(key));
        let (name, access, mut disposition) = (c"con-a".as_ptr().cast(), READ, 0);
        let code = RegCreateKeyExA(
            root,
            name,
            0,
            null(),
            0,
            access,
            0,
            &mut key,
            &mut disposition,
        );
        println!("crear con A: {code} {disposition} {}", RegCloseKey(key));
    }
    println!("lista: {:?}", children(root));
}

fn data(root: u64) {
    println!("-- valores");
    let (_, key, _) = create(root, "valores", 0, ALL_ACCESS);
    let text = stored("hola");
    let list = stored("uno\0dos\0");
    let long = vec![0x5A; 10_000];
    for (name, kind, data) in [
        ("texto", SZ, &text[..]),
        ("sin nulo", SZ, &text[..8]),
        ("cortado", SZ, &text[..4]),
        ("vacío", SZ, &[]),
        ("", SZ, &text),
        ("ruta", EXPAND_SZ, &stored("%SystemDrive%\\x")),
        ("lista", MULTI_SZ, &list),
        ("lista corta", MULTI_SZ, &stored("ab")[..4]),
        ("bytes", BINARY, &[1, 2, 3, 4, 5]),
        ("cuatro", BINARY, &[1, 2, 3, 4]),
        ("número", DWORD, &7_u32.to_le_bytes()),
        ("grande", QWORD, &7_u64.to_le_bytes()),
        ("raro", 0x1234, &[9, 8, 7]),
        ("largo", BINARY, &long),
    ] {
        let code = set(key, name, kind, data);
        println!("{name:?}: {code} {:x?}", query(key, name, Some(64)));
    }
    for room in [None, Some(0), Some(9), Some(10)] {
        println!("texto en {room:?}: {:x?}", query(key, "TEXTO", room));
        println!("  con A: {:x?}", query_narrow(key, "Texto", room));
    }
    for room in [Some(4), Some(5)] {
        println!(
            "  con A en {room:?}: {:x?}",
            query_narrow(key, "texto", room)
        );
    }
    println!("lista con A: {:x?}", query_narrow(key, "lista", Some(64)));
    println!("no está: {:?}", query(key, "nada", None));
    println!("no está: {:?}", query(key, "nada", Some(64)));

    // SAFETY: the pointers are valid, or null on purpose.
    unsafe {
        let name = wide("texto");
        let (name, nothing) = (name.as_ptr(), null_mut());
        let mut buffer = [0; 64];
        let code = RegQueryValueExW(key, name, nothing, nothing, buffer.as_mut_ptr(), nothing);
        println!("sin tamaño: {code}");
        let code = RegQueryValueExW(key, name, &mut 0, nothing, null_mut(), nothing);
        println!("reservado: {code}");
        let code = RegQueryValueExW(key, name, nothing, nothing, null_mut(), nothing);
        println!("solo si está: {code}");
        println!(
            "sin datos: {}",
            RegSetValueExW(key, name, 0, BINARY, null(), 5)
        );
        let (name, text) = (c"con-a".as_ptr().cast(), c"hola".as_ptr().cast());
        println!("con A: {}", RegSetValueExA(key, name, 0, SZ, text, 4));
        println!("  {:x?}", query(key, "con-a", Some(64)));
        println!("vaciado: {}", RegFlushKey(key));
    }
    println!("cambia: {}", set(key, "TEXTO", DWORD, &[1, 0, 0, 0]));
    println!("  {:x?}", query(key, "texto", Some(64)));
    println!("lista: {:?}", values(key));
    println!("información: {:?}", information(key));
    println!(
        "borrar: {} {}",
        delete_value(key, "con-a"),
        delete_value(key, "con-a")
    );
    println!(
        "borrar el principal: {} {}",
        delete_value(key, ""),
        delete_value(key, "")
    );
    close(key);
}

fn typed_values(root: u64) {
    println!("-- RegGetValue");
    const TEXT: u32 = 2;
    const EXPAND: u32 = 4;
    const BYTES: u32 = 8;
    const ONLY_DWORD: u32 = 0x10;
    const LIST: u32 = 0x20;
    const NUMBER: u32 = 0x18;
    const LARGE: u32 = 0x48;
    const ANY: u32 = 0xFFFF;
    const NO_EXPAND: u32 = 0x1000_0000;
    let (_, key) = open(root, "valores", READ);
    for (name, flags) in [
        ("sin nulo", TEXT),
        ("cortado", TEXT),
        ("vacío", TEXT),
        ("ruta", EXPAND | NO_EXPAND),
        ("ruta", ANY | NO_EXPAND),
        ("lista corta", LIST),
        ("lista", ANY),
        ("cuatro", NUMBER),
        ("cuatro", LARGE),
        ("número", NUMBER),
        ("número", ONLY_DWORD),
        ("grande", LARGE),
        ("raro", ANY),
        ("número", 0),
        ("nada", ANY),
    ] {
        for room in [None, Some(64), Some(6), Some(2)] {
            let found = get(root, "valores", name, flags, room);
            println!("{name:?} {flags:#x} en {room:?}: {found:x?}");
        }
    }
    for (name, flags) in [
        ("número", TEXT),
        ("número", BYTES),
        ("bytes", NUMBER),
        ("grande", NUMBER),
        ("ruta", EXPAND),
        ("ruta", TEXT | NO_EXPAND),
    ] {
        println!(
            "otro tipo {name:?} {flags:#x}: {}",
            get(key, "", name, flags, None).0
        );
    }
    let (code, kind, _, path) = get(key, "", "ruta", TEXT, Some(64));
    let path: Vec<u8> = path
        .into_iter()
        .step_by(2)
        .take_while(|&b| b != 0)
        .collect();
    println!(
        "sustituida: {code} {kind} {:?}",
        String::from_utf8_lossy(&path)
    );
    println!("sin clave: {}", get(root, "no", "texto", ANY, None).0);
    for room in [None, Some(64), Some(5), Some(4), Some(0)] {
        println!(
            "con A en {room:?}: {:x?}",
            get_narrow(key, "sin nulo", TEXT, room)
        );
        println!("  {:x?}", get_narrow(key, "lista corta", LIST, room));
    }
    let mut buffer = [0xEE; 8];
    // SAFETY: the pointers are valid during the call.
    let code = unsafe {
        let (name, flags) = (wide("lista"), 0x2000_0000 | LIST);
        RegGetValueW(
            key,
            null(),
            name.as_ptr(),
            flags,
            null_mut(),
            buffer.as_mut_ptr(),
            &mut 8,
        )
    };
    println!("ceros si falla: {code} {buffer:?}");
    close(key);
}

fn lists(root: u64) {
    println!("-- enumerar");
    let (_, key, _) = create(root, "lista", 0, ALL_ACCESS);
    for name in ["zeta", "Alfa", "beta", "_x", "ñu", "a1", "A0"] {
        close(create(key, name, 0, READ).1);
    }
    set(key, "valor", SZ, &stored("hola"));
    println!("{:?}", children(key));
    println!("información: {:?}", information(key));
    for room in [0, 4, 5] {
        let (mut name, mut size) = ([0x2E_u16; 6], room);
        let (mut narrow, mut narrow_size) = ([0x2E_u8; 6], room);
        let nothing = null_mut();
        // SAFETY: the pointers are valid during the call.
        let codes = unsafe {
            let (name, narrow) = (name.as_mut_ptr(), narrow.as_mut_ptr());
            let (none, never) = (null_mut(), null_mut());
            (
                RegEnumKeyExW(key, 2, name, &mut size, nothing, none, nothing, never),
                RegEnumKeyExA(
                    key,
                    2,
                    narrow,
                    &mut narrow_size,
                    nothing,
                    null_mut(),
                    nothing,
                    never,
                ),
            )
        };
        println!("clave en {room}: {codes:?} {size} {narrow_size}");
        if codes == (0, 0) {
            println!("  {name:?} {narrow:?}");
        }
    }
    for (room, data_room) in [(5, 64), (5, 0), (6, 10), (6, 4)] {
        let (mut name, mut size, mut kind) = ([0_u16; 6], room, 99);
        let (mut data, mut data_size) = ([0_u8; 64], data_room);
        // SAFETY: the pointers are valid during the call.
        let code = unsafe {
            let (name, data) = (name.as_mut_ptr(), data.as_mut_ptr());
            let (size, kind, data_size) = (&mut size, &mut kind, &mut data_size);
            RegEnumValueW(key, 0, name, size, null_mut(), kind, data, data_size)
        };
        println!("valor en {room} y {data_room}: {code} {size} {kind} {data_size} {name:?}");
        if code == 0 {
            println!("  {:?}", &data[..10]);
        }
    }
    let (mut name, mut size, mut data) = ([0; 6], 6, [0; 5]);
    let (mut kind, mut data_size) = (0, 5);
    // SAFETY: the pointers are valid during the call.
    let code = unsafe {
        let (name, data) = (name.as_mut_ptr(), data.as_mut_ptr());
        RegEnumValueA(
            key,
            0,
            name,
            &mut size,
            null_mut(),
            &mut kind,
            data,
            &mut data_size,
        )
    };
    println!("valor con A: {code} {size} {kind} {data_size} {name:?} {data:?}");
    for room in [3, 6] {
        let (mut class, mut size) = ([0; 8], room);
        let none = null_mut();
        // SAFETY: the pointers are valid during the call.
        let code = unsafe {
            let class = class.as_mut_ptr();
            RegQueryInfoKeyW(
                key,
                class,
                &mut size,
                none,
                none,
                none,
                none,
                none,
                none,
                none,
                none,
                null_mut(),
            )
        };
        println!(
            "clase en {room}: {code} {size} {:?}",
            String::from_utf16_lossy(&class)
        );
    }
    close(key);
}

/// What a key allows depending on the permissions it is opened with.
fn access(root: u64) {
    println!("-- permisos");
    const GENERIC_READ: u32 = 0x8000_0000;
    const MAXIMUM: u32 = 0x0200_0000;
    for wanted in [1, 2, 4, 8, 0x10, READ, WRITE, GENERIC_READ, MAXIMUM] {
        let (code, key) = open(root, "lista", wanted);
        let text = stored("hola");
        println!(
            "{wanted:#x}: {code} leer {} escribir {} claves {} valores {} borrar {} crear {}",
            query(key, "valor", None).0,
            set(key, "valor", SZ, &text),
            children(key).1,
            values(key).1,
            delete_value(key, "nada"),
            create(key, "zeta", 0, READ).0,
        );
        // SAFETY: the pointers are valid during the call.
        let codes = unsafe {
            let (name, path) = (wide("valor"), wide("zeta"));
            let (name, path, data) = (name.as_ptr(), path.as_ptr(), text.as_ptr());
            (
                RegSetKeyValueW(key, null(), name, SZ, data, 10),
                RegSetKeyValueW(key, path, name, SZ, data, 10),
                RegFlushKey(key),
            )
        };
        println!("  {codes:?} {}", get(key, "zeta", "valor", 0xFFFF, None).0);
        close(key);
    }
}

fn deletion(root: u64) {
    println!("-- borrar");
    println!("con otras dentro: {}", delete_key(root, "a\\b"));
    println!(
        "no está: {} {}",
        delete_key(root, "no"),
        delete_tree(root, "no")
    );
    // SAFETY: the pointers are valid, or null on purpose.
    unsafe {
        println!("sin ruta: {}", RegDeleteKeyW(root, null()));
        let path = wide("a\\b\\c");
        println!(
            "reservado: {}",
            RegDeleteKeyExW(root, path.as_ptr(), 0x100, 1)
        );
        println!("una: {}", RegDeleteKeyExW(root, path.as_ptr(), 0x100, 0));
    }
    let (_, key) = open(root, "a\\b", ALL_ACCESS);
    let (_, other) = open(root, "a\\b", ALL_ACCESS);
    println!("ella misma: {}", delete_key(key, ""));
    println!(
        "borrada: {} {} {} {} {} {} {}",
        query(other, "x", None).0,
        set(other, "x", SZ, &[]),
        create(other, "x", 0, READ).0,
        open(other, "x", READ).0,
        children(other).1,
        delete_value(other, "x"),
        delete_tree(other, ""),
    );
    // Another one with the same name is not the same one.
    let (_, new, disposition) = create(root, "a\\b", 0, ALL_ACCESS);
    println!(
        "de nuevo: {disposition} {} {}",
        values(new).1,
        values(other).1
    );
    println!("cerrar: {} {} {}", close(new), close(other), close(other));
    close(key);

    let (_, key) = open(root, "lista", ALL_ACCESS);
    println!(
        "vaciar: {} {:?} {:?}",
        delete_tree(key, ""),
        children(key),
        values(key)
    );
    println!("con todo: {} {}", delete_tree(root, "lista"), values(key).1);
    close(key);

    println!("-- volátiles");
    let (code, key, _) = create(root, "volátil", VOLATILE, ALL_ACCESS);
    println!(
        "{code} {} {}",
        create(key, "x", 0, READ).0,
        create(key, "x", VOLATILE, READ).0
    );
    println!("opción desconocida: {}", create(root, "x", 0x40, READ).0);
    close(key);
}

/// Date of the last change of a key.
fn modified(key: u64) -> i64 {
    let (mut time, no) = (0, null_mut());
    // SAFETY: the pointer is valid during the call, and the others are of no interest.
    unsafe {
        let skipped = null_mut();
        RegQueryInfoKeyW(key, skipped, no, no, no, no, no, no, no, no, no, &mut time)
    };
    time
}

/// Writing what is already there does not change the date of the key.
fn rewritten(root: u64) {
    println!("-- lo mismo otra vez");
    let (_, key, _) = create(root, "fecha", 0, ALL_ACCESS);
    let change = |kind, data: &[u8]| {
        let before = modified(key);
        thread::sleep(Duration::from_millis(50));
        let code = set(key, "x", kind, data);
        println!("{code} {}", modified(key) != before);
    };
    change(DWORD, &[1, 0, 0, 0]);
    change(DWORD, &[1, 0, 0, 0]);
    change(BINARY, &[1, 0, 0, 0]);
    change(BINARY, &[2, 0, 0, 0]);
    close(key);
}

fn renaming(root: u64) {
    println!("-- renombrar");
    let (_, inside, _) = create(root, r"cambios\uno\dentro", 0, ALL_ACCESS);
    set(inside, "x", SZ, &stored("dentro"));
    close(inside);
    let (_, key) = open(root, "cambios", ALL_ACCESS);
    close(create(key, "dos", 0, READ).1);
    let (_, one) = open(key, "uno", ALL_ACCESS);
    set(one, "y", SZ, &stored("uno"));
    // SAFETY: the texts end in a null.
    let rename = |key, path: &str, name: &str| unsafe {
        RegRenameKey(key, wide(path).as_ptr(), wide(name).as_ptr())
    };
    let before = (modified(key), modified(one));
    thread::sleep(Duration::from_millis(50));
    println!(
        "uno a tres: {} {:?}",
        rename(key, "uno", "tres"),
        children(key)
    );
    println!(
        "fechas: {} {}",
        modified(key) != before.0,
        modified(one) != before.1
    );
    println!("la abierta sigue: {:?} {:?}", values(one), children(one));
    let (code, inside) = open(key, r"tres\dentro", READ);
    println!("lo de dentro: {code} {:?}", query(inside, "x", Some(64)));
    close(inside);
    for (path, name) in [
        ("tres", "DOS"),
        ("tres", "TRES"),
        ("tres", r"a\b"),
        ("tres", ""),
        ("nada", "x"),
        (r"tres\dentro", "fuera"),
    ] {
        println!("{path:?} a {name:?}: {}", rename(key, path, name));
    }
    // SAFETY: this is how Windows says the key itself is renamed.
    let own = unsafe { RegRenameKey(one, null(), wide("cinco").as_ptr()) };
    println!("ella misma: {own} {:?} {:?}", children(key), children(one));
    println!("larga: {}", rename(key, "dos", &"n".repeat(300)));
    close(one);
    close(key);
}

fn notifications(root: u64) {
    println!("-- avisos");
    const NAMES: u32 = 1;
    const VALUES: u32 = 4;
    const LONG: u32 = 10_000;
    const SHORT: u32 = 200;
    let (_, writer, _) = create(root, "avisos\\hija", 0, ALL_ACCESS);
    close(writer);
    let (_, writer) = open(root, "avisos", ALL_ACCESS);
    let watch = |name: &str, subtree: bool, filter, wait, change: &dyn Fn() -> u32| {
        // SAFETY: no reciben punteros.
        unsafe {
            let (_, key) = open(root, "avisos", READ);
            let event = CreateEventW(0, 1, 0, 0);
            let code = RegNotifyChangeKeyValue(key, subtree as i32, filter, event, 1);
            let before = WaitForSingleObject(event, 0);
            let changed = change();
            let after = WaitForSingleObject(event, wait);
            println!("{name}: {code} {before} {changed} {after}");
            close(key);
            CloseHandle(event);
        }
    };
    let hello = stored("hola");
    watch("un valor", false, VALUES, LONG, &|| {
        set(writer, "x", SZ, &hello)
    });
    watch("el mismo", false, VALUES, SHORT, &|| {
        set(writer, "x", SZ, &hello)
    });
    watch("no se pide", false, NAMES, SHORT, &|| {
        set(writer, "x", SZ, &[])
    });
    watch("una clave", false, NAMES, LONG, &|| {
        create(writer, "nueva", 0, READ).0
    });
    let inside = || {
        let (_, key) = open(writer, "hija", ALL_ACCESS);
        let code = set(key, "x", DWORD, &std::process::id().to_le_bytes());
        delete_value(key, "y");
        close(key);
        code
    };
    watch("más adentro", false, VALUES, SHORT, &inside);
    delete_tree(writer, "hija");
    close(create(writer, "hija", 0, READ).1);
    watch("con lo de dentro", true, VALUES, LONG, &inside);
    let other = || run_self("write");
    watch("otro proceso", false, VALUES, LONG, &other);
    let nothing = &|| 0;
    watch("filtro desconocido", false, 0x100, 0, nothing);
    // SAFETY: no reciben punteros.
    unsafe {
        let (_, key) = open(root, "avisos", READ);
        println!(
            "sin suceso: {}",
            RegNotifyChangeKeyValue(key, 0, VALUES, 0, 1)
        );
        println!(
            "suceso malo: {}",
            RegNotifyChangeKeyValue(key, 0, VALUES, 0x1234, 1)
        );
        let event = CreateEventW(0, 1, 0, 0);
        let ask = || RegNotifyChangeKeyValue(key, 0, VALUES, event, 1);
        println!("dos veces: {} {}", ask(), ask());
        println!("  {}", WaitForSingleObject(event, SHORT));
        println!(
            "al cerrar: {} {}",
            close(key),
            WaitForSingleObject(event, LONG)
        );
        CloseHandle(event);
        // Without an event, the function does not return until another thread changes something.
        let (_, key) = open(root, "avisos", READ);
        let other = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            set(writer, "x", SZ, &stored("adiós"))
        });
        let code = RegNotifyChangeKeyValue(key, 0, VALUES, 0, 0);
        let changed = query(key, "x", None).2;
        println!("esperando: {code} {changed} {:?}", other.join().ok());
        close(key);
        let (_, key) = open(root, "avisos", 1);
        println!(
            "sin permiso: {}",
            RegNotifyChangeKeyValue(key, 0, VALUES, 0, 0)
        );
        close(key);
    }
    close(writer);
}

/// Runs this program in another process and returns the code it ends with.
fn run_self(argument: &str) -> u32 {
    let program = env::current_exe().expect("la ruta del programa");
    let status = Command::new(program).arg(argument).status();
    status.expect("no arranca").code().unwrap_or(-1) as u32
}

fn processes(root: u64) {
    println!("-- otro proceso");
    set(root, "para otro", SZ, &stored("¿lo ves?"));
    println!("lee: {}", run_self("read"));
    println!("lo que ha escrito: {:x?}", query(root, "de otro", Some(64)));
    println!("lo que ha borrado: {}", query(root, "para otro", None).0);
    // Several at once: nothing must be lost.
    let program = env::current_exe().expect("la ruta del programa");
    let writers = ["1", "2", "3"].map(|number| {
        let mut command = Command::new(&program);
        command.args(["many", number]).spawn().expect("no arranca")
    });
    for mut writer in writers {
        println!("escritor: {:?}", writer.wait().expect("no termina").code());
    }
    let (_, key) = open(root, "muchos", READ);
    println!("escritos: {}", values(key).0.len());
    close(key);
}

/// What the processes launched by the test do, which only have what is saved.
fn child(argument: &str) -> u32 {
    let (code, root) = open(CURRENT_USER, ROOT, ALL_ACCESS);
    if code != 0 {
        return code;
    }
    match argument {
        "count" => {
            println!("en el disco: {}", values(root).0.len());
            0
        }
        "read" => {
            println!("  desde el otro: {:x?}", query(root, "para otro", Some(64)));
            delete_value(root, "para otro");
            set(root, "de otro", DWORD, &[1, 2, 3, 4])
        }
        "write" => {
            let (_, key) = open(root, "avisos", WRITE);
            set(key, "de otro", DWORD, &[1, 2, 3, 4])
        }
        number => {
            if let Some(number) = number.strip_prefix("round ") {
                return round(root, number.parse().expect("un número"));
            }
            let (_, key, _) = create(root, "muchos", 0, WRITE);
            let all = (0..40).map(|n| set(key, &format!("{number}-{n}"), SZ, &stored(number)));
            all.max().unwrap_or(0)
        }
    }
}

const ROUNDS: usize = 24;
const PER_ROUND: usize = 120;

/// Another process writes many changes in a row and then this one writes one: it has to catch up
/// with all of them, and they are read from disk in chunks. In each round the chunks end at a
/// different point of the changes.
fn rounds() -> u32 {
    delete_tree(CURRENT_USER, ROOT);
    let (_, root, _) = create(CURRENT_USER, ROOT, 0, ALL_ACCESS);
    for round in 0..ROUNDS {
        let code = run_self(&format!("round {round}"));
        let own = set(root, &format!("propio {round}"), DWORD, &[0; 4]);
        if (code, own) != (0, 0) {
            println!("tanda {round}: {code} {own}");
        }
    }
    println!("en memoria: {}", values(root).0.len());
    // This one reads it all from disk.
    run_self("count");
    close(root);
    delete_tree(CURRENT_USER, ROOT)
}

fn round(root: u64, number: usize) -> u32 {
    let first = set(root, &format!("{number}"), BINARY, &vec![1; number * 4]);
    let others = (1..PER_ROUND).map(|n| set(root, &format!("{number}-{n}"), DWORD, &[0; 4]));
    others.max().unwrap_or(0).max(first)
}

fn compared() -> ExitCode {
    // Leftovers of an interrupted run.
    delete_tree(CURRENT_USER, ROOT);
    let code = run_self("tests");
    println!("limpieza: {}", delete_tree(CURRENT_USER, ROOT));
    println!("queda algo: {}", open(CURRENT_USER, ROOT, READ).0 == 0);
    ExitCode::from(code as u8)
}

fn tests() {
    let (code, root, disposition) = create(CURRENT_USER, ROOT, 0, ALL_ACCESS);
    println!("clave de la prueba: {code} {disposition}");
    keys(root);
    data(root);
    typed_values(root);
    lists(root);
    access(root);
    deletion(root);
    rewritten(root);
    renaming(root);
    notifications(root);
    processes(root);
    println!("cerrar: {}", close(root));
}

// --- Specific to windrost ---

const FILES: [&str; 2] = [
    r"C:\Windows\System32\config\registro.0",
    r"C:\Windows\System32\config\registro.1",
];
const REBOOT: u32 = 2;
const POWER_OFF: u32 = 8;

/// Those of what belongs to the user.
const USER_FILES: [&str; 2] = [
    r"C:\Windows\System32\config\users\1000\registro.0",
    r"C:\Windows\System32\config\users\1000\registro.1",
];

fn current_file() -> &'static str {
    current_of(FILES)
}

/// The file there is. There must be exactly one.
fn current_of(files: [&'static str; 2]) -> &'static str {
    let mut present = files
        .into_iter()
        .filter(|file| fs::exists(file).unwrap_or(false));
    let file = present.next().expect("no hay registro");
    assert!(present.next().is_none(), "sobra un archivo del registro");
    file
}

/// Where the last thing written ends.
fn written(data: &[u8]) -> usize {
    data.iter().rposition(|&b| b != 0).map_or(0, |at| at + 1)
}

fn leave(flags: u32) {
    // SAFETY: it takes no pointers.
    if unsafe { ExitWindowsEx(flags, 0) } == 0 {
        println!("no se puede: {}", io::Error::last_os_error());
    }
    // The notice that the machine is turned off ends the program.
    std::thread::sleep(std::time::Duration::from_secs(60));
    println!("sigue encendido");
}

const AUTHORS: &str = r"Software\mi-os-autoria";
/// Another program, so that there are two: a copy of this one.
const OTHER: &str = r"C:\Pruebas\otro.exe";

/// Shows what the command `autoria` says, without the dates, which change every time, and returns
/// it. Of those that the test itself has made it does not say the year either.
fn show_authors(arguments: &[&str]) -> Vec<String> {
    let output = Command::new("autoria").args(arguments).output();
    let output = output.expect("no hay autoria");
    println!("autoria {arguments:?}: {:?}", output.status.code());
    let text = [output.stdout, output.stderr].concat();
    let mut lines = Vec::new();
    for line in String::from_utf8_lossy(&text).lines() {
        let label = ["creación:", "último cambio:"]
            .into_iter()
            .find(|label| line.trim_start().starts_with(label));
        let rest = label.and_then(|label| line.trim_start().strip_prefix(label));
        let line = match (label, rest.map(str::trim_start)) {
            // "27/12/2026  14:03", and two spaces.
            (Some(label), Some(rest)) if rest.as_bytes().get(2) == Some(&b'/') => {
                let year = match &rest[6..10] {
                    year if year >= "2026" => "now",
                    year => year,
                };
                format!("{label} <{year}> {}", &rest[19..])
            }
            (Some(label), Some(rest)) => format!("{label} {rest}"),
            _ => line.to_owned(),
        };
        println!("| {line}");
        lines.push(line);
    }
    lines
}

/// The programs that created and changed what `authors` did.
fn right_authors() -> bool {
    let lines = show_authors(&["HKCU/Software/mi-os-autoria", "/s"]);
    let programs = |name: &str| {
        let at = lines.iter().position(|line| line.trim() == name)?;
        let program = |line: &String| {
            line.split(['\\', ' '])
                .find(|w| w.ends_with(".exe"))
                .map(str::to_owned)
        };
        Some((program(&lines[at + 1])?, program(&lines[at + 2])?))
    };
    let (own, other) = ("registro.exe", "otro.exe");
    [
        ("intacto", own, own),
        ("cambiado", own, other),
        ("reescrito", own, own),
        ("(predeterminado)", own, own),
        (r"HKEY_CURRENT_USER\Software\mi-os-autoria", own, other),
        (
            r"HKEY_CURRENT_USER\Software\mi-os-autoria\suya",
            other,
            other,
        ),
        (
            // As on Windows 11, to rename it is not to change it.
            r"HKEY_CURRENT_USER\Software\mi-os-autoria\nueva",
            own,
            own,
        ),
        ("suyo", own, own),
    ]
    .into_iter()
    .all(|(name, created, changed)| {
        programs(name).is_some_and(|(a, b)| (&a[..], &b[..]) == (created, changed))
    })
}

/// A registry from before it was recorded whose each thing is.
fn old_store() -> io::Result<()> {
    fn text(target: &mut Vec<u8>, text: &str) {
        let units: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        target.extend((units.len() as u32).to_le_bytes());
        target.extend(units);
    }
    let sum = |start: u64, data: &[u8]| {
        data.iter().fold(start, |sum, &byte| {
            (sum ^ byte as u64).wrapping_mul(0x0100_0000_01B3)
        })
    };
    const SOFTWARE: u64 = 5;
    const NEW: u64 = 16;
    /// July 1, 2024.
    const DATE: u64 = 133_642_656_000_000_000;
    let mut body = vec![2];
    body.extend([NEW, SOFTWARE].map(u64::to_le_bytes).concat());
    body.push(0);
    body.extend(DATE.to_le_bytes());
    text(&mut body, "Antigua");
    text(&mut body, "");
    body.push(4);
    body.extend(NEW.to_le_bytes());
    body.extend(SZ.to_le_bytes());
    text(&mut body, "x");
    text(&mut body, "hola\0");

    let mut file = b"mi-os registro 1".to_vec();
    file.extend(1_u64.to_le_bytes());
    let check = sum(0xCBF2_9CE4_8422_2325, &file);
    file.extend(check.to_le_bytes());
    let size = (body.len() as u32).to_le_bytes();
    let check = sum(sum(check, &size), &body);
    file.extend(size);
    file.extend(check.to_le_bytes());
    file.extend(body);
    file.resize(64 << 10, 0);
    fs::create_dir_all(r"C:\Windows\System32\config")?;
    fs::write(FILES[0], file)?;
    println!("registro antiguo: {}", run_self("old"));
    // This process has not got to read it.
    fs::remove_file(current_file())
}

/// The process that reads it and changes it.
fn upgrade() -> u32 {
    let version = || fs::read(current_file()).map(|data| data[15] as char).ok();
    show_authors(&["HKCU/Software/Antigua"]);
    println!("versión: {:?}", version());
    let (_, key) = open(CURRENT_USER, r"Software\Antigua", ALL_ACCESS);
    let code = set(key, "nuevo", DWORD, &[1, 0, 0, 0]);
    println!("versión: {:?} {:?}", version(), query(key, "x", Some(64)));
    show_authors(&[r"HKCU\Software\Antigua"]);
    code
}

/// Keys and values of two programs.
fn authors() -> io::Result<()> {
    let (_, key, _) = create(CURRENT_USER, AUTHORS, 0, ALL_ACCESS);
    for name in ["intacto", "cambiado", "reescrito", ""] {
        set(key, name, SZ, &stored("hola"));
    }
    let (_, old, _) = create(key, "vieja", 0, ALL_ACCESS);
    set(old, "suyo", SZ, &stored("hola"));
    close(old);
    close(key);
    fs::copy(env::current_exe()?, OTHER)?;
    let status = Command::new(OTHER).arg("other author").status()?;
    println!("otro autor: {:?}", status.code());
    println!("autores al escribir: {}", right_authors());
    show_authors(&["HKCU/Software/mi-os-autoria", "/v", "cambiado"]);
    show_authors(&["HKCU/Software/mi-os-autoria", "/ve"]);
    show_authors(&["HKCU/Software/mi-os-autoria", "/v", "nada"]);
    show_authors(&["HKCU/Software/no-existe"]);
    show_authors(&["Software"]);
    show_authors(&[r"HKLM\SYSTEM\CurrentControlSet\Control\Keyboard Layouts\0000040A"]);
    Ok(())
}

fn other_author() -> u32 {
    let (_, key) = open(CURRENT_USER, AUTHORS, ALL_ACCESS);
    set(key, "reescrito", SZ, &stored("hola"));
    set(key, "cambiado", SZ, &stored("adiós"));
    close(create(key, "suya", 0, READ).1);
    // Renaming preserves who created the key and what it has inside. SAFETY: the texts end in a
    // null.
    let code = unsafe { RegRenameKey(key, wide("vieja").as_ptr(), wide("nueva").as_ptr()) };
    close(key);
    code
}

/// The keys of the other places, which are not touched on Windows.
fn other_roots() {
    println!(
        "vacías: {:?} {:?}",
        children(LOCAL_MACHINE),
        children(CLASSES_ROOT)
    );
    let (code, key, _) = create(LOCAL_MACHINE, r"Software\Prueba", 0, ALL_ACCESS);
    println!(
        "del equipo: {code} {}",
        set(key, "x", SZ, &stored("equipo"))
    );
    close(key);
    let user = children(USERS).0.concat();
    let (code, key) = open(USERS, &format!(r"{user}\Software"), READ);
    println!("por HKEY_USERS: {code} {:?}", children(key));
    close(key);

    let text = |key, path| {
        let (code, _, _, data) = get(key, path, "", 2, Some(64));
        let text: Vec<u8> = data.into_iter().step_by(2).collect();
        (
            code,
            String::from_utf8_lossy(&text)
                .trim_end_matches('\0')
                .to_owned(),
        )
    };
    let put = |key, path, value: &str| {
        let (_, key, _) = create(key, path, 0, ALL_ACCESS);
        let code = set(key, "", SZ, &stored(value));
        close(key);
        code
    };
    println!("clases: {}", put(CLASSES_ROOT, ".abc", "de todos"));
    println!("  {:?}", text(LOCAL_MACHINE, r"Software\Classes\.abc"));
    put(CURRENT_USER, r"Software\Classes\.abc", "del usuario");
    put(CURRENT_USER, r"Software\Classes\.xyz", "otra");
    println!(
        "  {:?} {:?}",
        text(CLASSES_ROOT, ".ABC"),
        children(CLASSES_ROOT)
    );
    println!(
        "  {} {:?}",
        delete_key(CLASSES_ROOT, ".abc"),
        text(CLASSES_ROOT, ".abc")
    );
    println!(
        "fijas: {} {}",
        delete_tree(CURRENT_USER, "Software"),
        delete_key(USERS, &user)
    );
    views();
}

/// The 32-bit view. On Windows, creating keys there requires being an administrator.
fn views() {
    const VIEW_64: u32 = 0x100;
    const VIEW_32: u32 = 0x200;
    const BOTH: u32 = VIEW_64 | VIEW_32;
    let exists = |start, path: &str, view| {
        let (code, key) = open(start, path, READ | view);
        close(key);
        code
    };
    let normal = r"Software\Vistas\dentro";
    let apart = r"Software\WOW6432Node\Vistas\dentro";
    let (code, key, _) = create(LOCAL_MACHINE, normal, 0, ALL_ACCESS | VIEW_32);
    assert_eq!((code, set(key, "x", SZ, &stored("32"))), (0, 0));
    close(key);
    for (path, view, expected) in [
        (normal, 0, 2),
        (normal, VIEW_64, 2),
        (normal, VIEW_32, 0),
        (normal, BOTH, 87),
        (apart, 0, 0),
        (apart, VIEW_64, 0),
        (apart, VIEW_32, 0),
        (r"Software\Classes", VIEW_32, 0),
        (r"System\CurrentControlSet", VIEW_32, 0),
    ] {
        assert_eq!(
            exists(LOCAL_MACHINE, path, view),
            expected,
            "{path} {view:#x}"
        );
    }
    // From a key of the other view, and from one of this view.
    let (_, key, _) = create(LOCAL_MACHINE, r"Software\Vistas", 0, ALL_ACCESS);
    assert_eq!([0, VIEW_32].map(|view| exists(key, "dentro", view)), [2, 0]);
    close(key);
    let (_, key) = open(LOCAL_MACHINE, "Software", READ | VIEW_32);
    assert_eq!(
        [0, VIEW_64].map(|view| exists(key, r"Vistas\dentro", view)),
        [0, 0]
    );
    close(key);
    // The value, with the flags of `RegGetValue`, and deleting it.
    let read = |view: u32| get(LOCAL_MACHINE, normal, "x", 2 | view << 8, None).0;
    assert_eq!([0, VIEW_64, VIEW_32].map(read), [2, 2, 0]);
    let path = wide(normal);
    // SAFETY: the text ends in a null and lives until the end.
    let delete = |view| unsafe { RegDeleteKeyExW(LOCAL_MACHINE, path.as_ptr(), view, 0) };
    assert_eq!([VIEW_64, VIEW_32].map(delete), [2, 0]);
    assert_eq!(exists(LOCAL_MACHINE, apart, 0), 2);
    // What belongs to the user is the same in both.
    let (_, key, _) = create(CURRENT_USER, r"Software\Vistas", 0, ALL_ACCESS | VIEW_32);
    close(key);
    assert_eq!(exists(CURRENT_USER, r"Software\Vistas", VIEW_64), 0);
    for start in [LOCAL_MACHINE, CURRENT_USER] {
        assert_eq!(delete_tree(start, r"Software\Vistas"), 0);
    }
    assert_eq!(
        delete_tree(LOCAL_MACHINE, r"Software\WOW6432Node\Vistas"),
        0
    );
    println!("vistas: bien");
}

/// Forcibly terminates other processes while they write. What they had written must be there,
/// without gaps, and the registry cannot be left locked.
fn killed_writers(root: u64) -> io::Result<()> {
    let program = env::current_exe()?;
    for number in 0..8_u64 {
        let mut writer = Command::new(&program)
            .args(["many", &number.to_string()])
            .spawn()?;
        thread::sleep(Duration::from_millis(40 + 13 * number));
        writer.kill()?;
        writer.wait()?;
    }
    let (_, key) = open(root, "muchos", READ);
    let names: HashSet<String> = values(key).0.into_iter().map(|value| value.0).collect();
    close(key);
    let whole = (0..8).all(|number| {
        let count = (0..40).filter(|n| names.contains(&format!("{number}-{n}")));
        count.enumerate().all(|(index, n)| index == n)
    });
    println!("interrumpidos: {} de 320, sin huecos: {whole}", names.len());
    println!("se puede seguir: {}", delete_tree(root, "muchos"));
    Ok(())
}

fn reboot_test() -> io::Result<()> {
    let (code, root) = open(CURRENT_USER, ROOT, ALL_ACCESS);
    if code != 0 {
        println!(
            "sin archivos: {}",
            !FILES.iter().any(|f| fs::exists(f).unwrap_or(true))
        );
        old_store()?;
        other_roots();
        authors()?;
        let (_, root, _) = create(CURRENT_USER, ROOT, 0, ALL_ACCESS);
        // Enough to make it change file several times.
        let (mut files, start) = (HashSet::new(), Instant::now());
        for number in 0..400_u32 {
            let data = vec![number as u8; 1000];
            assert_eq!(set(root, &format!("v{}", number % 20), BINARY, &data), 0);
            if number % 10 == 0 {
                files.insert(current_of(USER_FILES));
            }
        }
        println!("400 escrituras: {} ms", start.elapsed().as_millis());
        let start = Instant::now();
        for _ in 0..400 {
            query(root, "v1", None);
        }
        println!("400 lecturas: {} ms", start.elapsed().as_millis());
        println!("archivos usados: {}", files.len());
        println!(
            "tamaño contenido: {}",
            fs::metadata(current_of(USER_FILES))?.len() < 256 << 10
        );
        killed_writers(root)?;
        close(create(root, "volátil", VOLATILE, READ).1);
        println!("lista: {:?}", children(root));
        println!(
            "último: {}",
            set(root, "último", SZ, &stored("antes de reiniciar"))
        );
        leave(REBOOT);
    } else if query(root, "segundo", None).0 != 0 {
        println!(
            "tras reiniciar: {:?} {}",
            children(root),
            values(root).0.len()
        );
        let whole = (0..20).all(|number| {
            let (code, _, size, _) = query(root, &format!("v{number}"), None);
            (code, size) == (0, 1000)
        });
        println!("está todo: {whole} {:?}", query(root, "último", None));
        // They have gone through several copies of the registry.
        println!("autores tras reiniciar: {}", right_authors());
        delete_tree(CURRENT_USER, AUTHORS);
        println!(
            "equipo: {:?}",
            open(LOCAL_MACHINE, r"Software\Prueba", READ).0
        );

        set(root, "segundo", DWORD, &[2, 0, 0, 0]);
        // As if the power went out while writing the next thing: the end is missing.
        let file = current_of(USER_FILES);
        let before = fs::read(file)?;
        set(root, "cortado", SZ, &stored("esto no llega al disco"));
        let mut data = fs::read(file)?;
        let end = written(&data);
        println!("ha crecido: {}", end > written(&before));
        data[end - 8..end].fill(0);
        fs::write(file, &data)?;
        // And as if it went out while changing file: the new one is half done.
        let other = USER_FILES[(file == USER_FILES[0]) as usize];
        data[16..24].copy_from_slice(&u64::MAX.to_le_bytes());
        fs::write(other, &data[..written(&before) / 2])?;
        println!("otro proceso: {}", run_self("after the cut"));
        leave(REBOOT);
    } else {
        println!("tercera vez: {:?}", query(root, "tras el corte", None));
        println!("cortado: {}", query(root, "cortado", None).0);
        println!(
            "sigue: {} {}",
            values(root).0.len(),
            query(root, "último", None).0
        );
        println!("limpieza: {}", delete_tree(CURRENT_USER, ROOT));
        println!("[ok] registro");
        leave(POWER_OFF);
    }
    Ok(())
}

/// A new process, which does not have in memory what has been damaged on disk.
fn after_cut() -> u32 {
    let (_, root) = open(CURRENT_USER, ROOT, ALL_ACCESS);
    println!("  segundo: {:x?}", query(root, "segundo", Some(4)));
    println!("  cortado: {}", query(root, "cortado", None).0);
    println!("  último: {:?}", query(root, "último", None));
    set(root, "tras el corte", SZ, &stored("se puede seguir"))
}

/// What version `number` of the value of `power_cuts` contains.
fn version(number: u64) -> Vec<u8> {
    let mut data = number.to_le_bytes().to_vec();
    data.extend((0..3000 + number * 7 % 1000).map(|at| (at * 31 + number) as u8));
    data
}

/// A value of any size. `None` if it does not exist.
fn whole_value(key: u64, name: &str) -> Option<Vec<u8>> {
    let (code, _, mut size, _) = query(key, name, None);
    if code != 0 {
        return None;
    }
    let (name, mut data) = (wide(name), vec![0; size as usize]);
    // SAFETY: the pointers are valid during the call, and the size is that of the buffer.
    let code = unsafe {
        let (name, data, nothing) = (name.as_ptr(), data.as_mut_ptr(), null_mut());
        RegQueryValueExW(key, name, nothing, null_mut(), data, &mut size)
    };
    assert_eq!(code, 0);
    Some(data)
}

/// Changes a value without stopping, and the registry file every few times. On powering back on,
/// the value has to be whole and not older than the last one secured.
fn power_cuts() -> ! {
    let (code, root, _) = create(CURRENT_USER, ROOT, 0, ALL_ACCESS);
    assert_eq!(code, 0);
    let mut number = match whole_value(root, "valor") {
        Some(data) => {
            let number = u64::from_le_bytes(data[..8].try_into().unwrap());
            assert!(data == version(number), "versión {number} a medias");
            number
        }
        None => 0,
    };
    println!("recuperada: {number}.");
    loop {
        number += 1;
        assert_eq!(set(root, "valor", BINARY, &version(number)), 0);
        if number.is_multiple_of(5) {
            // SAFETY: no recibe punteros.
            assert_eq!(unsafe { RegFlushKey(root) }, 0);
            println!("asegurada: {number}.");
        }
    }
}

const EDITED: &str = r"Software\mi-os-regedit";

/// Prepares some keys, opens the registry editor with them and, when it is closed, shows what it
/// has done. What is pressed is decided by `xtask`.
fn editor() -> io::Result<()> {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            window: usize,
            action: *const u16,
            file: *const u16,
            arguments: *const u16,
            folder: *const u16,
            show: i32,
        ) -> usize;
    }
    const EDITOR: &str = r"C:\Windows\regedit.exe";
    const FILE: &str = r"C:\Pruebas\editado.reg";
    let (_, key, _) = create(CURRENT_USER, EDITED, 0, ALL_ACCESS);
    set(key, "", SZ, &stored("el de siempre"));
    set(key, "Texto", SZ, &stored("hola"));
    set(key, "Número", 4, &42u32.to_le_bytes());
    set(key, "Bytes", 3, &[0, 1, 2, 0xFF]);
    set(key, "Varios", 7, &stored("uno\0dos\0"));
    for name in ["Alfa", r"Beta\Dentro", "Gamma"] {
        let (_, child, _) = create(key, name, 0, ALL_ACCESS);
        set(child, "valor", SZ, &stored("aguja"));
        close(child);
    }
    close(key);
    let settings = r"Software\Microsoft\Windows\CurrentVersion\Applets\Regedit";
    let (_, key, _) = create(CURRENT_USER, settings, 0, ALL_ACCESS);
    let last = format!(r"HKEY_CURRENT_USER\{EDITED}");
    set(key, "LastKey", SZ, &stored(&last));
    close(key);
    let mut editor = Command::new(EDITOR).spawn()?;
    // SAFETY: the name ends in a null.
    while unsafe { FindWindowW(wide("RegEdit_RegEdit").as_ptr(), null()) } == 0 {
        if let Some(status) = editor.try_wait()? {
            println!("el editor se ha cerrado: {status}");
            return Ok(());
        }
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(500));
    println!("editor abierto");
    println!("editor cerrado: {}", editor.wait()?);
    let run = |arguments: &[&str]| -> io::Result<()> {
        let status = Command::new(EDITOR).args(arguments).status()?;
        println!("regedit {arguments:?}: {status}");
        Ok(())
    };
    run(&["/s", "/e", FILE, &last])?;
    // It is in UTF-16.
    let units: Vec<u16> = fs::read(FILE)?
        .chunks(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    print!("{}", String::from_utf16_lossy(&units[1..]));
    show_authors(&[&last, "/s"]);
    // It is deleted and put back with the file.
    let (_, key) = open(CURRENT_USER, "Software", ALL_ACCESS);
    // SAFETY: the name ends in a null.
    let deleted = unsafe { RegDeleteTreeW(key, wide("mi-os-regedit").as_ptr()) };
    println!("borrada: {deleted}");
    run(&["/s", FILE])?;
    let (_, edited) = open(key, "mi-os-regedit", READ);
    let all = children(edited);
    println!("de vuelta: {all:?} {:?}", values(edited));
    close(edited);
    // And again, opening the file as an explorer does: now it asks. SAFETY: the texts end in a
    // null.
    let opened = unsafe {
        RegDeleteTreeW(key, wide("mi-os-regedit").as_ptr());
        ShellExecuteW(0, null(), wide(FILE).as_ptr(), null(), null(), 1)
    };
    println!("abierto: {}", opened > 32);
    let title = wide("Editor del Registro");
    // SAFETY: the title ends in a null.
    let is_asking = || unsafe { FindWindowW(null(), title.as_ptr()) } != 0;
    let start = Instant::now();
    while !is_asking() && start.elapsed() < Duration::from_secs(10) {
        thread::sleep(Duration::from_millis(20));
    }
    thread::sleep(Duration::from_millis(300));
    println!("pregunta: {}", is_asking());
    let mut found = Vec::new();
    // They appear one by one.
    while found.len() < all.0.len() && start.elapsed() < Duration::from_secs(20) {
        let (_, edited) = open(key, "mi-os-regedit", READ);
        found = children(edited).0;
        close(edited);
        thread::sleep(Duration::from_millis(50));
    }
    println!("importado: {found:?}");
    close(key);
    Ok(())
}

fn main() -> ExitCode {
    // Before anything else: the Windows registry is not touched, not even to read it.
    if !is_mios() {
        eprintln!("Esta prueba solo se puede hacer en windrost.");
        return ExitCode::from(2);
    }
    let arguments: Vec<String> = env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let code = match arguments[..] {
        [] => return compared(),
        ["tests"] => {
            tests();
            0
        }
        ["rounds"] => rounds(),
        // Changes system files and shuts down.
        ["reboot"] => {
            reboot_test().expect("no se puede usar el disco");
            0
        }
        ["cut"] => power_cuts(),
        ["after the cut"] => after_cut(),
        ["old"] => upgrade(),
        ["other author"] => other_author(),
        ["regedit"] => {
            editor().expect("no se puede probar el editor");
            0
        }
        ["read" | "write" | "count"] => child(arguments[0]),
        ["many", number] => child(number),
        [number] if number.starts_with("round ") => child(number),
        _ => 2,
    };
    ExitCode::from(code as u8)
}

/// Looks at a file that Windows does not have, and not at the registry.
fn is_mios() -> bool {
    cfg!(windows) && fs::exists(r"C:\Windows\System32\zonas.txt").unwrap_or(false)
}
