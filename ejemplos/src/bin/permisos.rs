//! Prueba de lo de `advapi32` que no es el registro: permisos e identificadores escritos
//! como texto, resúmenes (`CryptCreateHash`) e `IsTextUnicode`. No cambia nada del equipo.

use std::ffi::CStr;
use std::io::Error;
use std::ptr::{null, null_mut};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text: *const u16,
        revision: u32,
        result: *mut *mut u8,
        size: *mut u32,
    ) -> i32;
    fn ConvertStringSidToSidW(text: *const u16, result: *mut *mut u8) -> i32;
    fn ConvertSidToStringSidA(sid: *const u8, result: *mut *mut u8) -> i32;
    fn GetLengthSid(sid: *const u8) -> u32;
    fn IsTextUnicode(data: *const u8, size: i32, tests: *mut i32) -> i32;
    fn CryptAcquireContextW(
        provider: *mut u64,
        container: *const u16,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn CryptReleaseContext(provider: u64, flags: u32) -> i32;
    fn CryptCreateHash(
        provider: u64,
        algorithm: u32,
        key: u64,
        flags: u32,
        result: *mut u64,
    ) -> i32;
    fn CryptHashData(hash: u64, data: *const u8, size: u32, flags: u32) -> i32;
    fn CryptGetHashParam(
        hash: u64,
        parameter: u32,
        data: *mut u8,
        size: *mut u32,
        flags: u32,
    ) -> i32;
    fn CryptDestroyHash(hash: u64) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(block: *mut u8) -> *mut u8;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn hex(data: &[u8]) -> String {
    data.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn last_error() -> u32 {
    Error::last_os_error().raw_os_error().unwrap_or(0) as u32
}

fn descriptor(text: &str) {
    let (mut result, mut size) = (null_mut(), 0);
    // SAFETY: los punteros son válidos, y el bloque tiene el tamaño que se dice.
    unsafe {
        let text = wide(text);
        let target = &mut result;
        let ok = ConvertStringSecurityDescriptorToSecurityDescriptorW(
            text.as_ptr(),
            1,
            target,
            &mut size,
        );
        if ok == 0 {
            println!("  error {}", last_error());
            return;
        }
        println!(
            "  {}",
            hex(std::slice::from_raw_parts(result, size as usize))
        );
        LocalFree(result);
    }
}

fn identifier(text: &str) {
    let (mut sid, mut back) = (null_mut(), null_mut());
    // SAFETY: los punteros son válidos, y los bloques son de las propias funciones.
    unsafe {
        if ConvertStringSidToSidW(wide(text).as_ptr(), &mut sid) == 0 {
            println!("{text:?}: error {}", last_error());
            return;
        }
        let data = hex(std::slice::from_raw_parts(sid, GetLengthSid(sid) as usize));
        let ok = ConvertSidToStringSidA(sid, &mut back);
        println!("{text:?}: {data} {ok} {:?}", CStr::from_ptr(back.cast()));
        LocalFree(back);
        LocalFree(sid);
    }
}

fn hash(provider: u64, algorithm: u32) {
    let mut hash = 0;
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        if CryptCreateHash(provider, algorithm, 0, 0, &mut hash) == 0 {
            println!("{algorithm:#x}: error {:#x}", last_error());
            return;
        }
        for part in ["Hola, ", "", "mundo"] {
            assert_eq!(CryptHashData(hash, part.as_ptr(), part.len() as u32, 0), 1);
        }
        let get = |parameter, room: u32| {
            let (mut data, mut size) = ([0; 64], room);
            let ok = CryptGetHashParam(hash, parameter, data.as_mut_ptr(), &mut size, 0);
            let error = if ok == 0 { last_error() } else { 0 };
            let filled = if ok == 0 { 0 } else { size as usize };
            println!("  {ok} {error:#x} {size} {}", hex(&data[..filled]));
        };
        println!("{algorithm:#x}:");
        get(4, 4);
        get(2, 3);
        get(2, 64);
        get(2, 64);
        get(1, 4);
        get(77, 64);
        let late = CryptHashData(hash, b"x".as_ptr(), 1, 0);
        println!("  más datos: {late} {:#x}", last_error());
        println!("  fin: {}", CryptDestroyHash(hash));
    }
}

fn main() {
    println!("-- permisos");
    for text in [
        "D:(A;;GA;;;WD)",
        "D:(A;OICI;GA;;;S-1-1-0)(D;;FR;;;BA)",
        "O:BAG:SYD:P(A;;0x1f01ff;;;SY)",
        "S:(ML;;NW;;;LW)",
        "O:SYG:BAD:(A;;FA;;;OW)S:(ML;;NWNR;;;ME)",
        "D:",
        "D:NO_ACCESS_CONTROL",
        "",
        "O:BA",
        "D:PAI(A;OICIIO;GRGX;;;BU)",
        "D:AR",
        "D:(A;;KA;;;AU)(A;;KR;;;IU)(A;;KW;;;CO)(A;;FW;;;CG)(A;;FX;;;AC)",
        "D:(A;;CCDCLCSWRPWPDTLOCR;;;WD)",
        "D:(A;;RCSDWDWO;;;NU)",
        "D:(A;ID;GXGW;;;LS)(A;NP;FA;;;NS)",
        "S:(AU;SAFA;GA;;;WD)",
        " D: (A;;GA;;;WD)",
        "D:(A;;010;;;WD)",
        "S:P(ML;;NX;;;HI)",
        "D:(A;;;;;WD)",
        "malo",
        "X:BA",
        "O:BAO:SY",
        "D:(A;;GA;;;XX)",
        "D:(A;;GA;;WD)",
        "D:(A;;ZZ;;;WD)",
        "D:(Z;;GA;;;WD)",
        "D:(A;;GA;;;WD",
    ] {
        println!("{text:?}");
        descriptor(text);
    }

    println!("-- identificadores");
    for text in [
        "S-1-1-0",
        "s-1-5-32-544",
        "S-1-5-21-1-2-3-1000",
        "S-1-0x5-18",
        "S-1-5-32-0x220",
        "S-1-5-4294967295",
        "S-1-0x123456789abc-1",
        "BA",
        "wd",
        "SY",
        "LW",
        "AC",
        "S-1-5",
        "S-1-5-",
        "S-1-1-0x",
        " S-1-1-0",
        "",
        "XX",
    ] {
        identifier(text);
    }

    println!("-- resúmenes");
    let mut provider = 0;
    // SAFETY: los punteros son válidos, o nulos a propósito.
    unsafe {
        const AES: u32 = 24;
        const VERIFY_CONTEXT: u32 = 0xF000_0000;
        let ok = CryptAcquireContextW(&mut provider, null(), null(), AES, VERIFY_CONTEXT);
        println!("proveedor: {ok}");
    }
    for algorithm in [0x8003, 0x8004, 0x800C, 0x800D, 0x800E, 0x1234] {
        hash(provider, algorithm);
    }
    // SAFETY: es el que se acaba de abrir.
    println!("cerrar: {}", unsafe { CryptReleaseContext(provider, 0) });

    println!("-- ¿UTF-16?");
    let little = |text: &str| text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let big = |text: &str| text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let cases: [(&str, Vec<u8>); 12] = [
        ("texto", little("Hola, esto es un texto largo\r\n")),
        ("corto", little("Hola")),
        ("cirílico", little("Привет мир как дела")),
        ("con marca", little("\u{feff}Hola, mundo")),
        ("solo la marca", vec![0xFF, 0xFE]),
        ("al revés", big("Hola, esto es un texto")),
        ("marca al revés", big("\u{feff}Hola")),
        (
            "un byte por letra",
            b"Hola, esto es ASCII corriente..".to_vec(),
        ),
        ("el fallo famoso", b"Bush hid the facts".to_vec()),
        ("líneas", b"a\r\nb\r\n".to_vec()),
        ("UTF-8", "Ñandú árbol é".into()),
        ("un byte", b"a".to_vec()),
    ];
    for (name, data) in cases {
        // SAFETY: los datos tienen ese tamaño.
        let result = unsafe { IsTextUnicode(data.as_ptr(), data.len() as i32, null_mut()) };
        println!("{name}: {result}");
    }
}
