//! The edit box that appears over a name to change it, in lists and trees.

use crate::base::{client, create, send, window_text};
use crate::draw::{measure, measuring};
use crate::native::*;
use crate::subclass::{DefSubclassProc, SetWindowSubclass};
use alloc::boxed::Box;
use alloc::vec::Vec;

/// What is done when finishing: the new text, or nothing if it was canceled.
pub type Finish = fn(owner: u64, text: Option<Vec<u16>>);

/// When the window gets the keyboard back: before notifying the program or after.
#[derive(Clone, Copy, PartialEq)]
pub enum FocusBack {
    Before,
    After,
}

struct Editing {
    owner: u64,
    finish: Finish,
    focus_back: FocusBack,
    font: u64,
    place: Rect,
}

const EM_SET_SELECTION: u32 = 0xB1;
const EM_LIMIT: u32 = 0xC5;

/// Identifier it is given when it is already finishing.
const ENDED: u64 = 0xE321;
const IDENTIFIER: i32 = -12;

/// Private message that ends the edit. With 1, it keeps what was typed.
const END: u32 = 0x8000 + 0x321;

/// Creates the box over the name, without showing it: the program can prepare it first, or not
/// allow the change. `place` is the position of the name in the window.
pub fn begin(
    owner: u64,
    place: Rect,
    text: &[u16],
    font: u64,
    (finish, focus_back): (Finish, FocusBack),
) -> u64 {
    const AUTO_SCROLL: u32 = 0x80;
    const STYLE: u32 = ws::CHILD | ws::BORDER | ws::CLIP_SIBLINGS | AUTO_SCROLL;
    let edit = create("Edit", text, (0, STYLE), place, owner, 0);
    if edit == 0 {
        return 0;
    }
    let editing = Box::new(Editing {
        owner,
        finish,
        focus_back,
        font,
        place,
    });
    send(edit, wm::SET_FONT, font, 0);
    send(edit, EM_LIMIT, 259, 0);
    // SAFETY: the function is ours, and the data lives until the box is destroyed.
    unsafe {
        SetWindowSubclass(edit, Some(watch), 1, Box::into_raw(editing) as u64);
        fit(edit, place, font, owner);
    }
    edit
}

/// Shows the box, ready for typing.
pub fn show(edit: u64) {
    send(edit, EM_SET_SELECTION, 0, u64::MAX);
    // SAFETY: it is a window of this thread.
    unsafe {
        ShowWindow(edit, 5);
        SetFocus(edit);
    }
}

/// Removes the box without having shown it.
pub fn discard(edit: u64) {
    // SAFETY: it is a window of this thread, or it no longer exists.
    unsafe { DestroyWindow(edit) };
}

/// Ends the edit.
pub fn end(edit: u64, keep: bool) {
    send(edit, END, keep as u64, 0);
}

/// Fits the width to what is typed, without going outside the window.
fn fit(edit: u64, place: Rect, font: u64, owner: u64) {
    let text = window_text(edit);
    let width = measuring(font, |context| measure(context, &text).x) + 20;
    let most = client(owner).right - place.left;
    let width = width.min(most).max(20);
    crate::base::place(
        edit,
        &Rect::sized(place.left, place.top, width, place.height()),
    );
}

unsafe extern "system" fn watch(
    window: u64,
    message: u32,
    w: u64,
    l: u64,
    _: u64,
    data: u64,
) -> u64 {
    let editing = data as *mut Editing;
    unsafe {
        match message {
            wm::GET_DIALOG_CODE => {
                const ALL_KEYS: u64 = 4;
                return ALL_KEYS;
            }
            wm::KEY_DOWN if w == key::RETURN || w == key::ESCAPE => {
                end(window, w == key::RETURN);
                return 0;
            }
            // Without the beep of an invalid character.
            wm::CHAR if w == key::RETURN || w == key::ESCAPE => return 0,
            wm::KILL_FOCUS => {
                let result = DefSubclassProc(window, message, w, l);
                end(window, true);
                return result;
            }
            END => {
                let text = (w != 0).then(|| window_text(window));
                let (owner, finish) = ((*editing).owner, (*editing).finish);
                let focus_back = (*editing).focus_back;
                // On destruction it loses the keyboard: do not come through here again.
                crate::subclass::RemoveWindowSubclass(window, Some(watch), 1);
                drop(Box::from_raw(editing));
                SetWindowLongPtrW(window, IDENTIFIER, ENDED as i64);
                let had_focus = GetFocus() == window;
                if had_focus && focus_back == FocusBack::Before {
                    SetFocus(owner);
                }
                finish(owner, text);
                if IsWindow(window) != 0 {
                    ShowWindow(window, 0);
                    if had_focus && focus_back == FocusBack::After && IsWindow(owner) != 0 {
                        SetFocus(owner);
                    }
                    DestroyWindow(window);
                }
                return 0;
            }
            wm::NC_DESTROY => {
                let result = DefSubclassProc(window, message, w, l);
                drop(Box::from_raw(editing));
                return result;
            }
            _ => {}
        }
        // On learning what was typed, the program may end the edit.
        let (place, font, owner) = ((*editing).place, (*editing).font, (*editing).owner);
        let result = DefSubclassProc(window, message, w, l);
        if message == wm::CHAR || message == wm::SET_TEXT {
            fit(window, place, font, owner);
        }
        result
    }
}

/// What the controls inside say is passed on to the program. From the box that changes a name, only
/// that it has received the keyboard.
pub fn forward<T>(window: u64, editing: Option<(T, u64)>, w: u64, l: u64) -> u64 {
    const FOCUSED: u64 = 0x100;
    // While it is being created it is not yet known which one it is.
    let is_label = w & 0xFFFF == ENDED || editing.is_some_and(|(_, edit)| edit == 0 || edit == l);
    if is_label && w >> 16 & 0xFFFF != FOCUSED {
        return 0;
    }
    send(crate::base::parent_of(window), wm::COMMAND, w, l)
}
