//! Who has signed a driver. What is signed is not the driver itself but a catalog (`.cat`), which its
//! `.inf` names and which has the hash of each of its files. `wintrust` is who checks it, with the
//! same companies that are trusted for programs.
//!
//! One that is not signed can be installed, but only if whoever installs it says so.

use super::drivers::{self, Package};
use super::saved::{self, Result, to_units};
use crate::text::{to_wide, wide};
use crate::{Bool, TRUE, error, fail};
use alloc::format;
use alloc::string::String;
use core::ffi::CStr;
use core::mem::transmute;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const CANCELLED: u32 = 1223;
const NO_CATALOG: u32 = 0xE000_022F;
const NOT_TRUSTED: u32 = 0xE000_0242;
/// Some file is not in the catalog, or is not as it was.
const NOT_IN_CATALOG: u32 = 0xE000_024B;

/// Who can be asked.
#[derive(Clone, Copy)]
pub struct Asking {
    pub window: u64,
    /// Nobody: what would have to be asked fails.
    pub is_silent: bool,
}

/// What `SetupSetNonInteractiveMode` says, for the whole program.
static IS_SILENT: AtomicBool = AtomicBool::new(false);

#[unsafe(no_mangle)]
pub extern "system" fn SetupSetNonInteractiveMode(is_silent: Bool) -> Bool {
    IS_SILENT.swap(is_silent != 0, Relaxed).into()
}

#[unsafe(no_mangle)]
pub extern "system" fn SetupGetNonInteractiveMode() -> Bool {
    IS_SILENT.load(Relaxed).into()
}

/// Only the drivers that windrost signs are added, whoever else is trusted.
static ONLY_OWN: AtomicBool = AtomicBool::new(false);

/// For `drvinst.exe`, which installs them without anyone having asked for it. Windows does not have it.
#[unsafe(no_mangle)]
pub extern "system" fn MiosOnlyOwnDrivers(is_only: Bool) {
    ONLY_OWN.store(is_only != 0, Relaxed);
}

fn function(library: &CStr, name: &CStr) -> Option<u64> {
    // SAFETY: both end in a null.
    let found = unsafe {
        let module = crate::module::LoadLibraryA(library.as_ptr().cast());
        match module {
            0 => 0,
            module => crate::module::GetProcAddress(module, name.as_ptr().cast()),
        }
    };
    (found != 0).then_some(found)
}

/// Also those of `wintrust`, which in windrost is a part of `crypt32` and is not found by its own name.
fn of_crypt(name: &CStr) -> Option<u64> {
    function(c"crypt32.dll", name)
}

// --- Checking it ---

/// `WINTRUST_CATALOG_INFO`, up to where it is needed.
#[repr(C)]
struct Listed {
    size: u32,
    version: u32,
    catalog: *const u16,
    tag: *const u16,
    path: *const u16,
    file: u64,
    digest: u64,
    digest_size: u32,
    context: u64,
    administrator: u64,
}

/// `WINTRUST_DATA`.
#[repr(C)]
struct Data {
    size: u32,
    policy: u64,
    subject: u64,
    window_choice: u32,
    revocation: u32,
    kind: u32,
    listed: *const Listed,
    action: u32,
    state: u64,
    url: u64,
    flags: u32,
    context: u32,
    settings: u64,
}

/// The start of `CRYPT_PROVIDER_CERT`.
#[repr(C)]
struct Link {
    size: u32,
    certificate: u64,
}

/// The name of whoever has signed what has just been checked.
fn name_of(state: u64) -> Option<String> {
    type FromState = unsafe extern "system" fn(u64) -> u64;
    type Signer = unsafe extern "system" fn(u64, u32, Bool, u32) -> u64;
    type Certificate = unsafe extern "system" fn(u64, u32) -> *const Link;
    type Name = unsafe extern "system" fn(u64, u32, u32, u64, *mut u16, u32) -> u32;
    /// `CERT_NAME_SIMPLE_DISPLAY_TYPE`.
    const SIMPLE: u32 = 4;
    let from_state = of_crypt(c"WTHelperProvDataFromStateData")?;
    let signer = of_crypt(c"WTHelperGetProvSignerFromChain")?;
    let certificate = of_crypt(c"WTHelperGetProvCertFromChain")?;
    let name = of_crypt(c"CertGetNameStringW")?;
    let mut text = [0; 256];
    // SAFETY: they are those functions, and what fits is said.
    let size = unsafe {
        let data = transmute::<u64, FromState>(from_state)(state);
        let signer = transmute::<u64, Signer>(signer)(data, 0, 0, 0);
        let link = transmute::<u64, Certificate>(certificate)(signer, 0).as_ref()?;
        let name = transmute::<u64, Name>(name);
        name(link.certificate, SIMPLE, 0, 0, text.as_mut_ptr(), 256) as usize
    };
    Some(String::from_utf16_lossy(&text[..size.saturating_sub(1)]))
}

/// `DRIVER_ACTION_VERIFY`.
const OF_DRIVER: [u8; 16] = [
    0xC3, 0xE6, 0x50, 0xF7, 0xEE, 0x38, 0xD1, 0x11, 0x85, 0xE5, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE,
];
/// The same, only for those of windrost (`crypt32/src/trust.rs`).
const OF_OWN_DRIVER: [u8; 16] = [
    0x1E, 0x9B, 0x0C, 0x5D, 0x37, 0x6A, 0x52, 0x4C, 0x9E, 0x0B, 0x77, 0x69, 0x6E, 0x64, 0x72, 0x6F,
];

/// Whether a file is in a catalog that is signed by someone who is trusted. Returns who it is.
fn check(path: &str, catalog: &str, action: &[u8; 16]) -> Result<String> {
    type Verify = unsafe extern "system" fn(i64, *const [u8; 16], *mut Data) -> u32;
    const NO_WINDOWS: u32 = 2;
    const CATALOG: u32 = 2;
    const VERIFY: u32 = 1;
    const CLOSE: u32 = 2;
    /// It does not wait for the network.
    const ONLY_KNOWN: u32 = 0x1000;
    const NO_SIGNATURE: u32 = 0x800B_0100;
    let verify = of_crypt(c"WinVerifyTrust").ok_or(error::NOT_SUPPORTED)?;
    // SAFETY: it is that function.
    let verify = unsafe { transmute::<u64, Verify>(verify) };
    let (path, catalog) = (to_units(path), to_units(catalog));
    let listed = Listed {
        size: size_of::<Listed>() as u32,
        version: 0,
        catalog: catalog.as_ptr(),
        tag: path.as_ptr(),
        path: path.as_ptr(),
        file: 0,
        digest: 0,
        digest_size: 0,
        context: 0,
        administrator: 0,
    };
    let mut data = Data {
        size: size_of::<Data>() as u32,
        policy: 0,
        subject: 0,
        window_choice: NO_WINDOWS,
        revocation: 0,
        kind: CATALOG,
        listed: &listed,
        action: VERIFY,
        state: 0,
        url: 0,
        flags: ONLY_KNOWN,
        context: 0,
        settings: 0,
    };
    // SAFETY: everything lasts until the last call.
    unsafe {
        let result = match verify(-1, action, &mut data) {
            0 => name_of(data.state).ok_or(NOT_TRUSTED),
            NO_SIGNATURE => Err(NOT_IN_CATALOG),
            _ => Err(NOT_TRUSTED),
        };
        data.action = CLOSE;
        verify(-1, action, &mut data);
        result
    }
}

/// What the `.inf` names it with: the first one counts.
const CATALOGS: [&str; 3] = ["CatalogFile.NTamd64", "CatalogFile.NT", "CatalogFile"];

fn catalog_of(package: &Package) -> Option<String> {
    let mut names = CATALOGS
        .map(|key| package.inf.value("Version", key))
        .into_iter();
    let name = names.find(|name| !name.is_empty())?;
    Some(format!(r"{}\{name}", package.folder))
}

/// Who has signed the whole driver: its `.inf` and all its files.
pub fn signer(package: &Package) -> Result<String> {
    signer_for(package, &OF_DRIVER)
}

fn signer_for(package: &Package, action: &[u8; 16]) -> Result<String> {
    let catalog = catalog_of(package).ok_or(NO_CATALOG)?;
    if !saved::exists(&catalog) {
        return Err(NO_CATALOG);
    }
    let signer = check(&package.path, &catalog, action)?;
    for file in package.inf.files() {
        // The catalogs cannot be in themselves.
        let mut names = CATALOGS
            .map(|key| package.inf.value("Version", key))
            .into_iter();
        if !names.any(|name| name.eq_ignore_ascii_case(&file)) {
            check(&format!(r"{}\{file}", package.folder), &catalog, action)?;
        }
    }
    Ok(signer)
}

// --- Asking ---

fn either(spanish: String, english: String) -> String {
    match crate::ui_languages::is_spanish() {
        true => spanish,
        false => english,
    }
}

/// `None` if there is nobody to ask.
pub fn ask(window: u64, title: &str, text: &str) -> Option<bool> {
    type Function = unsafe extern "system" fn(u64, *const u16, *const u16, u32) -> i32;
    const YES_NO: u32 = 0x4;
    const WARNING: u32 = 0x30;
    const NO_FIRST: u32 = 0x100;
    const IN_FRONT: u32 = 0x1_0000;
    const YES: i32 = 6;
    let function = function(c"user32.dll", c"MessageBoxW")?;
    let (text, title) = (to_units(text), to_units(title));
    let style = YES_NO | WARNING | NO_FIRST | IN_FRONT;
    // SAFETY: it is that function, and the texts end in a null.
    let answer = unsafe {
        let function = transmute::<u64, Function>(function);
        function(window, text.as_ptr(), title.as_ptr(), style)
    };
    (answer != 0).then_some(answer == YES)
}

/// Before it is in the store: whether it is signed or, if it is not, whether it is wanted anyway.
pub fn allow(package: &Package, asking: Asking) -> Result {
    if ONLY_OWN.load(Relaxed) {
        return signer_for(package, &OF_OWN_DRIVER).map(drop);
    }
    let Err(reason) = signer(package) else {
        return Ok(());
    };
    if asking.is_silent || IS_SILENT.load(Relaxed) {
        return Err(reason);
    }
    let why = match reason {
        NO_CATALOG => either(
            "No está firmado.".into(),
            "It is not digitally signed.".into(),
        ),
        NOT_IN_CATALOG => either(
            "Sus archivos no son los que se firmaron.".into(),
            "Its files are not the ones that were signed.".into(),
        ),
        _ => either(
            "Está firmado por alguien en quien este equipo no confía.".into(),
            "It is signed by someone that this computer does not trust.".into(),
        ),
    };
    let models = package.inf.models(drivers::SYSTEM);
    let name = models.first().map_or("", |model| &model.description);
    let maker = package.inf.provider();
    let text = either(
        format!(
            "windrost no puede comprobar quién ha hecho este controlador.\r\n\r\n{name}\r\nDice \
             ser de: {maker}\r\n{why}\r\n\r\nUn controlador puede hacer cualquier cosa en el \
             equipo. Instálalo solo si confías en quien te lo ha dado.\r\n\r\n¿Quieres instalarlo \
             de todos modos?"
        ),
        format!(
            "windrost can't verify the publisher of this driver.\r\n\r\n{name}\r\nIt says it is \
             from: {maker}\r\n{why}\r\n\r\nA driver can do anything to the computer. Install it \
             only if you trust whoever gave it to you.\r\n\r\nDo you want to install it anyway?"
        ),
    );
    let title = either("Seguridad de windrost".into(), "windrost Security".into());
    match ask(asking.window, &title, &text) {
        Some(true) => Ok(()),
        Some(false) => Err(CANCELLED),
        None => Err(reason),
    }
}

// --- Telling it ---

/// The package of an `.inf`, by its path or, if it is in `C:\Windows\INF`, by its name.
fn package_of(name: &str) -> Result<Package> {
    let is_own = match name.rsplit_once('\\') {
        Some((folder, _)) => folder.eq_ignore_ascii_case(drivers::FILES),
        None => true,
    };
    match is_own {
        true => drivers::find(name).ok_or(error::FILE_NOT_FOUND),
        false => drivers::outside(name),
    }
}

/// `SP_INF_SIGNER_INFO`, with letters of `width` bytes: the catalog, who signs it and its version.
/// Windows distinguishes those of Microsoft from the others that are trusted; here they are the same.
unsafe fn verify(name: String, target: *mut u8, width: usize) -> Bool {
    const LENGTH: usize = 260;
    const SCORE: usize = 4;
    const UNKNOWN_SCORE: u32 = 0xFF00_0000;
    let whole = 4 + 3 * LENGTH * width;
    // SAFETY: the caller gives one, or nothing.
    let size = unsafe { target.cast::<u32>().as_ref() }.map(|size| *size as usize);
    if size.is_some_and(|size| size != whole && size != whole + SCORE) {
        return fail(super::setup::INVALID_USER_BUFFER);
    }
    let found = package_of(&name).and_then(|package| Ok((signer(&package)?, package)));
    let (signer, package) = match found {
        Ok(found) => found,
        Err(code) => return fail(code),
    };
    let Some(size) = size else {
        return TRUE;
    };
    let catalog = catalog_of(&package).unwrap_or_default();
    // SAFETY: the structure has room for the three texts.
    unsafe {
        for (at, text) in (0..).zip([catalog.as_str(), &signer, ""]) {
            super::choosing::put_text(target.add(4 + at * LENGTH * width), text, LENGTH, width);
        }
        if size > whole {
            target.add(whole).cast::<u32>().write(UNKNOWN_SCORE);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupVerifyInfFileW(
    name: *const u16,
    _platform: u64,
    target: *mut u8,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe { verify(String::from_utf16_lossy(wide(name)), target, 2) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetupVerifyInfFileA(
    name: *const u8,
    _platform: u64,
    target: *mut u8,
) -> Bool {
    // SAFETY: the caller guarantees it. The name ends in a null.
    unsafe {
        let name = to_wide(name);
        let name = name.strip_suffix(&[0]).unwrap_or(&name);
        verify(String::from_utf16_lossy(name), target, 1)
    }
}
