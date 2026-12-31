//! Windows store packages. There are none in windrost: no program belongs to one, and that is what is
//! said here. Names, however, can be composed and split.

use crate::text::{copy_text, wide};
use crate::{Bool, error};
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

const NO_PACKAGE: u32 = 15700;

/// What is answered depending on what is asked: that this program does not belong to any, or that
/// the one named is not there.
macro_rules! no_package {
    ($($name:ident = $error:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            $error
        }
    )* };
}

no_package! {
    GetPackageFullName = NO_PACKAGE;
    GetPackageFamilyName = NO_PACKAGE;
    GetPackageId = NO_PACKAGE;
    GetCurrentPackageFullName = NO_PACKAGE;
    GetCurrentPackageFamilyName = NO_PACKAGE;
    GetCurrentPackageId = NO_PACKAGE;
    GetCurrentPackageInfo = NO_PACKAGE;
    GetCurrentPackageInfo2 = NO_PACKAGE;
    GetCurrentPackagePath = NO_PACKAGE;
    GetCurrentPackagePath2 = NO_PACKAGE;
    GetPackageFullNameFromToken = NO_PACKAGE;
    GetPackageFamilyNameFromToken = NO_PACKAGE;
    GetPackagePathByFullName = error::NOT_FOUND;
    GetPackagePathByFullName2 = error::NOT_FOUND;
    GetPackagePath = error::NOT_FOUND;
    OpenPackageInfoByFullName = error::NOT_FOUND;
    GetPackageInfo = error::INVALID_PARAMETER;
    GetApplicationUserModelId = 15703;
    GetApplicationUserModelIdFromToken = 15703;
    GetCurrentApplicationUserModelId = 15703;
    ClosePackageInfo = 0;
    GetEffectivePackageStatusForUserSid = error::NOT_FOUND;
    GetSystemMetadataPathForPackage = error::NOT_FOUND;
}

#[unsafe(no_mangle)]
pub extern "system" fn LoadPackagedLibrary(_name: *const u16, _reserved: u32) -> u64 {
    const PROCESS_NOT_IN_PACKAGE: u32 = 15700;
    crate::fail(PROCESS_NOT_IN_PACKAGE);
    0
}

/// There is none of that family.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPackagesByPackageFamily(
    _family: *const u16,
    count: *mut u32,
    _names: *mut *mut u16,
    length: *mut u32,
    _buffer: *mut u16,
) -> u32 {
    unsafe { (*count, *length) = (0, 0) };
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindPackagesByPackageFamily(
    _family: *const u16,
    _filters: u32,
    count: *mut u32,
    _names: *mut *mut u16,
    length: *mut u32,
    _buffer: *mut u16,
    _properties: *mut u32,
) -> u32 {
    unsafe { (*count, *length) = (0, 0) };
    0
}

/// Copies the text with the convention of these functions: the size, including the null, goes in
/// and out through `size`.
unsafe fn give(text: &str, target: *mut u16, size: *mut u32) -> u32 {
    let text: Vec<u16> = text.encode_utf16().collect();
    let needed = text.len() as u32 + 1;
    unsafe {
        let room = size.replace(needed);
        if target.is_null() || room < needed {
            return error::INSUFFICIENT_BUFFER;
        }
        copy_text(&text, target, room);
    }
    0
}

/// Letters, numbers, dots and hyphens, as in package names.
fn is_plain(text: &str) -> bool {
    text.bytes()
        .all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
}

/// "Name_publisher".
fn family_parts(family: &str) -> Option<(&str, &str)> {
    let (name, publisher) = family.split_once('_')?;
    let fits = (3..=50).contains(&name.len()) && publisher.len() == 13;
    (fits && is_plain(name) && is_plain(publisher)).then_some((name, publisher))
}

/// "Name_version_processor_resources_publisher".
fn full_parts(full: &str) -> Option<[&str; 5]> {
    let mut parts = full.split('_');
    let found = [(); 5].map(|()| parts.next());
    let [
        Some(name),
        Some(version),
        Some(processor),
        Some(resource),
        Some(publisher),
    ] = found
    else {
        return None;
    };
    let numbers = version
        .split('.')
        .filter(|part| part.parse::<u16>().is_ok());
    let is_valid = parts.next().is_none()
        && numbers.count() == 4
        && family_parts(&format!("{name}_{publisher}")).is_some()
        && is_plain(resource);
    is_valid.then_some([name, version, processor, resource, publisher])
}

unsafe fn text(text: *const u16) -> String {
    String::from_utf16_lossy(unsafe { wide(text) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PackageFamilyNameFromFullName(
    full: *const u16,
    size: *mut u32,
    target: *mut u16,
) -> u32 {
    let full = unsafe { text(full) };
    match full_parts(&full) {
        Some([name, _, _, _, publisher]) => unsafe {
            give(&format!("{name}_{publisher}"), target, size)
        },
        None => error::INVALID_PARAMETER,
    }
}

/// Getting the family from the publisher's name requires its identifier, which goes separately.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn PackageFamilyNameFromId(
    id: *const PackageId,
    size: *mut u32,
    target: *mut u16,
) -> u32 {
    if id.is_null() || size.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it. The structure is packed to four bytes.
    unsafe {
        let id = id.read_unaligned();
        let name = text(id.name);
        let publisher = match id.publisher_id.is_null() {
            true => publisher_id(wide(id.publisher)),
            false => text(id.publisher_id),
        };
        let family = format!("{name}_{publisher}");
        match family_parts(&family) {
            Some(_) => give(&family, target, size),
            None => error::INVALID_PARAMETER,
        }
    }
}

/// The first eight bytes of the SHA-256 hash of the name, five bits at a time.
fn publisher_id(publisher: &[u16]) -> String {
    const LETTERS: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";
    let bytes: Vec<u8> = publisher.iter().flat_map(|c| c.to_le_bytes()).collect();
    let digest = <sha2::Sha256 as sha2::Digest>::digest(&bytes);
    let start = digest.iter().take(8);
    // Thirteen groups of five bits: the last one is one bit short.
    let number = start.fold(0u128, |number, &byte| number << 8 | byte as u128) << 1;
    let letter = |at: u32| LETTERS[(number >> (60 - at * 5)) as usize & 31] as char;
    (0..13).map(letter).collect()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PackageNameAndPublisherIdFromFamilyName(
    family: *const u16,
    name_size: *mut u32,
    name: *mut u16,
    publisher_size: *mut u32,
    publisher: *mut u16,
) -> u32 {
    let family = unsafe { text(family) };
    let Some(parts) = family_parts(&family) else {
        return error::INVALID_PARAMETER;
    };
    unsafe {
        let first = give(parts.0, name, name_size);
        let second = give(parts.1, publisher, publisher_size);
        first.max(second)
    }
}

/// "Family!program".
#[unsafe(no_mangle)]
pub unsafe extern "system" fn FormatApplicationUserModelId(
    family: *const u16,
    application: *const u16,
    size: *mut u32,
    target: *mut u16,
) -> u32 {
    let (family, application) = unsafe { (text(family), text(application)) };
    if family_parts(&family).is_none() || application.is_empty() {
        return error::INVALID_PARAMETER;
    }
    unsafe { give(&format!("{family}!{application}"), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ParseApplicationUserModelId(
    id: *const u16,
    family_size: *mut u32,
    family: *mut u16,
    application_size: *mut u32,
    application: *mut u16,
) -> u32 {
    let id = unsafe { text(id) };
    let parts = id
        .split_once('!')
        .filter(|(family, _)| family_parts(family).is_some());
    let Some((found, name)) = parts else {
        return error::INVALID_PARAMETER;
    };
    unsafe {
        let first = give(found, family, family_size);
        let second = give(name, application, application_size);
        first.max(second)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifyPackageFamilyName(family: *const u16) -> u32 {
    match family_parts(&unsafe { text(family) }) {
        Some(_) => 0,
        None => error::INVALID_PARAMETER,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn VerifyPackageFullName(full: *const u16) -> u32 {
    match full_parts(&unsafe { text(full) }) {
        Some(_) => 0,
        None => error::INVALID_PARAMETER,
    }
}

/// `PACKAGE_ID`, with the texts behind.
#[repr(C)]
pub struct PackageId {
    reserved: u32,
    processor: u32,
    /// Revision, build, minor and major.
    version: [u16; 4],
    name: *const u16,
    publisher: *const u16,
    resource: *const u16,
    publisher_id: *const u16,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PackageIdFromFullName(
    full: *const u16,
    flags: u32,
    size: *mut u32,
    target: *mut PackageId,
) -> u32 {
    /// With everything known about the package, if it is installed.
    const FULL: u32 = 0x100;
    let full = unsafe { text(full) };
    let Some([name, version, processor, resource, publisher]) = full_parts(&full) else {
        return error::INVALID_PARAMETER;
    };
    if flags & FULL != 0 {
        return error::NOT_FOUND;
    }
    let texts = [name, resource, publisher].map(|text| {
        let units = text.encode_utf16().chain([0]);
        units.collect::<Vec<u16>>()
    });
    let units: usize = texts.iter().map(Vec::len).sum();
    let needed = (size_of::<PackageId>() + units * 2) as u32;
    let mut numbers = version.split('.').map(|part| part.parse().unwrap_or(0));
    let mut version = [0; 4];
    version.fill_with(|| numbers.next().unwrap_or(0));
    version.reverse();
    unsafe {
        let room = size.replace(needed);
        if target.is_null() || room < needed {
            return error::INSUFFICIENT_BUFFER;
        }
        let mut at = target.add(1).cast::<u16>();
        let places = texts.map(|text| {
            let place = at;
            place.copy_from_nonoverlapping(text.as_ptr(), text.len());
            at = at.add(text.len());
            place.cast_const()
        });
        *target = PackageId {
            reserved: 0,
            processor: match processor {
                "x86" => 0,
                "arm" => 5,
                "x64" => 9,
                "arm64" => 12,
                _ => 11,
            },
            version,
            name: places[0],
            publisher: core::ptr::null(),
            resource: places[1],
            publisher_id: places[2],
        };
    }
    0
}

/// How Windows treats a program: here they are all desktop programs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AppPolicyGetWindowingModel(_token: u64, model: *mut u32) -> u32 {
    const CLASSIC_DESKTOP: u32 = 2;
    unsafe { *model = CLASSIC_DESKTOP };
    0
}

/// Whether those functions are there. They are all the `api-ms-win` ones, handled by one of the
/// DLLs.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ApiSetQueryApiSetPresence(
    name: *const comun::nt::UnicodeString,
    present: *mut u8,
) -> u32 {
    unsafe {
        let name = String::from_utf16_lossy(crate::text::units(&*name));
        *present = name.to_ascii_lowercase().starts_with("api-ms-win-") as u8;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsApiSetImplemented(name: *const u8) -> Bool {
    let name = unsafe { crate::text::to_wide(name) };
    let name = String::from_utf16_lossy(&name);
    name.to_ascii_lowercase().starts_with("api-ms-win-") as Bool
}
