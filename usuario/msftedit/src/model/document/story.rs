//! `ITextStory`: the text of a document, seen as the only story it has.

use super::range::{read_span, write_span};
use super::*;

const STORY: u128 = 0xC241_F5F3_7206_11D8_A2C7_00A0_D1D6_C6B3;

type Story = Object<Rc<Model>>;

pub fn create(model: Rc<Model>) -> u64 {
    Story::create(&TABLE, model)
}

fn model<'a>(this: u64) -> &'a Rc<Model> {
    // SAFETY: it is one of the objects from here.
    &unsafe { Story::at(this) }.data
}

/// Is it the one of this document?
pub unsafe fn is_of(story: u64, document: &Rc<Model>) -> bool {
    if story == 0 {
        return false;
    }
    let function = unsafe { method::<u64>(story, 0) };
    function == query_interface as *const () as u64 && Rc::ptr_eq(model(story), document)
}

unsafe extern "system" fn query_interface(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[STORY]) }
}

unsafe extern "system" fn give<const VALUE: i32>(_: u64, target: *mut i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = VALUE };
    S_OK
}

extern "system" fn absent(_: u64) -> i32 {
    E_NOTIMPL
}

/// It always is already.
extern "system" fn set_active(_: u64, _: i32) -> i32 {
    S_FALSE
}

/// The range with all of it.
fn whole(model: &Rc<Model>) -> Result<Span, i32> {
    let mut span = None;
    let result = model.with(|rich| {
        span = Some(Span::new(model, rich, 0, rich.document.text().len()));
        S_OK
    });
    span.ok_or(result)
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

unsafe extern "system" fn text(this: u64, flags: i32, target: *mut u64) -> i32 {
    match whole(model(this)) {
        Ok(span) => read_span(&span, flags, target),
        Err(error) => error,
    }
}

unsafe extern "system" fn set_text(this: u64, flags: i32, text: u64) -> i32 {
    match whole(model(this)) {
        Ok(span) => unsafe { write_span(&span, flags, text) },
        Err(error) => error,
    }
}

unsafe extern "system" fn set_formatted(this: u64, source: u64) -> i32 {
    type Put = unsafe extern "system" fn(u64, u64) -> i32;
    match whole(model(this)) {
        Ok(span) => unsafe {
            let own = span.into_object();
            let result = method::<Put>(own, 13)(own, source);
            crate::object::release(own);
            result
        },
        Err(error) => error,
    }
}

/// It is visible and is written in.
const ACTIVE: i32 = 3;
const MAIN: i32 = 1;

static TABLE: Table<15> = Table([
    query_interface as *const (),
    Story::add_reference as *const (),
    Story::release as *const (),
    give::<ACTIVE> as *const (),
    set_active as *const (),
    absent as *const (),
    give::<0> as *const (),
    give::<MAIN> as *const (),
    absent as *const (),
    absent as *const (),
    range as *const (),
    text as *const (),
    set_formatted as *const (),
    absent as *const (),
    set_text as *const (),
]);
