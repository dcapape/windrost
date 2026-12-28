//! `ITextDocument`: the text seen as objects, for the program that prefers that to sending
//! messages. The document gives ranges (`ITextRange`), and each range, its formats.
//!
//! The objects do not hold the control, but something they share with it and that knows whether it
//! is still alive. Ranges are registered there so that each change to the text moves them.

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
/// It was understood, but nothing changed.
const S_FALSE: i32 = 1;
const E_NOTIMPL: i32 = 0x8000_4001_u32 as i32;
const E_FAIL: i32 = 0x8000_4005_u32 as i32;
const E_ACCESSDENIED: i32 = 0x8007_0005_u32 as i32;
const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
/// The object belongs to a window that is no longer there.
const CO_E_RELEASED: i32 = 0x8004_01FF_u32 as i32;

const TRUE: i32 = -1;
const FALSE: i32 = 0;
/// It is not the same across the whole range.
const UNDEFINED: i32 = -9_999_999;
const TOGGLE: i32 = -9_999_998;
const AUTO_COLOR: i32 = -9_999_997;
const DEFAULT: i32 = -9_999_996;
const SUSPEND: i32 = -9_999_995;
const RESUME: i32 = -9_999_994;

/// The program's measurements are in points, and the internal ones, in twentieths.
const TWIPS: f32 = 20.0;

/// `IID_ITextDocument` and the ones that follow only differ in the first number.
const fn text_interface(last: u32) -> u128 {
    ((0x8CC4_97C0 + last) as u128) << 96 | 0xA1DF_11CE_8098_00AA_0047_BE5D
}

/// A measurement of the program's, in twentieths.
fn as_twips(value: f32) -> i32 {
    (value * TWIPS + 0.5_f32.copysign(value)) as i32
}

/// Those of the second version.
const fn second_interface(last: u32) -> u128 {
    ((0xC241_F5E0 + last) as u128) << 96 | 0x7206_11D8_A2C7_00A0_D1D6_C6B3
}

const fn as_bool(is: bool) -> i32 {
    if is { TRUE } else { FALSE }
}

/// Result of something that may have done nothing.
const fn done(is_done: bool) -> i32 {
    if is_done { S_OK } else { S_FALSE }
}

/// Where a range is.
pub struct Place {
    from: Cell<usize>,
    to: Cell<usize>,
    /// The format of what is written in it, if it is empty and the program has changed it.
    letter: Cell<Option<Letter>>,
    gravity: Cell<i32>,
}

/// What the control and its objects share.
pub struct Model {
    /// Zero when it is no longer there.
    window: Cell<u64>,
    places: RefCell<Vec<Weak<Place>>>,
    /// How many times it has been asked not to draw.
    frozen: Cell<i32>,
    is_saved: Cell<bool>,
    file: RefCell<Option<files::File>>,
    /// The part of the selection that in a range goes in `Place`.
    gravity: Cell<i32>,
    /// Which cursor the program wants.
    pub caret: Cell<i32>,
    /// What the program said, or zero if it has not said it.
    undo_limit: Cell<i32>,
    /// An `ITextMsgFilter` of the program's, or zero.
    filter: Cell<u64>,
}

/// How a change moves two positions: at `at`, `old` are removed and `new` are put in.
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

/// Where the text has changed, how much has been removed and how much has been put in.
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
        // SAFETY: it is the reference that was stored.
        unsafe { crate::object::release(self.filter.take()) };
    }

    /// Gives a message to the program's object that looks at them first, which may change it. If it
    /// is already handled, returns its response.
    pub fn filtered(&self, message: &mut (u32, u64, u64)) -> Option<u64> {
        type Handle = unsafe extern "system" fn(u64, *mut u32, *mut u64, *mut u64, *mut u64) -> i32;
        let filter = self.filter.get();
        if filter == 0 {
            return None;
        }
        let mut answer = 0;
        let (kind, wparam, lparam) = message;
        // SAFETY: it is a live object, and the pointers are valid during the call.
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

    /// A new place, which moves with the text.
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

    /// Does something with the control, and then whatever it has left pending.
    fn with(&self, action: impl FnOnce(&mut Rich) -> i32) -> i32 {
        let window = self.window.get();
        let Some(rich) = rich(window) else {
            return CO_E_RELEASED;
        };
        let result = action(rich);
        settle(window);
        result
    }

    /// The same, if the text can be changed.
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

/// A range, or the control's selection if it has no place of its own.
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

    /// Takes it to another place. Says whether it was not already there.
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

    /// The format used to write in it.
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

/// Within the text. When empty, it cannot go past the last paragraph end.
fn fitted(rich: &Rich, from: usize, to: usize) -> (usize, usize) {
    let length = rich.document.text().len();
    let (from, to) = (from.min(length), to.min(length));
    match from == to {
        true => (from.min(length - 1), to.min(length - 1)),
        false => (from.min(to), from.max(to)),
    }
}

/// A number of the program's, which may be negative.
fn position(at: i32) -> usize {
    at.max(0) as usize
}

impl Rich {
    /// The selection after a change that is not its own.
    pub fn selection_after(&self, change: Moved) -> Selection {
        let (from, to) = moved(self.range(), change);
        match self.anchor > self.caret {
            true => (to, from),
            false => (from, to),
        }
    }
}
