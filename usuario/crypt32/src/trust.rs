//! `WinVerifyTrust`, de `wintrust.dll`: si un programa está firmado y no se ha tocado
//! después. mi-os no tiene las raíces de quienes certifican a los fabricantes de
//! programas, así que ninguna firma llega a darse por buena.

use crate::der::{self, Reader};
use crate::signed::{Algorithm, Signed, embedded};
use crate::{SetLastError, file, hash};

const OK: u32 = 0;
const UNKNOWN_PROVIDER: u32 = 0x800B_0001;
const UNKNOWN_FORM: u32 = 0x800B_0003;
const NO_SIGNATURE: u32 = 0x800B_0100;
const UNTRUSTED_ROOT: u32 = 0x800B_0109;
const BAD_DIGEST: u32 = 0x8009_6010;
const FILE_ERROR: u32 = 0x8009_2003;
const INVALID_ARGUMENT: u32 = 0x8007_0057;

/// `WINTRUST_FILE_INFO`.
#[repr(C)]
struct File {
    size: u32,
    path: *const u16,
}

/// `WINTRUST_DATA`, hasta donde se mira.
#[repr(C)]
pub struct Data {
    size: u32,
    policy: u64,
    subject: u64,
    window_choice: u32,
    revocation: u32,
    kind: u32,
    file: *const File,
    action: u32,
}

/// Lo que dice la firma que hay que comparar: `SpcIndirectDataContent` acaba con el
/// algoritmo y el resumen del archivo.
fn expected(content: &[u8]) -> Option<(u32, &[u8])> {
    let mut fields = Reader(Reader(content).expect(der::SEQUENCE)?.content);
    fields.expect(der::SEQUENCE)?;
    let mut digest = Reader(fields.expect(der::SEQUENCE)?.content);
    let algorithm = Algorithm::parse(digest.expect(der::SEQUENCE)?.content)?;
    let algorithm = hash::from_oid(&der::oid_to_text(algorithm.id)?)?;
    Some((algorithm, digest.expect(der::OCTET_STRING)?.content))
}

fn check(file: &[u8]) -> u32 {
    let Some(program) = embedded(file) else {
        return UNKNOWN_FORM;
    };
    let Some(program) = program else {
        return NO_SIGNATURE;
    };
    let message = Signed::parse(program.message).filter(|message| !message.signers.is_empty());
    let Some((algorithm, digest)) = message.and_then(|message| expected(message.payload())) else {
        return NO_SIGNATURE;
    };
    if hash::of(algorithm, &program.hashed) != digest {
        return BAD_DIGEST;
    }
    UNTRUSTED_ROOT
}

/// `WINTRUST_ACTION_GENERIC_VERIFY_V2`.
const GENERIC: [u8; 16] = [
    0x6B, 0xC5, 0xAA, 0x00, 0x44, 0xCD, 0xD0, 0x11, 0x8C, 0xC2, 0x00, 0xC0, 0x4F, 0xC2, 0x95, 0xEE,
];

/// No pregunta nada al usuario, aunque el programa lo permita.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinVerifyTrust(
    _window: u64,
    action: *const [u8; 16],
    data: *const Data,
) -> u32 {
    const FILE: u32 = 1;
    /// Suelta lo que se guardó al comprobar, que aquí no es nada.
    const CLOSE: u32 = 2;
    // SAFETY: lo garantiza quien llama.
    let result = unsafe {
        match (action.as_ref(), data.as_ref()) {
            (None, _) | (_, None) => INVALID_ARGUMENT,
            (_, Some(data)) if data.action == CLOSE => OK,
            (Some(&action), _) if action != GENERIC => UNKNOWN_PROVIDER,
            (_, Some(data)) if data.kind != FILE => UNKNOWN_FORM,
            (_, Some(data)) => match data.file.as_ref() {
                Some(description) => file::read(description.path).map_or(FILE_ERROR, |f| check(&f)),
                None => INVALID_ARGUMENT,
            },
        }
    };
    // SAFETY: solo cambia el error del hilo.
    unsafe { SetLastError(result) };
    result
}
