//! Funciones de `oleaut32`, `ole32`, `ws2_32` y `advapi32` que piden muchos programas. Con
//! `comparar` y la dirección de `sockets.exe servidor`, escribe lo que hacen para compararlo
//! con Windows; ahí no se usa el registro. Con `propias`, prueba lo que mi-os hace a su
//! manera y las del registro: solo se deja en mi-os.

// Tiene sus propias estructuras, distintas de las de los demás.
#[allow(clashing_extern_declarations)]
mod added;
mod automation;
mod base;
mod com;
mod drawing;
mod last;
// Tiene sus propias estructuras, distintas de las de `network`.
#[allow(clashing_extern_declarations)]
mod long;
// Lo mismo: aquí las direcciones son solo de IPv4.
#[allow(clashing_extern_declarations)]
mod network;
// Lo mismo.
#[allow(clashing_extern_declarations)]
mod options;
mod own;
mod rest;
mod security;
// Tiene sus propias estructuras, distintas de las de `network`.
#[allow(clashing_extern_declarations)]
mod servers;
mod shared;
mod storage;
mod windows;

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn GetModuleHandleW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
}

/// Lo que devuelve una función que da cero cuando falla: `Ok`, o el error.
fn done(result: i32) -> Result<(), u32> {
    match result {
        0 => Err(unsafe { GetLastError() }),
        _ => Ok(()),
    }
}

/// Un resultado de COM.
struct Hex(i32);

impl std::fmt::Debug for Hex {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:#x}", self.0)
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe fn read(text: *const u16) -> String {
    if text.is_null() {
        return "(nulo)".into();
    }
    let length = (0..)
        .take_while(|&at| unsafe { *text.add(at) } != 0)
        .count();
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, length) })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Una función de un objeto de COM, por su lugar en la tabla.
unsafe fn method(object: u64, index: usize) -> u64 {
    unsafe { *(*(object as *const *const u64)).add(index) }
}

unsafe fn release(object: u64) -> u32 {
    unsafe {
        let release: extern "system" fn(u64) -> u32 = std::mem::transmute(method(object, 2));
        release(object)
    }
}

/// Esta función solo la tiene la `advapi32` de mi-os.
fn is_mi_os() -> bool {
    unsafe {
        let library = GetModuleHandleW(wide("advapi32.dll").as_ptr());
        GetProcAddress(library, c"MiosRegQueryAuthors".as_ptr().cast()) != 0
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match &arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["comparar", server] => {
            println!("--- oleaut32");
            automation::run();
            println!("--- ole32");
            com::run();
            storage::compare();
            println!("--- ws2_32");
            network::run(server.parse().expect("dirección y puerto"));
            servers::compare();
            println!("--- IPv6");
            long::run();
            println!("--- opciones");
            options::run();
            println!("--- advapi32");
            security::run();
        }
        ["documentos"] => storage::compare(),
        ["seis"] => long::run(),
        ["opciones"] => options::run(),
        ["servidores"] => servers::compare(),
        ["propias"] if is_mi_os() => {
            long::everywhere();
            options::own();
            own::run();
        }
        ["propias"] => println!("Esto usa el registro: solo se prueba en mi-os."),
        ["compartir"] => std::process::exit(shared::child()),
        ["internet"] => rest::internet(),
        _ => println!(
            "Uso: completas.exe comparar <dirección>:<puerto> | documentos | servidores | seis | opciones | propias | internet"
        ),
    }
}
