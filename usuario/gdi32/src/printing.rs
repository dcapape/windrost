//! Impresión. No hay impresoras, así que ningún contexto es de una y nada de esto puede
//! funcionar: lo dicen como Windows cuando se le da el de una pantalla.

use crate::objects::table;
use crate::{INVALID_HANDLE, fail};

const FAILED: i32 = -1;

/// El número del documento, si hubiera dónde imprimirlo.
#[unsafe(no_mangle)]
pub extern "system" fn StartDocW(context: u64, _document: u64) -> i32 {
    if table().context(context).is_none() {
        fail(INVALID_HANDLE);
    }
    FAILED
}

/// Sin un documento empezado, no hay páginas que empezar ni que terminar.
macro_rules! without_document {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(_context: u64) -> i32 {
            fail(INVALID_HANDLE);
            FAILED
        }
    )* };
}

without_document! { StartPage EndPage EndDoc }
