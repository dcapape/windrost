//! The entry point: `IDWriteFactory5`.

use crate::analysis::GlyphRun;
use crate::fonts::{self, Alias, Font};
use crate::format::Style;
use crate::object::{Object, Table, query};
use crate::{
    BAD_FILE, E_INVALIDARG, Reference, S_OK, analysis, analyzer, collection, colors, draw, face,
    fallback, files, format, hand_over, interop, layout, numbers, parameters, queue, remote, text,
};
use alloc::vec::Vec;
use core::slice;

const FACTORIES: [u128; 6] = [
    0xB859EE5A_D838_4B5B_A2E8_1ADC7D93DB48,
    0x30572F99_DAC6_41DB_A16E_0486307E606A,
    0x0439FC60_CA44_4994_8DEE_3A9AF7B732EC,
    0x9A1B41C3_D3BB_466A_87FC_FE67556A3B65,
    0x4B0B5BD3_0797_4549_8AC5_FE915CC53856,
    0x958DB99A_BE2A_4F09_AF7D_65189803D1D3,
];
type Factory = Object<()>;

static TABLE: Table<48> = Table([
    query_factory as *const (),
    Factory::add_reference as *const (),
    Factory::release as *const (),
    system_collection as *const (),
    custom_collection as *const (),
    add_collection_loader as *const (),
    remove_collection_loader as *const (),
    local_file as *const (),
    custom_file as *const (),
    font_face as *const (),
    parameters::normal as *const (),
    parameters::of_monitor as *const (),
    parameters::custom as *const (),
    add_file_loader as *const (),
    remove_file_loader as *const (),
    text_format as *const (),
    typography as *const (),
    interop::create as *const (),
    text_layout as *const (),
    gdi_layout as *const (),
    trimming_sign as *const (),
    analyzer::create as *const (),
    numbers::create as *const (),
    analysis as *const (),
    // IDWriteFactory1
    own_characters as *const (),
    parameters::custom_1 as *const (),
    // IDWriteFactory2
    system_fallback as *const (),
    fallback_builder as *const (),
    colors::translate as *const (),
    parameters::custom_2 as *const (),
    analysis_2 as *const (),
    // IDWriteFactory3
    analysis_2 as *const (),
    parameters::custom_2 as *const (),
    face_reference as *const (),
    local_reference as *const (),
    system_set as *const (),
    set_builder as *const (),
    collection_from_set as *const (),
    system_collection_3 as *const (),
    queue::create as *const (),
    // IDWriteFactory4
    colors::translate_all as *const (),
    origins as *const (),
    origins_2 as *const (),
    // IDWriteFactory5
    set_builder as *const (),
    memory_loader as *const (),
    remote::create as *const (),
    container as *const (),
    unpack as *const (),
]);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DWriteCreateFactory(
    _kind: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    unsafe { hand_over(Factory::create(&TABLE, ()), id, target) }
}

unsafe extern "system" fn query_factory(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &FACTORIES) }
}

// --- Letras ---

unsafe extern "system" fn system_collection(_: u64, target: *mut u64, _is_checked: i32) -> i32 {
    unsafe { collection::system().give(target) };
    S_OK
}

unsafe extern "system" fn system_collection_3(
    this: u64,
    _with_downloads: i32,
    target: *mut u64,
    is_checked: i32,
) -> i32 {
    unsafe { system_collection(this, target, is_checked) }
}

unsafe extern "system" fn system_set(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = collection::set(fonts::system().to_vec()) };
    S_OK
}

unsafe extern "system" fn set_builder(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = collection::builder() };
    S_OK
}

unsafe extern "system" fn collection_from_set(_: u64, set: u64, target: *mut u64) -> i32 {
    unsafe { *target = collection::collection_of_set(set) };
    S_OK
}

unsafe extern "system" fn memory_loader(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = files::memory_loader() };
    S_OK
}

/// The characters users draw themselves: there are none.
unsafe extern "system" fn own_characters(_: u64, target: *mut u64, _is_checked: i32) -> i32 {
    unsafe { *target = collection::collection(&[]) };
    S_OK
}

unsafe extern "system" fn add_collection_loader(_: u64, loader: u64) -> i32 {
    unsafe { files::COLLECTIONS.add(loader) }
}

unsafe extern "system" fn remove_collection_loader(_: u64, loader: u64) -> i32 {
    files::COLLECTIONS.remove(loader)
}

unsafe extern "system" fn add_file_loader(_: u64, loader: u64) -> i32 {
    unsafe { files::FILES.add(loader) }
}

unsafe extern "system" fn remove_file_loader(_: u64, loader: u64) -> i32 {
    files::FILES.remove(loader)
}

/// Gives what has been made, or why not.
unsafe fn give(made: Result<u64, i32>, target: *mut u64) -> i32 {
    let status = made.err().unwrap_or(S_OK);
    unsafe { *target = made.unwrap_or(0) };
    status
}

unsafe extern "system" fn custom_collection(
    this: u64,
    loader: u64,
    key: *const u8,
    size: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let fonts = files::custom_fonts(this, loader, key, size);
        give(fonts.map(|fonts| collection::collection(&fonts)), target)
    }
}

unsafe extern "system" fn local_file(
    _: u64,
    path: *const u16,
    _time: *const u64,
    target: *mut u64,
) -> i32 {
    unsafe { give(files::local_file(&text::read(path)), target) }
}

unsafe extern "system" fn custom_file(
    _: u64,
    key: *const u8,
    size: u32,
    loader: u64,
    target: *mut u64,
) -> i32 {
    unsafe { give(files::custom_file(face::bytes(key, size), loader), target) }
}

/// The font of a file, with whatever is requested to be simulated.
unsafe fn font(
    file: u64,
    index: u32,
    simulations: u32,
    may_be_many: bool,
) -> Result<&'static Font, i32> {
    let how = face::wanted(simulations).ok_or(E_INVALIDARG)?;
    if file == 0 || index != 0 && !may_be_many {
        return Err(E_INVALIDARG);
    }
    let file = unsafe { files::file_of(file) }?;
    Font::one(file, index, how, Alias::Own).ok_or(BAD_FILE)
}

unsafe extern "system" fn font_face(
    _: u64,
    kind: u32,
    count: u32,
    files: *const u64,
    index: u32,
    simulations: u32,
    target: *mut u64,
) -> i32 {
    /// `DWRITE_FONT_FACE_TYPE_TRUETYPE_COLLECTION`.
    const MANY: u32 = 2;
    unsafe {
        *target = 0;
        if count == 0 || files.is_null() {
            return E_INVALIDARG;
        }
        let made = font(*files, index, simulations, kind == MANY);
        give(made.map(face::face), target)
    }
}

unsafe extern "system" fn face_reference(
    _: u64,
    file: u64,
    index: u32,
    simulations: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        let made = font(file, index, simulations, true).or_else(|status| {
            let how = face::wanted(simulations).ok_or(E_INVALIDARG)?;
            // A font can be talked about before downloading it.
            let made = match status {
                remote::REMOTE => Font::one(files::File::distant(file), index, how, Alias::Own),
                _ => None,
            };
            made.ok_or(status)
        });
        give(made.map(face::reference), target)
    }
}

unsafe extern "system" fn local_reference(
    this: u64,
    path: *const u16,
    _time: *const u64,
    index: u32,
    simulations: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        match files::local_file(&text::read(path)) {
            Ok(file) => face_reference(this, *Reference(file), index, simulations, target),
            Err(status) => give(Err(status), target),
        }
    }
}

unsafe extern "system" fn container(_: u64, data: *const u8, size: u32) -> u32 {
    files::container(unsafe { face::bytes(data, size) })
}

unsafe extern "system" fn unpack(
    _: u64,
    kind: u32,
    data: *const u8,
    size: u32,
    target: *mut u64,
) -> i32 {
    unsafe { files::unpack(kind, face::bytes(data, size), target) }
}

unsafe extern "system" fn system_fallback(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = fallback::system() };
    S_OK
}

unsafe extern "system" fn fallback_builder(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = fallback::builder() };
    S_OK
}

// --- Texto ---

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn text_format(
    _: u64,
    family: *const u16,
    collection: u64,
    weight: u32,
    style: u32,
    stretch: u32,
    size: f32,
    locale: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if size <= 0.0 {
            return E_INVALIDARG;
        }
        let style = Style {
            family: text::read(family),
            collection: Reference::new(collection),
            weight,
            style,
            stretch,
            size,
            typography: Reference(0),
        };
        *target = format::create(style, text::read(locale));
    }
    S_OK
}

unsafe extern "system" fn typography(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = format::typography() };
    S_OK
}

unsafe extern "system" fn text_layout(
    _: u64,
    text: *const u16,
    length: u32,
    format: u64,
    width: f32,
    height: f32,
    target: *mut u64,
) -> i32 {
    unsafe { laid(text, length, format, [width, height], (None, 0), target) }
}

unsafe fn laid(
    text: *const u16,
    length: u32,
    format: u64,
    room: [f32; 2],
    (density, measuring): (Option<f32>, u32),
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let is_right = room.iter().all(|side| *side >= 0.0);
        if format == 0 || !is_right || (text.is_null() && length != 0) {
            return E_INVALIDARG;
        }
        let text: Vec<u16> = match length {
            0 => Vec::new(),
            _ => slice::from_raw_parts(text, length as usize).to_vec(),
        };
        *target = layout::create(text, format, room, density, measuring);
    }
    S_OK
}

/// With the glyphs on whole pixels, the way GDI places them.
unsafe extern "system" fn gdi_layout(
    _: u64,
    text: *const u16,
    length: u32,
    format: u64,
    width: f32,
    height: f32,
    density: f32,
    _matrix: *const [f32; 6],
    is_natural: i32,
    target: *mut u64,
) -> i32 {
    // `DWRITE_MEASURING_MODE_GDI_CLASSIC` and `DWRITE_MEASURING_MODE_GDI_NATURAL`.
    let measuring = if is_natural != 0 { 2 } else { 1 };
    if density <= 0.0 {
        return E_INVALIDARG;
    }
    let how = (Some(density), measuring);
    unsafe { laid(text, length, format, [width, height], how, target) }
}

unsafe extern "system" fn trimming_sign(_: u64, format: u64, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        if format == 0 {
            return E_INVALIDARG;
        }
        *target = draw::dots(format);
    }
    S_OK
}

// --- Dibujo ---

#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn analysis(
    _: u64,
    run: *const GlyphRun,
    scale: f32,
    matrix: *const [f32; 6],
    _mode: u32,
    _measuring: u32,
    x: f32,
    y: f32,
    target: *mut u64,
) -> i32 {
    unsafe { analysis::create(run, scale, matrix, (x, y), target) }
}

/// It is also the `IDWriteFactory3` one, which only changes the names of the modes.
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn analysis_2(
    _: u64,
    run: *const GlyphRun,
    matrix: *const [f32; 6],
    _mode: u32,
    _measuring: u32,
    _fit: u32,
    _smoothing: u32,
    x: f32,
    y: f32,
    target: *mut u64,
) -> i32 {
    unsafe { analysis::create(run, 1.0, matrix, (x, y), target) }
}

/// `D2D1_POINT_2F`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Point {
    x: f32,
    y: f32,
}

/// Where each glyph of a run is put.
unsafe extern "system" fn origins(
    _: u64,
    run: *const GlyphRun,
    origin: Point,
    target: *mut [f32; 2],
) -> i32 {
    unsafe {
        let Some(run) = run.as_ref().filter(|run| run.face != 0) else {
            return E_INVALIDARG;
        };
        let mut at = 0;
        analysis::places(run, (origin.x, origin.y), |_, (x, y)| {
            *target.add(at) = [x, y];
            at += 1;
        });
    }
    S_OK
}

unsafe extern "system" fn origins_2(
    this: u64,
    run: *const GlyphRun,
    _measuring: u32,
    origin: Point,
    _matrix: *const [f32; 6],
    target: *mut [f32; 2],
) -> i32 {
    unsafe { origins(this, run, origin, target) }
}
