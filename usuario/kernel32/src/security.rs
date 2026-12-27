//! Permisos y usuarios de `advapi32`. En mi-os no hay: el disco es FAT, y Windows
//! dice de los archivos de un disco así que son de todos y que todos pueden todo.
//! El proceso se describe como el de un administrador, porque nada se le niega.

use crate::file::GetFileAttributesW;
use crate::memory::{LocalAlloc, LocalFree};
use crate::process::{CreateProcessW, ProcessInformation, StartupInfo};
use crate::sync::CreateEventW;
use crate::text::{copy_text, pointer, to_wide, wide};
use crate::{Bool, FALSE, SetLastError, TRUE, error, fail};
use alloc::vec::Vec;
use comun::nt::Status;
use core::{ptr, slice};

// --- Identificadores (`SID`) ---

/// Versión, cuántos números, la autoridad y los números, de cuatro bytes.
const HEADER: usize = 8;
const MAX_NUMBERS: u8 = 15;

/// `S-1-1-0`: todos.
const EVERYONE: &[u8] = &[1, 1, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
/// `S-1-5-32-544`: los administradores.
const ADMINISTRATORS: &[u8] = &[1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 0x20, 2, 0, 0];
/// El único usuario.
pub const USER_TEXT: &str = "S-1-5-21-0-0-0-1000";
/// Lo mismo, como lo quieren las funciones.
pub const USER: &[u8] = &[
    1, 5, 0, 0, 0, 0, 0, 5, 21, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xE8, 3, 0, 0,
];

unsafe fn bytes<'a>(sid: *const u8) -> &'a [u8] {
    unsafe { slice::from_raw_parts(sid, GetLengthSid(sid) as usize) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidLengthRequired(numbers: u8) -> u32 {
    HEADER as u32 + numbers as u32 * 4
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLengthSid(sid: *const u8) -> u32 {
    GetSidLengthRequired(unsafe { *sid.add(1) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsValidSid(sid: *const u8) -> Bool {
    let valid = !sid.is_null() && unsafe { *sid == 1 && *sid.add(1) <= MAX_NUMBERS };
    valid as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EqualSid(a: *const u8, b: *const u8) -> Bool {
    unsafe { (bytes(a) == bytes(b)) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopySid(size: u32, target: *mut u8, sid: *const u8) -> Bool {
    let sid = unsafe { bytes(sid) };
    if (size as usize) < sid.len() {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { target.copy_from_nonoverlapping(sid.as_ptr(), sid.len()) };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidIdentifierAuthority(sid: *mut u8) -> *mut u8 {
    sid.wrapping_add(2)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidSubAuthorityCount(sid: *mut u8) -> *mut u8 {
    sid.wrapping_add(1)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSidSubAuthority(sid: *mut u8, index: u32) -> *mut u8 {
    sid.wrapping_add(HEADER + index as usize * 4)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSid(
    sid: *mut u8,
    authority: *const u8,
    numbers: u8,
) -> Bool {
    if numbers > MAX_NUMBERS {
        return fail(error::INVALID_PARAMETER);
    }
    unsafe {
        sid.write_bytes(0, GetSidLengthRequired(numbers) as usize);
        *sid = 1;
        *sid.add(1) = numbers;
        sid.add(2).copy_from_nonoverlapping(authority, 6);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AllocateAndInitializeSid(
    authority: *const u8,
    count: u8,
    n0: u32,
    n1: u32,
    n2: u32,
    n3: u32,
    n4: u32,
    n5: u32,
    n6: u32,
    n7: u32,
    target: *mut *mut u8,
) -> Bool {
    let numbers = [n0, n1, n2, n3, n4, n5, n6, n7];
    let Some(numbers) = numbers.get(..count as usize) else {
        return fail(error::INVALID_PARAMETER);
    };
    let sid = LocalAlloc(0, GetSidLengthRequired(count) as usize);
    if sid.is_null() {
        return FALSE;
    }
    unsafe {
        InitializeSid(sid, authority, count);
        let start = sid.add(HEADER).cast::<u32>();
        start.copy_from_nonoverlapping(numbers.as_ptr(), numbers.len());
        *target = sid;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FreeSid(sid: *mut u8) -> u64 {
    unsafe { LocalFree(sid) as u64 }
}

/// Los de `WELL_KNOWN_SID_TYPE` que tienen sentido aquí.
fn well_known(kind: u32) -> Option<&'static [u8]> {
    match kind {
        1 => Some(EVERYONE),
        26 => Some(ADMINISTRATORS),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWellKnownSid(
    kind: u32,
    _domain: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    let Some(sid) = well_known(kind) else {
        return fail(error::INVALID_PARAMETER);
    };
    unsafe { give(sid, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsWellKnownSid(sid: *const u8, kind: u32) -> Bool {
    (well_known(kind) == Some(unsafe { bytes(sid) })) as Bool
}

/// Copia unos datos si caben. El tamaño entra y sale por `size`.
unsafe fn give(data: &[u8], target: *mut u8, size: *mut u32) -> Bool {
    let needed = data.len() as u32;
    unsafe {
        let room = size.replace(needed);
        if target.is_null() || room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountSidW(
    _system: *const u16,
    sid: *const u8,
    name: *mut u16,
    name_size: *mut u32,
    domain: *mut u16,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    const NONE_MAPPED: u32 = 1332;
    let (found, group, number) = match unsafe { bytes(sid) } {
        sid if sid == EVERYONE => ("Everyone", "", 5),
        sid if sid == ADMINISTRATORS => ("Administrators", "BUILTIN", 4),
        sid if sid == USER => (crate::other::USER, "MI-OS", 1),
        _ => return fail(NONE_MAPPED),
    };
    let mut fits = true;
    for (text, target, size) in [(found, name, name_size), (group, domain, domain_size)] {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let room = if target.is_null() { 0 } else { *size };
            *size = copy_text(&text, target, room);
            fits &= *size < room;
        }
    }
    if !fits {
        return fail(error::INSUFFICIENT_BUFFER);
    }
    unsafe { *kind = number };
    TRUE
}

/// Al revés: quién es el de ese nombre, con su equipo delante o no.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountNameW(
    _system: *const u16,
    name: *const u16,
    sid: *mut u8,
    size: *mut u32,
    domain: *mut u16,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    const NONE_MAPPED: u32 = 1332;
    let name = alloc::string::String::from_utf16_lossy(unsafe { wide(name) });
    let name = name.rsplit('\\').next().unwrap_or_default();
    let known = [
        ("Everyone", "", EVERYONE, 5),
        ("Administrators", "BUILTIN", ADMINISTRATORS, 4),
        (crate::other::USER, "MI-OS", USER, 1),
    ];
    let found = known.into_iter().find(|k| k.0.eq_ignore_ascii_case(name));
    let Some((_, group, id, number)) = found else {
        return fail(NONE_MAPPED);
    };
    let group: Vec<u16> = group.encode_utf16().collect();
    unsafe {
        let room = if domain.is_null() { 0 } else { *domain_size };
        *domain_size = copy_text(&group, domain, room);
        let fits = *domain_size < room;
        if give(id, sid, size) == 0 || !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        *kind = number;
    }
    TRUE
}

// --- Permisos de los archivos ---

const OWNER: u32 = 1;
const GROUP: u32 = 2;

/// `SECURITY_DESCRIPTOR`: el dueño y las listas de permisos. Que no haya lista
/// quiere decir que todo está permitido.
#[repr(C)]
struct Descriptor {
    revision: u8,
    fill: u8,
    control: u16,
    owner: *mut u8,
    group: *mut u8,
    audit: u64,
    list: u64,
    /// No es de Windows: donde apuntan el dueño y el grupo.
    sid: [u8; 12],
}

const LIST_PRESENT: u16 = 4;

/// Devuelve el código de error, y un bloque que se suelta con `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityInfo(
    _handle: u64,
    _kind: u32,
    wanted: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    list: *mut u64,
    audit: *mut u64,
    descriptor: *mut u64,
) -> u32 {
    let block: *mut Descriptor = LocalAlloc(0, size_of::<Descriptor>()).cast();
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    unsafe {
        let sid = (&raw mut (*block).sid).cast::<u8>();
        let asked = |flag| {
            if wanted & flag != 0 {
                sid
            } else {
                ptr::null_mut()
            }
        };
        block.write(Descriptor {
            revision: 1,
            fill: 0,
            control: LIST_PRESENT,
            owner: asked(OWNER),
            group: asked(GROUP),
            audit: 0,
            list: 0,
            sid: [0; 12],
        });
        sid.copy_from_nonoverlapping(EVERYONE.as_ptr(), EVERYONE.len());
        for (target, value) in [(owner, (*block).owner), (group, (*block).group)] {
            if !target.is_null() {
                *target = value;
            }
        }
        for (target, value) in [(list, 0), (audit, 0), (descriptor, block as u64)] {
            if !target.is_null() {
                *target = value;
            }
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    wanted: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    list: *mut u64,
    audit: *mut u64,
    descriptor: *mut u64,
) -> u32 {
    unsafe {
        if GetFileAttributesW(name) == u32::MAX {
            return crate::GetLastError();
        }
        GetSecurityInfo(0, kind, wanted, owner, group, list, audit, descriptor)
    }
}

/// `GENERIC_MAPPING`: qué significan leer, escribir, ejecutar y todo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapGenericMask(access: *mut u32, mapping: *const [u32; 4]) {
    unsafe {
        for (index, meaning) in (*mapping).iter().enumerate() {
            let generic = 1 << (31 - index);
            if *access & generic != 0 {
                *access = *access & !generic | meaning;
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessCheck(
    _descriptor: u64,
    _token: u64,
    wanted: u32,
    mapping: *const [u32; 4],
    _privileges: u64,
    _privileges_size: *mut u32,
    granted: *mut u32,
    result: *mut Bool,
) -> Bool {
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    unsafe {
        *granted = match wanted & MAXIMUM_ALLOWED {
            0 => wanted,
            _ => (*mapping)[3],
        };
        *result = TRUE;
    }
    TRUE
}

/// `TRUSTEE` que se identifica con un `SID`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildTrusteeWithSidW(trustee: *mut u64, sid: u64) {
    // Otro, operación, forma (cero: es un `SID`), tipo y a quién.
    unsafe { trustee.copy_from_nonoverlapping([0, 0, 0, sid].as_ptr(), 4) };
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEffectiveRightsFromAclW(
    _list: u64,
    _trustee: u64,
    rights: *mut u32,
) -> u32 {
    const FILE_ALL_ACCESS: u32 = 0x001F_01FF;
    unsafe { *rights = FILE_ALL_ACCESS };
    0
}

// --- Credenciales del proceso ---

/// Hace falta un objeto que se pueda cerrar; de él no se usa nada.
unsafe fn new_token(target: *mut u64) -> Bool {
    let token = unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) };
    unsafe { *target = token };
    (token != 0) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenProcessToken(
    _process: u64,
    _access: u32,
    token: *mut u64,
) -> Bool {
    unsafe { new_token(token) }
}

/// Ningún hilo tiene unas suyas hasta que las pide con `ImpersonateSelf`, y da igual
/// distinguirlo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenThreadToken(
    _thread: u64,
    _access: u32,
    _own: Bool,
    token: *mut u64,
) -> Bool {
    unsafe { new_token(token) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateToken(_token: u64, _level: u32, copy: *mut u64) -> Bool {
    unsafe { new_token(copy) }
}

#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateSelf(_level: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn RevertToSelf() -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CheckTokenMembership(
    _token: u64,
    sid: *const u8,
    member: *mut Bool,
) -> Bool {
    let sid = unsafe { bytes(sid) };
    unsafe { *member = [EVERYONE, ADMINISTRATORS, USER].contains(&sid) as Bool };
    TRUE
}

/// `TOKEN_GROUPS`: cuántos, un puntero y unas opciones para cada uno, y detrás los
/// identificadores. `at` es dónde quedará.
fn groups(at: u64) -> Vec<u8> {
    const GROUPS: [&[u8]; 2] = [EVERYONE, ADMINISTRATORS];
    /// Obligatorio, puesto de origen y en uso.
    const ENABLED: u64 = 7;
    let mut data = (GROUPS.len() as u64).to_le_bytes().to_vec();
    let mut next = at + 8 + 16 * GROUPS.len() as u64;
    for group in GROUPS {
        data.extend(next.to_le_bytes());
        data.extend(ENABLED.to_le_bytes());
        next += group.len() as u64;
    }
    data.extend(GROUPS.concat());
    data
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTokenInformation(
    _token: u64,
    class: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const TOKEN_USER: u32 = 1;
    const TOKEN_GROUPS: u32 = 2;
    const TOKEN_OWNER: u32 = 4;
    const TOKEN_PRIMARY_GROUP: u32 = 5;
    const TOKEN_ELEVATION_TYPE: u32 = 18;
    const TOKEN_ELEVATION: u32 = 20;
    // En los tres primeros, un puntero al identificador, que va detrás.
    let start = match class {
        TOKEN_USER => 16,
        TOKEN_OWNER | TOKEN_PRIMARY_GROUP => 8,
        TOKEN_GROUPS | TOKEN_ELEVATION_TYPE | TOKEN_ELEVATION => 0,
        _ => return fail(error::NOT_SUPPORTED),
    };
    let data = if class == TOKEN_GROUPS {
        groups(target as u64)
    } else if start == 0 {
        1u32.to_le_bytes().to_vec()
    } else {
        let mut data = alloc::vec![0; start];
        data[..8].copy_from_slice(&(target.wrapping_add(start) as u64).to_le_bytes());
        data.extend_from_slice(USER);
        data
    };
    let mut room = size;
    let answer = unsafe { give(&data, target, &mut room) };
    if !needed.is_null() {
        unsafe { *needed = room };
    }
    answer
}

/// No hay privilegios que dar: funciona, pero avisa de que faltan, como Windows a
/// quien no los tiene.
#[unsafe(no_mangle)]
pub extern "system" fn AdjustTokenPrivileges(
    _token: u64,
    _disable: Bool,
    _new: u64,
    _size: u32,
    _old: u64,
    _needed: u64,
) -> Bool {
    const NOT_ALL_ASSIGNED: u32 = 1300;
    SetLastError(NOT_ALL_ASSIGNED);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn LookupPrivilegeValueW(_system: u64, _name: u64, _value: u64) -> Bool {
    const NO_SUCH_PRIVILEGE: u32 = 1313;
    fail(NO_SUCH_PRIVILEGE)
}

#[unsafe(no_mangle)]
pub extern "system" fn LookupPrivilegeValueA(system: u64, name: u64, value: u64) -> Bool {
    LookupPrivilegeValueW(system, name, value)
}

/// `S-1-5-…`, en un bloque que se suelta con `LocalFree`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ConvertSidToStringSidW(
    sid: *const u8,
    target: *mut *mut u16,
) -> Bool {
    let sid = unsafe { bytes(sid) };
    let authority = sid[2..8].iter().fold(0u64, |all, &b| all << 8 | b as u64);
    // Si no cabe en 32 bits, va en hexadecimal.
    let mut text = match u32::try_from(authority) {
        Ok(authority) => alloc::format!("S-{}-{authority}", sid[0]),
        Err(_) => alloc::format!("S-{}-{authority:#X}", sid[0]).replace("0X", "0x"),
    };
    for number in sid[HEADER..].as_chunks::<4>().0 {
        text += &alloc::format!("-{}", u32::from_le_bytes(*number));
    }
    let text: Vec<u16> = text.encode_utf16().collect();
    let block: *mut u16 = LocalAlloc(0, (text.len() + 1) * 2).cast();
    if block.is_null() {
        return FALSE;
    }
    unsafe {
        copy_text(&text, block, text.len() as u32 + 1);
        *target = block;
    }
    TRUE
}

/// Aquí los permisos no se pueden guardar.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityW(
    name: *const u16,
    _what: u32,
    _descriptor: u64,
) -> Bool {
    if unsafe { wide(name).is_empty() || GetFileAttributesW(name) == u32::MAX } {
        return FALSE;
    }
    fail(error::NOT_SUPPORTED)
}

/// Lo mismo, con el código de error como resultado.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedSecurityInfoW(
    name: *const u16,
    _kind: u32,
    what: u32,
    _owner: u64,
    _group: u64,
    _list: u64,
    _audit: u64,
) -> u32 {
    unsafe { SetFileSecurityW(name, what, 0) };
    crate::GetLastError()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorControl(
    descriptor: *const u8,
    control: *mut u16,
    revision: *mut u32,
) -> Bool {
    let descriptor: *const Descriptor = descriptor.cast();
    unsafe {
        *control = (&raw const (*descriptor).control).read();
        *revision = (&raw const (*descriptor).revision).read() as u32;
    }
    TRUE
}

/// Quien está al otro lado de la tubería es siempre el mismo usuario.
#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateNamedPipeClient(_pipe: u64) -> Bool {
    TRUE
}

// Un programa puede preparar permisos para lo que crea, aunque no se vayan a usar.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InitializeSecurityDescriptor(
    descriptor: *mut u8,
    revision: u32,
) -> Bool {
    /// Sin nuestro añadido.
    const SIZE: usize = 40;
    const UNKNOWN_REVISION: u32 = 1305;
    if revision != 1 {
        return fail(UNKNOWN_REVISION);
    }
    unsafe {
        descriptor.write_bytes(0, SIZE);
        *descriptor = revision as u8;
    }
    TRUE
}

/// Como `GetSecurityInfo`, en un solo bloque que da el programa: en vez de punteros lleva
/// posiciones.
pub unsafe fn describe(wanted: u32, target: *mut u8, size: u32, needed: *mut u32) -> Bool {
    const SELF_RELATIVE: u16 = 0x8000;
    const START: u32 = 20;
    let asked = |flag| if wanted & flag != 0 { START } else { 0 };
    let mut data = alloc::vec![1, 0];
    data.extend((SELF_RELATIVE | LIST_PRESENT).to_le_bytes());
    for position in [asked(OWNER), asked(GROUP), 0, 0] {
        data.extend(position.to_le_bytes());
    }
    data.extend(EVERYONE);
    unsafe {
        *needed = size;
        give(&data, target, needed)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityW(
    name: *const u16,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe {
        if GetFileAttributesW(name) == u32::MAX {
            return FALSE;
        }
        describe(wanted, target, size, needed)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityA(
    name: *const u8,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe {
        let name = to_wide(name);
        GetFileSecurityW(pointer(&name), wanted, target, size, needed)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKernelObjectSecurity(
    _object: u64,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe { describe(wanted, target, size, needed) }
}

// Tampoco se pueden guardar los de lo demás.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityA(
    name: *const u8,
    what: u32,
    descriptor: u64,
) -> Bool {
    unsafe {
        let name = to_wide(name);
        SetFileSecurityW(pointer(&name), what, descriptor)
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetKernelObjectSecurity(_object: u64, _what: u32, _descriptor: u64) -> Bool {
    fail(error::NOT_SUPPORTED)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetSecurityInfo(
    _object: u64,
    _kind: u32,
    _what: u32,
    _owner: u64,
    _group: u64,
    _list: u64,
    _audit: u64,
) -> u32 {
    error::NOT_SUPPORTED
}

/// Juntaría unos permisos en un descriptor, que tampoco se podría guardar.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildSecurityDescriptorW(
    _owner: u64,
    _group: u64,
    _count: u32,
    _entries: u64,
    _audit_count: u32,
    _audit_entries: u64,
    _old: u64,
    size: *mut u32,
    target: *mut u64,
) -> u32 {
    unsafe { (*size, *target) = (0, 0) };
    error::NOT_SUPPORTED
}

/// `EXPLICIT_ACCESS_W`: qué permisos, si se dan o se quitan, a qué se extienden y a quién,
/// que es un `TRUSTEE`.
#[repr(C)]
pub struct Access {
    pub rights: u32,
    pub mode: u32,
    pub inheritance: u32,
    pub trustee: [u64; 4],
}

/// Con el nombre de quien los recibe.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildExplicitAccessWithNameW(
    target: *mut Access,
    name: u64,
    rights: u32,
    mode: u32,
    inheritance: u32,
) {
    /// Va en la mitad alta: la baja es la operación.
    const IS_NAME: u64 = 1 << 32;
    unsafe {
        *target = Access {
            rights,
            mode,
            inheritance,
            trustee: [0, IS_NAME, 0, name],
        };
    }
}

/// Copia el resultado en letras de un byte, con el tamaño en `size`.
unsafe fn give_narrow(text: &[u16], target: *mut u8, size: *mut u32) -> bool {
    let text = alloc::string::String::from_utf16_lossy(text);
    unsafe {
        let room = if target.is_null() { 0 } else { *size };
        *size = copy_text(text.as_bytes(), target, room);
        *size < room
    }
}

/// Los nombres de aquí son todos más cortos.
const LONGEST: usize = 64;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountSidA(
    _system: *const u8,
    sid: *const u8,
    name: *mut u8,
    name_size: *mut u32,
    domain: *mut u8,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    let (mut found, mut group) = ([0; LONGEST], [0; LONGEST]);
    let (mut length, mut group_length) = (LONGEST as u32, LONGEST as u32);
    unsafe {
        let (found_at, group_at) = (found.as_mut_ptr(), group.as_mut_ptr());
        let none = ptr::null();
        if LookupAccountSidW(
            none,
            sid,
            found_at,
            &mut length,
            group_at,
            &mut group_length,
            kind,
        ) == FALSE
        {
            return FALSE;
        }
        let fits = give_narrow(&found[..length as usize], name, name_size);
        if !give_narrow(&group[..group_length as usize], domain, domain_size) || !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupAccountNameA(
    _system: *const u8,
    name: *const u8,
    sid: *mut u8,
    size: *mut u32,
    domain: *mut u8,
    domain_size: *mut u32,
    kind: *mut u32,
) -> Bool {
    let (mut group, mut length) = ([0; LONGEST], LONGEST as u32);
    unsafe {
        let (mut found, mut found_size) = ([0; LONGEST], LONGEST as u32);
        let name = to_wide(name);
        let (id, group_at) = (found.as_mut_ptr(), group.as_mut_ptr());
        if LookupAccountNameW(
            ptr::null(),
            pointer(&name),
            id,
            &mut found_size,
            group_at,
            &mut length,
            kind,
        ) == FALSE
        {
            return FALSE;
        }
        let fits = give_narrow(&group[..length as usize], domain, domain_size);
        if give(&found[..found_size as usize], sid, size) == FALSE || !fits {
            return fail(error::INSUFFICIENT_BUFFER);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateTokenEx(
    _token: u64,
    _access: u32,
    _security: u64,
    _level: u32,
    _kind: u32,
    copy: *mut u64,
) -> Bool {
    unsafe { new_token(copy) }
}

/// Da igual con qué credenciales siga un hilo: todas son del mismo usuario.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadToken(_thread: *const u64, _token: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ImpersonateLoggedOnUser(token: u64) -> Bool {
    match token {
        0 => fail(error::INVALID_HANDLE),
        _ => TRUE,
    }
}

/// Unas credenciales con las que se pueda hacer menos. Aquí no se le niega nada a nadie, así
/// que decir que sí sería dar por encerrado a quien no lo está.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateRestrictedToken(
    _token: u64,
    _flags: u32,
    _disable_count: u32,
    _disable: u64,
    _delete_count: u32,
    _delete: u64,
    _restrict_count: u32,
    _restrict: u64,
    target: *mut u64,
) -> Bool {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    fail(error::NOT_SUPPORTED)
}

/// Ningún usuario tiene contraseña con la que entrar.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LogonUserW(
    _name: *const u16,
    _domain: *const u16,
    _password: *const u16,
    _kind: u32,
    _provider: u32,
    target: *mut u64,
) -> Bool {
    const LOGON_FAILURE: u32 = 1326;
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    fail(LOGON_FAILURE)
}

/// Con las credenciales de otro, que siempre es el mismo usuario.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessAsUserW(
    _token: u64,
    program: *const u16,
    line: *const u16,
    process_security: u64,
    thread_security: u64,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    unsafe {
        CreateProcessW(
            program,
            line,
            process_security,
            thread_security,
            inherit,
            flags,
            variables,
            directory,
            startup,
            result,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessWithTokenW(
    token: u64,
    _logon: u32,
    program: *const u16,
    line: *const u16,
    flags: u32,
    variables: *const u16,
    directory: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    unsafe {
        CreateProcessAsUserW(
            token, program, line, 0, 0, FALSE, flags, variables, directory, startup, result,
        )
    }
}

// --- La autoridad de seguridad (`Lsa*`), que no existe ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LsaOpenPolicy(
    _system: u64,
    _attributes: u64,
    _access: u32,
    target: *mut u64,
) -> Status {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    Status::NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaClose(_policy: u64) -> Status {
    Status::INVALID_HANDLE
}

/// No ha dado ninguna memoria que soltar.
#[unsafe(no_mangle)]
pub extern "system" fn LsaFreeMemory(_block: u64) -> Status {
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn LsaNtStatusToWinError(status: Status) -> u32 {
    // SAFETY: no tiene requisitos.
    unsafe { crate::native::RtlNtStatusToDosError(status) }
}
