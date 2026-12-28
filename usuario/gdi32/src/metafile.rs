//! Metafiles: drawings stored as the list of what has to be done to repeat them. The modern ones
//! are EMFs; the old ones, WMFs, are handled by `old_metafile`.

use crate::bitmap::{InfoHeader, bitmap_of};
use crate::context::{Context, State, screen_size};
use crate::matrix::Matrix;
use crate::objects::{Object, stock_handle, table, take_metafile};
use crate::record::{self, Recorder};
use crate::region::Region;
use crate::{Bool, FALSE, INVALID_HANDLE, INVALID_PARAMETER, Point, TRUE, fail, wide};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::window::Rect;

pub struct Metafile {
    pub enhanced: bool,
    /// The whole file, with its header.
    pub data: Vec<u8>,
}

impl Metafile {
    pub fn object_type(&self) -> u32 {
        if self.enhanced { 13 } else { 9 }
    }
}

const SIGNATURE: u32 = 0x464D_4520; // ` EMF`
const HEADER_SIZE: usize = 108;

/// A number of a record. Missing ones are zero.
pub fn word(data: &[u8], at: usize) -> i32 {
    let bytes = data.get(at..at + 4);
    bytes.map_or(0, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn half(data: &[u8], at: usize) -> i32 {
    let bytes = data.get(at..at + 2);
    bytes.map_or(0, |b| i16::from_le_bytes([b[0], b[1]]) as i32)
}

fn point_at(data: &[u8], at: usize) -> Point {
    Point {
        x: word(data, at),
        y: word(data, at + 4),
    }
}

fn area_at(data: &[u8], at: usize) -> Rect {
    Rect::new(
        word(data, at),
        word(data, at + 4),
        word(data, at + 8),
        word(data, at + 12),
    )
}

/// The millimeters of the screen, at 96 dots per inch.
fn millimeters() -> (i32, i32) {
    let (width, height) = screen_size();
    let size = |pixels: i32| (pixels as i64 * 254 / 960).max(1) as i32;
    (size(width), size(height))
}

/// Joins the header, the records and the end.
fn assemble(recorder: Recorder) -> Vec<u8> {
    let (width, height) = screen_size();
    let (wide, high) = millimeters();
    let bounds = recorder.bounds;
    let inside = match bounds.is_empty() {
        true => [0, 0, -1, -1],
        false => [bounds.left, bounds.top, bounds.right - 1, bounds.bottom - 1],
    };
    let frame = match recorder.frame {
        Some(frame) => [frame.left, frame.top, frame.right, frame.bottom],
        // What has been drawn, in hundredths of a millimeter.
        None => {
            let across = |at: i32| (at as i64 * wide as i64 * 100 / width.max(1) as i64) as i32;
            let down = |at: i32| (at as i64 * high as i64 * 100 / height.max(1) as i64) as i32;
            [
                across(inside[0]),
                down(inside[1]),
                across(inside[2] + 1),
                down(inside[3] + 1),
            ]
        }
    };
    let description = recorder.description.len();
    let head = HEADER_SIZE + (description * 2).next_multiple_of(4);
    const END: [i32; 5] = [record::END as i32, 20, 0, 16, 20];
    let total = head + recorder.data.len() + 20;
    let mut words = alloc::vec![record::HEADER as i32, head as i32];
    words.extend(inside);
    words.extend(frame);
    words.extend([
        SIGNATURE as i32,
        0x1_0000,
        total as i32,
        recorder.count as i32 + 2,
        recorder.handle_count() as i32,
        description as i32,
        if description == 0 {
            0
        } else {
            HEADER_SIZE as i32
        },
        0,
        width,
        height,
        wide,
        high,
        0,
        0,
        0,
        wide * 1000,
        high * 1000,
    ]);
    let mut data = record::bytes(&words);
    data.extend(
        recorder
            .description
            .iter()
            .flat_map(|unit| unit.to_le_bytes()),
    );
    data.resize(head, 0);
    data.extend(recorder.data);
    data.extend(record::bytes(&END));
    data
}

/// Is it an EMF? Also checks that it is complete.
fn is_enhanced(data: &[u8]) -> bool {
    data.len() >= 88
        && word(data, 0) == record::HEADER as i32
        && word(data, 40) as u32 == SIGNATURE
        && word(data, 48) as usize <= data.len()
}

/// A context that records what is asked of it.
pub fn new_context(recorder: Recorder) -> u64 {
    let mut context = Context::new();
    context.area = Rect::default();
    context.bitmap = 0;
    context.recorder = Some(Box::new(recorder));
    table().add(Object::Context(Box::new(context)))
}

/// Two consecutive texts and one more null.
unsafe fn two_texts(text: *const u16) -> Vec<u16> {
    if text.is_null() {
        return Vec::new();
    }
    // SAFETY: it ends in two nulls.
    unsafe {
        let is_end = |at: usize| *text.add(at) == 0 && at > 0 && *text.add(at - 1) == 0;
        let length = (0..).find(|&at| is_end(at)).unwrap_or(0);
        core::slice::from_raw_parts(text, length + 1).to_vec()
    }
}

unsafe fn path_of(name: *const u16) -> Option<Vec<u16>> {
    if name.is_null() {
        return None;
    }
    // SAFETY: it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *name.add(at) != 0).count();
        Some(core::slice::from_raw_parts(name, length + 1).to_vec())
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEnhMetaFileW(
    _reference: u64,
    name: *const u16,
    frame: *const Rect,
    description: *const u16,
) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let frame = frame.as_ref().copied();
        new_context(Recorder::new(
            true,
            frame,
            two_texts(description),
            path_of(name),
        ))
    }
}

/// A null-terminated text of a function ending in `A`.
unsafe fn wide_path(name: *const u8) -> Option<Vec<u16>> {
    if name.is_null() {
        return None;
    }
    // SAFETY: it ends in a null.
    let mut path = unsafe { wide(name, core::ffi::CStr::from_ptr(name.cast()).count_bytes()) };
    path.push(0);
    Some(path)
}

fn start(path: &Option<Vec<u16>>) -> *const u16 {
    path.as_ref()
        .map_or(core::ptr::null(), |path| path.as_ptr())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateEnhMetaFileA(
    reference: u64,
    name: *const u8,
    frame: *const Rect,
    description: *const u8,
) -> u64 {
    // SAFETY: the caller guarantees it; the description is two texts and one more null.
    unsafe {
        let name = wide_path(name);
        let description = (!description.is_null()).then(|| {
            let is_end =
                |&at: &usize| *description.add(at) == 0 && at > 0 && *description.add(at - 1) == 0;
            let length = (0..).find(is_end).unwrap_or(0);
            wide(description, length + 1)
        });
        CreateEnhMetaFileW(reference, start(&name), frame, start(&description))
    }
}

/// Removes a metafile context and gives what it has recorded.
pub fn finish(context: u64, enhanced: bool) -> Option<Recorder> {
    let recorder = {
        let mut table = table();
        let context = table.context(context)?;
        context.recorder.take_if(|r| r.enhanced == enhanced)?
    };
    crate::context::DeleteDC(context);
    Some(*recorder)
}

pub fn add(enhanced: bool, data: Vec<u8>) -> u64 {
    table().add(Object::Metafile(Metafile { enhanced, data }))
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseEnhMetaFile(context: u64) -> u64 {
    let Some(mut recorder) = finish(context, true) else {
        return fail(INVALID_HANDLE) as u64;
    };
    let path = recorder.path.take();
    let data = assemble(recorder);
    if let Some(path) = path
        && !write_file(&path, &data)
    {
        return 0;
    }
    add(true, data)
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteEnhMetaFile(metafile: u64) -> Bool {
    match take_metafile(metafile, true) {
        Some(_) => TRUE,
        None => fail(INVALID_HANDLE),
    }
}

/// A copy of the data of a metafile.
pub fn data_of(metafile: u64, enhanced: bool) -> Option<Vec<u8>> {
    match table().get(metafile)? {
        Object::Metafile(found) if found.enhanced == enhanced => Some(found.data.clone()),
        _ => None,
    }
}

/// Gives up to `size` bytes, or how many there are if there is nowhere to put them.
pub unsafe fn give(data: &[u8], size: u32, target: *mut u8) -> u32 {
    if target.is_null() {
        return data.len() as u32;
    }
    let count = data.len().min(size as usize);
    // SAFETY: the caller guarantees the size.
    unsafe { target.copy_from_nonoverlapping(data.as_ptr(), count) };
    count as u32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnhMetaFileBits(metafile: u64, size: u32, target: *mut u8) -> u32 {
    match data_of(metafile, true) {
        Some(data) if !target.is_null() && (size as usize) < data.len() => {
            fail(INVALID_PARAMETER) as u32
        }
        Some(data) => unsafe { give(&data, size, target) },
        None => fail(INVALID_HANDLE) as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetEnhMetaFileBits(size: u32, data: *const u8) -> u64 {
    if data.is_null() {
        return fail(INVALID_PARAMETER) as u64;
    }
    // SAFETY: the caller guarantees the size.
    let data = unsafe { core::slice::from_raw_parts(data, size as usize) };
    const INVALID_DATA: u32 = 13;
    match is_enhanced(data) {
        true => add(true, data.to_vec()),
        false => fail(INVALID_DATA) as u64,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnhMetaFileHeader(
    metafile: u64,
    size: u32,
    target: *mut u8,
) -> u32 {
    let Some(data) = data_of(metafile, true) else {
        return fail(INVALID_HANDLE) as u32;
    };
    // The description goes separately.
    let head = (word(&data, 4) as usize).min(HEADER_SIZE).min(data.len());
    let head = match word(&data, DESCRIPTION + 4) as usize {
        0 => head,
        start => head.min(start),
    };
    unsafe { give(&data[..head], size, target) }
}

/// The application and the title.
fn description_of(data: &[u8]) -> Vec<u16> {
    let (count, start) = (
        word(data, DESCRIPTION) as usize,
        word(data, DESCRIPTION + 4) as usize,
    );
    let units = data.get(start..start.saturating_add(count.saturating_mul(2)));
    let units = units.unwrap_or_default().as_chunks::<2>().0.iter();
    units
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect()
}

/// Where the length of the description is in the header.
const DESCRIPTION: usize = 60;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnhMetaFileDescriptionW(
    metafile: u64,
    size: u32,
    target: *mut u16,
) -> u32 {
    let Some(data) = data_of(metafile, true) else {
        fail(INVALID_HANDLE);
        return u32::MAX; // GDI_ERROR
    };
    let units = description_of(&data);
    if target.is_null() {
        return units.len() as u32;
    }
    let count = units.len().min(size as usize);
    // SAFETY: the caller guarantees the size.
    unsafe { target.copy_from_nonoverlapping(units.as_ptr(), count) };
    count as u32
}

/// Those that are saved use real colors, without a palette.
#[unsafe(no_mangle)]
pub extern "system" fn GetEnhMetaFilePaletteEntries(metafile: u64, _: u32, _: u64) -> u32 {
    match data_of(metafile, true) {
        Some(_) => 0,
        None => {
            fail(INVALID_HANDLE);
            u32::MAX
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnhMetaFileW(name: *const u16) -> u64 {
    let data = unsafe { path_of(name) }.and_then(|path| crate::face::read_path(&path));
    match data {
        Some(data) if is_enhanced(&data) => add(true, data),
        _ => fail(INVALID_PARAMETER) as u64,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEnhMetaFileA(name: *const u8) -> u64 {
    unsafe { GetEnhMetaFileW(start(&wide_path(name))) }
}

/// A copy, in a file if its name is given.
pub unsafe fn copy(metafile: u64, enhanced: bool, name: *const u16) -> u64 {
    let Some(data) = data_of(metafile, enhanced) else {
        return fail(INVALID_HANDLE) as u64;
    };
    match unsafe { path_of(name) } {
        Some(path) if !write_file(&path, &data) => 0,
        _ => add(enhanced, data),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyEnhMetaFileW(metafile: u64, name: *const u16) -> u64 {
    unsafe { copy(metafile, true, name) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyEnhMetaFileA(metafile: u64, name: *const u8) -> u64 {
    unsafe { copy(metafile, true, start(&wide_path(name))) }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *const u8,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn WriteFile(
        file: u64,
        data: *const u8,
        length: u32,
        written: *mut u32,
        overlapped: u64,
    ) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

/// The path ends in a zero. If it fails, the error is left set.
pub fn write_file(path: &[u16], data: &[u8]) -> bool {
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    // SAFETY: the path ends in a zero and the data has that size.
    unsafe {
        let none = core::ptr::null();
        let file = CreateFileW(path.as_ptr(), GENERIC_WRITE, 0, none, CREATE_ALWAYS, 0, 0);
        if file == u64::MAX {
            return false;
        }
        let mut written = 0;
        let done = WriteFile(file, data.as_ptr(), data.len() as u32, &mut written, 0);
        CloseHandle(file);
        done != 0 && written as usize == data.len()
    }
}

// Repeating what was recorded.

/// Leaves a context like new to repeat a drawing placed with `place`, without going outside where
/// drawing was already allowed. It is undone with `RestoreDC`.
pub fn prepare(context: u64, place: impl FnOnce(&Matrix) -> Matrix) -> bool {
    if crate::context::SaveDC(context) == 0 {
        return false;
    }
    let mut table = table();
    let Some(context) = table.context(context) else {
        return false;
    };
    let old = context.state.clone();
    let mut state = State::new();
    state.mapping.after = Some(place(&old.mapping.matrix()));
    state.meta = match (old.meta, old.clip) {
        (Some(meta), Some(clip)) => Some(meta.intersect(&clip)),
        (meta, clip) => meta.or(clip),
    };
    context.state = state;
    true
}

/// From the pixels of where it was made to a rectangle of the program.
fn place_of(data: &[u8], area: &Rect) -> Matrix {
    let frame = area_at(data, 24);
    let (device, size) = (point_at(data, 72), point_at(data, 80));
    // The frame is in hundredths of a millimeter.
    let across = device.x as f64 / (size.x.max(1) as f64 * 100.0);
    let down = device.y as f64 / (size.y.max(1) as f64 * 100.0);
    let left = frame.left as f64 * across;
    let top = frame.top as f64 * down;
    let width = (frame.right as f64 - frame.left as f64) * across;
    let height = (frame.bottom as f64 - frame.top as f64) * down;
    let part = |to: i32, from: f64| if from == 0.0 { 1.0 } else { to as f64 / from };
    let scale = Matrix::scale(part(area.width(), width), part(area.height(), height));
    Matrix::shift(-left, -top)
        .then(&scale)
        .then(&Matrix::shift(area.left as f64, area.top as f64))
}

/// The records, one by one.
fn records(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = 0;
    core::iter::from_fn(move || {
        let size = word(data, at + 4) as usize;
        let record = data
            .get(at..at.checked_add(size)?)
            .filter(|r| r.len() >= 8)?;
        at += size;
        Some(record)
    })
}

/// Calls the function of the program with each record.
type Told = unsafe extern "system" fn(u64, *mut u64, *const u8, i32, u64) -> i32;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumEnhMetaFile(
    context: u64,
    metafile: u64,
    told: Option<Told>,
    parameter: u64,
    area: *const Rect,
) -> Bool {
    let (Some(data), Some(told)) = (data_of(metafile, true), told) else {
        return fail(INVALID_HANDLE);
    };
    if context != 0 {
        if area.is_null() {
            return fail(INVALID_PARAMETER);
        }
        // SAFETY: the caller guarantees it.
        let area = unsafe { &*area };
        if !prepare(context, |old| place_of(&data, area).then(old)) {
            return fail(INVALID_HANDLE);
        }
    }
    let count = (half(&data, 56) as u16 as usize).max(1);
    let mut handles = alloc::vec![0u64; count];
    handles[0] = metafile;
    let mut result = TRUE;
    // Aligned, as the program expects them.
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
    drop_all(&handles[1..]);
    if context != 0 {
        crate::context::RestoreDC(context, -1);
    }
    result
}

/// Deletes the objects a metafile has left behind.
pub fn drop_all(handles: &[u64]) {
    for &handle in handles.iter().filter(|&&handle| handle != 0) {
        crate::objects::DeleteObject(handle);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlayEnhMetaFile(
    context: u64,
    metafile: u64,
    area: *const Rect,
) -> Bool {
    let Some(data) = data_of(metafile, true) else {
        return fail(INVALID_HANDLE);
    };
    if area.is_null() {
        return fail(INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let area = unsafe { &*area };
    let before = match table().context(context) {
        Some(context) => context.depth(),
        None => return fail(INVALID_HANDLE),
    };
    if !prepare(context, |old| place_of(&data, area).then(old)) {
        return FALSE;
    }
    let mut handles = alloc::vec![0u64; (half(&data, 56) as u16 as usize).max(1)];
    handles[0] = metafile;
    let mut all = true;
    for record in records(&data) {
        all &= play(context, record, &mut handles);
    }
    // It goes back to how it was, even if the drawing did not close everything it opened.
    crate::context::RestoreDC(context, before as i32 + 1);
    drop_all(&handles[1..]);
    all as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlayEnhMetaFileRecord(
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
        let size = record.add(4).cast::<u32>().read_unaligned() as usize;
        let record = core::slice::from_raw_parts(record, size.max(8));
        let handles = match handles.is_null() {
            true => &mut [][..],
            false => core::slice::from_raw_parts_mut(handles, count as usize),
        };
        play(context, record, handles) as Bool
    }
}

/// The points of a record, of 32 or 16 bits.
fn points_at(record: &[u8], at: usize, count: usize, short: bool) -> Option<Vec<Point>> {
    let size = if short { 4 } else { 8 };
    let bytes = record.get(at..at.checked_add(count.checked_mul(size)?)?)?;
    let points = bytes.chunks_exact(size);
    Some(
        points
            .map(|point| match short {
                true => Point {
                    x: half(point, 0),
                    y: half(point, 2),
                },
                false => point_at(point, 0),
            })
            .collect(),
    )
}

/// An image of a record: where its header is, and where the pixels are.
fn image_at(record: &[u8], at: usize) -> Option<(*const InfoHeader, *const u8)> {
    let [info, info_size, bits, bits_size] =
        [0, 4, 8, 12].map(|part| word(record, at + part) as usize);
    let info = record.get(info..info.checked_add(info_size)?)?;
    let bits = record.get(bits..bits.checked_add(bits_size)?)?;
    let start = info.as_ptr().cast();
    // SAFETY: it is checked that the header and the colors are inside.
    unsafe {
        let fits = info.len() >= size_of::<InfoHeader>()
            && crate::bitmap::bits_offset(start) <= info.len()
            && crate::bitmap::bits_size(start) <= bits.len();
        fits.then_some((start, bits.as_ptr()))
    }
}

/// A context with the image of a record, and its size in the usual place.
struct Loaded {
    context: u64,
    bitmap: u64,
}

impl Loaded {
    fn new(info: *const InfoHeader, bits: *const u8) -> Option<Self> {
        // SAFETY: `image_at` has checked it.
        let bitmap = unsafe { bitmap_of(info, bits) };
        if bitmap == 0 {
            return None;
        }
        let context = crate::context::CreateCompatibleDC(0);
        crate::objects::SelectObject(context, bitmap);
        Some(Self { context, bitmap })
    }
}

impl Drop for Loaded {
    fn drop(&mut self) {
        crate::context::DeleteDC(self.context);
        crate::objects::DeleteObject(self.bitmap);
    }
}

/// Does what a record says. Unknown ones do nothing.
fn play(context: u64, record: &[u8], handles: &mut [u64]) -> bool {
    use crate::{context as at, draw, matrix, more, objects, path, region, text};
    let at_word = |index: usize| word(record, 8 + index * 4);
    let float = |index: usize| f32::from_bits(at_word(index) as u32);
    let kind = word(record, 0) as u32;
    let none = core::ptr::null_mut();
    let keep = |handles: &mut [u64], handle: u64| {
        let index = word(record, 8) as usize;
        match handles.get_mut(index) {
            Some(slot) if index != 0 && handle != 0 => {
                *slot = handle;
                true
            }
            _ => false,
        }
    };
    let done = unsafe {
        match kind {
            record::HEADER | record::END | record::COMMENT => TRUE,
            record::POLY_BEZIER
            | record::POLYGON
            | record::POLYLINE
            | record::POLY_BEZIER_TO
            | record::POLYLINE_TO
            | record::POLY_BEZIER_16
            | record::POLYGON_16
            | record::POLYLINE_16
            | record::POLY_BEZIER_TO_16
            | record::POLYLINE_TO_16 => {
                let short = kind >= record::POLY_BEZIER_16;
                let Some(points) = points_at(record, 28, at_word(4) as usize, short) else {
                    return false;
                };
                let (start, count) = (points.as_ptr(), points.len() as u32);
                let kind = if short {
                    kind - record::POLY_BEZIER_16 + 2
                } else {
                    kind
                };
                match kind {
                    record::POLY_BEZIER => draw::PolyBezier(context, start, count),
                    record::POLYGON => draw::Polygon(context, start, count as i32),
                    record::POLYLINE => draw::Polyline(context, start, count as i32),
                    record::POLY_BEZIER_TO => draw::PolyBezierTo(context, start, count),
                    _ => draw::PolylineTo(context, start, count),
                }
            }
            record::POLY_POLYLINE
            | record::POLY_POLYGON
            | record::POLY_POLYLINE_16
            | record::POLY_POLYGON_16 => {
                let short = kind >= record::POLY_POLYLINE_16;
                let many = at_word(4).max(0) as usize;
                let Some(counts) = record.get(32..32usize.saturating_add(many.saturating_mul(4)))
                else {
                    return false;
                };
                let counts: Vec<i32> = counts
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| word(c, 0))
                    .collect();
                let total: usize = counts.iter().map(|&count| count.max(0) as usize).sum();
                let Some(points) = points_at(record, 32 + many * 4, total, short) else {
                    return false;
                };
                let (start, counts) = (points.as_ptr(), counts.as_ptr());
                match kind {
                    record::POLY_POLYGON | record::POLY_POLYGON_16 => {
                        draw::PolyPolygon(context, start, counts, many as i32)
                    }
                    _ => draw::PolyPolyline(context, start, counts, many as u32),
                }
            }
            record::POLY_DRAW | record::POLY_DRAW_16 => {
                let (count, short) = (at_word(4) as usize, kind == record::POLY_DRAW_16);
                let Some(points) = points_at(record, 28, count, short) else {
                    return false;
                };
                let kinds = 28 + count * if short { 4 } else { 8 };
                let Some(kinds) = record.get(kinds..kinds + count) else {
                    return false;
                };
                draw::PolyDraw(context, points.as_ptr(), kinds.as_ptr(), count as i32)
            }
            record::SET_WINDOW_EXTENT => {
                matrix::SetWindowExtEx(context, at_word(0), at_word(1), none)
            }
            record::SET_WINDOW_ORIGIN => at::SetWindowOrgEx(context, at_word(0), at_word(1), none),
            record::SET_VIEWPORT_EXTENT => {
                matrix::SetViewportExtEx(context, at_word(0), at_word(1), none)
            }
            record::SET_VIEWPORT_ORIGIN => {
                at::SetViewportOrgEx(context, at_word(0), at_word(1), none)
            }
            record::SCALE_WINDOW => matrix::ScaleWindowExtEx(
                context,
                at_word(0),
                at_word(1),
                at_word(2),
                at_word(3),
                none,
            ),
            record::SCALE_VIEWPORT => matrix::ScaleViewportExtEx(
                context,
                at_word(0),
                at_word(1),
                at_word(2),
                at_word(3),
                none,
            ),
            record::SET_BRUSH_ORIGIN => at::SetBrushOrgEx(context, at_word(0), at_word(1), none),
            record::SET_PIXEL => {
                crate::blit::SetPixel(context, at_word(0), at_word(1), at_word(2) as u32);
                TRUE
            }
            record::SET_MAPPER_FLAGS => {
                more::SetMapperFlags(context, at_word(0) as u32);
                TRUE
            }
            record::SET_MAP_MODE => (matrix::SetMapMode(context, at_word(0)) != 0) as Bool,
            record::SET_BK_MODE => (at::SetBkMode(context, at_word(0)) != 0) as Bool,
            record::SET_FILL_MODE => (at::SetPolyFillMode(context, at_word(0)) != 0) as Bool,
            record::SET_ROP2 => (at::SetROP2(context, at_word(0)) != 0) as Bool,
            record::SET_STRETCH_MODE => (at::SetStretchBltMode(context, at_word(0)) != 0) as Bool,
            record::SET_TEXT_ALIGN => {
                at::SetTextAlign(context, at_word(0) as u32);
                TRUE
            }
            record::SET_TEXT_COLOR => {
                at::SetTextColor(context, at_word(0) as u32);
                TRUE
            }
            record::SET_BK_COLOR => {
                at::SetBkColor(context, at_word(0) as u32);
                TRUE
            }
            record::SET_COLOR_ADJUSTMENT => match record.get(8..32) {
                Some(data) => crate::colors::SetColorAdjustment(context, data.as_ptr().cast()),
                None => FALSE,
            },
            record::OFFSET_CLIP_RGN => {
                region::OffsetClipRgn(context, at_word(0), at_word(1));
                TRUE
            }
            record::MOVE_TO => at::MoveToEx(context, at_word(0), at_word(1), none),
            record::SET_META_RGN => {
                region::SetMetaRgn(context);
                TRUE
            }
            record::EXCLUDE_CLIP_RECT | record::INTERSECT_CLIP_RECT => {
                let [a, b, c, d] = [0, 1, 2, 3].map(at_word);
                match kind {
                    record::EXCLUDE_CLIP_RECT => region::ExcludeClipRect(context, a, b, c, d),
                    _ => region::IntersectClipRect(context, a, b, c, d),
                };
                TRUE
            }
            record::SAVE_DC => (at::SaveDC(context) != 0) as Bool,
            record::RESTORE_DC => at::RestoreDC(context, at_word(0)),
            record::SET_WORLD | record::MODIFY_WORLD => {
                const SET: u32 = 4;
                matrix::SetGraphicsMode(context, 2);
                let change = [0, 1, 2, 3, 4, 5].map(float);
                let how = if kind == record::SET_WORLD {
                    SET
                } else {
                    at_word(6) as u32
                };
                matrix::ModifyWorldTransform(context, &change, how)
            }
            record::SELECT_OBJECT => match handle_at(handles, at_word(0)) {
                0 => FALSE,
                handle => {
                    objects::SelectObject(context, handle);
                    TRUE
                }
            },
            record::SELECT_PALETTE => {
                let palette = handle_at(handles, at_word(0));
                crate::colors::SelectPalette(context, palette, TRUE);
                TRUE
            }
            record::DELETE_OBJECT => match handles.get_mut(at_word(0) as usize) {
                Some(slot) if at_word(0) != 0 => {
                    // It may still be selected: it is replaced by a stock one.
                    let handle = core::mem::take(slot);
                    let state = table().context(context).map(|c| c.state.clone());
                    if let Some(state) = state {
                        for (used, stock) in [(state.pen, 7), (state.brush, 0), (state.font, 13)] {
                            if used == handle {
                                objects::SelectObject(context, stock_handle(stock));
                            }
                        }
                    }
                    objects::DeleteObject(handle)
                }
                _ => FALSE,
            },
            record::CREATE_PEN => {
                let pen = objects::CreatePen(at_word(1), at_word(2), at_word(4) as u32);
                keep(handles, pen) as Bool
            }
            record::EXT_CREATE_PEN => {
                const DASHES: usize = 52;
                let count = at_word(10) as u32;
                let dashes: Vec<u32> = record
                    .get(DASHES..)
                    .unwrap_or_default()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .take(count as usize)
                    .map(|dash| word(dash, 0) as u32)
                    .collect();
                let brush = [at_word(7) as u32, at_word(8) as u32, at_word(9) as u32, 0];
                let lengths = match dashes.is_empty() {
                    true => core::ptr::null(),
                    false => dashes.as_ptr(),
                };
                let (style, width) = (at_word(5) as u32, at_word(6) as u32);
                let count = dashes.len() as u32;
                let pen = objects::ExtCreatePen(style, width, &brush, count, lengths);
                keep(handles, pen) as Bool
            }
            record::CREATE_BRUSH => {
                let (color, hatch) = (at_word(2) as u32, at_word(3));
                let brush = match at_word(1) {
                    1 => objects::GetStockObject(5),
                    2 => objects::CreateHatchBrush(hatch, color),
                    _ => objects::CreateSolidBrush(color),
                };
                keep(handles, brush) as Bool
            }
            record::CREATE_PATTERN_BRUSH | record::CREATE_MONO_BRUSH => {
                let Some((info, bits)) = image_at(record, 16) else {
                    return false;
                };
                let bitmap = bitmap_of(info, bits);
                let brush = objects::CreatePatternBrush(bitmap);
                objects::DeleteObject(bitmap);
                keep(handles, brush) as Bool
            }
            record::CREATE_PALETTE => match record.get(12..) {
                Some(data) if data.len() >= 4 + half(data, 2).max(0) as usize * 4 => {
                    let palette = crate::colors::CreatePalette(data.as_ptr().cast());
                    keep(handles, palette) as Bool
                }
                _ => FALSE,
            },
            record::CREATE_FONT => match record.get(12..12 + size_of::<text::LogFont>()) {
                Some(data) => {
                    let font = text::CreateFontIndirectW(data.as_ptr().cast());
                    keep(handles, font) as Bool
                }
                None => FALSE,
            },
            record::ANGLE_ARC => {
                let (x, y, radius) = (at_word(0), at_word(1), at_word(2) as u32);
                draw::AngleArc(context, x, y, radius, float(3), float(4))
            }
            record::ELLIPSE
            | record::RECTANGLE
            | record::ROUND_RECT
            | record::ARC
            | record::CHORD
            | record::PIE
            | record::ARC_TO => {
                let less = table()
                    .context(context)
                    .map_or(1, |c| !c.state.mapping.advanced as i32);
                let [a, b, c, d] = [0, 1, 2, 3].map(at_word);
                let (c, d) = (c + less, d + less);
                let [e, f, g, h] = [4, 5, 6, 7].map(at_word);
                match kind {
                    record::ELLIPSE => draw::Ellipse(context, a, b, c, d),
                    record::RECTANGLE => draw::Rectangle(context, a, b, c, d),
                    record::ROUND_RECT => draw::RoundRect(context, a, b, c, d, e, f),
                    record::ARC => draw::Arc(context, a, b, c, d, e, f, g, h),
                    record::CHORD => draw::Chord(context, a, b, c, d, e, f, g, h),
                    record::PIE => draw::Pie(context, a, b, c, d, e, f, g, h),
                    _ => draw::ArcTo(context, a, b, c, d, e, f, g, h),
                }
            }
            record::EXT_FLOOD_FILL => {
                let (color, how) = (at_word(2) as u32, at_word(3) as u32);
                more::ExtFloodFill(context, at_word(0), at_word(1), color, how)
            }
            record::LINE_TO => draw::LineTo(context, at_word(0), at_word(1)),
            record::SET_ARC_DIRECTION => (draw::SetArcDirection(context, at_word(0)) != 0) as Bool,
            record::SET_MITER_LIMIT => {
                // Some programs set it as an integer.
                let limit = if float(0) >= 1.0 {
                    float(0)
                } else {
                    at_word(0) as f32
                };
                draw::SetMiterLimit(context, limit, core::ptr::null_mut())
            }
            record::BEGIN_PATH => path::BeginPath(context),
            record::END_PATH => path::EndPath(context),
            record::CLOSE_FIGURE => path::CloseFigure(context),
            record::FILL_PATH => path::FillPath(context),
            record::STROKE_AND_FILL_PATH => path::StrokeAndFillPath(context),
            record::STROKE_PATH => path::StrokePath(context),
            record::FLATTEN_PATH => path::FlattenPath(context),
            record::WIDEN_PATH => path::WidenPath(context),
            record::SELECT_CLIP_PATH => path::SelectClipPath(context, at_word(0)),
            record::ABORT_PATH => path::AbortPath(context),
            record::FILL_RGN | record::FRAME_RGN | record::INVERT_RGN | record::PAINT_RGN => {
                let start = match kind {
                    record::FILL_RGN => 32,
                    record::FRAME_RGN => 40,
                    _ => 28,
                };
                let Some(found) = record.get(start..).and_then(region::from_data) else {
                    return false;
                };
                let shape = region::add(found);
                let brush = handle_at(handles, at_word(5));
                let done = match kind {
                    record::FILL_RGN => draw::FillRgn(context, shape, brush),
                    record::FRAME_RGN => {
                        draw::FrameRgn(context, shape, brush, at_word(6), at_word(7))
                    }
                    record::INVERT_RGN => draw::InvertRgn(context, shape),
                    _ => draw::PaintRgn(context, shape),
                };
                objects::DeleteObject(shape);
                done
            }
            record::EXT_SELECT_CLIP_RGN => {
                let found = match at_word(0) {
                    0 => None,
                    _ => record.get(16..).and_then(region::from_data),
                };
                select_clip(context, found, at_word(1));
                TRUE
            }
            record::BIT_BLT
            | record::STRETCH_BLT
            | record::ALPHA_BLEND
            | record::TRANSPARENT_BLT => {
                let [x, y, width, height] = [4, 5, 6, 7].map(at_word);
                let how = at_word(8) as u32;
                let image = image_at(record, 84);
                let Some((info, bits)) = image else {
                    return kind != record::BIT_BLT && kind != record::STRETCH_BLT
                        || crate::blit::PatBlt(context, x, y, width, height, how) != 0;
                };
                let Some(image) = Loaded::new(info, bits) else {
                    return false;
                };
                // Where the source starts, which could be offset.
                let from_x = at_word(9) + matrix::round(float(15) as f64);
                let from_y = at_word(10) + matrix::round(float(16) as f64);
                let (wide, high) = match kind {
                    record::BIT_BLT => (width, height),
                    _ => (word(record, 100), word(record, 104)),
                };
                let source = image.context;
                let args = (from_x, from_y, wide, high);
                match kind {
                    record::ALPHA_BLEND => crate::blit::GdiAlphaBlend(
                        context, x, y, width, height, source, args.0, args.1, args.2, args.3, how,
                    ),
                    record::TRANSPARENT_BLT => crate::blit::GdiTransparentBlt(
                        context, x, y, width, height, source, args.0, args.1, args.2, args.3, how,
                    ),
                    _ => crate::blit::StretchBlt(
                        context, x, y, width, height, source, args.0, args.1, args.2, args.3, how,
                    ),
                }
            }
            record::STRETCH_DIBITS => {
                let Some((info, bits)) = image_at(record, 48) else {
                    return false;
                };
                let [x, y, from_x, from_y, wide, high] = [4, 5, 6, 7, 8, 9].map(at_word);
                let (rop, width, height) = (at_word(15) as u32, at_word(16), at_word(17));
                let lines = crate::blit::StretchDIBits(
                    context, x, y, width, height, from_x, from_y, wide, high, bits, info, 0, rop,
                );
                (lines != 0) as Bool
            }
            record::SET_DIBITS_TO_DEVICE => {
                let Some((info, bits)) = image_at(record, 48) else {
                    return false;
                };
                let [x, y, from_x, from_y, wide, high] = [4, 5, 6, 7, 8, 9].map(at_word);
                let (first, count) = (at_word(15) as u32, at_word(16) as u32);
                let (wide, high) = (wide as u32, high as u32);
                let lines = crate::blit::SetDIBitsToDevice(
                    context, x, y, wide, high, from_x, from_y, first, count, bits, info, 0,
                );
                (lines != 0) as Bool
            }
            record::EXT_TEXT_OUT_A | record::EXT_TEXT_OUT_W => {
                play_text(context, record, kind == record::EXT_TEXT_OUT_A)
            }
            record::GRADIENT_FILL => {
                let (count, meshes) = (at_word(4) as usize, at_word(5) as usize);
                let mode = at_word(6) as u32;
                let per = if mode == 2 { 12 } else { 8 };
                let vertices = 36usize.checked_add(count.saturating_mul(16));
                let end = vertices.and_then(|at| at.checked_add(meshes.saturating_mul(per)));
                let (Some(mesh), Some(_)) = (vertices, end.filter(|&end| end <= record.len()))
                else {
                    return false;
                };
                crate::blit::GdiGradientFill(
                    context,
                    record.as_ptr().add(36).cast(),
                    count as u32,
                    record.as_ptr().add(mesh).cast(),
                    meshes as u32,
                    mode,
                )
            }
            record::SET_TEXT_JUSTIFICATION => {
                more::SetTextJustification(context, at_word(0), at_word(1))
            }
            _ => TRUE,
        }
    };
    done != 0
}

fn handle_at(handles: &[u64], index: i32) -> u64 {
    match index as u32 {
        stock if stock >> 31 != 0 => crate::objects::GetStockObject(index & 0x7FFF_FFFF),
        index => handles.get(index as usize).copied().unwrap_or(0),
    }
}

/// A recorded clip is in pixels of where it was made, and has to be placed.
pub fn select_clip(context: u64, region: Option<Region>, mode: i32) {
    let after = table().context(context).and_then(|c| c.state.mapping.after);
    let placed = region.map(|region| match &after {
        None => region,
        Some(after) => {
            let parts = region.0.iter().map(|area| {
                crate::path::Path::rectangle(area)
                    .moved(after)
                    .region(true, &crate::path::EVERYWHERE)
            });
            parts.fold(Region::default(), |all, part| all.union(&part))
        }
    });
    match placed {
        Some(region) => {
            let shape = crate::region::add(region);
            crate::region::ExtSelectClipRgn(context, shape, mode);
            crate::objects::DeleteObject(shape);
        }
        None => {
            crate::region::ExtSelectClipRgn(context, 0, mode);
        }
    }
}

/// `EMREXTTEXTOUT`: where, how many letters, where the text is and the distances.
unsafe fn play_text(context: u64, record: &[u8], narrow: bool) -> Bool {
    let at = point_at(record, 36);
    let (count, text) = (word(record, 44).max(0) as usize, word(record, 48) as usize);
    let options = word(record, 52) as u32;
    let area = area_at(record, 56);
    let distances = word(record, 72) as usize;
    let size = if narrow { count } else { count * 2 };
    let Some(text) = record.get(text..text.saturating_add(size)) else {
        return FALSE;
    };
    let spacing: Vec<i32> = match distances {
        0 => Vec::new(),
        start => record
            .get(start..)
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
            .iter()
            .take(count)
            .map(|step| word(step, 0))
            .collect(),
    };
    let spacing = match spacing.len() == count && count != 0 {
        true => spacing.as_ptr(),
        false => core::ptr::null(),
    };
    let count = count as u32;
    // SAFETY: everything is copied from the record, which has been checked.
    unsafe {
        if narrow {
            let text = text.as_ptr();
            return crate::text::ExtTextOutA(
                context, at.x, at.y, options, &area, text, count, spacing,
            );
        }
        let units = text.as_chunks::<2>().0.iter();
        let units: Vec<u16> = units
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        let text = units.as_ptr();
        crate::text::ExtTextOutW(context, at.x, at.y, options, &area, text, count, spacing)
    }
}
