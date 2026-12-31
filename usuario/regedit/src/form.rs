//! Dialogs whose templates are made when opening them. `firewall.exe` and `mmc.exe` also use this file.

use crate::native::*;
use ordenes::registry::wide;
use std::cell::RefCell;

pub const OK: u16 = 1;
pub const CANCEL: u16 = 2;
/// The "command" for when a little time passes.
pub const TICK: u16 = 0xFFFF;

/// What a row of tabs notifies when another one is chosen, which comes as its "command".
pub const TAB_CHANGED: i32 = -551;

pub const BUTTON: u16 = 0x80;
pub const EDIT: u16 = 0x81;
pub const STATIC: u16 = 0x82;

pub struct Item<'a> {
    class: u16,
    style: u32,
    pub id: u16,
    /// Position and size, in dialog units.
    area: [i16; 4],
    text: &'a str,
}

pub const fn label(text: &str, area: [i16; 4]) -> Item<'_> {
    item(STATIC, 0, 0xFFFF, text, area)
}

pub const fn item(class: u16, style: u32, id: u16, text: &str, area: [i16; 4]) -> Item<'_> {
    Item {
        class,
        style,
        id,
        area,
        text,
    }
}

pub const fn field(style: u32, id: u16, area: [i16; 4]) -> Item<'static> {
    item(EDIT, ws::BORDER | AUTO_HSCROLL | style, id, "", area)
}

pub const fn check(text: &str, id: u16, area: [i16; 4]) -> Item<'_> {
    item(BUTTON, ws::TAB_STOP | AUTO_CHECK, id, text, area)
}

pub const AUTO_HSCROLL: u32 = 0x80;
pub const MULTI_LINE: u32 = 0x4 | 0x40 | 0x1000 | ws::VSCROLL;
pub const READ_ONLY: u32 = 0x800;
pub const DEFAULT_BUTTON: u32 = 1;
pub const AUTO_CHECK: u32 = 3;
pub const AUTO_RADIO: u32 = 9;
pub const GROUP_BOX: u32 = 7;

pub const fn accept(text: &str, area: [i16; 4]) -> Item<'_> {
    item(BUTTON, ws::TAB_STOP | DEFAULT_BUTTON, OK, text, area)
}

pub const fn cancel(area: [i16; 4]) -> Item<'static> {
    item(BUTTON, ws::TAB_STOP, CANCEL, "Cancelar", area)
}

const SHELL_FONT: u32 = 0x48;

/// The template of a page of a sheet.
pub fn page(size: [i16; 2], items: &[Item]) -> Vec<u32> {
    const CONTROL: u32 = 0x400;
    let style = ws::CHILD | ws::VISIBLE | CONTROL | SHELL_FONT;
    template(style, "", size, items)
}

/// `DLGTEMPLATE`, with what follows it.
/// The pages have the font of the sheet, which decides their size.
fn template(style: u32, title: &str, size: [i16; 2], items: &[Item]) -> Vec<u32> {
    let mut data: Vec<u16> = Vec::new();
    let double =
        |data: &mut Vec<u16>, value: u32| data.extend([value as u16, (value >> 16) as u16]);
    double(&mut data, style);
    double(&mut data, 0);
    data.extend([items.len() as u16, 0, 0, size[0] as u16, size[1] as u16]);
    // Without a menu and with the usual class.
    data.extend([0, 0]);
    data.extend(wide(title));
    let (size, font) = match style & ws::CHILD {
        0 => (9, "Segoe UI"),
        _ => (8, "MS Shell Dlg"),
    };
    data.push(size);
    data.extend(wide(font));
    for item in items {
        data.resize(data.len().next_multiple_of(2), 0);
        double(&mut data, item.style | ws::CHILD | ws::VISIBLE);
        double(&mut data, 0);
        data.extend(item.area.map(|number| number as u16));
        data.extend([item.id, 0xFFFF, item.class]);
        data.extend(wide(item.text));
        data.push(0);
    }
    data.push(0);
    // It has to start at a multiple of four.
    let pairs = data.chunks(2);
    pairs
        .map(|pair| pair[0] as u32 | (*pair.get(1).unwrap_or(&0) as u32) << 16)
        .collect()
}

/// What a dialog does: `start` when it opens and `act` with each button, which returns the result
/// when it can be closed.
struct Actions<'a> {
    start: &'a dyn Fn(Window),
    act: RefCell<&'a mut dyn FnMut(Window, u16) -> Option<isize>>,
}

const USER_DATA: i32 = 16;
/// Of a drop-down list. Pressing a button is a zero.
const SELECTION_CHANGED: usize = 1;

unsafe extern "system" fn procedure(dialog: usize, message: u32, w: usize, l: isize) -> isize {
    let window = Window(dialog);
    if message == wm::INIT_DIALOG {
        // SAFETY: it is what `open` gave, which waits for it to close.
        let actions = unsafe {
            SetWindowLongPtrW(dialog, USER_DATA, l);
            &*(l as *const Actions)
        };
        (actions.start)(window);
        return 1;
    }
    let id = match message {
        // Fields notify of other things in the upper half, with higher numbers.
        wm::COMMAND if w >> 16 <= SELECTION_CHANGED => w as u16,
        wm::TIMER => TICK,
        wm::NOTIFY => {
            // SAFETY: it is what all the notifications start with.
            let notice = unsafe { &*(l as *const Notice) };
            match notice.code {
                TAB_CHANGED => notice.id as u16,
                _ => return 0,
            }
        }
        _ => return 0,
    };
    // SAFETY: as above. It is zero if it has not been opened yet.
    let actions = unsafe { (GetWindowLongPtrW(dialog, USER_DATA) as *const Actions).as_ref() };
    let Some(actions) = actions else {
        return 0;
    };
    let result = match id {
        CANCEL => Some(0),
        // If it is busy, it has opened a message.
        _ => match actions.act.try_borrow_mut() {
            Ok(mut act) => act(window, id),
            Err(_) => None,
        },
    };
    if let Some(result) = result {
        // SAFETY: no lleva punteros.
        unsafe { EndDialog(dialog, result) };
    }
    1
}

/// Opens a dialog and waits. Returns zero if it is canceled.
pub fn open(
    owner: Window,
    title: &str,
    size: [i16; 2],
    items: &[Item],
    start: &dyn Fn(Window),
    act: &mut dyn FnMut(Window, u16) -> Option<isize>,
) -> isize {
    const MODAL_FRAME: u32 = 0x80;
    const CENTER: u32 = 0x800;
    const POPUP: u32 = 0x80C8_0000;
    let style = POPUP | MODAL_FRAME | SHELL_FONT | CENTER;
    let template = template(style, title, size, items);
    let actions = Actions {
        start,
        act: RefCell::new(act),
    };
    let actions = &raw const actions as isize;
    // SAFETY: the template and the actions last until it is closed.
    unsafe { DialogBoxIndirectParamW(0, template.as_ptr(), owner.0, procedure, actions) }
}

pub const BM_GET_CHECK: u32 = 0xF0;
pub const BM_SET_CHECK: u32 = 0xF1;
pub const EM_SET_LIMIT: u32 = 0xC5;
pub const EM_SET_SELECTION: u32 = 0xB1;

pub fn is_checked(dialog: Window, id: u16) -> bool {
    dialog.item(id).send(BM_GET_CHECK, 0, 0) == 1
}

pub fn set_checked(dialog: Window, id: u16, value: bool) {
    dialog.item(id).send(BM_SET_CHECK, value.into(), 0);
}
