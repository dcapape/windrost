//! Reparte los párrafos en líneas y dice dónde queda cada letra.
//!
//! Sirve para la ventana y para `EM_FORMATRANGE`, que mide para otro sitio: por eso los
//! puntos por pulgada y el aumento van en `Fonts`.

use crate::document::{Document, END, LINE, TAB, is_high, is_low};
use crate::draw::measure;
use crate::format::{Faces, Letter, Paragraph, align, effect, number};
use crate::native::*;
use crate::system::CharUpperBuffW;
use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

/// Veinteavos de punto que hay en una pulgada.
const TWIPS: i64 = 1440;
/// Cada cuánto hay un tope de tabulación si el párrafo no dice otra cosa.
const USUAL_TAB: i32 = 720;
const SOFT_HYPHEN: u16 = 0xAD;

struct Font {
    face: u16,
    height: i32,
    weight: u16,
    is_italic: bool,
    handle: u64,
    line: i32,
    ascent: i32,
    /// De las letras más corrientes, o -1 si aún no se sabe.
    widths: [i16; 128],
    others: BTreeMap<u16, i32>,
}

/// Las letras ya creadas, a un aumento.
pub struct Fonts {
    /// Para medir.
    context: u64,
    pub dpi: i32,
    /// Aumento, como fracción.
    pub zoom: (i32, i32),
    /// Cada cuánto para el tabulador si el párrafo no lo dice.
    pub tab: i32,
    list: Vec<Font>,
}

impl Drop for Fonts {
    fn drop(&mut self) {
        self.clear();
        // SAFETY: el contexto se creó en `new`.
        unsafe { DeleteDC(self.context) };
    }
}

impl Fonts {
    /// Con el aspecto de un contexto, o de la pantalla.
    pub fn new(like: u64, dpi: i32) -> Self {
        Self {
            // SAFETY: crea un contexto propio.
            context: unsafe { CreateCompatibleDC(like) },
            dpi,
            zoom: (1, 1),
            tab: USUAL_TAB,
            list: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        // SAFETY: las letras son de aquí, y se quita la que esté puesta.
        unsafe {
            SelectObject(self.context, GetStockObject(DEFAULT_GUI_FONT));
            for font in self.list.drain(..) {
                DeleteObject(font.handle);
            }
        }
    }

    pub fn pixels(&self, twips: i32) -> i32 {
        let above = twips as i64 * self.dpi as i64 * self.zoom.0 as i64;
        let below = TWIPS * self.zoom.1 as i64;
        // Redondea al más cercano.
        (above + below / 2).div_euclid(below) as i32
    }

    /// La que hace falta para un formato. `small` es la de las versalitas.
    pub fn find(&mut self, faces: &Faces, letter: &Letter, small: bool) -> usize {
        let mut height = self.pixels(letter.height).max(1);
        if letter.has(effect::RAISED) {
            height = (height * 2 / 3).max(1);
        }
        if small {
            height = (height * 4 / 5).max(1);
        }
        let key = (
            letter.face,
            height,
            letter.weight,
            letter.has(effect::ITALIC),
        );
        let is_it = |font: &Font| (font.face, font.height, font.weight, font.is_italic) == key;
        if let Some(at) = self.list.iter().position(is_it) {
            return at;
        }
        let log = LogFont {
            height: -height,
            width: 0,
            escapement: 0,
            orientation: 0,
            weight: letter.weight as i32,
            italic: key.3 as u8,
            underline: 0,
            strike_out: 0,
            charset: letter.charset,
            precision: [0, 0, 0, letter.pitch],
            name: *faces.name(letter.face),
        };
        let mut metrics = TextMetrics::default();
        // SAFETY: los punteros son válidos durante cada llamada.
        let handle = unsafe {
            let handle = CreateFontIndirectW(&log);
            SelectObject(self.context, handle);
            GetTextMetricsW(self.context, &mut metrics);
            handle
        };
        self.list.push(Font {
            face: key.0,
            height,
            weight: key.2,
            is_italic: key.3,
            handle,
            line: metrics.height.max(1),
            ascent: metrics.ascent,
            widths: [-1; 128],
            others: BTreeMap::new(),
        });
        self.list.len() - 1
    }

    pub fn handle(&self, font: usize) -> u64 {
        self.list[font].handle
    }

    fn width(&mut self, font: usize, unit: u16) -> i32 {
        let font = &mut self.list[font];
        let common = font.widths.get(unit as usize).copied();
        if let Some(width @ 0..) = common {
            return width as i32;
        }
        if let Some(&width) = font.others.get(&unit) {
            return width;
        }
        // De un par, todo el ancho va en la primera mitad.
        let width = match unit {
            _ if is_low(unit) => 0,
            _ => {
                // SAFETY: las dos cosas son de aquí.
                unsafe { SelectObject(self.context, font.handle) };
                let pair = [unit, 0xDC00];
                let count = 1 + is_high(unit) as usize;
                measure(self.context, &pair[..count]).x
            }
        };
        match font.widths.get_mut(unit as usize) {
            Some(known) => *known = width as i16,
            None => {
                font.others.insert(unit, width);
            }
        }
        width
    }

    pub fn text_width(&mut self, faces: &Faces, letter: &Letter, text: &[u16]) -> i32 {
        let font = self.find(faces, letter, false);
        text.iter().map(|&unit| self.width(font, unit)).sum()
    }

    /// Alto de la línea y lo que sube desde la base.
    pub fn size(&mut self, faces: &Faces, letter: &Letter) -> (i32, i32) {
        let font = self.find(faces, letter, false);
        let font = &self.list[font];
        (font.line, font.ascent)
    }

    /// Cuánto se levanta de la base.
    fn raise(&mut self, faces: &Faces, letter: &Letter) -> i32 {
        let offset = self.pixels(letter.offset);
        let whole = Letter {
            effects: letter.effects & !effect::RAISED,
            ..*letter
        };
        if offset != 0 {
            return offset;
        }
        match letter.effects & effect::RAISED {
            effect::SUPERSCRIPT => self.size(faces, &whole).1 * 3 / 8,
            effect::SUBSCRIPT => -self.size(faces, &whole).1 / 6,
            _ => 0,
        }
    }
}

/// Un trozo de una línea que se escribe de una vez.
pub struct Run {
    pub from: usize,
    pub to: usize,
    pub letter: Letter,
    pub font: u64,
    /// Desde la base de la línea, y su alto.
    pub ascent: i32,
    pub height: i32,
    /// Lo que se levanta de la base.
    pub raise: i32,
}

/// Una línea ya colocada. Las distancias son desde la esquina del texto.
#[derive(Clone)]
pub struct Line {
    pub start: usize,
    /// Con su salto, si lo tiene.
    pub end: usize,
    pub top: i32,
    pub height: i32,
    /// De la parte de arriba a la base de las letras, con el hueco de antes del párrafo.
    pub ascent: i32,
    /// El hueco de antes del párrafo.
    pub before: i32,
    pub left: i32,
    pub width: i32,
    /// Lo que hay entre el número del párrafo y el texto.
    pub hang: i32,
    /// Lo que se añade en cada espacio para llegar al borde, en 256 partes de punto.
    pub stretch: i32,
    pub is_first: bool,
    pub paragraph: usize,
}

/// El ancho en el que se escribe, y si las líneas se parten al llegar al borde.
#[derive(Clone, Copy, PartialEq)]
pub struct Room {
    pub width: i32,
    pub wraps: bool,
}

/// Lo que hace falta para medir.
pub struct Measure<'a> {
    pub document: &'a Document,
    pub faces: &'a Faces,
    pub fonts: &'a mut Fonts,
    /// Lo que tapa las letras de una contraseña, o cero.
    pub password: u16,
}

pub fn is_space(unit: u16) -> bool {
    matches!(unit, 0x20 | TAB | 0x2000..=0x2006 | 0x2008..=0x200A | 0x3000)
}

/// De las que se pueden separar por cualquier sitio.
fn is_ideograph(unit: u16) -> bool {
    matches!(unit, 0x2E80..=0xA4CF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

/// Lo que se ve de una letra: `None` si no se ve.
pub fn shown(unit: u16, letter: &Letter, password: u16) -> Option<u16> {
    /// Las de la letra Symbol y las de Wingdings van en una zona propia.
    const SYMBOL_BULLET: u16 = 0xF0B7;
    const SYMBOL_SQUARE: u16 = 0xF0A7;
    if letter.has(effect::HIDDEN) || matches!(unit, END | LINE | SOFT_HYPHEN | 0x0C) {
        return None;
    }
    if password != 0 {
        return (!is_low(unit)).then_some(password);
    }
    Some(match unit {
        SYMBOL_BULLET => 0x2022,
        SYMBOL_SQUARE => 0x25AA,
        _ if letter.has(effect::CAPITALS | effect::SMALL_CAPITALS) => upper(unit),
        _ => unit,
    })
}

pub fn upper(unit: u16) -> u16 {
    let mut text = [unit];
    // SAFETY: cambia una letra en su sitio.
    unsafe { CharUpperBuffW(text.as_mut_ptr(), 1) };
    text[0]
}

fn is_small(unit: u16, letter: &Letter) -> bool {
    letter.has(effect::SMALL_CAPITALS) && upper(unit) != unit
}

impl Measure<'_> {
    fn unit(&self, at: usize) -> u16 {
        self.document.text()[at]
    }

    /// Los trozos de una línea ya colocada, cada uno a su altura.
    pub fn runs_of(&mut self, line: &Line) -> Vec<Run> {
        const TOP: u8 = 1;
        const BOTTOM: u8 = 3;
        const CENTER: u8 = 4;
        let upright = self.document.paragraph(line.paragraph).upright;
        let mut runs = self.runs(line.start, line.end);
        if !matches!(upright, TOP | BOTTOM | CENTER) {
            return runs;
        }
        let seen = |run: &&Run| !run.letter.has(effect::HIDDEN);
        let above = runs.iter().filter(seen).map(|run| run.ascent).max();
        let below = runs.iter().filter(seen).map(|run| run.height - run.ascent);
        let (above, below) = (above.unwrap_or(0), below.max().unwrap_or(0));
        for run in &mut runs {
            let free = above + below - run.height;
            let ascent = match upright {
                TOP => above,
                BOTTOM => above - free,
                _ => above - free / 2,
            };
            run.raise += ascent - run.ascent;
            run.ascent = ascent;
        }
        runs
    }

    /// Los trozos de una línea que se escriben igual.
    pub fn runs(&mut self, from: usize, to: usize) -> Vec<Run> {
        let mut runs = Vec::new();
        for (from, to, letter) in self.document.letters(from, to) {
            let text = &self.document.text()[from..to];
            let mut start = 0;
            while start < text.len() {
                let small = is_small(text[start], &letter);
                let same = |unit: &&u16| is_small(**unit, &letter) == small;
                let count = text[start..].iter().take_while(same).count();
                let index = self.fonts.find(self.faces, &letter, small);
                let raise = self.fonts.raise(self.faces, &letter);
                let font = &self.fonts.list[index];
                runs.push(Run {
                    from: from + start,
                    to: from + start + count,
                    letter,
                    font: font.handle,
                    ascent: font.ascent + raise,
                    height: font.line,
                    raise,
                });
                start += count;
            }
        }
        runs
    }

    /// Lo que avanza una letra que no es una tabulación.
    fn advance(&mut self, at: usize, letter: &Letter) -> i32 {
        let unit = self.unit(at);
        let Some(seen) = shown(unit, letter, self.password) else {
            return 0;
        };
        let font = self.fonts.find(self.faces, letter, is_small(unit, letter));
        let spacing = match letter.spacing {
            0 => 0,
            spacing => self.fonts.pixels(spacing as i32),
        };
        (self.fonts.width(font, seen) + spacing).max(0)
    }

    /// Hasta dónde lleva una tabulación que empieza en `x`, desde el borde del texto.
    fn tab(&mut self, format: &Paragraph, x: i32, at: usize, end: usize) -> i32 {
        const PLACE: i32 = 0xFF_FFFF;
        const CENTER: i32 = 1;
        const RIGHT: i32 = 2;
        const DECIMAL: i32 = 3;
        // Tras la primera línea, la sangría de las demás hace de tope.
        let hanging = self.fonts.pixels(format.start + format.offset);
        let mut found: Option<(i32, i32)> = None;
        for &tab in &format.tabs {
            let place = self.fonts.pixels(tab & PLACE);
            if place > x && found.is_none_or(|(other, _)| place < other) {
                found = Some((place, tab >> 24 & 0xF));
            }
        }
        if format.offset > 0 && hanging > x && found.is_none_or(|(other, _)| hanging < other) {
            found = Some((hanging, 0));
        }
        let Some((place, kind)) = found else {
            let every = self.fonts.pixels(self.fonts.tab).max(1);
            return (x / every + 1) * every;
        };
        if !matches!(kind, CENTER | RIGHT | DECIMAL) {
            return place;
        }
        // Lo que mide lo que va detrás, hasta la siguiente.
        let mut width = 0;
        let stops = |unit: u16| {
            let is_point = [b',' as u16, b'.' as u16].contains(&unit);
            matches!(unit, TAB | END | LINE) || kind == DECIMAL && is_point
        };
        for next in at + 1..end {
            if stops(self.unit(next)) {
                break;
            }
            let letter = self.document.letter(next);
            width += self.advance(next, &letter);
        }
        let back = if kind == CENTER { width / 2 } else { width };
        (place - back).max(x)
    }

    /// Reparte un párrafo en líneas.
    pub fn arrange(&mut self, index: usize, room: Room, mut top: i32, to: &mut Vec<Line>) {
        let document = self.document;
        let format = document.paragraph(index).clone();
        let (start, end) = (
            document.paragraph_start(index),
            document.paragraph_end(index),
        );
        let right = room.width - self.fonts.pixels(format.right);
        let mut from = start;
        while from < end {
            let is_first = from == start;
            let left = self.indent(&format, index, is_first);
            let limit = match room.wraps {
                true => right.max(left + 1),
                false => i32::MAX,
            };
            let (next, width) = self.fit(&format, from, end, left, limit);
            let mut line = Line {
                start: from,
                end: next,
                top,
                height: 0,
                ascent: 0,
                before: 0,
                left,
                width,
                hang: 0,
                stretch: 0,
                is_first,
                paragraph: index,
            };
            if is_first && format.numbering != number::NONE {
                line.hang = left - self.fonts.pixels(format.start);
            }
            self.set_height(&mut line, &format, next == end);
            self.align(&mut line, &format, right, next == end);
            top += line.height;
            from = next;
            to.push(line);
        }
    }

    /// Dónde empieza el texto de una línea.
    fn indent(&mut self, format: &Paragraph, index: usize, is_first: bool) -> i32 {
        let first = self.fonts.pixels(format.start);
        let others = self.fonts.pixels(format.start + format.offset).max(0);
        match is_first {
            false => others,
            true if format.numbering == number::NONE => first.max(0),
            true => {
                // El texto va detrás del número.
                let text = number_text(self.document, index);
                let letter = self.number_letter(index);
                let width = self.fonts.text_width(self.faces, &letter, &text);
                let tab = self.fonts.pixels(format.start + format.number_tab as i32);
                let gap = self.fonts.pixels(60);
                others.max(tab).max(first + width + gap)
            }
        }
    }

    /// Cómo se escribe el número: como el final de su párrafo.
    pub fn number_letter(&self, index: usize) -> Letter {
        let mut letter = self.document.letter(self.document.paragraph_end(index) - 1);
        letter.set(
            effect::UNDERLINE | effect::STRIKE_OUT | effect::HIDDEN,
            false,
        );
        letter
    }

    /// Hasta dónde llega una línea, y lo que miden sus letras sin los espacios del final.
    fn fit(
        &mut self,
        format: &Paragraph,
        from: usize,
        end: usize,
        left: i32,
        limit: i32,
    ) -> (usize, i32) {
        let mut x = left;
        // Lo último que no es un espacio.
        let mut used = left;
        // Por donde se puede partir, y lo que mide hasta ahí.
        let mut cut: Option<(usize, i32)> = None;
        for (run_from, run_to, letter) in self.document.letters(from, end) {
            for at in run_from..run_to {
                let unit = self.unit(at);
                if matches!(unit, END | LINE) {
                    return (at + 1, used - left);
                }
                let next = match unit {
                    TAB if !letter.has(effect::HIDDEN) => self.tab(format, x, at, end),
                    _ => x + self.advance(at, &letter),
                };
                if at > from && is_ideograph(unit) {
                    cut = Some((at, used));
                }
                if next > limit && !is_space(unit) && at > from && !is_low(unit) {
                    let (at, used) = cut.unwrap_or((at, used));
                    return (at, used - left);
                }
                x = next;
                if !is_space(unit) {
                    used = x;
                }
                if is_space(unit) || matches!(unit, 0x2D | 0x2010 | 0x2013 | 0x2014 | SOFT_HYPHEN) {
                    cut = Some((at + 1, used));
                }
            }
        }
        (end, used - left)
    }

    fn set_height(&mut self, line: &mut Line, format: &Paragraph, is_last: bool) {
        let (mut above, mut below) = (0, 0);
        // El salto solo cuenta si no hay nada más.
        let text = &self.document.text()[line.start..line.end];
        let is_break = matches!(text.last(), Some(&(END | LINE)));
        let end = match is_break && text.len() > 1 {
            true => line.end - 1,
            false => line.end,
        };
        for run in self.runs(line.start, end) {
            if !run.letter.has(effect::HIDDEN) {
                above = above.max(run.ascent);
                below = below.max(run.height - run.ascent);
            }
        }
        if above + below == 0 {
            let letter = self.document.letter(line.end - 1);
            let (height, ascent) = self.fonts.size(self.faces, &letter);
            (above, below) = (ascent, height - ascent);
        }
        let usual = above + below;
        let asked = self.fonts.pixels(format.line);
        let height = match format.rule {
            1 => usual * 3 / 2,
            2 => usual * 2,
            3 => usual.max(asked),
            4 if asked > 0 => asked,
            // En veinteavos de línea.
            5 if format.line > 0 => (usual * format.line / 20).max(1),
            _ => usual,
        };
        if line.is_first {
            line.before = self.fonts.pixels(format.before);
        }
        let after = if is_last {
            self.fonts.pixels(format.after)
        } else {
            0
        };
        line.ascent = line.before + above.min(height);
        line.height = line.before + height + after;
    }

    fn align(&mut self, line: &mut Line, format: &Paragraph, right: i32, is_last: bool) {
        let free = (right - line.left - line.width).max(0);
        match format.alignment {
            align::RIGHT => line.left += free,
            align::CENTER => line.left += free / 2,
            align::JUSTIFY if !is_last => {
                let text = &self.document.text()[line.start..line.end];
                let used = text.iter().rposition(|&unit| !is_space(unit));
                let spaces = text[..used.unwrap_or(0)]
                    .iter()
                    .filter(|&&unit| unit == 0x20);
                let spaces = spaces.count() as i32;
                if spaces > 0 && !text.contains(&LINE) {
                    line.stretch = (free << 8) / spaces;
                }
            }
            _ => {}
        }
    }

    /// Dónde empieza cada letra de una línea, y dónde acaba la última.
    pub fn places(&mut self, line: &Line) -> Vec<i32> {
        let format = self.document.paragraph(line.paragraph).clone();
        let mut places = Vec::with_capacity(line.end - line.start + 1);
        let mut x = line.left;
        let mut spaces = 0;
        for (from, to, letter) in self.document.letters(line.start, line.end) {
            for at in from..to {
                places.push(x + ((spaces * line.stretch) >> 8));
                match self.unit(at) {
                    TAB if !letter.has(effect::HIDDEN) => {
                        x = self.tab(&format, x, at, line.end);
                    }
                    unit => {
                        x += self.advance(at, &letter);
                        spaces += (unit == 0x20) as i32;
                    }
                }
            }
        }
        places.push(x + ((spaces * line.stretch) >> 8));
        places
    }
}

/// El número de un párrafo de una lista, con sus signos.
pub fn number_text(document: &Document, index: usize) -> Vec<u16> {
    let format = document.paragraph(index);
    if format.numbering == number::BULLET {
        return alloc::vec![0x2022];
    }
    if format.number_style & 0xF00 == number::HIDDEN {
        return Vec::new();
    }
    // Sigue la cuenta de los de antes con la misma lista.
    let is_same = |other: &Paragraph| {
        (other.numbering, other.number_style, other.number_start)
            == (format.numbering, format.number_style, format.number_start)
    };
    let before = (0..index).rev();
    let before = before.take_while(|&other| is_same(document.paragraph(other)));
    let value = format.number_start.max(1) as usize + before.count();
    let digits = match format.numbering {
        number::LOWER_LETTER => letters(value, b'a'),
        number::UPPER_LETTER => letters(value, b'A'),
        number::LOWER_ROMAN => roman(value).to_ascii_lowercase(),
        number::UPPER_ROMAN => roman(value),
        _ => alloc::format!("{value}"),
    };
    let text = match format.number_style & 0xF00 {
        number::PARENTHESES => alloc::format!("({digits})"),
        number::PERIOD => alloc::format!("{digits}."),
        number::PLAIN => digits,
        _ => alloc::format!("{digits})"),
    };
    text.encode_utf16().collect()
}

/// a, b… z, aa, bb…
fn letters(value: usize, first: u8) -> String {
    let letter = (first + ((value - 1) % 26) as u8) as char;
    core::iter::repeat_n(letter, (value - 1) / 26 + 1).collect()
}

fn roman(mut value: usize) -> String {
    const PARTS: [(usize, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut text = String::new();
    for (worth, sign) in PARTS {
        while value >= worth {
            text.push_str(sign);
            value -= worth;
        }
    }
    text
}

// Todas las líneas.

/// Las líneas de todo el texto.
pub struct Layout {
    pub lines: Vec<Line>,
    /// Lo que mide la más larga.
    pub width: i32,
}

impl Layout {
    pub fn new() -> Self {
        Self {
            lines: Vec::new(),
            width: 0,
        }
    }

    pub fn height(&self) -> i32 {
        self.lines.last().map_or(0, |line| line.top + line.height)
    }

    /// Coloca todo otra vez.
    pub fn arrange(&mut self, measure: &mut Measure, room: Room) {
        self.lines.clear();
        for index in 0..measure.document.paragraph_count() {
            measure.arrange(index, room, self.height(), &mut self.lines);
        }
        self.measure_width();
    }

    /// Coloca solo unos párrafos. Había `old` y ahora hay `new`, y lo de detrás se ha movido
    /// `moved` letras. Dice entre qué alturas hay que volver a dibujar.
    pub fn update(
        &mut self,
        measure: &mut Measure,
        room: Room,
        first: usize,
        (old, new): (usize, usize),
        moved: isize,
    ) -> (i32, i32) {
        let from = self.lines.partition_point(|line| line.paragraph < first);
        let to = self
            .lines
            .partition_point(|line| line.paragraph < first + old);
        let top = match from {
            0 => 0,
            _ => self.lines[from - 1].top + self.lines[from - 1].height,
        };
        let before = self.lines[to - 1].top + self.lines[to - 1].height;
        let mut lines = Vec::new();
        let mut now = top;
        for index in first..first + new {
            measure.arrange(index, room, now, &mut lines);
            now = lines.last().map_or(now, |line| line.top + line.height);
        }
        for line in &mut self.lines[to..] {
            line.start = line.start.wrapping_add_signed(moved);
            line.end = line.end.wrapping_add_signed(moved);
            line.top += now - before;
            line.paragraph = line.paragraph + new - old;
        }
        self.lines.splice(from..to, lines);
        self.measure_width();
        (top, if now == before { now } else { i32::MAX })
    }

    fn measure_width(&mut self) {
        let widths = self.lines.iter().map(|line| line.left + line.width);
        self.width = widths.max().unwrap_or(0);
    }

    /// La línea de una posición. En el corte de una línea ajustada hay dos: `at_end` elige
    /// la de arriba.
    pub fn line_of(&self, at: usize, at_end: bool) -> usize {
        let line = self.lines.partition_point(|line| line.start <= at).max(1) - 1;
        match at_end && line > 0 && self.lines[line].start == at {
            true => line - 1,
            false => line,
        }
    }

    /// La que hay a una altura, o la más cercana.
    pub fn line_at(&self, y: i32) -> usize {
        self.lines.partition_point(|line| line.top <= y).max(1) - 1
    }
}
