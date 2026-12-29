//! `cryptui`: the windows that show certificates, choose one or import them. They do not exist yet,
//! and whoever asks for them has to know that nobody has chosen anything.

use crate::{Bool, error, finish};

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
