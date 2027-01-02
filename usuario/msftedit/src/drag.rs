//! Dragging the selected text out: `IDataObject` and `IDropSource`. The control of a window is also
//! registered here as a place to drop on; without a window, whoever hosts it does.

use crate::clipboard::{rtf_format, text_and_rtf};
use crate::document::Kind;
use crate::drop::{COPY, Format, MOVE, Medium, NOTHING, Target, UNICODE_TEXT};
use crate::host;
use crate::lazy::lazy;
use crate::object::*;
use crate::rich::{may_change_range, rich, settle};
use crate::system::*;
use alloc::vec::Vec;

lazy! { c"ole32.dll":
    fn OleInitialize(reserved: u64) -> i32;
    fn OleUninitialize() -> ();
    fn RegisterDragDrop(window: u64, target: u64) -> i32;
    fn RevokeDragDrop(window: u64) -> i32;
    fn DoDragDrop(data: u64, source: u64, allowed: u32, effect: *mut u32) -> i32;
    // In Windows it is in `urlmon.dll`, which here is not a file (see `stand_in`, in `ntdll`).
    fn CreateFormatEnumerator(count: u32, formats: *const Format, target: *mut u64) -> i32;
}

const DATA_OBJECT: u128 = interface(0x0000_010E);
const DROP_SOURCE: u128 = interface(0x0000_0121);

const S_OK: i32 = 0;
/// `E_OUTOFMEMORY`, which is what Windows answers.
const NOT_STARTED: i32 = 0x8007_000E_u32 as i32;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
const NO_FORMAT: i32 = 0x8004_0064_u32 as i32;
const NO_ADVICE: i32 = 0x8004_0003_u32 as i32;
const DROPPED: i32 = 0x0004_0100;
const CANCELLED: i32 = 0x0004_0101;
const USUAL_POINTERS: i32 = 0x0004_0102;

/// What is being dragged: the number of each format and its data.
struct Data {
    all: Vec<(u32, Vec<u8>)>,
}

type HeldData = Object<Data>;

impl Data {
    unsafe fn find(this: u64, asked: *const Format) -> Option<&'static [u8]> {
        // SAFETY: it is one of the objects from here, and the program gives the format.
        let (data, asked) = unsafe { (&HeldData::at(this).data, asked.as_ref()?) };
        let mut all = data.all.iter();
        let found = all.find(|(format, _)| asked.asks_for(*format))?;
        Some(&found.1)
    }
}

unsafe extern "system" fn query_data(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DATA_OBJECT]) }
}

/// `GetData`: a copy, which is released by whoever asks for it.
unsafe extern "system" fn get(this: u64, asked: *const Format, target: *mut Medium) -> i32 {
    const MOVEABLE: u32 = 2;
    const OUT_OF_MEMORY: i32 = 0x8007_000E_u32 as i32;
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let Some(data) = Data::find(this, asked) else {
            return NO_FORMAT;
        };
        let block = GlobalAlloc(MOVEABLE, data.len());
        let place = GlobalLock(block);
        if place.is_null() {
            return OUT_OF_MEMORY;
        }
        place.copy_from_nonoverlapping(data.as_ptr(), data.len());
        GlobalUnlock(block);
        *target = Medium::memory(block);
    }
    S_OK
}

unsafe extern "system" fn has(this: u64, asked: *const Format) -> i32 {
    match unsafe { Data::find(this, asked) } {
        Some(_) => S_OK,
        None => NO_FORMAT,
    }
}

/// `EnumFormatEtc`.
unsafe extern "system" fn list(this: u64, direction: u32, target: *mut u64) -> i32 {
    const GET: u32 = 1;
    if direction != GET {
        return E_NOTIMPL;
    }
    // SAFETY: it is one of the objects from here.
    let all = unsafe { &HeldData::at(this).data.all };
    let formats: Vec<Format> = all.iter().map(|(format, _)| Format::new(*format)).collect();
    unsafe { CreateFormatEnumerator(formats.len() as u32, formats.as_ptr(), target) }
}

extern "system" fn refuse(_: u64, _: u64, _: u64, _: u64) -> i32 {
    E_NOTIMPL
}

extern "system" fn no_advice(_: u64, _: u64, _: u64, _: u64, _: u64) -> i32 {
    NO_ADVICE
}

static DATA_TABLE: Table<12> = Table([
    query_data as *const (),
    HeldData::add_reference as *const (),
    HeldData::release as *const (),
    get as *const (),
    // GetDataHere.
    refuse as *const (),
    has as *const (),
    // GetCanonicalFormatEtc and SetData.
    refuse as *const (),
    refuse as *const (),
    list as *const (),
    // DAdvise, DUnadvise and EnumDAdvise.
    no_advice as *const (),
    no_advice as *const (),
    no_advice as *const (),
]);

type Source = Object<()>;

unsafe extern "system" fn query_source(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DROP_SOURCE]) }
}

extern "system" fn may_continue(_: u64, escape: i32, keys: u32) -> i32 {
    const LEFT_BUTTON: u32 = 1;
    match (escape != 0, keys & LEFT_BUTTON != 0) {
        (true, _) => CANCELLED,
        (_, false) => DROPPED,
        _ => S_OK,
    }
}

extern "system" fn show(_: u64, _effect: u32) -> i32 {
    USUAL_POINTERS
}

static SOURCE_TABLE: Table<5> = Table([
    query_source as *const (),
    Source::add_reference as *const (),
    Source::release as *const (),
    may_continue as *const (),
    show as *const (),
]);

/// Lets things be dropped on the window, when it receives the keyboard. If the program has not
/// started OLE, the control does, unless the thread uses COM together with others.
pub fn register(window: u64) {
    let Some(rich) = rich(window) else { return };
    let drag = &rich.drag;
    if drag.is_registered || drag.refuses_drops || host::host(window).is_some() {
        return;
    }
    let target = Target::create(rich.model.clone());
    // SAFETY: the object is from here, and whoever keeps it adds its own reference.
    unsafe {
        let mut status = RegisterDragDrop(window, target);
        if status == NOT_STARTED && OleInitialize(0) >= 0 {
            rich.drag.has_ole = true;
            status = RegisterDragDrop(window, target);
        }
        rich.drag.is_registered = status == S_OK;
        release(target);
    }
}

/// The same, the first time it is drawn.
pub fn register_once(window: u64) {
    let is_first =
        rich(window).is_some_and(|rich| !core::mem::replace(&mut rich.drag.was_tried, true));
    if is_first {
        register(window);
    }
}

/// The window is being destroyed.
pub fn revoke(window: u64, drag: &crate::input::Drag) {
    // SAFETY: it only looks for the window in a list, and ends what `register` started.
    unsafe {
        if drag.is_registered {
            RevokeDragDrop(window);
        }
        if drag.has_ole {
            OleUninitialize();
        }
    }
}

/// Drags the selection until it is dropped.
pub fn start(window: u64) {
    let Some(source) = rich(window) else { return };
    let (from, to) = source.range();
    if from == to || source.password != 0 {
        return;
    }
    let (text, rich_text) = text_and_rtf(source, from, to);
    let mut all = Vec::new();
    all.extend(rich_text.map(|data| (rtf_format(), data)));
    all.push((UNICODE_TEXT, text));
    let allowed = match source.is_read_only() {
        true => COPY,
        false => COPY | MOVE,
    };
    source.drag.taken = Some((from, to));
    let mut effect = NOTHING;
    // SAFETY: the objects are released when it ends. Meanwhile messages arrive, and the state is
    // not used.
    let status = unsafe {
        let is_ready = OleInitialize(0) >= 0;
        register(window);
        let (data, own) = (
            HeldData::create(&DATA_TABLE, Data { all }),
            Source::create(&SOURCE_TABLE, ()),
        );
        let status = DoDragDrop(data, own, allowed, &mut effect);
        release(own);
        release(data);
        if is_ready {
            OleUninitialize();
        }
        status
    };
    // The window may no longer exist.
    let Some(rich) = rich(window) else { return };
    rich.drag.land(None);
    // If it has been dropped here, it is already in its place.
    let is_elsewhere = rich.drag.taken.take().is_some();
    if status == DROPPED
        && effect == MOVE
        && is_elsewhere
        && !rich.is_read_only()
        && may_change_range(window, (from, to), (0, 0, 0))
        && let Some(rich) = crate::rich::rich(window)
    {
        rich.replace_range(Kind::Drop, from, to, Vec::new(), true);
    }
    if let Some(rich) = crate::rich::rich(window) {
        rich.todo.view = true;
    }
    settle(window);
}
