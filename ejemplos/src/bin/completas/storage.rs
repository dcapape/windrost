//! Los documentos compuestos (`IStorage`) de `ole32`, en un archivo y en la memoria.

use crate::{Hex, hex, method, read, release, wide};
use std::mem::transmute;
use std::ptr::{null, null_mut};

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CoTaskMemFree(block: *mut u8);
    fn CreateILockBytesOnHGlobal(block: u64, delete: i32, target: *mut u64) -> i32;
    fn StgCreateDocfile(name: *const u16, mode: u32, reserved: u32, target: *mut u64) -> i32;
    fn StgCreateDocfileOnILockBytes(bytes: u64, mode: u32, _: u32, target: *mut u64) -> i32;
    fn StgIsStorageFile(name: *const u16) -> i32;
    fn StgOpenStorage(
        name: *const u16,
        priority: u64,
        mode: u32,
        exclude: u64,
        reserved: u32,
        target: *mut u64,
    ) -> i32;
    fn StgOpenStorageOnILockBytes(
        bytes: u64,
        priority: u64,
        mode: u32,
        exclude: u64,
        reserved: u32,
        target: *mut u64,
    ) -> i32;
    fn ReadClassStg(storage: u64, class: *mut [u8; 16]) -> i32;
    fn WriteClassStg(storage: u64, class: *const [u8; 16]) -> i32;
}

/// `STATSTG`.
#[repr(C)]
#[derive(Clone, Copy)]
struct About {
    name: *const u16,
    kind: u32,
    size: u64,
    times: [u64; 3],
    mode: u32,
    locks: u32,
    class: [u8; 16],
    state: u32,
    reserved: u32,
}

const EMPTY: About = About {
    name: null(),
    kind: 0,
    size: 0,
    times: [0; 3],
    mode: 0,
    locks: 0,
    class: [0; 16],
    state: 0,
    reserved: 0,
};

const READ: u32 = 0x10;
const CHANGE: u32 = 0x12;
const CREATE: u32 = 0x1000;
const TRANSACTED: u32 = 0x1_0000;

/// Hace o abre algo de una carpeta. El sitio en la tabla dice qué.
#[derive(Clone, Copy)]
enum How {
    CreateStream = 3,
    OpenStream = 4,
    CreateStorage = 5,
    OpenStorage = 6,
}

unsafe fn get(storage: u64, how: How, name: &str, mode: u32) -> Result<u64, Hex> {
    unsafe {
        let mut made = 0;
        let name = wide(name);
        let slot = method(storage, how as usize);
        let status = match how {
            How::OpenStorage => {
                let open: extern "system" fn(u64, *const u16, u64, u32, u64, u32, *mut u64) -> i32 =
                    transmute(slot);
                open(storage, name.as_ptr(), 0, mode, 0, 0, &mut made)
            }
            How::OpenStream => {
                let open: extern "system" fn(u64, *const u16, u64, u32, u32, *mut u64) -> i32 =
                    transmute(slot);
                open(storage, name.as_ptr(), 0, mode, 0, &mut made)
            }
            _ => {
                let create: extern "system" fn(u64, *const u16, u32, u32, u32, *mut u64) -> i32 =
                    transmute(slot);
                create(storage, name.as_ptr(), mode, 0, 0, &mut made)
            }
        };
        match status {
            0 => Ok(made),
            status => Err(Hex(status)),
        }
    }
}

unsafe fn put(stream: u64, data: &[u8]) -> (Hex, u32) {
    unsafe {
        let mut done = 0;
        let write: extern "system" fn(u64, *const u8, u32, *mut u32) -> i32 =
            transmute(method(stream, 4));
        let status = write(stream, data.as_ptr(), data.len() as u32, &mut done);
        (Hex(status), done)
    }
}

unsafe fn take(stream: u64, room: usize) -> (Hex, Vec<u8>) {
    unsafe {
        let (mut data, mut done) = (vec![0; room], 0);
        let read: extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32 =
            transmute(method(stream, 3));
        let status = read(stream, data.as_mut_ptr(), room as u32, &mut done);
        data.truncate(done as usize);
        (Hex(status), data)
    }
}

unsafe fn seek(stream: u64, distance: i64, from: u32) -> (Hex, u64) {
    unsafe {
        let mut at = 0;
        let seek: extern "system" fn(u64, i64, u32, *mut u64) -> i32 = transmute(method(stream, 5));
        let status = seek(stream, distance, from, &mut at);
        (Hex(status), at)
    }
}

/// Lo que hay en una carpeta, con lo de dentro.
unsafe fn list(storage: u64, depth: usize) {
    unsafe {
        let mut entries = 0;
        let enumerate: extern "system" fn(u64, u32, u64, u32, *mut u64) -> i32 =
            transmute(method(storage, 11));
        if enumerate(storage, 0, 0, 0, &mut entries) != 0 {
            println!("no se puede ver");
            return;
        }
        let next: extern "system" fn(u64, u32, *mut About, *mut u32) -> i32 =
            transmute(method(entries, 3));
        let mut found = Vec::new();
        let mut about = EMPTY;
        while next(entries, 1, &mut about, null_mut()) == 0 {
            found.push((read(about.name), about.kind, about.size, about.state));
            CoTaskMemFree(about.name.cast_mut().cast());
        }
        release(entries);
        found.sort();
        for (name, kind, size, state) in found {
            println!("{:1$}{name:?} {kind} {size} {state:#x}", "", depth * 2);
            if kind == 1 {
                match get(storage, How::OpenStorage, &name, READ) {
                    Ok(child) => {
                        list(child, depth + 1);
                        release(child);
                    }
                    Err(status) => println!("{:1$}{status:?}", "", depth * 2 + 2),
                }
            }
        }
    }
}

/// Los métodos que solo llevan un nombre, o ninguno.
unsafe fn act(storage: u64, slot: usize, name: *const u16) -> Hex {
    unsafe {
        let act: extern "system" fn(u64, *const u16) -> i32 = transmute(method(storage, slot));
        Hex(act(storage, name))
    }
}

const COMMIT: usize = 9;
const REVERT: usize = 10;
const DESTROY: usize = 12;

unsafe fn fill(root: u64) {
    unsafe {
        let stream = get(root, How::CreateStream, "Uno", CHANGE).unwrap();
        println!("escrito: {:?}", put(stream, b"hola, documento"));
        println!("al principio: {:?}", seek(stream, 0, 0));
        let (status, data) = take(stream, 4);
        println!("leído: {status:?} {}", String::from_utf8_lossy(&data));
        println!("al final: {:?}", seek(stream, -9, 2));
        let (status, data) = take(stream, 100);
        println!("leído: {status:?} {}", String::from_utf8_lossy(&data));
        println!("más allá: {:?}", seek(stream, 5, 2));
        println!("con hueco: {:?}", put(stream, b"!"));
        println!("antes del principio: {:?}", seek(stream, -100, 0).0);
        let twin = get(root, How::OpenStream, "Uno", READ);
        println!("abierto dos veces: {:?}", twin.map(|_| ()));
        release(stream);
        let again = get(root, How::CreateStream, "UNO", CHANGE);
        println!("ya está: {:?}", again.map(|_| ()));
        let again = get(root, How::OpenStorage, "Uno", READ);
        println!("no es carpeta: {:?}", again.map(|_| ()));
        let none = get(root, How::OpenStream, "Nada", READ);
        println!("no está: {:?}", none.map(|_| ()));
        let shared = get(root, How::OpenStream, "Uno", 0);
        println!("sin decir que es para uno: {:?}", shared.map(|_| ()));

        let folder = get(root, How::CreateStorage, "Carpeta", CHANGE).unwrap();
        for (name, size) in [("a", 0), ("b", 64), ("c", 4095), ("d", 4096), ("e", 70_000)] {
            let stream = get(folder, How::CreateStream, name, CHANGE).unwrap();
            let data: Vec<u8> = (0..size).map(|at| (at % 251) as u8).collect();
            put(stream, &data);
            release(stream);
        }
        println!(
            "clase: {:?}",
            Hex(WriteClassStg(folder, b"0123456789abcdef"))
        );
        let set_state: extern "system" fn(u64, u32, u32) -> i32 = transmute(method(folder, 16));
        println!("estado: {:?}", Hex(set_state(folder, 0xFF, 0x0F)));
        release(folder);
    }
}

unsafe fn in_file(path: &[u16]) {
    unsafe {
        let mut root = 0;
        let status = StgCreateDocfile(path.as_ptr(), CHANGE | CREATE, 0, &mut root);
        println!("documento: {:?}", Hex(status));
        fill(root);
        list(root, 0);
        let rename: extern "system" fn(u64, *const u16, *const u16) -> i32 =
            transmute(method(root, 13));
        let (one, two) = (wide("Uno"), wide("Dos"));
        println!(
            "otro nombre: {:?}",
            Hex(rename(root, one.as_ptr(), two.as_ptr()))
        );
        println!(
            "el de antes: {:?}",
            Hex(rename(root, one.as_ptr(), two.as_ptr()))
        );
        println!("confirmado: {:?}", act(root, COMMIT, null()));
        println!("queda: {}", release(root));
        println!("lo es: {:?}", Hex(StgIsStorageFile(path.as_ptr())));
        let status = StgCreateDocfile(path.as_ptr(), CHANGE, 0, &mut root);
        println!("ya existe: {:?}", Hex(status));

        let status = StgOpenStorage(path.as_ptr(), 0, 0x20, 0, 0, &mut root);
        println!("para leer: {:?}", Hex(status));
        list(root, 0);
        let made = get(root, How::CreateStream, "Tres", CHANGE);
        println!("no se escribe: {:?}", made.map(|_| ()));
        let folder = get(root, How::OpenStorage, "carpeta", READ).unwrap();
        let mut class = [0; 16];
        println!(
            "clase: {:?} {}",
            Hex(ReadClassStg(folder, &mut class)),
            hex(&class)
        );
        let large = get(folder, How::OpenStream, "e", READ).unwrap();
        let (status, data) = take(large, 100_000);
        let good = data
            .iter()
            .enumerate()
            .all(|(at, &byte)| byte == (at % 251) as u8);
        println!("grande: {status:?} {} {good}", data.len());
        release(large);
        release(folder);
        release(root);
    }
}

/// Lo que no se confirma, se pierde.
unsafe fn transacted(path: &[u16]) {
    unsafe {
        let mut root = 0;
        let mode = CHANGE | TRANSACTED;
        let status = StgOpenStorage(path.as_ptr(), 0, mode, 0, 0, &mut root);
        println!("con transacciones: {:?}", Hex(status));
        let name = wide("Dos");
        println!("borrado: {:?}", act(root, DESTROY, name.as_ptr()));
        println!("ya no está: {:?}", act(root, DESTROY, name.as_ptr()));
        println!("vuelve: {:?}", act(root, REVERT, null()));
        list(root, 0);
        println!("borrado: {:?}", act(root, DESTROY, name.as_ptr()));
        release(root);
        StgOpenStorage(path.as_ptr(), 0, mode, 0, 0, &mut root);
        println!("sin confirmar:");
        list(root, 0);
        println!("borrado: {:?}", act(root, DESTROY, name.as_ptr()));
        println!("confirmado: {:?}", act(root, COMMIT, null()));
        release(root);
        StgOpenStorage(path.as_ptr(), 0, mode, 0, 0, &mut root);
        println!("confirmado:");
        list(root, 0);
        release(root);
    }
}

unsafe fn in_memory(path: &[u16]) {
    unsafe {
        let (mut bytes, mut root, mut other) = (0, 0, 0);
        println!(
            "bytes: {:?}",
            Hex(CreateILockBytesOnHGlobal(0, 1, &mut bytes))
        );
        let status = StgCreateDocfileOnILockBytes(bytes, CHANGE | CREATE, 0, &mut root);
        println!("en la memoria: {:?}", Hex(status));
        StgOpenStorage(path.as_ptr(), 0, CHANGE, 0, 0, &mut other);
        let copy: extern "system" fn(u64, u32, u64, u64, u64) -> i32 = transmute(method(other, 7));
        println!("copiado: {:?}", Hex(copy(other, 0, 0, 0, root)));
        let (name, new) = (wide("Carpeta"), wide("Movida"));
        let carry: extern "system" fn(u64, *const u16, u64, *const u16, u32) -> i32 =
            transmute(method(other, 8));
        let status = carry(other, name.as_ptr(), root, new.as_ptr(), 1);
        println!("copiada con otro nombre: {:?}", Hex(status));
        release(other);
        println!("confirmado: {:?}", act(root, COMMIT, null()));
        release(root);
        let status = StgOpenStorageOnILockBytes(bytes, 0, CHANGE, 0, 0, &mut root);
        println!("de vuelta: {:?}", Hex(status));
        list(root, 0);
        release(root);
        println!("quedan: {}", release(bytes));
    }
}

pub fn compare() {
    let path = std::env::temp_dir().join(format!("completas-{}.doc", std::process::id()));
    let name = wide(&path.display().to_string());
    unsafe {
        in_file(&name);
        transacted(&name);
        in_memory(&name);
        let mut root = 0;
        std::fs::write(&path, "esto no es un documento").unwrap();
        let status = StgOpenStorage(name.as_ptr(), 0, READ, 0, 0, &mut root);
        println!("de otra clase: {:?} {root}", Hex(status));
        std::fs::remove_file(&path).unwrap();
        let status = StgOpenStorage(name.as_ptr(), 0, READ, 0, 0, &mut root);
        println!("no está: {:?} {root}", Hex(status));
    }
}
