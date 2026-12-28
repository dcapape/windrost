//! Which glyphs a text needs: splits it into runs with the same font, the same direction and the
//! same script, and into clusters of characters that cannot be separated.

use crate::fallback::Wanted;
use crate::fonts::{self, Font};
use crate::format::{self, Style};
use crate::object::method;
use crate::simple::Judge;
use crate::upright::{self, Follower, Turn};
use crate::{Reference, bold, collection, fallback};
use alloc::string::String;
use alloc::vec::Vec;
use core::ops::Range;
use core::ptr;
use harfrust::{Direction, Feature, Language, Script, Tag, UnicodeBuffer};
use unicode_script::UnicodeScript;

/// What a piece of the text looks like.
#[derive(Clone, PartialEq)]
pub struct Look {
    pub style: Style,
    pub locale: String,
    pub is_underlined: bool,
    pub is_struck: bool,
    /// What the program wants to get back when it is painted.
    pub effect: Reference,
    /// `IDWriteInlineObject` that takes the place of the text.
    pub object: Reference,
    pub is_kerned: bool,
    /// What is added before and after each letter, and the least it can take up.
    pub spacing: [f32; 3],
}

impl Look {
    pub fn new(style: Style, locale: String) -> Self {
        Self {
            style,
            locale,
            is_underlined: false,
            is_struck: false,
            effect: Reference(0),
            object: Reference(0),
            is_kerned: false,
            spacing: [0.0; 3],
        }
    }
}

/// What a character takes up.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Glyph,
    /// Reaches the next tab stop, with nothing drawn.
    Tab,
    /// Ends the line, taking up no space.
    Break,
    /// Takes up no space and is not visible.
    Hidden,
    /// The program paints it.
    Object,
}

pub struct Glyph {
    pub id: u16,
    pub advance: f32,
    /// How far it is from the pen, forwards and upwards.
    pub offset: [f32; 2],
}

/// Consecutive glyphs with the same look.
pub struct Run {
    pub font: &'static Font,
    pub size: f32,
    /// Number of its look: two pieces whose looks were given separately are not joined.
    pub look: usize,
    pub turn: Turn,
    pub kind: Kind,
    pub script: unicode_script::Script,
    pub glyphs: Vec<Glyph>,
    /// How far it goes above and below the baseline. In columns, from its middle.
    pub ascent: f32,
    pub descent: f32,
    /// How far below the baseline of the line the one of these glyphs goes.
    pub drop: f32,
}

/// `DWRITE_CLUSTER_METRICS`: what each cluster is.
pub const CAN_WRAP: u16 = 1;
pub const SPACE: u16 = 2;
pub const NEWLINE: u16 = 4;
pub const SOFT_HYPHEN: u16 = 8;
pub const BACKWARDS: u16 = 16;
/// Only used here: the character that separates what is kept when trimming.
pub const DELIMITER: u16 = 1 << 15;

/// Characters that always go together.
#[derive(Clone)]
pub struct Cluster {
    pub start: usize,
    pub length: usize,
    pub run: usize,
    /// Which glyphs are its own, out of those of its run.
    pub glyphs: Range<usize>,
    pub width: f32,
    pub flags: u16,
}

pub struct Shaped {
    pub runs: Vec<Run>,
    pub clusters: Vec<Cluster>,
}

/// What is kept so as not to round, or to do it like GDI: pixels per unit.
pub type Whole = Option<f32>;

pub fn whole(value: f32, density: Whole) -> f32 {
    match density {
        Some(density) => crate::raster::floor(value * density + 0.5) as f32 / density,
        None => value,
    }
}

pub fn kind(c: u32) -> Kind {
    match c {
        0x09 => Kind::Tab,
        0x0A..=0x0D | 0x85 | 0x2028 | 0x2029 => Kind::Break,
        0x00..=0x1F | 0x7F..=0x9F | 0xAD => Kind::Hidden,
        0x200B | 0x200E | 0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0xFEFF => Kind::Hidden,
        _ => Kind::Glyph,
    }
}

/// The font of that style, or the system one if there is none with that name.
pub unsafe fn chosen(style: &Style) -> Option<&'static Font> {
    let is_italic = style.style != 0;
    let fonts = unsafe { collection::fonts_of(*style.collection) };
    let first = |fonts, family: &str| {
        fonts::matching(fonts, family, [style.weight, style.stretch], is_italic)
            .first()
            .and_then(|font| font.now().ok())
    };
    first(fonts, &style.family).or_else(|| first(fonts::system(), "Segoe UI"))
}

/// The one that has that character: the chosen one, or the first of the fallback ones, with how
/// much it has to be enlarged to match.
unsafe fn with(look: &Look, own: &'static Font, others: u64, c: u32) -> (&'static Font, f32) {
    // The non-breaking space is drawn like the other one if the font does not have it.
    if own.glyph(c) != 0 || c == 0xA0 {
        return (own, 1.0);
    }
    let wanted = Wanted {
        family: &look.style.family,
        weight: [look.style.weight, look.style.stretch],
        is_italic: look.style.style != 0,
        locale: &look.locale,
    };
    let mut found = None;
    if others != 0 {
        found = unsafe { fallback::find(others, c, &wanted) };
    }
    if found.is_none() {
        let system = Reference(fallback::system());
        found = unsafe { fallback::find(*system, c, &wanted) };
    }
    found.map_or((own, 1.0), |found| (found.font, found.scale))
}

/// How far a font goes above and below the baseline.
pub fn reach(font: &Font, size: f32, density: Whole) -> (f32, f32) {
    let scale = size / font.units();
    let (ascent, descent, gap) = font.line();
    // The line gap goes above each line.
    let ascent = ascent as f32 + gap as f32;
    (
        whole(ascent * scale, density),
        whole(descent as f32 * scale, density),
    )
}

/// How far it goes up, how far down and where the baseline of the glyphs is. In columns, everything
/// is counted from the middle.
pub fn middle((ascent, descent): (f32, f32), is_vertical: bool) -> (f32, f32, f32) {
    match is_vertical {
        true => {
            let half = (ascent + descent) / 2.0;
            (half, half, half - descent)
        }
        false => (ascent, descent, 0.0),
    }
}

/// Which way it is written.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    Right,
    Left,
    /// With the letters upright.
    Down,
}

/// A placed glyph, in units of the file and in text order.
pub struct Shape {
    pub id: u16,
    /// Where its cluster starts.
    pub cluster: u32,
    pub advance: i32,
    pub offset: [i32; 2],
}

/// The glyphs of a text with a single script and a single direction.
pub fn shape(
    font: &'static Font,
    text: impl Iterator<Item = (char, u32)>,
    script: unicode_script::Script,
    way: Way,
    locale: &str,
    features: &[Feature],
) -> Vec<Shape> {
    let mut buffer = UnicodeBuffer::new();
    text.for_each(|(c, at)| buffer.add(c, at));
    buffer.set_direction(match way {
        Way::Right => Direction::LeftToRight,
        Way::Left => Direction::RightToLeft,
        Way::Down => Direction::TopToBottom,
    });
    let name: Option<[u8; 4]> = script.short_name().as_bytes().try_into().ok();
    let script = name.and_then(|name| Script::from_iso15924_tag(Tag::new(&name)));
    buffer.set_script(script.unwrap_or(harfrust::script::COMMON));
    if let Ok(language) = locale.parse::<Language>() {
        buffer.set_language(language);
    }
    let Some((face, data)) = font.shaper() else {
        return Vec::new();
    };
    let shaped = data.shaper(face).build().shape(buffer, features);
    // What is not visible is not emboldened.
    let growth = |glyph: u32, own: i32| match own != 0 && font.bounds(glyph as u16).is_some() {
        true => own + bold::growth(font) as i32,
        false => own,
    };
    let glyphs = shaped.glyph_infos().iter().zip(shaped.glyph_positions());
    if way == Way::Down {
        let glyphs = glyphs.map(|(info, position)| {
            let id = info.glyph_id as u16;
            let [height, origin] = font.heights(id);
            let grown = bold::growth(font) as i32;
            // Without vertical measurements there is no knowing where the shaper would put the
            // glyph.
            let (mut advance, offset) = match font.has_heights() {
                true => (
                    grown - position.y_advance,
                    [
                        grown - position.y_offset - origin,
                        position.x_offset + (font.advance(id) as i32 - grown).max(0) / 2,
                    ],
                ),
                false => (height, [0; 2]),
            };
            if font.bounds(id).is_none() {
                advance -= grown;
            }
            Shape {
                id,
                cluster: info.cluster,
                advance,
                offset,
            }
        });
        return glyphs.collect();
    }
    let is_backwards = way == Way::Left;
    let mut glyphs: Vec<Shape> = glyphs
        .map(|(info, position)| Shape {
            id: info.glyph_id as u16,
            cluster: info.cluster,
            advance: growth(info.glyph_id, position.x_advance),
            offset: [
                match is_backwards {
                    true => -position.x_offset,
                    false => position.x_offset,
                },
                position.y_offset,
            ],
        })
        .collect();
    if is_backwards {
        glyphs.reverse();
    }
    glyphs
}

/// A character, before its font is known.
struct Item {
    c: char,
    start: usize,
    length: usize,
    look: usize,
    kind: Kind,
    font: &'static Font,
    scale: f32,
    turn: Turn,
    script: unicode_script::Script,
}

/// Where it can be broken: after each unit, whether it may be (1) or must be (2).
pub fn breaks(text: &[u16]) -> Vec<u8> {
    use unicode_linebreak::BreakClass::{
        Alphabetic, CombiningMark, HebrewLetter, Postfix, Prefix, ZeroWidthJoiner,
    };
    use unicode_linebreak::{BreakOpportunity, break_property, linebreaks};
    let mut plain = String::new();
    let mut ends = Vec::new();
    let mut last = None;
    // Between a letter and a currency or percent sign, Windows does break.
    let mut before_signs = Vec::new();
    let mut at = 0;
    for c in char::decode_utf16(text.iter().copied()) {
        let c = c.unwrap_or(char::REPLACEMENT_CHARACTER);
        plain.push(c);
        let class = break_property(c as u32);
        if matches!(last, Some(Alphabetic | HebrewLetter)) && matches!(class, Prefix | Postfix) {
            before_signs.push(at - 1);
        }
        if !matches!(class, CombiningMark | ZeroWidthJoiner) {
            last = Some(class);
        }
        at += c.len_utf16();
        ends.push((plain.len(), at));
    }
    let mut found = alloc::vec![0; text.len()];
    before_signs.into_iter().for_each(|at| found[at] = 1);
    let mut ends = ends.iter();
    for (end, kind) in linebreaks(&plain) {
        if let Some((_, at)) = ends.find(|(byte, _)| *byte == end) {
            found[at - 1] = match kind {
                BreakOpportunity::Mandatory => 2,
                BreakOpportunity::Allowed => 1,
            };
        }
    }
    found
}

/// The levels of each unit: the odd ones go from right to left.
pub fn levels(text: &[u16], base: u8) -> Vec<u8> {
    /// One that does not count for anything.
    const NO_WIDTH: u16 = 0x200B;
    let base = unicode_bidi::Level::new(base).ok();
    // Windows ignores the ones that isolate a piece.
    let plain = text.iter().map(|unit| match unit {
        0x2066..=0x2069 => NO_WIDTH,
        _ => *unit,
    });
    let plain: Vec<u16> = plain.collect();
    let found = unicode_bidi::utf16::BidiInfo::new(&plain, base);
    found.levels.iter().map(|level| level.number()).collect()
}

/// Real letters, not the ones that are valid for every script.
pub fn is_own(script: unicode_script::Script) -> bool {
    use unicode_script::Script::{Common, Inherited, Unknown};
    !matches!(script, Common | Inherited | Unknown)
}

const OBJECT: u16 = 0xFFFC;

/// `None` if there is not a single font to do it with. In columns, `stacked` says whether to put
/// upright all those that can be.
pub unsafe fn text(
    text: &[u16],
    looks: &[(u32, Look)],
    others: u64,
    base: u8,
    density: Whole,
    stacked: Option<bool>,
) -> Option<Shaped> {
    let mut fonts = Vec::new();
    for (_, look) in looks {
        fonts.push(unsafe { chosen(&look.style) }?);
    }
    let look_of = |at: usize| looks.partition_point(|(start, _)| *start as usize <= at) - 1;
    // For breaking and ordering, an object counts as a character of its own.
    let mut plain = text.to_vec();
    for (at, unit) in plain.iter_mut().enumerate() {
        if *looks[look_of(at)].1.object != 0 {
            *unit = OBJECT;
        }
    }
    let levels = levels(&plain, base);
    let mut breaks = breaks(&plain);
    let mut items: Vec<Item> = Vec::new();
    let mut follower = Follower::new(stacked == Some(true));
    let turn = |is_upright: bool, level: u8| match stacked {
        Some(is_stacked) => Turn::of(is_upright, level, is_stacked),
        None => upright::flat(level),
    };
    let mut at = 0;
    while at < text.len() {
        let look = look_of(at);
        let object = *looks[look].1.object;
        if object != 0 {
            let end = looks[look..]
                .iter()
                .find(|(_, other)| *other.object != object);
            let end = end.map_or(text.len(), |(start, _)| (*start as usize).min(text.len()));
            unsafe { object_breaks(object, &mut breaks, at, end) };
            items.push(Item {
                c: char::REPLACEMENT_CHARACTER,
                start: at,
                length: end - at,
                look,
                kind: Kind::Object,
                font: fonts[look],
                scale: 1.0,
                turn: turn(false, levels[at]),
                script: unicode_script::Script::Common,
            });
            at = end;
            continue;
        }
        let next = char::decode_utf16(text[at..].iter().copied()).next();
        let (c, length) = match next {
            Some(Ok(c)) => (c, c.len_utf16()),
            _ => (char::REPLACEMENT_CHARACTER, 1),
        };
        let kind = kind(c as u32);
        let script = c.script();
        // A loose accent goes with the letter before it, whatever its font.
        let before = items.last().filter(|item| {
            script == unicode_script::Script::Inherited
                && item.kind == Kind::Glyph
                && item.look == look
        });
        let (font, scale) = match (kind, before) {
            (Kind::Glyph, Some(before)) => (before.font, before.scale),
            (Kind::Glyph, None) => unsafe { with(&looks[look].1, fonts[look], others, c as u32) },
            _ => (fonts[look], 1.0),
        };
        let is_upright = follower.next(c) && kind == Kind::Glyph;
        items.push(Item {
            c,
            start: at,
            length,
            look,
            kind,
            font,
            scale,
            turn: match kind {
                Kind::Tab | Kind::Break => turn(false, base),
                _ => turn(is_upright, levels[at]),
            },
            script,
        });
        at += length;
    }
    let is_flat = stacked.is_none() && base == 0;
    join(&mut items, looks, &levels, is_flat);
    let mut shaped = Shaped {
        runs: Vec::new(),
        clusters: Vec::new(),
    };
    let mut rest = &items[..];
    while let Some(first) = rest.first() {
        let end = rest
            .iter()
            .position(|item| !is_same(first, item))
            .unwrap_or(rest.len());
        let (run, next) = rest.split_at(end.max(1));
        unsafe { shaped.add(run, &looks[first.look].1, density, stacked.is_some()) };
        rest = next;
    }
    for cluster in &mut shaped.clusters {
        let last = cluster.start + cluster.length - 1;
        if breaks[last] != 0 {
            cluster.flags |= CAN_WRAP;
        }
        if breaks[last] == 2 && shaped.runs[cluster.run].kind == Kind::Break {
            cluster.flags |= NEWLINE;
        }
    }
    Some(shaped)
}

fn is_same(a: &Item, b: &Item) -> bool {
    let is_one = ptr::eq(a, b);
    let is_like = a.look == b.look
        && a.kind == b.kind
        && a.turn == b.turn
        && a.script == b.script
        && a.scale == b.scale
        && ptr::eq(a.font, b.font);
    is_one || is_like && a.kind != Kind::Object
}

/// Decides the script of each letter. With `is_flat`, a piece with a single look that needs no
/// analysis goes whole, even if it mixes several, if there is no text before it that goes the other
/// way; and what is analyzed starts again after it.
fn join(items: &mut [Item], looks: &[(u32, Look)], levels: &[u8], is_flat: bool) {
    let mut own = items.iter().map(|item| item.script).filter(|&s| is_own(s));
    let first = own.next();
    if !is_flat || own.all(|script| Some(script) == first) {
        return resolve(items);
    }
    let backwards = levels.iter().position(|level| *level != 0);
    let backwards = backwards.unwrap_or(levels.len());
    let (mut done, mut at) = (0, 0);
    while at < items.len() {
        let own = items[at].look;
        let count = items[at..]
            .iter()
            .take_while(|item| item.look == own)
            .count();
        let part = &items[at..at + count];
        let look = &looks[own].1;
        let is_plain = !look.is_kerned
            && *look.style.typography == 0
            && part.iter().all(|item| item.kind == Kind::Glyph)
            && part[count - 1].start < backwards
            && is_simple(part);
        if is_plain {
            resolve(&mut items[done..at]);
            for item in &mut items[at..at + count] {
                item.script = unicode_script::Script::Latin;
            }
            done = at + count;
        }
        at += count;
    }
    resolve(&mut items[done..]);
}

fn is_simple(items: &[Item]) -> bool {
    let mut judges: Vec<(&Font, Judge)> = Vec::new();
    items.iter().all(|item| {
        let known = judges
            .iter()
            .position(|(font, _)| ptr::eq(*font, item.font));
        let at = known.unwrap_or_else(|| {
            judges.push((item.font, Judge::new(item.font)));
            judges.len() - 1
        });
        judges[at].1.glyph(item.c).is_some()
    })
}

/// What is valid for every script belongs to the one before or, at the start, to the one after.
fn resolve(items: &mut [Item]) {
    let mut last = items.iter().map(|item| item.script).find(|&s| is_own(s));
    for item in items {
        match is_own(item.script) {
            true => last = Some(item.script),
            false => item.script = last.unwrap_or(unicode_script::Script::Common),
        }
    }
}

/// `DWRITE_BREAK_CONDITION`: what the object says prevails over what the text says.
unsafe fn object_breaks(object: u64, breaks: &mut [u8], start: usize, end: usize) {
    type Breaks = unsafe extern "system" fn(u64, *mut u32, *mut u32) -> i32;
    let mut asked = [0; 2];
    let [before, after] = &mut asked;
    if unsafe { method::<Breaks>(object, 6)(object, before, after) } < 0 {
        return;
    }
    for (asked, at) in asked.into_iter().zip([start, end]) {
        let is_inside = at > 0 && at < breaks.len();
        match asked {
            1 if is_inside && breaks[at - 1] == 0 => breaks[at - 1] = 1,
            2 if is_inside && breaks[at - 1] == 1 => breaks[at - 1] = 0,
            3 if is_inside => breaks[at - 1] = 2,
            _ => {}
        }
    }
}

/// `DWRITE_INLINE_OBJECT_METRICS`: width, height and how high the baseline goes.
pub unsafe fn object_size(object: u64) -> [f32; 3] {
    type Size = unsafe extern "system" fn(u64, *mut [f32; 4]) -> i32;
    let mut size = [0.0; 4];
    // SAFETY: it is an `IDWriteInlineObject` that is still alive.
    let status = unsafe { method::<Size>(object, 4)(object, &mut size) };
    match status < 0 {
        true => [0.0; 3],
        false => [size[0], size[1], size[2]],
    }
}

impl Shaped {
    unsafe fn add(&mut self, items: &[Item], look: &Look, density: Whole, is_vertical: bool) {
        let first = &items[0];
        let size = look.style.size * first.scale;
        let (ascent, descent, drop) = middle(reach(first.font, size, density), is_vertical);
        let mut run = Run {
            font: first.font,
            size,
            look: first.look,
            turn: first.turn,
            kind: first.kind,
            script: first.script,
            glyphs: Vec::new(),
            ascent,
            descent,
            drop,
        };
        let number = self.runs.len();
        let mut flags = 0;
        let mut width = 0.0;
        match first.kind {
            Kind::Glyph => {
                self.shape(items, &mut run, look, density);
                self.runs.push(run);
                return;
            }
            Kind::Object => {
                let [wide, height, baseline] = unsafe { object_size(*look.object) };
                (run.ascent, run.descent) = (baseline - drop, height - baseline + drop);
                width = wide;
            }
            Kind::Tab | Kind::Break => flags = SPACE,
            Kind::Hidden => {}
        }
        self.runs.push(run);
        self.clusters.extend(items.iter().map(|item| Cluster {
            start: item.start,
            length: item.length,
            run: number,
            glyphs: 0..0,
            width,
            flags: flags | if item.c == '\u{AD}' { SOFT_HYPHEN } else { 0 },
        }));
    }

    fn shape(&mut self, items: &[Item], run: &mut Run, look: &Look, density: Whole) {
        let mut features = unsafe { format::features(*look.style.typography) };
        if look.is_kerned {
            features.push(Feature::new(Tag::new(b"kern"), 1, ..));
        }
        let text = items.iter().map(|item| (item.c, item.start as u32));
        let way = match (run.turn.is_upright, run.turn.level % 2) {
            (true, _) => Way::Down,
            (_, 1) => Way::Left,
            _ => Way::Right,
        };
        let glyphs = shape(run.font, text, run.script, way, &look.locale, &features);
        let scale = run.size / run.font.units();
        let number = self.runs.len();
        let end = items.last().map_or(0, |item| item.start + item.length);
        let mut starts: Vec<usize> = Vec::new();
        for (at, glyph) in glyphs.iter().enumerate() {
            let is_new = at == 0 || glyphs[at - 1].cluster != glyph.cluster;
            if is_new {
                starts.push(at);
            }
            run.glyphs.push(Glyph {
                id: glyph.id,
                advance: whole(glyph.advance as f32 * scale, density),
                offset: glyph.offset.map(|value| value as f32 * scale),
            });
        }
        for (number_of, &first) in starts.iter().enumerate() {
            let last = starts.get(number_of + 1).copied().unwrap_or(glyphs.len());
            let start = glyphs[first].cluster as usize;
            let next = glyphs.get(last).map_or(end, |glyph| glyph.cluster as usize);
            let mut inside = items
                .iter()
                .filter(|item| (start..next).contains(&item.start));
            let is_space = inside.all(|item| item.c.is_whitespace());
            space(&mut run.glyphs[first..last], look.spacing);
            let width = run.glyphs[first..last].iter().map(|g| g.advance).sum();
            self.clusters.push(Cluster {
                start,
                length: next - start,
                run: number,
                glyphs: first..last,
                width,
                flags: if is_space { SPACE } else { 0 },
            });
        }
    }
}

/// Separates a cluster from its neighbors.
pub fn space(glyphs: &mut [Glyph], [leading, trailing, least]: [f32; 3]) {
    if [leading, trailing, least] == [0.0; 3] {
        return;
    }
    let width: f32 = glyphs.iter().map(|glyph| glyph.advance).sum();
    let mut before = leading;
    let mut after = trailing;
    let missing = least - (width + leading + trailing);
    if missing > 0.0 {
        before += missing / 2.0;
        after += missing / 2.0;
    }
    glyphs
        .iter_mut()
        .for_each(|glyph| glyph.offset[0] += before);
    if let Some(last) = glyphs.last_mut() {
        last.advance += before + after;
    }
}
