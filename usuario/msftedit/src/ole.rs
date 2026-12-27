//! `IRichEditOle`: lo que pide un programa para poner objetos dentro del texto.
//!
//! El control no guarda objetos, así que contesta que no hay ninguno.

use crate::object::*;

const RICH_EDIT_OLE: u128 = interface(0x0002_0D00);

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

type Held = Object<()>;

pub fn create() -> u64 {
    Held::create(&TABLE, ())
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RICH_EDIT_OLE]) }
}

extern "system" fn none(_: u64) -> i32 {
    0
}

/// `GetClientSite`.
unsafe extern "system" fn site(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// `GetObject`: no hay ninguno.
extern "system" fn object(_: u64, _: i32, _: u64, _: u32) -> i32 {
    E_INVALIDARG
}

extern "system" fn refuse(_: u64, _: u64, _: u64, _: u64) -> i32 {
    E_NOTIMPL
}

extern "system" fn accept(_: u64, _: u64, _: u64) -> i32 {
    S_OK
}

static TABLE: Table<19> = Table([
    query_interface as *const (),
    Held::add_reference as *const (),
    Held::release as *const (),
    site as *const (),
    // GetObjectCount y GetLinkCount.
    none as *const (),
    none as *const (),
    object as *const (),
    // InsertObject, ConvertObject y ActivateAs.
    refuse as *const (),
    refuse as *const (),
    refuse as *const (),
    // SetHostNames.
    accept as *const (),
    // SetLinkAvailable y SetDvaspect.
    refuse as *const (),
    refuse as *const (),
    // HandsOffStorage y SaveCompleted.
    refuse as *const (),
    refuse as *const (),
    // InPlaceDeactivate y ContextSensitiveHelp.
    accept as *const (),
    accept as *const (),
    // GetClipboardData e ImportDataObject.
    refuse as *const (),
    refuse as *const (),
]);
