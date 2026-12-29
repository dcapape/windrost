//! The old metafiles (WMF), with 16-bit numbers. When made, they are recorded like the modern ones
//! and converted on closing; they are played record by record.

use crate::bitmap::InfoHeader;
use crate::metafile::{self, add, data_of, drop_all, finish, give, half, new_context, word};
use crate::objects::{Object, table, take_metafile};
use crate::record::{self, Recorder};
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail};
use alloc::vec::Vec;
use comun::window::Rect;

/// The numbers of the records. The high byte says how much data they carry.
macro_rules! kinds {
    ($($name:ident = $value:literal;)*) => { $( const $name: u16 = $value; )* };
}

kinds! {
    END = 0; SAVE_DC = 0x001E; REALIZE_PALETTE = 0x0035; CREATE_PALETTE = 0x00F7;
    SET_BK_MODE = 0x0102; SET_MAP_MODE = 0x0103; SET_ROP2 = 0x0104; SET_FILL_MODE = 0x0106;
    SET_STRETCH_MODE = 0x0107; SET_EXTRA = 0x0108; RESTORE_DC = 0x0127; INVERT_RGN = 0x012A;
    PAINT_RGN = 0x012B; SELECT_CLIP_RGN = 0x012C; SELECT_OBJECT = 0x012D;
    SET_TEXT_ALIGN = 0x012E; DIB_PATTERN_BRUSH = 0x0142; DELETE_OBJECT = 0x01F0;
    SET_BK_COLOR = 0x0201; SET_TEXT_COLOR = 0x0209; SET_JUSTIFICATION = 0x020A;
    SET_WINDOW_ORIGIN = 0x020B; SET_WINDOW_EXTENT = 0x020C; SET_VIEWPORT_ORIGIN = 0x020D;
    SET_VIEWPORT_EXTENT = 0x020E; OFFSET_WINDOW = 0x020F; OFFSET_VIEWPORT = 0x0211;
    LINE_TO = 0x0213; MOVE_TO = 0x0214; OFFSET_CLIP = 0x0220; FILL_RGN = 0x0228;
    SET_MAPPER_FLAGS = 0x0231; SELECT_PALETTE = 0x0234; CREATE_PEN = 0x02FA;
    CREATE_FONT = 0x02FB; CREATE_BRUSH = 0x02FC; POLYGON = 0x0324; POLYLINE = 0x0325;
    SCALE_WINDOW = 0x0410; SCALE_VIEWPORT = 0x0412; EXCLUDE_CLIP = 0x0415;
    INTERSECT_CLIP = 0x0416; ELLIPSE = 0x0418; FLOOD_FILL = 0x0419; RECTANGLE = 0x041B;
    SET_PIXEL = 0x041F; FRAME_RGN = 0x0429; TEXT_OUT = 0x0521; POLY_POLYGON = 0x0538;
    EXT_FLOOD_FILL = 0x0548; ROUND_RECT = 0x061C; PAT_BLT = 0x061D; ESCAPE = 0x0626;
    CREATE_REGION = 0x06FF; ARC = 0x0817; PIE = 0x081A; CHORD = 0x0830; DIB_BIT_BLT = 0x0940;
    EXT_TEXT_OUT = 0x0A32; DIB_STRETCH_BLT = 0x0B41; SET_DIB_TO_DEVICE = 0x0D33;
    STRETCH_DIB = 0x0F43;
}

const HEADER: usize = 18;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(
        page: u32,
        flags: u32,
        text: *const u8,
        length: i32,
        target: *mut u16,
        size: i32,
    ) -> i32;
    fn WideCharToMultiByte(
        page: u32,
        flags: u32,
        text: *const u16,
        length: i32,
        target: *mut u8,
        size: i32,
        default: *const u8,
        used: *mut i32,
    ) -> i32;
}

/// The texts are in the Western code page, which is that of almost all of them.
const PAGE: u32 = 1252;

fn to_wide(text: &[u8]) -> Vec<u16> {
    let mut units = alloc::vec![0; text.len()];
    // SAFETY: each byte gives one unit at most.
    let count = unsafe {
        let (start, size) = (units.as_mut_ptr(), units.len() as i32);
        MultiByteToWideChar(PAGE, 0, text.as_ptr(), text.len() as i32, start, size)
    };
    units.truncate(count.max(0) as usize);
    units
}

fn to_bytes(units: &[u16]) -> Vec<u8> {
    let mut text = alloc::vec![0; units.len()];
    // SAFETY: in this code page each unit gives one byte at most.
    let count = unsafe {
        let (start, size) = (text.as_mut_ptr(), text.len() as i32);
        let none = core::ptr::null_mut();
        let units_count = units.len() as i32;
        let default = core::ptr::null();
        WideCharToMultiByte(
            PAGE,
            0,
            units.as_ptr(),
            units_count,
            start,
            size,
            default,
            none,
        )
    };
    text.truncate(count.max(0) as usize);
    text
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMetaFileW(name: *const u16) -> u64 {
    let path = (!name.is_null()).then(|| {
        // SAFETY: it ends in a null.
        unsafe {
            let length = (0..).take_while(|&at| *name.add(at) != 0).count();
            core::slice::from_raw_parts(name, length + 1).to_vec()
        }
    });
    new_context(Recorder::new(false, None, Vec::new(), path))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMetaFileA(name: *const u8) -> u64 {
    if name.is_null() {
        return unsafe { CreateMetaFileW(core::ptr::null()) };
    }
    // SAFETY: it ends in a null.
    unsafe {
        let mut path = crate::wide(name, core::ffi::CStr::from_ptr(name.cast()).count_bytes());
        path.push(0);
        CreateMetaFileW(path.as_ptr())
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseMetaFile(context: u64) -> u64 {
    let Some(recorder) = finish(context, false) else {
        return fail(INVALID_HANDLE) as u64;
    };
    let data = convert(&recorder.data);
    if let Some(path) = &recorder.path
        && !metafile::write_file(path, &data)
    {
        return 0;
    }
    add(false, data)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteMetaFile(metafile: u64) -> Bool {
    match take_metafile(metafile, false) {
        Some(_) => TRUE,
        None => fail(INVALID_HANDLE),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyMetaFileW(metafile: u64, name: *const u16) -> u64 {
    unsafe { metafile::copy(metafile, false, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyMetaFileA(metafile: u64, name: *const u8) -> u64 {
    if name.is_null() {
        return unsafe { CopyMetaFileW(metafile, core::ptr::null()) };
    }
    // SAFETY: it ends in a null.
    unsafe {
        let mut path = crate::wide(name, core::ffi::CStr::from_ptr(name.cast()).count_bytes());
        path.push(0);
        CopyMetaFileW(metafile, path.as_ptr())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMetaFileBitsEx(metafile: u64, size: u32, target: *mut u8) -> u32 {
    match data_of(metafile, false) {
        Some(data) if !target.is_null() && (size as usize) < data.len() => 0,
        Some(data) => unsafe { give(&data, size, target) },
        None => fail(INVALID_HANDLE) as u32,
    }
}

/// Removes the header of those that are saved with their placement, if they have it, and checks
/// that it is valid.
fn accepted(data: &[u8]) -> Option<&[u8]> {
    const PLACEABLE: u32 = 0x9AC6_CDD7;
    const PLACEABLE_SIZE: usize = 22;
    let data = match word(data, 0) as u32 {
        PLACEABLE => data.get(PLACEABLE_SIZE..)?,
        _ => data,
    };
    let is_right = data.len() >= HEADER && matches!(half(data, 0), 1 | 2) && half(data, 2) == 9;
    is_right.then_some(data)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMetaFileBitsEx(size: u32, data: *const u8) -> u64 {
    if data.is_null() {
        return fail(INVALID_PARAMETER) as u64;
    }
    // SAFETY: the caller guarantees the size.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    match accepted(data) {
        Some(data) => add(false, data.to_vec()),
        None => fail(INVALID_PARAMETER) as u64,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMetaFileW(name: *const u16) -> u64 {
    if name.is_null() {
        return fail(INVALID_PARAMETER) as u64;
    }
    // SAFETY: it ends in a null.
    let path = unsafe {
        let length = (0..).take_while(|&at| *name.add(at) != 0).count();
        core::slice::from_raw_parts(name, length + 1)
    };
    let data = crate::face::read_path(path);
    match data.as_deref().and_then(accepted) {
        Some(data) => add(false, data.to_vec()),
        None => fail(INVALID_PARAMETER) as u64,
    }
}

/// The records, one by one: their size is in 16-bit words.
fn records(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = HEADER;
    core::iter::from_fn(move || {
        let size = (word(data, at) as usize).checked_mul(2)?;
        let record = data
            .get(at..at.checked_add(size)?)
            .filter(|r| r.len() >= 6)?;
        at += size;
        (half(record, 4) as u16 != END).then_some(record)
    })
}

fn object_count(data: &[u8]) -> usize {
    half(data, 10) as u16 as usize
}

#[unsafe(no_mangle)]
pub extern "system" fn PlayMetaFile(context: u64, metafile: u64) -> Bool {
    let Some(data) = data_of(metafile, false) else {
        return fail(INVALID_HANDLE);
    };
    if table().context(context).is_none() {
        return fail(INVALID_HANDLE);
    }
    let mut handles = alloc::vec![0u64; object_count(&data)];
    // The objects it had selected come back at the end; the rest stays as the drawing leaves it.
    let before = [1, 2, 6].map(|kind| crate::objects::GetCurrentObject(context, kind));
    for record in records(&data) {
        play(context, record, &mut handles);
    }
    for object in before {
        crate::objects::SelectObject(context, object);
    }
    drop_all(&handles);
    TRUE
}

type Told = unsafe extern "system" fn(u64, *mut u64, *const u8, i32, u64) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumMetaFile(
    context: u64,
    metafile: u64,
    told: Option<Told>,
    parameter: u64,
) -> Bool {
    let (Some(data), Some(told)) = (data_of(metafile, false), told) else {
        return fail(INVALID_HANDLE);
    };
    let count = object_count(&data);
    let mut handles = alloc::vec![0u64; count.max(1)];
    let mut result = TRUE;
    let mut copy: Vec<u64> = Vec::new();
    for record in records(&data) {
        copy.clear();
        copy.resize(record.len().div_ceil(8), 0);
        // SAFETY: the record fits, and the function belongs to the program.
        result = unsafe {
            let start = copy.as_mut_ptr().cast::<u8>();
            start.copy_from_nonoverlapping(record.as_ptr(), record.len());
            told(
                context,
                handles.as_mut_ptr(),
                start,
                count as i32,
                parameter,
            )
        };
        if result == 0 {
            break;
        }
    }
    drop_all(&handles);
    result
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlayMetaFileRecord(
    context: u64,
    handles: *mut u64,
    record: *const u8,
    count: u32,
) -> Bool {
    if record.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the record says how much it takes up, and there are `count` objects.
    unsafe {
        let size = record.cast::<u32>().read_unaligned() as usize * 2;
        let record = core::slice::from_raw_parts(record, size.max(6));
        let handles = match handles.is_null() {
            true => &mut [][..],
            false => core::slice::from_raw_parts_mut(handles, count as usize),
        };
        play(context, record, handles);
    }
    TRUE
}

/// An image that starts at `at`: its header and its pixels are contiguous.
fn image_at(record: &[u8], at: usize) -> Option<(*const InfoHeader, *const u8)> {
    let data = record
        .get(at..)
        .filter(|data| data.len() >= size_of::<InfoHeader>())?;
    let start = data.as_ptr().cast();
    // SAFETY: it is checked that it is complete.
    unsafe {
        let bits = crate::bitmap::bits_offset(start);
        let whole = bits.checked_add(crate::bitmap::bits_size(start))?;
        (whole <= data.len()).then(|| (start, data.as_ptr().add(bits)))
    }
}

/// Does what a record says. The data goes in the reverse order of the function.
fn play(context: u64, record: &[u8], handles: &mut [u64]) {
    use crate::{blit, colors, context as at, draw, matrix, more, objects, region, text};
    let short = |index: usize| half(record, 6 + index * 2);
    let long = |index: usize| word(record, 6 + index * 2) as u32;
    let none = core::ptr::null_mut();
    let mut keep = |handle: u64| {
        // It goes in the first free place.
        if let Some(slot) = handles.iter_mut().find(|slot| **slot == 0) {
            *slot = handle;
        }
    };
    let points = |start: usize, count: usize| -> Vec<Point> {
        let one = |index: usize| Point {
            x: short(start + index * 2),
            y: short(start + index * 2 + 1),
        };
        // Those that fall outside do not count.
        let fits = (record.len() / 2).saturating_sub(3 + start) / 2;
        (0..count.min(fits)).map(one).collect()
    };
    let kind = half(record, 4) as u16;
    // SAFETY: everything passed comes from the record, checked, or is null where allowed.
    unsafe {
        match kind {
            SAVE_DC => {
                at::SaveDC(context);
            }
            RESTORE_DC => {
                at::RestoreDC(context, short(0));
            }
            REALIZE_PALETTE | ESCAPE => {}
            CREATE_PALETTE => {
                let count = short(1).max(0) as usize;
                if record.len() >= 10 + count * 4 {
                    keep(colors::CreatePalette(record.as_ptr().add(6).cast()));
                }
            }
            SELECT_PALETTE => {
                let palette = handles.get(short(0) as usize).copied().unwrap_or(0);
                colors::SelectPalette(context, palette, TRUE);
            }
            SET_BK_MODE => {
                at::SetBkMode(context, short(0));
            }
            SET_MAP_MODE => {
                matrix::SetMapMode(context, short(0));
            }
            SET_ROP2 => {
                at::SetROP2(context, short(0));
            }
            SET_FILL_MODE => {
                at::SetPolyFillMode(context, short(0));
            }
            SET_STRETCH_MODE => {
                at::SetStretchBltMode(context, short(0));
            }
            SET_EXTRA => {
                at::SetTextCharacterExtra(context, short(0));
            }
            SET_TEXT_ALIGN => {
                at::SetTextAlign(context, short(0) as u32);
            }
            SET_MAPPER_FLAGS => {
                more::SetMapperFlags(context, long(0));
            }
            SET_BK_COLOR => {
                at::SetBkColor(context, long(0));
            }
            SET_TEXT_COLOR => {
                at::SetTextColor(context, long(0));
            }
            SET_JUSTIFICATION => {
                more::SetTextJustification(context, short(1), short(0));
            }
            SET_WINDOW_ORIGIN => {
                at::SetWindowOrgEx(context, short(1), short(0), none);
            }
            SET_WINDOW_EXTENT => {
                matrix::SetWindowExtEx(context, short(1), short(0), none);
            }
            SET_VIEWPORT_ORIGIN => {
                at::SetViewportOrgEx(context, short(1), short(0), none);
            }
            SET_VIEWPORT_EXTENT => {
                matrix::SetViewportExtEx(context, short(1), short(0), none);
            }
            OFFSET_WINDOW => {
                at::OffsetWindowOrgEx(context, short(1), short(0), none);
            }
            OFFSET_VIEWPORT => {
                at::OffsetViewportOrgEx(context, short(1), short(0), none);
            }
            SCALE_WINDOW => {
                let (a, b, c, d) = (short(3), short(2), short(1), short(0));
                matrix::ScaleWindowExtEx(context, a, b, c, d, none);
            }
            SCALE_VIEWPORT => {
                let (a, b, c, d) = (short(3), short(2), short(1), short(0));
                matrix::ScaleViewportExtEx(context, a, b, c, d, none);
            }
            MOVE_TO => {
                at::MoveToEx(context, short(1), short(0), none);
            }
            LINE_TO => {
                draw::LineTo(context, short(1), short(0));
            }
            OFFSET_CLIP => {
                region::OffsetClipRgn(context, short(1), short(0));
            }
            EXCLUDE_CLIP => {
                let (a, b, c, d) = (short(3), short(2), short(1), short(0));
                region::ExcludeClipRect(context, a, b, c, d);
            }
            INTERSECT_CLIP => {
                let (a, b, c, d) = (short(3), short(2), short(1), short(0));
                region::IntersectClipRect(context, a, b, c, d);
            }
            SELECT_CLIP_RGN => {
                let handle = handles.get(short(0) as usize).copied().unwrap_or(0);
                region::SelectClipRgn(context, handle);
            }
            FILL_RGN => {
                let at = |index: usize| handles.get(short(index) as usize).copied().unwrap_or(0);
                draw::FillRgn(context, at(0), at(1));
            }
            FRAME_RGN => {
                let at = |index: usize| handles.get(short(index) as usize).copied().unwrap_or(0);
                draw::FrameRgn(context, at(0), at(1), short(3), short(2));
            }
            PAINT_RGN | INVERT_RGN => {
                let handle = handles.get(short(0) as usize).copied().unwrap_or(0);
                match kind {
                    PAINT_RGN => draw::PaintRgn(context, handle),
                    _ => draw::InvertRgn(context, handle),
                };
            }
            SELECT_OBJECT => {
                if let Some(&handle) = handles.get(short(0) as usize).filter(|h| **h != 0) {
                    objects::SelectObject(context, handle);
                }
            }
            DELETE_OBJECT => {
                if let Some(slot) = handles.get_mut(short(0) as usize) {
                    let handle = core::mem::take(slot);
                    for (kind, stock) in [(1, 7), (2, 0), (6, 13)] {
                        if objects::GetCurrentObject(context, kind) == handle {
                            let stock = objects::stock_handle(stock);
                            objects::SelectObject(context, stock);
                        }
                    }
                    objects::DeleteObject(handle);
                }
            }
            CREATE_PEN => keep(objects::CreatePen(short(0), short(1), long(3))),
            CREATE_BRUSH => keep(match short(0) {
                1 => objects::GetStockObject(5),
                2 => objects::CreateHatchBrush(short(3), long(1)),
                _ => objects::CreateSolidBrush(long(1)),
            }),
            DIB_PATTERN_BRUSH => {
                let brush = match image_at(record, 10) {
                    Some((info, _)) => more::CreateDIBPatternBrushPt(info, 0),
                    None => 0,
                };
                keep(brush);
            }
            CREATE_FONT => {
                let byte = |index: usize| record.get(6 + index).copied().unwrap_or(0) as u32;
                let name = record.get(24..).unwrap_or_default();
                let length = name
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap_or(name.len())
                    .min(31);
                let mut name = to_wide(&name[..length]);
                name.push(0);
                keep(text::CreateFontW(
                    short(0),
                    short(1),
                    short(2),
                    short(3),
                    short(4),
                    byte(10),
                    byte(11),
                    byte(12),
                    byte(13),
                    byte(14),
                    byte(15),
                    byte(16),
                    byte(17),
                    name.as_ptr(),
                ));
            }
            CREATE_REGION => {
                // The rectangles go by bands: how many numbers, top, bottom and the sides.
                let count = short(5).max(0) as usize;
                let mut all = crate::region::Region::default();
                let mut place = 11;
                for _ in 0..count {
                    let sides = short(place).max(0) as usize;
                    let (top, bottom) = (short(place + 1), short(place + 2));
                    for pair in 0..sides / 2 {
                        let left = short(place + 3 + pair * 2);
                        let right = short(place + 4 + pair * 2);
                        let area =
                            crate::region::Region::rectangle(Rect::new(left, top, right, bottom));
                        all = all.union(&area);
                    }
                    place += sides + 4;
                    if 6 + place * 2 > record.len() {
                        break;
                    }
                }
                keep(region::add(all));
            }
            POLYGON | POLYLINE => {
                let points = points(1, short(0).max(0) as usize);
                let (start, count) = (points.as_ptr(), points.len() as i32);
                match kind {
                    POLYGON => draw::Polygon(context, start, count),
                    _ => draw::Polyline(context, start, count),
                };
            }
            POLY_POLYGON => {
                let count = short(0).max(0) as usize;
                let counts: Vec<i32> = (0..count).map(|at| short(1 + at)).collect();
                let total: usize = counts.iter().map(|&count| count.max(0) as usize).sum();
                let points = points(1 + count, total);
                if points.len() == total {
                    let counts = counts.as_ptr();
                    draw::PolyPolygon(context, points.as_ptr(), counts, count as i32);
                }
            }
            ELLIPSE | RECTANGLE => {
                let (a, b, c, d) = (short(3), short(2), short(1), short(0));
                match kind {
                    ELLIPSE => draw::Ellipse(context, a, b, c, d),
                    _ => draw::Rectangle(context, a, b, c, d),
                };
            }
            ROUND_RECT => {
                let (a, b, c, d) = (short(5), short(4), short(3), short(2));
                draw::RoundRect(context, a, b, c, d, short(1), short(0));
            }
            ARC | PIE | CHORD => {
                let [a, b, c, d, e, f, g, h] = [7, 6, 5, 4, 3, 2, 1, 0].map(short);
                match kind {
                    ARC => draw::Arc(context, a, b, c, d, e, f, g, h),
                    PIE => draw::Pie(context, a, b, c, d, e, f, g, h),
                    _ => draw::Chord(context, a, b, c, d, e, f, g, h),
                };
            }
            FLOOD_FILL => {
                more::ExtFloodFill(context, short(3), short(2), long(0), 0);
            }
            EXT_FLOOD_FILL => {
                more::ExtFloodFill(context, short(4), short(3), long(1), short(0) as u32);
            }
            SET_PIXEL => {
                blit::SetPixel(context, short(3), short(2), long(0));
            }
            TEXT_OUT => {
                let count = short(0).max(0) as usize;
                if let Some(bytes) = record.get(8..8 + count) {
                    let units = to_wide(bytes);
                    let after = 1 + count.div_ceil(2);
                    let (x, y) = (short(after + 1), short(after));
                    text::TextOutW(context, x, y, units.as_ptr(), units.len() as i32);
                }
            }
            EXT_TEXT_OUT => play_text(context, record),
            PAT_BLT => {
                let (width, height) = (short(3), short(2));
                blit::PatBlt(context, short(5), short(4), width, height, long(0));
            }
            DIB_BIT_BLT => {
                // Without an image, it carries one more number.
                let has_image = record.len() / 2 > (kind >> 8) as usize + 3;
                let skip = !has_image as usize;
                let (height, width) = (short(4 + skip), short(5 + skip));
                let (x, y) = (short(7 + skip), short(6 + skip));
                match image_at(record, 22) {
                    Some((info, bits)) if has_image => {
                        // The source is counted from the top, and that of this function from the
                        // bottom.
                        let from_y = image_height(info) - short(2) - height;
                        blit::StretchDIBits(
                            context,
                            x,
                            y,
                            width,
                            height,
                            short(3),
                            from_y,
                            width,
                            height,
                            bits,
                            info,
                            0,
                            long(0),
                        );
                    }
                    _ => {
                        blit::PatBlt(context, x, y, width, height, long(0));
                    }
                }
            }
            DIB_STRETCH_BLT => {
                let has_image = record.len() / 2 > (kind >> 8) as usize + 3;
                let skip = !has_image as usize;
                let (from_height, from_width) = (short(2), short(3));
                let (height, width) = (short(6 + skip), short(7 + skip));
                let (x, y) = (short(9 + skip), short(8 + skip));
                match image_at(record, 26) {
                    Some((info, bits)) if has_image => {
                        let from_y = image_height(info) - short(4) - from_height;
                        blit::StretchDIBits(
                            context,
                            x,
                            y,
                            width,
                            height,
                            short(5),
                            from_y,
                            from_width,
                            from_height,
                            bits,
                            info,
                            0,
                            long(0),
                        );
                    }
                    _ => {
                        blit::PatBlt(context, x, y, width, height, long(0));
                    }
                }
            }
            STRETCH_DIB => {
                if let Some((info, bits)) = image_at(record, 28) {
                    blit::StretchDIBits(
                        context,
                        short(10),
                        short(9),
                        short(8),
                        short(7),
                        short(6),
                        short(5),
                        short(4),
                        short(3),
                        bits,
                        info,
                        0,
                        long(0),
                    );
                }
            }
            SET_DIB_TO_DEVICE => {
                if let Some((info, bits)) = image_at(record, 24) {
                    let (width, height) = (short(6) as u32, short(5) as u32);
                    let (first, count) = (short(2) as u32, short(1) as u32);
                    blit::SetDIBitsToDevice(
                        context,
                        short(8),
                        short(7),
                        width,
                        height,
                        short(4),
                        short(3),
                        first,
                        count,
                        bits,
                        info,
                        0,
                    );
                }
            }
            _ => {}
        }
    }
}

unsafe fn image_height(info: *const InfoHeader) -> i32 {
    // SAFETY: it is a whole header, unaligned.
    unsafe { info.cast::<i32>().add(2).read_unaligned() }.abs()
}

unsafe fn play_text(context: u64, record: &[u8]) {
    const HAS_AREA: i32 = 2 | 4;
    let short = |index: usize| half(record, 6 + index * 2);
    let (y, x, count, options) = (short(0), short(1), short(2).max(0) as usize, short(3));
    let mut at = 4;
    let mut area = Rect::default();
    if options & HAS_AREA != 0 {
        area = Rect::new(short(4), short(5), short(6), short(7));
        at = 8;
    }
    let start = 6 + at * 2;
    let Some(bytes) = record.get(start..start + count) else {
        return;
    };
    let units = to_wide(bytes);
    let steps = start + count.next_multiple_of(2);
    let has_steps = record.len() >= steps + count * 2 && units.len() == count && count > 0;
    let spacing: Vec<i32> = match has_steps {
        true => (0..count)
            .map(|index| half(record, steps + index * 2))
            .collect(),
        false => Vec::new(),
    };
    let spacing = match spacing.is_empty() {
        true => core::ptr::null(),
        false => spacing.as_ptr(),
    };
    let (text, count) = (units.as_ptr(), units.len() as u32);
    // SAFETY: everything lives until it returns.
    unsafe {
        crate::text::ExtTextOutW(context, x, y, options as u32, &area, text, count, spacing);
    }
}

// From modern records to old ones.

/// Builds the list of old records.
struct Writer {
    data: Vec<u8>,
    /// The size of the largest one, in words.
    largest: usize,
    /// Which modern object is in each place.
    handles: Vec<i32>,
    most_handles: usize,
}

impl Writer {
    fn put(&mut self, kind: u16, words: &[i32]) {
        let body: Vec<u8> = words
            .iter()
            .flat_map(|&w| (w as i16).to_le_bytes())
            .collect();
        self.put_bytes(kind, &body);
    }

    fn put_bytes(&mut self, kind: u16, body: &[u8]) {
        let words = 3 + body.len().div_ceil(2);
        self.largest = self.largest.max(words);
        self.data.extend((words as u32).to_le_bytes());
        self.data.extend(kind.to_le_bytes());
        self.data.extend(body);
        if body.len() % 2 != 0 {
            self.data.push(0);
        }
    }

    /// Creates an object in the first free place, which is where whoever plays it will put it.
    fn create(&mut self, index: i32, kind: u16, body: &[u8]) {
        match self.handles.iter_mut().find(|slot| **slot == 0) {
            Some(slot) => *slot = index,
            None => self.handles.push(index),
        }
        self.most_handles = self.most_handles.max(self.handles.len());
        self.put_bytes(kind, body);
    }

    fn select(&mut self, index: i32) {
        /// Stock ones have to be created too: they are numbered separately.
        const STOCK: i32 = 0x8000_0000_u32 as i32;
        if index & STOCK != 0 && !self.handles.contains(&index) {
            let object = crate::objects::GetStockObject(index & !STOCK);
            let table = table();
            let made = match table.get(object) {
                Some(Object::Pen(pen)) => {
                    let color = crate::swap(pen.color) as i32;
                    let words = [pen.style as i32, pen.width, 0, color, color >> 16];
                    Some((CREATE_PEN, short_bytes(&words)))
                }
                Some(Object::Brush(brush)) => {
                    let color = brush.color as i32;
                    let words = [brush.style as i32, color, color >> 16, brush.hatch as i32];
                    Some((CREATE_BRUSH, short_bytes(&words)))
                }
                _ => None,
            };
            drop(table);
            let Some((kind, body)) = made else {
                return;
            };
            self.create(index, kind, &body);
        }
        if let Some(at) = self.handles.iter().position(|&slot| slot == index) {
            self.put(SELECT_OBJECT, &[at as i32]);
        }
    }
}

fn short_bytes(words: &[i32]) -> Vec<u8> {
    words
        .iter()
        .flat_map(|&word| (word as i16).to_le_bytes())
        .collect()
}

/// Converts the records of a modern metafile into a whole old one. What did not exist back then is
/// left out.
fn convert(data: &[u8]) -> Vec<u8> {
    let mut writer = Writer {
        data: Vec::new(),
        largest: 3,
        handles: Vec::new(),
        most_handles: 0,
    };
    let mut at = 0;
    while let Some(size) = Some(word(data, at + 4) as usize).filter(|&size| size >= 8) {
        let Some(record) = data.get(at..at + size) else {
            break;
        };
        at += size;
        convert_one(&mut writer, record);
    }
    writer.put(END, &[]);
    let words = (HEADER + writer.data.len()) / 2;
    let mut whole = short_bytes(&[1, 9, 0x300]);
    whole.extend((words as u32).to_le_bytes());
    whole.extend((writer.most_handles as u16).to_le_bytes());
    whole.extend((writer.largest as u32).to_le_bytes());
    whole.extend([0; 2]);
    whole.extend(writer.data);
    whole
}

fn convert_one(writer: &mut Writer, record: &[u8]) {
    let at = |index: usize| word(record, 8 + index * 4);
    let kind = word(record, 0) as u32;
    // Those that carry one number, or two in reverse.
    let one = |writer: &mut Writer, kind: u16| writer.put(kind, &[at(0)]);
    let two = |writer: &mut Writer, kind: u16| writer.put(kind, &[at(1), at(0)]);
    let color = |writer: &mut Writer, kind: u16| writer.put(kind, &[at(0), at(0) >> 16]);
    match kind {
        record::SET_BK_MODE => one(writer, SET_BK_MODE),
        record::SET_MAP_MODE => one(writer, SET_MAP_MODE),
        record::SET_ROP2 => one(writer, SET_ROP2),
        record::SET_FILL_MODE => one(writer, SET_FILL_MODE),
        record::SET_STRETCH_MODE => one(writer, SET_STRETCH_MODE),
        record::SET_TEXT_ALIGN => one(writer, SET_TEXT_ALIGN),
        record::SAVE_DC => writer.put(SAVE_DC, &[]),
        record::RESTORE_DC => one(writer, RESTORE_DC),
        record::SET_BK_COLOR => color(writer, SET_BK_COLOR),
        record::SET_TEXT_COLOR => color(writer, SET_TEXT_COLOR),
        record::SET_TEXT_JUSTIFICATION => two(writer, SET_JUSTIFICATION),
        record::SET_WINDOW_ORIGIN => two(writer, SET_WINDOW_ORIGIN),
        record::SET_WINDOW_EXTENT => two(writer, SET_WINDOW_EXTENT),
        record::SET_VIEWPORT_ORIGIN => two(writer, SET_VIEWPORT_ORIGIN),
        record::SET_VIEWPORT_EXTENT => two(writer, SET_VIEWPORT_EXTENT),
        record::OFFSET_CLIP_RGN => two(writer, OFFSET_CLIP),
        record::MOVE_TO => two(writer, MOVE_TO),
        record::LINE_TO => two(writer, LINE_TO),
        record::EXCLUDE_CLIP_RECT => writer.put(EXCLUDE_CLIP, &[at(3), at(2), at(1), at(0)]),
        record::INTERSECT_CLIP_RECT => writer.put(INTERSECT_CLIP, &[at(3), at(2), at(1), at(0)]),
        // In the modern ones the right and bottom edges are included.
        record::RECTANGLE | record::ELLIPSE => {
            let kind = if kind == record::RECTANGLE {
                RECTANGLE
            } else {
                ELLIPSE
            };
            writer.put(kind, &[at(3) + 1, at(2) + 1, at(1), at(0)]);
        }
        record::ROUND_RECT => {
            let words = [at(5), at(4), at(3) + 1, at(2) + 1, at(1), at(0)];
            writer.put(ROUND_RECT, &words);
        }
        record::ARC | record::PIE | record::CHORD => {
            let kind = match kind {
                record::ARC => ARC,
                record::PIE => PIE,
                _ => CHORD,
            };
            let words = [
                at(7),
                at(6),
                at(5),
                at(4),
                at(3) + 1,
                at(2) + 1,
                at(1),
                at(0),
            ];
            writer.put(kind, &words);
        }
        record::POLYGON | record::POLYLINE => {
            let count = at(4).max(0) as usize;
            let mut words = alloc::vec![count as i32];
            words.extend((0..count * 2).map(|index| at(5 + index)));
            writer.put(
                if kind == record::POLYGON {
                    POLYGON
                } else {
                    POLYLINE
                },
                &words,
            );
        }
        record::POLYLINE_TO => {
            for index in 0..at(4).max(0) as usize {
                writer.put(LINE_TO, &[at(6 + index * 2), at(5 + index * 2)]);
            }
        }
        record::POLY_POLYGON => {
            let (many, total) = (at(4).max(0) as usize, at(5).max(0) as usize);
            let mut words = alloc::vec![many as i32];
            words.extend((0..many + total * 2).map(|index| at(6 + index)));
            writer.put(POLY_POLYGON, &words);
        }
        record::POLY_POLYLINE => {
            let many = at(4).max(0) as usize;
            let mut start = 6 + many;
            for index in 0..many {
                let count = at(6 + index).max(0) as usize;
                let mut words = alloc::vec![count as i32];
                words.extend((0..count * 2).map(|index| at(start + index)));
                writer.put(POLYLINE, &words);
                start += count * 2;
            }
        }
        record::POLY_BEZIER => {
            // There were no curves: they are given with straight lines.
            let spot = |index: usize| (at(5 + index * 2) as f64, at(6 + index * 2) as f64);
            let mut line = alloc::vec![spot(0)];
            for curve in 0..at(4).max(1) as usize / 3 {
                let ends = [0, 1, 2, 3].map(|part| spot(curve * 3 + part));
                crate::path::bezier(&mut line, ends);
            }
            let mut words = alloc::vec![line.len() as i32];
            let points = line.into_iter().map(crate::matrix::whole);
            words.extend(points.flat_map(|point| [point.x, point.y]));
            writer.put(POLYLINE, &words);
        }
        record::SET_PIXEL => writer.put(SET_PIXEL, &[at(2), at(2) >> 16, at(1), at(0)]),
        record::EXT_FLOOD_FILL => {
            writer.put(EXT_FLOOD_FILL, &[at(3), at(2), at(2) >> 16, at(1), at(0)]);
        }
        record::SELECT_OBJECT => writer.select(at(0)),
        record::DELETE_OBJECT => {
            if let Some(slot) = writer.handles.iter().position(|&slot| slot == at(0)) {
                writer.handles[slot] = 0;
                writer.put(DELETE_OBJECT, &[slot as i32]);
            }
        }
        record::CREATE_PEN => {
            let body = short_bytes(&[at(1), at(2), at(3), at(4), at(4) >> 16]);
            writer.create(at(0), CREATE_PEN, &body);
        }
        record::EXT_CREATE_PEN => {
            let body = short_bytes(&[at(5) & 0xF, at(6), 0, at(8), at(8) >> 16]);
            writer.create(at(0), CREATE_PEN, &body);
        }
        record::CREATE_BRUSH => {
            let body = short_bytes(&[at(1), at(2), at(2) >> 16, at(3)]);
            writer.create(at(0), CREATE_BRUSH, &body);
        }
        record::CREATE_PATTERN_BRUSH => {
            let mut body = short_bytes(&[5, 0]);
            body.extend(record.get(at(2) as usize..).unwrap_or_default());
            writer.create(at(0), DIB_PATTERN_BRUSH, &body);
        }
        record::CREATE_FONT => {
            let mut body = short_bytes(&[at(1), at(2), at(3), at(4), at(5)]);
            body.extend(record.get(32..40).unwrap_or_default());
            let units = record
                .get(40..104)
                .unwrap_or_default()
                .as_chunks::<2>()
                .0
                .iter();
            let units = units.map(|pair| u16::from_le_bytes([pair[0], pair[1]]));
            let name: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
            let mut name = to_bytes(&name);
            name.resize(32, 0);
            body.extend(name);
            writer.create(at(0), CREATE_FONT, &body);
        }
        record::EXT_TEXT_OUT_W => convert_text(writer, record),
        record::STRETCH_DIBITS => {
            // The header and the pixels are contiguous, and are recorded that way.
            let (rop, start) = (at(15), at(10) as usize);
            let words = [
                rop,
                rop >> 16,
                0,
                at(9),
                at(8),
                at(7),
                at(6),
                at(17),
                at(16),
                at(5),
                at(4),
            ];
            let mut body = short_bytes(&words);
            body.extend(record.get(start..).unwrap_or_default());
            writer.put_bytes(STRETCH_DIB, &body);
        }
        record::BIT_BLT | record::STRETCH_BLT => {
            let (rop, start) = (at(8), word(record, 84) as usize);
            if start == 0 {
                let words = [rop, rop >> 16, at(7), at(6), at(5), at(4)];
                writer.put(PAT_BLT, &words);
                return;
            }
            let (width, height) = match kind {
                record::BIT_BLT => (at(6), at(7)),
                _ => (word(record, 100), word(record, 104)),
            };
            let words = [
                rop,
                rop >> 16,
                height,
                width,
                at(10),
                at(9),
                at(7),
                at(6),
                at(5),
                at(4),
            ];
            let mut body = short_bytes(&words);
            body.extend(record.get(start..).unwrap_or_default());
            writer.put_bytes(DIB_STRETCH_BLT, &body);
        }
        _ => {}
    }
}

fn convert_text(writer: &mut Writer, record: &[u8]) {
    const HAS_AREA: i32 = 2 | 4;
    let count = word(record, 44).max(0) as usize;
    let (start, steps) = (word(record, 48) as usize, word(record, 72) as usize);
    let options = word(record, 52) & HAS_AREA;
    let units = (0..count).map(|index| half(record, start + index * 2) as u16);
    let units: Vec<u16> = units.collect();
    let mut bytes = to_bytes(&units);
    let mut words = alloc::vec![
        word(record, 40),
        word(record, 36),
        bytes.len() as i32,
        options
    ];
    if options != 0 {
        words.extend([56, 60, 64, 68].map(|at| word(record, at)));
    }
    let mut body = short_bytes(&words);
    // The distances are only valid if each letter takes one byte.
    let has_steps = bytes.len() == count;
    bytes.resize(bytes.len().next_multiple_of(2), 0);
    body.extend(bytes);
    if has_steps {
        let steps = (0..count).map(|index| word(record, steps + index * 4));
        body.extend(short_bytes(&steps.collect::<Vec<_>>()));
    }
    writer.put_bytes(EXT_TEXT_OUT, &body);
}

/// `METAFILEPICT`: the mode and the size it is meant to be played with.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Picture {
    mode: i32,
    width: i32,
    height: i32,
    metafile: u64,
}

/// The modern metafile an old one was made from, if it carries it in its comments: whole, and with
/// nothing changed since, because all its numbers add up to zero.
fn carried(data: &[u8]) -> Option<Vec<u8>> {
    /// `MFCOMMENT`, and what these comments start with.
    const COMMENT: u16 = 15;
    const NAME: &[u8] = b"WMFC";
    /// Where the data of each piece starts, from the start of its record.
    const START: usize = 44;
    let half = |at: usize| Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?));
    let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
    let mut modern = Vec::new();
    let mut whole = 0;
    let mut at = HEADER;
    while let (Some(size), Some(kind)) = (word(at), half(at + 4)) {
        let length = (size as usize).checked_mul(2)?;
        if kind == END || length < 6 {
            break;
        }
        let record = data.get(at..at.checked_add(length)?)?;
        let is_piece = kind == ESCAPE
            && half(at + 6) == Some(COMMENT)
            && record.get(10..14) == Some(NAME)
            && length >= START;
        if is_piece {
            let piece = word(at + 32)? as usize;
            whole = word(at + 40)? as usize;
            modern.extend(record.get(START..START.checked_add(piece)?)?);
        }
        at += length;
    }
    let (numbers, _) = data.as_chunks::<2>();
    let numbers = numbers.iter().map(|&pair| u16::from_le_bytes(pair));
    let sum = numbers.fold(0, u16::wrapping_add);
    (!modern.is_empty() && modern.len() == whole && sum == 0).then_some(modern)
}

/// A modern one that draws the same as an old one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWinMetaFileBits(
    size: u32,
    data: *const u8,
    _reference: u64,
    picture: *const Picture,
) -> u64 {
    const ANISOTROPIC: i32 = 8;
    if size != 0 && !data.is_null() {
        // SAFETY: the caller guarantees it.
        let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
        if let Some(modern) = carried(data) {
            return unsafe { metafile::SetEnhMetaFileBits(modern.len() as u32, modern.as_ptr()) };
        }
    }
    let old = unsafe { SetMetaFileBitsEx(size, data) };
    if old == 0 {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    let picture = unsafe { picture.as_ref() }.copied();
    let (mode, width, height) = match picture {
        Some(picture) => (picture.mode, picture.width, picture.height),
        None => (ANISOTROPIC, 0, 0),
    };
    // The size is in hundredths of a millimeter; without it, that of the screen.
    let screen = crate::context::screen_size();
    let pixels = |size: i32| (size as i64 * 96 / 2540) as i32;
    let whole = match (width, height) {
        (1.., 1..) if mode >= 7 => (pixels(width), pixels(height)),
        _ => screen,
    };
    let frame = (width > 0 && height > 0 && mode >= 7).then(|| Rect::new(0, 0, width, height));
    let context = new_context(Recorder::new(true, frame, Vec::new(), None));
    let none = core::ptr::null_mut();
    // SAFETY: the context is our own.
    unsafe {
        crate::matrix::SetMapMode(context, mode);
        crate::matrix::SetViewportExtEx(context, whole.0.max(1), whole.1.max(1), none);
        crate::matrix::SetWindowExtEx(context, whole.0.max(1), whole.1.max(1), none);
    }
    PlayMetaFile(context, old);
    DeleteMetaFile(old);
    metafile::CloseEnhMetaFile(context)
}

/// The other way around: an old one that draws the same as a modern one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWinMetaFileBits(
    metafile: u64,
    size: u32,
    target: *mut u8,
    mode: i32,
    _reference: u64,
) -> u32 {
    let Some(data) = data_of(metafile, true) else {
        return fail(INVALID_HANDLE) as u32;
    };
    // The frame, from hundredths of a millimeter to pixels.
    let frame = [24, 28, 32, 36].map(|at| word(&data, at));
    let pixels = |size: i32| ((size as i64 * 96 / 2540) as i32).max(1);
    let (width, height) = (pixels(frame[2] - frame[0]), pixels(frame[3] - frame[1]));
    let recorder = Recorder::new(false, None, Vec::new(), None);
    let context = new_context(recorder);
    let none = core::ptr::null_mut();
    // SAFETY: the context is our own.
    unsafe {
        crate::matrix::SetMapMode(context, mode);
        crate::context::SetWindowOrgEx(context, 0, 0, none);
        crate::matrix::SetWindowExtEx(context, width, height, none);
    }
    let area = Rect::new(0, 0, width, height);
    // It is recorded already placed: the old records know nothing of transforms.
    let done = unsafe { metafile::PlayEnhMetaFile(context, metafile, &area) };
    let old = CloseMetaFile(context);
    if done == FALSE && old == 0 {
        return 0;
    }
    let given = unsafe { GetMetaFileBitsEx(old, size, target) };
    DeleteMetaFile(old);
    given
}
