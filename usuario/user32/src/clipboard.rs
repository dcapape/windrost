//! Clipboard. The kernel keeps the data, so that all programs can see it.

use crate::class::registered;
use crate::message::{SendNotifyMessageW, send};
use crate::native::*;
use crate::text::{units, wide};
use crate::{Bool, FALSE, TRUE};
use alloc::string::String;
use alloc::vec::Vec;
use comun::user::Lock;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, size: usize) -> u64;
    fn GlobalFree(block: u64) -> u64;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalLock(block: u64) -> *mut u8;
    fn GlobalUnlock(block: u64) -> Bool;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn DeleteObject(object: u64) -> Bool;
}

const TEXT: u32 = 1;
const OEM_TEXT: u32 = 7;
const UNICODE_TEXT: u32 = 13;
/// A bitmap handle, and the two ways of keeping one in memory. The kernel makes each of these two
/// from the other one; the handle, which only works in one program, is made here.
const BITMAP: u32 = 2;
const IMAGE: u32 = 8;
const LONG_IMAGE: u32 = 17;

struct Clipboard {
    open: bool,
    owner: u64,
    /// Whether something has changed since it was opened.
    changed: bool,
    /// Blocks handed to the program, which belong to the clipboard.
    lent: Vec<u64>,
    /// The same with the bitmaps.
    bitmaps: Vec<u64>,
}

static CLIPBOARD: Lock<Clipboard> = Lock::new(Clipboard {
    open: false,
    owner: 0,
    changed: false,
    lent: Vec::new(),
    bitmaps: Vec::new(),
});

#[unsafe(no_mangle)]
pub extern "system" fn OpenClipboard(window: u64) -> Bool {
    let mut clipboard = CLIPBOARD.lock();
    if clipboard.open {
        return FALSE;
    }
    clipboard.open = true;
    clipboard.owner = window;
    for block in core::mem::take(&mut clipboard.lent) {
        unsafe { GlobalFree(block) };
    }
    for bitmap in core::mem::take(&mut clipboard.bitmaps) {
        // SAFETY: it belongs to the clipboard.
        unsafe { DeleteObject(bitmap) };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseClipboard() -> Bool {
    let (open, changed) = {
        let mut clipboard = CLIPBOARD.lock();
        let open = core::mem::take(&mut clipboard.open);
        (open, core::mem::take(&mut clipboard.changed))
    };
    if changed {
        SendNotifyMessageW(viewer(None), wm::DRAW_CLIPBOARD, 0, 0);
    }
    open as Bool
}

fn is_open() -> bool {
    let open = CLIPBOARD.lock().open;
    if !open {
        set_error(error::CLIPBOARD_NOT_OPEN);
    }
    open
}

#[unsafe(no_mangle)]
pub extern "system" fn EmptyClipboard() -> Bool {
    if !is_open() || request(operation::SET_CLIPBOARD, 0, [0; 4]).is_err() {
        return FALSE;
    }
    CLIPBOARD.lock().changed = true;
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetClipboardData(format: u32, block: u64) -> u64 {
    if !is_open() || block == 0 {
        return 0;
    }
    if format == BITMAP {
        return set_bitmap(block);
    }
    unsafe {
        let data = GlobalLock(block);
        let size = GlobalSize(block);
        let asked = [format as u64, data as u64, size as u64, 0];
        let done = request(operation::SET_CLIPBOARD, 0, asked).is_ok();
        GlobalUnlock(block);
        if !done {
            return 0;
        }
    }
    // Now the block belongs to the clipboard.
    let mut clipboard = CLIPBOARD.lock();
    clipboard.changed = true;
    clipboard.lent.push(block);
    block
}

fn set_bitmap(bitmap: u64) -> u64 {
    let Some(data) = crate::icon::packed(bitmap) else {
        set_error(error::INVALID_HANDLE);
        return 0;
    };
    // If the program has already given the pixels, those are worth more.
    let is_given = formats().0.iter().copied().any(is_image);
    let asked = [IMAGE as u64, data.as_ptr() as u64, data.len() as u64, 0];
    if !is_given && request(operation::SET_CLIPBOARD, 0, asked).is_err() {
        return 0;
    }
    let mut clipboard = CLIPBOARD.lock();
    clipboard.changed = true;
    clipboard.bitmaps.push(bitmap);
    bitmap
}

fn get_bitmap() -> u64 {
    let bitmap = read(IMAGE).map_or(0, |data| crate::icon::unpacked(&data));
    if bitmap != 0 {
        CLIPBOARD.lock().bitmaps.push(bitmap);
    }
    bitmap
}

fn read(format: u32) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    let mut length = 0u32;
    loop {
        let (target, capacity) = (data.as_mut_ptr() as u64, data.len() as u64);
        let asked = [format as u64, target, capacity, address(&mut length)];
        request(operation::GET_CLIPBOARD, 0, asked).ok()?;
        if length as usize <= data.len() {
            data.truncate(length as usize);
            return Some(data);
        }
        data.resize(length as usize, 0);
    }
}

fn is_narrow(format: u32) -> bool {
    matches!(format, TEXT | OEM_TEXT)
}

fn is_image(format: u32) -> bool {
    matches!(format, BITMAP | IMAGE | LONG_IMAGE)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardData(format: u32) -> u64 {
    const MOVABLE: u32 = 2;
    if !is_open() {
        return 0;
    }
    if format == BITMAP {
        return get_bitmap();
    }
    // The two text types are converted into each other on the fly.
    let data = read(format).or_else(|| match format {
        UNICODE_TEXT => {
            let text = read(TEXT)?;
            let text = text.split(|&byte| byte == 0).next()?;
            let units = String::from_utf8_lossy(text).into_owned();
            Some(
                units
                    .encode_utf16()
                    .chain([0])
                    .flat_map(u16::to_le_bytes)
                    .collect(),
            )
        }
        _ if is_narrow(format) => {
            let data = read(UNICODE_TEXT)?;
            let units = data
                .as_chunks()
                .0
                .iter()
                .map(|&unit| u16::from_le_bytes(unit));
            let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
            let mut text = String::from_utf16_lossy(&units).into_bytes();
            text.push(0);
            Some(text)
        }
        _ => None,
    });
    let Some(data) = data else {
        return 0;
    };
    unsafe {
        let block = GlobalAlloc(MOVABLE, data.len());
        let target = GlobalLock(block);
        if target.is_null() {
            return 0;
        }
        core::ptr::copy_nonoverlapping(data.as_ptr(), target, data.len());
        GlobalUnlock(block);
        CLIPBOARD.lock().lent.push(block);
        block
    }
}

/// Available formats and how many times it has changed.
pub fn formats() -> (Vec<u32>, u32) {
    let mut formats = alloc::vec![0u32; 64];
    let (mut count, mut changes) = (0u32, 0u32);
    let target = formats.as_mut_ptr() as u64;
    let asked = [target, 64, address(&mut count), address(&mut changes)];
    let _ = request(operation::CLIPBOARD_FORMATS, 0, asked);
    formats.truncate(count as usize);
    // Whoever looks for an image by going through them has to find the one it wants.
    if formats.iter().copied().any(is_image) {
        for format in [BITMAP, IMAGE, LONG_IMAGE] {
            if !formats.contains(&format) {
                formats.push(format);
            }
        }
    }
    (formats, changes)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsClipboardFormatAvailable(format: u32) -> Bool {
    let (formats, _) = formats();
    let is_text = |format: u32| format == UNICODE_TEXT || is_narrow(format);
    let same = |&other: &u32| other == format || is_text(format) && is_text(other);
    formats.iter().any(same) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn CountClipboardFormats() -> i32 {
    formats().0.len() as i32
}

#[unsafe(no_mangle)]
pub extern "system" fn EnumClipboardFormats(format: u32) -> u32 {
    let (formats, _) = formats();
    let next = match format {
        0 => 0,
        _ => formats
            .iter()
            .position(|&f| f == format)
            .map_or(usize::MAX, |at| at + 1),
    };
    // So that zero means that there are no more, and not an error.
    set_error(0);
    formats.get(next).copied().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardSequenceNumber() -> u32 {
    formats().1
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardOwner() -> u64 {
    CLIPBOARD.lock().owner
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClipboardFormatW(name: *const u16) -> u32 {
    register(unsafe { units(name) })
}

/// The names this program has given. Those of the others are not known: the number is derived from
/// the name, but not the other way around.
static NAMES: Lock<Vec<Vec<u16>>> = Lock::new(Vec::new());

fn register(name: &[u16]) -> u32 {
    let number = registered(name);
    let mut names = NAMES.lock();
    if !names.iter().any(|known| registered(known) == number) {
        names.push(name.to_vec());
    }
    number
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClipboardFormatNameW(
    format: u32,
    target: *mut u16,
    size: i32,
) -> i32 {
    let names = NAMES.lock();
    match names.iter().find(|name| registered(name) == format) {
        Some(name) => unsafe { crate::text::give(name, target, size) },
        None => {
            set_error(error::INVALID_PARAMETER);
            0
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RegisterClipboardFormatA(name: *const u8) -> u32 {
    let name = unsafe { wide(name) };
    register(name.strip_suffix(&[0]).unwrap_or(&name))
}

/// The window that learns about the changes, after setting another one if given. The previous ones
/// learn through the one that was set later: each one stores which one follows it.
fn viewer(new: Option<u64>) -> u64 {
    let mut old = 0u64;
    let change = new.is_some() as u64;
    let _ = request(
        operation::CLIPBOARD_VIEWER,
        new.unwrap_or(0),
        [address(&mut old), change, 0, 0],
    );
    old
}

#[unsafe(no_mangle)]
pub extern "system" fn SetClipboardViewer(window: u64) -> u64 {
    if info(window).is_none() {
        return 0;
    }
    let old = viewer(Some(window));
    // This way it learns about what was already there.
    SendNotifyMessageW(window, wm::DRAW_CLIPBOARD, 0, 0);
    old
}

/// Removes a window from the chain. If it is not the first one, the first is told, and it goes from
/// one to the next until the one that has `window` after it.
#[unsafe(no_mangle)]
pub extern "system" fn ChangeClipboardChain(window: u64, next: u64) -> Bool {
    let first = viewer(None);
    if first == window {
        viewer(Some(next));
        return TRUE;
    }
    if first != 0 {
        send(first, wm::CHANGE_CLIPBOARD_CHAIN, window, next);
    }
    FALSE
}

/// The one that has it open in this program.
#[unsafe(no_mangle)]
pub extern "system" fn GetOpenClipboardWindow() -> u64 {
    let clipboard = CLIPBOARD.lock();
    if clipboard.open { clipboard.owner } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetClipboardViewer() -> u64 {
    viewer(None)
}

/// The first available one of some formats: zero if there is nothing, and -1 if it is none of them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPriorityClipboardFormat(wanted: *const u32, count: i32) -> i32 {
    if CountClipboardFormats() == 0 {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let wanted = unsafe { core::slice::from_raw_parts(wanted, count.max(0) as usize) };
    let is_there = |&&format: &&u32| IsClipboardFormatAvailable(format) != FALSE;
    wanted
        .iter()
        .find(is_there)
        .map_or(-1, |&format| format as i32)
}

/// This other way of being notified does not exist here.
#[unsafe(no_mangle)]
pub extern "system" fn AddClipboardFormatListener(_: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveClipboardFormatListener(_: u64) -> Bool {
    FALSE
}

/// Current text, for a control.
pub fn text(window: u64) -> Option<Vec<u16>> {
    if OpenClipboard(window) == FALSE {
        return None;
    }
    let block = GetClipboardData(UNICODE_TEXT);
    let text = (block != 0).then(|| unsafe {
        // SAFETY: the block belongs to this program and does not change while it is open.
        let data = GlobalLock(block) as *const u16;
        let all = core::slice::from_raw_parts(data, GlobalSize(block) / 2);
        let text = all.split(|&unit| unit == 0).next().unwrap_or(&[]).to_vec();
        GlobalUnlock(block);
        text
    });
    CloseClipboard();
    text
}

/// Replaces the contents with a text.
pub fn put_text(window: u64, text: &[u16]) -> bool {
    const MOVABLE: u32 = 2;
    if OpenClipboard(window) == FALSE {
        return false;
    }
    EmptyClipboard();
    // SAFETY: the block has room for the text and its null.
    let done = unsafe {
        let block = GlobalAlloc(MOVABLE, (text.len() + 1) * 2);
        let target = GlobalLock(block) as *mut u16;
        if !target.is_null() {
            target.copy_from_nonoverlapping(text.as_ptr(), text.len());
            *target.add(text.len()) = 0;
            GlobalUnlock(block);
        }
        SetClipboardData(UNICODE_TEXT, block) != 0
    };
    CloseClipboard();
    done
}
