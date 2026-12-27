//! Los controles que añade el programa (`IFileDialogCustomize`). Van entre el nombre y los
//! botones, en las filas que hagan falta.

use super::{
    Data, E_FAIL, E_INVALIDARG, E_NOTIMPL, E_UNEXPECTED, S_OK, base_of_custom, data, give_text,
};
use crate::dialog::*;
use crate::native::*;
use crate::object::Table;
use alloc::vec::Vec;

/// El control no es de los que tienen elementos.
const NO_ITEMS: i32 = 0x8000_4002_u32 as i32;

/// `CDCS_ENABLED` y `CDCS_VISIBLE`.
const ENABLED: u32 = 1;
const VISIBLE: u32 = 2;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// La flecha al lado del botón de aceptar.
    OpenMenu,
    Menu,
    Button,
    List,
    Choices,
    Check,
    Edit,
    Line,
    Label,
    Group,
}

struct Item {
    id: u32,
    label: Vec<u16>,
    state: u32,
}

pub struct Control {
    id: u32,
    kind: Kind,
    /// En `Edit`, lo que hay escrito.
    label: Vec<u16>,
    state: u32,
    items: Vec<Item>,
    selected: Option<u32>,
    is_checked: bool,
    /// El grupo en el que está.
    group: Option<u32>,
    is_prominent: bool,
    /// Uno, o uno por elemento en `Choices`. Sin cuadro no hay ninguno.
    windows: Vec<u64>,
}

impl Control {
    fn has_items(&self) -> bool {
        use Kind::*;
        matches!(self.kind, OpenMenu | Menu | List | Choices)
    }

    fn shown_items(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.state & VISIBLE != 0)
    }
}

fn find(data: &mut Data, id: u32) -> Result<&mut Control, i32> {
    let mut controls = data.controls.iter_mut();
    controls
        .find(|control| control.id == id)
        .ok_or(E_INVALIDARG)
}

/// La función del programa puede dar un texto nulo.
unsafe fn text(text: *const u16) -> Vec<u16> {
    unsafe { read(text as u64, false) }
}

/// Lo que se contesta a partir de un resultado.
fn status(result: Result<(), i32>) -> i32 {
    result.err().unwrap_or(S_OK)
}

/// Escribe donde dice el programa.
unsafe fn put<T>(target: *mut T, value: Result<T, i32>) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    match value {
        Ok(value) => unsafe {
            *target = value;
            S_OK
        },
        Err(status) => status,
    }
}

// Los controles en la ventana.

fn width_of(window: u64, label: &[u16]) -> i32 {
    /// La letra que se subraya lleva `&` delante.
    const MARK: u16 = b'&' as u16;
    let label: Vec<u16> = label.iter().copied().filter(|&c| c != MARK).collect();
    let mut size = Point::default();
    // SAFETY: se dice cuánto mide el texto, y se deja la letra como estaba.
    unsafe {
        let context = GetDC(window);
        let before = SelectObject(context, SendMessageW(window, wm::GET_FONT, 0, 0));
        GetTextExtentPoint32W(context, label.as_ptr(), label.len() as i32, &mut size);
        SelectObject(context, before);
        ReleaseDC(window, context);
    }
    size.x
}

/// El ancho de un botón para que quepa su texto.
pub fn button_width(dialog: u64, label: &[u16]) -> i32 {
    (width_of(dialog, label) + 24).max(88)
}

mod combo {
    pub const ADD: u32 = 0x143;
    pub const GET_SELECTED: u32 = 0x147;
    pub const RESET: u32 = 0x14B;
    pub const SELECT: u32 = 0x14E;
}

/// El primer número de los controles del programa en el diálogo.
const FIRST_ID: u64 = 0x2000;
const ARROW: &str = "▼";

/// Crea las ventanas de los controles, o las vuelve a crear si han cambiado.
pub fn build(object: u64, dialog: u64) {
    const DROP_LIST: u32 = 3;
    const RADIO: u32 = 9;
    const ETCHED: u32 = 0x10;
    let data = data(object);
    let mut next = FIRST_ID;
    let mut id = || {
        next += 1;
        next
    };
    let none = at(0, 0, 10, 10);
    // SAFETY: solo lee un número.
    let focus = unsafe { GetFocus() };
    let mut focused = None;
    for control in &mut data.controls {
        let had_focus = control.windows.iter().position(|&window| window == focus);
        if let (Kind::Edit, Some(&window)) = (control.kind, control.windows.first()) {
            // Lo que haya escrito el usuario.
            control.label = text_of(window);
        }
        for window in control.windows.drain(..) {
            // SAFETY: es una ventana de aquí.
            unsafe { DestroyWindow(window) };
        }
        let labelled = |window: u64, label: &[u16]| {
            set_text(window, label);
            window
        };
        let arrow = units(ARROW);
        let windows = match control.kind {
            Kind::OpenMenu => {
                let window = add(dialog, "Button", "", ws::TAB_STOP, none, id());
                [labelled(window, &arrow)].into()
            }
            Kind::Menu => {
                let window = add(dialog, "Button", "", ws::TAB_STOP, none, id());
                let label = [&control.label[..], &[0x20], &arrow].concat();
                [labelled(window, &label)].into()
            }
            Kind::Button => {
                let window = add(dialog, "Button", "", ws::TAB_STOP, none, id());
                [labelled(window, &control.label)].into()
            }
            Kind::List => {
                let style = DROP_LIST | ws::VERTICAL_SCROLL | ws::TAB_STOP;
                let area = at(0, 0, 100, 240);
                [add(dialog, "ComboBox", "", style, area, id())].into()
            }
            Kind::Choices => {
                let mut windows = Vec::new();
                for item in &control.items {
                    let first = match windows.is_empty() {
                        true => ws::GROUP | ws::TAB_STOP,
                        false => 0,
                    };
                    let window = add(dialog, "Button", "", RADIO | first, none, id());
                    windows.push(labelled(window, &item.label));
                }
                windows
            }
            Kind::Check => {
                let window = check_box(dialog, "", none, id());
                [labelled(window, &control.label)].into()
            }
            Kind::Edit => {
                let window = edit(dialog, none, id(), 0);
                [labelled(window, &control.label)].into()
            }
            Kind::Line => [add(dialog, "Static", "", ETCHED, none, id())].into(),
            Kind::Label | Kind::Group => [labelled(label(dialog, "", none), &control.label)].into(),
        };
        control.windows = windows;
        if control.kind == Kind::List {
            fill(control);
        }
        show_choice(control);
        if let Some(at) = had_focus {
            focused = control.windows.get(at).or(control.windows.first()).copied();
        }
    }
    refresh(data);
    if let Some(window) = focused {
        // SAFETY: es una ventana de aquí.
        unsafe { SetFocus(window) };
    }
}

/// Llena la lista de un desplegable.
fn fill(control: &Control) {
    let Some(&window) = control.windows.first() else {
        return;
    };
    send(window, combo::RESET, 0, 0);
    for item in control.shown_items() {
        let label = ended(&item.label);
        send(window, combo::ADD, 0, label.as_ptr() as u64);
    }
}

/// Enseña lo elegido o marcado.
fn show_choice(control: &Control) {
    let selected = control.selected;
    match (control.kind, &control.windows[..]) {
        (Kind::List, [window]) => {
            let row = control
                .shown_items()
                .position(|item| Some(item.id) == selected);
            let row = row.map_or(u64::MAX, |row| row as u64);
            send(*window, combo::SELECT, row, 0);
        }
        (Kind::Choices, windows) => {
            for (item, &window) in control.items.iter().zip(windows) {
                check(window, Some(item.id) == selected);
            }
        }
        (Kind::Check, [window]) => check(*window, control.is_checked),
        _ => {}
    }
}

fn is_shown(controls: &[Control], control: &Control) -> bool {
    let group = control
        .group
        .and_then(|id| controls.iter().find(|control| control.id == id));
    control.state & VISIBLE != 0 && group.is_none_or(|group| group.state & VISIBLE != 0)
}

/// Pone cada control visible o apagado según su estado.
fn refresh(data: &Data) {
    for control in &data.controls {
        let is_shown = is_shown(&data.controls, control);
        let is_enabled = control.state & ENABLED != 0;
        for (at, &window) in control.windows.iter().enumerate() {
            let item = match control.kind {
                Kind::Choices => control.items.get(at).map_or(0, |item| item.state),
                _ => ENABLED | VISIBLE,
            };
            show(window, is_shown && item & VISIBLE != 0);
            enable(window, is_enabled && item & ENABLED != 0);
        }
    }
}

/// Coloca los controles en filas de ese ancho a partir de `y`. Devuelve lo que ocupan; sin
/// `y`, solo lo calcula.
pub fn arrange(object: u64, x: i32, width: i32, y: Option<i32>) -> i32 {
    const ROW: i32 = 32;
    const HIGH: i32 = 26;
    const GAP: i32 = 12;
    const LINE: i32 = 9;
    let data = data(object);
    let (mut left, mut top) = (0, 0);
    let put = |window: u64, area: Rect| {
        if let Some(y) = y {
            let area = at(
                x + area.left,
                y + area.top,
                area.right - area.left,
                area.bottom - area.top,
            );
            place(window, &area);
        }
    };
    for control in &data.controls {
        if control.is_prominent
            || control.kind == Kind::OpenMenu
            || !is_shown(&data.controls, control)
        {
            continue;
        }
        let Some(&first) = control.windows.first() else {
            continue;
        };
        if control.kind == Kind::Line {
            top += if left > 0 { ROW } else { 0 };
            put(first, at(0, top + LINE / 2 - 1, width, 2));
            (left, top) = (0, top + LINE);
            continue;
        }
        for (index, &window) in control.windows.iter().enumerate() {
            let own = |extra: i32| width_of(first, &control.label) + extra;
            let (wide, inset, high) = match control.kind {
                Kind::Button => (own(24).max(80), 0, HIGH),
                Kind::Menu => (own(44).max(80), 0, HIGH),
                Kind::Check => (own(24), 3, 20),
                Kind::Edit => (160, 1, 24),
                Kind::Label | Kind::Group => (own(4), 5, 18),
                Kind::List => {
                    let items = control.shown_items();
                    let widest = items.map(|item| width_of(first, &item.label)).max();
                    ((widest.unwrap_or(0) + 40).max(110), 1, 240)
                }
                _ => match control.items.get(index) {
                    Some(item) if item.state & VISIBLE != 0 => {
                        (width_of(first, &item.label) + 24, 3, 20)
                    }
                    _ => continue,
                },
            };
            let wide = wide.min(width);
            if left > 0 && left + wide > width {
                (left, top) = (0, top + ROW);
            }
            put(window, at(left, top + inset, wide, high));
            // El letrero de un grupo va pegado a lo suyo.
            left += wide + if control.kind == Kind::Group { 4 } else { GAP };
        }
    }
    top + if left > 0 { ROW } else { 0 }
}

/// Coloca lo que va en la fila de los botones: la flecha del de aceptar y lo que el programa
/// destaca. Empieza por la derecha, en `right`, y `accept` es lo que mide el de aceptar.
/// Devuelve dónde acaba este.
pub fn arrange_buttons(object: u64, right: i32, y: i32, high: i32, accept: i32) -> i32 {
    const ARROW_WIDTH: i32 = 24;
    const GAP: i32 = 8;
    let data = data(object);
    let mut right = right;
    let is_arrow = |control: &&Control| control.kind == Kind::OpenMenu;
    if let Some(control) = data.controls.iter().find(is_arrow)
        && is_shown(&data.controls, control)
        && let Some(&window) = control.windows.first()
    {
        right -= ARROW_WIDTH;
        place(window, &at(right, y, ARROW_WIDTH, high));
    }
    let end = right;
    let mut left = end - accept - GAP;
    for control in data.controls.iter().filter(|control| control.is_prominent) {
        let Some(&window) = control.windows.first() else {
            continue;
        };
        if is_shown(&data.controls, control) {
            let wide = width_of(window, &control.label) + 24;
            left -= wide;
            let tall = if control.kind == Kind::List {
                240
            } else {
                high
            };
            place(window, &at(left, y, wide, tall));
            left -= GAP;
        }
    }
    end
}

/// Ha cambiado qué controles hay: se vuelven a crear si se ve el cuadro.
fn changed(object: u64) {
    let dialog = data(object).window;
    if dialog != 0 {
        build(object, dialog);
        crate::files::rearrange(dialog);
    }
}

/// Han cambiado los elementos de uno. Un desplegable solo se vuelve a llenar, porque el programa
/// puede hacerlo justo cuando se abre, y los menús se hacen al abrirlos.
fn items_changed(object: u64, id: u32) {
    let data = data(object);
    let Ok(control) = find(data, id) else {
        return;
    };
    match control.kind {
        Kind::Choices => changed(object),
        Kind::List => {
            fill(control);
            show_choice(control);
            restated(object);
        }
        _ => {}
    }
}

/// Lo mismo, si solo cambia cómo se ven.
fn restated(object: u64) {
    let data = data(object);
    refresh(data);
    if data.window != 0 {
        crate::files::rearrange(data.window);
    }
}

/// Se cierra el cuadro. Como en Windows, lo escrito en los controles se va con él.
pub fn closed(object: u64) {
    for control in &mut data(object).controls {
        control.windows.clear();
        if control.kind == Kind::Edit {
            control.label.clear();
        }
    }
}

/// Lo que hace el usuario con los controles del programa. Devuelve si era uno de ellos.
pub fn command(object: u64, window: u64, code: u64) -> bool {
    const CLICKED: u64 = 0;
    const LIST_SELECTED: u64 = 1;
    const LIST_OPENED: u64 = 7;
    let data = data(object);
    let mut controls = data.controls.iter_mut();
    let Some(control) = controls.find(|control| control.windows.contains(&window)) else {
        return false;
    };
    let id = control.id;
    match (control.kind, code) {
        (Kind::Button, CLICKED) => super::control_event(object, super::Event::Clicked(id)),
        (Kind::Check, CLICKED) => {
            let is_checked = is_checked(window);
            control.is_checked = is_checked;
            super::control_event(object, super::Event::Checked(id, is_checked));
        }
        (Kind::List, LIST_OPENED) => super::control_event(object, super::Event::Opening(id)),
        (Kind::List, LIST_SELECTED) => {
            let row = send(window, combo::GET_SELECTED, 0, 0) as usize;
            let chosen = control.shown_items().nth(row).map(|item| item.id);
            choose(object, id, chosen);
        }
        (Kind::Choices, CLICKED) => {
            let at = control.windows.iter().position(|&other| other == window);
            let chosen = at.and_then(|at| control.items.get(at)).map(|item| item.id);
            choose(object, id, chosen);
        }
        (Kind::Menu | Kind::OpenMenu, CLICKED) => drop_down(object, id, window),
        _ => {}
    }
    true
}

fn choose(object: u64, id: u32, chosen: Option<u32>) {
    let Some(chosen) = chosen else {
        return;
    };
    if let Ok(control) = find(data(object), id) {
        control.selected = Some(chosen);
    }
    super::control_event(object, super::Event::Selected(id, chosen));
}

/// Abre el menú de un botón y espera a que se elija.
fn drop_down(object: u64, id: u32, window: u64) {
    const GRAYED: u32 = 1;
    const RETURN_CHOSEN: u32 = 0x100;
    const NOT_TOLD: u32 = 0x80;
    super::control_event(object, super::Event::Opening(id));
    let dialog = data(object).window;
    let Ok(control) = find(data(object), id) else {
        return;
    };
    let kind = control.kind;
    let mut area = Rect::default();
    // SAFETY: el menú es de aquí, y los textos se copian.
    let row = unsafe {
        let menu = CreatePopupMenu();
        for (at, item) in control.items.iter().enumerate() {
            if item.state & VISIBLE != 0 {
                let label = ended(&item.label);
                let flags = if item.state & ENABLED == 0 { GRAYED } else { 0 };
                AppendMenuW(menu, flags, at as u64 + 1, label.as_ptr());
            }
        }
        GetWindowRect(window, &mut area);
        let flags = RETURN_CHOSEN | NOT_TOLD;
        let (x, y) = (area.left, area.bottom);
        let chosen = TrackPopupMenu(menu, flags, x, y, 0, dialog, core::ptr::null());
        DestroyMenu(menu);
        chosen as usize
    };
    let Some(row) = row.checked_sub(1) else {
        return;
    };
    let Ok(control) = find(data(object), id) else {
        return;
    };
    let chosen = control.items.get(row).map(|item| item.id);
    if kind == Kind::OpenMenu {
        // Elegir cómo se abre es aceptar.
        control.selected = chosen;
        // SAFETY: no lleva punteros.
        unsafe { PostMessageW(dialog, wm::COMMAND, OK, 0) };
        return;
    }
    choose(object, id, chosen);
}

// `IFileDialogCustomize`.

pub static TABLE: Table<30> = Table([
    super::custom_query as *const (),
    super::custom_keep as *const (),
    super::custom_release as *const (),
    enable_open_menu as *const (),
    add_menu as *const (),
    add_button as *const (),
    add_list as *const (),
    add_choices as *const (),
    add_check as *const (),
    add_edit as *const (),
    add_line as *const (),
    add_label as *const (),
    set_label as *const (),
    get_state as *const (),
    set_state as *const (),
    get_edit as *const (),
    set_edit as *const (),
    get_check as *const (),
    set_check as *const (),
    add_item as *const (),
    remove_item as *const (),
    remove_all as *const (),
    get_item_state as *const (),
    set_item_state as *const (),
    get_selected as *const (),
    set_selected as *const (),
    start_group as *const (),
    end_group as *const (),
    make_prominent as *const (),
    set_item_label as *const (),
]);

fn new_control(this: u64, id: u32, kind: Kind, label: Vec<u16>, is_checked: bool) -> i32 {
    let object = base_of_custom(this);
    let data = data(object);
    if data.controls.iter().any(|control| control.id == id) {
        return E_UNEXPECTED;
    }
    data.controls.push(Control {
        id,
        kind,
        label,
        state: ENABLED | VISIBLE,
        items: Vec::new(),
        selected: None,
        is_checked,
        group: data.group,
        is_prominent: false,
        windows: Vec::new(),
    });
    changed(object);
    S_OK
}

extern "system" fn enable_open_menu(this: u64, id: u32) -> i32 {
    new_control(this, id, Kind::OpenMenu, Vec::new(), false)
}

unsafe extern "system" fn add_menu(this: u64, id: u32, label: *const u16) -> i32 {
    new_control(this, id, Kind::Menu, unsafe { text(label) }, false)
}

unsafe extern "system" fn add_button(this: u64, id: u32, label: *const u16) -> i32 {
    new_control(this, id, Kind::Button, unsafe { text(label) }, false)
}

extern "system" fn add_list(this: u64, id: u32) -> i32 {
    new_control(this, id, Kind::List, Vec::new(), false)
}

extern "system" fn add_choices(this: u64, id: u32) -> i32 {
    new_control(this, id, Kind::Choices, Vec::new(), false)
}

unsafe extern "system" fn add_check(this: u64, id: u32, label: *const u16, checked: i32) -> i32 {
    new_control(this, id, Kind::Check, unsafe { text(label) }, checked != 0)
}

unsafe extern "system" fn add_edit(this: u64, id: u32, written: *const u16) -> i32 {
    new_control(this, id, Kind::Edit, unsafe { text(written) }, false)
}

extern "system" fn add_line(this: u64, id: u32) -> i32 {
    new_control(this, id, Kind::Line, Vec::new(), false)
}

unsafe extern "system" fn add_label(this: u64, id: u32, label: *const u16) -> i32 {
    new_control(this, id, Kind::Label, unsafe { text(label) }, false)
}

/// En un grupo no puede haber otro.
unsafe extern "system" fn start_group(this: u64, id: u32, label: *const u16) -> i32 {
    let data = data(base_of_custom(this));
    if data.group.is_some() {
        return E_UNEXPECTED;
    }
    let status = new_control(this, id, Kind::Group, unsafe { text(label) }, false);
    if status == S_OK {
        data.group = Some(id);
    }
    status
}

extern "system" fn end_group(this: u64) -> i32 {
    match data(base_of_custom(this)).group.take() {
        Some(_) => S_OK,
        None => E_UNEXPECTED,
    }
}

extern "system" fn make_prominent(this: u64, id: u32) -> i32 {
    let object = base_of_custom(this);
    let found = find(data(object), id).map(|control| control.is_prominent = true);
    restated(object);
    status(found)
}

unsafe extern "system" fn set_label(this: u64, id: u32, label: *const u16) -> i32 {
    let object = base_of_custom(this);
    let label = unsafe { text(label) };
    let found = find(data(object), id).map(|control| {
        if let (Kind::Edit, Some(&window)) = (control.kind, control.windows.first()) {
            set_text(window, &label);
        }
        control.label = label;
    });
    changed(object);
    status(found)
}

unsafe extern "system" fn get_state(this: u64, id: u32, target: *mut u32) -> i32 {
    let found = find(data(base_of_custom(this)), id).map(|control| control.state);
    unsafe { put(target, found) }
}

extern "system" fn set_state(this: u64, id: u32, state: u32) -> i32 {
    let object = base_of_custom(this);
    let found = find(data(object), id).map(|control| control.state = state & (ENABLED | VISIBLE));
    restated(object);
    status(found)
}

unsafe extern "system" fn get_edit(this: u64, id: u32, target: *mut *mut u16) -> i32 {
    let found = find(data(base_of_custom(this)), id).and_then(|control| {
        match (control.kind, control.windows.first()) {
            (Kind::Edit, Some(&window)) => Ok(text_of(window)),
            (Kind::Edit, None) => Ok(control.label.clone()),
            _ => Err(E_NOTIMPL),
        }
    });
    unsafe { give_text(target, found) }
}

unsafe extern "system" fn set_edit(this: u64, id: u32, written: *const u16) -> i32 {
    let written = unsafe { text(written) };
    status(
        find(data(base_of_custom(this)), id).and_then(|control| match control.kind {
            Kind::Edit => {
                if let Some(&window) = control.windows.first() {
                    set_text(window, &written);
                }
                control.label = written;
                Ok(())
            }
            _ => Err(E_NOTIMPL),
        }),
    )
}

unsafe extern "system" fn get_check(this: u64, id: u32, target: *mut i32) -> i32 {
    let found = find(data(base_of_custom(this)), id).and_then(|control| match control.kind {
        Kind::Check => Ok(control.is_checked as i32),
        _ => Err(E_NOTIMPL),
    });
    unsafe { put(target, found) }
}

extern "system" fn set_check(this: u64, id: u32, checked: i32) -> i32 {
    let found = find(data(base_of_custom(this)), id).and_then(|control| match control.kind {
        Kind::Check => {
            control.is_checked = checked != 0;
            show_choice(control);
            Ok(())
        }
        _ => Err(E_NOTIMPL),
    });
    status(found)
}

fn with_items(data: &mut Data, id: u32) -> Result<&mut Control, i32> {
    let control = find(data, id)?;
    match control.has_items() {
        true => Ok(control),
        false => Err(NO_ITEMS),
    }
}

fn find_item(data: &mut Data, id: u32, item: u32) -> Result<&mut Item, i32> {
    let mut items = with_items(data, id)?.items.iter_mut();
    items.find(|other| other.id == item).ok_or(E_INVALIDARG)
}

unsafe extern "system" fn add_item(this: u64, id: u32, item: u32, label: *const u16) -> i32 {
    let object = base_of_custom(this);
    let label = unsafe { text(label) };
    let found = with_items(data(object), id).and_then(|control| {
        if control.items.iter().any(|other| other.id == item) {
            return Err(E_INVALIDARG);
        }
        control.items.push(Item {
            id: item,
            label,
            state: ENABLED | VISIBLE,
        });
        // Abrir de la primera forma es lo normal.
        if control.kind == Kind::OpenMenu && control.selected.is_none() {
            control.selected = Some(item);
        }
        Ok(())
    });
    items_changed(object, id);
    status(found)
}

extern "system" fn remove_item(this: u64, id: u32, item: u32) -> i32 {
    let object = base_of_custom(this);
    let found = with_items(data(object), id).and_then(|control| {
        let count = control.items.len();
        control.items.retain(|other| other.id != item);
        if control.selected == Some(item) {
            control.selected = None;
        }
        match control.items.len() < count {
            true => Ok(()),
            false => Err(E_INVALIDARG),
        }
    });
    items_changed(object, id);
    status(found)
}

/// Tampoco lo hace Windows: hay que quitarlos de uno en uno.
extern "system" fn remove_all(_: u64, _id: u32) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn get_item_state(this: u64, id: u32, item: u32, target: *mut u32) -> i32 {
    let found = find_item(data(base_of_custom(this)), id, item).map(|item| item.state);
    unsafe { put(target, found) }
}

extern "system" fn set_item_state(this: u64, id: u32, item: u32, state: u32) -> i32 {
    let object = base_of_custom(this);
    let found = find_item(data(object), id, item);
    let found = found.map(|item| item.state = state & (ENABLED | VISIBLE));
    items_changed(object, id);
    status(found)
}

unsafe extern "system" fn get_selected(this: u64, id: u32, target: *mut u32) -> i32 {
    let found = with_items(data(base_of_custom(this)), id).and_then(|control| {
        match (control.kind, control.selected) {
            (Kind::Menu, _) => Err(E_NOTIMPL),
            (_, selected) => selected.ok_or(E_FAIL),
        }
    });
    unsafe { put(target, found) }
}

extern "system" fn set_selected(this: u64, id: u32, item: u32) -> i32 {
    let found = with_items(data(base_of_custom(this)), id).and_then(|control| {
        if control.kind == Kind::Menu {
            return Err(E_NOTIMPL);
        }
        if !control.items.iter().any(|other| other.id == item) {
            return Err(E_INVALIDARG);
        }
        control.selected = Some(item);
        show_choice(control);
        Ok(())
    });
    status(found)
}

/// Windows no deja cambiar los de un desplegable.
unsafe extern "system" fn set_item_label(this: u64, id: u32, item: u32, label: *const u16) -> i32 {
    let object = base_of_custom(this);
    let label = unsafe { text(label) };
    if let Ok(control) = find(data(object), id)
        && control.kind == Kind::List
    {
        return E_NOTIMPL;
    }
    let found = find_item(data(object), id, item).map(|item| item.label = label);
    items_changed(object, id);
    status(found)
}
