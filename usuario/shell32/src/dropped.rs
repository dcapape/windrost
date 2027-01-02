//! The files dropped on a window or held in the clipboard (`HDROP`): a block with a header and,
//! after it, the paths.

use crate::lazy::lazy;
use crate::text::wide;
use alloc::string::String;
use alloc::vec::Vec;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalFree(block: u64) -> u64;
    fn GlobalLock(block: u64) -> *const u8;
    fn GlobalSize(block: u64) -> usize;
    fn GlobalUnlock(block: u64) -> i32;
}

lazy! { c"user32.dll":
    fn GetWindowLongPtrW(window: u64, at: i32) -> i64;
    fn SetWindowLongPtrW(window: u64, at: i32, value: i64) -> i64;
}

/// `DROPFILES`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Header {
    /// Where the paths start.
    files: u32,
    point: [i32; 2],
    /// The point is relative to the screen, not to the inside of the window.
    outside: i32,
    wide: i32,
}

/// Reads a block without going outside it.
unsafe fn read<T>(drop: u64, action: impl FnOnce(&Header, &[u8]) -> T) -> Option<T> {
    unsafe {
        let start = GlobalLock(drop);
        if start.is_null() {
            return None;
        }
        let data = core::slice::from_raw_parts(start, GlobalSize(drop));
        let result = (data.len() >= size_of::<Header>()).then(|| {
            let header = start.cast::<Header>().read_unaligned();
            let files = data.get(header.files as usize..).unwrap_or(&[]);
            action(&header, files)
        });
        GlobalUnlock(drop);
        result
    }
}

/// The paths, separated by nulls and with one more at the end.
fn files(header: &Header, data: &[u8]) -> Vec<Vec<u16>> {
    if header.wide == 0 {
        let names = data.split(|&byte| byte == 0);
        let names = names.take_while(|name| !name.is_empty());
        return names
            .map(|name| wide(&String::from_utf8_lossy(name)))
            .collect();
    }
    let units = data.as_chunks::<2>().0.iter();
    let units: Vec<u16> = units.map(|&unit| u16::from_le_bytes(unit)).collect();
    let names = units.split(|&unit| unit == 0);
    let names = names.take_while(|name| !name.is_empty());
    names.map(<[u16]>::to_vec).collect()
}

/// What a block with those paths has inside.
pub fn block(paths: &[Vec<u16>]) -> Vec<u8> {
    const HEADER: u32 = size_of::<Header>() as u32;
    // Where they start, the point, whether it is relative to the screen and whether the texts are
    // two-byte.
    let header = [HEADER, 0, 0, 0, 1];
    let mut data: Vec<u8> = header.into_iter().flat_map(u32::to_le_bytes).collect();
    for path in paths {
        data.extend(path.iter().chain([&0]).flat_map(|unit| unit.to_le_bytes()));
    }
    data.extend([0, 0]);
    data
}

/// The paths of a block.
pub unsafe fn all(drop: u64) -> Vec<Vec<u16>> {
    unsafe { read(drop, files) }.unwrap_or_default()
}

/// Records whether a window wants files dropped on it. `DoDragDrop` looks at the style.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragAcceptFiles(window: u64, accept: i32) {
    const EXTENDED_STYLE: i32 = -20;
    const ACCEPT_FILES: i64 = 0x10;
    unsafe {
        let style = GetWindowLongPtrW(window, EXTENDED_STYLE);
        let new = match accept {
            0 => style & !ACCEPT_FILES,
            _ => style | ACCEPT_FILES,
        };
        SetWindowLongPtrW(window, EXTENDED_STYLE, new);
    }
}

/// With the number `0xFFFFFFFF` it says how many there are. Otherwise, copies a path and returns
/// its length; without a buffer to copy it to, what would be needed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryFileW(
    drop: u64,
    index: u32,
    target: *mut u16,
    size: u32,
) -> u32 {
    let files = unsafe { read(drop, files) }.unwrap_or_default();
    if index == u32::MAX {
        return files.len() as u32;
    }
    let Some(file) = files.get(index as usize) else {
        return 0;
    };
    if target.is_null() {
        return file.len() as u32;
    }
    if size == 0 {
        return 0;
    }
    let length = file.len().min(size as usize - 1);
    unsafe { crate::text::put(target, &file[..length]) };
    length as u32
}

/// Returns whether they were dropped inside the drawing area.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragQueryPoint(drop: u64, target: *mut [i32; 2]) -> i32 {
    let found = unsafe { read(drop, |header, _| (header.point, header.outside)) };
    let Some((point, outside)) = found else {
        return 0;
    };
    if !target.is_null() {
        unsafe { *target = point };
    }
    (outside == 0) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DragFinish(drop: u64) {
    if drop != 0 {
        unsafe { GlobalFree(drop) };
    }
}
