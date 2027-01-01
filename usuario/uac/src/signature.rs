//! Who signs a program, if it is signed by someone who is trusted.

use ordenes::line::{function, wide};
use std::ffi::c_void;

/// `WINTRUST_FILE_INFO`.
#[repr(C)]
struct File {
    size: u32,
    path: *const u16,
    file: usize,
    subject: usize,
}

/// `WINTRUST_DATA`.
#[repr(C)]
struct Data {
    size: u32,
    policy: usize,
    subject: usize,
    window_choice: u32,
    revocation: u32,
    kind: u32,
    file: *const File,
    action: u32,
    state: usize,
    url: usize,
    flags: u32,
    context: u32,
    settings: usize,
}

type Verify = unsafe extern "system" fn(isize, *const [u8; 16], *mut Data) -> u32;
type FromState = unsafe extern "system" fn(usize) -> usize;
type Signer = unsafe extern "system" fn(usize, u32, i32, u32) -> usize;
type Certificate = unsafe extern "system" fn(usize, u32) -> *const Link;
type Name = unsafe extern "system" fn(usize, u32, u32, usize, *mut u16, u32) -> u32;

/// The start of `CRYPT_PROVIDER_CERT`.
#[repr(C)]
struct Link {
    size: u32,
    certificate: usize,
}

macro_rules! load {
    ($library:literal, $name:literal as $kind:ty) => {
        // SAFETY: it is the signature of that function.
        unsafe { std::mem::transmute::<*const c_void, $kind>(function($library, $name)?) }
    };
}

pub fn publisher(program: &str) -> Option<String> {
    /// `WINTRUST_ACTION_GENERIC_VERIFY_V2`.
    const GENERIC: [u8; 16] = [
        0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95,
        0xEE,
    ];
    const NO_WINDOWS: u32 = 2;
    const FILE: u32 = 1;
    const VERIFY: u32 = 1;
    const CLOSE: u32 = 2;
    /// The question does not wait for the network.
    const ONLY_KNOWN: u32 = 0x1000;
    // In Windows, those of the signature are in `wintrust.dll`. Here that is not a file, and only
    // programs that declare it in theirs get `crypt32.dll` in its place: see `stand_in`, in `ntdll`.
    let verify = load!(c"crypt32.dll", c"WinVerifyTrust" as Verify);
    let from_state = load!(
        c"crypt32.dll",
        c"WTHelperProvDataFromStateData" as FromState
    );
    let signer = load!(c"crypt32.dll", c"WTHelperGetProvSignerFromChain" as Signer);
    let certificate = load!(
        c"crypt32.dll",
        c"WTHelperGetProvCertFromChain" as Certificate
    );
    let name = load!(c"crypt32.dll", c"CertGetNameStringW" as Name);
    let path = wide(program);
    let file = File {
        size: size_of::<File>() as u32,
        path: path.as_ptr(),
        file: 0,
        subject: 0,
    };
    let mut data = Data {
        size: size_of::<Data>() as u32,
        policy: 0,
        subject: 0,
        window_choice: NO_WINDOWS,
        revocation: 0,
        kind: FILE,
        file: &file,
        action: VERIFY,
        state: 0,
        url: 0,
        flags: ONLY_KNOWN,
        context: 0,
        settings: 0,
    };
    // SAFETY: everything lasts until the last call, and what fits is stated.
    unsafe {
        let is_trusted = verify(-1, &GENERIC, &mut data) == 0;
        let found = is_trusted.then(|| {
            let signer = signer(from_state(data.state), 0, 0, 0);
            let link = certificate(signer, 0).as_ref()?;
            /// `CERT_NAME_SIMPLE_DISPLAY_TYPE`.
            const SIMPLE: u32 = 4;
            let mut text = [0; 256];
            let size = name(link.certificate, SIMPLE, 0, 0, text.as_mut_ptr(), 256) as usize;
            let text = String::from_utf16_lossy(&text[..size.saturating_sub(1)]);
            (!text.is_empty()).then_some(text)
        });
        data.action = CLOSE;
        verify(-1, &GENERIC, &mut data);
        found?
    }
}
