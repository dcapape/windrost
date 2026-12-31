//! The fonts there are: those in `C:\Windows\Fonts` and those the program brings.

use crate::bold;
use crate::files::File;
use crate::folder::{self, SUBSTITUTES};
use crate::strings::Named;
use crate::text;
use crate::{names, remote};
use alloc::boxed::Box;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;
use ttf_parser::{Face, GlyphId};

/// `DWRITE_FONT_STRETCH_NORMAL`.
pub const NORMAL_WIDTH: u32 = 5;

/// A piece of `DWRITE_FONT_PROPERTY_ID` data, with its language and its value.
pub type Given = (u32, Named);

/// How a font is searched for.
#[derive(Clone, Copy)]
pub enum Alias<'a> {
    /// With what its file says.
    Own,
    /// With another name.
    Renamed(&'a str),
    /// Only with what the program says.
    Given(&'a [Given]),
}

#[derive(Clone, Copy)]
pub struct Look {
    pub weight: u32,
    pub width: u32,
    pub is_italic: bool,
}

impl Look {
    /// The one the program states. Whatever is missing or not valid is the normal value.
    fn given(given: &[Given]) -> Self {
        let number = |id: u32, most: u32| {
            let (_, (_, value)) = given.iter().find(|(own, _)| *own == id)?;
            value.parse().ok().filter(|value: &u32| *value <= most)
        };
        Self {
            weight: number(10, 999).filter(|weight| *weight > 0).unwrap_or(400),
            width: number(11, 9)
                .filter(|width| *width > 0)
                .unwrap_or(NORMAL_WIDTH),
            is_italic: number(12, 2).is_some_and(|style| style > 0),
        }
    }

    fn with(self, [is_bold, is_oblique]: [bool; 2]) -> Self {
        Self {
            weight: if is_bold {
                self.weight.max(BOLD)
            } else {
                self.weight
            },
            is_italic: self.is_italic || is_oblique,
            ..self
        }
    }
}

const BOLD: u32 = 700;

/// The names of a family given by the program. The second one is used if the first is missing, and
/// the other way round.
pub fn given_values(given: &[Given], id: u32) -> Vec<Named> {
    let own = |id: u32| -> Vec<Named> {
        let own = given.iter().filter(|(own, _)| *own == id);
        own.map(|(_, named)| named.clone()).collect()
    };
    let found = own(id);
    match id {
        _ if !found.is_empty() => found,
        1 => own(2),
        2 => own(1),
        3 => own(13),
        13 => own(3),
        _ => found,
    }
}

/// A style of a font family.
pub struct Font {
    pub file: &'static File,
    pub index: u32,
    pub face: Face<'static>,
    pub family: String,
    pub weight: u32,
    /// `DWRITE_FONT_STRETCH`.
    pub width: u32,
    /// Slanted in the file or, if there is none, simulated.
    pub is_italic: bool,
    pub is_simulated: bool,
    /// With the glyphs thickened.
    pub is_bold_simulated: bool,
    /// With a name that is not that of the file.
    pub is_renamed: bool,
    /// What the program says about it, instead of the file, for searching for it.
    pub given: Option<&'static [Given]>,
    /// The weight, width and slant it is taken to have when searching for it.
    pub look: Look,
    /// Its `IDWriteFontFace`. It is always the same one, because programs use it to recognize the
    /// font.
    pub object: Lock<u64>,
    /// What has already been read from its tables for joining glyphs.
    shaper: Lock<Option<&'static Shaper>>,
}

type Shaper = (harfrust::FontRef<'static>, harfrust::ShaperData);

#[derive(Clone)]
pub struct Family {
    pub name: String,
    pub fonts: Vec<&'static Font>,
}

impl Font {
    /// A font from a file, with whatever has to be simulated. With another name, if one is given.
    pub fn one(
        file: &'static File,
        index: u32,
        [is_bold, is_oblique]: [bool; 2],
        alias: Alias,
    ) -> Option<&'static Self> {
        let mut made = file.fonts.lock();
        let is_it = |font: &&Self| {
            font.index == index
                && (font.is_bold_simulated, font.is_simulated) == (is_bold, is_oblique)
                && match alias {
                    Alias::Own => !font.is_renamed && font.given.is_none(),
                    Alias::Renamed(family) => font.is_renamed && font.family == family,
                    Alias::Given(given) => font.given == Some(given),
                }
        };
        if let Some(font) = made.iter().copied().find(is_it) {
            return Some(font);
        }
        let face = Face::parse(file.data, file.place_of(index)).ok()?;
        let own = Look {
            weight: face.weight().to_number() as u32,
            width: face.width().to_number() as u32,
            is_italic: face.is_italic() || face.is_oblique(),
        };
        let how = [is_bold, is_oblique];
        let given = match alias {
            Alias::Given(given) => Some(&*given.to_vec().leak()),
            _ => None,
        };
        let family = match alias {
            Alias::Own => names::family(&face),
            Alias::Renamed(family) => Some(family.to_string()),
            Alias::Given(given) => {
                let names = given_values(given, 1).into_iter();
                names.map(|(_, name)| name).next()
            }
        };
        let look = given.map_or(own, Look::given).with(how);
        let own = own.with(how);
        let font: &'static Self = Box::leak(Box::new(Self {
            file,
            index,
            family: family.unwrap_or_default(),
            is_renamed: matches!(alias, Alias::Renamed(_)),
            given,
            look,
            weight: own.weight,
            width: own.width,
            is_italic: own.is_italic,
            is_simulated: is_oblique,
            is_bold_simulated: is_bold,
            object: Lock::new(0),
            shaper: Lock::new(None),
            face,
        }));
        made.push(font);
        Some(font)
    }

    /// All those of a file of the program.
    pub fn all(file: &'static File) -> Vec<&'static Self> {
        let count = ttf_parser::fonts_in_collection(file.data).unwrap_or(1);
        (0..count)
            .filter_map(|index| Self::one(file, index, [false; 2], Alias::Own))
            .collect()
    }

    /// The number of its glyph for a character, or 0 if it does not have it.
    pub fn glyph(&self, c: u32) -> u16 {
        let glyph = char::from_u32(c).and_then(|c| self.face.glyph_index(c));
        glyph.map_or(0, |glyph| glyph.0)
    }

    /// What is needed for joining its glyphs. It is read the first time it is used.
    pub fn shaper(
        &self,
    ) -> Option<(
        &'static harfrust::FontRef<'static>,
        &'static harfrust::ShaperData,
    )> {
        let mut shaper = self.shaper.lock();
        if shaper.is_none() {
            let face = harfrust::FontRef::from_index(self.file.data, self.index).ok()?;
            let data = harfrust::ShaperData::new(&face);
            *shaper = Some(Box::leak(Box::new((face, data))));
        }
        shaper.map(|(face, data)| (face, data))
    }

    pub fn units(&self) -> f32 {
        self.face.units_per_em() as f32
    }

    pub fn advance(&self, glyph: u16) -> u16 {
        match self.face.glyph_hor_advance(GlyphId(glyph)) {
            None | Some(0) => 0,
            Some(own) => own + bold::growth(self),
        }
    }

    /// Whether it says how tall its glyphs are.
    pub fn has_heights(&self) -> bool {
        self.face.tables().vmtx.is_some()
    }

    /// How far the pen goes down with a glyph, and at what height from the baseline it starts going
    /// down. Without vertical metrics they are the typographic ones, not those of the line.
    pub fn heights(&self, glyph: u16) -> [i32; 2] {
        // A simulated bold grows upwards.
        let growth = bold::growth(self) as i32;
        let id = GlyphId(glyph);
        if let Some(advance) = self.face.glyph_ver_advance(id) {
            let own = self.face.glyph_y_origin(id).map(i32::from);
            let origin = own.unwrap_or_else(|| {
                let top = self.face.glyph_ver_side_bearing(id).unwrap_or(0);
                top as i32 + self.bounds(glyph).map_or(0, |area| area.y_max as i32)
            });
            return [advance as i32 + growth, origin + growth];
        }
        let os2 = self.face.tables().os2;
        let (ascent, descent) = os2.map_or((0, 0), |os2| {
            let descent = -os2.typographic_descender() as i32;
            (os2.typographic_ascender() as i32, descent)
        });
        [ascent + descent + growth, ascent + growth]
    }

    pub fn alias(&self) -> Alias<'_> {
        match self.given {
            Some(given) => Alias::Given(given),
            None if self.is_renamed => Alias::Renamed(&self.family),
            None => Alias::Own,
        }
    }

    /// The real one, if it is already here. If it is not, it is noted down for downloading.
    pub fn now(&'static self) -> Result<&'static Self, i32> {
        if self.file.arrived().is_none() {
            self.file.want();
            return Err(remote::REMOTE);
        }
        self.arrived()
    }

    /// The same, without noting it down.
    pub fn arrived(&'static self) -> Result<&'static Self, i32> {
        let file = self.file.arrived().ok_or(remote::REMOTE)?;
        if core::ptr::eq(file, self.file) {
            return Ok(self);
        }
        let how = [self.is_bold_simulated, self.is_simulated];
        Self::one(file, self.index, how, self.alias()).ok_or(crate::BAD_FILE)
    }

    /// The same one, with what its file says.
    pub fn plain(&'static self) -> &'static Self {
        let how = [self.is_bold_simulated, self.is_simulated];
        match self.given {
            Some(_) => Self::one(self.file, self.index, how, Alias::Own).unwrap_or(self),
            None => self,
        }
    }

    /// This same one with whatever has to be simulated for it to be bold or italic.
    pub fn alike(&'static self, [is_bold, is_oblique]: [bool; 2]) -> &'static Self {
        /// From here on it is already thick enough.
        const THICK: u32 = 551;
        let how = [
            self.is_bold_simulated || is_bold && self.look.weight < THICK,
            self.is_simulated || is_oblique && !self.look.is_italic,
        ];
        Self::one(self.file, self.index, how, self.alias()).unwrap_or(self)
    }

    /// Whether it is called that in some language.
    fn is_of(&self, family: &str) -> bool {
        let own = [&self.family];
        let given = self.given.unwrap_or(&[]).iter();
        let given = given.filter(|(id, _)| *id == 1).map(|(_, (_, name))| name);
        own.into_iter()
            .chain(given)
            .any(|name| text::same(name, family))
    }

    /// What the drawing of a glyph takes up, according to what the file has recorded.
    pub fn bounds(&self, glyph: u16) -> Option<ttf_parser::Rect> {
        let own = || {
            let table = |name| {
                self.face
                    .raw_face()
                    .table(ttf_parser::Tag::from_bytes(name))
            };
            let format = self.face.tables().head.index_to_location_format;
            let count = core::num::NonZeroU16::new(self.face.number_of_glyphs())?;
            let places = ttf_parser::loca::Table::parse(count, format, table(b"loca")?)?;
            let range = places.glyph_range(GlyphId(glyph))?;
            let entry = table(b"glyf")?.get(range)?;
            let side =
                |at: usize| Some(i16::from_be_bytes(entry.get(at..at + 2)?.try_into().ok()?));
            Some(ttf_parser::Rect {
                x_min: side(2)?,
                y_min: side(4)?,
                x_max: side(6)?,
                y_max: side(8)?,
            })
        };
        own().or_else(|| self.face.glyph_bounding_box(GlyphId(glyph)))
    }

    /// How far a line rises and descends, and how far apart it is from the next one.
    pub fn line(&self) -> (u16, u16, i16) {
        let face = &self.face;
        let positive = |value: i16| value.unsigned_abs();
        let Some(os2) = face.tables().os2 else {
            return (
                positive(face.ascender()),
                positive(face.descender()),
                face.line_gap(),
            );
        };
        if os2.use_typographic_metrics() {
            return (
                positive(os2.typographic_ascender()),
                positive(os2.typographic_descender()),
                os2.typographic_line_gap(),
            );
        }
        let ascent = positive(os2.windows_ascender());
        let descent = positive(os2.windows_descender());
        // The gap counts only what does not already fit in the line.
        let header = face.tables().hhea;
        let whole = header.ascender as i32 - header.descender as i32 + header.line_gap as i32;
        let gap = (whole - ascent as i32 - descent as i32).max(0);
        (ascent, descent, gap as i16)
    }
}

/// From here on a font is considered bold.
pub const fn is_bold_weight(weight: u32) -> bool {
    weight >= 600
}

/// Groups them by their family name, in the order they arrive. After the existing ones come the
/// italics and bolds that have to be simulated.
pub fn families(fonts: &[&'static Font]) -> Vec<Family> {
    let mut families: Vec<Family> = Vec::new();
    for &font in fonts {
        match families.iter_mut().find(|f| f.name == font.family) {
            Some(family) => family.fonts.push(font),
            None => families.push(Family {
                name: font.family.clone(),
                fonts: alloc::vec![font],
            }),
        }
    }
    for family in &mut families {
        family.fonts.sort_by_key(|font| font.look.weight);
        let real = family.fonts.clone();
        let has_italic = |weight: u32| {
            let is_it = |font: &&Font| font.look.weight == weight && font.look.is_italic;
            real.iter().any(is_it)
        };
        let lone = real
            .iter()
            .filter(|font| !font.look.is_italic && !has_italic(font.look.weight));
        family
            .fonts
            .extend(lone.map(|font| font.alike([false, true])));
        if real.iter().any(|font| is_bold_weight(font.look.weight)) {
            continue;
        }
        // Very thin and nearly bold ones are not thickened.
        const MEDIUM: u32 = 400;
        let nearest = |is_italic: bool| {
            let own = real.iter().filter(|font| font.look.is_italic == is_italic);
            let nearest = own.min_by_key(|font| font.look.weight.abs_diff(MEDIUM));
            nearest.filter(|font| (350..=550).contains(&font.look.weight))
        };
        let bolds = match (nearest(false), nearest(true)) {
            (Some(font), _) => [false, true]
                .map(|is_oblique| font.alike([true, is_oblique]))
                .to_vec(),
            (None, Some(font)) => alloc::vec![font.alike([true, false])],
            _ => continue,
        };
        family.fonts.extend(bolds);
    }
    families
}

/// Puts the ones most similar to the requested one first.
pub fn sort(fonts: &mut [&'static Font], [weight, width]: [u32; 2], is_italic: bool) {
    fonts.sort_by_key(|font| {
        (
            font.look.is_italic != is_italic,
            font.look.width.abs_diff(width),
            font.look.weight.abs_diff(weight),
            core::cmp::Reverse(font.look.weight),
            font.is_bold_simulated,
        )
    });
}

/// Of those fonts, the ones of a family, with the one most similar to the requested one first.
/// Whatever each one lacks is simulated.
pub fn matching(
    fonts: &[&'static Font],
    family: &str,
    [weight, width]: [u32; 2],
    is_italic: bool,
) -> Vec<&'static Font> {
    let mut found: Vec<_> = fonts
        .iter()
        .filter(|font| font.is_of(family))
        .map(|font| font.alike([is_bold_weight(weight), is_italic]))
        .collect();
    sort(&mut found, [weight, width], is_italic);
    found
}

/// Those in `C:\Windows\Fonts`, which are read the first time they are needed.
pub fn system() -> &'static [&'static Font] {
    /// Each font, except the last one, has two names: the usual one in Windows, which is the one
    /// programs ask for, and that of the file it is drawn with.
    const FAMILIES: [(&[&str], &[&str]); 6] = [
        (&["Segoe UI", "Selawik"], &["selawk.ttf", "selawkb.ttf"]),
        (
            &["Courier New", "Cousine"],
            &["Cousine-Regular.ttf", "Cousine-Bold.ttf"],
        ),
        (
            &["Arial", "Arimo"],
            &["arial.ttf", "ariali.ttf", "arialbd.ttf", "arialbi.ttf"],
        ),
        (
            &["Times New Roman", "Tinos"],
            &["times.ttf", "timesi.ttf", "timesbd.ttf", "timesbi.ttf"],
        ),
        (
            &["Segoe UI Symbol", "Noto Sans Symbols 2"],
            &["NotoSansSymbols2-Regular.ttf"],
        ),
        (&["Noto Sans Symbols"], &["NotoSansSymbols[wght].ttf"]),
    ];
    static LOADED: Lock<Option<&'static [&'static Font]>> = Lock::new(None);
    let mut loaded = LOADED.lock();
    if let Some(fonts) = *loaded {
        return fonts;
    }
    let mut fonts = Vec::new();
    for (names, files) in FAMILIES {
        let files = files.iter().filter_map(|name| {
            let path = ["C:\\Windows\\Fonts\\", name].concat();
            File::open(&path).ok()
        });
        let files: Vec<_> = files.collect();
        for name in names {
            let own = |file: &&'static File| Font::one(file, 0, [false; 2], Alias::Renamed(name));
            fonts.extend(files.iter().filter_map(own));
        }
    }
    // The rest say their name.
    for path in folder::others(&folder::SYMBOLS) {
        let path = String::from_utf16_lossy(path.strip_suffix(&[0]).unwrap_or(&path));
        let Some(file) = File::map(&path) else {
            continue;
        };
        for font in Font::all(file) {
            fonts.push(font);
            let substitute = SUBSTITUTES.iter().find(|one| one.own == font.family);
            fonts.extend(substitute.and_then(|one| {
                Font::one(file, font.index, [false; 2], Alias::Renamed(one.windows))
            }));
        }
    }
    let fonts: &'static [&'static Font] = Box::leak(fonts.into_boxed_slice());
    *loaded = Some(fonts);
    fonts
}
