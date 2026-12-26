//! Puertos de finalización y esperas con `RegisterWaitForSingleObject`, lo que usan por
//! debajo muchos programas de Rust. Debe dar lo mismo en Windows y en mi-os.

use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::Duration;
use std::{fs, ptr, thread};

type Handle = *mut std::ffi::c_void;
const INVALID: Handle = -1isize as Handle;
const INFINITE: u32 = u32::MAX;
const FLAG_OVERLAPPED: u32 = 0x4000_0000;

#[repr(C)]
#[derive(Default)]
struct Overlapped {
    internal: usize,
    transferred: usize,
    offset: u64,
    event: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Entry {
    key: usize,
    overlapped: usize,
    internal: usize,
    transferred: u32,
}

type Callback = extern "system" fn(usize, u8);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateEventW(security: Handle, manual: i32, signaled: i32, name: *const u16) -> Handle;
    fn CreateIoCompletionPort(file: Handle, port: Handle, key: usize, threads: u32) -> Handle;
    fn GetLastError() -> u32;
    fn GetQueuedCompletionStatus(
        port: Handle,
        transferred: *mut u32,
        key: *mut usize,
        overlapped: *mut usize,
        ms: u32,
    ) -> i32;
    fn GetQueuedCompletionStatusEx(
        port: Handle,
        entries: *mut Entry,
        count: u32,
        removed: *mut u32,
        ms: u32,
        alertable: i32,
    ) -> i32;
    fn PostQueuedCompletionStatus(
        port: Handle,
        transferred: u32,
        key: usize,
        overlapped: usize,
    ) -> i32;
    fn ReadFile(
        file: Handle,
        buffer: *mut u8,
        length: u32,
        read: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
    fn RegisterWaitForSingleObject(
        wait: *mut Handle,
        object: Handle,
        callback: Callback,
        context: usize,
        ms: u32,
        flags: u32,
    ) -> i32;
    fn SetEvent(event: Handle) -> i32;
    fn SetFileCompletionNotificationModes(file: Handle, flags: u8) -> i32;
    fn UnregisterWaitEx(wait: Handle, event: Handle) -> i32;
    fn WaitForSingleObject(object: Handle, ms: u32) -> u32;
    fn WriteFile(
        file: Handle,
        buffer: *const u8,
        length: u32,
        written: *mut u32,
        overlapped: *mut Overlapped,
    ) -> i32;
}

fn error() -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { GetLastError() }
}

fn event(manual: bool) -> Handle {
    // SAFETY: sin nombre ni permisos, todo es opcional.
    unsafe { CreateEventW(ptr::null_mut(), manual as i32, 0, ptr::null()) }
}

/// Saca un aviso: el resultado, el error, los bytes, la clave y si trae operación.
fn next(port: Handle, ms: u32) -> String {
    let (mut transferred, mut key, mut overlapped) = (0, 0, 0);
    // SAFETY: los punteros son válidos durante la llamada.
    let result =
        unsafe { GetQueuedCompletionStatus(port, &mut transferred, &mut key, &mut overlapped, ms) };
    match (result, overlapped) {
        (0, 0) => format!("nada, error {}", error()),
        (0, _) => format!("falla con {}, {transferred} bytes, clave {key}", error()),
        _ => format!(
            "{transferred} bytes, clave {key}, operación: {}",
            overlapped != 0
        ),
    }
}

fn queue(port: Handle) {
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        println!("vacío: {}", next(port, 0));
        println!("con plazo: {}", next(port, 30));
        for index in 1..=5 {
            PostQueuedCompletionStatus(port, index * 10, index as usize, 0x1000);
        }
        println!("uno: {}", next(port, INFINITE));
        let (mut entries, mut removed) = ([Entry::default(); 3], 9);
        while GetQueuedCompletionStatusEx(port, entries.as_mut_ptr(), 3, &mut removed, 0, 0) != 0 {
            let got = entries[..removed as usize].iter();
            let got: Vec<_> = got.map(|e| (e.transferred, e.key, e.overlapped)).collect();
            println!("varios: {got:?}");
        }
        println!("ya no: {removed} {}", error());
        let bad = PostQueuedCompletionStatus(event(true), 0, 0, 0);
        println!("no es un puerto: {bad} {}", error());
        let bad = CreateIoCompletionPort(INVALID, port, 0, 0);
        println!("sin archivo: {} {}", bad.is_null(), error());

        // Tres hilos se reparten doce avisos.
        let (total, shared) = (AtomicU32::new(0), port as usize);
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    loop {
                        let (mut bytes, mut key, mut overlapped) = (0, 0, 0);
                        let port = shared as Handle;
                        let (bytes_at, key_at) = (&mut bytes, &mut key);
                        GetQueuedCompletionStatus(
                            port,
                            bytes_at,
                            key_at,
                            &mut overlapped,
                            INFINITE,
                        );
                        if key == 99 {
                            break;
                        }
                        total.fetch_add(bytes, SeqCst);
                    }
                });
            }
            for bytes in 1..=12 {
                PostQueuedCompletionStatus(port, bytes, 1, 0);
            }
            for _ in 0..3 {
                PostQueuedCompletionStatus(port, 0, 99, 0);
            }
        });
        println!("entre tres hilos: {}", total.into_inner());
    }
}

/// Hace una operación y dice cómo ha ido: terminada o pendiente dan lo mismo.
fn started(result: i32) -> String {
    match (result, error()) {
        (1, _) | (0, 997) => "en marcha".into(),
        (_, error) => format!("error {error}"),
    }
}

fn files(port: Handle) {
    let path = std::env::temp_dir().join("puertos.txt");
    let _ = fs::create_dir_all(std::env::temp_dir());
    let open = || {
        let mut options = fs::File::options();
        options.read(true).write(true).create(true);
        options.custom_flags(FLAG_OVERLAPPED).open(&path).unwrap()
    };
    let none: *mut u32 = ptr::null_mut();
    // SAFETY: cada operación termina antes de soltar sus datos.
    unsafe {
        let file = open();
        let handle = file.as_raw_handle();
        println!(
            "unido: {}",
            CreateIoCompletionPort(handle, port, 7, 0) == port
        );
        let again = CreateIoCompletionPort(handle, port, 8, 0);
        println!("dos veces: {} {}", again.is_null(), error());
        let mut operation = Overlapped::default();
        let text = b"hola, puerto";
        let result = WriteFile(handle, text.as_ptr(), 12, none, &mut operation);
        println!("escribir: {}; {}", started(result), next(port, 2000));
        let (mut operation, mut buffer) = (Overlapped::default(), [0; 32]);
        operation.offset = 6;
        let result = ReadFile(handle, buffer.as_mut_ptr(), 32, none, &mut operation);
        println!("leer: {}; {}", started(result), next(port, 2000));
        println!("leído: {:?}", String::from_utf8_lossy(&buffer[..6]));

        // Con el bit bajo del suceso, el puerto no se entera.
        let done = event(true);
        let mut operation = Overlapped {
            event: done as usize | 1,
            ..Default::default()
        };
        ReadFile(handle, buffer.as_mut_ptr(), 4, none, &mut operation);
        println!("con suceso: {}", WaitForSingleObject(done, 2000));
        println!("sin aviso: {}", next(port, 30));
        drop(file);

        // La salida de otro proceso: se pide antes de que haya nada.
        let this = std::env::current_exe().unwrap();
        let mut child = Command::new(this);
        let child = child
            .arg("hijo")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped());
        let mut child = child.spawn().unwrap();
        let output = child.stdout.take().unwrap();
        CreateIoCompletionPort(output.as_raw_handle(), port, 21, 0);
        println!(
            "modos: {}",
            SetFileCompletionNotificationModes(output.as_raw_handle(), 1)
        );
        let mut operation = Overlapped::default();
        let handle = output.as_raw_handle();
        let result = ReadFile(handle, buffer.as_mut_ptr(), 32, none, &mut operation);
        println!("pendiente: {result} {}", error());
        println!("sin datos: {}", next(port, 30));
        drop(child.stdin.take());
        println!("del hijo: {}", next(port, 5000));
        println!("texto: {:?}", String::from_utf8_lossy(&buffer[..5]));
        child.wait().unwrap();
        // El otro extremo está cerrado: falla al momento o deja un aviso con el fallo.
        let mut operation = Overlapped::default();
        let result = ReadFile(handle, buffer.as_mut_ptr(), 32, none, &mut operation);
        println!("cerrada: {}", started(result));
    }
    fs::remove_file(path).unwrap();
}

static CALLS: AtomicU32 = AtomicU32::new(0);
static TIMEOUTS: AtomicU32 = AtomicU32::new(0);

extern "system" fn called(done: usize, timed_out: u8) {
    match timed_out {
        0 => CALLS.fetch_add(1, SeqCst),
        _ => TIMEOUTS.fetch_add(1, SeqCst),
    };
    // SAFETY: es un suceso que sigue abierto.
    unsafe { SetEvent(done as Handle) };
}

extern "system" fn slow(_: usize, _: u8) {
    thread::sleep(Duration::from_millis(100));
    CALLS.fetch_add(1, SeqCst);
}

fn waits() {
    const ONLY_ONCE: u32 = 8;
    let count = || (CALLS.swap(0, SeqCst), TIMEOUTS.swap(0, SeqCst));
    // SAFETY: los sucesos y las esperas viven hasta que se quitan.
    unsafe {
        let (object, done, mut wait) = (event(false), event(false), ptr::null_mut());
        let context = done as usize;
        RegisterWaitForSingleObject(&mut wait, object, called, context, INFINITE, 0);
        for _ in 0..3 {
            SetEvent(object);
            WaitForSingleObject(done, 2000);
        }
        println!(
            "repetida: {} {:?}",
            UnregisterWaitEx(wait, INVALID),
            count()
        );
        SetEvent(object);
        println!(
            "ya quitada: {} {:?}",
            WaitForSingleObject(done, 50),
            count()
        );

        RegisterWaitForSingleObject(&mut wait, event(false), called, context, 30, ONLY_ONCE);
        WaitForSingleObject(done, 2000);
        thread::sleep(Duration::from_millis(100));
        println!(
            "con plazo: {} {:?}",
            UnregisterWaitEx(wait, INVALID),
            count()
        );

        // Al quitarla se espera a la función que está en marcha.
        let manual = event(true);
        SetEvent(manual);
        RegisterWaitForSingleObject(&mut wait, manual, slow, 0, INFINITE, ONLY_ONCE);
        thread::sleep(Duration::from_millis(40));
        println!(
            "en marcha: {} {:?}",
            UnregisterWaitEx(wait, INVALID),
            count()
        );

        // O se pide un aviso para cuando acabe.
        RegisterWaitForSingleObject(&mut wait, manual, slow, 0, INFINITE, ONLY_ONCE);
        thread::sleep(Duration::from_millis(40));
        let result = UnregisterWaitEx(wait, done);
        println!("sin esperar: {result} {}", error());
        println!("avisa: {} {:?}", WaitForSingleObject(done, 2000), count());

        // Así espera `tokio` a que termine un proceso.
        let this = std::env::current_exe().unwrap();
        let mut child = Command::new(this).arg("nada").spawn().unwrap();
        let process = child.as_raw_handle();
        RegisterWaitForSingleObject(&mut wait, process, called, context, INFINITE, ONLY_ONCE);
        println!("proceso: {}", WaitForSingleObject(done, 5000));
        println!("quitada: {} {:?}", UnregisterWaitEx(wait, INVALID), count());
        println!("código: {:?}", child.wait().unwrap().code());
    }
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("hijo") => {
            // Escribe cuando el padre cierra su entrada.
            std::io::copy(&mut std::io::stdin(), &mut std::io::sink()).unwrap();
            print!("listo");
            return;
        }
        Some("nada") => std::process::exit(5),
        _ => {}
    }
    // SAFETY: crea un puerto sin archivo.
    let port = unsafe { CreateIoCompletionPort(INVALID, ptr::null_mut(), 0, 0) };
    queue(port);
    files(port);
    waits();
    // SAFETY: nadie más lo usa ya.
    println!("cerrado: {}", unsafe { CloseHandle(port) });
}
