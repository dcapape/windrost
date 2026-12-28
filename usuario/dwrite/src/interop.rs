//! The bridge to GDI: finding fonts with its names and painting them on a bitmap
//! (`IDWriteGdiInterop1` and `IDWriteBitmapRenderTarget1`).

use crate::analysis::{self, GlyphRun};
use crate::fonts::{self, Font, NORMAL_WIDTH};
use crate::lazy::lazy;
use crate::object::{Object, Table, query};
use crate::raster::{Outline, SAME};
use crate::{E_FAIL, E_INVALIDARG, NO_FONT, S_OK, collection, face, names, text};
use comun::user::Lock;
use core::ptr;
use ttf_parser::{Tag, name_id};

const INTEROPS: [u128; 2] = [
    0x1EDD9491_9853_4299_898F_6432983B6F3A,
    0x4556BE70_3ABD_4F70_90BE_421780A6F515,
];
const TARGETS: [u128; 2] = [
    0x5E5A32A3_8DFF_4773_9FF6_0696EAB77267,
    0x791E8298_3EF3_4230_9880_C9BDECC42064,
];

lazy! { c"gdi32.dll":
    fn CreateCompatibleDC(context: u64) -> u64;
    fn CreateDIBSection(
        context: u64,
        header: *const Header,
        usage: u32,
        bits: *mut *mut u8,
        section: u64,
        offset: u32
    ) -> u64;
    fn SelectObject(context: u64, object: u64) -> u64;
    fn DeleteObject(object: u64) -> i32;
    fn DeleteDC(context: u64) -> i32;
    fn GetCurrentObject(context: u64, kind: u32) -> u64;
    fn GetObjectW(object: u64, size: i32, target: *mut Logical) -> i32;
}

/// `LOGFONTW`.
#[repr(C)]
pub struct Logical {
    height: i32,
    width: i32,
    angles: [i32; 2],
    weight: i32,
    is_italic: u8,
    is_underlined: u8,
    is_struck: u8,
    charset: u8,
    precision: [u8; 2],
    quality: u8,
    pitch: u8,
    name: [u16; 32],
}

type Interop = Object<()>;

static TABLE: Table<12> = Table([
    query_interop as *const (),
    Interop::add_reference as *const (),
    Interop::release as *const (),
    from_logical as *const (),
    font_to_logical as *const (),
    face_to_logical as *const (),
    from_context as *const (),
    create_target as *const (),
    // IDWriteGdiInterop1
    from_logical_in as *const (),
    face_signature as *const (),
    font_signature as *const (),
    all_from_logical as *const (),
]);

pub unsafe extern "system" fn create(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = Interop::create(&TABLE, ()) };
    S_OK
}

unsafe extern "system" fn query_interop(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &INTEROPS) }
}

/// The one GDI asks for: by its family name or by its own full name.
fn asked(all: &[&'static Font], logical: &Logical) -> Option<&'static Font> {
    const NORMAL: u32 = 400;
    let end = logical.name.iter().position(|&unit| unit == 0);
    let name = &logical.name[..end.unwrap_or(logical.name.len())];
    let name = alloc::string::String::from_utf16_lossy(name);
    let weight = match logical.weight {
        ..=0 => NORMAL,
        weight => weight as u32,
    };
    let is_italic = logical.is_italic != 0;
    let is_named = |font: &&&Font| {
        let own = names::one(&font.face, name_id::FULL_NAME);
        !font.is_renamed && own.is_some_and(|own| text::same(&own, &name))
    };
    let found = fonts::matching(all, &name, [weight, NORMAL_WIDTH], is_italic);
    let nearest = found
        .iter()
        .min_by_key(|font| gdi_weight(font).abs_diff(weight));
    nearest.or_else(|| all.iter().find(is_named)).copied()
}

unsafe extern "system" fn from_logical(
    this: u64,
    logical: *const Logical,
    target: *mut u64,
) -> i32 {
    unsafe { from_logical_in(this, logical, 0, target) }
}

unsafe extern "system" fn from_logical_in(
    _: u64,
    logical: *const Logical,
    collection: u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let Some(logical) = logical.as_ref() else {
            return E_INVALIDARG;
        };
        let fonts = collection::fonts_of(collection);
        match asked(fonts, logical) {
            Some(font) => *target = collection::member_of(font, collection),
            None => return NO_FONT,
        }
    }
    S_OK
}

/// How thick it is for GDI. A simulated bold counts more than a real one.
fn gdi_weight(font: &Font) -> u32 {
    const FATTENED: u32 = 851;
    match font.is_bold_simulated {
        true => FATTENED,
        false => font.weight,
    }
}

fn logical(font: &Font) -> Logical {
    const DEFAULT_CHARSET: u8 = 1;
    const OUTLINES: u8 = 8;
    let mut name = [0; 32];
    let units = font.family.encode_utf16().take(name.len() - 1);
    name.iter_mut().zip(units).for_each(|(to, unit)| *to = unit);
    Logical {
        height: 0,
        width: 0,
        angles: [0; 2],
        weight: gdi_weight(font) as i32,
        is_italic: font.is_italic as u8,
        is_underlined: 0,
        is_struck: 0,
        charset: DEFAULT_CHARSET,
        precision: [OUTLINES, 0],
        quality: 0,
        pitch: 0,
        name,
    }
}

unsafe extern "system" fn font_to_logical(
    _: u64,
    font: u64,
    target: *mut Logical,
    is_system: *mut i32,
) -> i32 {
    if font == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        target.write(logical(collection::member_font(font)));
        *is_system = 1;
    }
    S_OK
}

unsafe extern "system" fn face_to_logical(_: u64, face: u64, target: *mut Logical) -> i32 {
    if face == 0 {
        return E_INVALIDARG;
    }
    unsafe { target.write(logical(face::font_of(face))) };
    S_OK
}

/// The one a drawing context has selected.
unsafe extern "system" fn from_context(_: u64, context: u64, target: *mut u64) -> i32 {
    const FONT: u32 = 6;
    unsafe {
        *target = 0;
        let mut found = core::mem::MaybeUninit::<Logical>::zeroed();
        let size = size_of::<Logical>() as i32;
        let object = GetCurrentObject(context, FONT);
        if object == 0 || GetObjectW(object, size, found.as_mut_ptr()) == 0 {
            return E_INVALIDARG;
        }
        // GDI always paints with some font, even if the requested one is not there.
        let all = fonts::system();
        let usual = || {
            fonts::matching(all, "Segoe UI", [400, NORMAL_WIDTH], false)
                .first()
                .copied()
        };
        match asked(all, found.assume_init_ref()).or_else(usual) {
            Some(font) => *target = face::face(font),
            None => return NO_FONT,
        }
    }
    S_OK
}

/// `FONTSIGNATURE`: which parts of Unicode and which code pages it covers.
fn signature(font: &Font) -> [u32; 6] {
    const RANGES: usize = 42;
    const PAGES: usize = 78;
    let table = font.face.raw_face().table(Tag::from_bytes(b"OS/2"));
    let word = |at: usize| {
        let bytes = table?.get(at..at + 4)?.try_into().ok()?;
        Some(u32::from_be_bytes(bytes))
    };
    let places = [
        RANGES,
        RANGES + 4,
        RANGES + 8,
        RANGES + 12,
        PAGES,
        PAGES + 4,
    ];
    places.map(|at| word(at).unwrap_or(0))
}

unsafe extern "system" fn face_signature(_: u64, face: u64, target: *mut [u32; 6]) -> i32 {
    if face == 0 {
        return E_INVALIDARG;
    }
    unsafe { *target = signature(face::font_of(face)) };
    S_OK
}

unsafe extern "system" fn font_signature(_: u64, font: u64, target: *mut [u32; 6]) -> i32 {
    if font == 0 {
        return E_INVALIDARG;
    }
    unsafe { *target = signature(collection::member_font(font)) };
    S_OK
}

unsafe extern "system" fn all_from_logical(
    _: u64,
    logical: *const Logical,
    set: u64,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let Some(logical) = logical.as_ref().filter(|_| set != 0) else {
            return E_INVALIDARG;
        };
        let fonts = collection::set_fonts(set);
        let family = asked(fonts, logical).map(|font| font.family.as_str());
        let is_it = |font: &&&Font| Some(font.family.as_str()) == family;
        *target = collection::set(fonts.iter().filter(is_it).copied().collect());
    }
    S_OK
}

// --- Bitmap ---

/// `BITMAPINFOHEADER`.
#[repr(C)]
pub struct Header {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    depth: u16,
    compression: u32,
    image_size: u32,
    density: [i32; 2],
    colors: [u32; 2],
}

struct Canvas {
    context: u64,
    bitmap: u64,
    /// The one the context came with, to give it back before deleting it.
    old: u64,
    bits: *mut u8,
    size: [i32; 2],
    ratio: f32,
    matrix: [f32; 6],
    /// `DWRITE_TEXT_ANTIALIAS_MODE`: with colors or in grays.
    smoothing: u32,
}

impl Canvas {
    unsafe fn resize(&mut self, width: u32, height: u32) -> i32 {
        let size = [width, height].map(|side| side.clamp(1, 1 << 15) as i32);
        let header = Header {
            size: size_of::<Header>() as u32,
            width: size[0],
            // Negative, from top to bottom.
            height: -size[1],
            planes: 1,
            depth: 32,
            compression: 0,
            image_size: 0,
            density: [0; 2],
            colors: [0; 2],
        };
        let mut bits = ptr::null_mut();
        unsafe {
            let bitmap = CreateDIBSection(self.context, &header, 0, &mut bits, 0, 0);
            if bitmap == 0 || bits.is_null() {
                return E_FAIL;
            }
            let last = SelectObject(self.context, bitmap);
            match self.bitmap {
                0 => self.old = last,
                gone => _ = DeleteObject(gone),
            }
            (self.bitmap, self.bits, self.size) = (bitmap, bits, size);
        }
        S_OK
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: all three are its own.
        unsafe {
            if self.bitmap != 0 {
                SelectObject(self.context, self.old);
                DeleteObject(self.bitmap);
            }
            DeleteDC(self.context);
        }
    }
}

type Target = Object<Lock<Canvas>>;

static TARGET_TABLE: Table<13> = Table([
    query_target as *const (),
    Target::add_reference as *const (),
    Target::release as *const (),
    draw as *const (),
    context as *const (),
    ratio as *const (),
    set_ratio as *const (),
    matrix as *const (),
    set_matrix as *const (),
    size as *const (),
    resize as *const (),
    // IDWriteBitmapRenderTarget1
    smoothing as *const (),
    set_smoothing as *const (),
]);

unsafe extern "system" fn create_target(
    _: u64,
    context: u64,
    width: u32,
    height: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let context = CreateCompatibleDC(context);
        if context == 0 {
            return E_FAIL;
        }
        let mut canvas = Canvas {
            context,
            bitmap: 0,
            old: 0,
            bits: ptr::null_mut(),
            size: [0; 2],
            ratio: 1.0,
            matrix: SAME,
            smoothing: 0,
        };
        let status = canvas.resize(width, height);
        if status < 0 {
            return status;
        }
        *target = Target::create(&TARGET_TABLE, Lock::new(canvas));
    }
    S_OK
}

unsafe extern "system" fn query_target(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &TARGETS) }
}

unsafe extern "system" fn draw(
    this: u64,
    x: f32,
    y: f32,
    _measuring: u32,
    run: *const GlyphRun,
    parameters: u64,
    color: u32,
    area: *mut [i32; 4],
) -> i32 {
    unsafe {
        let Some(run) = run.as_ref().filter(|run| run.face != 0 && parameters != 0) else {
            return E_INVALIDARG;
        };
        let canvas = Target::at(this).data.lock();
        let outline = match analysis::outline(run, canvas.ratio, &canvas.matrix, (x, y)) {
            Ok(outline) => outline,
            Err(status) => return status,
        };
        if !area.is_null() {
            *area = outline.bounds();
        }
        canvas.paint(&outline, color);
    }
    S_OK
}

impl Canvas {
    unsafe fn paint(&self, outline: &Outline, color: u32) {
        const GRAY: u32 = 1;
        let [width, height] = self.size;
        let [left, top, right, bottom] = outline.bounds();
        // The colors of the edges touch one more pixel on each side.
        let area = [
            (left - 1).max(0),
            top.max(0),
            (right + 1).min(width),
            bottom.min(height),
        ];
        let [left, top, right, bottom] = area;
        if left >= right || top >= bottom {
            return;
        }
        let covered = match self.smoothing {
            GRAY => {
                let covered = outline.cover(area, 1);
                covered.into_iter().map(|one| [one; 3]).collect()
            }
            _ => analysis::colors(outline, area),
        };
        let [red, green, blue, _] = color.to_le_bytes();
        let row = (right - left) as usize;
        for (at, covered) in covered.into_iter().enumerate() {
            let (x, y) = (left as usize + at % row, top as usize + at / row);
            let start = (y * width as usize + x) * 4;
            // SAFETY: `area` is inside the bitmap.
            let pixel = unsafe { core::slice::from_raw_parts_mut(self.bits.add(start), 3) };
            let inks = [(blue, covered[2]), (green, covered[1]), (red, covered[0])];
            for (byte, (ink, covered)) in pixel.iter_mut().zip(inks) {
                let old = *byte as f32;
                *byte = (old + (ink as f32 - old) * covered + 0.5) as u8;
            }
        }
    }
}

unsafe extern "system" fn context(this: u64) -> u64 {
    unsafe { Target::at(this) }.data.lock().context
}

unsafe extern "system" fn ratio(this: u64) -> f32 {
    unsafe { Target::at(this) }.data.lock().ratio
}

unsafe extern "system" fn set_ratio(this: u64, ratio: f32) -> i32 {
    if ratio <= 0.0 {
        return E_INVALIDARG;
    }
    unsafe { Target::at(this) }.data.lock().ratio = ratio;
    S_OK
}

unsafe extern "system" fn matrix(this: u64, target: *mut [f32; 6]) -> i32 {
    unsafe { *target = Target::at(this).data.lock().matrix };
    S_OK
}

/// Without a matrix, the normal one.
unsafe extern "system" fn set_matrix(this: u64, matrix: *const [f32; 6]) -> i32 {
    unsafe { Target::at(this).data.lock().matrix = matrix.as_ref().copied().unwrap_or(SAME) };
    S_OK
}

unsafe extern "system" fn size(this: u64, target: *mut [i32; 2]) -> i32 {
    unsafe { *target = Target::at(this).data.lock().size };
    S_OK
}

unsafe extern "system" fn resize(this: u64, width: u32, height: u32) -> i32 {
    unsafe { Target::at(this).data.lock().resize(width, height) }
}

unsafe extern "system" fn smoothing(this: u64) -> u32 {
    unsafe { Target::at(this) }.data.lock().smoothing
}

unsafe extern "system" fn set_smoothing(this: u64, mode: u32) -> i32 {
    if mode > 1 {
        return E_INVALIDARG;
    }
    unsafe { Target::at(this) }.data.lock().smoothing = mode;
    S_OK
}
