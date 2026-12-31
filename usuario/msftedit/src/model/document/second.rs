//! What `ITextDocument2` adds to the document.

use super::*;
use crate::format::Face;
use crate::host::to_screen;

lazy! { c"imm32.dll":
    fn ImmGetContext(window: u64) -> u64;
    fn ImmReleaseContext(window: u64, context: u64) -> i32;
}

/// The caret is not visible.
pub const NO_CARET: i32 = 2;

pub extern "system" fn absent(_: u64) -> i32 {
    E_NOTIMPL
}

/// There are no stories other than that of the text.
pub extern "system" fn no_story(_: u64) -> i32 {
    E_INVALIDARG
}

pub extern "system" fn accept(_: u64) -> i32 {
    S_OK
}

unsafe fn give<T>(target: *mut T, value: T) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = value };
    S_OK
}

pub unsafe extern "system" fn zero(_: u64, target: *mut i32) -> i32 {
    unsafe { give(target, 0) }
}

pub unsafe extern "system" fn caret(this: u64, target: *mut i32) -> i32 {
    unsafe { give(target, model(this).caret.get()) }
}

pub extern "system" fn set_caret(this: u64, kind: i32) -> i32 {
    if !(0..=NO_CARET).contains(&kind) {
        return E_INVALIDARG;
    }
    let model = model(this);
    model.caret.set(kind);
    model.with(|rich| {
        rich.todo.view = true;
        S_OK
    })
}

pub unsafe extern "system" fn letter(this: u64, target: *mut u64) -> i32 {
    let model = model(this);
    model.with(|rich| unsafe { give(target, font::normal(model, rich)) })
}

pub unsafe extern "system" fn set_letter(this: u64, source: u64) -> i32 {
    unsafe { font::set_normal(model(this), source) }
}

pub unsafe extern "system" fn paragraph(this: u64, target: *mut u64) -> i32 {
    let model = model(this);
    model.with(|rich| unsafe { give(target, para::normal(model, rich)) })
}

pub unsafe extern "system" fn set_paragraph(this: u64, source: u64) -> i32 {
    unsafe { para::set_normal(model(this), source) }
}

pub unsafe extern "system" fn generator(_: u64, target: *mut u64) -> i32 {
    let name: Vec<u16> = "msftedit de windrost".encode_utf16().collect();
    unsafe { give(target, dispatch::text(&name)) }
}

pub unsafe extern "system" fn notifies(this: u64, target: *mut i32) -> i32 {
    model(this).with(|rich| unsafe { give(target, as_bool(!rich.is_silent)) })
}

pub extern "system" fn set_notifies(this: u64, value: i32) -> i32 {
    if !matches!(value, TRUE | FALSE) {
        return E_INVALIDARG;
    }
    model(this).with(|rich| {
        rich.is_silent = value == FALSE;
        S_OK
    })
}

pub unsafe extern "system" fn typography(this: u64, target: *mut i32) -> i32 {
    model(this).with(|rich| unsafe { give(target, rich.typography as i32) })
}

pub extern "system" fn set_typography(this: u64, options: i32, given: i32) -> i32 {
    const KNOWN: u32 = 3;
    let (options, given) = (options as u32, given as u32);
    if options & given & !KNOWN != 0 {
        return E_FAIL;
    }
    model(this).with(|rich| {
        rich.typography = rich.typography & !given | options & given;
        S_OK
    })
}

pub unsafe extern "system" fn window(this: u64, target: *mut u64) -> i32 {
    let window = crate::host::real_window(model(this).window.get());
    unsafe { give(target, window) }
}

/// All messages go first through an object of the program's.
pub unsafe extern "system" fn attach_filter(this: u64, filter: u64) -> i32 {
    type Attach = unsafe extern "system" fn(u64, u64) -> i32;
    if filter == 0 {
        return E_INVALIDARG;
    }
    let old = model(this).filter.get();
    if old != 0 {
        // It passes it on to the next one itself.
        return unsafe { method::<Attach>(old, 5)(old, filter) };
    }
    unsafe { crate::object::add_reference(filter) };
    model(this).filter.set(filter);
    S_OK
}

/// How many characters would be left over if some were added.
pub unsafe extern "system" fn check_limit(this: u64, count: i32, target: *mut i32) -> i32 {
    model(this).with(|rich| {
        let wanted = rich.document.length() + position(count);
        let over = wanted.saturating_sub(rich.limit);
        unsafe { give(target, over.min(i32::MAX as usize) as i32) }
    })
}

/// With this Windows groups the notifications of several changes. Here they go out at the end of
/// each one.
pub unsafe extern "system" fn call_manager(this: u64, target: *mut u64) -> i32 {
    unsafe { give(target, this) }
}

pub unsafe extern "system" fn client_area(
    this: u64,
    kind: i32,
    left: *mut i32,
    top: *mut i32,
    right: *mut i32,
    bottom: *mut i32,
) -> i32 {
    const INSETS: i32 = 1;
    const IN_WINDOW: i32 = 0x100;
    model(this).with(|rich| {
        let area = match kind & INSETS {
            0 => crate::host::client(rich.window),
            _ => rich.area(),
        };
        let corner = match kind & IN_WINDOW {
            0 => to_screen(rich.window, 0, 0),
            _ => Default::default(),
        };
        unsafe {
            give(left, area.left + corner.x)
                | give(top, area.top + corner.y)
                | give(right, area.right + corner.x)
                | give(bottom, area.bottom + corner.y)
        }
    })
}

fn color_index(index: i32) -> Option<usize> {
    (1..=16).contains(&index).then_some(index as usize - 1)
}

pub unsafe extern "system" fn effect_color(this: u64, index: i32, target: *mut i32) -> i32 {
    let Some(index) = color_index(index) else {
        unsafe { give(target, UNDEFINED) };
        return E_INVALIDARG;
    };
    model(this).with(|rich| unsafe { give(target, rich.effect_colors[index] as i32) })
}

pub extern "system" fn set_effect_color(this: u64, index: i32, color: i32) -> i32 {
    let Some(index) = color_index(index) else {
        return E_INVALIDARG;
    };
    model(this).with(|rich| {
        rich.effect_colors[index] = color as u32;
        rich.dirty(0, i32::MAX);
        S_OK
    })
}

/// The window's multi-key input.
pub unsafe extern "system" fn composer(this: u64, target: *mut u64) -> i32 {
    let window = crate::host::real_window(model(this).window.get());
    // SAFETY: no lleva punteros.
    let context = unsafe { ImmGetContext(window) };
    match unsafe { give(target, context) } {
        S_OK => done(context != 0),
        error => error,
    }
}

pub extern "system" fn release_composer(this: u64, context: u64) -> i32 {
    let window = crate::host::real_window(model(this).window.get());
    // SAFETY: no lleva punteros.
    done(unsafe { ImmReleaseContext(window, context) } != 0)
}

/// Which font something would be written with at a position. The characters it lacks are supplied
/// by `gdi32`.
pub unsafe extern "system" fn preferred_font(
    this: u64,
    at: i32,
    _repertoire: i32,
    _options: i32,
    _old: i32,
    size: i32,
    name: *mut u64,
    pitch: *mut i32,
    new_size: *mut i32,
) -> i32 {
    model(this).with(|rich| {
        let last = rich.document.text().len() - 1;
        let letter = rich.document.letter(position(at).min(last));
        let face: &Face = rich.faces.name(letter.face);
        let end = face.iter().position(|&unit| unit == 0);
        unsafe {
            if !pitch.is_null() {
                *pitch = letter.pitch as i32;
            }
            if !new_size.is_null() {
                *new_size = size;
            }
            give(name, dispatch::text(&face[..end.unwrap_or(face.len())]))
        }
    })
}

/// The properties of a document.
mod about {
    pub const FIRST: i32 = 128;
    pub const LAST: i32 = 144;
    pub const WRAP_RIGHT: i32 = 132;
    pub const CAN_COPY: i32 = 137;
    pub const CAN_REDO: i32 = 138;
    pub const CAN_UNDO: i32 = 139;
    pub const UNDO_LIMIT: i32 = 140;
    pub const FINDS_LINKS: i32 = 141;
    pub const PROCESS: i32 = 0x4000_0001;
}

pub unsafe extern "system" fn property(this: u64, kind: i32, target: *mut i32) -> i32 {
    let model = model(this);
    let mut is_known = true;
    let result = model.with(|rich| {
        let value = match kind {
            about::WRAP_RIGHT => 1440,
            about::CAN_COPY => as_bool(rich.password == 0),
            about::CAN_REDO => as_bool(rich.history.can_redo()),
            about::CAN_UNDO => as_bool(rich.history.can_undo()),
            about::UNDO_LIMIT => model.undo_limit.get(),
            about::FINDS_LINKS => rich.finds_links as i32,
            // SAFETY: no lleva punteros.
            about::PROCESS => unsafe { GetCurrentProcessId() as i32 },
            // Formulas, and what is shortened with dots: there is neither.
            about::FIRST..=about::LAST => 0,
            _ => {
                is_known = false;
                0
            }
        };
        unsafe { give(target, value) }
    });
    match is_known {
        true => result,
        false => E_INVALIDARG,
    }
}

pub extern "system" fn set_property(this: u64, kind: i32, value: i32) -> i32 {
    let model = model(this);
    model.with(|rich| match kind {
        about::UNDO_LIMIT if value >= 0 => {
            model.undo_limit.set(value);
            rich.history.set_limit(value as usize);
            S_OK
        }
        about::FINDS_LINKS => {
            rich.finds_links = value != 0;
            S_OK
        }
        about::CAN_COPY | about::CAN_REDO | about::CAN_UNDO => E_INVALIDARG,
        about::FIRST..=about::LAST => E_NOTIMPL,
        _ => E_INVALIDARG,
    })
}

pub extern "system" fn beep(_: u64) -> i32 {
    // SAFETY: no lleva punteros.
    unsafe { MessageBeep(0) };
    S_OK
}

pub extern "system" fn update(this: u64) -> i32 {
    model(this).with(|rich| {
        rich.dirty(0, i32::MAX);
        S_OK
    })
}

pub unsafe extern "system" fn range_near(
    this: u64,
    x: i32,
    y: i32,
    kind: i32,
    target: *mut u64,
) -> i32 {
    const IN_WINDOW: i32 = 0x100;
    let corner = match kind & IN_WINDOW {
        0 => Default::default(),
        _ => to_screen(model(this).window.get(), 0, 0),
    };
    unsafe { range_at(this, x + corner.x, y + corner.y, target) }
}

pub unsafe extern "system" fn story(this: u64, target: *mut u64) -> i32 {
    let model = model(this);
    model.with(|_| unsafe { give(target, super::story::create(model.clone())) })
}

/// Only the existing one is valid.
pub unsafe extern "system" fn set_story(this: u64, story: u64) -> i32 {
    match unsafe { super::story::is_of(story, model(this)) } {
        true => S_OK,
        false => E_INVALIDARG,
    }
}
