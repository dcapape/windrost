//! A font of a file: what it says about itself, which characters it has, and how to draw with it.

use harfrust::{FontRef, ShaperData, UnicodeBuffer};
use ordenes::language::is_english;
use std::cell::OnceCell;
use tiny_skia::PathBuilder;
use ttf_parser::{Face, GlyphId, OutlineBuilder, name_id};

/// From the arrows on, there are hardly any letters of an alphabet.
pub const FIRST_DRAWING: u32 = 0x2190;

pub struct Font {
    /// The whole path of its file.
    pub path: String,
    pub data: &'static [u8],
    face: Face<'static>,
    shaper: OnceCell<Option<(FontRef<'static>, ShaperData)>>,
    index: u32,
    pub family: String,
    pub style: String,
    pub weight: u16,
    pub is_italic: bool,
    characters: OnceCell<Vec<Character>>,
}

#[derive(Clone, Copy)]
pub struct Character {
    pub code: u32,
    pub glyph: u16,
}

/// A glyph in its place, in the units of the font.
struct Placed {
    glyph: u16,
    x: i32,
    y: i32,
}

/// A piece of text ready to be drawn.
pub struct Run {
    glyphs: Vec<Placed>,
    width: i32,
    units: f32,
}

impl Run {
    /// With letters of `size` pixels.
    pub fn width(&self, size: f32) -> f32 {
        self.width as f32 * size / self.units
    }
}

/// Copies the outline of a glyph to a path of the drawing.
struct Outline<'a> {
    path: &'a mut PathBuilder,
    x: f32,
    y: f32,
    scale: f32,
}

impl Outline<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, self.y - y * self.scale)
    }
}

impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.path.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.at(x1, y1), self.at(x, y));
        self.path.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (x1, y1) = self.at(x1, y1);
        let ((x2, y2), (x, y)) = (self.at(x2, y2), self.at(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

/// All the fonts of a file, which are several in a `.ttc`.
pub fn of_file(path: &str, data: &'static [u8]) -> Vec<Font> {
    let count = ttf_parser::fonts_in_collection(data).unwrap_or(1).min(64);
    let fonts = (0..count).filter_map(|index| Font::parse(path, data, index));
    fonts.collect()
}

impl Font {
    fn parse(path: &str, data: &'static [u8], index: u32) -> Option<Self> {
        let face = Face::parse(data, index).ok()?;
        let named = |id| text_of(&face, id, false);
        let file = path.rsplit('\\').next().unwrap_or(path);
        let family = named(name_id::TYPOGRAPHIC_FAMILY).or_else(|| named(name_id::FAMILY));
        let style = named(name_id::TYPOGRAPHIC_SUBFAMILY).or_else(|| named(name_id::SUBFAMILY));
        Some(Self {
            path: path.into(),
            data,
            index,
            family: family.unwrap_or_else(|| file.into()),
            style: style.unwrap_or_else(|| "Regular".into()),
            weight: face.weight().to_number(),
            is_italic: face.is_italic(),
            face,
            shaper: OnceCell::new(),
            characters: OnceCell::new(),
        })
    }

    pub fn file(&self) -> &str {
        self.path.rsplit('\\').next().unwrap_or(&self.path)
    }

    /// What its file says about it, if it says so.
    pub fn text(&self, id: u16) -> Option<String> {
        text_of(&self.face, id, !is_english())
    }

    pub fn face(&self) -> &Face<'static> {
        &self.face
    }

    /// Those it has, in order.
    pub fn characters(&self) -> &[Character] {
        self.characters.get_or_init(|| {
            let mut all = Vec::new();
            let tables = self.face.tables().cmap.into_iter();
            let tables: Vec<_> = tables.flat_map(|table| table.subtables).collect();
            // The old symbol ones do not say which character each one is.
            let has_unicode = tables.iter().any(|table| table.is_unicode());
            for table in tables {
                if table.is_unicode() != has_unicode {
                    continue;
                }
                table.codepoints(|code| {
                    let glyph = table.glyph_index(code).filter(|glyph| glyph.0 != 0);
                    let is_control = code < 0x20 || (0x7F..0xA0).contains(&code);
                    if let (Some(glyph), false) = (glyph, is_control) {
                        let glyph = glyph.0;
                        all.push(Character { code, glyph });
                    }
                });
            }
            all.sort_by_key(|one| one.code);
            all.dedup_by_key(|one| one.code);
            all
        })
    }

    pub fn covers(&self, text: &str) -> bool {
        let mut letters = text.chars().filter(|letter| !letter.is_whitespace());
        letters.all(|letter| self.face.glyph_index(letter).is_some())
    }

    /// Whether it is made of drawings, even if it also has letters to go with them.
    pub fn is_symbols(&self) -> bool {
        let all = self.characters();
        let drawings = all.iter().filter(|one| one.code >= FIRST_DRAWING).count();
        2 * drawings > all.len() || !self.covers("aeo") && !self.covers("AEO")
    }

    /// Its glyphs for a text, with the ligatures and the spacing that the font asks for.
    pub fn shape(&self, text: &str) -> Run {
        let units = self.face.units_per_em() as f32;
        let empty = Run {
            glyphs: Vec::new(),
            width: 0,
            units,
        };
        let shaper = self.shaper.get_or_init(|| {
            let font = FontRef::from_index(self.data, self.index).ok()?;
            let data = ShaperData::new(&font);
            Some((font, data))
        });
        let Some((font, data)) = shaper else {
            return empty;
        };
        let mut buffer = UnicodeBuffer::new();
        buffer.push_str(text);
        buffer.guess_segment_properties();
        let shaped = data.shaper(font).build().shape(buffer, &[]);
        let (mut glyphs, mut x) = (Vec::new(), 0);
        for (glyph, at) in shaped.glyph_infos().iter().zip(shaped.glyph_positions()) {
            glyphs.push(Placed {
                glyph: glyph.glyph_id as u16,
                x: x + at.x_offset,
                y: at.y_offset,
            });
            x += at.x_advance;
        }
        Run {
            glyphs,
            width: x,
            units,
        }
    }

    /// A single glyph, centred on its width.
    pub fn alone(&self, glyph: u16) -> Run {
        let width = self.face.glyph_hor_advance(GlyphId(glyph)).unwrap_or(0);
        Run {
            glyphs: vec![Placed { glyph, x: 0, y: 0 }],
            width: width.into(),
            units: self.face.units_per_em().into(),
        }
    }

    /// Adds to a path what there is of the text up to `right`. `y` is where the letters stand.
    pub fn outline(
        &self,
        run: &Run,
        path: &mut PathBuilder,
        (x, y): (f32, f32),
        size: f32,
        right: f32,
    ) {
        let scale = size / run.units;
        for placed in &run.glyphs {
            let x = x + placed.x as f32 * scale;
            if x > right {
                break;
            }
            let y = y - placed.y as f32 * scale;
            let mut outline = Outline { path, x, y, scale };
            self.face.outline_glyph(GlyphId(placed.glyph), &mut outline);
        }
    }

    /// How far its lines go above and below where the letters stand, with letters of one pixel.
    pub fn line(&self) -> (f32, f32) {
        let units = self.face.units_per_em() as f32;
        let (up, down) = match self.face.tables().os2 {
            Some(table) => (table.windows_ascender(), -table.windows_descender()),
            None => (self.face.ascender(), -self.face.descender()),
        };
        // Some say absurd things.
        let within = |value: i16| (value as f32 / units).clamp(0.0, 3.0);
        (within(up).max(0.5), within(down))
    }
}

/// In the language of the user, if it is there and it is wanted, and otherwise in English.
fn text_of(face: &Face, id: u16, in_spanish: bool) -> Option<String> {
    const ENGLISH: u16 = 0x09;
    const SPANISH: u16 = 0x0A;
    let names = face.names().into_iter().filter(|name| name.name_id == id);
    let read = |name: ttf_parser::name::Name| {
        // Those of the old Mac OS are in its own code page, of which only this part is known.
        let text = name.to_string().or_else(|| {
            let plain = name.name.is_ascii().then_some(name.name)?;
            String::from_utf8(plain.to_vec()).ok()
        })?;
        let text = text.trim().to_owned();
        (!text.is_empty()).then_some(text)
    };
    let worth = |name: &ttf_parser::name::Name| {
        let is_windows = name.platform_id == ttf_parser::PlatformId::Windows;
        match name.language_id & 0x3FF {
            _ if !is_windows => 2,
            SPANISH if in_spanish => 0,
            ENGLISH => 1,
            _ => 3,
        }
    };
    let mut names: Vec<_> = names.collect();
    names.sort_by_key(worth);
    names.into_iter().find_map(read)
}
