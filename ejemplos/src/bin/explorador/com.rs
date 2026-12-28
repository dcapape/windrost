//! COM: threads, identifiers, memory, texts and dragging.

use crate::api::*;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

const S_OK: i32 = 0;
const E_NOINTERFACE: i32 = 0x8000_4002_u32 as i32;
const DRAG_CANCEL: i32 = 0x0004_0101;

fn apartment(when: &str) {
    let (mut kind, mut qualifier) = (77, 77);
    // SAFETY: the pointers are valid.
    let status = unsafe { CoGetApartmentType(&mut kind, &mut qualifier) };
    println!("{when}: {status:#x}");
    if status == S_OK {
        println!("  {kind} {qualifier}");
    }
}

unsafe fn apartments() {
    unsafe {
        apartment("sin iniciar");
        CoInitializeEx(0, 2);
        apartment("hilo principal");
        std::thread::spawn(|| {
            apartment("otro sin iniciar");
            CoInitializeEx(0, 2);
            apartment("otro con ventanas");
            CoUninitialize();
            CoInitializeEx(0, 0);
            apartment("otro sin ventanas");
            std::thread::spawn(|| apartment("uno que no inicia"))
                .join()
                .expect("hilo");
            CoUninitialize();
        })
        .join()
        .expect("hilo");
        CoFreeUnusedLibraries();
        CoUninitialize();
        apartment("al terminar");
    }
}

unsafe fn waits() {
    unsafe {
        let events = [CreateEventW(0, 1, 0, 0), CreateEventW(0, 1, 0, 0)];
        let wait = |flags, ms, count| {
            let mut index = 9;
            let status = CoWaitForMultipleHandles(flags, ms, count, events.as_ptr(), &mut index);
            println!("esperar {count} con {flags}: {status:#x}, {index}");
        };
        wait(0, 0, 2);
        for mode in [0, 2] {
            CoInitializeEx(0, mode);
            wait(0, 20, 2);
            wait(0, 0, 0);
            SetEvent(events[1]);
            wait(0, 1000, 2);
            wait(1, 20, 2);
            SetEvent(events[0]);
            wait(1, 1000, 2);
            CoUninitialize();
        }
    }
}

unsafe fn identifiers() {
    for name in [
        "{12345678-9ABC-DEF0-0102-0304050607aB}",
        "{12345678-9ABC-DEF0-0102-0304050607aB",
        "12345678-9ABC-DEF0-0102-0304050607aB",
        "{12345678-9ABC-DEF0-01020-304050607AB}",
        "{12345678-9ABC-DEF0-0102-0304050607aG}",
        "{12345678-9ABC-DEF0-0102-0304050607aB}x",
        "No.Existe.Esta.Clase",
        "",
    ] {
        let mut id = [7; 16];
        let status = unsafe { CLSIDFromString(w(name).as_ptr(), &mut id) };
        println!("«{name}»: {status:#x}");
        if status == S_OK {
            println!("  {id:x?}");
        }
    }
    unsafe {
        let mut id = [7; 16];
        let status = CLSIDFromString(std::ptr::null(), &mut id);
        println!("nulo: {status:#x}, {id:?}");
        let mut id = [7; 16];
        let status = CLSIDFromProgID(w("No.Existe.1").as_ptr(), &mut id);
        println!("por su nombre: {status:#x}");
    }
}

unsafe fn memory() {
    type Allocate = unsafe extern "system" fn(u64, usize) -> u64;
    type Resize = unsafe extern "system" fn(u64, u64, usize) -> u64;
    type Free = unsafe extern "system" fn(u64, u64);
    type Size = unsafe extern "system" fn(u64, u64) -> usize;
    type Owns = unsafe extern "system" fn(u64, u64) -> i32;
    unsafe {
        let mut object = 0;
        println!("memoria: {:#x}", SHGetMalloc(&mut object));
        let block = method::<Allocate>(object, 3)(object, 40);
        (block as *mut u8).write(9);
        let block = method::<Resize>(object, 4)(object, block, 100);
        let size = method::<Size>(object, 6)(object, block);
        let owns = method::<Owns>(object, 7)(object, block);
        println!(
            "bloque: {}, {size} bytes, suyo {owns}",
            *(block as *const u8)
        );
        method::<Free>(object, 5)(object, block);
        release(object);
    }
}

unsafe fn streams() {
    type Transfer = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;
    type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;
    type Resize = unsafe extern "system" fn(u64, u64) -> i32;
    type Copy = unsafe extern "system" fn(u64, u64, u64, *mut u64, *mut u64) -> i32;
    type Describe = unsafe extern "system" fn(u64, *mut [u64; 10], u32) -> i32;
    type Clone = unsafe extern "system" fn(u64, *mut u64) -> i32;
    unsafe {
        let stream = SHCreateMemStream(b"0123456789".as_ptr(), 10);
        let read = |stream: u64, size: u32| {
            let (mut data, mut done) = ([0; 32], 77);
            let status = method::<Transfer>(stream, 3)(stream, data.as_mut_ptr(), size, &mut done);
            let data = String::from_utf8_lossy(&data[..done.min(32) as usize]).into_owned();
            println!("leer {size}: {status:#x}, {done} {data:?}");
        };
        let write = |stream: u64, data: &[u8]| {
            let mut done = 77;
            let (start, size) = (data.as_ptr().cast_mut(), data.len() as u32);
            let status = method::<Transfer>(stream, 4)(stream, start, size, &mut done);
            println!("escribir: {status:#x}, {done}");
        };
        let seek = |stream: u64, to: i64, from: u32| {
            let mut at = 77;
            let status = method::<Seek>(stream, 5)(stream, to, from, &mut at);
            println!("ir a {to} desde {from}: {status:#x}, {at}");
        };
        read(stream, 4);
        read(stream, 20);
        read(stream, 5);
        seek(stream, -3, 2);
        write(stream, b"abcdef");
        seek(stream, 0, 0);
        read(stream, 32);
        seek(stream, -1, 0);
        seek(stream, 2, 1);
        seek(stream, 0, 9);
        println!(
            "cambiar tamaño: {:#x}",
            method::<Resize>(stream, 6)(stream, 15)
        );
        seek(stream, 0, 2);
        let mut statistics = [0; 10];
        let status = method::<Describe>(stream, 12)(stream, &mut statistics, 1);
        println!(
            "datos: {status:#x}, tipo {}, {} bytes",
            statistics[1] as u32, statistics[2]
        );

        seek(stream, 3, 0);
        let other = SHCreateMemStream(std::ptr::null(), 0);
        let (mut from, mut into) = (77, 77);
        let status = method::<Copy>(stream, 7)(stream, other, 6, &mut from, &mut into);
        println!("copiar: {status:#x}, {from} {into}");
        seek(other, 0, 0);
        read(other, 32);
        let mut twin = 0;
        let status = method::<Clone>(stream, 13)(stream, &mut twin);
        println!("duplicar: {status:#x}, {}", twin != 0);
        if twin != 0 {
            read(twin, 3);
            release(twin);
        }
        println!("soltar: {} {}", release(other), release(stream));
    }
}

unsafe fn returned_text() {
    unsafe {
        let mut value = StrRet {
            kind: 2,
            value: Value { narrow: [0; 260] },
        };
        value.value.narrow[..6].copy_from_slice(b"corto\0");
        let mut target = std::ptr::null_mut();
        let status = StrRetToStrW(&mut value, 0, &mut target);
        println!("texto corto: {status:#x}, {:?}", taken(target));
        let list = *b"\x0A\x00__dentro\x00\x00\x00\x00";
        value.kind = 1;
        value.value.offset = 4;
        let status = StrRetToStrW(&mut value, list.as_ptr() as u64, &mut target);
        println!("texto de la lista: {status:#x}, {:?}", taken(target));
    }
}

/// Object that counts its references, to see who releases them.
#[repr(C)]
pub struct Object<const N: usize = 7> {
    pub table: *const [*const c_void; N],
    pub references: AtomicU32,
}

pub unsafe extern "system" fn query(this: *const Object, _: u64, target: *mut u64) -> i32 {
    unsafe {
        add_reference(this);
        *target = this as u64;
    }
    S_OK
}

unsafe extern "system" fn query_nothing(_: *const Object, _: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOINTERFACE
}

pub unsafe extern "system" fn add_reference(this: *const Object) -> u32 {
    unsafe { (*this).references.fetch_add(1, Relaxed) + 1 }
}

pub unsafe extern "system" fn drop_reference(this: *const Object) -> u32 {
    unsafe { (*this).references.fetch_sub(1, Relaxed) - 1 }
}

/// As a source, it cancels as soon as it is asked. As a target, it is not called.
unsafe extern "system" fn cancel(_: *const Object, _: i32, _: u32) -> i32 {
    DRAG_CANCEL
}

/// An object with the functions of its interface, which is never deleted.
pub fn create<const N: usize>(table: [*const c_void; N]) -> &'static Object<N> {
    Box::leak(Box::new(Object {
        table: Box::leak(Box::new(table)),
        references: AtomicU32::new(1),
    }))
}

fn object(query: *const c_void) -> &'static Object {
    let cancel = cancel as *const c_void;
    let (add, remove) = (
        add_reference as *const c_void,
        drop_reference as *const c_void,
    );
    create([query, add, remove, cancel, cancel, cancel, cancel])
}

unsafe fn drag() {
    unsafe {
        let target = object(query as *const c_void);
        let address = &raw const *target as u64;
        let count = || target.references.load(Relaxed);
        let class = w("STATIC");
        let window = CreateWindowExW(0, class.as_ptr(), class.as_ptr(), 0, 0, 0, 9, 9, 0, 0, 0, 0);
        println!("sin iniciar: {:#x}", RegisterDragDrop(window, address));
        println!("iniciar: {:#x}", OleInitialize(0));
        println!("sin ventana: {:#x}", RegisterDragDrop(0, address));
        println!("sin destino: {:#x}", RegisterDragDrop(window, 0));
        println!(
            "apuntar: {:#x}, {}",
            RegisterDragDrop(window, address),
            count()
        );
        println!(
            "repetir: {:#x}, {}",
            RegisterDragDrop(window, address),
            count()
        );
        println!("quitar: {:#x}, {}", RevokeDragDrop(window), count());
        println!("volver a quitar: {:#x}", RevokeDragDrop(window));
        println!("quitar sin ventana: {:#x}", RevokeDragDrop(0));
        DestroyWindow(window);

        let mut effect = 77;
        let source = object(query as *const c_void);
        let source = &raw const *source as u64;
        println!(
            "arrastrar nada: {:#x}",
            DoDragDrop(0, source, 1, &mut effect)
        );
        OleUninitialize();
    }
}

unsafe fn media() {
    unsafe {
        let owner = object(query_nothing as *const c_void);
        let address = &raw const *owner as u64;
        let count = || owner.references.load(Relaxed);
        for (kind, value, own) in [
            (1, GlobalAlloc(2, 10), 0),
            (1, 0, address),
            (4, address, 0),
            (8, address, address),
            (0, 0, address),
            (0, 0, 0),
        ] {
            owner.references.store(5, Relaxed);
            let mut medium = Medium {
                kind,
                value,
                owner: own,
            };
            ReleaseStgMedium(&mut medium);
            println!("soltar {kind}: queda {}, {}", medium.kind, count());
        }
        println!(
            "dejar el primer plano: {:#x}",
            CoAllowSetForegroundWindow(address, 0)
        );
    }
}

pub fn run() {
    // SAFETY: each test passes valid pointers and objects with their functions.
    unsafe {
        apartments();
        waits();
        identifiers();
        memory();
        streams();
        returned_text();
        drag();
        media();
    }
}
