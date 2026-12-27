//! `autoria`: quién creó y quién cambió por última vez cada clave y cada valor del registro.
//! No existe en Windows, que solo guarda la fecha del último cambio de las claves.

use crate::folders::date;
use crate::{Failure, Result, failure, say};
use std::ffi::{c_char, c_void};
use std::iter;
use std::ptr::{null, null_mut};

type Key = usize;

const READ: u32 = 0x2_0019;
const FILE_NOT_FOUND: u32 = 2;
const MORE_DATA: u32 = 234;
const NO_MORE_ITEMS: u32 = 259;
/// Lo que mide como mucho el nombre de un valor, con su nulo.
const LONGEST: usize = 16384;
/// El «programa» de lo que ya viene puesto.
const FACTORY: &str = "mi-os";

const USAGE: &str = r"Uso: autoria CLAVE [/s] [/v VALOR | /ve]

  CLAVE     como HKCU\Software\Arke; empieza por HKLM, HKCU, HKCR o HKU
  /s        también las claves que tenga dentro
  /v VALOR  solo ese valor
  /ve       solo el valor predeterminado";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleA(name: *const c_char) -> usize;
    fn GetProcAddress(module: usize, name: *const c_char) -> *const c_void;
    fn LocalFree(block: *mut c_void) -> *mut c_void;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(k: Key, path: *const u16, options: u32, access: u32, key: *mut Key) -> u32;
    fn RegCloseKey(key: Key) -> u32;
    fn RegEnumKeyExW(
        key: Key,
        index: u32,
        name: *mut u16,
        size: *mut u32,
        reserved: *const u32,
        class: *mut u16,
        class_size: *mut u32,
        modified: *mut u64,
    ) -> u32;
    fn RegEnumValueW(
        key: Key,
        index: u32,
        name: *mut u16,
        size: *mut u32,
        reserved: *const u32,
        kind: *mut u32,
        data: *mut u8,
        data_size: *mut u32,
    ) -> u32;
    fn ConvertStringSidToSidW(text: *const u16, sid: *mut *mut c_void) -> i32;
    fn LookupAccountSidW(
        system: *const u16,
        sid: *const c_void,
        name: *mut u16,
        name_size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
}

/// `MiosRegQueryAuthors`, de `kernel32/src/registry/mod.rs`. Se busca al usarla porque
/// `ordenes.exe` y `cmd.exe` también se abren en Windows, que no la tiene.
type Query = unsafe extern "system" fn(
    key: Key,
    name: *const u16,
    times: *mut [u64; 2],
    texts: *mut u16,
    size: *mut u32,
) -> u32;

fn find_query() -> Result<Query> {
    // SAFETY: los nombres acaban en nulo, y la función es de ese tipo.
    let query = unsafe {
        let module = GetModuleHandleA(c"kernel32.dll".as_ptr());
        let address = GetProcAddress(module, c"MiosRegQueryAuthors".as_ptr());
        std::mem::transmute::<*const c_void, Option<Query>>(address)
    };
    query.ok_or_else(|| "solo mi-os apunta quién cambia el registro".into())
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn until_null(text: &[u16]) -> String {
    let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

fn failed(what: &str, code: u32) -> Failure {
    match code {
        FILE_NOT_FOUND => format!("no existe: {what}").into(),
        _ => format!("{what}: error {code}").into(),
    }
}

struct Opened(Key);

impl Drop for Opened {
    fn drop(&mut self) {
        // SAFETY: la abrió `open`.
        unsafe { RegCloseKey(self.0) };
    }
}

fn open(parent: Key, path: &str) -> std::result::Result<Opened, u32> {
    let mut key = 0;
    // SAFETY: los punteros son válidos durante la llamada.
    match unsafe { RegOpenKeyExW(parent, wide(path).as_ptr(), 0, READ, &mut key) } {
        0 => Ok(Opened(key)),
        code => Err(code),
    }
}

/// Los nombres que va dando `next` hasta que se acaban.
fn names(next: impl Fn(u32, *mut u16, *mut u32) -> u32) -> std::result::Result<Vec<Vec<u16>>, u32> {
    let (mut names, mut buffer) = (Vec::new(), vec![0; LONGEST]);
    for index in 0.. {
        let mut size = LONGEST as u32;
        match next(index, buffer.as_mut_ptr(), &mut size) {
            0 => names.push(buffer[..size as usize].iter().copied().chain([0]).collect()),
            NO_MORE_ITEMS => break,
            code => return Err(code),
        }
    }
    Ok(names)
}

fn children(key: &Opened) -> std::result::Result<Vec<Vec<u16>>, u32> {
    // SAFETY: los punteros son válidos durante la llamada, o nulos porque no interesan.
    names(|index, name, size| unsafe {
        let nothing = null_mut();
        RegEnumKeyExW(
            key.0,
            index,
            name,
            size,
            null(),
            nothing,
            null_mut(),
            null_mut(),
        )
    })
}

fn values(key: &Opened) -> std::result::Result<Vec<Vec<u16>>, u32> {
    // SAFETY: como en `children`.
    names(|index, name, size| unsafe {
        let nothing = null_mut();
        RegEnumValueW(
            key.0,
            index,
            name,
            size,
            null(),
            nothing,
            null_mut(),
            null_mut(),
        )
    })
}

/// Nombre de un usuario, o su SID si ya no existe.
fn account(sid: &str) -> String {
    let (mut name, mut domain) = ([0; 260], [0; 260]);
    let (mut name_size, mut domain_size, mut kind) = (260, 260, 0);
    let mut binary = null_mut();
    // SAFETY: los punteros son válidos durante las llamadas, y el SID se suelta al acabar.
    let found = unsafe {
        if ConvertStringSidToSidW(wide(sid).as_ptr(), &mut binary) == 0 {
            return sid.to_owned();
        }
        let found = LookupAccountSidW(
            null(),
            binary,
            name.as_mut_ptr(),
            &mut name_size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        );
        LocalFree(binary);
        found != 0
    };
    match found {
        true => format!(r"{}\{}", until_null(&domain), until_null(&name)),
        false => sid.to_owned(),
    }
}

/// Quién y cuándo, para una línea.
fn describe(time: u64, program: &str, user: &str) -> String {
    if time == 0 {
        return match program {
            FACTORY => "viene con mi-os".to_owned(),
            _ => "no se sabe".to_owned(),
        };
    }
    let program = match program {
        "" => "programa desconocido",
        known => known,
    };
    let user = match user {
        "" => "usuario desconocido".to_owned(),
        sid => account(sid),
    };
    format!("{}  {program}  {user}", date(time))
}

/// Las dos líneas de una clave o, si se da su nombre, de un valor.
fn show(
    query: Query,
    key: &Opened,
    name: Option<&[u16]>,
    indent: &str,
) -> std::result::Result<(), u32> {
    let (mut times, mut texts, mut size) = ([0; 2], vec![0; 1024], 1024);
    let name = name.map_or(null(), <[u16]>::as_ptr);
    loop {
        // SAFETY: el nombre acaba en nulo, y el tamaño es el del búfer.
        match unsafe { query(key.0, name, &mut times, texts.as_mut_ptr(), &mut size) } {
            0 => break,
            // Otro programa puede cambiarlo entre medias por uno todavía más largo.
            MORE_DATA => texts.resize(size as usize, 0),
            code => return Err(code),
        }
    }
    let mut texts = texts.split(|&c| c == 0).map(String::from_utf16_lossy);
    let mut next = || texts.next().unwrap_or_default();
    let programs = [next(), next()];
    let users = [next(), next()];
    for (at, what) in ["creación:    ", "último cambio:"].into_iter().enumerate() {
        let author = describe(times[at], &programs[at], &users[at]);
        say!("{indent}{what:<15}{author}");
    }
    Ok(())
}

/// Una clave con sus valores y, si se pide, con las de dentro.
fn show_key(query: Query, key: &Opened, path: &str, deep: bool) -> std::result::Result<(), u32> {
    say!("");
    say!("{path}");
    show(query, key, None, "  ")?;
    for name in values(key)? {
        match until_null(&name) {
            empty if empty.is_empty() => say!("    (predeterminado)"),
            text => say!("    {text}"),
        }
        match show(query, key, Some(&name), "      ") {
            // Lo han borrado mientras tanto.
            Err(FILE_NOT_FOUND) => {}
            other => other?,
        }
    }
    for name in deep.then(|| children(key)).transpose()?.unwrap_or_default() {
        let name = until_null(&name);
        match open(key.0, &name) {
            Ok(child) => show_key(query, &child, &format!(r"{path}\{name}"), deep)?,
            Err(FILE_NOT_FOUND) => {}
            Err(code) => return Err(code),
        }
    }
    Ok(())
}

/// La clave predefinida con la que empieza una ruta, su nombre entero y lo que sigue.
fn split(path: &str) -> Result<(Key, &'static str, &str)> {
    const ROOTS: [(&str, &str, Key); 4] = [
        ("HKCR", "HKEY_CLASSES_ROOT", 0x8000_0000),
        ("HKCU", "HKEY_CURRENT_USER", 0x8000_0001),
        ("HKLM", "HKEY_LOCAL_MACHINE", 0x8000_0002),
        ("HKU", "HKEY_USERS", 0x8000_0003),
    ];
    let (root, rest) = path.split_once('\\').unwrap_or((path, ""));
    let same = |name: &str| name.eq_ignore_ascii_case(root);
    let known = ROOTS
        .into_iter()
        .find(|(short, long, _)| same(short) || same(long));
    let (_, name, key) = known
        .ok_or_else(|| failure(1, format!("«{path}» no empieza por HKLM, HKCU, HKCR o HKU")))?;
    Ok((key, name, rest.trim_matches('\\')))
}

pub fn list(arguments: &[String]) -> Result {
    let (mut path, mut value, mut deep) = (None, None, false);
    let mut words = arguments.iter();
    while let Some(word) = words.next() {
        match word.to_lowercase().as_str() {
            "/?" => {
                USAGE.lines().for_each(|line| say!("{line}"));
                return Ok(());
            }
            "/s" => deep = true,
            "/ve" => value = Some(String::new()),
            "/v" => value = Some(words.next().ok_or("falta el nombre tras /v")?.clone()),
            option if option.starts_with('/') => {
                return Err(format!("opción no válida: «{word}»; con /? se explica").into());
            }
            _ if path.is_some() => return Err(format!("sobra «{word}»").into()),
            // En brush es más cómodo con `/`, pero un nombre también puede llevarla.
            _ if word.contains('\\') => path = Some(word.clone()),
            _ => path = Some(word.replace('/', "\\")),
        }
    }
    let path = path.ok_or(USAGE)?;
    if deep && value.is_some() {
        return Err("/s no vale con /v ni con /ve".into());
    }
    let query = find_query()?;
    let (root, name, rest) = split(&path)?;
    let full: Vec<&str> = iter::once(name)
        .chain((!rest.is_empty()).then_some(rest))
        .collect();
    let full = full.join("\\");
    let key = open(root, rest).map_err(|code| failed(&full, code))?;
    match value {
        None => show_key(query, &key, &full, deep).map_err(|code| failed(&full, code)),
        Some(value) => {
            let name = wide(&value);
            show(query, &key, Some(&name), "")
                .map_err(|code| failed(&format!("el valor «{value}» de {full}"), code))
        }
    }
}
