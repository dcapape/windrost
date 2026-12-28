//! El control: lo que guarda, y lo que cambia lo que guarda.
//!
//! Los cambios no avisan a nadie: apuntan en `todo` lo que queda por hacer, y `settle` lo
//! hace al acabar cada mensaje, cuando ya nadie tiene prestado el estado. Así el programa
//! puede volver a llamar al control desde un aviso.

use crate::base::*;
use crate::document::*;
use crate::draw::theme;
use crate::format::*;
use crate::host::{
    self, client, command, host, is_enabled, notify_with, redraw_part, system_color,
};
use crate::layout::*;
use crate::links;
use crate::model::{Model, Moved};
use crate::native::*;
use crate::ole;
use crate::print::Printing;
use crate::system::*;
use alloc::rc::Rc;
use alloc::vec::Vec;

/// Estilos.
pub mod es {
    pub const CENTER: u32 = 0x1;
    pub const RIGHT: u32 = 0x2;
    pub const MULTILINE: u32 = 0x4;
    pub const PASSWORD: u32 = 0x20;
    pub const AUTO_HORIZONTAL: u32 = 0x80;
    pub const KEEP_SELECTION: u32 = 0x100;
    pub const READ_ONLY: u32 = 0x800;
    pub const WANT_RETURN: u32 = 0x1000;
    pub const KEEP_BARS: u32 = 0x2000;
    pub const SELECTION_BAR: u32 = 0x100_0000;
}

/// Avisos que el programa pide con `EM_SETEVENTMASK`.
pub mod event {
    pub const CHANGE: u32 = 0x1;
    pub const UPDATE: u32 = 0x2;
    pub const SCROLL: u32 = 0x4;
    pub const KEYS: u32 = 0x1_0000;
    pub const MOUSE: u32 = 0x2_0000;
    pub const RESIZE: u32 = 0x4_0000;
    pub const SELECTION: u32 = 0x8_0000;
    pub const PROTECTED: u32 = 0x20_0000;
    pub const LINK: u32 = 0x400_0000;
}

/// Avisos por `WM_COMMAND` y por `WM_NOTIFY`.
pub mod en {
    pub const SET_FOCUS: u32 = 0x100;
    pub const KILL_FOCUS: u32 = 0x200;
    pub const CHANGE: u32 = 0x300;
    pub const UPDATE: u32 = 0x400;
    pub const MAX_TEXT: u32 = 0x501;
    pub const HORIZONTAL_SCROLL: u32 = 0x601;
    pub const VERTICAL_SCROLL: u32 = 0x602;
    pub const FILTER: i32 = 0x700;
    pub const RESIZE: i32 = 0x701;
    pub const SELECTION: i32 = 0x702;
    pub const PROTECTED: i32 = 0x704;
    pub const LINK: i32 = 0x70B;
}

/// Lo que ocupa la franja de la izquierda desde la que se eligen líneas.
pub const BAR: i32 = 10;

/// Lo que queda por hacer al acabar un mensaje.
#[derive(Clone, Copy, Default)]
pub struct Todo {
    pub selection: bool,
    pub text: bool,
    /// Han cambiado las barras o el sitio del cursor.
    pub view: bool,
    /// Hay que enseñar el cursor si se ve la selección, o en cualquier caso.
    pub show: bool,
    pub must_show: bool,
    pub size: bool,
    pub is_full: bool,
}

pub struct Rich {
    pub window: u64,
    pub document: Document,
    pub faces: Faces,
    /// El formato normal.
    pub normal: Letter,
    pub normal_paragraph: Rc<Paragraph>,
    pub fonts: Fonts,
    pub layout: Layout,
    /// Con qué ancho se ha colocado.
    room: Room,
    /// Donde empezó la selección, y donde está el cursor.
    pub anchor: usize,
    pub caret: usize,
    /// El cursor va al final de una línea ajustada, y no al principio de la siguiente.
    pub at_end: bool,
    /// A qué distancia del borde sube y baja el cursor.
    pub goal: Option<i32>,
    /// El formato de lo que se escriba, si se ha cambiado sin elegir nada.
    pub typing: Option<Letter>,
    pub history: History,
    pub scroll: Point,
    pub events: u32,
    /// `None` es el del sistema.
    pub back: Option<u32>,
    pub limit: usize,
    pub options: u32,
    pub is_multiline: bool,
    pub wraps: bool,
    pub finds_links: bool,
    pub is_plain: bool,
    pub is_modified: bool,
    pub overwrites: bool,
    pub hides_selection: bool,
    pub is_quiet: bool,
    pub has_focus: bool,
    pub password: u16,
    /// Lo que se separa el texto de cada borde.
    pub insets: Rect,
    /// Lo que mide la franja de la izquierda, si la tiene.
    pub bar_width: i32,
    /// Las barras que puede tener.
    pub bars: (bool, bool),
    pub font: u64,
    pub edit_style: u32,
    pub languages: u32,
    pub typography: u32,
    pub printing: Option<Printing>,
    pub ole: u64,
    /// El objeto de `ole.rs` que es parte de un control sin ventana, y su dueño.
    face: u64,
    pub owner: u64,
    /// No avisa de los cambios.
    pub is_silent: bool,
    /// Los de `bUnderlineColor`, desde el 1.
    pub effect_colors: [u32; 16],
    /// Lo que comparte con los objetos de `ITextDocument`.
    pub model: Rc<Model>,
    pub drag: crate::input::Drag,
    pub todo: Todo,
    last_height: i32,
}

impl Drop for Rich {
    fn drop(&mut self) {
        self.model.close();
        // SAFETY: la referencia es de aquí.
        unsafe {
            crate::object::release(self.ole);
            if self.face != 0 {
                ole::Held::release(self.face);
            }
        }
    }
}

/// Puntos por pulgada de la pantalla.
pub fn screen_dpi() -> i32 {
    const VERTICAL_DPI: i32 = 90;
    // SAFETY: el contexto se devuelve aquí.
    unsafe {
        let context = GetDC(0);
        let dpi = GetDeviceCaps(context, VERTICAL_DPI);
        ReleaseDC(0, context);
        if dpi > 0 { dpi } else { 96 }
    }
}

/// Con saltos de párrafo de una sola letra. Si es de una línea, acaba en el primero.
pub fn clean(text: &[u16], is_multiline: bool) -> Vec<u16> {
    let mut clean = Vec::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let (unit, count) = match text[at..] {
            // Un corte de línea que no es del texto.
            [END, END, FEED, ..] => {
                at += 3;
                continue;
            }
            [END, FEED, ..] => (END, 2),
            [END | FEED, ..] => (END, 1),
            [0, ..] => (0x20, 1),
            _ => (text[at], 1),
        };
        if unit == END && !is_multiline {
            break;
        }
        clean.push(unit);
        at += count;
    }
    clean
}

impl Rich {
    pub fn create(window: u64, creation: &Creation) -> Self {
        const CLIENT_EDGE: u32 = 0x200;
        const NORMAL_SIZE: i32 = 195;
        const BULLET: u16 = 0x25CF;
        const KNOWN: u32 = 0xC0
            | es::KEEP_SELECTION
            | es::READ_ONLY
            | es::WANT_RETURN
            | es::SELECTION_BAR
            | 0x8000;
        let style = creation.style;
        let mut faces = Faces::new();
        let mut normal = Letter::new(faces.number(&face("Segoe UI")), NORMAL_SIZE);
        // SAFETY: solo lee un número.
        normal.language = unsafe { GetUserDefaultLangID() } as u32;
        let is_multiline = style & es::MULTILINE != 0;
        let has_edge = style & ws::BORDER != 0 || creation.ex_style & CLIENT_EDGE != 0;
        let sideways = es::AUTO_HORIZONTAL | ws::HORIZONTAL_SCROLL;
        let normal_paragraph = Rc::new(Paragraph {
            alignment: match style & (es::CENTER | es::RIGHT) {
                es::CENTER => align::CENTER,
                es::RIGHT => align::RIGHT,
                _ => align::LEFT,
            },
            ..Paragraph::default()
        });
        let document = Document::new(normal, normal_paragraph.clone());
        let mut rich = Self {
            window,
            document,
            faces,
            normal,
            normal_paragraph,
            fonts: Fonts::new(0, screen_dpi()),
            layout: Layout::new(),
            room: Room {
                width: 0,
                wraps: false,
            },
            anchor: 0,
            caret: 0,
            at_end: false,
            goal: None,
            typing: None,
            history: History::new(),
            scroll: Point::default(),
            events: 0,
            back: None,
            limit: 32767,
            options: style & KNOWN,
            is_multiline,
            wraps: is_multiline && style & sideways == 0,
            finds_links: false,
            is_plain: false,
            is_modified: false,
            overwrites: false,
            hides_selection: false,
            is_quiet: false,
            has_focus: false,
            password: if style & es::PASSWORD != 0 { BULLET } else { 0 },
            insets: Rect::new(1, has_edge as i32, 1, 0),
            bars: (
                style & ws::HORIZONTAL_SCROLL != 0,
                style & ws::VERTICAL_SCROLL != 0 && is_multiline,
            ),
            font: 0,
            edit_style: 0,
            languages: 0x182,
            typography: 0,
            printing: None,
            ole: 0,
            face: 0,
            owner: 0,
            is_silent: false,
            effect_colors: crate::view::EFFECT_COLORS,
            bar_width: BAR,
            model: Model::new(window),
            drag: Default::default(),
            todo: Todo {
                view: true,
                ..Todo::default()
            },
            last_height: 0,
        };
        rich.arrange();
        if !creation.title.is_null() && creation.title as u64 >> 16 != 0 {
            // SAFETY: es el texto con el que se crea la ventana.
            let title = unsafe { read_text(creation.title as u64, false) };
            rich.set_text(&title);
            rich.todo.text = false;
        }
        rich
    }

    // Medidas.

    /// Dónde va el texto dentro de la ventana.
    pub fn area(&self) -> Rect {
        let all = client(self.window);
        let insets = &self.insets;
        let (left, top) = (all.left + insets.left, all.top + insets.top);
        Rect::new(
            left,
            top,
            (all.right - insets.right).max(left),
            (all.bottom - insets.bottom).max(top),
        )
    }

    pub fn bar(&self) -> i32 {
        match self.options & es::SELECTION_BAR {
            0 => 0,
            _ => self.bar_width,
        }
    }

    /// Dónde está en la ventana la esquina del texto.
    pub fn origin(&self) -> Point {
        let area = self.area();
        Point {
            x: area.left + self.bar() - self.scroll.x,
            y: area.top - self.scroll.y,
        }
    }

    fn wanted_room(&self) -> Room {
        Room {
            width: (self.area().width() - self.bar()).max(1),
            wraps: self.wraps,
        }
    }

    pub fn measuring<T>(&mut self, action: impl FnOnce(&mut Layout, &mut Measure) -> T) -> T {
        let mut measure = Measure {
            document: &self.document,
            faces: &self.faces,
            fonts: &mut self.fonts,
            password: self.password,
        };
        action(&mut self.layout, &mut measure)
    }

    /// Coloca todo otra vez.
    pub fn arrange(&mut self) {
        let room = self.wanted_room();
        self.room = room;
        self.measuring(|layout, measure| layout.arrange(measure, room));
        self.printing = None;
        self.laid_out();
        self.dirty(0, i32::MAX);
    }

    /// Coloca todo si ha cambiado el ancho.
    pub fn fit(&mut self) -> bool {
        let is_new = self.wanted_room() != self.room;
        if is_new {
            self.arrange();
        }
        is_new
    }

    fn laid_out(&mut self) {
        self.todo.view = true;
        let height = self.layout.height();
        self.todo.size |= core::mem::replace(&mut self.last_height, height) != height;
        self.scroll_to(self.scroll.x, self.scroll.y);
    }

    /// Pide que se vuelva a dibujar entre dos alturas del texto.
    pub fn dirty(&mut self, top: i32, bottom: i32) {
        if self.is_quiet {
            return;
        }
        let all = client(self.window);
        let y = self.origin().y;
        // Desde arriba del todo, o hasta el final, aunque esté desplazado.
        let area = Rect::new(
            all.left,
            match top {
                0 => all.top,
                _ => top.saturating_add(y).max(all.top),
            },
            all.right,
            match bottom {
                i32::MAX => all.bottom,
                _ => bottom.saturating_add(y).min(all.bottom),
            },
        );
        if area.top < area.bottom {
            redraw_part(self.window, &area);
        }
    }

    /// Lo mismo, con las líneas entre dos sitios.
    pub fn dirty_range(&mut self, from: usize, to: usize) {
        let (from, to) = (from.min(to), from.max(to));
        let first = &self.layout.lines[self.layout.line_of(from, true)];
        let last = &self.layout.lines[self.layout.line_of(to, false)];
        self.dirty(first.top, last.top + last.height);
    }

    // Selección.

    pub fn range(&self) -> (usize, usize) {
        (self.anchor.min(self.caret), self.anchor.max(self.caret))
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.caret
    }

    /// Elige, y olvida lo que se estuviera haciendo.
    pub fn select(&mut self, anchor: usize, caret: usize) {
        self.select_at(anchor, caret, false);
    }

    pub fn select_at(&mut self, anchor: usize, caret: usize, at_end: bool) {
        let old = (self.anchor, self.caret);
        self.at_end = at_end;
        self.goal = None;
        self.todo.view = true;
        if old == (anchor, caret) {
            return;
        }
        self.history.close();
        self.typing = None;
        self.move_selection(anchor, caret);
    }

    fn move_selection(&mut self, anchor: usize, caret: usize) {
        let old = (self.anchor, self.caret);
        if old == (anchor, caret) {
            return;
        }
        (self.anchor, self.caret) = (anchor, caret);
        self.todo.selection = true;
        self.todo.view = true;
        let length = self.document.text().len();
        let old = (old.0.min(length), old.1.min(length));
        if old.0 != old.1 || anchor != caret {
            if old.0 == anchor {
                self.dirty_range(old.1, caret);
            } else {
                self.dirty_range(old.0, old.1);
                self.dirty_range(anchor, caret);
            }
        }
    }

    // Cambios.

    /// El formato con el que se escribe donde está el cursor.
    pub fn typing_letter(&self) -> Letter {
        let (from, to) = self.range();
        self.typing.unwrap_or_else(|| self.letter_between(from, to))
    }

    /// El formato con el que sigue lo que se escriba entre dos sitios.
    pub fn letter_between(&self, from: usize, to: usize) -> Letter {
        let document = &self.document;
        let from = from.min(document.length());
        let next = document.letter(from);
        let mut letter = match from < to || document.starts_paragraph(from) {
            true => next,
            false => document.letter(from - 1),
        };
        let is_inside = letter.has(effect::FIXED_LINK) && next.has(effect::FIXED_LINK);
        if !is_inside || letter.has(effect::HIDDEN) {
            letter.set(effect::LINK | effect::FIXED_LINK, false);
        }
        if !next.has(effect::HIDDEN) {
            letter.set(effect::HIDDEN, false);
        }
        letter
    }

    /// Un trozo para poner entre dos sitios, con las letras de una sola forma.
    pub fn plain_piece(&self, from: usize, to: usize, text: Vec<u16>, letter: Letter) -> Piece {
        let document = &self.document;
        let (first, last) = (document.paragraph_of(from), document.paragraph_of(to));
        // Si se quita un párrafo entero queda el formato del siguiente.
        let is_whole = text.is_empty() && from == document.paragraph_start(first);
        let kept = document.paragraph(if is_whole { last } else { first });
        let breaks = text.iter().filter(|&&unit| unit == END).count();
        Piece {
            letters: alloc::vec![(text.len(), letter)],
            paragraphs: alloc::vec![kept.clone(); breaks + 1],
            text,
        }
    }

    /// Hace unos cambios y los apunta para deshacerlos. Cada uno cuenta con los de antes.
    pub fn edit(&mut self, kind: Kind, changes: Vec<Change>, after: Selection, keep: bool) {
        let before = (self.anchor, self.caret);
        let mut undo = Vec::with_capacity(changes.len());
        for change in changes {
            undo.push(self.apply(change));
        }
        if keep {
            self.history.record(Step {
                changes: undo,
                kind,
                before,
                after,
            });
        } else {
            self.history.forget();
        }
        self.typing = None;
        self.at_end = false;
        self.goal = None;
        self.move_selection(after.0, after.1);
        self.changed();
    }

    fn changed(&mut self) {
        self.is_modified = true;
        self.model.changed();
        self.printing = None;
        self.todo.text = true;
        self.laid_out();
    }

    /// Hace un cambio y vuelve a colocar lo que toca. Devuelve el contrario.
    fn apply(&mut self, change: Change) -> Change {
        let document = &self.document;
        let (first, old, new, moved) = match &change {
            Change::Text { at, length, piece } => {
                let first = document.paragraph_of(*at);
                let old = document.paragraph_of(at + length) - first + 1;
                let moved = piece.text.len() as isize - *length as isize;
                (first, old, piece.breaks() + 1, moved)
            }
            Change::Letters { at, letters } => {
                let length: usize = letters.iter().map(|run| run.0).sum();
                let first = document.paragraph_of(*at);
                let count = document.paragraph_of((at + length).max(1) - 1) - first + 1;
                (first, count, count, 0)
            }
            Change::Paragraphs { first, formats } => (*first, formats.len(), formats.len(), 0),
        };
        if let Some(moved) = change.moved() {
            self.model.moved(moved);
        }
        let undo = change.apply(&mut self.document);
        if self.finds_links {
            links::mark(&mut self.document, first, new);
        }
        // Los números de detrás dependen de los de delante.
        let is_counted = |&index: &usize| self.document.paragraph(index).numbering > number::BULLET;
        let rest = first + new..self.document.paragraph_count();
        let more = rest.take_while(is_counted).count();
        let (counts, room) = ((old + more, new + more), self.room);
        let (top, bottom) =
            self.measuring(|layout, measure| layout.update(measure, room, first, counts, moved));
        self.dirty(top, bottom);
        undo
    }

    /// Cambia lo elegido por un texto sin formato.
    pub fn replace(&mut self, kind: Kind, text: Vec<u16>, keep: bool) {
        let (from, to) = self.range();
        self.replace_range(kind, from, to, text, keep);
    }

    pub fn replace_range(
        &mut self,
        kind: Kind,
        from: usize,
        to: usize,
        text: Vec<u16>,
        keep: bool,
    ) {
        // El último final de párrafo no se puede quitar.
        let to = to.min(self.document.length());
        let from = from.min(to);
        if from == to && text.is_empty() {
            return;
        }
        let letter = self.typing_letter();
        let is_deleting = text.is_empty();
        let after = from + text.len();
        let piece = self.plain_piece(from, to, text, letter);
        let change = Change::Text {
            at: from,
            length: to - from,
            piece,
        };
        let is_chosen = !self.is_empty();
        self.edit(kind, alloc::vec![change], (after, after), keep);
        if is_deleting && is_chosen {
            // Lo que se escriba ahora sigue como lo que había.
            self.typing = Some(letter);
        }
        self.todo.show = true;
    }

    /// Cambia lo elegido por un trozo con su formato.
    pub fn replace_piece(&mut self, kind: Kind, piece: Piece, keep: bool) {
        let (from, to) = self.range();
        let to = to.min(self.document.length());
        let from = from.min(to);
        let mut piece = piece;
        // La cola sigue en su párrafo.
        let last = self.document.paragraph(self.document.paragraph_of(to));
        *piece.paragraphs.last_mut().unwrap() = last.clone();
        let after = from + piece.text.len();
        let change = Change::Text {
            at: from,
            length: to - from,
            piece,
        };
        self.edit(kind, alloc::vec![change], (after, after), keep);
        self.todo.show = true;
    }

    /// Cambia todo por otro texto, sin vuelta atrás.
    pub fn load(&mut self, document: Document) {
        let lengths = (self.document.length(), document.length());
        self.model.moved((0, lengths.0, lengths.1));
        self.model.changed();
        self.document = document;
        if self.finds_links {
            links::mark_all(&mut self.document);
        }
        self.history.forget();
        self.typing = None;
        self.at_end = false;
        self.goal = None;
        if (self.anchor, self.caret) != (0, 0) {
            (self.anchor, self.caret) = (0, 0);
            self.todo.selection = true;
        }
        self.scroll = Point::default();
        self.arrange();
        self.todo.text = true;
        self.is_modified = false;
    }

    pub fn set_text(&mut self, text: &[u16]) {
        let text = clean(text, self.is_multiline);
        let mut document = Document::new(self.normal, self.normal_paragraph.clone());
        if !text.is_empty() {
            let breaks = text.iter().filter(|&&unit| unit == END).count();
            let piece = Piece {
                letters: alloc::vec![(text.len(), self.normal)],
                paragraphs: alloc::vec![self.normal_paragraph.clone(); breaks + 1],
                text,
            };
            document.swap(0, 0, piece);
        }
        self.load(document);
    }

    pub fn undo(&mut self, is_redo: bool) -> bool {
        let model = self.model.clone();
        let mut moved = |moved: Moved| model.moved(moved);
        let selection = match is_redo {
            false => self.history.undo(&mut self.document, &mut moved),
            true => self.history.redo(&mut self.document, &mut moved),
        };
        let Some((anchor, caret)) = selection else {
            return false;
        };
        if self.finds_links {
            links::mark_all(&mut self.document);
        }
        // Las líneas de antes ya no valen: se coloca todo antes de mover nada.
        self.arrange();
        self.typing = None;
        self.at_end = false;
        self.goal = None;
        self.move_selection(anchor, caret);
        self.changed();
        self.todo.show = true;
        true
    }

    // Formato.

    /// Cambia las letras entre dos sitios.
    pub fn format_letters(&mut self, from: usize, to: usize, change: impl Fn(&mut Letter)) {
        if from >= to {
            return;
        }
        let letters = self.document.letters(from, to);
        let letters = letters.map(|(from, to, mut letter)| {
            change(&mut letter);
            (to - from, letter)
        });
        let change = Change::Letters {
            at: from,
            letters: letters.collect(),
        };
        let selection = (self.anchor, self.caret);
        self.edit(Kind::Other, alloc::vec![change], selection, true);
    }

    pub fn chosen_paragraphs(&self) -> (usize, usize) {
        let (from, to) = self.range();
        self.paragraphs_between(from, to)
    }

    /// Los párrafos que toca un trozo: el primero, y detrás del último.
    pub fn paragraphs_between(&self, from: usize, to: usize) -> (usize, usize) {
        // El que empieza justo donde acaba lo elegido no cuenta.
        let last = if to > from { to - 1 } else { to };
        (
            self.document.paragraph_of(from),
            self.document.paragraph_of(last) + 1,
        )
    }

    pub fn format_paragraphs(&mut self, change: impl Fn(&mut Paragraph)) {
        let (first, end) = self.chosen_paragraphs();
        self.format_paragraphs_in(first, end, change);
    }

    pub fn format_paragraphs_in(
        &mut self,
        first: usize,
        end: usize,
        change: impl Fn(&mut Paragraph),
    ) {
        let formats = (first..end).map(|index| {
            let mut format = (**self.document.paragraph(index)).clone();
            change(&mut format);
            Rc::new(format)
        });
        let change = Change::Paragraphs {
            first,
            formats: formats.collect(),
        };
        let selection = (self.anchor, self.caret);
        self.edit(Kind::Other, alloc::vec![change], selection, true);
    }

    // Sitios.

    /// Dónde empieza cada letra de una línea.
    pub fn places(&mut self, line: usize) -> Vec<i32> {
        self.measuring(|layout, measure| measure.places(&layout.lines[line]))
    }

    /// La distancia de un sitio al borde del texto.
    pub fn x_of(&mut self, at: usize, at_end: bool) -> i32 {
        let line = self.layout.line_of(at, at_end);
        let start = self.layout.lines[line].start;
        let places = self.places(line);
        places[(at - start).min(places.len() - 1)]
    }

    /// El sitio de una línea más cercano a una distancia, y si es su final ajustado.
    pub fn at_x(&mut self, index: usize, x: i32) -> (usize, bool) {
        let places = self.places(index);
        let line = &self.layout.lines[index];
        let (start, end) = (line.start, line.end);
        let text = self.document.text();
        let is_cut = !matches!(text[end - 1], END | LINE);
        let last = if is_cut { end } else { end - 1 };
        let mut best = (last, i32::MAX);
        for at in start..=last {
            let is_place = at == last || !is_low(text[at]) && !self.document.is_hidden(at);
            let far = (places[at - start] - x).abs();
            if is_place && far < best.1 {
                best = (at, far);
            }
        }
        (best.0, is_cut && best.0 == end)
    }

    /// El sitio que hay en un punto de la ventana.
    pub fn at_point(&mut self, x: i32, y: i32) -> (usize, bool) {
        let origin = self.origin();
        let line = self.layout.line_at(y - origin.y);
        self.at_x(line, x - origin.x)
    }

    /// El cursor: dónde está en el texto y lo que mide.
    pub fn caret_box(&mut self) -> Rect {
        let x = self.x_of(self.caret, self.at_end);
        let letter = self.typing_letter();
        let (height, ascent) = self.fonts.size(&self.faces, &letter);
        let line = &self.layout.lines[self.layout.line_of(self.caret, self.at_end)];
        Rect::sized(x, line.top + line.ascent - ascent, 1, height)
    }

    // Desplazamiento.

    pub fn furthest(&self) -> Point {
        let area = self.area();
        let width = self.layout.width + 1 - (area.width() - self.bar());
        Point {
            x: if self.wraps { 0 } else { width.max(0) },
            y: match self.is_multiline {
                true => (self.layout.height() - area.height()).max(0),
                false => 0,
            },
        }
    }

    pub fn scroll_to(&mut self, x: i32, y: i32) {
        let most = self.furthest();
        let new = Point {
            x: x.clamp(0, most.x),
            y: y.clamp(0, most.y),
        };
        if new != self.scroll {
            self.scroll = new;
            self.todo.view = true;
            self.dirty(0, i32::MAX);
        }
    }

    /// Desplaza lo justo para que se vea el cursor.
    pub fn show_caret(&mut self) {
        let caret = self.caret_box();
        self.show_box(self.caret, self.at_end, caret.left, caret.right);
    }

    /// Lo mismo, con otro sitio del texto.
    pub fn show_place(&mut self, at: usize) {
        let left = self.x_of(at, false);
        self.show_box(at, false, left, left + 1);
    }

    fn show_box(&mut self, at: usize, at_end: bool, left: i32, right: i32) {
        let area = self.area();
        let (width, height) = (area.width() - self.bar(), area.height());
        let line = &self.layout.lines[self.layout.line_of(at, at_end)];
        let (top, bottom) = (line.top, line.top + line.height);
        let mut y = self.scroll.y;
        if bottom > y + height {
            y = bottom - height;
        }
        if top < y {
            y = top;
        }
        let mut x = self.scroll.x;
        if right > x + width {
            x = right - width + width / 4;
        }
        if left < x {
            x = left - width / 4;
        }
        self.scroll_to(x, y);
    }

    pub fn back_color(&self) -> u32 {
        const WINDOW: i32 = 5;
        const FACE: i32 = 15;
        let is_off = !is_enabled(self.window);
        let system = |index| system_color(self.window, index);
        self.back
            .unwrap_or_else(|| system(if is_off { FACE } else { WINDOW }))
    }

    pub fn text_color(&self) -> u32 {
        const WINDOW_TEXT: i32 = 8;
        match is_enabled(self.window) {
            true => system_color(self.window, WINDOW_TEXT),
            false => theme::TEXT_DISABLED,
        }
    }

    /// Cambia el formato normal, también en las letras que lo tienen.
    pub fn renew_letters(&mut self, new: Letter) {
        let old = core::mem::replace(&mut self.normal, new);
        let end = self.document.text().len();
        self.document.change_letters(0, end, |letter| {
            if *letter == old {
                *letter = new;
            }
        });
    }

    /// Cambia los párrafos que tienen el formato normal de antes por el de ahora.
    pub fn renew_paragraphs(&mut self, old: &Rc<Paragraph>) {
        let new = (0..self.document.paragraph_count()).map(|index| {
            let format = self.document.paragraph(index);
            match **format == **old {
                true => self.normal_paragraph.clone(),
                false => format.clone(),
            }
        });
        let new = new.collect();
        self.document.set_paragraphs(0, new);
    }

    /// El objeto de `ole.rs`, por la cara de una interfaz: uno propio de cada vez o, sin
    /// ventana, el que es parte del control. No cuenta una referencia nueva.
    pub fn face(&mut self, id: u128) -> u64 {
        if self.face == 0 {
            self.face = ole::create_in(self.model.clone(), self.owner);
        }
        match ole::is_document(id) {
            true => self.face + ole::DOCUMENT_FACE as u64,
            false => self.face,
        }
    }

    pub fn is_read_only(&self) -> bool {
        self.options & es::READ_ONLY != 0
    }

    pub fn shows_selection(&self) -> bool {
        !self.hides_selection && (self.has_focus || self.options & es::KEEP_SELECTION != 0)
    }
}

// Avisos.

pub fn rich<'a>(window: u64) -> Option<&'a mut Rich> {
    match host(window) {
        // SAFETY: es de un solo hilo, como una ventana, y no se libera mientras se usa.
        Some(host) => unsafe { (*host.control.get()).as_mut() },
        None if window == 0 => None,
        None => state::<Rich>(window),
    }
}

/// `SELCHANGE`.
#[repr(C, packed(4))]
struct SelectionChange {
    header: Header,
    range: [i32; 2],
    kind: u16,
    gap: u16,
}

/// `ENPROTECTED` y `ENLINK`.
#[repr(C, packed(4))]
pub struct About {
    header: Header,
    message: u32,
    wparam: u64,
    lparam: u64,
    range: [i32; 2],
}

pub fn notify_about(
    window: u64,
    code: i32,
    (message, wparam, lparam): (u32, u64, u64),
    (from, to): (usize, usize),
) -> bool {
    let mut about = About {
        header: Header::default(),
        message,
        wparam,
        lparam,
        range: [from as i32, to as i32],
    };
    notify_with(window, code, &mut about) != 0
}

/// Pregunta si se puede cambiar lo elegido, que puede estar protegido.
pub fn may_change(window: u64, message: (u32, u64, u64)) -> bool {
    rich(window).is_some_and(|rich| may_change_range(window, rich.range(), message))
}

/// Lo mismo, con el texto que hay entre dos sitios.
pub fn may_change_range(window: u64, range: (usize, usize), message: (u32, u64, u64)) -> bool {
    let Some(rich) = rich(window) else {
        return false;
    };
    let (from, to) = (range.0, range.1.min(rich.document.text().len()));
    let mut letters = rich.document.letters(from, to);
    let is_protected = letters.any(|(_, _, letter)| letter.has(effect::PROTECTED));
    drop(letters);
    if !is_protected || rich.events & event::PROTECTED == 0 {
        return true;
    }
    !notify_about(window, en::PROTECTED, message, range)
}

/// `GT_…`: qué clase de cosa hay elegida.
pub fn selection_type(rich: &Rich) -> u16 {
    const TEXT: u16 = 1;
    const SEVERAL: u16 = 4;
    match rich.range() {
        (from, to) if from == to => 0,
        (from, to) if to - from == 1 => TEXT,
        _ => TEXT | SEVERAL,
    }
}

/// Pide el tamaño que ocupa el texto: `REQRESIZE`.
pub fn request_size(window: u64) {
    #[repr(C, packed(4))]
    struct Asked {
        header: Header,
        area: Rect,
    }
    let Some(rich) = rich(window) else { return };
    let height = rich.layout.height() + rich.insets.top + rich.insets.bottom;
    let mut asked = Asked {
        header: Header::default(),
        area: Rect::new(0, 0, client(window).width(), height),
    };
    notify_with(window, en::RESIZE, &mut asked);
}

/// Hace lo que ha dejado pendiente un mensaje.
pub fn settle(window: u64) {
    let Some(rich) = rich(window) else { return };
    let todo = rich.todo;
    if rich.is_quiet {
        // Lo que se ve espera a que se pueda volver a dibujar.
        rich.todo = Todo {
            view: todo.view,
            show: todo.show,
            must_show: todo.must_show,
            ..Todo::default()
        };
    } else {
        rich.todo = Todo::default();
        let show = todo.must_show || todo.show && rich.shows_selection();
        if show {
            rich.show_caret();
        }
        if todo.view || rich.todo.view {
            crate::view::update(window, show);
        }
    }
    if let Some(host) = host(window) {
        host.flush();
    }
    let wants = |event: u32| {
        self::rich(window).is_some_and(|rich| rich.events & event != 0 && !rich.is_silent)
    };
    if todo.is_full {
        command(window, en::MAX_TEXT);
    }
    if todo.size && wants(event::RESIZE) {
        request_size(window);
    }
    if todo.selection && wants(event::SELECTION) {
        let Some(rich) = self::rich(window) else {
            return;
        };
        let (from, to) = rich.range();
        let mut change = SelectionChange {
            header: Header::default(),
            range: [from as i32, to as i32],
            kind: selection_type(rich),
            gap: 0,
        };
        notify_with(window, en::SELECTION, &mut change);
    }
    if todo.text {
        if wants(event::UPDATE) && host::is_visible(window) {
            command(window, en::UPDATE);
        }
        if wants(event::CHANGE) {
            command(window, en::CHANGE);
        }
    }
}
