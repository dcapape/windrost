//! What is dropped on the control: `IDropTarget`.

use crate::clipboard::{Taken, rtf_format};
use crate::document::Kind;
use crate::host::from_screen;
use crate::lazy::lazy;
use crate::model::Model;
use crate::native::Point;
use crate::object::*;
use crate::rich::{Rich, rich, settle};
use crate::system::*;
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::Cell;

lazy! { c"ole32.dll":
    fn ReleaseStgMedium(medium: *mut Medium) -> ();
}

const TARGET: u128 = interface(0x0000_0122);
const S_OK: i32 = 0;
pub const UNICODE_TEXT: u32 = 13;
/// `CF_HDROP`.
const FILES: u32 = 15;

pub const NOTHING: u32 = 0;
pub const COPY: u32 = 1;
pub const MOVE: u32 = 2;

/// `STGMEDIUM`.
#[repr(C)]
#[derive(Default)]
pub struct Medium {
    kind: u32,
    data: u64,
    owner: u64,
}

/// `FORMATETC`.
#[repr(C)]
pub struct Format {
    format: u16,
    device: u64,
    aspect: u32,
    index: i32,
    medium: u32,
}

const CONTENT: u32 = 1;
const MEMORY: u32 = 1;

impl Medium {
    /// A block, which whoever receives it releases.
    pub fn memory(data: u64) -> Self {
        Self {
            kind: MEMORY,
            data,
            owner: 0,
        }
    }
}

impl Format {
    /// Whether what is asked for is a block with that format.
    pub fn asks_for(&self, format: u32) -> bool {
        self.format as u32 == format && self.aspect == CONTENT && self.medium & MEMORY != 0
    }

    pub fn new(format: u32) -> Self {
        Self {
            format: format as u16,
            device: 0,
            aspect: CONTENT,
            index: -1,
            medium: MEMORY,
        }
    }
}

pub struct Target {
    model: Rc<Model>,
    /// What is being dragged can be put here.
    is_good: Cell<bool>,
    /// They are files, of which only the paths are put.
    is_files: Cell<bool>,
}

type Held = Object<Target>;

impl Target {
    pub fn create(model: Rc<Model>) -> u64 {
        let is_good = Cell::new(false);
        let is_files = Cell::new(false);
        Held::create(
            &TABLE,
            Self {
                model,
                is_good,
                is_files,
            },
        )
    }

    /// Shows with the caret where it would be dropped, and says what would be done.
    fn over(&self, keys: u32, at: i64, effect: &mut u32) -> i32 {
        const CONTROL: u32 = 8;
        let window = self.model.window();
        let allowed = *effect;
        *effect = NOTHING;
        let Some(rich) = rich(window).filter(|rich| self.is_good.get() && !rich.is_read_only())
        else {
            return S_OK;
        };
        let at = place(window, at);
        let (at, at_end) = rich.at_point(at.x, at.y);
        rich.drag.land(Some((at, at_end)));
        rich.todo.view = true;
        settle(window);
        let wanted = match keys & CONTROL != 0 || self.is_files.get() {
            true => COPY,
            false => MOVE,
        };
        *effect = match allowed & wanted {
            // Files are never moved into a text: the source would delete them.
            0 if self.is_files.get() => NOTHING,
            0 => allowed & (COPY | MOVE),
            wanted => wanted,
        };
        S_OK
    }
}

/// A point on the screen, which comes in a single number.
fn place(window: u64, at: i64) -> Point {
    from_screen(window, at as i32, (at >> 32) as i32)
}

fn target<'a>(this: u64) -> &'a Target {
    // SAFETY: it is one of the objects from here.
    &unsafe { Held::at(this) }.data
}

/// The data in a format, if it has it.
unsafe fn take(source: u64, format: u32) -> Option<Vec<u8>> {
    type Get = unsafe extern "system" fn(u64, *const Format, *mut Medium) -> i32;
    let mut medium = Medium::default();
    unsafe {
        if method::<Get>(source, 3)(source, &Format::new(format), &mut medium) != S_OK {
            return None;
        }
        let data = GlobalLock(medium.data);
        let found = (!data.is_null()).then(|| {
            let data = core::slice::from_raw_parts(data, GlobalSize(medium.data)).to_vec();
            GlobalUnlock(medium.data);
            data
        });
        ReleaseStgMedium(&mut medium);
        found
    }
}

/// The paths of a `DROPFILES`, one in each line, as text with its null.
fn paths(files: &[u8]) -> Option<Vec<u8>> {
    const WIDE: usize = 16;
    let number = |at: usize| Some(u32::from_le_bytes(*files.get(at..)?.first_chunk()?));
    let start = number(0)? as usize;
    if number(WIDE)? == 0 {
        return None;
    }
    let units = files.get(start..)?.as_chunks::<2>().0;
    let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    let all = units.split(|&unit| unit == 0);
    let all: Vec<&[u16]> = all.take_while(|path| !path.is_empty()).collect();
    let text = all.join(&[0x0D, 0x0A][..]);
    Some(
        text.iter()
            .chain([&0])
            .flat_map(|unit| unit.to_le_bytes())
            .collect(),
    )
}

unsafe fn has(source: u64, format: u32) -> bool {
    type Ask = unsafe extern "system" fn(u64, *const Format) -> i32;
    unsafe { method::<Ask>(source, 5)(source, &Format::new(format)) == S_OK }
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[TARGET]) }
}

unsafe extern "system" fn enter(
    this: u64,
    source: u64,
    keys: u32,
    at: i64,
    effect: *mut u32,
) -> i32 {
    let target = target(this);
    unsafe {
        let is_good = has(source, UNICODE_TEXT) || has(source, rtf_format());
        let is_files = !is_good && has(source, FILES);
        target.is_good.set(is_good || is_files);
        target.is_files.set(is_files);
        target.over(keys, at, &mut *effect)
    }
}

unsafe extern "system" fn over(this: u64, keys: u32, at: i64, effect: *mut u32) -> i32 {
    target(this).over(keys, at, unsafe { &mut *effect })
}

extern "system" fn leave(this: u64) -> i32 {
    let target = target(this);
    target.is_good.set(false);
    let window = target.model.window();
    if let Some(rich) = rich(window) {
        rich.drag.land(None);
        rich.todo.view = true;
        settle(window);
    }
    S_OK
}

unsafe extern "system" fn drop_it(
    this: u64,
    source: u64,
    keys: u32,
    at: i64,
    effect: *mut u32,
) -> i32 {
    let target = target(this);
    let window = target.model.window();
    unsafe {
        target.over(keys, at, &mut *effect);
        target.is_good.set(false);
        if *effect == NOTHING {
            return S_OK;
        }
        let (data, text) = (take(source, rtf_format()), take(source, UNICODE_TEXT));
        let text = text.or_else(|| paths(&take(source, FILES)?));
        let is_put = rich(window).is_some_and(|rich| {
            let data = data.filter(|_| !rich.is_plain);
            let taken = rich.prepared(data, text);
            let Some((at, _)) = rich.drag.land(None) else {
                return false;
            };
            rich.drop_at(at, taken, *effect == MOVE)
        });
        if !is_put {
            *effect = NOTHING;
        }
    }
    settle(window);
    S_OK
}

impl Rich {
    /// Puts what has been dropped in its place, and leaves it selected.
    fn drop_at(&mut self, at: usize, taken: Option<Taken>, moves: bool) -> bool {
        // On moving a piece of this same control, it is first removed from where it was.
        let mut place = at;
        let own = self.drag.taken.filter(|_| moves);
        if let Some((from, to)) = own {
            if (from..=to).contains(&at) || taken.is_none() {
                return false;
            }
            if at > to {
                place -= to - from;
            }
        }
        let is_grouped = self.history.is_grouped();
        if !is_grouped {
            self.history.start_group();
        }
        if let Some((from, to)) = own {
            self.replace_range(Kind::Drop, from, to, Vec::new(), true);
            // The control that gave it does not have to remove it.
            self.drag.taken = None;
        }
        self.select(place, place);
        let count = self.put(Kind::Drop, taken);
        self.select(place, place + count);
        if !is_grouped {
            self.history.end_group();
        }
        count > 0
    }
}

static TABLE: Table<7> = Table([
    query_interface as *const (),
    Held::add_reference as *const (),
    Held::release as *const (),
    enter as *const (),
    over as *const (),
    leave as *const (),
    drop_it as *const (),
]);
