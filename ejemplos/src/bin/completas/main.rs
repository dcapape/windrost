//! Functions of `oleaut32`, `ole32`, `ws2_32` and `advapi32` that many programs ask for. With
//! `compare` and the address of `sockets.exe server`, it writes what they do to compare them with
//! Windows; the registry is not used there. With `own`, it tests what windrost does its own way and
//! the registry ones: it only runs on windrost.

// It has its own structures, different from those of the others.
#[allow(clashing_extern_declarations)]
mod added;
mod automation;
mod base;
mod com;
mod drawing;
mod last;
// It has its own structures, different from those of `network`.
#[allow(clashing_extern_declarations)]
mod long;
// The same: here the addresses are IPv4 only.
#[allow(clashing_extern_declarations)]
mod network;
// The same.
#[allow(clashing_extern_declarations)]
mod options;
mod own;
// The same.
#[allow(clashing_extern_declarations)]
mod printing;
mod rest;
mod security;
// It has its own structures, different from those of `network`.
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

/// What a function that gives zero on failure returns: `Ok`, or the error.
fn done(result: i32) -> Result<(), u32> {
    match result {
        0 => Err(unsafe { GetLastError() }),
        _ => Ok(()),
    }
}

/// A COM result.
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

/// A function of a COM object, by its place in the table.
unsafe fn method(object: u64, index: usize) -> u64 {
    unsafe { *(*(object as *const *const u64)).add(index) }
}

unsafe fn release(object: u64) -> u32 {
    unsafe {
        let release: extern "system" fn(u64) -> u32 = std::mem::transmute(method(object, 2));
        release(object)
    }
}

/// Only the `advapi32` of windrost has this function.
fn is_mi_os() -> bool {
    unsafe {
        let library = GetModuleHandleW(wide("advapi32.dll").as_ptr());
        GetProcAddress(library, c"MiosRegQueryAuthors".as_ptr().cast()) != 0
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match &arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["compare", server] => {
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
        ["documents"] => storage::compare(),
        ["six"] => long::run(),
        ["options"] => options::run(),
        ["servers"] => servers::compare(),
        ["own"] if is_mi_os() => {
            long::everywhere();
            options::own();
            printing::run();
            own::run();
        }
        ["print"] if is_mi_os() => printing::dialogs(),
        ["own" | "print"] => println!("Esto solo se prueba en windrost."),
        ["keep", atom] => shared::keep(atom.parse().unwrap()),
        ["share"] => std::process::exit(shared::child()),
        ["internet"] => rest::internet(),
        _ => println!(
            "Uso: completas.exe compare <dirección>:<puerto> | documents | servers | six | options | own | print | internet"
        ),
    }
}
