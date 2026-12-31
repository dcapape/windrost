//! Console: the main one, which is the whole screen, and those that have a window.

use crate::native::{NtConsoleControl, NtWriteFile, parameters};
use crate::process::ExitProcess;
use crate::text::{CP_UTF8, to_wide, wide};
use crate::{Bool, FALSE, TRUE, error, fail, finish};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::console::*;
use comun::nt::{IoStatus, Status};
use comun::user::Lock;
use comun::utf7;
use core::ptr;

const STD_INPUT: u32 = -10_i32 as u32;
const STD_OUTPUT: u32 = -11_i32 as u32;
const STD_ERROR: u32 = -12_i32 as u32;

fn standard(which: u32) -> Option<&'static mut u64> {
    // SAFETY: the parameters live as long as the process, which has a single thread.
    let parameters = unsafe { &mut *parameters() };
    match which {
        STD_INPUT => Some(&mut parameters.standard_input),
        STD_OUTPUT => Some(&mut parameters.standard_output),
        STD_ERROR => Some(&mut parameters.standard_error),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetStdHandle(which: u32) -> u64 {
    match standard(which) {
        Some(handle) => *handle,
        None => {
            fail(error::INVALID_HANDLE);
            crate::INVALID_HANDLE
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetStdHandle(which: u32, new: u64) -> Bool {
    match standard(which) {
        Some(handle) => {
            *handle = new;
            TRUE
        }
        None => fail(error::INVALID_HANDLE),
    }
}

/// The code pages of what is read and what is written.
fn code_pages() -> [u32; 2] {
    let mut pages = [CP_UTF8; 2];
    let _ = control(GET_PAGES, 0, [address(&mut pages), 0, 0, 0]);
    pages
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleCP() -> u32 {
    code_pages()[0]
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleOutputCP() -> u32 {
    code_pages()[1]
}

/// All those that share the console use it from then on.
fn set_code_page(which: u32, code_page: u32) -> Bool {
    let Some(table) = crate::pages::table(code_page) else {
        return fail(error::INVALID_PARAMETER);
    };
    let place = table.as_ptr() as u64;
    let arguments = [which as u64, code_page as u64, place, table.len() as u64];
    finish(control(SET_PAGE, 0, arguments))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleCP(code_page: u32) -> Bool {
    set_code_page(FOR_INPUT, code_page)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleOutputCP(code_page: u32) -> Bool {
    set_code_page(FOR_OUTPUT, code_page)
}

/// Requests an operation from the kernel.
fn control(operation: u32, console: u64, arguments: [u64; 4]) -> Result<(), Status> {
    let [a, b, c, d] = arguments;
    // SAFETY: the kernel checks the addresses.
    unsafe { NtConsoleControl(operation, console, a, b, c, d) }
        .ok()
        .map(drop)
        // For Win32, anything that is not a console is an invalid handle.
        .map_err(|status| match status {
            Status::OBJECT_TYPE_MISMATCH => Status::INVALID_HANDLE,
            status => status,
        })
}

fn address<T>(value: &mut T) -> u64 {
    &raw mut *value as u64
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleMode(console: u64, mode: *mut u32) -> Bool {
    let mut found = 0_u32;
    let result = control(GET_MODE, console, [address(&mut found), 0, 0, 0]);
    finish(result.map(|()| unsafe { *mode = found }))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleMode(console: u64, mode: u32) -> Bool {
    finish(control(SET_MODE, console, [mode as u64, 0, 0, 0]))
}

// --- Escribir ---

/// Whatever the code page is.
unsafe fn write(console: u64, text: &str, count: u32, written: *mut u32) -> Bool {
    /// What the kernel accepts at once, with room to spare.
    const MOST: usize = 1 << 16;
    let mut rest = text;
    loop {
        let (start, end) = rest.split_at(rest.floor_char_boundary(MOST));
        let arguments = [start.as_ptr() as u64, start.len() as u64, 0, 0];
        // With nothing to write, whether it is a console is also checked.
        if let Err(status) = control(WRITE, console, arguments) {
            return finish(Err(status));
        }
        rest = end;
        if rest.is_empty() {
            break;
        }
    }
    if !written.is_null() {
        unsafe { *written = count };
    }
    TRUE
}

/// The elements of a table that may be missing if it is empty.
unsafe fn slice<'a, T>(data: *const T, count: u32) -> &'a [T] {
    if data.is_null() || count == 0 {
        return &[];
    }
    // SAFETY: the caller guarantees it.
    unsafe { core::slice::from_raw_parts(data, count as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleA(
    console: u64,
    text: *const u8,
    count: u32,
    written: *mut u32,
    _reserved: u64,
) -> Bool {
    unsafe {
        let mut mode = 0_u32;
        if let Err(status) = control(GET_MODE, console, [address(&mut mode), 0, 0, 0]) {
            return finish(Err(status));
        }
        let mut io = IoStatus::default();
        let none = ptr::null();
        // The kernel knows the page of the console.
        let status = NtWriteFile(console, 0, 0, 0, &mut io, text, count, none, ptr::null());
        finish(status.ok().map(|_| {
            if !written.is_null() {
                *written = count;
            }
        }))
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleW(
    console: u64,
    text: *const u16,
    count: u32,
    written: *mut u32,
    _reserved: u64,
) -> Bool {
    unsafe {
        let text = String::from_utf16_lossy(slice(text, count));
        write(console, &text, count, written)
    }
}

// --- Leer ---

/// `CONSOLE_READCONSOLE_CONTROL`.
#[repr(C)]
pub struct ReadOptions {
    length: u32,
    initial: u32,
    wakeup: u32,
    key_state: u32,
}

fn read_text(
    console: u64,
    target: *mut u16,
    size: u32,
    control: &mut ReadControl,
) -> Result<u32, Status> {
    let arguments = [target as u64, size as u64, address(control), 0];
    match self::control(READ, console, arguments) {
        // With Ctrl+C the read ends successfully, with nothing read, and this error is left.
        Err(Status::CANCELLED) => {
            finish(Err(Status::CANCELLED));
            Ok(0)
        }
        result => result.map(|()| control.count),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleW(
    console: u64,
    target: *mut u16,
    size: u32,
    count: *mut u32,
    options: *mut ReadOptions,
) -> Bool {
    let mut control = ReadControl::default();
    let options = unsafe { options.as_mut() };
    if let Some(options) = &options {
        (control.initial, control.wakeup) = (options.initial, options.wakeup);
    }
    let read = read_text(console, target, size, &mut control);
    if let Some(options) = options {
        options.key_state = control.state;
    }
    finish(read.map(|read| unsafe { *count = read }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleA(
    console: u64,
    target: *mut u8,
    size: u32,
    count: *mut u32,
    _options: *const ReadOptions,
) -> Bool {
    let page = GetConsoleCP();
    // What a unit can take, at most: this way it always fits.
    let most = match crate::pages::size(page) {
        Some(size @ (1..=2 | utf7::MOST)) => size as usize,
        _ => 3,
    };
    let mut units = alloc::vec![0_u16; (size as usize / most).max(1)];
    let mut control = ReadControl::default();
    let read = read_text(
        console,
        units.as_mut_ptr(),
        units.len() as u32,
        &mut control,
    );
    finish(read.map(|read| {
        let units = &units[..read as usize];
        let text = match page {
            CP_UTF8 => String::from_utf16_lossy(units).into_bytes(),
            _ => crate::pages::encode(page, units, b"?", true).map_or(Vec::new(), |found| found.0),
        };
        let length = text.len().min(size as usize);
        unsafe {
            target.copy_from_nonoverlapping(text.as_ptr(), length);
            *count = length as u32;
        }
    }))
}

unsafe fn read_records(
    console: u64,
    target: *mut InputRecord,
    size: u32,
    count: *mut u32,
    flags: u32,
) -> Bool {
    let arguments = [target as u64, size as u64, count as u64, flags as u64];
    finish(control(READ_RECORDS, console, arguments))
}

/// The `A` versions give each character in a single byte.
unsafe fn narrow(records: *mut InputRecord, count: *const u32) {
    unsafe {
        for record in core::slice::from_raw_parts_mut(records, *count as usize) {
            if record.kind == InputRecord::KEY && record.character > 0x7F {
                let page = GetConsoleCP();
                let unit = [record.character];
                let known =
                    (page != CP_UTF8).then(|| crate::pages::encode(page, &unit, b"?", true));
                record.character = match known.flatten().as_ref().map(|found| &found.0[..]) {
                    Some(&[byte]) => byte as u16,
                    _ => b'?' as u16,
                };
            }
        }
    }
}

macro_rules! record_functions {
    ($($wide:ident $ansi:ident = $flags:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide(
            console: u64,
            target: *mut InputRecord,
            size: u32,
            count: *mut u32,
        ) -> Bool {
            unsafe { read_records(console, target, size, count, $flags) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $ansi(
            console: u64,
            target: *mut InputRecord,
            size: u32,
            count: *mut u32,
        ) -> Bool {
            unsafe {
                let done = read_records(console, target, size, count, $flags);
                if done != FALSE {
                    narrow(target, count);
                }
                done
            }
        }
    )* };
}

record_functions! {
    ReadConsoleInputW ReadConsoleInputA = 0;
    PeekConsoleInputW PeekConsoleInputA = PEEK | NO_WAIT;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleInputExW(
    console: u64,
    target: *mut InputRecord,
    size: u32,
    count: *mut u32,
    flags: u16,
) -> Bool {
    // CONSOLE_READ_NOREMOVE and CONSOLE_READ_NOWAIT have the same values as our own.
    unsafe { read_records(console, target, size, count, flags as u32) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleInputW(
    console: u64,
    records: *const InputRecord,
    count: u32,
    written: *mut u32,
) -> Bool {
    let result = control(WRITE_RECORDS, console, [records as u64, count as u64, 0, 0]);
    finish(result.map(|()| unsafe { *written = count }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleInputA(
    console: u64,
    records: *const InputRecord,
    count: u32,
    written: *mut u32,
) -> Bool {
    unsafe { WriteConsoleInputW(console, records, count, written) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberOfConsoleInputEvents(console: u64, count: *mut u32) -> Bool {
    finish(control(COUNT, console, [count as u64, 0, 0, 0]))
}

#[unsafe(no_mangle)]
pub extern "system" fn FlushConsoleInputBuffer(console: u64) -> Bool {
    finish(control(FLUSH, console, [0; 4]))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNumberOfConsoleMouseButtons(count: *mut u32) -> Bool {
    unsafe { *count = 3 };
    TRUE
}

// --- Pantalla ---

/// `COORD`, which travels in a single register.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Coordinates {
    pub x: i16,
    pub y: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct SmallRect {
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ScreenBufferInfo {
    size: Coordinates,
    cursor: Coordinates,
    attributes: u16,
    window: SmallRect,
    maximum: Coordinates,
}

fn screen(console: u64) -> Result<ScreenInfo, Status> {
    let mut info = ScreenInfo::default();
    control(GET_SCREEN, console, [address(&mut info), 0, 0, 0])?;
    Ok(info)
}

fn describe(info: &ScreenInfo) -> ScreenBufferInfo {
    let size = Coordinates {
        x: info.columns as i16,
        y: info.rows as i16,
    };
    ScreenBufferInfo {
        size,
        cursor: Coordinates {
            x: info.column as i16,
            y: info.row as i16,
        },
        attributes: info.attribute,
        window: SmallRect {
            left: 0,
            top: 0,
            right: size.x - 1,
            bottom: size.y - 1,
        },
        maximum: size,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleScreenBufferInfo(
    console: u64,
    target: *mut ScreenBufferInfo,
) -> Bool {
    finish(screen(console).map(|info| unsafe { *target = describe(&info) }))
}

/// `CONSOLE_SCREEN_BUFFER_INFOEX`.
#[repr(C)]
pub struct ScreenBufferInfoEx {
    length: u32,
    basic: ScreenBufferInfo,
    popup_attributes: u16,
    full_screen: Bool,
    colors: [u32; 16],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleScreenBufferInfoEx(
    console: u64,
    target: *mut ScreenBufferInfoEx,
) -> Bool {
    finish(screen(console).map(|info| unsafe {
        let target = &mut *target;
        target.basic = describe(&info);
        target.popup_attributes = 0xF5;
        target.full_screen = FALSE;
        // The classic colors, in the red, green and blue order of `COLORREF`.
        for (index, color) in target.colors.iter_mut().enumerate() {
            let level = if index & 8 != 0 { 0xFF } else { 0x80 };
            let part = |bit: usize| if index & bit != 0 { level } else { 0 };
            *color = part(4) | part(2) << 8 | part(1) << 16;
        }
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleScreenBufferInfoEx(console: u64, _info: u64) -> Bool {
    finish(screen(console).map(drop))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetLargestConsoleWindowSize(console: u64) -> Coordinates {
    match screen(console) {
        Ok(info) => describe(&info).maximum,
        Err(status) => {
            finish(Err(status));
            Coordinates::default()
        }
    }
}

/// The screen has a fixed size: only what fits in it is accepted.
#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleScreenBufferSize(console: u64, _size: Coordinates) -> Bool {
    finish(screen(console).map(drop))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleWindowInfo(console: u64, _absolute: Bool, _window: u64) -> Bool {
    finish(screen(console).map(drop))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleCursorPosition(console: u64, at: Coordinates) -> Bool {
    let arguments = [at.x as u16 as u64, at.y as u16 as u64, 0, 0];
    finish(control(SET_POSITION, console, arguments))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleTextAttribute(console: u64, attribute: u16) -> Bool {
    finish(control(SET_ATTRIBUTE, console, [attribute as u64, 0, 0, 0]))
}

/// `CONSOLE_CURSOR_INFO`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct CursorInfo {
    size: u32,
    visible: Bool,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleCursorInfo(console: u64, target: *mut CursorInfo) -> Bool {
    finish(screen(console).map(|info| unsafe {
        *target = CursorInfo {
            size: info.cursor_size as u32,
            visible: info.cursor_visible as Bool,
        }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleCursorInfo(console: u64, new: *const CursorInfo) -> Bool {
    let CursorInfo { size, visible } = unsafe { *new };
    let arguments = [size as u64, (visible != FALSE) as u64, 0, 0];
    finish(control(SET_CURSOR, console, arguments))
}

fn read_cells(console: u64, at: Coordinates, count: usize) -> Result<Vec<CharInfo>, Status> {
    let info = screen(console)?;
    let (x, y) = (at.x as u16, at.y as u16);
    if x >= info.columns || y >= info.rows {
        return Err(Status::INVALID_PARAMETER);
    }
    let start = y as usize * info.columns as usize + x as usize;
    let total = info.columns as usize * info.rows as usize;
    let mut cells = alloc::vec![CharInfo::default(); count.min(total - start)];
    let target = cells.as_mut_ptr() as u64;
    let arguments = [target, cells.len() as u64, x as u64, y as u64];
    control(READ_CELLS, console, arguments)?;
    Ok(cells)
}

fn write_cells(console: u64, at: Coordinates, cells: &[CharInfo]) -> Result<(), Status> {
    let (x, y) = (at.x as u16 as u64, at.y as u16 as u64);
    let arguments = [cells.as_ptr() as u64, cells.len() as u64, x, y];
    control(WRITE_CELLS, console, arguments)
}

/// Changes consecutive cells. `edit` receives the number of each one.
fn edit_cells(
    console: u64,
    at: Coordinates,
    count: usize,
    changed: *mut u32,
    edit: impl Fn(usize, &mut CharInfo),
) -> Bool {
    let result = read_cells(console, at, count).and_then(|mut cells| {
        cells.iter_mut().enumerate().for_each(|(i, c)| edit(i, c));
        write_cells(console, at, &cells)?;
        // SAFETY: the caller guarantees it.
        unsafe { *changed = cells.len() as u32 };
        Ok(())
    });
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FillConsoleOutputCharacterW(
    console: u64,
    character: u16,
    count: u32,
    at: Coordinates,
    written: *mut u32,
) -> Bool {
    edit_cells(console, at, count as usize, written, |_, cell| {
        cell.character = character
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FillConsoleOutputCharacterA(
    console: u64,
    character: u8,
    count: u32,
    at: Coordinates,
    written: *mut u32,
) -> Bool {
    unsafe { FillConsoleOutputCharacterW(console, character as u16, count, at, written) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FillConsoleOutputAttribute(
    console: u64,
    attribute: u16,
    count: u32,
    at: Coordinates,
    written: *mut u32,
) -> Bool {
    edit_cells(console, at, count as usize, written, |_, cell| {
        cell.attribute = attribute
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputCharacterW(
    console: u64,
    text: *const u16,
    count: u32,
    at: Coordinates,
    written: *mut u32,
) -> Bool {
    let text = unsafe { slice(text, count) };
    edit_cells(console, at, text.len(), written, |i, cell| {
        cell.character = text[i]
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputCharacterA(
    console: u64,
    text: *const u8,
    count: u32,
    at: Coordinates,
    written: *mut u32,
) -> Bool {
    let text = String::from_utf8_lossy(unsafe { slice(text, count) });
    let text: Vec<u16> = text.encode_utf16().collect();
    edit_cells(console, at, text.len(), written, |i, cell| {
        cell.character = text[i]
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputAttribute(
    console: u64,
    attributes: *const u16,
    count: u32,
    at: Coordinates,
    written: *mut u32,
) -> Bool {
    let attributes = unsafe { slice(attributes, count) };
    edit_cells(console, at, attributes.len(), written, |i, cell| {
        cell.attribute = attributes[i]
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputCharacterW(
    console: u64,
    target: *mut u16,
    count: u32,
    at: Coordinates,
    read: *mut u32,
) -> Bool {
    finish(read_cells(console, at, count as usize).map(|cells| unsafe {
        for (index, cell) in cells.iter().enumerate() {
            *target.add(index) = cell.character;
        }
        *read = cells.len() as u32;
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputCharacterA(
    console: u64,
    target: *mut u8,
    count: u32,
    at: Coordinates,
    read: *mut u32,
) -> Bool {
    finish(read_cells(console, at, count as usize).map(|cells| unsafe {
        for (index, cell) in cells.iter().enumerate() {
            *target.add(index) = u8::try_from(cell.character)
                .ok()
                .filter(u8::is_ascii)
                .unwrap_or(b'?');
        }
        *read = cells.len() as u32;
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputAttribute(
    console: u64,
    target: *mut u16,
    count: u32,
    at: Coordinates,
    read: *mut u32,
) -> Bool {
    finish(read_cells(console, at, count as usize).map(|cells| unsafe {
        for (index, cell) in cells.iter().enumerate() {
            *target.add(index) = cell.attribute;
        }
        *read = cells.len() as u32;
    }))
}

/// Clips a rectangle to the screen. Also returns how much has been removed on the left and at the
/// top.
fn clip(rect: SmallRect, info: &ScreenInfo) -> (SmallRect, i16, i16) {
    let clipped = SmallRect {
        left: rect.left.max(0),
        top: rect.top.max(0),
        right: rect.right.min(info.columns as i16 - 1),
        bottom: rect.bottom.min(info.rows as i16 - 1),
    };
    (clipped, clipped.left - rect.left, clipped.top - rect.top)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputW(
    console: u64,
    cells: *const CharInfo,
    size: Coordinates,
    from: Coordinates,
    region: *mut SmallRect,
) -> Bool {
    let result = screen(console).and_then(|info| unsafe {
        let mut wanted = *region;
        wanted.right = wanted.right.min(wanted.left + size.x - from.x - 1);
        wanted.bottom = wanted.bottom.min(wanted.top + size.y - from.y - 1);
        let (rect, skipped_x, skipped_y) = clip(wanted, &info);
        *region = rect;
        if rect.right < rect.left {
            return Ok(());
        }
        let width = (rect.right - rect.left + 1) as usize;
        for y in rect.top..=rect.bottom {
            let row = (from.y + skipped_y + y - rect.top) as usize;
            let start = row * size.x as usize + (from.x + skipped_x) as usize;
            let line = core::slice::from_raw_parts(cells.add(start), width);
            write_cells(console, Coordinates { x: rect.left, y }, line)?;
        }
        Ok(())
    });
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WriteConsoleOutputA(
    console: u64,
    cells: *const CharInfo,
    size: Coordinates,
    from: Coordinates,
    region: *mut SmallRect,
) -> Bool {
    unsafe { WriteConsoleOutputW(console, cells, size, from, region) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputW(
    console: u64,
    cells: *mut CharInfo,
    size: Coordinates,
    to: Coordinates,
    region: *mut SmallRect,
) -> Bool {
    let result = screen(console).and_then(|info| unsafe {
        let mut wanted = *region;
        wanted.right = wanted.right.min(wanted.left + size.x - to.x - 1);
        wanted.bottom = wanted.bottom.min(wanted.top + size.y - to.y - 1);
        let (rect, skipped_x, skipped_y) = clip(wanted, &info);
        *region = rect;
        if rect.right < rect.left {
            return Ok(());
        }
        let width = (rect.right - rect.left + 1) as usize;
        for y in rect.top..=rect.bottom {
            let line = read_cells(console, Coordinates { x: rect.left, y }, width)?;
            let row = (to.y + skipped_y + y - rect.top) as usize;
            let start = row * size.x as usize + (to.x + skipped_x) as usize;
            cells
                .add(start)
                .copy_from_nonoverlapping(line.as_ptr(), line.len());
        }
        Ok(())
    });
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ReadConsoleOutputA(
    console: u64,
    cells: *mut CharInfo,
    size: Coordinates,
    to: Coordinates,
    region: *mut SmallRect,
) -> Bool {
    unsafe { ReadConsoleOutputW(console, cells, size, to, region) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollConsoleScreenBufferW(
    console: u64,
    region: *const SmallRect,
    limits: *const SmallRect,
    target: Coordinates,
    fill: *const CharInfo,
) -> Bool {
    let result = screen(console).and_then(|info| unsafe {
        let all = describe(&info).window;
        let limits = clip(limits.as_ref().copied().unwrap_or(all), &info).0;
        let (region, skipped_x, skipped_y) = clip(*region, &info);
        if region.right < region.left || region.bottom < region.top {
            return Ok(());
        }
        let (columns, corner) = (info.columns as usize, Coordinates::default());
        let old = read_cells(console, corner, columns * info.rows as usize)?;
        let mut new = old.clone();
        let inside = |x: i16, y: i16| {
            (limits.left..=limits.right).contains(&x) && (limits.top..=limits.bottom).contains(&y)
        };
        let at = |x: i16, y: i16| y as usize * columns + x as usize;
        for y in region.top..=region.bottom {
            for x in region.left..=region.right {
                if inside(x, y) {
                    new[at(x, y)] = *fill;
                }
            }
        }
        for y in region.top..=region.bottom {
            for x in region.left..=region.right {
                let to_x = target.x + skipped_x + x - region.left;
                let to_y = target.y + skipped_y + y - region.top;
                if inside(to_x, to_y) {
                    new[at(to_x, to_y)] = old[at(x, y)];
                }
            }
        }
        write_cells(console, corner, &new)
    });
    finish(result)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScrollConsoleScreenBufferA(
    console: u64,
    region: *const SmallRect,
    limits: *const SmallRect,
    target: Coordinates,
    fill: *const CharInfo,
) -> Bool {
    unsafe { ScrollConsoleScreenBufferW(console, region, limits, target, fill) }
}

/// There is only one screen.
#[unsafe(no_mangle)]
pub extern "system" fn CreateConsoleScreenBuffer(_: u32, _: u32, _: u64, _: u32, _: u64) -> u64 {
    fail(error::NOT_SUPPORTED);
    crate::INVALID_HANDLE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleActiveScreenBuffer(console: u64) -> Bool {
    finish(screen(console).map(drop))
}

/// `CONSOLE_FONT_INFOEX`.
#[repr(C)]
pub struct FontInfoEx {
    length: u32,
    index: u32,
    size: Coordinates,
    family: u32,
    weight: u32,
    name: [u16; 32],
}

const FONT_SIZE: Coordinates = Coordinates { x: 8, y: 16 };

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCurrentConsoleFontEx(
    console: u64,
    _maximum: Bool,
    target: *mut FontInfoEx,
) -> Bool {
    finish(screen(console).map(|_| unsafe {
        let target = &mut *target;
        (target.index, target.size) = (0, FONT_SIZE);
        (target.family, target.weight) = (0x30, 400);
        target.name = [0; 32];
        let name = "Terminal".encode_utf16();
        target.name.iter_mut().zip(name).for_each(|(to, c)| *to = c);
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCurrentConsoleFontEx(console: u64, _maximum: Bool, _new: u64) -> Bool {
    finish(screen(console).map(drop))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleFontSize(_console: u64, _font: u32) -> Coordinates {
    FONT_SIZE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleDisplayMode(mode: *mut u32) -> Bool {
    unsafe { *mode = 1 }; // pantalla completa
    TRUE
}

// --- Title ---

fn title() -> Vec<u16> {
    let mut title = alloc::vec![0_u16; 256];
    loop {
        let mut length = 0_u32;
        let size = title.len() as u64;
        let arguments = [title.as_mut_ptr() as u64, size, address(&mut length), 0];
        if control(GET_TITLE, 0, arguments).is_err() {
            return Vec::new();
        }
        let fits = length as usize <= title.len();
        title.resize(length as usize, 0);
        if fits {
            return title;
        }
    }
}

/// Copies whatever fits and returns the whole length.
unsafe fn copy_title<T: Copy + Default>(title: &[T], target: *mut T, size: u32) -> u32 {
    if size > 0 {
        let count = title.len().min(size as usize - 1);
        unsafe {
            target.copy_from_nonoverlapping(title.as_ptr(), count);
            *target.add(count) = T::default();
        }
    }
    title.len() as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleTitleW(target: *mut u16, size: u32) -> u32 {
    unsafe { copy_title(&title(), target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleTitleA(target: *mut u8, size: u32) -> u32 {
    let title = String::from_utf16_lossy(&title());
    unsafe { copy_title(title.as_bytes(), target, size) }
}

fn set_title(title: &[u16]) -> Bool {
    let arguments = [title.as_ptr() as u64, title.len() as u64, 0, 0];
    finish(control(SET_TITLE, 0, arguments))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleTitleW(title: *const u16) -> Bool {
    set_title(unsafe { wide(title) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetConsoleTitleA(title: *const u8) -> Bool {
    let title = unsafe { to_wide(title) };
    set_title(title.strip_suffix(&[0]).unwrap_or(&title))
}

// --- The console and its processes ---

type Handler = extern "system" fn(u32) -> Bool;

/// Functions of the program that handle Ctrl+C: first, the last one to arrive.
static HANDLERS: Lock<Vec<Handler>> = Lock::new(Vec::new());

/// Tells the kernel who handles notifications in this process.
pub fn start() {
    let _ = control(SET_HANDLER, 0, [dispatch as *const () as u64, 0, 0, 0]);
}

/// Function of the thread that the kernel creates to deliver a notification.
extern "system" fn dispatch(event: u64) -> u32 {
    let handlers = HANDLERS.lock().clone();
    let handled = |handler: &Handler| handler(event as u32) != FALSE;
    if !handlers.iter().rev().any(handled) {
        ExitProcess(Status::CONTROL_C_EXIT.0);
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SetConsoleCtrlHandler(handler: Option<Handler>, add: Bool) -> Bool {
    let Some(handler) = handler else {
        return finish(control(IGNORE_CONTROL_C, 0, [add as u64, 0, 0, 0]));
    };
    let mut handlers = HANDLERS.lock();
    if add != FALSE {
        handlers.push(handler);
        return TRUE;
    }
    let same = |&other: &Handler| other as usize == handler as usize;
    match handlers.iter().rposition(same) {
        Some(index) => {
            handlers.remove(index);
            TRUE
        }
        None => fail(error::INVALID_PARAMETER),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> Bool {
    if event > CONTROL_BREAK {
        return fail(error::INVALID_PARAMETER);
    }
    finish(control(SEND_CONTROL, 0, [event as u64, group as u64, 0, 0]))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetConsoleProcessList(target: *mut u32, size: u32) -> u32 {
    let mut count = 0_u32;
    let arguments = [target as u64, size as u64, address(&mut count), 0];
    finish(control(PROCESSES, 0, arguments));
    count
}

/// Takes to the console of the process the input and output that were not going to a file or a
/// pipe.
fn use_console() {
    const READ_WRITE: u32 = 0xC000_0000;
    const SHARE: u32 = 3;
    const OPEN_EXISTING: u32 = 3;
    const DISK: u32 = 1;
    const PIPE: u32 = 3;
    let names = [
        (STD_INPUT, "CONIN$\0"),
        (STD_OUTPUT, "CONOUT$\0"),
        (STD_ERROR, "CONOUT$\0"),
    ];
    for (which, name) in names {
        let is_redirected = |handle| matches!(crate::file::GetFileType(handle), DISK | PIPE);
        if standard(which).is_none_or(|handle| *handle != 0 && is_redirected(*handle)) {
            continue;
        }
        let name: Vec<u16> = name.encode_utf16().collect();
        // SAFETY: the name ends in a null.
        let console = unsafe {
            let none = ptr::null();
            let name = name.as_ptr();
            crate::file::CreateFileW(name, READ_WRITE, SHARE, none, OPEN_EXISTING, 0, 0)
        };
        if console != u64::MAX {
            SetStdHandle(which, console);
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn AllocConsole() -> Bool {
    let mut new = 0u32;
    let done = control(ATTACH, 0, [NEW as u64, 0, address(&mut new), 0]);
    if finish(done) == FALSE {
        return FALSE;
    }
    use_console();
    if new != 0 {
        crate::process::show_console(new, 0);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn AttachConsole(process: u32) -> Bool {
    let done = control(ATTACH, 0, [OF_PROCESS as u64, process as u64, 0, 0]);
    if finish(done) == FALSE {
        return FALSE;
    }
    use_console();
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn FreeConsole() -> Bool {
    finish(control(ATTACH, 0, [DETACH as u64, 0, 0, 0]))
}

/// The main one is not in any window.
#[unsafe(no_mangle)]
pub extern "system" fn GetConsoleWindow() -> u64 {
    let mut window = 0u64;
    let _ = control(WINDOW, 0, [address(&mut window), 0, 0, 0]);
    window
}
