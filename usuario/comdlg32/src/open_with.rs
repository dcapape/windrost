//! The dialog box for choosing which program opens a file, which in Windows is another program
//! (`OpenWith.exe`). It is opened by `shell32`, which is the one that knows the programs there are.

use crate::dialog::*;
use crate::native::*;
use crate::object::{method, release};
use alloc::vec::Vec;
use core::ptr::null_mut;

#[link(name = "shell32")]
unsafe extern "system" {
    fn SHAssocEnumHandlers(extension: *const u16, filter: u32, target: *mut u64) -> i32;
    fn PathFindExtensionW(path: *const u16) -> *const u16;
    fn PathFindFileNameW(path: *const u16) -> *const u16;
    fn ExtractIconExW(
        path: *const u16,
        index: i32,
        large: *mut u64,
        small: *mut u64,
        count: u32,
    ) -> u32;
    /// Only in windrost.
    fn OpenWithProgram(program: *const u16, file: *const u16, open: i32, always: i32) -> i32;
}

const S_OK: i32 = 0;
const CANCELLED: i32 = 0x8007_04C7_u32 as i32;

/// What can be requested, with the numbers of `IOpenWithLauncher` and one more.
mod how {
    /// The default program is chosen, and nothing is opened.
    pub const ONLY_DEFAULT: u32 = 4;
    /// Using it always is not offered.
    pub const ONCE: u32 = 0x100;
}

mod id {
    pub const LIST: u64 = 100;
    pub const BROWSE: u64 = 101;
    pub const ALWAYS: u64 = 102;
}

mod list {
    pub const SET_IMAGES: u32 = 0x1003;
    pub const NEXT: u32 = 0x100C;
    pub const SHOW: u32 = 0x1013;
    pub const SET_STATE: u32 = 0x102B;
    pub const SET_EXTENDED: u32 = 0x1036;
    pub const ADD_ROW: u32 = 0x104D;
    pub const ADD_COLUMN: u32 = 0x1061;
}

/// `LVCOLUMNW`.
#[repr(C)]
#[derive(Default)]
struct Column {
    mask: u32,
    format: i32,
    width: i32,
    rest: [u64; 5],
}

/// `LVITEMW`.
#[repr(C)]
#[derive(Default)]
struct Row {
    mask: u32,
    row: i32,
    column: i32,
    state: u32,
    state_mask: u32,
    text: u64,
    size: i32,
    image: i32,
    data: u64,
    rest: [u64; 5],
}

struct State {
    file: Vec<u16>,
    how: u32,
    /// The paths, in the order of the list.
    programs: Vec<Vec<u16>>,
    images: u64,
}

/// Waits for one to be chosen and opens it. Returns an `HRESULT`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChooseProgram(owner: u64, file: *const u16, how: u32) -> i32 {
    const SIDE: i32 = 32;
    const COLORS: u32 = 0x20;
    const MASK: u32 = 1;
    let mut state = State {
        file: unsafe { read(file as u64, false) },
        how,
        programs: Vec::new(),
        // SAFETY: no lleva punteros.
        images: unsafe { ImageList_Create(SIDE, SIDE, COLORS | MASK, 8, 8) },
    };
    let result = run(owner, PLAIN, procedure, &raw mut state as u64);
    // SAFETY: the image list is ours.
    unsafe { ImageList_Destroy(state.images) };
    result as i32
}

/// Calls a function of a program in the list that gives a text.
unsafe fn text_from(handler: u64, function: usize) -> Vec<u16> {
    type Get = unsafe extern "system" fn(u64, *mut *mut u16) -> i32;
    let mut text = null_mut();
    unsafe {
        if method::<Get>(handler, function)(handler, &mut text) != S_OK {
            return Vec::new();
        }
        let result = read(text as u64, false);
        CoTaskMemFree(text.cast());
        result
    }
}

fn start(dialog: u64, state: &mut State) {
    const REPORT: u32 = 1;
    const LIST: u32 = REPORT | 0x4 | 0x8 | 0x4000;
    const FULL_ROW: u64 = 0x20 | 0x1_0000;
    const SMALL: u64 = 1;
    const WIDTH: i32 = 372;
    set_text(dialog, &units("Abrir con"));
    let file = ended(&state.file);
    // SAFETY: the text ends in a null, and what they return is inside it.
    let (name, extension) = unsafe {
        let name = read(PathFindFileNameW(file.as_ptr()) as u64, false);
        (name, read(PathFindExtensionW(file.as_ptr()) as u64, false))
    };
    let only_default = state.how & how::ONLY_DEFAULT != 0;
    let kind = alloc::string::String::from_utf16_lossy(&extension);
    let question = match only_default {
        true => alloc::format!("¿Cómo quieres abrir los archivos {kind} a partir de ahora?"),
        false => "¿Cómo quieres abrir este archivo?".into(),
    };
    label(dialog, &question, at(16, 14, WIDTH, 20));
    let shown = label(dialog, "", at(16, 36, WIDTH, 20));
    set_text(shown, &name);

    let style = (0, LIST | ws::VERTICAL_SCROLL | ws::TAB_STOP);
    let area = at(16, 64, WIDTH, 232);
    let list = add_framed(dialog, "SysListView32", "", style, area, id::LIST);
    send(list, list::SET_EXTENDED, FULL_ROW, FULL_ROW);
    send(list, list::SET_IMAGES, SMALL, state.images);
    let column = Column {
        mask: 2,
        width: WIDTH - 24,
        ..Column::default()
    };
    send(list, list::ADD_COLUMN, 0, &raw const column as u64);
    fill(list, state, &ended(&extension));

    button(
        dialog,
        "&Buscar otra aplicación…",
        at(16, 306, 176, 26),
        id::BROWSE,
    );
    let mut y = 344;
    if state.how & how::ONCE == 0 && !only_default && !extension.is_empty() {
        let text = alloc::format!("&Usar siempre esta aplicación para abrir los archivos {kind}");
        check_box(dialog, &text, at(16, y, WIDTH, 20), id::ALWAYS);
        y += 32;
    }
    button(dialog, "Aceptar", at(204, y, 88, 26), OK);
    button(dialog, "Cancelar", at(300, y, 88, 26), CANCEL);
    fit(dialog, WIDTH + 32, y + 40);
    if state.programs.is_empty() {
        enable(item(dialog, OK), false);
    }
    // SAFETY: no lleva punteros.
    unsafe { SetFocus(list) };
}

fn fill(list: u64, state: &mut State, extension: &[u16]) {
    type Next = unsafe extern "system" fn(u64, u32, *mut u64, *mut u32) -> i32;
    const ALL: u32 = 0;
    let (mut handlers, mut handler, mut count) = (0, 0, 0);
    // SAFETY: the texts end in a null, and each object is released when done with it.
    unsafe {
        if SHAssocEnumHandlers(extension.as_ptr(), ALL, &mut handlers) != S_OK {
            return;
        }
        while method::<Next>(handlers, 3)(handlers, 1, &mut handler, &mut count) == S_OK {
            let (path, name) = (text_from(handler, 3), text_from(handler, 4));
            release(handler);
            add_program(list, state, path, &name);
        }
        release(handlers);
    }
    if !state.programs.is_empty() {
        select(list, 0);
    }
}

fn add_program(list: u64, state: &mut State, path: Vec<u16>, name: &[u16]) {
    const TEXT_IMAGE: u32 = 1 | 2;
    let (path_text, name) = (ended(&path), ended(name));
    let mut icon = 0;
    // SAFETY: the text ends in a null, and the icon belongs to whoever requests it.
    let image = unsafe {
        ExtractIconExW(path_text.as_ptr(), 0, &mut icon, null_mut(), 1);
        let image = match icon {
            0 => -1,
            _ => ImageList_ReplaceIcon(state.images, -1, icon),
        };
        DestroyIcon(icon);
        image
    };
    let row = Row {
        mask: TEXT_IMAGE,
        row: state.programs.len() as i32,
        text: name.as_ptr() as u64,
        image,
        ..Row::default()
    };
    send(list, list::ADD_ROW, 0, &raw const row as u64);
    state.programs.push(path);
}

fn select(list: u64, at: usize) {
    const SELECTED: u32 = 3;
    let row = Row {
        state: SELECTED,
        state_mask: SELECTED,
        ..Row::default()
    };
    send(list, list::SET_STATE, at as u64, &raw const row as u64);
    send(list, list::SHOW, at as u64, 0);
}

/// A program that is not in the list: it is added, selected.
fn browse(dialog: u64, state: &mut State) {
    let Some(path) = crate::files::choose_program(dialog) else {
        return;
    };
    let list = item(dialog, id::LIST);
    let start = path.iter().rposition(|&c| c == b'\\' as u16);
    let name = path[start.map_or(0, |at| at + 1)..].to_vec();
    let last = state.programs.len();
    add_program(list, state, path, &name);
    select(list, last);
    enable(item(dialog, OK), true);
}

fn accept(dialog: u64, state: &State) {
    const IS_SELECTED: u64 = 2;
    let row = send(item(dialog, id::LIST), list::NEXT, u64::MAX, IS_SELECTED);
    let Some(program) = state.programs.get(row as u32 as usize) else {
        return;
    };
    let only_default = state.how & how::ONLY_DEFAULT != 0;
    let box_ = item(dialog, id::ALWAYS);
    let always = only_default || box_ != 0 && is_checked(box_);
    let (program, file) = (ended(program), ended(&state.file));
    // SAFETY: the texts end in a null.
    let status = unsafe {
        OpenWithProgram(
            program.as_ptr(),
            file.as_ptr(),
            !only_default as i32,
            always as i32,
        )
    };
    match status {
        S_OK => end(dialog, S_OK),
        _ => {
            ask(dialog, "No se ha podido abrir el programa.", WARNING);
        }
    }
}

fn end(dialog: u64, result: i32) {
    // SAFETY: it is a dialog of this thread.
    unsafe { EndDialog(dialog, result as i64) };
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, w: u64, l: u64) -> u64 {
    const DOUBLE_CLICK: i32 = -3;
    if message == wm::INIT_DIALOG {
        keep(dialog, l as *mut State);
        if let Some(state) = state::<State>(dialog) {
            start(dialog, state);
        }
        // The focus is already set.
        return 0;
    }
    let Some(state) = state::<State>(dialog) else {
        return 0;
    };
    match message {
        wm::COMMAND => match w & 0xFFFF {
            OK => accept(dialog, state),
            CANCEL => end(dialog, CANCELLED),
            id::BROWSE => browse(dialog, state),
            _ => return 0,
        },
        wm::NOTIFY => {
            // SAFETY: it is the header of all notifications.
            let notice = unsafe { *(l as *const Notice) };
            if notice.id != id::LIST || notice.code != DOUBLE_CLICK {
                return 0;
            }
            accept(dialog, state);
        }
        wm::DESTROY => forget(dialog),
        _ => return 0,
    }
    1
}
