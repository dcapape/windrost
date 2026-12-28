//! `IRichEditOle`: what a program asks for in order to put objects inside the text.
//!
//! The control does not store objects, so it answers that there are none. The same object is also
//! the document of `model`, with another function table.

use crate::model::{self, Model};
use crate::object::*;
use alloc::rc::Rc;
use core::mem::offset_of;

const RICH_EDIT_OLE: u128 = interface(0x0002_0D00);

const S_OK: i32 = 0;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

pub struct Faces {
    /// The table of `ITextDocument`: its pointer leads here.
    document: *const (),
    pub model: Rc<Model>,
    /// In a windowless control, whoever keeps the reference count, or zero.
    owner: u64,
}

pub type Held = Object<Faces>;

/// The distance from the start of the object to its document face.
pub const DOCUMENT_FACE: usize = offset_of!(Held, data) + offset_of!(Faces, document);

pub fn create(model: Rc<Model>) -> u64 {
    create_in(model, 0)
}

/// The one that is part of a windowless control. It is released with `Held::release`.
pub fn create_in(model: Rc<Model>, owner: u64) -> u64 {
    let faces = Faces {
        document: (&raw const model::TABLE).cast(),
        model,
        owner,
    };
    Held::create(&TABLE, faces)
}

/// Is it one of its interfaces?
pub fn has(id: u128) -> bool {
    id == RICH_EDIT_OLE || is_document(id)
}

/// Is it from its document face?
pub fn is_document(id: u128) -> bool {
    [model::DOCUMENT, model::DOCUMENT_2, model::DISPATCH].contains(&id)
}

pub unsafe extern "system" fn add_reference(this: u64) -> u32 {
    type Count = unsafe extern "system" fn(u64) -> u32;
    unsafe {
        match Held::at(this).data.owner {
            0 => Held::add_reference(this),
            owner => method::<Count>(owner, 1)(owner),
        }
    }
}

pub unsafe extern "system" fn release(this: u64) -> u32 {
    type Count = unsafe extern "system" fn(u64) -> u32;
    unsafe {
        match Held::at(this).data.owner {
            0 => Held::release(this),
            owner => method::<Count>(owner, 2)(owner),
        }
    }
}

pub unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    unsafe {
        let owner = Held::at(this).data.owner;
        if owner != 0 {
            return method::<Query>(owner, 0)(owner, id, target);
        }
        if target.is_null() || !is_document(guid(id)) {
            return query(this, id, target, &[RICH_EDIT_OLE]);
        }
        add_reference(this);
        *target = this + DOCUMENT_FACE as u64;
    }
    S_OK
}

extern "system" fn none(_: u64) -> i32 {
    0
}

/// `GetClientSite`.
unsafe extern "system" fn site(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

/// `GetObject`: there is none.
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
    add_reference as *const (),
    release as *const (),
    site as *const (),
    // GetObjectCount and GetLinkCount.
    none as *const (),
    none as *const (),
    object as *const (),
    // InsertObject, ConvertObject and ActivateAs.
    refuse as *const (),
    refuse as *const (),
    refuse as *const (),
    // SetHostNames.
    accept as *const (),
    // SetLinkAvailable and SetDvaspect.
    refuse as *const (),
    refuse as *const (),
    // HandsOffStorage and SaveCompleted.
    refuse as *const (),
    refuse as *const (),
    // InPlaceDeactivate and ContextSensitiveHelp.
    accept as *const (),
    accept as *const (),
    // GetClipboardData e ImportDataObject.
    refuse as *const (),
    refuse as *const (),
]);
