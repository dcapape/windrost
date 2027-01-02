//! Dragging text out of the text boxes of `user32`, which only know about text.

use crate::carry::bytes;
use crate::clipboard::CreateFormatEnumerator;
use crate::drag::DoDragDrop;
use crate::medium::*;
use crate::object::{Object, Table, interface, query};
use crate::{E_INVALIDARG, OleInitialize, OleUninitialize, S_OK};
use alloc::vec::Vec;

const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const DV_E_FORMATETC: i32 = 0x8004_0064_u32 as i32;
const NO_NOTICES: i32 = 0x8004_0003_u32 as i32;
const DATA_OBJECT: u128 = interface(0x10E);
const DROP_SOURCE: u128 = interface(0x121);
/// `CF_UNICODETEXT`.
const TEXT: u16 = 13;

/// The text, with its null.
type Text = Object<Vec<u16>>;

static DATA_TABLE: Table<12> = Table([
    data_query as *const (),
    Text::add_reference as *const (),
    Text::release as *const (),
    get as *const (),
    refuse as *const (), // GetDataHere
    has as *const (),
    refuse as *const (), // GetCanonicalFormatEtc
    refuse as *const (), // SetData
    list as *const (),
    no_notices as *const (),
    no_notices as *const (),
    no_notices as *const (),
]);

unsafe extern "system" fn data_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DATA_OBJECT]) }
}

unsafe extern "system" fn has(_: u64, asked: *const Format) -> i32 {
    let Some(asked) = (unsafe { asked.as_ref() }) else {
        return E_INVALIDARG;
    };
    let is_it =
        asked.format == TEXT && asked.aspect == Format::CONTENT && asked.medium & MEMORY != 0;
    if is_it { S_OK } else { DV_E_FORMATETC }
}

unsafe extern "system" fn get(this: u64, asked: *const Format, target: *mut Medium) -> i32 {
    const E_OUTOFMEMORY: i32 = 0x8007_000E_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = Medium::default();
        let status = has(this, asked);
        if status != S_OK {
            return status;
        }
        let block = new_block(bytes(&Text::at(this).data));
        if block == 0 {
            return E_OUTOFMEMORY;
        }
        *target = Medium {
            kind: MEMORY,
            value: block,
            owner: 0,
        };
    }
    S_OK
}

unsafe extern "system" fn list(_: u64, direction: u32, target: *mut u64) -> i32 {
    const READ: u32 = 1;
    if direction != READ {
        return E_NOTIMPL;
    }
    unsafe { CreateFormatEnumerator(1, &Format::new(TEXT), target) }
}

extern "system" fn refuse(_: u64, _: u64, _: u64, _: u64) -> i32 {
    E_NOTIMPL
}

extern "system" fn no_notices(_: u64, _: u64, _: u64, _: u64, _: u64) -> i32 {
    NO_NOTICES
}

type Source = Object<()>;

static SOURCE_TABLE: Table<5> = Table([
    source_query as *const (),
    Source::add_reference as *const (),
    Source::release as *const (),
    goes_on as *const (),
    feedback as *const (),
]);

unsafe extern "system" fn source_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DROP_SOURCE]) }
}

extern "system" fn goes_on(_: u64, escape: i32, keys: u32) -> i32 {
    const DROP: i32 = 0x0004_0100;
    const CANCEL: i32 = 0x0004_0101;
    const LEFT_BUTTON: u32 = 1;
    match (escape != 0, keys & LEFT_BUTTON != 0) {
        (true, _) => CANCEL,
        (_, false) => DROP,
        _ => S_OK,
    }
}

extern "system" fn feedback(_: u64, _effect: u32) -> i32 {
    const DEFAULT_CURSORS: i32 = 0x0004_0102;
    DEFAULT_CURSORS
}

/// For `user32`: drags a text until it is dropped, and returns what has been done with it. It does
/// nothing in a thread that uses COM together with others, as in Windows.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindrostDragText(text: *const u16, length: u32, allowed: u32) -> u32 {
    let mut effect = 0;
    // SAFETY: whoever calls answers for the text.
    unsafe {
        let mut units = core::slice::from_raw_parts(text, length as usize).to_vec();
        units.push(0);
        if OleInitialize(0) < 0 {
            return 0;
        }
        let (data, source) = (
            Text::create(&DATA_TABLE, units),
            Source::create(&SOURCE_TABLE, ()),
        );
        DoDragDrop(data, source, allowed, &mut effect);
        Source::release(source);
        Text::release(data);
        OleUninitialize();
    }
    effect
}
