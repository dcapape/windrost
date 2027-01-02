//! `msi.dll` of windrost: which products are installed. `msiexec.exe` installs them, and records them
//! where the list of installed applications is; here it is only read. Installing from a program and
//! opening packages are missing.

#![no_std]
#![allow(non_snake_case)]
#![allow(clippy::missing_safety_doc)]

extern crate alloc;

comun::runtime!();
comun::numbers_above!(1000);

use alloc::vec::Vec;
use core::ptr;

mod error {
    pub const SUCCESS: u32 = 0;
    pub const INVALID_PARAMETER: u32 = 87;
    pub const MORE_DATA: u32 = 234;
    pub const NO_MORE_ITEMS: u32 = 259;
    pub const UNKNOWN_PRODUCT: u32 = 1605;
    pub const UNKNOWN_PROPERTY: u32 = 1608;
}

const LOCAL_MACHINE: u64 = 0xFFFF_FFFF_8000_0002;
const CURRENT_USER: u64 = 0xFFFF_FFFF_8000_0001;
const PRODUCTS: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";
/// `{XXXXXXXX-XXXX-XXXX-XXXX-XXXXXXXXXXXX}`.
const CODE: usize = 38;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        source: *const u8,
        size: i32,
        target: *mut u16,
        room: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        source: *const u16,
        size: i32,
        target: *mut u8,
        room: i32,
        other: u64,
        used: u64,
    ) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegCloseKey(key: u64) -> u32;
    fn RegEnumKeyExW(
        key: u64,
        index: u32,
        name: *mut u16,
        size: *mut u32,
        reserved: u64,
        class: u64,
        class_size: u64,
        modified: u64,
    ) -> u32;
    fn RegGetValueW(
        root: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: u64,
        target: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegOpenKeyExW(root: u64, path: *const u16, options: u32, access: u32, key: *mut u64) -> u32;
}

#[unsafe(no_mangle)]
pub extern "system" fn inicio_msi(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

/// `DLLVERSIONINFO`.
#[repr(C)]
pub struct DllVersion {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
}

/// That of Windows 10. Installers look at it before running `msiexec`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetVersion(version: *mut DllVersion) -> i32 {
    const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
    const WINDOWS_NT: u32 = 2;
    // SAFETY: the program passes a whole one.
    let version = unsafe { &mut *version };
    if (version.size as usize) < size_of::<DllVersion>() {
        return E_INVALIDARG;
    }
    (version.major, version.minor) = (5, 0);
    (version.build, version.platform) = (19041, WINDOWS_NT);
    0
}

fn terminated(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The units of a text, without its null.
unsafe fn units<'a>(text: *const u16) -> &'a [u16] {
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        core::slice::from_raw_parts(text, length)
    }
}

fn widen(text: *const u8) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller guarantees that the text ends in a null, and the room is the right one.
    unsafe {
        let size = MultiByteToWideChar(0, 0, text, -1, ptr::null_mut(), 0);
        let mut wide = alloc::vec![0; size.max(1) as usize];
        MultiByteToWideChar(0, 0, text, -1, wide.as_mut_ptr(), size);
        wide
    }
}

fn narrow(text: &[u16]) -> Vec<u8> {
    let length = text.len() as i32;
    if length == 0 {
        return Vec::new();
    }
    // SAFETY: the sizes are those of the texts.
    unsafe {
        let size = WideCharToMultiByte(0, 0, text.as_ptr(), length, ptr::null_mut(), 0, 0, 0);
        let mut bytes = alloc::vec![0; size.max(0) as usize];
        WideCharToMultiByte(0, 0, text.as_ptr(), length, bytes.as_mut_ptr(), size, 0, 0);
        bytes
    }
}

fn is_code(product: &[u16]) -> bool {
    product.len() == CODE
        && product.iter().enumerate().all(|(at, &unit)| match at {
            0 => unit == u16::from(b'{'),
            37 => unit == u16::from(b'}'),
            9 | 14 | 19 | 24 => unit == u16::from(b'-'),
            _ => u8::try_from(unit).is_ok_and(|byte| byte.is_ascii_hexdigit()),
        })
}

/// An installed product: where it is recorded.
struct Product {
    root: u64,
    path: Vec<u16>,
}

impl Product {
    /// Only those that `msiexec` installed: the others are also in that list.
    fn find(code: &[u16]) -> Option<Self> {
        let path: Vec<u16> = PRODUCTS
            .encode_utf16()
            .chain([u16::from(b'\\')])
            .chain(code.iter().copied())
            .chain([0])
            .collect();
        [LOCAL_MACHINE, CURRENT_USER].into_iter().find_map(|root| {
            let path = path.clone();
            let product = Self { root, path };
            (product.number("WindowsInstaller") == Some(1)).then_some(product)
        })
    }

    fn number(&self, name: &str) -> Option<u32> {
        const DWORD: u32 = 0x10;
        let (mut number, mut size) = (0u32, 4);
        // SAFETY: the texts end in a null and the available room is given.
        let status = unsafe {
            let target = (&raw mut number).cast();
            let name = terminated(name);
            let path = self.path.as_ptr();
            RegGetValueW(self.root, path, name.as_ptr(), DWORD, 0, target, &mut size)
        };
        (status == error::SUCCESS).then_some(number)
    }

    /// Without its null. Empty if it is not recorded.
    fn text(&self, name: &str) -> Vec<u16> {
        const SZ: u32 = 2;
        let name = terminated(name);
        let (path, name) = (self.path.as_ptr(), name.as_ptr());
        let mut size = 0;
        // SAFETY: the texts end in a null and the available room is given.
        unsafe {
            let status = RegGetValueW(self.root, path, name, SZ, 0, ptr::null_mut(), &mut size);
            if status != error::SUCCESS {
                return Vec::new();
            }
            let mut text = alloc::vec![0u16; size as usize / 2 + 1];
            let target = text.as_mut_ptr().cast();
            if RegGetValueW(self.root, path, name, SZ, 0, target, &mut size) != error::SUCCESS {
                return Vec::new();
            }
            let length = text.iter().position(|&unit| unit == 0);
            text.truncate(length.unwrap_or(text.len()));
            text
        }
    }

    /// One of the properties of `MsiGetProductInfo`, or `None` if it is not one of them.
    fn property(&self, name: &[u16]) -> Option<Vec<u16>> {
        /// What windrost records, and with which name.
        const KNOWN: [(&str, &str); 9] = [
            ("InstalledProductName", "DisplayName"),
            ("ProductName", "DisplayName"),
            ("VersionString", "DisplayVersion"),
            ("Publisher", "Publisher"),
            ("InstallDate", "InstallDate"),
            ("InstallLocation", "InstallLocation"),
            ("InstallSource", "InstallSource"),
            ("HelpLink", "HelpLink"),
            ("URLInfoAbout", "URLInfoAbout"),
        ];
        const NUMBERS: [(&str, &str); 4] = [
            ("VersionMajor", "VersionMajor"),
            ("VersionMinor", "VersionMinor"),
            ("Version", "Version"),
            ("Language", "Language"),
        ];
        /// Those that Windows has and nobody records here.
        const EMPTY: [&str; 9] = [
            "HelpTelephone",
            "LocalPackage",
            "PackageCode",
            "PackageName",
            "ProductIcon",
            "ProductID",
            "RegCompany",
            "RegOwner",
            "Transforms",
        ];
        let is = |known: &str| name.iter().copied().eq(known.encode_utf16());
        let decimal = |number: u32| alloc::format!("{number}").encode_utf16().collect();
        if let Some((_, recorded)) = KNOWN.into_iter().find(|(known, _)| is(known)) {
            return Some(self.text(recorded));
        }
        if let Some((_, recorded)) = NUMBERS.into_iter().find(|(known, _)| is(known)) {
            return Some(decimal(self.number(recorded).unwrap_or(0)));
        }
        if is("AssignmentType") {
            return Some(decimal((self.root == LOCAL_MACHINE) as u32));
        }
        EMPTY.into_iter().any(is).then(Vec::new)
    }
}

/// Copies a text with its null. `size` has the room, and comes out with the length without it.
unsafe fn give<T: Copy + Default>(text: &[T], target: *mut T, size: *mut u32) -> u32 {
    if size.is_null() {
        return match target.is_null() {
            true => error::SUCCESS,
            false => error::INVALID_PARAMETER,
        };
    }
    // SAFETY: the caller guarantees that there is room for as much as it says.
    unsafe {
        let room = size.replace(text.len() as u32) as usize;
        if target.is_null() {
            return error::SUCCESS;
        }
        let fits = text.len().min(room.saturating_sub(1));
        if room > 0 {
            target.copy_from_nonoverlapping(text.as_ptr(), fits);
            *target.add(fits) = T::default();
        }
        match fits < text.len() || room == 0 {
            true => error::MORE_DATA,
            false => error::SUCCESS,
        }
    }
}

fn information(product: &[u16], property: &[u16]) -> Result<Vec<u16>, u32> {
    if !is_code(product) {
        return Err(error::INVALID_PARAMETER);
    }
    let product = Product::find(product).ok_or(error::UNKNOWN_PRODUCT)?;
    product.property(property).ok_or(error::UNKNOWN_PROPERTY)
}

unsafe extern "system" fn MsiGetProductInfoW(
    product: *const u16,
    property: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> u32 {
    if product.is_null() || property.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees the texts and the room.
    unsafe {
        match information(units(product), units(property)) {
            Ok(text) => give(&text, target, size),
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn MsiGetProductInfoA(
    product: *const u8,
    property: *const u8,
    target: *mut u8,
    size: *mut u32,
) -> u32 {
    if product.is_null() || property.is_null() {
        return error::INVALID_PARAMETER;
    }
    let (product, property) = (widen(product), widen(property));
    // SAFETY: the texts end in a null, and the caller guarantees the room.
    unsafe {
        match information(units(product.as_ptr()), units(property.as_ptr())) {
            Ok(text) => give(&narrow(&text), target, size),
            Err(error) => error,
        }
    }
}

/// `INSTALLSTATE`.
fn state(product: &[u16]) -> i32 {
    const INVALID: i32 = -2;
    const UNKNOWN: i32 = -1;
    const DEFAULT: i32 = 5;
    match is_code(product) {
        false => INVALID,
        true if Product::find(product).is_some() => DEFAULT,
        true => UNKNOWN,
    }
}

unsafe extern "system" fn MsiQueryProductStateW(product: *const u16) -> i32 {
    match product.is_null() {
        true => state(&[]),
        // SAFETY: the caller guarantees the text.
        false => state(unsafe { units(product) }),
    }
}

unsafe extern "system" fn MsiQueryProductStateA(product: *const u8) -> i32 {
    let product = widen(product);
    state(product.strip_suffix(&[0]).unwrap_or(&product))
}

/// The codes of all the products.
fn products() -> Vec<[u16; CODE]> {
    const READ: u32 = 0x2_0019;
    let path = terminated(PRODUCTS);
    let mut found = Vec::new();
    for root in [LOCAL_MACHINE, CURRENT_USER] {
        let mut key = 0;
        // SAFETY: the path ends in a null.
        if unsafe { RegOpenKeyExW(root, path.as_ptr(), 0, READ, &mut key) } != error::SUCCESS {
            continue;
        }
        for index in 0.. {
            let mut name = [0u16; 256];
            let mut size = name.len() as u32;
            // SAFETY: the available room is given.
            let status =
                unsafe { RegEnumKeyExW(key, index, name.as_mut_ptr(), &mut size, 0, 0, 0, 0) };
            if status == error::MORE_DATA {
                continue;
            }
            if status != error::SUCCESS {
                break;
            }
            let name = &name[..size as usize];
            if is_code(name)
                && Product::find(name).is_some_and(|product| product.root == root)
                && let Ok(code) = name.try_into()
            {
                found.push(code);
            }
        }
        // SAFETY: it has just been opened.
        unsafe { RegCloseKey(key) };
    }
    found
}

/// The one of an index, in a place of 39 units.
unsafe extern "system" fn MsiEnumProductsW(index: u32, target: *mut u16) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let Some(code) = products().into_iter().nth(index as usize) else {
        return error::NO_MORE_ITEMS;
    };
    // SAFETY: the caller guarantees the room.
    unsafe { give(&code, target, &mut (CODE as u32 + 1)) }
}

unsafe extern "system" fn MsiEnumProductsA(index: u32, target: *mut u8) -> u32 {
    if target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let Some(code) = products().into_iter().nth(index as usize) else {
        return error::NO_MORE_ITEMS;
    };
    // SAFETY: the caller guarantees the room.
    unsafe { give(&narrow(&code), target, &mut (CODE as u32 + 1)) }
}

/// The one of an index among those that are versions of the same program.
fn related(family: &[u16], index: u32) -> Result<[u16; CODE], u32> {
    if !is_code(family) {
        return Err(error::INVALID_PARAMETER);
    }
    let lower = |text: &[u16]| alloc::string::String::from_utf16_lossy(text).to_lowercase();
    let family = lower(family);
    let mut found = products().into_iter().filter(|code| {
        let product = Product::find(code);
        product.is_some_and(|product| lower(&product.text("UpgradeCode")) == family)
    });
    found.nth(index as usize).ok_or(error::NO_MORE_ITEMS)
}

unsafe extern "system" fn MsiEnumRelatedProductsW(
    family: *const u16,
    _reserved: u32,
    index: u32,
    target: *mut u16,
) -> u32 {
    if family.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees the text and the room.
    unsafe {
        match related(units(family), index) {
            Ok(code) => give(&code, target, &mut (CODE as u32 + 1)),
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn MsiEnumRelatedProductsA(
    family: *const u8,
    _reserved: u32,
    index: u32,
    target: *mut u8,
) -> u32 {
    if family.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    let family = widen(family);
    // SAFETY: the text ends in a null, and the caller guarantees the room.
    unsafe {
        match related(units(family.as_ptr()), index) {
            Ok(code) => give(&narrow(&code), target, &mut (CODE as u32 + 1)),
            Err(error) => error,
        }
    }
}

comun::numbered! {
    MsiEnumProductsA: MsiEnumProductsA = 44;
    MsiEnumProductsW: MsiEnumProductsW = 45;
    MsiGetProductInfoA: MsiGetProductInfoA = 67;
    MsiGetProductInfoW: MsiGetProductInfoW = 70;
    MsiQueryProductStateA: MsiQueryProductStateA = 112;
    MsiQueryProductStateW: MsiQueryProductStateW = 113;
    MsiEnumRelatedProductsA: MsiEnumRelatedProductsA = 204;
    MsiEnumRelatedProductsW: MsiEnumRelatedProductsW = 205;
}
