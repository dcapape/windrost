//! El punto de entrada: `IDWriteFactory5`, y los ajustes con los que se pintan las letras.

use crate::analysis::GlyphRun;
use crate::format::Style;
use crate::object::{Object, Table, query};
use crate::{
    E_INVALIDARG, NO_COLOR, Reference, S_OK, accepted, analysis, collection, fallback, fonts,
    format, hand_over, layout, not_done, nothing, text,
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
const PARAMETERS: [u128; 4] = [
    0x2F0DA53A_2ADD_47CD_82EE_D9EC34688E75,
    0x94413CF4_A6FC_4248_8B50_6674348FCAD3,
    0xF9D711C3_9777_40AE_87E8_3E5AF9BF0948,
    0xB7924BAA_391B_412A_8C5C_E44CC2D867DC,
];

type Factory = Object<()>;

static TABLE: Table<48> = Table([
    query_factory as *const (),
    Factory::add_reference as *const (),
    Factory::release as *const (),
    system_collection as *const (),
    not_done as *const (), // CreateCustomFontCollection
    not_done as *const (),
    not_done as *const (),
    not_done as *const (), // CreateFontFileReference
    not_done as *const (),
    not_done as *const (), // CreateFontFace
    parameters as *const (),
    monitor_parameters as *const (),
    not_done as *const (), // CreateCustomRenderingParams
    accepted as *const (), // RegisterFontFileLoader: los de aquí no lo necesitan
    accepted as *const (),
    text_format as *const (),
    typography as *const (),
    not_done as *const (), // GetGdiInterop
    text_layout as *const (),
    not_done as *const (),
    not_done as *const (), // CreateEllipsisTrimmingSign
    not_done as *const (), // CreateTextAnalyzer
    not_done as *const (), // CreateNumberSubstitution
    analysis as *const (),
    // IDWriteFactory1
    not_done as *const (),
    not_done as *const (),
    // IDWriteFactory2
    system_fallback as *const (),
    fallback_builder as *const (),
    no_color as *const (),
    not_done as *const (),
    analysis_2 as *const (),
    // IDWriteFactory3
    analysis_2 as *const (),
    not_done as *const (),
    not_done as *const (), // CreateFontFaceReference
    not_done as *const (),
    system_set as *const (),
    set_builder as *const (),
    collection_from_set as *const (),
    system_collection_3 as *const (),
    not_done as *const (), // GetFontDownloadQueue
    // IDWriteFactory4
    no_color as *const (),
    not_done as *const (),
    not_done as *const (),
    // IDWriteFactory5
    set_builder as *const (),
    memory_loader as *const (),
    not_done as *const (), // CreateHttpFontFileLoader
    nothing as *const (),  // AnalyzeContainerType: ninguno conocido
    not_done as *const (), // UnpackFontFile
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
    unsafe { *target = collection::collection(fonts::system()) };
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
    unsafe { *target = collection::loader() };
    S_OK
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
    unsafe {
        *target = 0;
        if format == 0 || (text.is_null() && length != 0) {
            return E_INVALIDARG;
        }
        let text: Vec<u16> = match length {
            0 => Vec::new(),
            _ => slice::from_raw_parts(text, length as usize).to_vec(),
        };
        *target = layout::create(text, format, [width, height]);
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

/// También es la de `IDWriteFactory3`, que solo cambia los nombres de los modos.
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

/// Ninguna letra tiene colores: se pintan como las demás.
extern "system" fn no_color() -> i32 {
    NO_COLOR
}

// --- Ajustes para pintar ---

type Parameters = Object<()>;

static PARAMETERS_TABLE: Table<11> = Table([
    query_parameters as *const (),
    Parameters::add_reference as *const (),
    Parameters::release as *const (),
    gamma as *const (),
    contrast as *const (),
    one as *const (), // GetClearTypeLevel
    geometry as *const (),
    nothing as *const (), // GetRenderingMode: el normal
    one as *const (),     // GetGrayscaleEnhancedContrast
    nothing as *const (),
    nothing as *const (),
]);

unsafe extern "system" fn parameters(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = Parameters::create(&PARAMETERS_TABLE, ()) };
    S_OK
}

unsafe extern "system" fn monitor_parameters(this: u64, _monitor: u64, target: *mut u64) -> i32 {
    unsafe { parameters(this, target) }
}

unsafe extern "system" fn query_parameters(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &PARAMETERS) }
}

/// Los valores que trae Windows si no se tocan.
pub const GAMMA: f32 = 1.8;
pub const CONTRAST: f32 = 0.5;

extern "system" fn gamma(_: u64) -> f32 {
    GAMMA
}

extern "system" fn contrast(_: u64) -> f32 {
    CONTRAST
}

extern "system" fn one(_: u64) -> f32 {
    1.0
}

extern "system" fn geometry(_: u64) -> u32 {
    const RED_FIRST: u32 = 1;
    RED_FIRST
}
