//! `CryptProtectData`: guardar un secreto cifrado sin tener que guardar la clave. Hay una
//! del usuario y otra del equipo, cada una en su archivo.
//!
//! El disco no tiene permisos, así que quien pueda leer ese archivo puede leer los
//! secretos: esto protege de quien se lleve solo los datos, no de quien se lleve el disco.

use crate::bcrypt::{self, Kind, Mode, Secret, keyed};
use crate::memory::local;
use crate::{Blob, Bool, Result, error, file, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateDirectoryW(path: *const u16, security: u64) -> i32;
    fn DeleteFileW(path: *const u16) -> i32;
    fn GetCurrentProcessId() -> u32;
    fn GetEnvironmentVariableW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
}

const KEY: usize = 32;
type Key = [u8; KEY];

fn with_nul(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// La clave del usuario o la del equipo. La primera vez se inventa.
fn master(of_machine: bool) -> Result<Key> {
    static KNOWN: Lock<[Option<Key>; 2]> = Lock::new([None; 2]);
    let mut known = KNOWN.lock();
    if let Some(key) = known[of_machine as usize] {
        return Ok(key);
    }
    let key = match of_machine {
        true => read_or_make("SystemDrive", &["ProgramData"]),
        false => read_or_make("USERPROFILE", &["AppData", "Roaming"]),
    }?;
    known[of_machine as usize] = Some(key);
    Ok(key)
}

fn read_or_make(variable: &str, folders: &[&str]) -> Result<Key> {
    let mut folder = [0u16; 260];
    // SAFETY: cabe lo que se dice.
    let length = unsafe {
        let name = with_nul(variable);
        GetEnvironmentVariableW(name.as_ptr(), folder.as_mut_ptr(), folder.len() as u32) as usize
    };
    if length == 0 || length >= folder.len() {
        return Err(error::FILE_NOT_FOUND);
    }
    let mut folder = String::from_utf16_lossy(&folder[..length]);
    for part in folders.iter().chain(&["Microsoft", "Protect"]) {
        folder = alloc::format!("{folder}\\{part}");
        // SAFETY: el texto acaba en nulo. Si ya está, mejor.
        unsafe { CreateDirectoryW(with_nul(&folder).as_ptr(), 0) };
    }
    let path = with_nul(&alloc::format!("{folder}\\clave.bin"));
    let read = || {
        // SAFETY: igual que arriba.
        let data = unsafe { file::read(path.as_ptr()) }?;
        Key::try_from(&data[..]).ok()
    };
    if let Some(key) = read() {
        return Ok(key);
    }
    let mut key = [0; KEY];
    bcrypt::random(&mut key);
    // Se escribe aparte y se le pone el nombre al final: así nadie lee media clave, y si
    // otro programa se adelanta vale la suya.
    // SAFETY: los textos acaban en nulo.
    unsafe {
        let new = with_nul(&alloc::format!(
            "{folder}\\clave-{}.tmp",
            GetCurrentProcessId()
        ));
        file::write(&new, &key)?;
        if MoveFileExW(new.as_ptr(), path.as_ptr(), 0) == 0 {
            DeleteFileW(new.as_ptr());
        }
    }
    read().ok_or(error::INVALID_DATA)
}

/// Lo que va delante: la versión y quién lo ha cifrado, como en Windows, y después lo de
/// aquí.
const START: [u8; 20] = [
    1, 0, 0, 0, 0xD0, 0x8C, 0x9D, 0xDF, 0x01, 0x15, 0xD1, 0x11, 0x8C, 0x7A, 0x00, 0xC0, 0x4F, 0xC2,
    0x97, 0xEB,
];
const OF_MACHINE: u32 = 4;
const SALT: usize = 32;
const BLOCK: usize = 16;
/// El resumen con clave que va al final.
const SEAL: usize = 32;

/// Una clave para cifrar y otra para el resumen, distintas para cada secreto.
fn keys(master: &Key, salt: &[u8], entropy: &[u8]) -> (Key, Key) {
    let both = keyed(Kind::Sha512, master, &[salt, entropy]);
    let (mut first, mut second) = ([0; KEY], [0; KEY]);
    first.copy_from_slice(&both[..KEY]);
    second.copy_from_slice(&both[KEY..]);
    (first, second)
}

fn protect(data: &[u8], description: &[u8], entropy: &[u8], flags: u32) -> Result<Vec<u8>> {
    let mut salt = [0; SALT];
    bcrypt::random(&mut salt);
    let of_machine = flags & OF_MACHINE;
    let (key, seal) = keys(&master(of_machine != 0)?, &salt, entropy);
    let mut body = (description.len() as u32).to_le_bytes().to_vec();
    body.extend(description);
    body.extend(data);
    // El último bloque se rellena con cuántos bytes sobran.
    let padding = BLOCK - body.len() % BLOCK;
    body.resize(body.len() + padding, padding as u8);
    let secret = Secret::new(&key).ok_or(error::INVALID_DATA)?;
    // La clave no se repite, así que puede empezar siempre igual.
    secret.blocks(Mode::Cbc, &mut [0; BLOCK], &mut body, true);
    let mut whole = [&START[..], &of_machine.to_le_bytes(), &salt, &body].concat();
    let end = keyed(Kind::Sha256, &seal, &[&whole]);
    whole.extend(end);
    Ok(whole)
}

/// Lo que se guardó, y su descripción.
fn unprotect(whole: &[u8], entropy: &[u8]) -> Option<Result<(Vec<u8>, Vec<u8>)>> {
    let (whole, end) = whole.split_at_checked(whole.len().checked_sub(SEAL)?)?;
    let rest = whole.strip_prefix(&START)?;
    let (flags, rest) = rest.split_first_chunk::<4>()?;
    let (salt, body) = rest.split_at_checked(SALT)?;
    let master = match master(u32::from_le_bytes(*flags) & OF_MACHINE != 0) {
        Ok(master) => master,
        Err(error) => return Some(Err(error)),
    };
    let (key, seal) = keys(&master, salt, entropy);
    let right = keyed(Kind::Sha256, &seal, &[whole]);
    // Sin parar en el primero que no coincida, que diría por dónde va.
    let differences = right.iter().zip(end).fold(0, |all, (a, b)| all | (a ^ b));
    if differences != 0 || body.is_empty() || !body.len().is_multiple_of(BLOCK) {
        return None;
    }
    let mut body = body.to_vec();
    Secret::new(&key)?.blocks(Mode::Cbc, &mut [0; BLOCK], &mut body, false);
    let padding = *body.last()? as usize;
    body.truncate(body.len().checked_sub(padding)?);
    let (length, rest) = body.split_first_chunk::<4>()?;
    let (description, data) = rest.split_at_checked(u32::from_le_bytes(*length) as usize)?;
    Some(Ok((data.to_vec(), description.to_vec())))
}

unsafe fn optional<'a>(blob: *const Blob) -> &'a [u8] {
    // SAFETY: lo garantiza quien llama.
    unsafe { blob.as_ref().map_or(&[], |blob| blob.bytes()) }
}

/// Nunca pregunta nada al usuario.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptProtectData(
    data: *const Blob,
    description: *const u16,
    entropy: *const Blob,
    _reserved: u64,
    _prompt: u64,
    flags: u32,
    target: *mut Blob,
) -> Bool {
    if data.is_null() || target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut text = Vec::new();
        if !description.is_null() {
            let units = (0..).map(|at| description.add(at).read_unaligned());
            text.extend(
                units
                    .take_while(|&unit| unit != 0)
                    .flat_map(u16::to_le_bytes),
            );
        }
        let done = protect((*data).bytes(), &text, optional(entropy), flags);
        finish(done.map(|whole| {
            *target = Blob {
                size: whole.len() as u32,
                data: local(&whole),
            }
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptUnprotectData(
    data: *const Blob,
    description: *mut *mut u8,
    entropy: *const Blob,
    _reserved: u64,
    _prompt: u64,
    _flags: u32,
    target: *mut Blob,
) -> Bool {
    if data.is_null() || target.is_null() {
        return finish(Err(error::INVALID_PARAMETER));
    }
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let done = unprotect((*data).bytes(), optional(entropy));
        finish(
            done.unwrap_or(Err(error::INVALID_DATA))
                .map(|(plain, text)| {
                    *target = Blob {
                        size: plain.len() as u32,
                        data: local(&plain),
                    };
                    if !description.is_null() {
                        *description = local(&[&text[..], &[0, 0]].concat());
                    }
                }),
        )
    }
}

/// Lo mismo sin sitio donde dejar otra cosa: solo para actualizar la clave, que no cambia.
#[unsafe(no_mangle)]
pub extern "system" fn CryptUpdateProtectedState(
    _owner: u64,
    _password: u64,
    _flags: u32,
    succeeded: *mut u32,
    failed: *mut u32,
) -> Bool {
    for number in [succeeded, failed] {
        if !number.is_null() {
            // SAFETY: lo garantiza quien llama.
            unsafe { *number = 0 };
        }
    }
    finish(Ok(()))
}

// --- Datos en la memoria ---

/// Bloques enteros, en su sitio. La clave es de este proceso o del usuario.
unsafe fn in_memory(data: *mut u8, size: u32, flags: u32, encrypts: bool) -> Result {
    const FOR_OTHERS: u32 = 1;
    const FOR_USER: u32 = 2;
    static OWN: Lock<Option<Key>> = Lock::new(None);
    if data.is_null() || size == 0 || !(size as usize).is_multiple_of(BLOCK) {
        return Err(error::INVALID_PARAMETER);
    }
    let key = match flags {
        FOR_OTHERS | FOR_USER => {
            let master = master(flags == FOR_OTHERS)?;
            keys(&master, b"memoria", &[]).0
        }
        _ => *OWN.lock().get_or_insert_with(|| {
            let mut key = [0; KEY];
            bcrypt::random(&mut key);
            key
        }),
    };
    // SAFETY: lo garantiza quien llama.
    let data = unsafe { core::slice::from_raw_parts_mut(data, size as usize) };
    let secret = Secret::new(&key).ok_or(error::INVALID_DATA)?;
    secret.blocks(Mode::Cbc, &mut [0; BLOCK], data, encrypts);
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptProtectMemory(data: *mut u8, size: u32, flags: u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    finish(unsafe { in_memory(data, size, flags, true) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CryptUnprotectMemory(data: *mut u8, size: u32, flags: u32) -> Bool {
    // SAFETY: lo garantiza quien llama.
    finish(unsafe { in_memory(data, size, flags, false) })
}
