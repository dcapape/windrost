//! The fonts from the files in `C:\Windows\Fonts`. Letters that are in none of them are drawn by
//! enlarging the console ones (`comun::font`).

use crate::folder::{self, SUBSTITUTES, Substitute};
use crate::matrix::Spot;
use crate::path::Path;
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::font::glyph;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use ttf_parser::{Face as Parsed, GlyphId, PlatformId};

/// A file, with the measurements that `fontdue` does not give, in font units.
#[derive(Clone, Copy)]
pub struct Face {
    file: &'static str,
    /// Units of the font size.
    pub units: i32,
    /// How far a line goes above and below the baseline of the letters.
    pub ascent: i32,
    pub descent: i32,
    pub average: i32,
    pub widest: i32,
}

/// Units of the font size in all of them.
pub const UNITS: i32 = 2048;
/// The fixed-width ones go after, and each bold one after its regular one. The icon font is just
/// one.
const FIXED: usize = 2;
const BOLD: usize = 1;
const ICONS: usize = 4;
/// The symbols (★, ✓, ⚙…), which are only used for what the others do not have.
const SYMBOLS: [usize; 2] = [5, 6];
/// Those that have an italic file: the regular one, its bold, its italic and its bold italic.
const ARIAL: usize = 7;
const TIMES: usize = 11;
const ITALIC: usize = 2;
const COUNT: usize = 15;
/// It is made by `gestor` and `xtask`: see `usuario/gestor/src/icons.rs`.
const ICONS_FILE: &str = "iconos.ttf";

static FACES: [Face; COUNT] = [
    Face::selawik("selawk.ttf", 1103, 2478),
    Face::selawik("selawkb.ttf", 1208, 2573),
    Face::cousine("Cousine-Regular.ttf"),
    Face::cousine("Cousine-Bold.ttf"),
    Face {
        file: ICONS_FILE,
        units: UNITS,
        ascent: UNITS,
        descent: 0,
        average: UNITS,
        widest: UNITS,
    },
    Face::symbols("NotoSansSymbols2-Regular.ttf"),
    Face::symbols("NotoSansSymbols[wght].ttf"),
    Face::arial("arial.ttf", 904),
    Face::arial("arialbd.ttf", 980),
    Face::arial("ariali.ttf", 904),
    Face::arial("arialbi.ttf", 980),
    Face::times("times.ttf", 822),
    Face::times("timesbd.ttf", 874),
    Face::times("timesi.ttf", 824),
    Face::times("timesbi.ttf", 844),
];

impl Face {
    const fn selawik(file: &'static str, average: i32, widest: i32) -> Self {
        Self {
            file,
            units: UNITS,
            ascent: 2210,
            descent: 514,
            average,
            widest,
        }
    }

    const fn cousine(file: &'static str) -> Self {
        Self {
            file,
            units: UNITS,
            ascent: 1705,
            descent: 615,
            average: 1229,
            widest: 1229,
        }
    }

    /// The file states more height, for its accents, and an average of all its alphabets. These are
    /// those of Arial: the average is that of the lowercase letters, by how often they are used.
    const fn arial(file: &'static str, average: i32) -> Self {
        Self {
            file,
            units: UNITS,
            ascent: 1854,
            descent: 434,
            average,
            widest: 5810,
        }
    }

    const fn times(file: &'static str, average: i32) -> Self {
        Self {
            ascent: 1825,
            descent: 443,
            ..Self::arial(file, average)
        }
    }

    /// With the lines of the font of Windows it is given for.
    fn standing_for(self, substitute: &Substitute) -> Self {
        match substitute.line {
            Some((ascent, descent)) => Self {
                ascent: ascent * self.units / UNITS,
                descent: descent * self.units / UNITS,
                ..self
            },
            None => self,
        }
    }

    /// They go in lines of another font, so their measurements are not used.
    const fn symbols(file: &'static str) -> Self {
        Self::selawik(file, 0, 0)
    }
}

/// A font brought by the program.
struct Added {
    face: Face,
    file: &'static File,
    /// In lowercase.
    name: Vec<u16>,
    bold: bool,
    italic: bool,
    /// What it is removed with: the same for all those of a file.
    owner: usize,
    /// Removed: it is no longer chosen, but the texts that use it are still valid.
    removed: bool,
}

static ADDED: Lock<Vec<Added>> = Lock::new(Vec::new());

/// What a file says of one of its fonts.
struct Told {
    face: Face,
    /// As it is written.
    name: Vec<u16>,
    bold: bool,
    italic: bool,
}

fn told(parsed: &Parsed) -> Option<Told> {
    let name = name_of(parsed, ttf_parser::name_id::FAMILY)?;
    // The measurements Windows places lines with.
    let (ascent, descent) = match parsed.tables().os2 {
        Some(table) => (
            table.windows_ascender() as i32,
            // `ttf-parser` gives it downwards.
            -(table.windows_descender() as i32),
        ),
        None => (parsed.ascender() as i32, -(parsed.descender() as i32)),
    };
    let widest = parsed.global_bounding_box();
    let advance = parsed
        .glyph_index('x')
        .and_then(|glyph| parsed.glyph_hor_advance(glyph));
    let units = parsed.units_per_em() as i32;
    Some(Told {
        face: Face {
            file: "",
            units,
            ascent: ascent.max(1),
            descent: descent.max(0),
            average: advance.map_or(units / 2, i32::from),
            widest: (widest.x_max - widest.x_min) as i32,
        },
        name,
        bold: parsed.weight().to_number() >= 600,
        italic: parsed.is_italic(),
    })
}

/// The fonts of a file already in memory. Returns how many there are.
pub fn install(data: Vec<u8>, owner: usize) -> usize {
    let data: &'static [u8] = Vec::leak(data);
    let mut added = 0;
    for index in 0..count_in(data) {
        let Some(file) = File::parse(data, index) else {
            continue;
        };
        let Some(told) = told(&file.parsed) else {
            continue;
        };
        let one = Added {
            face: told.face,
            file,
            name: crate::fonts::lower(&told.name),
            bold: told.bold,
            italic: told.italic,
            owner,
            removed: false,
        };
        ADDED.lock().push(one);
        added += 1;
    }
    added
}

fn count_in(data: &[u8]) -> u32 {
    ttf_parser::fonts_in_collection(data).unwrap_or(1).min(64)
}

/// A font of `C:\Windows\Fonts` that is not in `FACES`. Of its file, only what it says about itself is
/// read until something is written with it.
struct Other {
    face: Face,
    data: &'static [u8],
    index: u32,
    /// As it is written, and cut to what fits in a `LOGFONT`.
    name: Vec<u16>,
    bold: bool,
    italic: bool,
    fixed: bool,
    state: State,
}

/// Where their numbers start, after any that the program may add.
const OTHERS: usize = 1 << 24;

/// They are looked for the first time a program asks for one, or for the list.
fn with_others<T>(look: impl FnOnce(&mut Vec<Other>) -> T) -> T {
    static FOUND: Lock<Option<Vec<Other>>> = Lock::new(None);
    look(FOUND.lock().get_or_insert_with(find_others))
}

fn find_others() -> Vec<Other> {
    let mut others = Vec::new();
    for data in folder::others(&[])
        .iter()
        .filter_map(|path| folder::map(path))
    {
        for index in 0..count_in(data) {
            let parsed = Parsed::parse(data, index).ok();
            let Some(parsed) = parsed else {
                continue;
            };
            let Some(told) = told(&parsed) else {
                continue;
            };
            let mut name = told.name;
            name.truncate(LONGEST_NAME);
            others.push(Other {
                face: told.face,
                data,
                index,
                name,
                bold: told.bold,
                italic: told.italic,
                fixed: parsed.is_monospaced(),
                state: State::Pending,
            });
        }
    }
    others
}

/// What fits in a `LOGFONT`, without its null.
const LONGEST_NAME: usize = 31;

/// The families of those fonts, with the names of Windows that some of them are also given for.
pub fn other_families() -> Vec<String> {
    let mut families: Vec<String> = Vec::new();
    with_others(|others| {
        for other in others.iter() {
            let name = String::from_utf16_lossy(&other.name);
            if families.contains(&name) {
                continue;
            }
            let substitute = SUBSTITUTES.iter().find(|one| one.own == name);
            families.extend(substitute.map(|one| one.windows.into()));
            families.push(name);
        }
    });
    families
}

/// One of the names a font carries.
pub fn name_of(face: &Parsed, which: u16) -> Option<Vec<u16>> {
    let names = face
        .names()
        .into_iter()
        .filter(|name| name.name_id == which);
    let unicode = names.filter(|name| name.is_unicode());
    let mut best: Option<Vec<u16>> = None;
    for name in unicode {
        let units = name.name.as_chunks::<2>().0.iter();
        let text = units
            .map(|pair| u16::from_be_bytes([pair[0], pair[1]]))
            .collect();
        // Preferably the United States English one.
        if name.language_id == 0x409 {
            return Some(text);
        }
        best.get_or_insert(text);
    }
    best
}

/// Removes those of a file. Returns how many there were.
pub fn uninstall(owner: usize) -> usize {
    let mut added = ADDED.lock();
    let theirs = added
        .iter_mut()
        .filter(|added| added.owner == owner && !added.removed);
    theirs.map(|added| added.removed = true).count()
}

/// A new identifier for `install`.
pub fn new_owner() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(1);
    NEXT.fetch_add(1, Relaxed)
}

/// The ones brought by the program: their name, whether they are bold and whether they are italic.
pub fn installed() -> Vec<(Vec<u16>, bool, bool)> {
    let added = ADDED.lock();
    let valid = added.iter().filter(|added| !added.removed);
    valid
        .map(|added| {
            let name = name_of(&added.file.parsed, ttf_parser::name_id::FAMILY);
            (name.unwrap_or_default(), added.bold, added.italic)
        })
        .collect()
}

/// A font file.
pub struct File {
    pub data: &'static [u8],
    font: fontdue::Font,
    pub parsed: Parsed<'static>,
}

impl File {
    fn parse(data: &'static [u8], index: u32) -> Option<&'static Self> {
        let settings = fontdue::FontSettings {
            collection_index: index,
            // They only serve to join several letters into one.
            load_substitutions: false,
            ..Default::default()
        };
        let font = fontdue::Font::from_bytes(data, settings).ok()?;
        let parsed = Parsed::parse(data, index).ok()?;
        Some(Box::leak(Box::new(Self { data, font, parsed })))
    }

    /// The glyph number of a letter. If the font has no no-break space, that of the space.
    fn glyph(&self, c: char) -> Option<u16> {
        let own = self.glyph_exact(c);
        own.or_else(|| match c {
            '\u{A0}' => self.glyph_exact(' '),
            _ => None,
        })
    }

    /// `fontdue` is not asked, because it mixes all the `cmap` subtables: in the Mac one, 0xA0 is
    /// `†` and 0xAA is `™`.
    fn glyph_exact(&self, c: char) -> Option<u16> {
        /// Where the fonts of symbols have their 256 letters.
        const SYMBOLS: u32 = 0xF000;
        let tables = self.parsed.tables().cmap?.subtables;
        let code = c as u32;
        let unicode = tables.into_iter().filter(|table| table.is_unicode());
        let unicode = unicode.map(|table| (table, code));
        let others = tables.into_iter().filter(|table| !table.is_unicode());
        let others = others.flat_map(|table| {
            let is_symbol = table.platform_id == PlatformId::Windows && table.encoding_id == 0;
            // English is the same in all of them.
            let same = (is_symbol || c.is_ascii()).then_some((table, code));
            let moved = (is_symbol && code <= 0xFF).then_some((table, SYMBOLS + code));
            [same, moved].into_iter().flatten()
        });
        let mut found = unicode
            .chain(others)
            .filter_map(|(table, code)| table.glyph_index(code));
        found.find(|glyph| glyph.0 != 0).map(|glyph| glyph.0)
    }
}

/// What is drawn: a letter, or the number of its glyph in the font.
#[derive(Clone, Copy, PartialEq)]
pub enum Glyph {
    Letter(char),
    Index(u16),
}

/// A drawn letter, placed relative to the pen and to the baseline.
pub struct Shape {
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    /// How much of each pixel it covers, from 0 to 255.
    pub pixels: Vec<u8>,
}

/// How far an italic shifts per pixel of height, in 256ths: about twelve degrees.
const SLOPE: i32 = 54;

/// Collects the outline of a letter.
struct Outline {
    path: Path,
    scale: f64,
    slant: f64,
    last: Spot,
}

impl Outline {
    fn place(&mut self, x: f32, y: f32) -> Spot {
        let (x, y) = (x as f64, y as f64);
        self.last = ((x + y * self.slant) * self.scale, -y * self.scale);
        self.last
    }
}

impl ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let at = self.place(x, y);
        self.path.start(at);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.place(x, y);
        self.path.line(to);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let from = self.last;
        let middle = self.place(x1, y1);
        let to = self.place(x, y);
        // The same curve, as a cubic.
        let towards = |end: Spot| {
            (
                end.0 + (middle.0 - end.0) * 2.0 / 3.0,
                end.1 + (middle.1 - end.1) * 2.0 / 3.0,
            )
        };
        self.path.curve([towards(from), towards(to), to]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let points = [self.place(x1, y1), self.place(x2, y2), self.place(x, y)];
        self.path.curve(points);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

impl Shape {
    /// Slanted: there are no italic fonts, so each row is shifted according to how high it is. The
    /// space it takes up in the line is the same.
    pub fn slanted(self) -> Self {
        if self.width == 0 || self.height == 0 {
            return self;
        }
        let shift = |row: i32| -(self.top + row) * SLOPE;
        let first = shift(self.height - 1).div_euclid(256);
        let last = shift(0).div_euclid(256) + 1;
        let width = self.width + last - first;
        let mut pixels = alloc::vec![0; (width * self.height) as usize];
        for row in 0..self.height {
            let whole = shift(row).div_euclid(256) - first;
            // Between two pixels, it is shared out.
            let part = shift(row).rem_euclid(256) as u32;
            for column in 0..self.width {
                let covered = self.pixels[(row * self.width + column) as usize] as u32;
                let at = (row * width + column + whole) as usize;
                pixels[at] += (covered * (256 - part) / 256) as u8;
                pixels[at + 1] += (covered * part / 256) as u8;
            }
        }
        Self {
            left: self.left + first,
            width,
            pixels,
            ..self
        }
    }
}

/// One of the fonts, except the symbol ones, at a given size.
#[derive(Clone, Copy)]
pub struct Sized {
    /// Our own, after them those of the program and, from `OTHERS`, the rest of the system.
    index: usize,
    face: Face,
    bold: bool,
    /// The font size in pixels.
    pub size: i32,
}

impl Sized {
    /// With a negative `height`, the size of the font; positive, that of the line.
    pub fn new(fixed: bool, bold: bool, height: i32) -> Self {
        Self::of(fixed as usize * FIXED + bold as usize * BOLD, height)
    }

    /// The icon one.
    pub fn icons(height: i32) -> Self {
        Self::of(ICONS, height)
    }

    /// The one brought by the program with that name, in lowercase. It also says whether it is
    /// already italic.
    pub fn added(name: &[u16], bold: bool, italic: bool, height: i32) -> Option<(Self, bool)> {
        let added = ADDED.lock();
        let named = added.iter().enumerate();
        let named = named.filter(|(_, added)| !added.removed && added.name == name);
        let (index, found) = named.min_by_key(|(_, added)| {
            2 * (added.bold != bold) as u8 + (added.italic != italic) as u8
        })?;
        let sized = Self::with(COUNT + index, found.face, found.bold, height);
        Some((sized, found.italic))
    }

    /// One of the rest of those in `C:\Windows\Fonts`, by its name in lowercase or by that of the
    /// one of Windows it is given for. It also says whether it is already italic.
    pub fn other(name: &[u16], bold: bool, italic: bool, height: i32) -> Option<(Self, bool)> {
        /// Everybody asks for these, and they are never there.
        const USUAL: [&str; 9] = [
            "",
            "courier new",
            "cousine",
            "ms shell dlg",
            "ms shell dlg 2",
            "segoe fluent icons",
            "segoe mdl2 assets",
            "segoe ui",
            "selawik",
        ];
        let is_it = |own: &str| own.encode_utf16().eq(name.iter().copied());
        if USUAL.into_iter().any(is_it) {
            return None;
        }
        let best = |others: &[Other], name: &[u16]| {
            let named = others.iter().enumerate();
            let named = named.filter(|(_, other)| crate::fonts::lower(&other.name) == name);
            let (index, found) = named.min_by_key(|(_, other)| {
                2 * (other.bold != bold) as u8 + (other.italic != italic) as u8
            })?;
            Some((index, found.face, found.bold, found.italic))
        };
        let (index, face, bold, italic) = with_others(|others| {
            // The real one goes first, if the user has it.
            best(others, name).or_else(|| {
                let lower =
                    |name: &str| crate::fonts::lower(&name.encode_utf16().collect::<Vec<_>>());
                let one = SUBSTITUTES.iter().find(|one| lower(one.windows) == name)?;
                let (index, face, bold, italic) = best(others, &lower(one.own))?;
                Some((index, face.standing_for(one), bold, italic))
            })
        })?;
        Some((Self::with(OTHERS + index, face, bold, height), italic))
    }

    /// Arial or Times New Roman, by their name in lowercase. It also says whether it is already
    /// italic.
    pub fn named(name: &[u16], bold: bool, italic: bool, height: i32) -> Option<(Self, bool)> {
        const NAMES: [(&str, usize); 4] = [
            ("arial", ARIAL),
            ("arimo", ARIAL),
            ("times new roman", TIMES),
            ("tinos", TIMES),
        ];
        let is_it = |(own, _): &&(&str, usize)| own.encode_utf16().eq(name.iter().copied());
        let (_, first) = NAMES.iter().find(is_it)?;
        let index = first + bold as usize * BOLD + italic as usize * ITALIC;
        Some((Self::of(index, height), italic))
    }

    fn of(index: usize, height: i32) -> Self {
        let bold = match index {
            ..ICONS => index & BOLD != 0,
            ARIAL.. => (index - ARIAL) & BOLD != 0,
            _ => false,
        };
        Self::with(index, FACES[index], bold, height)
    }

    fn with(index: usize, face: Face, bold: bool, height: i32) -> Self {
        let Face {
            ascent,
            descent,
            units,
            ..
        } = face;
        let size = match height {
            0 => 16,
            1.. => (height as i64 * units as i64 / (ascent + descent) as i64) as i32,
            _ => height.saturating_neg(),
        };
        Self {
            index,
            face,
            bold,
            size: size.clamp(1, 30_000),
        }
    }

    pub fn face(&self) -> &Face {
        &self.face
    }

    /// The file they come from.
    pub fn file(&self) -> Option<&'static File> {
        load(self.index)
    }

    pub fn is_fixed(&self) -> bool {
        match self.index {
            ..COUNT => (FIXED..ICONS).contains(&self.index),
            OTHERS.. => with_others(|others| others[self.index - OTHERS].fixed),
            _ => self.file().is_some_and(|file| file.parsed.is_monospaced()),
        }
    }

    pub fn is_bold(&self) -> bool {
        self.bold
    }

    /// From font units to pixels.
    pub fn scaled(&self, units: i32) -> i32 {
        let whole = self.face.units as i64;
        (units as i64 * self.size as i64 + whole / 2).div_euclid(whole) as i32
    }

    pub fn height(&self) -> i32 {
        let whole = (self.face.ascent + self.face.descent) as i64;
        ((whole * self.size as i64 / self.face.units as i64) as i32).max(1)
    }

    pub fn ascent(&self) -> i32 {
        let below = self.face.descent as i64 * self.size as i64 / self.face.units as i64;
        self.height() - below as i32
    }

    /// Where a letter is or, if it is missing, the one most like it.
    fn find(&self, glyph: Glyph) -> Option<(&'static File, u16)> {
        let c = match glyph {
            Glyph::Letter(c) => c,
            Glyph::Index(index) => {
                let file = self.file()?;
                return (index < file.parsed.number_of_glyphs()).then_some((file, index));
            }
        };
        // Boxes and blocks have to touch their neighbors: those are drawn by `comun::font`.
        if matches!(c, '\u{2500}'..='\u{259F}') {
            return None;
        }
        self.find_own(c)
            .or_else(|| self.find_exact(c))
            .or_else(|| self.find_exact(similar(c)?))
            .or_else(|| find_symbol(c))
    }

    /// In the font. The one of the windows has no `ª` or `º`, and those of the fixed-width one are too
    /// wide for its text.
    fn find_own(&self, c: char) -> Option<(&'static File, u16)> {
        find_in([self.index], c).or_else(|| match c {
            'ª' | 'º' => find_in([ARIAL + self.bold as usize], c),
            _ => None,
        })
    }

    /// In the font or, if it does not have it, in the fixed-width one.
    fn find_exact(&self, c: char) -> Option<(&'static File, u16)> {
        let others = match self.index {
            ICONS => [FIXED, FIXED],
            ..ICONS => [self.index | FIXED; 2],
            _ => [self.bold as usize, FIXED | self.bold as usize],
        };
        find_in(core::iter::once(self.index).chain(others), c)
    }

    /// The glyph number of a letter in its own font.
    pub fn glyph_of(&self, c: char) -> Option<u16> {
        self.file()?.glyph(c)
    }

    /// The outline of a letter, in pixels from the pen and with the vertical axis pointing down.
    pub fn outline(&self, glyph: Glyph, slanted: bool) -> Path {
        let mut path = Outline {
            path: Path::default(),
            scale: self.size as f64 / self.face.units as f64,
            // The same as `Shape::slanted`.
            slant: if slanted { SLOPE as f64 / 256.0 } else { 0.0 },
            last: (0.0, 0.0),
        };
        if let Some((file, index)) = self.find(glyph) {
            path.scale = self.size as f64 / file.parsed.units_per_em() as f64;
            file.parsed.outline_glyph(GlyphId(index), &mut path);
            return path.path;
        }
        // One of the console ones: a square for each dot.
        let Glyph::Letter(c) = glyph else {
            return path.path;
        };
        let (width, height) = (self.advance(glyph) as f64 / 8.0, self.height() as f64 / 8.0);
        for (row, bits) in comun::font::glyph(c).into_iter().enumerate() {
            for column in (0..8).filter(|column| bits >> column & 1 != 0) {
                let (x, y) = (
                    column as f64 * width,
                    row as f64 * height - self.ascent() as f64,
                );
                let corners = [
                    (x, y),
                    (x + width, y),
                    (x + width, y + height),
                    (x, y + height),
                ];
                path.path.add(Path::lines(corners, true));
            }
        }
        path.path
    }

    pub fn advance(&self, glyph: Glyph) -> i32 {
        const ZERO: Glyph = Glyph::Letter('0');
        match self.find(glyph) {
            Some((file, index)) => {
                let metrics = file.font.metrics_indexed(index, self.size as f32);
                (metrics.advance_width + 0.5) as i32
            }
            None if self.is_fixed() && glyph != ZERO => self.advance(ZERO),
            None => (self.height() / 2).max(1),
        }
    }

    /// The advance, unrounded.
    pub fn exact_advance(&self, glyph: Glyph) -> f32 {
        match self.find(glyph) {
            Some((file, index)) => {
                file.font
                    .metrics_indexed(index, self.size as f32)
                    .advance_width
            }
            None => self.advance(glyph) as f32,
        }
    }

    /// The rectangle the drawing takes up: left, top, width and height, from the pen.
    pub fn cell(&self, glyph: Glyph) -> [i32; 4] {
        match self.find(glyph) {
            Some((file, index)) => {
                let metrics = file.font.metrics_indexed(index, self.size as f32);
                let (width, height) = (metrics.width as i32, metrics.height as i32);
                [metrics.xmin, -metrics.ymin - height, width, height]
            }
            None => [0, -self.ascent(), self.advance(glyph), self.height()],
        }
    }

    pub fn shape(&self, letter: Glyph) -> Shape {
        /// Larger ones are drawn by their outline.
        const LARGEST: i32 = 2000;
        if let Some((file, index)) = self.find(letter) {
            let size = self.size.min(LARGEST) as f32;
            let (metrics, pixels) = file.font.rasterize_indexed(index, size);
            return Shape {
                left: metrics.xmin,
                top: -metrics.ymin - metrics.height as i32,
                width: metrics.width as i32,
                height: metrics.height as i32,
                pixels,
            };
        }
        let Glyph::Letter(c) = letter else {
            return Shape {
                left: 0,
                top: 0,
                width: 0,
                height: 0,
                pixels: Vec::new(),
            };
        };
        let (width, height) = (self.advance(letter), self.height());
        let rows = glyph(c);
        let mut pixels = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                // Looks at four points of each pixel.
                let covered = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(right, down)| {
                    let column = (x * 2 + right) * 8 / (width * 2);
                    let row = (y * 2 + down) * 8 / (height * 2);
                    (rows[row as usize] >> column & 1) as u32
                });
                pixels.push((covered.iter().sum::<u32>() * 255 / 4) as u8);
            }
        }
        Shape {
            left: 0,
            top: -self.ascent(),
            width,
            height,
            pixels,
        }
    }
}

fn find_in(faces: impl IntoIterator<Item = usize>, c: char) -> Option<(&'static File, u16)> {
    faces.into_iter().find_map(|face| {
        let file = load(face)?;
        Some((file, file.glyph(c)?))
    })
}

/// Only those that are symbols are looked up: loading their files takes memory, and they have no
/// letters from other alphabets.
fn find_symbol(c: char) -> Option<(&'static File, u16)> {
    match c {
        '\u{2000}'..='\u{2BFF}' | '\u{1F000}'..='\u{1FBFF}' => find_in(SYMBOLS, c),
        _ => None,
    }
}

/// Symbols that are drawn with another one from the usual fonts, which are already loaded.
fn similar(c: char) -> Option<char> {
    /// From the wide ones, used with Chinese characters, to the usual ones.
    const WIDE: u32 = 0xFEE0;
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - WIDE),
        // Aspas.
        '\u{2715}' | '\u{2716}' | '\u{2A2F}' => Some('×'),
        // The narrow ones and those where the line does not break, such as the French one between
        // the thousands.
        '\u{A0}' | '\u{2000}'..='\u{200A}' | '\u{202F}' | '\u{205F}' => Some(' '),
        _ => None,
    }
}

/// What is known about each file.
#[derive(Clone, Copy)]
enum State {
    Pending,
    Missing,
    Ready(&'static File),
}

impl State {
    /// The file, which is opened if nobody has done it yet.
    fn settle(&mut self, open: impl FnOnce() -> Option<&'static File>) -> Option<&'static File> {
        if let Self::Pending = self {
            *self = open().map_or(Self::Missing, Self::Ready);
        }
        match *self {
            Self::Ready(file) => Some(file),
            _ => None,
        }
    }
}

/// It is read the first time a program needs it, and is never released.
fn load(face: usize) -> Option<&'static File> {
    if face >= OTHERS {
        return with_others(|others| {
            let other = others.get_mut(face - OTHERS)?;
            other.state.settle(|| File::parse(other.data, other.index))
        });
    }
    if face >= COUNT {
        return Some(ADDED.lock().get(face - COUNT)?.file);
    }
    static LOADED: Lock<[State; COUNT]> = Lock::new([State::Pending; COUNT]);
    LOADED.lock()[face]
        .settle(|| read(FACES[face].file).and_then(|data| File::parse(Vec::leak(data), 0)))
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
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, length: u32, read: *mut u32, overlapped: u64) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

fn read(name: &str) -> Option<Vec<u8>> {
    // `gestor` may have put a newer version of the icon one.
    let newer = (name == ICONS_FILE).then(|| read_from("C:\\Program Files\\Gestor\\bin\\", name));
    newer
        .flatten()
        .or_else(|| read_from("C:\\Windows\\Fonts\\", name))
}

fn read_from(folder: &str, name: &str) -> Option<Vec<u8>> {
    let path: Vec<u16> = [folder, name, "\0"].concat().encode_utf16().collect();
    read_path(&path)
}

/// A whole file. The path ends in a zero.
pub fn read_path(path: &[u16]) -> Option<Vec<u8>> {
    const GENERIC_READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    // SAFETY: the path ends in a zero and `data` has the size requested to be read.
    unsafe {
        let file = CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            SHARE_READ,
            ptr::null(),
            OPEN_EXISTING,
            0,
            0,
        );
        if file == u64::MAX {
            return None;
        }
        let (mut size, mut done) = (0, 0);
        GetFileSizeEx(file, &mut size);
        let mut data = alloc::vec![0; size as usize];
        let result = ReadFile(file, data.as_mut_ptr(), size as u32, &mut done, 0);
        CloseHandle(file);
        (result != 0 && done as i64 == size).then_some(data)
    }
}
