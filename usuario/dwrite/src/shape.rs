//! Qué letras hacen falta para un texto: lo parte en tramos con la misma fuente, el mismo
//! sentido y la misma escritura, y en grupos de caracteres que no se pueden separar.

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

/// Cómo se ve un trozo del texto.
#[derive(Clone, PartialEq)]
pub struct Look {
    pub style: Style,
    pub locale: String,
    pub is_underlined: bool,
    pub is_struck: bool,
    /// Lo que el programa quiere que se le devuelva al pintarlo.
    pub effect: Reference,
    /// `IDWriteInlineObject` que ocupa el sitio del texto.
    pub object: Reference,
    pub is_kerned: bool,
    /// Lo que se añade delante y detrás de cada letra, y lo menos que puede ocupar.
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

/// Qué ocupa un carácter.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Glyph,
    /// Llega hasta la siguiente parada, sin dibujo.
    Tab,
    /// Acaba la línea, sin ocupar sitio.
    Break,
    /// No ocupa sitio ni se ve.
    Hidden,
    /// Lo pinta el programa.
    Object,
}

pub struct Glyph {
    pub id: u16,
    pub advance: f32,
    /// Lo que se aparta de la pluma, hacia delante y hacia arriba.
    pub offset: [f32; 2],
}

/// Letras seguidas con el mismo aspecto.
pub struct Run {
    pub font: &'static Font,
    pub size: f32,
    /// Número de su aspecto: dos trozos con aspectos dados aparte no se juntan.
    pub look: usize,
    pub turn: Turn,
    pub kind: Kind,
    pub script: unicode_script::Script,
    pub glyphs: Vec<Glyph>,
    /// Lo que sube y lo que baja desde el renglón. En columnas, desde su mitad.
    pub ascent: f32,
    pub descent: f32,
    /// Cuánto más abajo del renglón de la línea va el de estas letras.
    pub drop: f32,
}

/// `DWRITE_CLUSTER_METRICS`: qué es cada grupo.
pub const CAN_WRAP: u16 = 1;
pub const SPACE: u16 = 2;
pub const NEWLINE: u16 = 4;
pub const SOFT_HYPHEN: u16 = 8;
pub const BACKWARDS: u16 = 16;
/// Solo de aquí: el carácter que separa lo que se guarda al recortar.
pub const DELIMITER: u16 = 1 << 15;

/// Caracteres que van siempre juntos.
#[derive(Clone)]
pub struct Cluster {
    pub start: usize,
    pub length: usize,
    pub run: usize,
    /// Cuáles son sus letras, de las de su tramo.
    pub glyphs: Range<usize>,
    pub width: f32,
    pub flags: u16,
}

pub struct Shaped {
    pub runs: Vec<Run>,
    pub clusters: Vec<Cluster>,
}

/// Lo que se guarda para no redondear, o para hacerlo como GDI: puntos por unidad.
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

/// La letra de ese estilo, o la del sistema si no hay ninguna con ese nombre.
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

/// La que tenga ese carácter: la elegida, o la primera de las de reserva, con lo que hay que
/// agrandarla para que haga juego.
unsafe fn with(look: &Look, own: &'static Font, others: u64, c: u32) -> (&'static Font, f32) {
    // El espacio que no se parte se dibuja como el otro si la letra no lo tiene.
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

/// Lo que sube y lo que baja una letra desde el renglón.
pub fn reach(font: &Font, size: f32, density: Whole) -> (f32, f32) {
    let scale = size / font.units();
    let (ascent, descent, gap) = font.line();
    // Lo que se separan las líneas va por encima de cada una.
    let ascent = ascent as f32 + gap as f32;
    (
        whole(ascent * scale, density),
        whole(descent as f32 * scale, density),
    )
}

/// Lo que sube, lo que baja y dónde está el renglón de las letras. En columnas, todo se
/// cuenta desde el medio.
pub fn middle((ascent, descent): (f32, f32), is_vertical: bool) -> (f32, f32, f32) {
    match is_vertical {
        true => {
            let half = (ascent + descent) / 2.0;
            (half, half, half - descent)
        }
        false => (ascent, descent, 0.0),
    }
}

/// Hacia dónde se escribe.
#[derive(Clone, Copy, PartialEq)]
pub enum Way {
    Right,
    Left,
    /// Con las letras de pie.
    Down,
}

/// Una letra colocada, en unidades del archivo y en el orden del texto.
pub struct Shape {
    pub id: u16,
    /// Dónde empieza su grupo.
    pub cluster: u32,
    pub advance: i32,
    pub offset: [i32; 2],
}

/// Las letras de un texto de una sola escritura y un solo sentido.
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
    // Lo que no se ve no engorda.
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
            // Sin medidas a lo alto no se sabe dónde pondría la letra quien las junta.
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

/// Un carácter, antes de saber su letra.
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

/// Dónde se puede partir: detrás de cada unidad, si se puede (1) o si hay que hacerlo (2).
pub fn breaks(text: &[u16]) -> Vec<u8> {
    use unicode_linebreak::BreakClass::{
        Alphabetic, CombiningMark, HebrewLetter, Postfix, Prefix, ZeroWidthJoiner,
    };
    use unicode_linebreak::{BreakOpportunity, break_property, linebreaks};
    let mut plain = String::new();
    let mut ends = Vec::new();
    let mut last = None;
    // Entre una letra y un signo de moneda o de tanto por ciento, Windows sí parte.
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

/// Los niveles de cada unidad: los impares van de derecha a izquierda.
pub fn levels(text: &[u16], base: u8) -> Vec<u8> {
    /// Uno que no cuenta para nada.
    const NO_WIDTH: u16 = 0x200B;
    let base = unicode_bidi::Level::new(base).ok();
    // Los que aíslan un trozo no los tiene en cuenta Windows.
    let plain = text.iter().map(|unit| match unit {
        0x2066..=0x2069 => NO_WIDTH,
        _ => *unit,
    });
    let plain: Vec<u16> = plain.collect();
    let found = unicode_bidi::utf16::BidiInfo::new(&plain, base);
    found.levels.iter().map(|level| level.number()).collect()
}

/// Letras de verdad, no de las que valen para todas las escrituras.
pub fn is_own(script: unicode_script::Script) -> bool {
    use unicode_script::Script::{Common, Inherited, Unknown};
    !matches!(script, Common | Inherited | Unknown)
}

const OBJECT: u16 = 0xFFFC;

/// `None` si no hay ni una letra con la que hacerlo. En columnas, `stacked` dice si se ponen
/// de pie todas las que se pueda.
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
    // Para partir y ordenar, un objeto cuenta como un carácter suyo.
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
        // Un acento suelto va con la letra de antes, sea cual sea su fuente.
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

/// Decide la escritura de cada letra. Con `is_flat`, un trozo de un mismo aspecto que no
/// necesita analizarse va entero, aunque mezcle varias, si antes no hay texto que vaya al
/// revés; y lo que se analiza empieza de nuevo detrás de él.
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

/// Lo que vale para todas las escrituras es de la de antes o, al principio, de la de después.
fn resolve(items: &mut [Item]) {
    let mut last = items.iter().map(|item| item.script).find(|&s| is_own(s));
    for item in items {
        match is_own(item.script) {
            true => last = Some(item.script),
            false => item.script = last.unwrap_or(unicode_script::Script::Common),
        }
    }
}

/// `DWRITE_BREAK_CONDITION`: lo que dice el objeto manda sobre lo que diga el texto.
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

/// `DWRITE_INLINE_OBJECT_METRICS`: ancho, alto y a qué altura va el renglón.
pub unsafe fn object_size(object: u64) -> [f32; 3] {
    type Size = unsafe extern "system" fn(u64, *mut [f32; 4]) -> i32;
    let mut size = [0.0; 4];
    // SAFETY: es un `IDWriteInlineObject` que sigue vivo.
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

/// Separa un grupo de los de al lado.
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
