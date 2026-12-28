//! `ITextDocument`, which is another face of the object given by `EM_GETOLEINTERFACE`, and its
//! "stories": the texts of a document, of which here there is always one.

mod second;
mod story;

pub use second::NO_CARET;

use super::dispatch::{self, INTERFACE as DISPATCH, Value};
use super::range::at_screen;
use super::*;
use crate::document::Keeping;
use crate::lazy::lazy;
use crate::object::*;
use crate::ole::{self, Held};
use crate::system::{GetCurrentProcessId, MessageBeep};

pub const DOCUMENT: u128 = text_interface(0);
pub const DOCUMENT_2: u128 = second_interface(0);
const STORIES: u128 = text_interface(5);
const STORIES_2: u128 = second_interface(5);

/// The whole object, from the `ITextDocument` face.
fn whole(this: u64) -> u64 {
    this - ole::DOCUMENT_FACE as u64
}

fn model<'a>(this: u64) -> &'a Rc<Model> {
    // SAFETY: it is one of the objects from here.
    &unsafe { Held::at(whole(this)) }.data.model
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { ole::query_interface(whole(this), id, target) }
}

unsafe extern "system" fn add_reference(this: u64) -> u32 {
    unsafe { ole::add_reference(whole(this)) }
}

unsafe extern "system" fn release(this: u64) -> u32 {
    unsafe { ole::release(whole(this)) }
}

unsafe extern "system" fn name(this: u64, target: *mut u64) -> i32 {
    let file = model(this).file.borrow();
    unsafe { *target = file.as_ref().map_or(0, |file| dispatch::text(&file.path)) };
    done(file.is_some())
}

unsafe extern "system" fn selection(this: u64, target: *mut u64) -> i32 {
    let model = model(this);
    model.with(|_| {
        let span = Span {
            model: model.clone(),
            place: None,
        };
        unsafe { *target = span.into_object() };
        S_OK
    })
}

unsafe extern "system" fn story_count(this: u64, target: *mut i32) -> i32 {
    model(this).with(|_| {
        unsafe { *target = 1 };
        S_OK
    })
}

unsafe extern "system" fn stories(this: u64, target: *mut u64) -> i32 {
    let model = model(this);
    model.with(|_| {
        unsafe { *target = Stories::create(&STORIES_TABLE, model.clone()) };
        S_OK
    })
}

unsafe extern "system" fn is_saved(this: u64, target: *mut i32) -> i32 {
    unsafe { *target = as_bool(model(this).is_saved.get()) };
    S_OK
}

extern "system" fn set_saved(this: u64, value: i32) -> i32 {
    model(this).is_saved.set(value != 0);
    S_OK
}

unsafe extern "system" fn tab_stop(this: u64, target: *mut f32) -> i32 {
    model(this).with(|rich| {
        unsafe { *target = rich.fonts.tab as f32 / TWIPS };
        S_OK
    })
}

extern "system" fn set_tab_stop(this: u64, value: f32) -> i32 {
    let twips = as_twips(value);
    if twips <= 0 {
        return E_INVALIDARG;
    }
    model(this).with(|rich| {
        if rich.fonts.tab != twips {
            rich.fonts.tab = twips;
            rich.printing = None;
            rich.arrange();
        }
        S_OK
    })
}

extern "system" fn new(this: u64) -> i32 {
    let model = model(this);
    model.with(|rich| {
        rich.set_text(&[]);
        *model.file.borrow_mut() = None;
        S_OK
    })
}

unsafe extern "system" fn open(this: u64, value: *const Value, flags: i32, page: i32) -> i32 {
    unsafe { files::open(model(this), value, flags, page) }
}

unsafe extern "system" fn save(this: u64, value: *const Value, flags: i32, page: i32) -> i32 {
    unsafe { files::save(model(this), value, flags, page) }
}

/// Stops drawing until the opposite is requested the same number of times.
unsafe extern "system" fn freeze(this: u64, target: *mut i32) -> i32 {
    let model = model(this);
    model.with(|rich| {
        model.frozen.set(model.frozen.get() + 1);
        rich.is_quiet = true;
        if !target.is_null() {
            unsafe { *target = model.frozen.get() };
        }
        S_OK
    })
}

unsafe extern "system" fn unfreeze(this: u64, target: *mut i32) -> i32 {
    let model = model(this);
    model.with(|rich| {
        let left = (model.frozen.get() - 1).max(0);
        if model.frozen.replace(left) == 1 {
            rich.is_quiet = false;
            rich.todo.view = true;
            rich.dirty(0, i32::MAX);
        }
        if !target.is_null() {
            unsafe { *target = left };
        }
        done(left == 0)
    })
}

extern "system" fn begin_edit(this: u64) -> i32 {
    model(this).with(|rich| {
        rich.history.start_group();
        S_OK
    })
}

extern "system" fn end_edit(this: u64) -> i32 {
    model(this).with(|rich| {
        rich.history.end_group();
        S_OK
    })
}

/// Undoes or redoes a number of times, and says how many it managed.
unsafe fn step(this: u64, count: i32, target: *mut i32, is_redo: bool) -> i32 {
    model(this).with(|rich| {
        let mut passed = 0;
        while passed < count && rich.undo(is_redo) {
            passed += 1;
        }
        if !target.is_null() {
            unsafe { *target = passed };
        }
        done(passed == count)
    })
}

/// `Undo`: with zero or less it says whether what is done is recorded.
unsafe extern "system" fn undo(this: u64, count: i32, target: *mut i32) -> i32 {
    let model = model(this);
    let result = model.with(|rich| {
        match count {
            1.. => {}
            0 => {
                rich.history.forget();
                rich.history.keeping = Keeping::Off;
            }
            SUSPEND if rich.history.keeping == Keeping::On => {
                rich.history.keeping = Keeping::Suspended;
            }
            RESUME if rich.history.keeping != Keeping::Suspended => {}
            SUSPEND => {}
            _ => rich.history.keeping = Keeping::On,
        }
        S_OK
    });
    if result != S_OK {
        return result;
    }
    unsafe { step(this, count, target, false) }
}

unsafe extern "system" fn redo(this: u64, count: i32, target: *mut i32) -> i32 {
    unsafe { step(this, count, target, true) }
}

unsafe extern "system" fn range(this: u64, active: i32, anchor: i32, target: *mut u64) -> i32 {
    let model = model(this);
    model.with(|rich| {
        let (one, other) = (position(active), position(anchor));
        let new = Span::new(model, rich, one.min(other), one.max(other));
        unsafe { *target = new.into_object() };
        S_OK
    })
}

unsafe extern "system" fn range_at(this: u64, x: i32, y: i32, target: *mut u64) -> i32 {
    let model = model(this);
    model.with(|rich| {
        let at = at_screen(rich, x, y);
        let new = Span::new(model, rich, at, at);
        unsafe { *target = new.into_object() };
        S_OK
    })
}

pub static TABLE: Table<70> = Table([
    query_interface as *const (),
    add_reference as *const (),
    release as *const (),
    dispatch::count as *const (),
    dispatch::information as *const (),
    dispatch::ids::<dispatch::DocumentNames> as *const (),
    dispatch::invoke::<dispatch::DocumentNames> as *const (),
    name as *const (),
    selection as *const (),
    story_count as *const (),
    stories as *const (),
    is_saved as *const (),
    set_saved as *const (),
    tab_stop as *const (),
    set_tab_stop as *const (),
    new as *const (),
    open as *const (),
    save as *const (),
    freeze as *const (),
    unfreeze as *const (),
    begin_edit as *const (),
    end_edit as *const (),
    undo as *const (),
    redo as *const (),
    range as *const (),
    range_at as *const (),
    // `ITextDocument2`.
    second::caret as *const (),
    second::set_caret as *const (),
    second::absent as *const (),
    second::letter as *const (),
    second::set_letter as *const (),
    second::paragraph as *const (),
    second::set_paragraph as *const (),
    second::zero as *const (),
    second::generator as *const (),
    second::accept as *const (),
    second::notifies as *const (),
    second::set_notifies as *const (),
    selection as *const (),
    stories as *const (),
    second::typography as *const (),
    second::zero as *const (),
    second::window as *const (),
    second::attach_filter as *const (),
    second::check_limit as *const (),
    second::call_manager as *const (),
    second::client_area as *const (),
    second::effect_color as *const (),
    second::composer as *const (),
    second::preferred_font as *const (),
    second::property as *const (),
    second::absent as *const (),
    second::accept as *const (),
    range as *const (),
    second::range_near as *const (),
    second::accept as *const (),
    second::release_composer as *const (),
    second::set_effect_color as *const (),
    second::set_property as *const (),
    second::set_typography as *const (),
    second::beep as *const (),
    second::accept as *const (),
    second::update as *const (),
    second::zero as *const (),
    second::absent as *const (),
    second::story as *const (),
    second::set_story as *const (),
    second::story as *const (),
    second::absent as *const (),
    second::no_story as *const (),
]);

// `ITextStoryRanges`.

type Stories = Object<Rc<Model>>;

unsafe extern "system" fn query_stories(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[DISPATCH, STORIES, STORIES_2]) }
}

/// The range with the whole text.
fn story(model: &Rc<Model>, target: &mut u64) -> i32 {
    model.with(|rich| {
        let length = rich.document.text().len();
        *target = Span::new(model, rich, 0, length).into_object();
        S_OK
    })
}

unsafe extern "system" fn enumerate(this: u64, target: *mut u64) -> i32 {
    let model = unsafe { Stories::at(this) }.data.clone();
    let passed = Cell::new(false);
    unsafe { *target = Walk::create(&WALK_TABLE, Walker { model, passed }) };
    S_OK
}

unsafe extern "system" fn item(this: u64, index: i32, target: *mut u64) -> i32 {
    if index != 1 {
        unsafe { *target = 0 };
        return E_INVALIDARG;
    }
    unsafe { story(&Stories::at(this).data, &mut *target) }
}

unsafe extern "system" fn item_count(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = 1 };
    S_OK
}

static STORIES_TABLE: Table<11> = Table([
    query_stories as *const (),
    Stories::add_reference as *const (),
    Stories::release as *const (),
    dispatch::count as *const (),
    dispatch::information as *const (),
    dispatch::ids::<dispatch::StoriesNames> as *const (),
    dispatch::invoke::<dispatch::StoriesNames> as *const (),
    enumerate as *const (),
    item as *const (),
    item_count as *const (),
    // `ITextStoryRanges2`.
    item as *const (),
]);

/// `IEnumVARIANT` of the stories: gives the only one there is.
struct Walker {
    model: Rc<Model>,
    passed: Cell<bool>,
}

type Walk = Object<Walker>;

unsafe extern "system" fn query_walk(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const ENUMERATOR: u128 = interface(0x0002_0404);
    unsafe { query(this, id, target, &[ENUMERATOR]) }
}

unsafe extern "system" fn next(this: u64, count: u32, target: *mut Value, given: *mut u32) -> i32 {
    let walker = &unsafe { Walk::at(this) }.data;
    let has = count > 0 && !walker.passed.get();
    let mut object = 0;
    if has {
        let result = story(&walker.model, &mut object);
        if result != S_OK {
            return result;
        }
        walker.passed.set(true);
        unsafe { target.write(Value::object(object)) };
    }
    if !given.is_null() {
        unsafe { *given = has as u32 };
    }
    done(has as u32 == count)
}

unsafe extern "system" fn skip(this: u64, count: u32) -> i32 {
    let passed = &unsafe { Walk::at(this) }.data.passed;
    let left = !passed.get() as u32;
    passed.set(passed.get() || count > 0);
    done(count <= left)
}

unsafe extern "system" fn restart(this: u64) -> i32 {
    unsafe { Walk::at(this) }.data.passed.set(false);
    S_OK
}

unsafe extern "system" fn copy(this: u64, target: *mut u64) -> i32 {
    let walker = &unsafe { Walk::at(this) }.data;
    let copy = Walker {
        model: walker.model.clone(),
        passed: walker.passed.clone(),
    };
    unsafe { *target = Walk::create(&WALK_TABLE, copy) };
    S_OK
}

static WALK_TABLE: Table<7> = Table([
    query_walk as *const (),
    Walk::add_reference as *const (),
    Walk::release as *const (),
    next as *const (),
    skip as *const (),
    restart as *const (),
    copy as *const (),
]);
