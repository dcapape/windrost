//! The dialogs for changing a value and for searching. The templates are made when opening them.

use crate::native::*;
use ordenes::registry::{self, wide};
use std::cell::RefCell;

const OK: u16 = 1;
const CANCEL: u16 = 2;
const DATA: u16 = 100;
const HEX: u16 = 101;
const DECIMAL: u16 = 102;
const NAME: u16 = 103;
const KEYS: u16 = 104;
const VALUES: u16 = 105;
const DATAS: u16 = 106;
const AUTHORS: u16 = 107;
const WHOLE: u16 = 108;
/// The "command" for when a little time passes.
const TICK: u16 = 0xFFFF;

const BUTTON: u16 = 0x80;
const EDIT: u16 = 0x81;
const STATIC: u16 = 0x82;

struct Item {
    class: u16,
    style: u32,
    id: u16,
    /// Position and size, in dialog units.
    area: [i16; 4],
    text: &'static str,
}

const fn label(text: &'static str, area: [i16; 4]) -> Item {
    item(STATIC, 0, 0xFFFF, text, area)
}

const fn item(class: u16, style: u32, id: u16, text: &'static str, area: [i16; 4]) -> Item {
    Item {
        class,
        style,
        id,
        area,
        text,
    }
}

const fn field(style: u32, id: u16, area: [i16; 4]) -> Item {
    item(EDIT, ws::BORDER | AUTO_HSCROLL | style, id, "", area)
}

const fn check(text: &'static str, id: u16, area: [i16; 4]) -> Item {
    item(BUTTON, ws::TAB_STOP | AUTO_CHECK, id, text, area)
}

const AUTO_HSCROLL: u32 = 0x80;
const MULTI_LINE: u32 = 0x4 | 0x40 | 0x1000 | ws::VSCROLL;
const READ_ONLY: u32 = 0x800;
const DEFAULT_BUTTON: u32 = 1;
const AUTO_CHECK: u32 = 3;
const AUTO_RADIO: u32 = 9;
const GROUP_BOX: u32 = 7;

const fn accept(text: &'static str, area: [i16; 4]) -> Item {
    item(BUTTON, ws::TAB_STOP | DEFAULT_BUTTON, OK, text, area)
}

const fn cancel(area: [i16; 4]) -> Item {
    item(BUTTON, ws::TAB_STOP, CANCEL, "Cancelar", area)
}

/// `DLGTEMPLATE`, with what follows it.
fn template(title: &str, size: [i16; 2], items: &[Item]) -> Vec<u32> {
    const MODAL_FRAME: u32 = 0x80;
    const SHELL_FONT: u32 = 0x48;
    const CENTER: u32 = 0x800;
    const POPUP: u32 = 0x80C8_0000;
    let mut data: Vec<u16> = Vec::new();
    let double =
        |data: &mut Vec<u16>, value: u32| data.extend([value as u16, (value >> 16) as u16]);
    double(&mut data, POPUP | MODAL_FRAME | SHELL_FONT | CENTER);
    double(&mut data, 0);
    data.extend([items.len() as u16, 0, 0, size[0] as u16, size[1] as u16]);
    // Without a menu and with the usual class.
    data.extend([0, 0]);
    data.extend(wide(title));
    data.push(9);
    data.extend(wide("Segoe UI"));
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
        // Fields notify of other things in the upper half.
        wm::COMMAND if w >> 16 == 0 => w as u16,
        wm::TIMER => TICK,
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
fn open(
    owner: Window,
    title: &str,
    size: [i16; 2],
    items: &[Item],
    start: &dyn Fn(Window),
    act: &mut dyn FnMut(Window, u16) -> Option<isize>,
) -> isize {
    let template = template(title, size, items);
    let actions = Actions {
        start,
        act: RefCell::new(act),
    };
    let actions = &raw const actions as isize;
    // SAFETY: the template and the actions last until it is closed.
    unsafe { DialogBoxIndirectParamW(0, template.as_ptr(), owner.0, procedure, actions) }
}

const BM_GET_CHECK: u32 = 0xF0;
const BM_SET_CHECK: u32 = 0xF1;
const EM_SET_LIMIT: u32 = 0xC5;
const EM_SET_SELECTION: u32 = 0xB1;

fn is_checked(dialog: Window, id: u16) -> bool {
    dialog.item(id).send(BM_GET_CHECK, 0, 0) == 1
}

fn set_checked(dialog: Window, id: u16, value: bool) {
    dialog.item(id).send(BM_SET_CHECK, value.into(), 0);
}

fn name_label(name: &str) -> &str {
    match name {
        "" => crate::list::DEFAULT,
        name => name,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Line,
    Lines,
    /// With all the letters equally wide.
    Columns,
}

/// A dialog with the name of the value and a field with its data.
fn edit(owner: Window, title: &str, name: &str, text: &str, shape: Shape) -> Option<String> {
    let (extra, style) = match shape {
        Shape::Line => (0, 0),
        _ => (90, MULTI_LINE),
    };
    let items = [
        label("Nombre del valor:", [7, 7, 200, 8]),
        field(READ_ONLY, NAME, [7, 18, 246, 13]),
        label("Información del valor:", [7, 38, 200, 8]),
        field(ws::TAB_STOP | style, DATA, [7, 49, 246, 13 + extra]),
        accept("Aceptar", [148, 71 + extra, 50, 14]),
        cancel([203, 71 + extra, 50, 14]),
    ];
    let columns = font("Courier New", 13);
    let mut result = None;
    let start = |dialog: Window| {
        dialog.item(NAME).set_text(name_label(name));
        let data = dialog.item(DATA);
        if shape == Shape::Columns {
            data.send(wm::SET_FONT, columns, 1);
        }
        data.send(EM_SET_LIMIT, 0, 0);
        data.set_text(text);
        data.send(EM_SET_SELECTION, 0, -1);
    };
    open(
        owner,
        title,
        [260, 92 + extra],
        &items,
        &start,
        &mut |dialog, id| {
            (id == OK).then(|| {
                result = Some(dialog.item(DATA).text());
                1
            })
        },
    );
    delete_font(columns);
    result
}

pub fn edit_text(owner: Window, name: &str, text: &str) -> Option<String> {
    let shape = if text.contains('\n') {
        Shape::Lines
    } else {
        Shape::Line
    };
    edit(owner, "Editar cadena", name, text, shape)
}

/// One text on each line. There cannot be an empty one, which marks the end.
pub fn edit_texts(owner: Window, name: &str, texts: &[String]) -> Option<Vec<String>> {
    let text = texts.join("\r\n");
    let text = edit(owner, "Editar cadena múltiple", name, &text, Shape::Lines)?;
    let lines = text.lines().filter(|line| !line.is_empty());
    Some(lines.map(str::to_owned).collect())
}

pub fn edit_bytes(owner: Window, name: &str, data: &[u8]) -> Option<Vec<u8>> {
    let lines = data.chunks(16).map(crate::list::hexadecimal);
    let mut text = lines.collect::<Vec<_>>().join("\r\n");
    loop {
        text = edit(owner, "Editar valor binario", name, &text, Shape::Columns)?;
        // With spaces wherever wanted, but each byte whole.
        let digits: String = text.split_whitespace().collect();
        match registry::parse_bytes(&digits) {
            Some(data) if digits.len() % 2 == 0 => return Some(data),
            _ => owner.error("Tienen que ser bytes en hexadecimal, con dos cifras cada uno."),
        }
    }
}

pub fn edit_number(owner: Window, name: &str, number: u64, bits: u32) -> Option<u64> {
    const RADIO: u32 = ws::TAB_STOP | AUTO_RADIO;
    const ITEMS: [Item; 9] = [
        label("Nombre del valor:", [7, 7, 200, 8]),
        field(READ_ONLY, NAME, [7, 18, 196, 13]),
        label("Información del valor:", [7, 38, 90, 8]),
        field(ws::TAB_STOP | ws::GROUP, DATA, [7, 49, 90, 13]),
        item(BUTTON, GROUP_BOX, 0xFFFF, "Base", [105, 38, 98, 40]),
        item(
            BUTTON,
            RADIO | ws::GROUP,
            HEX,
            "Hexadecimal",
            [112, 49, 80, 10],
        ),
        item(BUTTON, RADIO, DECIMAL, "Decimal", [112, 62, 80, 10]),
        accept("Aceptar", [98, 86, 50, 14]),
        cancel([153, 86, 50, 14]),
    ];
    let title = format!("Editar valor de {bits} bits");
    let start = |dialog: Window| {
        dialog.item(NAME).set_text(name_label(name));
        set_checked(dialog, HEX, true);
        let data = dialog.item(DATA);
        data.set_text(&format!("{number:x}"));
        data.send(EM_SET_SELECTION, 0, -1);
    };
    let read = |dialog: Window, base| {
        let text = dialog.item(DATA).text();
        let number = u64::from_str_radix(text.trim().trim_start_matches("0x"), base).ok();
        number.filter(|&number| bits == 64 || number >> bits == 0)
    };
    // In the one it is written in.
    let mut base = 16;
    let mut result = None;
    let mut act = |dialog: Window, id| {
        let wanted = match id {
            OK => base,
            HEX => 16,
            DECIMAL => 10,
            _ => return None,
        };
        let number = read(dialog, base);
        if id == OK {
            if number.is_none() {
                dialog.error(&format!("No es un número de {bits} bits en esa base."));
                dialog.item(DATA).focus();
            }
            result = number;
            return number.map(|_| 1);
        }
        if let Some(number) = number {
            dialog.item(DATA).set_text(&match wanted {
                16 => format!("{number:x}"),
                _ => number.to_string(),
            });
        }
        base = wanted;
        None
    };
    open(owner, &title, [210, 107], &ITEMS, &start, &mut act);
    result
}

/// What is searched for and where.
#[derive(Clone)]
pub struct Query {
    pub text: String,
    pub keys: bool,
    pub values: bool,
    pub data: bool,
    /// In the programs and users that create and change things.
    pub authors: bool,
    pub whole: bool,
}

impl Default for Query {
    fn default() -> Self {
        Self {
            text: String::new(),
            keys: true,
            values: true,
            data: true,
            authors: false,
            whole: false,
        }
    }
}

pub fn find(owner: Window, old: &Query) -> Option<Query> {
    const ITEMS: [Item; 10] = [
        label("Buscar:", [7, 10, 30, 8]),
        field(ws::TAB_STOP, DATA, [40, 8, 150, 13]),
        item(BUTTON, GROUP_BOX, 0xFFFF, "Mirar en", [7, 28, 183, 66]),
        check("Claves", KEYS, [14, 40, 160, 10]),
        check("Nombres de los valores", VALUES, [14, 53, 160, 10]),
        check("Datos", DATAS, [14, 66, 160, 10]),
        check(
            "Programas y usuarios que lo han escrito",
            AUTHORS,
            [14, 79, 170, 10],
        ),
        check("Solo si coincide entero", WHOLE, [7, 100, 160, 10]),
        accept("Buscar", [198, 8, 50, 14]),
        cancel([198, 26, 50, 14]),
    ];
    let start = |dialog: Window| {
        dialog.item(DATA).set_text(&old.text);
        dialog.item(DATA).send(EM_SET_SELECTION, 0, -1);
        set_checked(dialog, KEYS, old.keys);
        set_checked(dialog, VALUES, old.values);
        set_checked(dialog, DATAS, old.data);
        set_checked(dialog, AUTHORS, old.authors);
        set_checked(dialog, WHOLE, old.whole);
    };
    let mut result = None;
    let mut act = |dialog: Window, id| {
        let query = Query {
            text: dialog.item(DATA).text(),
            keys: is_checked(dialog, KEYS),
            values: is_checked(dialog, VALUES),
            data: is_checked(dialog, DATAS),
            authors: is_checked(dialog, AUTHORS),
            whole: is_checked(dialog, WHOLE),
        };
        let somewhere = query.keys || query.values || query.data || query.authors;
        (id == OK && !query.text.is_empty() && somewhere).then(|| {
            result = Some(query);
            1
        })
    };
    open(owner, "Buscar", [255, 117], &ITEMS, &start, &mut act);
    result
}

/// Repeats `step` until it returns something, allowing it to be canceled.
pub fn wait<T>(
    owner: Window,
    text: &'static str,
    step: &mut dyn FnMut() -> Option<T>,
) -> Option<T> {
    let items = [
        label(text, [10, 12, 160, 8]),
        item(
            BUTTON,
            ws::TAB_STOP | DEFAULT_BUTTON,
            CANCEL,
            "Cancelar",
            [65, 32, 50, 14],
        ),
    ];
    let mut result = None;
    // SAFETY: it carries no pointers, and is removed on closing.
    let start = |dialog: Window| unsafe {
        SetTimer(dialog.0, 1, 10, 0);
    };
    let mut act = |_, id| {
        if id == TICK && result.is_none() {
            result = step();
        }
        result.is_some().then_some(1)
    };
    open(owner, crate::TITLE, [180, 53], &items, &start, &mut act);
    result
}
