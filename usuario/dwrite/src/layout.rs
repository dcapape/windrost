//! Un texto colocado en líneas (`IDWriteTextLayout`): qué dibujo lleva cada carácter,
//! dónde cae y cuánto ocupa todo. Las líneas solo se parten donde el texto lo dice.

use crate::analysis::GlyphRun;
use crate::fonts::{self, Font};
use crate::format::{self, FormatData, Style};
use crate::object::{Object, Table, method, query};
use crate::{E_INVALIDARG, NO_ROOM, Reference, S_OK, collection, face, fallback, not_done, text};
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

const LAYOUT: u128 = 0x53737037_6D14_410B_9BFE_0B182BB70961;

/// `DWRITE_TEXT_RANGE`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Range {
    start: u32,
    length: u32,
}

/// Empieza por su formato, para compartir las funciones de `format`.
#[repr(C)]
pub struct LayoutData {
    format: Lock<FormatData>,
    text: Vec<u16>,
    /// Dónde empieza cada estilo. El primero, siempre en cero.
    styles: Lock<Vec<(usize, Style)>>,
    /// Ancho y alto disponibles.
    room: Lock<[f32; 2]>,
}

type Layout = Object<LayoutData>;

static TABLE: Table<67> = {
    let own = [
        set_room::<0> as *const (),
        set_room::<1> as *const (),
        set_collection as *const (),
        set_family as *const (),
        set_weight as *const (),
        set_style as *const (),
        set_stretch as *const (),
        set_size as *const (),
        not_done as *const (), // SetUnderline
        not_done as *const (), // SetStrikethrough
        not_done as *const (), // SetDrawingEffect
        not_done as *const (), // SetInlineObject
        set_typography as *const (),
        crate::accepted as *const (), // SetLocaleName
        room::<0> as *const (),
        room::<1> as *const (),
        not_done as *const (), // GetFontCollection
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (),
        not_done as *const (), // GetLocaleName
        draw as *const (),
        line_metrics as *const (),
        metrics as *const (),
        not_done as *const (), // GetOverhangMetrics
        not_done as *const (), // GetClusterMetrics
        not_done as *const (), // DetermineMinWidth
        not_done as *const (), // HitTestPoint
        position as *const (),
        not_done as *const (), // HitTestTextRange
    ];
    let mut table = [query_layout as *const (); 67];
    table[1] = Layout::add_reference as *const ();
    table[2] = Layout::release as *const ();
    let mut at = 0;
    while at < format::COMMON.len() {
        table[3 + at] = format::COMMON[at];
        at += 1;
    }
    let mut at = 0;
    while at < own.len() {
        table[3 + format::COMMON.len() + at] = own[at];
        at += 1;
    }
    Table(table)
};

pub unsafe fn create(text: Vec<u16>, format: u64, room: [f32; 2]) -> u64 {
    let format = unsafe { format::data(format) }.lock().clone();
    let styles = alloc::vec![(0, format.style.clone())];
    let data = LayoutData {
        format: Lock::new(format),
        text,
        styles: Lock::new(styles),
        room: Lock::new(room),
    };
    Layout::create(&TABLE, data)
}

unsafe extern "system" fn query_layout(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[format::FORMAT, LAYOUT]) }
}

unsafe fn data<'a>(this: u64) -> &'a LayoutData {
    unsafe { &Layout::at(this).data }
}

// --- Cambios de un trozo ---

/// Cambia el estilo de ese trozo, partiendo los que toca.
unsafe fn change(this: u64, Range { start, length }: Range, change: impl Fn(&mut Style)) -> i32 {
    let data = unsafe { data(this) };
    let whole = data.text.len();
    let first = (start as usize).min(whole);
    let last = (start.saturating_add(length) as usize).min(whole);
    let mut styles = data.styles.lock();
    for at in [first, last] {
        let next = styles.partition_point(|(start, _)| *start <= at);
        let (start, style) = &styles[next - 1];
        if *start < at && at < whole {
            let style = style.clone();
            styles.insert(next, (at, style));
        }
    }
    let inside = styles
        .iter_mut()
        .filter(|(at, _)| (first..last).contains(at));
    inside.for_each(|(_, style)| change(style));
    S_OK
}

unsafe extern "system" fn set_collection(this: u64, collection: u64, range: Range) -> i32 {
    unsafe {
        let collection = Reference::new(collection);
        change(this, range, |style| style.collection = collection.clone())
    }
}

unsafe extern "system" fn set_family(this: u64, name: *const u16, range: Range) -> i32 {
    unsafe {
        let name = text::read(name);
        change(this, range, |style| style.family = name.clone())
    }
}

unsafe extern "system" fn set_weight(this: u64, weight: u32, range: Range) -> i32 {
    unsafe { change(this, range, |style| style.weight = weight) }
}

unsafe extern "system" fn set_style(this: u64, value: u32, range: Range) -> i32 {
    unsafe { change(this, range, |style| style.style = value) }
}

unsafe extern "system" fn set_stretch(this: u64, stretch: u32, range: Range) -> i32 {
    unsafe { change(this, range, |style| style.stretch = stretch) }
}

unsafe extern "system" fn set_size(this: u64, size: f32, range: Range) -> i32 {
    if size <= 0.0 {
        return E_INVALIDARG;
    }
    unsafe { change(this, range, |style| style.size = size) }
}

unsafe extern "system" fn set_typography(this: u64, typography: u64, range: Range) -> i32 {
    unsafe {
        let typography = Reference::new(typography);
        change(this, range, |style| style.typography = typography.clone())
    }
}

unsafe extern "system" fn set_room<const WHICH: usize>(this: u64, room: f32) -> i32 {
    unsafe { data(this) }.room.lock()[WHICH] = room;
    S_OK
}

unsafe extern "system" fn room<const WHICH: usize>(this: u64) -> f32 {
    unsafe { data(this) }.room.lock()[WHICH]
}

// --- Colocación ---

/// Qué ocupa un carácter.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Glyph,
    /// Llega hasta la siguiente parada, sin dibujo.
    Tab,
    /// Acaba la línea, sin ocupar sitio.
    Break,
    /// No ocupa sitio ni se ve.
    Hidden,
}

/// Letras seguidas con el mismo aspecto.
struct Run {
    font: &'static Font,
    size: f32,
    is_kerned: bool,
    /// Número de su estilo: dos trozos con estilos dados aparte no se juntan.
    style: usize,
    kind: Kind,
    start: usize,
    length: usize,
    line: usize,
    x: f32,
    glyphs: Vec<u16>,
    advances: Vec<f32>,
    /// Qué letra de las anteriores es la de cada unidad del texto.
    map: Vec<u16>,
}

/// Un carácter en su sitio.
struct Place {
    start: usize,
    length: usize,
    line: usize,
    x: f32,
    width: f32,
    ascent: f32,
    height: f32,
    is_space: bool,
}

#[derive(Default)]
struct Line {
    length: usize,
    trailing: usize,
    newline: usize,
    top: f32,
    ascent: f32,
    descent: f32,
    /// Sin los espacios del final, y con ellos.
    width: f32,
    whole: f32,
}

struct Placed {
    runs: Vec<Run>,
    places: Vec<Place>,
    lines: Vec<Line>,
}

fn kind(c: u32) -> Kind {
    match c {
        0x09 => Kind::Tab,
        0x0A..=0x0D | 0x85 | 0x2028 | 0x2029 => Kind::Break,
        0x00..=0x1F | 0x7F..=0x9F | 0xAD => Kind::Hidden,
        0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F => Kind::Hidden,
        0xFE00..=0xFE0F | 0xFEFF => Kind::Hidden,
        _ => Kind::Glyph,
    }
}

/// La letra de ese estilo, o la del sistema si no hay ninguna con ese nombre.
unsafe fn chosen(style: &Style) -> Option<&'static Font> {
    let is_italic = style.style != 0;
    let fonts = unsafe { collection::fonts_of(*style.collection) };
    let first = |fonts, family: &str| {
        fonts::matching(fonts, family, style.weight, is_italic)
            .first()
            .copied()
    };
    first(fonts, &style.family).or_else(|| first(fonts::system(), "Segoe UI"))
}

/// La que tenga ese carácter: la elegida, o la primera de las de reserva.
unsafe fn with(style: &Style, own: &'static Font, others: u64, c: u32) -> &'static Font {
    if own.glyph(c) != 0 {
        return own;
    }
    let is_italic = style.style != 0;
    let mut found = None;
    if others != 0 {
        found = unsafe { fallback::find(others, c, style.weight, is_italic) };
    }
    if found.is_none() {
        let system = Reference(fallback::system());
        found = unsafe { fallback::find(*system, c, style.weight, is_italic) };
    }
    found.unwrap_or(own)
}

/// Coloca el texto entero. `None` si no hay ni una letra con la que hacerlo.
unsafe fn place(data: &LayoutData) -> Option<Placed> {
    let (tab, others) = {
        let format = data.format.lock();
        (format.tab, format.fallback.clone())
    };
    let styles = data.styles.lock().clone();
    let mut fonts = Vec::new();
    for (_, style) in &styles {
        fonts.push((unsafe { chosen(style) }?, unsafe {
            format::is_kerned(*style.typography)
        }));
    }
    let mut placed = Placed {
        runs: Vec::new(),
        places: Vec::new(),
        lines: alloc::vec![Line::default()],
    };
    let mut at = 0;
    let mut style = 0;
    for c in char::decode_utf16(data.text.iter().copied()) {
        let (c, length) = match c {
            Ok(c) => (c as u32, c.len_utf16()),
            Err(_) => (char::REPLACEMENT_CHARACTER as u32, 1),
        };
        while styles.get(style + 1).is_some_and(|(start, _)| *start <= at) {
            style += 1;
        }
        let (own, is_kerned) = fonts[style];
        let kind = kind(c);
        let look = &styles[style].1;
        let font = match kind {
            Kind::Glyph => unsafe { with(look, own, *others, c) },
            _ => own,
        };
        let line = placed.lines.len() - 1;
        placed.add(
            c,
            kind,
            (at, length),
            (font, look.size, is_kerned, style),
            tab,
        );
        at += length;
        // Un retorno y un salto seguidos son uno solo.
        let is_joined = c == 0x0D && data.text.get(at) == Some(&0x0A);
        if kind == Kind::Break && !is_joined {
            placed.lines[line].newline = 1 + (c == 0x0A && follows_return(&data.text, at)) as usize;
            placed.lines.push(Line::default());
        }
    }
    placed.finish(styles.last().map(|(_, style)| style.size)?, fonts.last()?.0);
    Some(placed)
}

/// Si el salto que acaba en `end` va detrás de un retorno.
fn follows_return(text: &[u16], end: usize) -> bool {
    end >= 2 && text[end - 2] == 0x0D
}

impl Placed {
    /// Añade un carácter al final de la última línea.
    fn add(
        &mut self,
        c: u32,
        kind: Kind,
        (start, length): (usize, usize),
        (font, size, is_kerned, style): (&'static Font, f32, bool, usize),
        tab: f32,
    ) {
        let line = self.lines.len() - 1;
        let is_same = self.runs.last().is_some_and(|run| {
            run.line == line && run.style == style && run.kind == kind && ptr::eq(run.font, font)
        });
        let scale = size / font.units();
        if !is_same {
            self.runs.push(Run {
                font,
                size,
                is_kerned,
                style,
                kind,
                start,
                length: 0,
                line,
                x: self.lines[line].whole,
                glyphs: Vec::new(),
                advances: Vec::new(),
                map: Vec::new(),
            });
        }
        let run = self.runs.last_mut().expect("se acaba de añadir");
        let width = match kind {
            Kind::Tab => {
                let x = self.lines[line].whole;
                (crate::raster::floor(x / tab) + 1) as f32 * tab - x
            }
            Kind::Break => 0.0,
            Kind::Hidden => {
                run.glyphs.push(font.glyph(b' ' as u32));
                run.advances.push(0.0);
                0.0
            }
            Kind::Glyph => {
                let glyph = font.glyph(c);
                if let (true, Some(&before)) = (run.is_kerned, run.glyphs.last()) {
                    let closer = font.kerning(before, glyph) as f32 * scale;
                    if closer != 0.0 {
                        *run.advances.last_mut().expect("hay una por letra") += closer;
                        self.places.last_mut().expect("ya hay una").width += closer;
                        self.lines[line].whole += closer;
                    }
                }
                run.glyphs.push(glyph);
                run.advances.push(font.advance(glyph) as f32 * scale);
                font.advance(glyph) as f32 * scale
            }
        };
        run.length += length;
        let glyph = run.glyphs.len().saturating_sub(1) as u16;
        run.map.extend(core::iter::repeat_n(glyph, length));
        let row = &mut self.lines[line];
        let is_space = kind != Kind::Tab
            && char::from_u32(c).is_some_and(|c| c.is_whitespace() && c != '\u{A0}');
        let (ascent, descent) = reach(font, size);
        self.places.push(Place {
            start,
            length,
            line,
            x: row.whole,
            width,
            ascent,
            height: ascent + descent,
            is_space,
        });
        row.whole += width;
        row.length += length;
        row.trailing = if is_space { row.trailing + length } else { 0 };
        if !is_space {
            row.width = row.whole;
        }
        row.reach(font, size);
    }

    /// Pone cada línea debajo de la anterior. Una vacía mide lo que su letra.
    fn finish(&mut self, size: f32, font: &Font) {
        let mut top = 0.0;
        for line in &mut self.lines {
            if line.length == 0 {
                line.reach(font, size);
            }
            line.top = top;
            top += line.ascent + line.descent;
        }
        // Lo que se han acercado las últimas letras de cada línea.
        for place in &self.places {
            if !place.is_space {
                self.lines[place.line].width = place.x + place.width;
            }
        }
    }
}

/// Lo que sube y lo que baja una letra desde el renglón.
fn reach(font: &Font, size: f32) -> (f32, f32) {
    let scale = size / font.units();
    let (ascent, descent, gap) = font.line();
    let descent = descent as f32 + gap as f32;
    (ascent as f32 * scale, descent * scale)
}

impl Line {
    fn reach(&mut self, font: &Font, size: f32) {
        let (ascent, descent) = reach(font, size);
        self.ascent = self.ascent.max(ascent);
        self.descent = self.descent.max(descent);
    }
}

// --- Consultas ---

/// `DWRITE_LINE_METRICS`.
#[repr(C)]
struct LineMetrics {
    length: u32,
    trailing: u32,
    newline: u32,
    height: f32,
    baseline: f32,
    is_trimmed: i32,
}

unsafe extern "system" fn line_metrics(
    this: u64,
    target: *mut LineMetrics,
    room: u32,
    count: *mut u32,
) -> i32 {
    unsafe {
        let Some(placed) = place(data(this)) else {
            return crate::NO_FONT;
        };
        *count = placed.lines.len() as u32;
        for (at, line) in placed.lines.iter().take(room as usize).enumerate() {
            target.add(at).write(LineMetrics {
                length: line.length as u32,
                trailing: line.trailing as u32,
                newline: line.newline as u32,
                height: line.ascent + line.descent,
                baseline: line.ascent,
                is_trimmed: 0,
            });
        }
        if placed.lines.len() > room as usize {
            return NO_ROOM;
        }
    }
    S_OK
}

/// `DWRITE_TEXT_METRICS`.
#[repr(C)]
struct TextMetrics {
    left: f32,
    top: f32,
    width: f32,
    whole: f32,
    height: f32,
    room: [f32; 2],
    levels: u32,
    lines: u32,
}

unsafe extern "system" fn metrics(this: u64, target: *mut TextMetrics) -> i32 {
    unsafe {
        let data = data(this);
        let Some(placed) = place(data) else {
            return crate::NO_FONT;
        };
        let lines = &placed.lines;
        let widest = |of: fn(&Line) -> f32| lines.iter().map(of).fold(0.0, f32::max);
        target.write(TextMetrics {
            left: 0.0,
            top: 0.0,
            width: widest(|line| line.width),
            whole: widest(|line| line.whole),
            height: lines.iter().map(|line| line.ascent + line.descent).sum(),
            room: *data.room.lock(),
            levels: 1,
            lines: lines.len() as u32,
        });
    }
    S_OK
}

/// `DWRITE_HIT_TEST_METRICS`.
#[repr(C)]
struct HitMetrics {
    start: u32,
    length: u32,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
    level: u32,
    is_text: i32,
    is_trimmed: i32,
}

/// Dónde cae un carácter. El que sigue al último es el final del texto.
unsafe extern "system" fn position(
    this: u64,
    at: u32,
    is_after: i32,
    x: *mut f32,
    y: *mut f32,
    target: *mut HitMetrics,
) -> i32 {
    unsafe {
        let data = data(this);
        let Some(placed) = place(data) else {
            return crate::NO_FONT;
        };
        let at = at as usize;
        let mut places = placed.places.iter();
        let found = places.find(|p| (p.start..p.start + p.length).contains(&at));
        let last = placed.lines.len() - 1;
        let (start, length, line, left, width) = match found {
            Some(p) => (p.start, p.length, p.line, p.x, p.width),
            None => (data.text.len(), 0, last, placed.lines[last].whole, 0.0),
        };
        let line = &placed.lines[line];
        // Al final del texto, lo alto que sea su última letra, si está en esa línea.
        let near = placed.places.last().filter(|p| p.line == last);
        let (ascent, height) = match found.or(near) {
            Some(p) => (p.ascent, p.height),
            None => (line.ascent, line.ascent + line.descent),
        };
        let top = line.top + line.ascent - ascent;
        *x = if is_after != 0 { left + width } else { left };
        *y = top;
        target.write(HitMetrics {
            start: start as u32,
            length: length as u32,
            left,
            top,
            width,
            height,
            level: 0,
            is_text: found.is_some() as i32,
            is_trimmed: 0,
        });
    }
    S_OK
}

/// `DWRITE_GLYPH_RUN_DESCRIPTION`.
#[repr(C)]
struct Description {
    locale: *const u16,
    text: *const u16,
    length: u32,
    map: *const u16,
    start: u32,
}

/// Da cada tramo al `IDWriteTextRenderer` del programa, que es quien lo pinta. Mientras,
/// el programa puede volver a preguntar a este objeto: no se queda cogido ningún cerrojo.
unsafe extern "system" fn draw(this: u64, context: u64, renderer: u64, x: f32, y: f32) -> i32 {
    type DrawGlyphRun = unsafe extern "system" fn(
        u64,
        u64,
        f32,
        f32,
        u32,
        *const GlyphRun,
        *const Description,
        u64,
    ) -> i32;
    const DRAW_GLYPH_RUN: usize = 6;
    unsafe {
        let data = data(this);
        let Some(placed) = place(data) else {
            return crate::NO_FONT;
        };
        let locale = data.format.lock().locale.clone();
        let locale: Vec<u16> = locale.encode_utf16().chain([0]).collect();
        let draw = method::<DrawGlyphRun>(renderer, DRAW_GLYPH_RUN);
        for run in &placed.runs {
            let line = &placed.lines[run.line];
            let offsets = alloc::vec![[0.0; 2]; run.glyphs.len()];
            let face = Reference(face::face(run.font));
            let glyphs = GlyphRun {
                face: *face,
                size: run.size,
                count: run.glyphs.len() as u32,
                glyphs: run.glyphs.as_ptr(),
                advances: run.advances.as_ptr(),
                offsets: offsets.as_ptr(),
                is_sideways: 0,
                level: 0,
            };
            let description = Description {
                locale: locale.as_ptr(),
                text: data.text[run.start..].as_ptr(),
                length: run.length as u32,
                map: run.map.as_ptr(),
                start: run.start as u32,
            };
            // El renglón cae en un píxel entero, para que las letras salgan nítidas.
            let baseline = crate::raster::floor(y + line.top + line.ascent + 0.5) as f32;
            let status = draw(
                renderer,
                context,
                x + run.x,
                baseline,
                0,
                &glyphs,
                &description,
                0,
            );
            if status < 0 {
                return status;
            }
        }
    }
    S_OK
}
