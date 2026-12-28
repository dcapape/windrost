//! `ITextDocument`: el texto visto como objetos, para el programa que prefiere eso a mandar
//! mensajes. El documento da trozos (`ITextRange`), y cada trozo, sus formatos.
//!
//! Los objetos no guardan el control, sino algo que comparten con él y que sabe si sigue
//! vivo. Los trozos se apuntan ahí para que cada cambio del texto los mueva.

mod dispatch;
mod document;
mod files;
mod font;
mod names;
mod para;
mod range;
mod units;

pub use dispatch::INTERFACE as DISPATCH;
pub use document::{DOCUMENT, DOCUMENT_2, NO_CARET, TABLE};

use crate::document::Selection;
use crate::format::Letter;
use crate::rich::{Rich, rich, settle};
use alloc::rc::{Rc, Weak};
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};

const S_OK: i32 = 0;
/// Se ha entendido, pero no ha cambiado nada.
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// El objeto es de una ventana que ya no está.
const CO_E_RELEASED: i32 = 0x8004_01FF_u32 as i32;

const TRUE: i32 = -1;
const FALSE: i32 = 0;
/// No es igual en todo el trozo.
const UNDEFINED: i32 = -9_999_999;
const TOGGLE: i32 = -9_999_998;
const AUTO_COLOR: i32 = -9_999_997;
const DEFAULT: i32 = -9_999_996;
const SUSPEND: i32 = -9_999_995;
const RESUME: i32 = -9_999_994;

/// Las medidas del programa van en puntos, y las de dentro, en veinteavos.
const TWIPS: f32 = 20.0;

/// `IID_ITextDocument` y las que siguen solo cambian en el primer número.
const fn text_interface(last: u32) -> u128 {
    ((0x8CC4_97C0 + last) as u128) << 96 | 0xA1DF_11CE_8098_00AA_0047_BE5D
}

/// Una medida del programa, en veinteavos.
fn as_twips(value: f32) -> i32 {
    (value * TWIPS + 0.5_f32.copysign(value)) as i32
}

/// Las de la segunda versión.
const fn second_interface(last: u32) -> u128 {
    ((0xC241_F5E0 + last) as u128) << 96 | 0x7206_11D8_A2C7_00A0_D1D6_C6B3
}

const fn as_bool(is: bool) -> i32 {
    if is { TRUE } else { FALSE }
}

/// Resultado de algo que puede no haber hecho nada.
const fn done(is_done: bool) -> i32 {
    if is_done { S_OK } else { S_FALSE }
}

/// Dónde está un trozo.
pub struct Place {
    from: Cell<usize>,
    to: Cell<usize>,
    /// El formato de lo que se escriba en él, si está vacío y el programa lo ha cambiado.
    letter: Cell<Option<Letter>>,
    gravity: Cell<i32>,
}

/// Lo que comparten el control y sus objetos.
pub struct Model {
    /// Cero cuando ya no está.
    window: Cell<u64>,
    places: RefCell<Vec<Weak<Place>>>,
    /// Cuántas veces se ha pedido que no se dibuje.
    frozen: Cell<i32>,
    is_saved: Cell<bool>,
    file: RefCell<Option<files::File>>,
    /// Lo de la selección que en un trozo va en `Place`.
    gravity: Cell<i32>,
    /// Qué cursor quiere el programa.
    pub caret: Cell<i32>,
    /// Lo que dijo el programa, o cero si no lo ha dicho.
    undo_limit: Cell<i32>,
    /// Un `ITextMsgFilter` del programa, o cero.
    filter: Cell<u64>,
}

/// Cómo mueve un cambio a dos sitios: en `at` se quitan `old` y se ponen `new`.
pub fn moved((from, to): (usize, usize), (at, old, new): Moved) -> (usize, usize) {
    let end = at + old;
    let later = |place: usize| place - old + new;
    let to = match to {
        _ if to <= at => to,
        _ if to < end => at,
        _ => later(to),
    };
    let from = match from {
        _ if from <= at => from,
        _ if from < end => at + new,
        _ => later(from),
    };
    (from.min(to), to)
}

/// Dónde se ha cambiado el texto, cuánto se ha quitado y cuánto se ha puesto.
pub type Moved = (usize, usize, usize);

impl Model {
    pub fn new(window: u64) -> Rc<Self> {
        Rc::new(Self {
            window: Cell::new(window),
            places: RefCell::default(),
            frozen: Cell::new(0),
            is_saved: Cell::new(false),
            file: RefCell::default(),
            gravity: Cell::new(0),
            caret: Cell::new(0),
            undo_limit: Cell::new(0),
            filter: Cell::new(0),
        })
    }

    pub fn window(&self) -> u64 {
        self.window.get()
    }

    pub fn close(&self) {
        self.window.set(0);
        // SAFETY: es la referencia que se guardó.
        unsafe { crate::object::release(self.filter.take()) };
    }

    /// Da un mensaje al objeto del programa que los mira antes, que puede cambiarlo. Si ya
    /// está atendido, devuelve su respuesta.
    pub fn filtered(&self, message: &mut (u32, u64, u64)) -> Option<u64> {
        type Handle = unsafe extern "system" fn(u64, *mut u32, *mut u64, *mut u64, *mut u64) -> i32;
        let filter = self.filter.get();
        if filter == 0 {
            return None;
        }
        let mut answer = 0;
        let (kind, wparam, lparam) = message;
        // SAFETY: es un objeto vivo, y los punteros valen durante la llamada.
        let result = unsafe {
            let handle = crate::object::method::<Handle>(filter, 4);
            handle(filter, kind, wparam, lparam, &mut answer)
        };
        (result == S_OK).then_some(answer)
    }

    pub fn changed(&self) {
        self.is_saved.set(false);
    }

    pub fn moved(&self, change: Moved) {
        self.places.borrow_mut().retain(|place| {
            let Some(place) = place.upgrade() else {
                return false;
            };
            let (from, to) = moved((place.from.get(), place.to.get()), change);
            place.set(from, to);
            true
        });
    }

    /// Un sitio nuevo, que se mueve con el texto.
    fn place(&self, (from, to): (usize, usize)) -> Rc<Place> {
        let place = Rc::new(Place {
            from: Cell::new(from),
            to: Cell::new(to),
            letter: Cell::new(None),
            gravity: Cell::new(0),
        });
        let mut places = self.places.borrow_mut();
        places.retain(|place| place.strong_count() > 0);
        places.push(Rc::downgrade(&place));
        place
    }

    /// Hace algo con el control, y después lo que haya dejado pendiente.
    fn with(&self, action: impl FnOnce(&mut Rich) -> i32) -> i32 {
        let window = self.window.get();
        let Some(rich) = rich(window) else {
            return CO_E_RELEASED;
        };
        let result = action(rich);
        settle(window);
        result
    }

    /// Lo mismo, si el texto se puede cambiar.
    fn change(&self, action: impl FnOnce(&mut Rich) -> i32) -> i32 {
        self.with(|rich| match rich.is_read_only() {
            true => E_ACCESSDENIED,
            false => action(rich),
        })
    }
}

impl Place {
    fn set(&self, from: usize, to: usize) {
        self.from.set(from);
        self.to.set(to);
        self.letter.set(None);
    }
}

/// Un trozo, o la selección del control si no tiene sitio propio.
#[derive(Clone)]
struct Span {
    model: Rc<Model>,
    place: Option<Rc<Place>>,
}

impl Span {
    fn get(&self, rich: &Rich) -> (usize, usize) {
        match &self.place {
            Some(place) => (place.from.get(), place.to.get()),
            None => rich.range(),
        }
    }

    /// Lo lleva a otro sitio. Dice si no estaba ya ahí.
    fn set(&self, rich: &mut Rich, from: usize, to: usize) -> bool {
        let (from, to) = fitted(rich, from, to);
        if (from, to) == self.get(rich) {
            return false;
        }
        match &self.place {
            Some(place) => place.set(from, to),
            None => {
                rich.select(from, to);
                rich.todo.show = true;
            }
        }
        true
    }

    /// El formato con el que se escribe en él.
    fn letter(&self, rich: &Rich) -> Letter {
        let (from, to) = self.get(rich);
        match &self.place {
            Some(place) => place
                .letter
                .get()
                .unwrap_or_else(|| rich.letter_between(from, to)),
            None => rich.typing_letter(),
        }
    }
}

/// Dentro del texto. Vacío, no puede ir detrás del último final de párrafo.
fn fitted(rich: &Rich, from: usize, to: usize) -> (usize, usize) {
    let length = rich.document.text().len();
    let (from, to) = (from.min(length), to.min(length));
    match from == to {
        true => (from.min(length - 1), to.min(length - 1)),
        false => (from.min(to), from.max(to)),
    }
}

/// Un número del programa, que puede ser negativo.
fn position(at: i32) -> usize {
    at.max(0) as usize
}

impl Rich {
    /// Lo elegido después de un cambio que no es suyo.
    pub fn selection_after(&self, change: Moved) -> Selection {
        let (from, to) = moved(self.range(), change);
        match self.anchor > self.caret {
            true => (to, from),
            false => (from, to),
        }
    }
}
