//! Familias de letras, colecciones y letras con su tamaño.

use crate::faces::{self, File};
use crate::gdi::{self, LogicalFont};
use crate::graphics::{Graphics, pixels};
use crate::matrix::round;
use crate::{Failure, Result, api, at, discard, give, put, stream, text};
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;

#[derive(Clone)]
pub struct Family {
    /// El nombre que ha pedido el programa, aunque se dibuje con otra.
    name: String,
    fonts: Vec<&'static faces::Font>,
}

/// `FontStyle`.
const BOLD: i32 = 1;
const ITALIC: i32 = 2;
pub const UNDERLINE: i32 = 4;
pub const STRIKEOUT: i32 = 8;

const NORMAL_WEIGHT: u32 = 400;
const BOLD_WEIGHT: u32 = 700;

/// Las de Windows que mi-os no tiene, y con cuál se dibujan. Las demás son como no estar: los
/// programas prueban con otra.
const PROPORTIONAL: [&str; 17] = [
    "Arial",
    "Calibri",
    "Cambria",
    "Georgia",
    "Helvetica",
    "Microsoft Sans Serif",
    "MS Sans Serif",
    "MS Shell Dlg",
    "MS Shell Dlg 2",
    "MS Serif",
    "Segoe UI Light",
    "Segoe UI Semibold",
    "Segoe UI Symbol",
    "Tahoma",
    "Times New Roman",
    "Trebuchet MS",
    "Verdana",
];
const MONOSPACED: [&str; 5] = [
    "Cascadia Mono",
    "Consolas",
    "Courier",
    "Lucida Console",
    "Terminal",
];

const SANS: &str = "Segoe UI";
const MONO: &str = "Courier New";

impl Family {
    /// Una de las de un archivo o de las del sistema.
    fn among(fonts: &[&'static faces::Font], name: &str) -> Option<Self> {
        let fonts = faces::matching(fonts, name, NORMAL_WEIGHT, false);
        let name = fonts.first()?.family.clone();
        Some(Self { name, fonts })
    }

    fn system(name: &str) -> Option<Self> {
        let is_in = |list: &[&str]| list.iter().any(|other| text::same(other, name));
        let real = match name {
            _ if is_in(&PROPORTIONAL) => SANS,
            _ if is_in(&MONOSPACED) => MONO,
            _ => return Self::among(faces::system(), name),
        };
        let family = Self::among(faces::system(), real)?;
        Some(Self {
            name: name.to_string(),
            ..family
        })
    }

    /// La que pone GDI cuando la pedida no está.
    fn nearest(name: &str, is_fixed: bool) -> Option<Self> {
        let other = if is_fixed { MONO } else { SANS };
        Self::system(name).or_else(|| Self::system(other))
    }

    fn face(&self, style: i32) -> Option<&'static faces::Font> {
        let weight = if style & BOLD != 0 {
            BOLD_WEIGHT
        } else {
            NORMAL_WEIGHT
        };
        let is_italic = style & ITALIC != 0;
        let order = |font: &&&'static faces::Font| {
            (font.is_italic != is_italic, font.weight.abs_diff(weight))
        };
        self.fonts.iter().min_by_key(order).copied()
    }
}

#[derive(Clone)]
pub struct Font {
    family: Family,
    pub face: &'static faces::Font,
    /// Se finge, porque el archivo no la trae.
    pub is_bold: bool,
    size: f32,
    pub style: i32,
    unit: i32,
}

impl Font {
    fn new(family: &Family, size: f32, style: i32, unit: i32) -> Result<Self> {
        /// `UnitDisplay` no vale para letras.
        const DISPLAY: i32 = 1;
        if size <= 0.0 || unit == DISPLAY || !(0..=6).contains(&unit) {
            return Err(Failure::InvalidParameter);
        }
        let face = family.face(style).ok_or(Failure::FontFamilyNotFound)?;
        Ok(Self {
            family: family.clone(),
            face,
            is_bold: style & BOLD != 0 && face.weight < 600,
            size,
            style,
            unit,
        })
    }

    fn of_logical(font: &LogicalFont) -> Result<Self> {
        const FIXED: u8 = 1;
        let name: Vec<u16> = font
            .name
            .into_iter()
            .take_while(|&unit| unit != 0)
            .collect();
        let name = String::from_utf16_lossy(&name);
        let is_fixed = font.precisions[3] & 3 == FIXED;
        let family = Family::nearest(&name, is_fixed).ok_or(Failure::FontFamilyNotFound)?;
        let mut style = 0;
        for (flag, is_on) in [
            (BOLD, font.weight >= 600),
            (ITALIC, font.is_italic != 0),
            (UNDERLINE, font.is_underlined != 0),
            (STRIKEOUT, font.is_struck != 0),
        ] {
            style |= if is_on { flag } else { 0 };
        }
        /// Lo que mide la letra si no se dice.
        const USUAL: f32 = 12.0;
        let height = font.height as f32;
        let size = match font.height {
            0 => USUAL,
            ..0 => -height,
            // Es lo que mide la línea, sin separación.
            _ => {
                let face = family.face(style).ok_or(Failure::FontFamilyNotFound)?;
                let (ascent, descent, _) = face.line();
                height * face.units() / (ascent as f32 + descent as f32)
            }
        };
        Self::new(&family, size, style, 0)
    }

    /// Lo que mide en píxeles.
    pub fn pixels(&self, density: f32) -> f32 {
        self.size * pixels(self.unit, density)
    }

    /// De una línea a la siguiente, por cada píxel que mide la letra.
    pub fn spacing(&self) -> f32 {
        spacing(self.face) as f32 / self.face.units()
    }

    fn logical(&self, density: f32) -> LogicalFont {
        const DEFAULT_CHARSET: u8 = 1;
        let has = |flag: i32| (self.style & flag != 0) as u8;
        let mut name = [0; 32];
        for (unit, target) in self.family.name.encode_utf16().zip(&mut name[..31]) {
            *target = unit;
        }
        LogicalFont {
            height: -round(self.pixels(density)),
            width: 0,
            escapement: 0,
            orientation: 0,
            weight: if has(BOLD) != 0 { 700 } else { 400 },
            is_italic: has(ITALIC),
            is_underlined: has(UNDERLINE),
            is_struck: has(STRIKEOUT),
            charset: DEFAULT_CHARSET,
            precisions: [0; 4],
            name,
        }
    }
}

fn spacing(face: &faces::Font) -> u16 {
    let (ascent, descent, gap) = face.line();
    ascent + descent + gap.max(0) as u16
}

/// `LOGFONTA`: como la otra, con el nombre en bytes.
#[repr(C)]
pub struct AnsiFont {
    start: [u8; 28],
    name: [u8; 32],
}

/// Los números de las dos van delante y en el mismo orden.
const NUMBERS: usize = 28;

/// Las letras que ha cargado un programa, o las del sistema.
pub struct Collection(Vec<&'static faces::Font>);

unsafe fn measure(
    family: *mut Family,
    style: i32,
    target: *mut u16,
    of: impl FnOnce(&faces::Font) -> u16,
) -> Result {
    unsafe {
        let face = at(family)?.face(style).ok_or(Failure::FontFamilyNotFound)?;
        put(target, of(face))
    }
}

unsafe fn generic(name: &str, target: *mut *mut Family) -> Result {
    let family = Family::system(name).ok_or(Failure::FontFamilyNotFound)?;
    unsafe { give(target, family) }
}

/// Los puntos por pulgada de un dibujo, o los de la pantalla si no lo hay.
unsafe fn density(graphics: *const Graphics) -> f32 {
    unsafe { graphics.as_ref() }.map_or(96.0, |graphics| graphics.density)
}

api! {
    fn GdipCreateFontFamilyFromName(
        name: *const u16, collection: *mut Collection, target: *mut *mut Family,
    ) {
        if name.is_null() {
            return Err(Failure::InvalidParameter);
        }
        let name = text::read(name);
        let family = match collection.as_ref() {
            Some(collection) => Family::among(&collection.0, &name),
            None => Family::system(&name),
        };
        give(target, family.ok_or(Failure::FontFamilyNotFound)?)?;
    }

    fn GdipGetGenericFontFamilySansSerif(target: *mut *mut Family) {
        generic("Microsoft Sans Serif", target)?;
    }

    fn GdipGetGenericFontFamilySerif(target: *mut *mut Family) {
        generic("Times New Roman", target)?;
    }

    fn GdipGetGenericFontFamilyMonospace(target: *mut *mut Family) {
        generic("Courier New", target)?;
    }

    fn GdipCloneFontFamily(family: *mut Family, target: *mut *mut Family) {
        give(target, at(family)?.clone())?;
    }

    fn GdipDeleteFontFamily(family: *mut Family) {
        discard(family)?;
    }

    /// El nombre cabe siempre en los 32 que reserva el programa.
    fn GdipGetFamilyName(family: *mut Family, target: *mut u16, _language: u16) {
        const ROOM: usize = 32;
        let units: Vec<u16> = at(family)?.name.encode_utf16().take(ROOM - 1).chain([0]).collect();
        at(target)?;
        target.copy_from_nonoverlapping(units.as_ptr(), units.len());
    }

    fn GdipIsStyleAvailable(family: *mut Family, style: i32, answer: *mut i32) {
        put(answer, at(family)?.face(style).is_some() as i32)?;
    }

    fn GdipGetEmHeight(family: *mut Family, style: i32, target: *mut u16) {
        measure(family, style, target, |face| face.units() as u16)?;
    }

    fn GdipGetCellAscent(family: *mut Family, style: i32, target: *mut u16) {
        measure(family, style, target, |face| face.line().0)?;
    }

    fn GdipGetCellDescent(family: *mut Family, style: i32, target: *mut u16) {
        measure(family, style, target, |face| face.line().1)?;
    }

    fn GdipGetLineSpacing(family: *mut Family, style: i32, target: *mut u16) {
        measure(family, style, target, spacing)?;
    }

    fn GdipNewInstalledFontCollection(target: *mut *mut Collection) {
        give(target, Collection(faces::system().to_vec()))?;
    }

    fn GdipNewPrivateFontCollection(target: *mut *mut Collection) {
        give(target, Collection(Vec::new()))?;
    }

    fn GdipDeletePrivateFontCollection(collection: *mut *mut Collection) {
        discard(*at(collection)?)?;
        *collection = core::ptr::null_mut();
    }

    fn GdipPrivateAddFontFile(collection: *mut Collection, path: *const u16) {
        let collection = at(collection)?;
        add(collection, stream::read_file(path)?)?;
    }

    fn GdipPrivateAddMemoryFont(collection: *mut Collection, data: *const u8, size: i32) {
        let collection = at(collection)?;
        add(collection, crate::list(data, size)?.to_vec())?;
    }

    fn GdipGetFontCollectionFamilyCount(collection: *mut Collection, target: *mut i32) {
        put(target, faces::families(&at(collection)?.0).len() as i32)?;
    }

    /// Las familias que se dan son de la colección: el programa las copia, y no las borra.
    fn GdipGetFontCollectionFamilyList(
        collection: *mut Collection, room: i32, target: *mut *mut Family, found: *mut i32,
    ) {
        let families = faces::families(&at(collection)?.0);
        let mut count = 0;
        for family in families.into_iter().take(room.max(0) as usize) {
            let family = Family { name: family.name, fonts: family.fonts };
            put(target.add(count), Box::into_raw(Box::new(family)))?;
            count += 1;
        }
        put(found, count as i32)?;
    }

    fn GdipCreateFont(
        family: *mut Family, size: f32, style: i32, unit: i32, target: *mut *mut Font,
    ) {
        give(target, Font::new(at(family)?, size, style, unit)?)?;
    }

    fn GdipCreateFontFromDC(context: u64, target: *mut *mut Font) {
        give(target, Font::of_logical(&gdi::font(context)?)?)?;
    }

    fn GdipCreateFontFromLogfontW(
        _context: u64, font: *const LogicalFont, target: *mut *mut Font,
    ) {
        let font = font.as_ref().ok_or(Failure::InvalidParameter)?;
        give(target, Font::of_logical(font)?)?;
    }

    fn GdipCreateFontFromLogfontA(_context: u64, font: *const AnsiFont, target: *mut *mut Font) {
        let ansi = font.as_ref().ok_or(Failure::InvalidParameter)?;
        let mut font: LogicalFont = core::mem::zeroed();
        (&raw mut font).cast::<u8>().copy_from_nonoverlapping(ansi.start.as_ptr(), NUMBERS);
        font.name = ansi.name.map(u16::from);
        give(target, Font::of_logical(&font)?)?;
    }

    fn GdipCloneFont(font: *mut Font, target: *mut *mut Font) {
        give(target, at(font)?.clone())?;
    }

    fn GdipDeleteFont(font: *mut Font) {
        discard(font)?;
    }

    fn GdipGetFamily(font: *mut Font, target: *mut *mut Family) {
        give(target, at(font)?.family.clone())?;
    }

    fn GdipGetFontStyle(font: *mut Font, target: *mut i32) {
        put(target, at(font)?.style)?;
    }

    fn GdipGetFontSize(font: *mut Font, target: *mut f32) {
        put(target, at(font)?.size)?;
    }

    fn GdipGetFontUnit(font: *mut Font, target: *mut i32) {
        put(target, at(font)?.unit)?;
    }

    fn GdipGetFontHeight(font: *mut Font, graphics: *const Graphics, target: *mut f32) {
        let font = at(font)?;
        put(target, font.spacing() * font.pixels(density(graphics)))?;
    }

    fn GdipGetFontHeightGivenDPI(font: *mut Font, density: f32, target: *mut f32) {
        let font = at(font)?;
        put(target, font.spacing() * font.pixels(density))?;
    }

    fn GdipGetLogFontW(font: *mut Font, graphics: *mut Graphics, target: *mut LogicalFont) {
        put(target, at(font)?.logical(at(graphics)?.density))?;
    }

    fn GdipGetLogFontA(font: *mut Font, graphics: *mut Graphics, target: *mut AnsiFont) {
        let font = at(font)?.logical(at(graphics)?.density);
        let start = (&raw const font).cast::<[u8; NUMBERS]>().read();
        // Fuera de los 127 primeros, el nombre no se puede escribir así.
        let name = font.name.map(|unit| if unit < 128 { unit as u8 } else { b'?' });
        put(target, AnsiFont { start, name })?;
    }
}

fn add(collection: &mut Collection, data: Vec<u8>) -> Result {
    if ttf_parser::Face::parse(&data, 0).is_err() {
        return Err(Failure::FileNotFound);
    }
    collection.0.extend(faces::Font::all(File::new(data)));
    Ok(())
}
