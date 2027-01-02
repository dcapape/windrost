//! Dragging text out of a text box and dropping it on one. In Windows only the rich ones do it, and
//! here these too. They do not need OLE: `ole32.dll` asks them with `WindrostDropOver` and
//! `WindrostDropText`, and it is only loaded to drag from here.

use super::*;
use crate::message::send_within;
use crate::native::LoadLibraryW;
use crate::notice::{self, SetForegroundWindow};
use crate::shared;
use crate::window::ScreenToClient;

const COPY_IT: u32 = 1;
const MOVE_IT: u32 = 2;

/// What is done with the place where it would be dropped.
mod stage {
    /// The pointer has left.
    pub const LEAVE: i32 = 0;
    /// It is shown.
    pub const SHOW: i32 = 1;
}

/// `over` when nothing can be dropped there.
const NOWHERE: i64 = -1;

impl Edit {
    /// Whether a point of the window is on the selected text.
    pub(super) fn is_chosen_at(&self, x: i32, y: i32) -> bool {
        let (first, last) = self.selection();
        let area = self.area;
        let is_in = x >= area.left && x < area.right && y >= area.top && y < area.bottom;
        if first == last || self.password != 0 || !is_in {
            return false;
        }
        let line = self.top + ((y - area.top) / self.height) as usize;
        let Some(&start) = self.lines.get(line) else {
            return false;
        };
        let end = self.line_end(line);
        let left = area.left + self.indent(line) - self.x;
        let (from, to) = (first.clamp(start, end), last.clamp(start, end));
        let sides = left + self.width(start, from)..left + self.width(start, to);
        sides.contains(&x)
    }
}

/// Drags the selection out until it is dropped.
pub(super) fn drag_out(window: u64) {
    type DragText = unsafe extern "system" fn(*const u16, u32, u32) -> u32;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetProcAddress(module: u64, name: *const u8) -> u64;
    }
    let taken = with_edit(window, |edit| {
        let (from, to) = edit.selection();
        edit.taken = Some((from, to));
        edit.text[from..to].to_vec()
    });
    let Some(text) = taken.filter(|text| !text.is_empty()) else {
        return;
    };
    let library: Vec<u16> = "combase.dll\0".encode_utf16().collect();
    // SAFETY: the texts end in a null, and it is a function of ours with that type.
    let drag = unsafe {
        let name = c"WindrostDragText".as_ptr().cast();
        match GetProcAddress(LoadLibraryW(library.as_ptr()), name) {
            0 => return,
            address => core::mem::transmute::<u64, DragText>(address),
        }
    };
    let read_only = is_read_only(window);
    let allowed = match read_only {
        true => COPY_IT,
        false => COPY_IT | MOVE_IT,
    };
    // SAFETY: the text lasts for the whole call. Meanwhile messages arrive, and nothing is locked.
    let effect = unsafe { drag(text.as_ptr(), text.len() as u32, allowed) };
    let is_left = with_edit(window, |edit| {
        // If it has been dropped here, it is already in its place.
        let Some((from, to)) = edit.taken.take() else {
            return false;
        };
        let is_same = edit.text.get(from..to) == Some(&text[..]);
        if is_same {
            (edit.anchor, edit.caret) = (from, to);
        }
        is_same
    });
    if is_left == Some(true) && effect == MOVE_IT && !read_only {
        erase(window, Kind::Other, |edit| edit.caret);
    }
}

/// Where something would be dropped, given the point of the screen.
pub fn over(window: u64, mut point: Point, stage: i32) -> i64 {
    /// How close to the edge the text scrolls.
    const EDGE: i32 = 8;
    let can = is_enabled(window) && !is_read_only(window);
    if !can && stage != stage::LEAVE {
        return NOWHERE;
    }
    // SAFETY: it only changes the point.
    unsafe { ScreenToClient(window, &mut point) };
    if stage == stage::SHOW {
        let lines = with_edit(window, |edit| match edit.is_multiline() {
            true if point.y < edit.area.top + EDGE => -1,
            true if point.y >= edit.area.bottom - EDGE => 1,
            _ => 0,
        });
        scroll_by(window, lines.unwrap_or(0), 0);
    }
    let found = with_edit(window, |edit| {
        let at = edit.at_point(point.x, point.y);
        let landing = match stage {
            stage::SHOW => Some(at),
            stage::LEAVE => None,
            _ => edit.landing,
        };
        let is_changed = core::mem::replace(&mut edit.landing, landing) != landing;
        (at, is_changed)
    });
    let Some((at, is_changed)) = found else {
        return NOWHERE;
    };
    if is_changed {
        invalidate(window, None, true);
    }
    at as i64
}

/// Puts what has been dropped in its place, and leaves it selected. Returns whether it has changed.
pub fn put(window: u64, at: usize, moves: bool, text: &[u16]) -> bool {
    let text = match is_read_only(window) {
        true => None,
        false => fitting(window, text),
    };
    let Some(mut new) = text.filter(|text| !text.is_empty()) else {
        over(window, Point::default(), stage::LEAVE);
        return false;
    };
    let length = new.len();
    let found = with_edit(window, |edit| {
        edit.landing = None;
        let at = at.min(edit.text.len());
        let Some((from, to)) = edit.taken.filter(|_| moves) else {
            (edit.anchor, edit.caret) = (at, at);
            return Some(at);
        };
        if (from..=to).contains(&at) {
            return None;
        }
        // Moving inside the same box changes everything between the two places, and so it is
        // undone at once.
        edit.taken = None;
        if at > to {
            new.splice(0..0, edit.text[to..at].iter().copied());
            (edit.anchor, edit.caret) = (from, at);
            Some(at - length)
        } else {
            new.extend(&edit.text[at..from]);
            (edit.anchor, edit.caret) = (at, to);
            Some(at)
        }
    });
    let Some(Some(start)) = found else {
        invalidate(window, None, true);
        return false;
    };
    let before = with_edit(window, |edit| edit.text.len()).unwrap_or(0);
    SetForegroundWindow(window);
    SetFocus(window);
    insert(window, &new, Some(Kind::Other));
    let is_put = with_edit(window, |edit| {
        let is_own = new.len() != length;
        let added = edit.caret.saturating_sub(start).min(length);
        (is_own || edit.text.len() != before).then_some(added)
    });
    let Some(Some(added)) = is_put else {
        return false;
    };
    select(window, start, start + added);
    follow(window);
    true
}

// --- For `ole32.dll` ---

fn pack_point(point: Point) -> u64 {
    point.x as u32 as u64 | (point.y as u32 as u64) << 32
}

/// `notice::DROP_OVER`.
pub fn receive_over(window: u64, stage: u64, point: u64) -> u64 {
    let (x, y) = (point as i32, (point >> 32) as i32);
    over(window, Point { x, y }, stage as i32) as u64
}

/// Where text would go in a text box of any program, or -1 if it cannot be dropped there. `stage`
/// is 1 to show it, 0 when the pointer leaves and 2 just to ask.
#[unsafe(no_mangle)]
pub extern "system" fn WindrostDropOver(window: u64, x: i32, y: i32, stage: i32) -> i64 {
    const PATIENCE_MS: u32 = 1000;
    if crate::system::IsHungAppWindow(window) != 0 {
        return NOWHERE;
    }
    let point = pack_point(Point { x, y });
    let answer = send_within(window, notice::DROP_OVER, stage as u64, point, PATIENCE_MS);
    answer.map_or(NOWHERE, |at| at as i64)
}

/// Drops a text, which ends in a null, where `WindrostDropOver` said.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WindrostDropText(
    window: u64,
    at: i64,
    moves: i32,
    text: *const u16,
) -> crate::Bool {
    let (Some(info), Ok(at)) = (info(window), u64::try_from(at)) else {
        return 0;
    };
    // SAFETY: whoever calls ends the text in a null.
    unsafe {
        if info.thread == thread_id() {
            return put(window, at as usize, moves != 0, units(text)) as crate::Bool;
        }
        let what = (notice::DROP_TEXT, at << 1 | (moves != 0) as u64);
        let answer = shared::send_text(window, info.process, what, text, u32::MAX);
        answer.unwrap_or(0) as crate::Bool
    }
}
