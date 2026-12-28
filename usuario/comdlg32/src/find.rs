//! `FindText` and `ReplaceText`: they do not wait to be closed, but notify the program's window
//! with a message every time something is pressed.

use crate::dialog::*;
use crate::error::{DIALOG_FAILURE, NO_BUFFER, STRUCT_SIZE, fail, set};
use crate::native::*;
use alloc::boxed::Box;

/// `FINDREPLACEW`, which is the same with single-byte texts.
#[repr(C)]
pub struct Asked {
    size: u32,
    owner: u64,
    instance: u64,
    flags: u32,
    find: u64,
    replace: u64,
    /// In bytes, with the null.
    find_size: u16,
    replace_size: u16,
    data: u64,
    hook: Option<Procedure>,
    template: u64,
}

mod flag {
    pub const DOWN: u32 = 0x1;
    pub const WHOLE_WORD: u32 = 0x2;
    pub const MATCH_CASE: u32 = 0x4;
    pub const FIND: u32 = 0x8;
    pub const REPLACE: u32 = 0x10;
    pub const REPLACE_ALL: u32 = 0x20;
    pub const CLOSED: u32 = 0x40;
    pub const SHOW_HELP: u32 = 0x80;
    pub const HOOK: u32 = 0x100;
    pub const TEMPLATE: u32 = 0x200;
    pub const TEMPLATE_HANDLE: u32 = 0x2000;
    pub const NO_UP_DOWN: u32 = 0x400;
    pub const NO_MATCH_CASE: u32 = 0x800;
    pub const NO_WHOLE_WORD: u32 = 0x1000;
    pub const HIDE_UP_DOWN: u32 = 0x4000;
    pub const HIDE_MATCH_CASE: u32 = 0x8000;
    pub const HIDE_WHOLE_WORD: u32 = 0x1_0000;
}

mod id {
    pub const FIND: u64 = 0x480;
    pub const REPLACE_WITH: u64 = 0x481;
    pub const REPLACE: u64 = 0x400;
    pub const REPLACE_ALL: u64 = 0x401;
    pub const WHOLE_WORD: u64 = 0x410;
    pub const MATCH_CASE: u64 = 0x411;
    pub const UP: u64 = 0x420;
    pub const DOWN: u64 = 0x421;
    pub const DIRECTION: u64 = 0x430;
}

struct State {
    /// It is not looked at after notifying the close: the program may have freed it.
    asked: *mut Asked,
    hook: Option<Procedure>,
    narrow: bool,
    replaces: bool,
    is_foreign: bool,
}

unsafe fn open(asked: *mut Asked, narrow: bool, replaces: bool) -> u64 {
    let Some(given) = (unsafe { asked.as_ref() }) else {
        return fail(STRUCT_SIZE) as u64;
    };
    if given.size as usize != size_of::<Asked>() {
        return fail(STRUCT_SIZE) as u64;
    }
    let lacks = |text: u64, size: u16| text == 0 || size == 0;
    if lacks(given.find, given.find_size) || replaces && lacks(given.replace, given.replace_size) {
        return fail(NO_BUFFER) as u64;
    }
    set(0);
    let templates = (flag::TEMPLATE, flag::TEMPLATE_HANDLE);
    // SAFETY: it is what the program has given.
    let source = unsafe {
        Source::read(
            given.flags,
            templates,
            given.instance,
            given.template,
            narrow,
        )
    };
    let state = Box::new(State {
        is_foreign: source.is_foreign(),
        asked,
        hook: given.hook.filter(|_| given.flags & flag::HOOK != 0),
        narrow,
        replaces,
    });
    let parameter = Box::into_raw(state) as u64;
    // The state is freed by the dialog when it is destroyed.
    let dialog = source.open(given.owner, PLAIN, procedure, parameter, false) as u64;
    if dialog == 0 {
        return fail(DIALOG_FAILURE) as u64;
    }
    show(dialog, true);
    dialog
}

pub unsafe extern "system" fn FindTextW(asked: *mut Asked) -> u64 {
    unsafe { open(asked, false, false) }
}

pub unsafe extern "system" fn FindTextA(asked: *mut Asked) -> u64 {
    unsafe { open(asked, true, false) }
}

pub unsafe extern "system" fn ReplaceTextW(asked: *mut Asked) -> u64 {
    unsafe { open(asked, false, true) }
}

pub unsafe extern "system" fn ReplaceTextA(asked: *mut Asked) -> u64 {
    unsafe { open(asked, true, true) }
}

fn start(dialog: u64, given: u64) {
    keep(dialog, given as *mut State);
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    // SAFETY: the program keeps it as long as the dialog box is open.
    let given = unsafe { &*state.asked };
    let replaces = state.replaces;
    if state.is_foreign {
        mark_foreign(dialog);
    }
    set_title(dialog, if replaces { "Reemplazar" } else { "Buscar" });
    let field = |text: &str, y: i32, id: u64, start: u64| {
        label(dialog, text, at(12, y + 3, 84, 18));
        let field = edit(dialog, at(98, y, 200, 23), id, 0);
        // SAFETY: it is a text of the program.
        set_text(field, &unsafe { read(start, state.narrow) });
        field
    };
    let find = field("&Buscar:", 12, id::FIND, given.find);
    let mut y = 44;
    if replaces {
        field("&Reemplazar por:", 42, id::REPLACE_WITH, given.replace);
        y = 78;
    }
    let option = |text: &str, y: i32, id: u64, (on, off, hidden): (u32, u32, u32)| {
        let control = check_box(dialog, text, at(12, y, 180, 20), id);
        check(control, given.flags & on != 0);
        if given.flags & (off | hidden) != 0 {
            enable(control, false);
        }
        show(control, given.flags & hidden == 0);
    };
    let whole = (flag::WHOLE_WORD, flag::NO_WHOLE_WORD, flag::HIDE_WHOLE_WORD);
    option("Solo &palabras completas", y, id::WHOLE_WORD, whole);
    let case = (flag::MATCH_CASE, flag::NO_MATCH_CASE, flag::HIDE_MATCH_CASE);
    option("&Mayúsculas y minúsculas", y + 24, id::MATCH_CASE, case);

    const AUTO_RADIO: u32 = 9;
    if !replaces {
        let is_hidden = given.flags & flag::HIDE_UP_DOWN != 0;
        let is_off = is_hidden || given.flags & flag::NO_UP_DOWN != 0;
        let area = at(196, y - 6, 102, 62);
        let direction = add(dialog, "Button", "Dirección", 7, area, id::DIRECTION);
        let radio = |text: &str, y: i32, id: u64, style: u32| {
            add(
                dialog,
                "Button",
                text,
                AUTO_RADIO | style,
                at(206, y, 86, 18),
                id,
            )
        };
        let up = radio("Hacia a&rriba", y + 12, id::UP, ws::GROUP | ws::TAB_STOP);
        let down = radio("Hacia aba&jo", y + 32, id::DOWN, 0);
        let goes_down = given.flags & flag::DOWN != 0;
        check(up, !goes_down);
        check(down, goes_down);
        for control in [direction, up, down] {
            if is_off {
                enable(control, false);
            }
            show(control, !is_hidden);
        }
    }

    let mut y = 10;
    let mut push = |text: &str, id: u64| {
        let control = button(dialog, text, at(312, y, 116, 26), id);
        y += 31;
        control
    };
    push("Buscar &siguiente", OK);
    if replaces {
        push("R&eemplazar", id::REPLACE);
        push("Reemplazar &todo", id::REPLACE_ALL);
    }
    push("Cancelar", CANCEL);
    if given.flags & flag::SHOW_HELP != 0 {
        push("Ay&uda", HELP);
    }
    fit(dialog, 440, y.max(if replaces { 134 } else { 104 }) + 6);
    find_changed(dialog);
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(find) };
}

/// With nothing to search for, there is nothing to press.
fn find_changed(dialog: u64) {
    let has_text = !text_of(item(dialog, id::FIND)).is_empty();
    for id in [OK, id::REPLACE, id::REPLACE_ALL] {
        let button = item(dialog, id);
        if button != 0 {
            enable(button, has_text);
        }
    }
}

/// Tells the program what has been pressed.
fn tell(dialog: u64, what: u32) {
    let Some(state) = state::<State>(dialog) else {
        return;
    };
    // SAFETY: the program keeps it as long as the dialog box is open.
    let given = unsafe { &mut *state.asked };
    const ACTIONS: u32 = flag::FIND | flag::REPLACE | flag::REPLACE_ALL | flag::CLOSED;
    const OPTIONS: u32 = flag::WHOLE_WORD | flag::MATCH_CASE;
    given.flags &= !(ACTIONS | OPTIONS);
    let is_on = |id: u64| is_checked(item(dialog, id));
    if is_on(id::WHOLE_WORD) {
        given.flags |= flag::WHOLE_WORD;
    }
    if is_on(id::MATCH_CASE) {
        given.flags |= flag::MATCH_CASE;
    }
    if !state.replaces {
        given.flags &= !flag::DOWN;
        given.flags |= if is_on(id::DOWN) { flag::DOWN } else { 0 };
    }
    given.flags |= what;
    if what != flag::CLOSED {
        let unit = if state.narrow { 1 } else { 2 };
        let copy = |id: u64, target: u64, size: u16| {
            let room = size as usize / unit;
            // SAFETY: the program says how much fits.
            unsafe { give(target, room, &text_of(item(dialog, id)), state.narrow) };
        };
        copy(id::FIND, given.find, given.find_size);
        if state.replaces {
            copy(id::REPLACE_WITH, given.replace, given.replace_size);
        }
    }
    let name = wide("commdlg_FindReplace");
    // SAFETY: the name ends in a null.
    let message = unsafe { RegisterWindowMessageW(name.as_ptr()) };
    send(given.owner, message, 0, state.asked as u64);
}

fn close(dialog: u64) {
    tell(dialog, flag::CLOSED);
    // SAFETY: it is a window of this thread.
    unsafe {
        if IsWindow(dialog) != 0 {
            DestroyWindow(dialog);
        }
    }
}

fn command(dialog: u64, id: u64, code: u64) -> u64 {
    const CHANGED: u64 = 0x300;
    match (id, code) {
        (OK, 0) => tell(dialog, flag::FIND),
        (id::REPLACE, 0) => tell(dialog, flag::REPLACE),
        (id::REPLACE_ALL, 0) => tell(dialog, flag::REPLACE_ALL),
        (CANCEL, 0) => close(dialog),
        (HELP, 0) => {
            if let Some(state) = state::<State>(dialog) {
                ask_help(unsafe { (*state.asked).owner }, state.asked as u64);
            }
        }
        (id::FIND, CHANGED) => find_changed(dialog),
        _ => return 0,
    }
    1
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    if message == wm::INIT_DIALOG {
        start(dialog, l);
    }
    let Some(state) = state::<State>(dialog) else {
        return 0;
    };
    if let Some(hook) = state.hook {
        let is_first = message == wm::INIT_DIALOG;
        let l = if is_first { state.asked as u64 } else { l };
        // SAFETY: it is the function the program has given.
        let done = unsafe { hook(dialog, message, w, l) };
        if done != 0 && !is_first {
            return done;
        }
    }
    match message {
        wm::COMMAND => command(dialog, w & 0xFFFF, w >> 16 & 0xFFFF),
        wm::CLOSE => {
            close(dialog);
            1
        }
        wm::NC_DESTROY => {
            let state: *mut State = state;
            forget(dialog);
            // SAFETY: `open` allocated it, and no more messages arrive.
            drop(unsafe { Box::from_raw(state) });
            0
        }
        _ => 0,
    }
}
