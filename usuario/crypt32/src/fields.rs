//! Preguntas sobre los campos de un certificado: para qué vale, cuándo y de quién es.

use crate::certificate::{Certificate, Data, Extension, Info};
use crate::decode;
use crate::der::{self, Reader};
use crate::layout::Layout;
use crate::property::ENHANCED_USAGE;
use crate::store::{self, Store};
use crate::{Blob, Bool, GetSystemTimeAsFileTime, SetLastError, ansi, error, finish, keys};
use alloc::vec::Vec;
use core::{ptr, slice};

/// Para qué dice que vale. Sin decirlo, vale para todo: la lista va vacía y el error es
/// que no se ha encontrado.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetEnhancedKeyUsage(
    certificate: *const Certificate,
    flags: u32,
    target: *mut u8,
    size: *mut u32,
) -> Bool {
    const ONLY_EXTENSION: u32 = 2;
    const ONLY_PROPERTY: u32 = 4;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(certificate) = certificate.as_ref() else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        let data = &certificate.data;
        let own = (flags & ONLY_PROPERTY == 0).then(|| data.extension("2.5.29.37"));
        let own = own.flatten().map(decode::usages);
        let added = (flags & ONLY_EXTENSION == 0).then(|| data.properties.bytes(ENHANCED_USAGE));
        let added = added.flatten().map(|added| decode::usages(&added));
        let both = match (own, added) {
            // Lo que ha dejado el usuario de lo que permite el certificado.
            (Some(mut own), Some(added)) => {
                own.retain(|usage| added.contains(usage));
                Some(own)
            }
            (own, added) => own.or(added),
        };
        let known = both.is_some();
        if !known && flags & (ONLY_EXTENSION | ONLY_PROPERTY) != 0 {
            return finish(Err(error::NOT_FOUND));
        }
        let mut layout = Layout::default();
        decode::put_usages(&mut layout, &both.unwrap_or_default());
        let done = layout.give(target, size);
        if done != 0 {
            SetLastError(if known { 0 } else { error::NOT_FOUND });
        }
        done
    }
}

/// Los primeros bytes de la extensión que dice qué puede hacer la clave.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetIntendedKeyUsage(
    _encoding: u32,
    info: *const Info,
    target: *mut u8,
    size: u32,
) -> Bool {
    const KEY_USAGE: &[u8] = b"2.5.29.15";
    // SAFETY: lo garantiza quien llama.
    unsafe {
        target.write_bytes(0, size as usize);
        let extensions = extensions((*info).extension_count, (*info).extensions);
        let found = extensions.iter().find(|one| ansi(one.id) == KEY_USAGE);
        let bits = found.and_then(|one| Reader(one.value.bytes()).expect(der::BIT_STRING));
        let Some((_, bits)) = bits.and_then(|bits| bits.content.split_first()) else {
            // Sin error: el certificado no lo dice.
            SetLastError(0);
            return 0;
        };
        target.copy_from(bits.as_ptr(), bits.len().min(size as usize));
    }
    1
}

unsafe fn extensions<'a>(count: u32, list: *const Extension) -> &'a [Extension] {
    match list.is_null() {
        true => &[],
        // SAFETY: lo garantiza quien llama.
        false => unsafe { slice::from_raw_parts(list, count as usize) },
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindExtension(
    id: *const u8,
    count: u32,
    list: *const Extension,
) -> *const Extension {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut list = extensions(count, list).iter();
        list.find(|one| ansi(one.id) == ansi(id))
            .map_or(ptr::null(), ptr::from_ref)
    }
}

/// `CRYPT_ATTRIBUTE`.
#[repr(C)]
pub struct Attribute {
    id: *const u8,
    count: u32,
    values: *const Blob,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindAttribute(
    id: *const u8,
    count: u32,
    list: *const Attribute,
) -> *const Attribute {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut each = (0..count as usize).map(|at| list.add(at));
        each.find(|one| ansi((**one).id) == ansi(id))
            .unwrap_or(ptr::null())
    }
}

/// `CERT_NAME_INFO`: grupos de datos.
#[repr(C)]
pub struct NameInfo {
    pub count: u32,
    pub groups: *const Group,
}

#[repr(C)]
pub struct Group {
    pub count: u32,
    pub parts: *const Part,
}

/// `CERT_RDN_ATTR`.
#[repr(C)]
pub struct Part {
    pub id: *const u8,
    pub kind: u32,
    pub value: Blob,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertFindRDNAttr(id: *const u8, name: *const NameInfo) -> *const Part {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let groups = (0..(*name).count as usize).map(|at| &*(*name).groups.add(at));
        let mut parts =
            groups.flat_map(|group| (0..group.count as usize).map(|at| group.parts.add(at)));
        parts
            .find(|one| ansi((**one).id) == ansi(id))
            .unwrap_or(ptr::null())
    }
}

// --- Fechas ---

fn time([low, high]: [u32; 2]) -> u64 {
    (high as u64) << 32 | low as u64
}

/// -1 si aún no vale, 1 si ya no vale. Sin fecha se mira ahora.
unsafe fn validity(when: *const u64, info: &Info) -> i32 {
    let mut now = 0;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        match when.is_null() {
            true => GetSystemTimeAsFileTime(&mut now),
            false => now = when.read_unaligned(),
        }
    }
    match () {
        _ if now < time(info.not_before) => -1,
        _ if now > time(info.not_after) => 1,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifyTimeValidity(when: *const u64, info: *const Info) -> i32 {
    // SAFETY: lo garantiza quien llama.
    unsafe { validity(when, &*info) }
}

/// Si el de quien firma dura al menos lo que el firmado.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifyValidityNesting(
    subject: *const Info,
    issuer: *const Info,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    let (subject, issuer) = unsafe { (&*subject, &*issuer) };
    let starts = time(issuer.not_before) <= time(subject.not_before);
    (starts && time(issuer.not_after) >= time(subject.not_after)) as Bool
}

// --- Comparar ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCompareCertificateName(
    _encoding: u32,
    first: *const Blob,
    second: *const Blob,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { ((*first).bytes() == (*second).bytes()) as Bool }
}

/// Los ceros del final, que es la parte más importante, no cuentan.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCompareIntegerBlob(
    first: *const Blob,
    second: *const Blob,
) -> Bool {
    fn trimmed(number: &[u8]) -> &[u8] {
        let end = number.iter().rposition(|&byte| byte != 0);
        &number[..end.map_or(0, |end| end + 1)]
    }
    // SAFETY: lo garantiza quien llama.
    unsafe { (trimmed((*first).bytes()) == trimmed((*second).bytes())) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertCompareCertificate(
    _encoding: u32,
    first: *const Info,
    second: *const Info,
) -> Bool {
    // SAFETY: lo garantiza quien llama.
    unsafe { keys::is_same_certificate(&*first, &*second) as Bool }
}

// --- Quién lo firma ---

const SIGNATURE: u32 = 1;
const TIME: u32 = 2;
const REVOCATION: u32 = 4;
const NO_LIST: u32 = 0x1_0000;

/// Quita de `flags` lo que está bien. De si está revocado no se sabe nada.
unsafe fn verify(subject: &Data, issuer: &Data, flags: *mut u32) {
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let mut left = *flags;
        if left & SIGNATURE != 0 && keys::is_signed_by(subject, issuer) {
            left &= !SIGNATURE;
        }
        if left & TIME != 0 && validity(ptr::null(), subject.info()) == 0 {
            left &= !TIME;
        }
        if left & REVOCATION != 0 {
            left = left & !REVOCATION | NO_LIST;
        }
        *flags = left;
    }
}

/// Sin `issuer`, el certificado tiene que haberse firmado a sí mismo.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifySubjectCertificateContext(
    subject: *const Certificate,
    issuer: *const Certificate,
    flags: *mut u32,
) -> Bool {
    const KNOWN: u32 = SIGNATURE | TIME | REVOCATION;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(subject) = subject.as_ref().filter(|_| !flags.is_null()) else {
            return finish(Err(error::INVALID_ARGUMENT));
        };
        if *flags & !KNOWN != 0 || issuer.is_null() && *flags & SIGNATURE != 0 {
            return finish(Err(error::INVALID_ARGUMENT));
        }
        let issuer = issuer.as_ref().unwrap_or(subject);
        verify(&subject.data, &issuer.data, flags);
    }
    finish(Ok(()))
}

/// El siguiente de los que podrían haberlo firmado.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertGetIssuerCertificateFromStore(
    store: *const Store,
    subject: *const Certificate,
    previous: *const Certificate,
    flags: *mut u32,
) -> *const Certificate {
    const X509: u32 = 1;
    // SAFETY: lo garantiza quien llama.
    unsafe {
        let Some(one) = subject.as_ref().filter(|_| !flags.is_null()) else {
            finish(Err(error::INVALID_ARGUMENT));
            return ptr::null();
        };
        if one.data.is_self_issued() {
            verify(&one.data, &one.data, flags);
            finish(Err(error::SELF_SIGNED));
            return ptr::null();
        }
        let kind = store::find::ISSUER_OF;
        let found =
            store::CertFindCertificateInStore(store, X509, 0, kind, subject.cast(), previous);
        if let Some(issuer) = found.as_ref() {
            verify(&one.data, &issuer.data, flags);
        }
        found
    }
}

/// `CERT_REVOCATION_STATUS`: no se sabe.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CertVerifyRevocation(
    _encoding: u32,
    _kind: u32,
    _count: u32,
    _contexts: u64,
    _flags: u32,
    _parameters: u64,
    status: *mut u32,
) -> Bool {
    const NO_CHECK: u32 = 0x8009_2012;
    const INDEX: usize = 1;
    const ERROR: usize = 2;
    if !status.is_null() {
        // SAFETY: lo garantiza quien llama.
        unsafe {
            status.add(INDEX).write(0);
            status.add(ERROR).write(NO_CHECK);
        }
    }
    finish(Err(NO_CHECK))
}

/// Las políticas para no fiarse de los resúmenes débiles están sin poner.
#[unsafe(no_mangle)]
pub extern "system" fn CertIsWeakHash(
    _use: u32,
    _algorithm: *const u16,
    _flags: u32,
    _chain: u64,
    _time: u64,
    _name: *const u16,
) -> Bool {
    0
}

/// Los nombres de las autoridades que acepta alguien.
pub unsafe fn names(count: u32, list: *const Blob) -> Vec<Vec<u8>> {
    // SAFETY: lo garantiza quien llama.
    let each = (0..count as usize).map(|at| unsafe { list.add(at).read_unaligned().bytes() });
    each.map(<[u8]>::to_vec).collect()
}
