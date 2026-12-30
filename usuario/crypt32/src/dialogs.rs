//! `cryptui`: the windows that show certificates, choose one or import them. They do not exist yet,
//! and whoever asks for them has to know that nobody has chosen anything.
//!
//! There is one question: before trusting an authority because a program says so, or ceasing to.

use crate::certificate::Data;
use crate::protect::with_nul;
use crate::{Bool, Result, error, finish, hash};
use alloc::string::String;

mod windows {
    crate::lazy::lazy! { c"user32.dll":
        fn MessageBoxW(owner: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
}

/// Asks whether a certificate goes into the roots of the user, or out of them. Whoever cannot
/// answer, because there is no screen, has not said yes.
pub fn confirm_root(data: &Data, is_new: bool) -> Result {
    const YES_NO: u32 = 4;
    const WARNING: u32 = 0x30;
    const NO_BY_DEFAULT: u32 = 0x100;
    const YES: i32 = 6;
    const CANCELLED: u32 = 0x8007_04C7;
    const LONGEST: usize = 300;
    // Whoever made it chose the name: it must not look like part of the question.
    let name = crate::names::whole(data.subject());
    let name = name.chars().filter(|letter| !letter.is_control());
    let name: String = name.take(LONGEST).collect();
    let digest = data.hash(hash::SHA256);
    let digest: String = digest.iter().map(|b| alloc::format!("{b:02X}")).collect();
    let text = match is_new {
        true => alloc::format!(
            "Un programa quiere que confíes en esta entidad de certificación:\n\n{name}\n\n\
             Huella digital (SHA-256): {digest}\n\n\
             mi-os no puede comprobar que sea de quien dice. Si la añades, se dará por bueno \
             cualquier programa o servidor que ella certifique. Hazlo solo si la esperabas y su \
             huella es la que te han dado.\n\n¿Quieres añadirla?"
        ),
        false => alloc::format!(
            "Un programa quiere que dejes de confiar en esta entidad de certificación:\n\n{name}\n\n\
             Huella digital (SHA-256): {digest}\n\n¿Quieres quitarla?"
        ),
    };
    let (text, title) = (with_nul(&text), with_nul("Advertencia de seguridad"));
    // SAFETY: both texts end in a null.
    let answer = unsafe {
        let kind = YES_NO | WARNING | NO_BY_DEFAULT;
        windows::MessageBoxW(0, text.as_ptr(), title.as_ptr(), kind)
    };
    (answer == YES).then_some(()).ok_or(CANCELLED)
}

macro_rules! no_window {
    ($($result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            finish(Err(error::NOT_SUPPORTED));
            0
        }
    )*)* };
}

no_window! {
    Bool {
        CryptUIDlgCertMgr CryptUIDlgViewCertificateA CryptUIDlgViewCertificateW
        CryptUIDlgViewContext CryptUIWizImport CryptUIWizExport CryptUIWizDigitalSign
        CryptUIWizFreeDigitalSignContext
    }
    // The chosen certificate.
    u64 {
        CryptUIDlgSelectCertificateA CryptUIDlgSelectCertificateW
        CryptUIDlgSelectCertificateFromStore
    }
}
