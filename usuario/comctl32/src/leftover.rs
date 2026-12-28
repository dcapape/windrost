//! Old things that some programs still use: reading and saving lists in an `IStream`, lists whose
//! items are dragged, button bars made in one go and text with a shadow.

use crate::images::*;
use crate::native::*;
use crate::pointers::{DPA_Create, DPA_InsertPtr, Pointers};
use crate::subclass::*;
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;

const S_OK: i32 = 0;
const S_FALSE: i32 = 1;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;

// --- `IStream` ---

type Move = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;

/// Reads (3) or writes (4) everything requested.
unsafe fn transfer(stream: u64, method: usize, data: *mut u8, size: usize) -> bool {
    let mut done = 0;
    // SAFETY: it is an `IStream`, and its table starts with `IUnknown`.
    let status = unsafe {
        let table = *(stream as *const *const Move);
        (*table.add(method))(stream, data, size as u32, &mut done)
    };
    status >= 0 && done as usize == size
}

unsafe fn read(stream: u64, size: usize) -> Option<Vec<u8>> {
    /// More than this is not a real list.
    const MOST: usize = 64 << 20;
    if stream == 0 || size > MOST {
        return None;
    }
    let mut data = alloc::vec![0; size];
    // SAFETY: the requested ones fit.
    unsafe { transfer(stream, 3, data.as_mut_ptr(), size) }.then_some(data)
}

unsafe fn write(stream: u64, data: &[u8]) -> bool {
    // SAFETY: it is not changed when writing.
    stream != 0 && unsafe { transfer(stream, 4, data.as_ptr().cast_mut(), data.len()) }
}

fn half(data: &[u8], at: usize) -> i32 {
    i16::from_le_bytes([data[at], data[at + 1]]) as i32
}

fn word(data: &[u8], at: usize) -> i32 {
    half(data, at) & 0xFFFF | half(data, at + 2) << 16
}

// --- Saved image lists ---

/// `ILFILEHEADER`: "IL", the version, how many there are, how many fit, by how many it grows, their
/// size, the background, the options and the four overlays.
const LIST_HEADER: usize = 28;
const LIST_MAGIC: i32 = 0x4C49;
const LIST_VERSION: i32 = 0x0101;
/// The images go in rows of four.
const ACROSS: i32 = 4;
const FILE_HEADER: usize = 14;
const INFO_HEADER: usize = 40;

struct Picture {
    width: i32,
    height: i32,
    depth: i32,
    /// Top to bottom, with red in the middle.
    pixels: Vec<u32>,
}

/// Reads an uncompressed `.bmp` file, and nothing of what comes after it.
unsafe fn read_picture(stream: u64) -> Option<Picture> {
    // SAFETY: it is the caller's `IStream`.
    unsafe {
        let head = read(stream, FILE_HEADER + INFO_HEADER)?;
        let info = &head[FILE_HEADER..];
        let (width, height, depth) = (word(info, 4), word(info, 8), half(info, 14));
        let is_known = head.starts_with(b"BM") && word(info, 0) as usize == INFO_HEADER;
        let is_plain = matches!(depth, 1 | 4 | 8 | 16 | 24 | 32) && word(info, 16) == 0;
        let is_sane = (1..=0x7FFF).contains(&width) && (1..=0xF_FFFF).contains(&height.abs());
        if !is_known || !is_plain || !is_sane {
            return None;
        }
        let colors = match (depth, word(info, 32)) {
            (1 | 4 | 8, 0) => 1 << depth,
            (1 | 4 | 8, used @ 1..=256) => used as usize,
            (16.., _) => 0,
            _ => return None,
        };
        let palette = read(stream, colors * 4)?;
        let row = ((width as usize * depth as usize).div_ceil(32)) * 4;
        let data = read(stream, row * height.unsigned_abs() as usize)?;
        let bits = depth as usize;
        let color = |line: &[u8], x: usize| match bits {
            1 | 4 | 8 => {
                let byte = line[x * bits / 8] as usize;
                let index = byte >> (8 - bits - x * bits % 8) & ((1 << bits) - 1);
                palette
                    .get(index * 4..index * 4 + 4)
                    .map_or(0, |c| word(c, 0)) as u32
                    & 0xFF_FFFF
            }
            16 => {
                let units = half(line, x * 2) as u32;
                let part = |shift: u32| (units >> shift & 31) * 255 / 31;
                part(10) << 16 | part(5) << 8 | part(0)
            }
            24 => u32::from_le_bytes([line[x * 3], line[x * 3 + 1], line[x * 3 + 2], 0]),
            _ => word(line, x * 4) as u32,
        };
        let mut lines: Vec<&[u8]> = data.chunks_exact(row).collect();
        if height > 0 {
            lines.reverse();
        }
        let across = 0..width as usize;
        let pixels = lines
            .iter()
            .flat_map(|line| across.clone().map(|x| color(line, x)))
            .collect();
        Some(Picture {
            width,
            height: height.abs(),
            depth,
            pixels,
        })
    }
}

/// A `.bmp` with a grid, of 32 bits per pixel or of one.
fn picture(width: i32, height: i32, pixels: &[u32], is_mask: bool) -> Vec<u8> {
    let depth = if is_mask { 1 } else { 32 };
    let row = (width as usize * depth).div_ceil(32) * 4;
    let palette: &[u8] = match is_mask {
        true => &[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0],
        false => &[],
    };
    let start = FILE_HEADER + INFO_HEADER + palette.len();
    let size = row * height as usize;
    let mut file = Vec::with_capacity(start + size);
    file.extend_from_slice(b"BM");
    for value in [(start + size) as i32, 0, start as i32] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    let kind = 1 | (depth as i32) << 16;
    let used = if is_mask { 2 } else { 0 };
    for value in [
        INFO_HEADER as i32,
        width,
        height,
        kind,
        0,
        size as i32,
        0,
        0,
        used,
        0,
    ] {
        file.extend_from_slice(&value.to_le_bytes());
    }
    file.extend_from_slice(palette);
    for line in pixels.chunks_exact(width as usize).rev() {
        let from = file.len();
        if is_mask {
            file.resize(from + row, 0);
            for (x, _) in line.iter().enumerate().filter(|(_, pixel)| **pixel != 0) {
                file[from + x / 8] |= 0x80 >> (x % 8);
            }
        } else {
            line.iter()
                .for_each(|pixel| file.extend_from_slice(&pixel.to_le_bytes()));
        }
    }
    file
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_Read(stream: u64) -> u64 {
    const HAS_MASK: u32 = 1;
    // SAFETY: it is the caller's `IStream`.
    unsafe {
        let Some(head) = read(stream, LIST_HEADER) else {
            return 0;
        };
        let (count, width, height) = (half(&head, 4), half(&head, 10), half(&head, 12));
        let flags = half(&head, 18) as u32;
        let is_list = half(&head, 0) == LIST_MAGIC && half(&head, 2) == LIST_VERSION;
        if !is_list || count < 0 || width <= 0 || height <= 0 {
            return 0;
        }
        let Some(colors) = read_picture(stream) else {
            return 0;
        };
        let mask = match flags & HAS_MASK {
            0 => None,
            _ => match read_picture(stream) {
                Some(mask) => Some(mask),
                None => return 0,
            },
        };
        let across = colors.width / width;
        if across == 0 || (count as usize).div_ceil(across as usize) as i32 * height > colors.height
        {
            return 0;
        }
        let list = ImageList_Create(width, height, flags & 0xFFFF, count, 4);
        ImageList_SetBkColor(list, word(&head, 14) as u32);
        // With opacity if it has it: in the old ones that part is zero.
        let has_alpha = colors.depth == 32 && colors.pixels.iter().any(|pixel| pixel >> 24 != 0);
        for at in 0..count {
            let (left, top) = (at % across * width, at / across * height);
            let mut image = Vec::with_capacity((width * height) as usize);
            for y in top..top + height {
                for x in left..left + width {
                    let color = colors.pixels[(y * colors.width + x) as usize];
                    let hidden = mask.as_ref().is_some_and(|mask| {
                        let is_inside = x < mask.width && y < mask.height;
                        is_inside && mask.pixels[(y * mask.width + x) as usize] != 0
                    });
                    image.push(match (has_alpha, hidden) {
                        (true, _) => multiplied(color),
                        (false, true) => 0,
                        (false, false) => color | 0xFF00_0000,
                    });
                }
            }
            append(list, image);
        }
        for overlay in 0..4 {
            let image = half(&head, 20 + overlay * 2);
            if (0..count).contains(&image) {
                ImageList_SetOverlayImage(list, image, overlay as i32 + 1);
            }
        }
        list
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_Write(list: u64, stream: u64) -> Bool {
    const COLOR_32: u32 = 0x20;
    const HAS_MASK: u32 = 1;
    let Some((width, height)) = size_of_images(list) else {
        return FALSE;
    };
    let count = ImageList_GetImageCount(list);
    let rows = (count + ACROSS - 1) / ACROSS;
    let (all_width, all_height) = (width * ACROSS, height * rows.max(1));
    let mut colors = alloc::vec![0u32; (all_width * all_height) as usize];
    let mut mask = alloc::vec![1u32; colors.len()];
    for at in 0..count {
        let Some((image, ..)) = pixels(list, at) else {
            return FALSE;
        };
        let (left, top) = (at % ACROSS * width, at / ACROSS * height);
        for (from, &pixel) in image.iter().enumerate() {
            let (x, y) = (from as i32 % width + left, from as i32 / width + top);
            let to = (y * all_width + x) as usize;
            colors[to] = divided(pixel);
            mask[to] = (pixel >> 24 == 0) as u32;
        }
    }
    let flags = COLOR_32 | ImageList_GetFlags(list) & 0xFFFF & !0xFE | HAS_MASK;
    let mut head = Vec::with_capacity(LIST_HEADER);
    let mut put = |value: i32| head.extend_from_slice(&(value as i16).to_le_bytes());
    let shape = [LIST_MAGIC, LIST_VERSION, count, count, 4, width, height];
    shape.into_iter().for_each(&mut put);
    let back = ImageList_GetBkColor(list) as i32;
    [back, back >> 16, flags as i32]
        .into_iter()
        .for_each(&mut put);
    for overlay in 1..=4 {
        put(overlay_of(list, overlay).unwrap_or(-1));
    }
    // SAFETY: it is the caller's `IStream`.
    let done = unsafe {
        write(stream, &head)
            && write(stream, &picture(all_width, all_height, &colors, false))
            && write(stream, &picture(all_width, all_height, &mask, true))
    };
    done as Bool
}

/// Removes from the colors the opacity they are multiplied by.
fn divided(pixel: u32) -> u32 {
    let alpha = pixel >> 24;
    if alpha == 0 {
        return 0;
    }
    let part = |shift: u32| ((pixel >> shift & 0xFF) * 255 / alpha).min(255) << shift;
    alpha << 24 | part(16) | part(8) | part(0)
}

/// The interface is the same address as the list.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_ReadEx(
    _flags: u32,
    stream: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = 0;
        match ImageList_Read(stream) {
            0 => E_FAIL,
            list => {
                let status = crate::image_list::HIMAGELIST_QueryInterface(list, id, target);
                ImageList_Destroy(list);
                status
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ImageList_WriteEx(list: u64, _flags: u32, stream: u64) -> i32 {
    // SAFETY: the caller guarantees it.
    match unsafe { ImageList_Write(list, stream) } {
        FALSE => E_FAIL,
        _ => S_OK,
    }
}

// --- Saved pointer lists ---

/// `DPASTREAMINFO`: the position and the item.
#[repr(C)]
pub struct Saved {
    at: i32,
    item: u64,
}

/// The program's function that reads or writes an item.
type Transfer = unsafe extern "system" fn(*mut Saved, u64, u64) -> i32;

const POINTERS_VERSION: i32 = 1;

/// In front go the total size, the version and how many there are.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DPA_LoadStream(
    target: *mut *mut Pointers,
    load: Transfer,
    stream: u64,
    data: u64,
) -> i32 {
    if target.is_null() || stream == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *target = core::ptr::null_mut();
        let Some(head) = read(stream, 12) else {
            return E_FAIL;
        };
        if word(&head, 4) != POINTERS_VERSION {
            return E_FAIL;
        }
        let list = DPA_Create(8);
        let mut status = S_OK;
        for at in 0..word(&head, 8) {
            let mut saved = Saved { at, item: 0 };
            status = load(&mut saved, stream, data);
            if status != S_OK {
                // It can stop early without it being an error.
                break;
            }
            DPA_InsertPtr(list, i32::MAX, saved.item);
        }
        *target = list;
        if status > S_OK { S_FALSE } else { status }
    }
}

type Seek = unsafe extern "system" fn(u64, i64, u32, *mut u64) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DPA_SaveStream(
    list: *mut Pointers,
    save: Transfer,
    stream: u64,
    data: u64,
) -> i32 {
    const FROM_START: u32 = 0;
    const FROM_HERE: u32 = 1;
    if list.is_null() || stream == 0 {
        return E_INVALIDARG;
    }
    // SAFETY: the caller guarantees it. `Seek` comes after read and write.
    unsafe {
        let seek = (*(stream as *const *const Seek)).add(5);
        let place = |by: i64, how: u32| {
            let mut at = 0;
            let status = (*seek)(stream, by, how, &mut at);
            (status >= 0).then_some(at)
        };
        let Some(start) = place(0, FROM_HERE) else {
            return E_FAIL;
        };
        // Filled in at the end, when it is known how much it took.
        if !write(stream, &[0; 12]) {
            return E_FAIL;
        }
        let (mut status, mut count) = (S_OK, 0);
        for (at, &item) in Pointers::items(list).iter().enumerate() {
            let mut saved = Saved {
                at: at as i32,
                item,
            };
            status = save(&mut saved, stream, data);
            match status {
                S_OK => count += 1,
                // This one is not saved, but the others are.
                1.. => {}
                _ => break,
            }
        }
        let Some(end) = place(0, FROM_HERE) else {
            return E_FAIL;
        };
        let mut head = [0; 12];
        for (at, value) in [(end - start) as i32, POINTERS_VERSION, count]
            .iter()
            .enumerate()
        {
            head[at * 4..at * 4 + 4].copy_from_slice(&value.to_le_bytes());
        }
        let is_written = place(start as i64, FROM_START).is_some() && write(stream, &head);
        if !is_written || place(end as i64, FROM_START).is_none() {
            return E_FAIL;
        }
        status.min(S_OK)
    }
}

// --- Idioma ---

/// That of our own texts, which is one.
#[unsafe(no_mangle)]
pub extern "system" fn InitMUILanguage(_language: u16) {}

#[unsafe(no_mangle)]
pub extern "system" fn GetMUILanguage() -> u16 {
    0
}

// --- Bitmaps and bars ---

/// `COLORMAP`: one for another.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Mapped {
    from: u32,
    to: u32,
}

/// A bitmap of a program with some colors replaced by others. If not told which, the four of the
/// buttons by those of the system.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMappedBitmap(
    module: u64,
    id: i64,
    flags: u32,
    map: *const Mapped,
    count: i32,
) -> u64 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetSysColor(index: i32) -> u32;
    }
    const MASKED: u32 = 2;
    // The text, the shadow, the face and the highlight of a button.
    const BUTTON: [(u32, i32); 4] = [
        (0x00_0000, 18),
        (0x80_8080, 16),
        (0xC0_C0C0, 15),
        (0xFF_FFFF, 20),
    ];
    if flags & MASKED != 0 {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let own;
        let map = match map.is_null() {
            true => {
                own = BUTTON.map(|(from, to)| Mapped {
                    from,
                    to: GetSysColor(to),
                });
                &own[..]
            }
            false => core::slice::from_raw_parts(map, count.max(0) as usize),
        };
        let image = LoadImageW(module, id as u16 as u64, 0, 0, 0, 0x2000);
        let Some((width, height, mut pixels, _)) = read_bitmap(image) else {
            return 0;
        };
        DeleteObject(image);
        for pixel in &mut pixels {
            let found = map
                .iter()
                .find(|one| swapped(one.from) == *pixel & 0xFF_FFFF);
            *pixel = found.map_or(*pixel & 0xFF_FFFF, |one| swapped(one.to));
        }
        CreateBitmap(width, height, 1, 32, pixels.as_ptr().cast())
    }
}

/// A bar with its pictures and its buttons, in one go.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateToolbarEx(
    parent: u64,
    style: u32,
    id: u32,
    bitmaps: i32,
    module: u64,
    bitmap: u64,
    buttons: *const u8,
    count: i32,
    button_width: i32,
    button_height: i32,
    width: i32,
    height: i32,
    size: u32,
) -> u64 {
    const BUTTON_SIZE_STRUCT: u32 = 0x41E;
    const SET_BITMAP_SIZE: u32 = 0x420;
    const SET_BUTTON_SIZE: u32 = 0x41F;
    const ADD_BITMAP: u32 = 0x413;
    const ADD_BUTTONS: u32 = 0x444;
    const CHILD: u32 = 0x4000_0000;
    let class: Vec<u16> = "ToolbarWindow32\0".encode_utf16().collect();
    // SAFETY: the caller guarantees it.
    unsafe {
        let bar = CreateWindowExW(
            0,
            class.as_ptr(),
            core::ptr::null(),
            style | CHILD,
            0,
            0,
            100,
            30,
            parent,
            id as u64,
            0,
            0,
        );
        if bar == 0 {
            return 0;
        }
        SendMessageW(bar, BUTTON_SIZE_STRUCT, size as u64, 0);
        if width > 0 && height > 0 {
            SendMessageW(bar, SET_BITMAP_SIZE, 0, pack(width, height));
        }
        if button_width > 0 && button_height > 0 {
            SendMessageW(bar, SET_BUTTON_SIZE, 0, pack(button_width, button_height));
        }
        if bitmaps > 0 {
            let added = [module, bitmap];
            SendMessageW(bar, ADD_BITMAP, bitmaps as u64, added.as_ptr() as u64);
        }
        if count > 0 && !buttons.is_null() {
            SendMessageW(bar, ADD_BUTTONS, count as u64, buttons as u64);
        }
        bar
    }
}

// --- Text with a shadow ---

/// The shadow is the same text a little further on, in half tone.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DrawShadowText(
    context: u64,
    text: *const u16,
    count: u32,
    area: *const Rect,
    options: u32,
    color: u32,
    shadow: u32,
    x: i32,
    y: i32,
) -> i32 {
    const TRANSPARENT: i32 = 1;
    const MEASURE: u32 = 0x400;
    if area.is_null() {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let area = &*area;
        let count = i32::try_from(count).unwrap_or(-1);
        let mode = SetBkMode(context, TRANSPARENT);
        let old = SetTextColor(context, shadow);
        let mut place = Rect {
            left: area.left + x,
            top: area.top + y,
            right: area.right + x,
            bottom: area.bottom + y,
        };
        if options & MEASURE == 0 {
            DrawTextW(context, text, count, &mut place, options);
        }
        SetTextColor(context, color);
        let mut place = Rect { ..*area };
        let height = DrawTextW(context, text, count, &mut place, options);
        SetTextColor(context, old);
        SetBkMode(context, mode);
        height
    }
}

// --- Lists whose items are dragged ---

/// `DRAGLISTINFO`, what the parent is told.
#[repr(C)]
struct Dragged {
    what: u32,
    list: u64,
    cursor: Point,
}

mod dragged {
    pub const BEGIN: u32 = 0x485;
    pub const MOVING: u32 = 0x486;
    pub const DROPPED: u32 = 0x487;
    pub const CANCELED: u32 = 0x488;
    /// What the parent answers: which pointer to set.
    pub const STOP: u64 = 1;
    pub const COPY: u64 = 2;
    pub const MOVE: u64 = 3;
}

/// The number the function is set with. Its data is whether something is being dragged.
const DRAGS: u64 = 0x6472_6167;

/// The message used to notify the parent.
fn message_number() -> u32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn RegisterWindowMessageW(name: *const u16) -> u32;
    }
    let name: Vec<u16> = "commctrl_DragListMsg\0".encode_utf16().collect();
    // SAFETY: it ends in a null.
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}

fn tell(list: u64, what: u32) -> u64 {
    // SAFETY: the notification lives while it is being sent.
    unsafe {
        let mut cursor = Point { x: 0, y: 0 };
        GetCursorPos(&mut cursor);
        let told = Dragged { what, list, cursor };
        let id = GetWindowLongPtrW(list, -12) as u64;
        SendMessageW(
            GetParent(list),
            message_number(),
            id,
            &raw const told as u64,
        )
    }
}

unsafe extern "system" fn drags(
    list: u64,
    message: u32,
    w: u64,
    l: u64,
    id: u64,
    is_dragging: u64,
) -> u64 {
    const DOWN: u32 = 0x201;
    const UP: u32 = 0x202;
    const MOVE: u32 = 0x200;
    const RIGHT_DOWN: u32 = 0x204;
    const KEY: u32 = 0x100;
    const ESCAPE: u64 = 0x1B;
    const LOST: u32 = 0x215;
    const DESTROYED: u32 = 0x82;
    const TIMER: u32 = 0x113;
    // SAFETY: it is the list this function was set on.
    unsafe {
        let set = |on: bool| SetWindowSubclass(list, Some(drags), DRAGS, on as u64);
        let stop = |what: u32| {
            set(false);
            KillTimer(list, DRAGS);
            ReleaseCapture();
            tell(list, what);
        };
        match message {
            DOWN if is_dragging == 0 => {
                let result = DefSubclassProc(list, message, w, l);
                let mut at = Point { x: 0, y: 0 };
                GetCursorPos(&mut at);
                if LBItemFromPt(list, at, FALSE) >= 0 && tell(list, dragged::BEGIN) != 0 {
                    set(true);
                    SetCapture(list);
                    // So that the list scrolls even if the mouse is still at an edge.
                    SetTimer(list, DRAGS, 50, 0);
                }
                return result;
            }
            MOVE | TIMER if is_dragging != 0 && (message == MOVE || w == DRAGS) => {
                const ARROW: u64 = 32512;
                const NO: u64 = 32648;
                let cursor = match tell(list, dragged::MOVING) {
                    dragged::STOP => Some(NO),
                    dragged::COPY | dragged::MOVE => Some(ARROW),
                    _ => None,
                };
                if let Some(cursor) = cursor {
                    SetCursor(LoadCursorW(0, cursor));
                }
                return 0;
            }
            UP if is_dragging != 0 => {
                stop(dragged::DROPPED);
                return 0;
            }
            RIGHT_DOWN if is_dragging != 0 => {
                stop(dragged::CANCELED);
                return 0;
            }
            KEY if is_dragging != 0 && w == ESCAPE => {
                stop(dragged::CANCELED);
                return 0;
            }
            LOST if is_dragging != 0 => stop(dragged::CANCELED),
            DESTROYED => _ = RemoveWindowSubclass(list, Some(drags), id),
            _ => {}
        }
        DefSubclassProc(list, message, w, l)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MakeDragList(list: u64) -> Bool {
    // SAFETY: `SetWindowSubclass` checks it.
    unsafe { SetWindowSubclass(list, Some(drags), DRAGS, 0) }
}

/// The item at a position on the screen. If it is above or below the list, it can scroll it.
#[unsafe(no_mangle)]
pub extern "system" fn LBItemFromPt(list: u64, at: Point, scroll: Bool) -> i32 {
    const TOP: u32 = 0x18E;
    const SET_TOP: u32 = 0x197;
    const ITEM_AREA: u32 = 0x198;
    const COUNT: u32 = 0x18B;
    // SAFETY: the structures live for as long as it lasts.
    unsafe {
        let mut at = at;
        MapWindowPoints(0, list, &mut at, 1);
        let mut inside = Rect::default();
        GetClientRect(list, &mut inside);
        let count = SendMessageW(list, COUNT, 0, 0) as i32;
        let first = SendMessageW(list, TOP, 0, 0) as i32;
        let is_across = at.x >= 0 && at.x < inside.right;
        if is_across && at.y >= 0 && at.y < inside.bottom {
            for item in first.max(0)..count {
                let mut area = Rect::default();
                SendMessageW(list, ITEM_AREA, item as u64, &raw mut area as u64);
                if area.top > inside.bottom {
                    break;
                }
                let is_in = at.x >= area.left && at.x < area.right;
                if is_in && at.y >= area.top && at.y < area.bottom {
                    return item;
                }
            }
        } else if scroll != FALSE && is_across {
            let next = if at.y < 0 { first - 1 } else { first + 1 };
            if (0..count).contains(&next) {
                SendMessageW(list, SET_TOP, next as u64, 0);
            }
        }
    }
    -1
}

/// The arrow that shows, to the left of the list, which item it will drop in front of. It belongs
/// to its parent.
#[unsafe(no_mangle)]
pub extern "system" fn DrawInsert(parent: u64, list: u64, item: i32) {
    const ITEM_AREA: u32 = 0x198;
    const WIDTH: i32 = 6;
    /// Where it is placed, to erase it.
    static SHOWN: comun::user::Lock<Option<(u64, i32, i32)>> = comun::user::Lock::new(None);
    let place = |x: i32, y: i32| Rect {
        left: x - WIDTH - 2,
        top: y - WIDTH,
        right: x - 1,
        bottom: y + WIDTH + 1,
    };
    // SAFETY: the structures live for as long as it lasts.
    unsafe {
        let new = (item >= 0).then(|| {
            let mut area = Rect::default();
            SendMessageW(list, ITEM_AREA, item as u64, &raw mut area as u64);
            let mut corner = Point { x: 0, y: area.top };
            MapWindowPoints(list, parent, &mut corner, 1);
            (parent, corner.x, corner.y)
        });
        let old = core::mem::replace(&mut *SHOWN.lock(), new);
        if old == new {
            return;
        }
        if let Some((window, x, y)) = old {
            InvalidateRect(window, &place(x, y), TRUE);
            UpdateWindow(window);
        }
        if let Some((window, x, y)) = new {
            let context = GetDC(window);
            let brush = CreateSolidBrush(0);
            for column in 0..WIDTH {
                let left = x - WIDTH - 2 + column;
                let half = WIDTH - 1 - column;
                let line = Rect {
                    left,
                    top: y - half,
                    right: left + 1,
                    bottom: y + half + 1,
                };
                FillRect(context, &line, brush);
            }
            DeleteObject(brush);
            ReleaseDC(window, context);
        }
    }
}
