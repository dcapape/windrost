//! Lo que se puede hacer en una vista: los menús, las teclas, el portapapeles y arrastrar.

use super::entries::{self, CAN_RENAME, Entry, attributes};
use super::native::*;
use super::{State, choice, groups, mode, reload, set_mode, sort};
use crate::data::{DATA_OBJECT, files_in, number_in, of_files_for};
use crate::drop::{self, bring, effect};
use crate::execute::open_file;
use crate::folder::list_of;
use crate::items::{content, element};
use crate::object::{interface, method};
use crate::operation::{self, Operation, numbered_name, within};
use crate::owned::{Owned, ask, id_bytes};
use crate::text::*;
use crate::{S_OK, bin, paths, sheet};
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

pub const OPEN: u32 = 1;
const CUT: u32 = 2;
const COPY: u32 = 3;
const PASTE: u32 = 4;
const DELETE: u32 = 5;
pub const RENAME: u32 = 6;
const REFRESH: u32 = 7;
const NEW_FOLDER: u32 = 8;
const NEW_TEXT: u32 = 9;
const SELECT_ALL: u32 = 10;
const PARENT: u32 = 11;
const HIDDEN: u32 = 12;
const ASCENDING: u32 = 13;
const DESCENDING: u32 = 14;
const EMPTY_BIN: u32 = 15;
const PROPERTIES: u32 = 16;
/// Con el modo sumado.
const VIEW: u32 = 0x20;
/// Con la columna sumada.
const SORT: u32 = 0x30;
/// Con la columna de los grupos sumada, y detrás, quitarlos y su orden.
const GROUP: u32 = 0x40;
const NO_GROUPS: u32 = 0x4D;
const GROUPS_UP: u32 = 0x4E;
const GROUPS_DOWN: u32 = 0x4F;
/// Cuántos números usan los menús de aquí.
pub const COUNT: u32 = 0x50;
/// Desde aquí, los del menú de la carpeta.
const FOREIGN: u32 = 0x100;

/// Lo que hace una tecla, con las que haya pulsadas.
pub fn of_key(key: u16) -> Option<u32> {
    const CONTROL: i32 = 0x11;
    const ALT: i32 = 0x12;
    // SAFETY: no tiene requisitos.
    let is_down = |key: i32| unsafe { GetKeyState(key) } < 0;
    Some(match (key, is_down(CONTROL), is_down(ALT)) {
        (0x71, false, false) => RENAME,
        (0x74, false, false) => REFRESH,
        (0x2E, false, false) => DELETE,
        (0x08, false, false) | (0x26, false, true) => PARENT,
        (0x41, true, false) => SELECT_ALL,
        (0x43 | 0x2D, true, false) => COPY,
        (0x56, true, false) => PASTE,
        (0x58, true, false) => CUT,
        _ => return None,
    })
}

pub unsafe fn run(this: &State, command: u32) {
    unsafe {
        let _alive = Owned::new(this.this());
        match command {
            OPEN => open(this),
            CUT | COPY => take(this, command == CUT),
            PASTE => paste(this),
            DELETE => delete(this),
            RENAME => {
                if let Some(row) = this.next(-1, state::FOCUSED | state::SELECTED) {
                    this.choose(row, choice::EDIT | choice::ONLY | choice::SHOW);
                }
            }
            REFRESH => _ = reload(this),
            NEW_FOLDER | NEW_TEXT => create(this, command == NEW_FOLDER),
            SELECT_ALL => this.set_state(-1, state::SELECTED, state::SELECTED),
            PARENT => _ = browse(this, &[], true),
            HIDDEN => {
                this.shows_hidden.set(!this.shows_hidden.get());
                reload(this);
            }
            ASCENDING | DESCENDING => sort(this, this.column.get(), command == DESCENDING),
            PROPERTIES => {
                let files = match chosen_files(this) {
                    files if files.is_empty() => own_path(this).into_iter().collect(),
                    files => files,
                };
                if !files.is_empty() {
                    sheet::properties_of(this.window.get(), &files);
                }
            }
            EMPTY_BIN => {
                bin::empty(this.window.get(), &bin::list(None), true);
                reload(this);
            }
            command if (VIEW..SORT).contains(&command) => _ = set_mode(this, command - VIEW),
            NO_GROUPS => groups::set(this, None, this.groups_descending.get()),
            GROUPS_UP | GROUPS_DOWN => groups::set(this, this.group.get(), command == GROUPS_DOWN),
            command if (GROUP..NO_GROUPS).contains(&command) => {
                let column = (command - GROUP) as usize;
                groups::set(this, Some(column), this.groups_descending.get());
            }
            command if (SORT..GROUP).contains(&command) => {
                sort(this, (command - SORT) as usize, this.descending.get());
            }
            _ => _ = MessageBeep(0),
        }
    }
}

/// Las órdenes que tienen nombre para los programas.
pub fn of_verb(verb: &[u8]) -> Option<u32> {
    let known: [(&[u8], u32); 10] = [
        (b"properties", PROPERTIES),
        (b"open", OPEN),
        (b"cut", CUT),
        (b"copy", COPY),
        (b"paste", PASTE),
        (b"delete", DELETE),
        (b"rename", RENAME),
        (b"refresh", REFRESH),
        (b"NewFolder", NEW_FOLDER),
        (b"selectall", SELECT_ALL),
    ];
    let found = known
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(verb));
    found.map(|&(_, command)| command)
}

/// Pide al programa que cambie de carpeta. Falso si no quiere o no sabe.
unsafe fn browse(this: &State, id: &[u8], parent: bool) -> bool {
    type Browse = unsafe extern "system" fn(u64, *const u8, u32) -> i32;
    const SAME_WINDOW: u32 = 1;
    const RELATIVE: u32 = 0x1000;
    const PARENT: u32 = 0x2000;
    let host = this.host();
    if host.0 == 0 {
        return false;
    }
    unsafe {
        let browse = method::<Browse>(host.0, 11);
        // Lo que se ha buscado puede ser de cualquier carpeta.
        let (id, how) = match crate::results::inside(this.folder.0, id) {
            Some(list) => (entries::whole(list), SAME_WINDOW),
            None => (entries::whole(id), SAME_WINDOW | RELATIVE),
        };
        match parent {
            true => browse(host.0, ptr::null(), SAME_WINDOW | PARENT) >= 0,
            false => browse(host.0, id.as_ptr(), how) >= 0,
        }
    }
}

/// Abre lo elegido. Un cuadro de abrir y guardar puede querer hacerlo él.
unsafe fn open(this: &State) {
    type Default = unsafe extern "system" fn(u64, u64) -> i32;
    let common = this.common.borrow().clone();
    unsafe {
        if let Some(common) = common
            && method::<Default>(common.0, 3)(common.0, this.this()) == S_OK
        {
            return;
        }
        let entries = this.entries();
        let rows = this.selected();
        let chosen: Vec<&Entry> = rows.iter().filter_map(|&row| entries.get(row)).collect();
        if let [one] = chosen[..]
            && one.is_folder
        {
            browse(this, &one.id, false);
            return;
        }
        let ids: Vec<_> = chosen
            .iter()
            .filter(|one| !one.is_folder)
            .map(|one| one.id.clone())
            .collect();
        let files = chosen.iter().filter(|one| !one.is_folder);
        if files.clone().any(|one| one.path.is_none()) {
            // Lo de un programa lo abre su menú.
            run_default(this, &ids);
            return;
        }
        for path in files.filter_map(|one| one.path.as_ref()) {
            if let Err(error) = open_file(this.window.get(), "open", path) {
                Operation::new(this.window.get(), 0).show_error(error);
            }
        }
    }
}

// --- El menú de la carpeta ---

type Fill = unsafe extern "system" fn(u64, u64, u32, u32, u32, u32) -> i32;
const MENU: u128 = interface(0x214E4);
const MENU_2: u128 = interface(0x214F4);

unsafe fn foreign_menu(this: &State, ids: &[Vec<u8>]) -> Option<Owned> {
    let mut menu = 0;
    let id = id_bytes(MENU);
    unsafe {
        let window = this.window.get();
        entries::object(this.folder.0, window, ids, id.as_ptr(), &mut menu);
    }
    (menu != 0).then_some(Owned(menu))
}

/// `CMINVOKECOMMANDINFO`.
#[repr(C)]
struct Invoked {
    size: u32,
    mask: u32,
    owner: u64,
    verb: u64,
    arguments: u64,
    folder: u64,
    show: i32,
    key: u32,
    icon: u64,
}

unsafe fn invoke(this: &State, menu: u64, command: u32) {
    type Run = unsafe extern "system" fn(u64, *const Invoked) -> i32;
    const NORMAL: i32 = 1;
    const CANCELLED: u32 = 0x8007_0000 | operation::CANCELLED;
    let asked = Invoked {
        size: size_of::<Invoked>() as u32,
        mask: 0,
        owner: this.window.get(),
        verb: command as u64,
        arguments: 0,
        folder: 0,
        show: NORMAL,
        key: 0,
        icon: 0,
    };
    unsafe {
        let status = method::<Run>(menu, 4)(menu, &asked);
        if status < 0 && status as u32 != CANCELLED {
            Operation::new(this.window.get(), 0).show_error(status as u32 & 0xFFFF);
        }
    }
}

unsafe fn run_default(this: &State, ids: &[Vec<u8>]) {
    const ONLY_DEFAULT: u32 = 1;
    unsafe {
        let Some(menu) = foreign_menu(this, ids) else {
            return;
        };
        let popup = CreatePopupMenu();
        let count = method::<Fill>(menu.0, 3)(menu.0, popup, 0, 0, FOREIGN, ONLY_DEFAULT);
        DestroyMenu(popup);
        if count > 0 {
            invoke(this, menu.0, 0);
        }
    }
}

// --- Los menús ---

const GRAYED: u32 = 1;
const CHECKED: u32 = 8;
const POPUP: u32 = 0x10;
const LINE: u32 = 0x800;

/// Una línea al final, si no la hay ya.
fn add(menu: u64, flags: u32, id: u64, text: &str) {
    let text = terminated(&wide(text));
    // SAFETY: el texto acaba en nulo.
    unsafe { AppendMenuW(menu, flags, id, text.as_ptr()) };
}

fn check(is_on: bool) -> u32 {
    if is_on { CHECKED } else { 0 }
}

fn gray(is_off: bool) -> u32 {
    if is_off { GRAYED } else { 0 }
}

unsafe fn can_paste() -> bool {
    let mut data = 0;
    unsafe {
        if OleGetClipboard(&mut data) < 0 || data == 0 {
            return false;
        }
        !files_in(Owned(data).0).is_empty()
    }
}

/// Mete el menú de la carpeta entera a partir de un sitio. Devuelve cuántos números gasta.
pub unsafe fn fill_background(this: &State, menu: u64, at: u32, first: u32) -> u32 {
    const BY_POSITION: u32 = 0x400;
    let is_on_disk = own_path(this).is_some();
    let number = |command: u32| (first + command) as u64;
    unsafe {
        let views = CreatePopupMenu();
        let known = [
            (mode::THUMBNAILS, "Iconos &grandes"),
            (mode::ICONS, "&Iconos medianos"),
            (mode::SMALL_ICONS, "Iconos &pequeños"),
            (mode::LIST, "&Lista"),
            (mode::DETAILS, "&Detalles"),
            (mode::TILES, "&Mosaicos"),
        ];
        for (mode, text) in known {
            let is_on = this.mode.get() == mode;
            add(views, check(is_on), number(VIEW + mode), text);
        }
        add(views, LINE, 0, "");
        let hidden = check(this.shows_hidden.get());
        add(views, hidden, number(HIDDEN), "Elementos &ocultos");

        let orders = CreatePopupMenu();
        let packs = CreatePopupMenu();
        for column in 0..(NO_GROUPS - GROUP) as usize {
            let Some((text, ..)) = entries::details(this.folder.0, None, column) else {
                break;
            };
            let is_on = check(this.column.get() == column);
            let text = String::from_utf16_lossy(&text);
            add(orders, is_on, number(SORT + column as u32), &text);
            let is_on = check(this.group.get() == Some(column));
            add(packs, is_on, number(GROUP + column as u32), &text);
        }
        let has_groups = this.group.get().is_some();
        add(packs, check(!has_groups), number(NO_GROUPS), "(&Ninguno)");
        add(packs, LINE, 0, "");
        let (is_down, off) = (this.groups_descending.get(), gray(!has_groups));
        add(
            packs,
            off | check(!is_down),
            number(GROUPS_UP),
            "&Ascendente",
        );
        add(
            packs,
            off | check(is_down),
            number(GROUPS_DOWN),
            "D&escendente",
        );
        add(orders, LINE, 0, "");
        let is_down = this.descending.get();
        add(orders, check(!is_down), number(ASCENDING), "&Ascendente");
        add(orders, check(is_down), number(DESCENDING), "D&escendente");

        let kinds = CreatePopupMenu();
        add(kinds, 0, number(NEW_FOLDER), "&Carpeta");
        add(kinds, 0, number(NEW_TEXT), "&Documento de texto");

        let paste = gray(!is_on_disk || !can_paste());
        let lines = [
            (POPUP, views, "&Ver"),
            (POPUP, orders, "&Ordenar por"),
            (POPUP, packs, "A&grupar por"),
            (0, number(REFRESH), "Ac&tualizar\tF5"),
            (LINE, 0, ""),
            (paste, number(PASTE), "&Pegar\tCtrl+V"),
            (LINE, 0, ""),
            match is_bin(this) {
                true => {
                    let nothing = gray(this.entries().is_empty());
                    (nothing, number(EMPTY_BIN), "&Vaciar papelera de reciclaje")
                }
                false => (POPUP | gray(!is_on_disk), kinds, "&Nuevo"),
            },
        ];
        for (index, (flags, id, text)) in lines.into_iter().enumerate() {
            let text = terminated(&wide(text));
            let flags = flags | BY_POSITION;
            InsertMenuW(
                menu,
                at.saturating_add(index as u32),
                flags,
                id,
                text.as_ptr(),
            );
        }
    }
    COUNT
}

/// El menú de lo elegido: primero lo que diga la carpeta y luego lo de aquí.
unsafe fn fill_items(this: &State, menu: u64, foreign: Option<&Owned>, ids: &[Vec<u8>]) {
    const RENAMES: u32 = 0x10;
    const LAST: u32 = 0x7FFF;
    unsafe {
        let entries = this.entries();
        let is_folder = this
            .selected()
            .iter()
            .any(|&row| entries.get(row).is_some_and(|entry| entry.is_folder));
        if is_folder {
            add(menu, gray(ids.len() > 1), OPEN as u64, "&Abrir");
            SetMenuDefaultItem(menu, 0, 1);
        }
        if let Some(foreign) = foreign {
            let at = GetMenuItemCount(menu) as u32;
            let flags = if is_folder { 0 } else { RENAMES };
            method::<Fill>(foreign.0, 3)(foreign.0, menu, at, FOREIGN, LAST, flags);
        }
        if GetMenuItemCount(menu) > 0 {
            add(menu, LINE, 0, "");
        }
        let all = |wanted: u32| {
            let folder = this.folder.0;
            ids.iter().all(|id| attributes(folder, id, wanted) != 0)
        };
        const CAN_COPY: u32 = 1;
        const CAN_MOVE: u32 = 2;
        const CAN_DELETE: u32 = 0x20;
        let on_disk = ids.iter().all(|id| entries::is_file(this.folder.0, id));
        let (copies, moves) = (on_disk && all(CAN_COPY), on_disk && all(CAN_MOVE));
        add(menu, gray(!moves), CUT as u64, "Cor&tar\tCtrl+X");
        add(menu, gray(!copies), COPY as u64, "&Copiar\tCtrl+C");
        add(menu, LINE, 0, "");
        let deletes = on_disk && all(CAN_DELETE);
        add(menu, gray(!deletes), DELETE as u64, "&Eliminar\tSupr");
        let renames = ids.len() == 1 && all(CAN_RENAME);
        add(menu, gray(!renames), RENAME as u64, "Cambiar &nombre\tF2");
        if on_disk {
            add(menu, LINE, 0, "");
            add(menu, 0, PROPERTIES as u64, "P&ropiedades");
        }
    }
}

/// El menú del botón derecho o de su tecla.
pub unsafe fn context_menu(this: &State, at: u32) {
    const FROM_KEYBOARD: u32 = u32::MAX;
    const RETURN_COMMAND: u32 = 0x100;
    const RIGHT_BUTTON: u32 = 2;
    const NO_MENU: u32 = 0x8000;
    unsafe {
        if this.flags.get() & NO_MENU != 0 {
            return;
        }
        let _alive = Owned::new(this.this());
        let ids = this.selected_ids();
        let mut place = Point {
            x: at as i16 as i32,
            y: (at >> 16) as i16 as i32,
        };
        if at == FROM_KEYBOARD {
            place = match this.next(-1, state::SELECTED) {
                Some(row) => {
                    // Con un uno delante, solo el icono.
                    let mut area = Rect {
                        left: 1,
                        ..Rect::default()
                    };
                    this.send(list::RECT, row as u64, &raw mut area as u64);
                    Point {
                        x: (area.left + area.right) / 2,
                        y: (area.top + area.bottom) / 2,
                    }
                }
                None => Point::default(),
            };
            ClientToScreen(this.control.get(), &mut place);
        }
        let menu = CreatePopupMenu();
        let foreign = match ids.is_empty() {
            true => {
                fill_background(this, menu, 0, 0);
                None
            }
            false => {
                let foreign = foreign_menu(this, &ids);
                fill_items(this, menu, foreign.as_ref(), &ids);
                foreign
            }
        };
        let messages = foreign.as_ref().and_then(|menu| ask(menu.0, MENU_2));
        this.menu.set(messages.as_ref().map_or(0, |menu| menu.0));
        let flags = RETURN_COMMAND | RIGHT_BUTTON;
        let window = this.window.get();
        let chosen = TrackPopupMenu(menu, flags, place.x, place.y, 0, window, 0) as u32;
        this.menu.set(0);
        DestroyMenu(menu);
        match (chosen, foreign) {
            (0, _) => {}
            (FOREIGN.., Some(foreign)) => invoke(this, foreign.0, chosen - FOREIGN),
            (chosen, _) => run(this, chosen),
        }
    }
}

// --- Los archivos ---

/// Si se ve la papelera.
pub fn is_bin(this: &State) -> bool {
    // SAFETY: la carpeta es la de la vista.
    let list = unsafe { list_of(this.folder.0) };
    list.is_some_and(|list| list == bin::ELEMENT)
}

/// La carpeta que se ve, si está en el disco.
pub fn own_path(this: &State) -> Option<Vec<u16>> {
    // SAFETY: la carpeta es la de la vista.
    let path = unsafe { entries::name(this.folder.0, &[], entries::form::PATH) }?;
    let is_on_disk = matches!(path[..], [_, COLON, ..] | [BACKSLASH, BACKSLASH, ..]);
    is_on_disk.then_some(path)
}

/// Las rutas de lo elegido, si todo está en el disco.
unsafe fn chosen_files(this: &State) -> Vec<Vec<u16>> {
    let entries = this.entries();
    let rows = this.selected();
    let paths = rows.iter().map(|&row| entries.get(row)?.path.clone());
    paths.collect::<Option<Vec<_>>>().unwrap_or_default()
}

/// Lo elegido, para el portapapeles o para arrastrarlo. Lo de un programa lo da él.
unsafe fn data_of(this: &State, wanted: u32) -> Option<Owned> {
    unsafe {
        let files = chosen_files(this);
        if !files.is_empty() {
            return Some(Owned(of_files_for(&files, wanted)));
        }
        let (ids, id) = (this.selected_ids(), id_bytes(DATA_OBJECT));
        let mut data = 0;
        entries::object(
            this.folder.0,
            this.window.get(),
            &ids,
            id.as_ptr(),
            &mut data,
        );
        (data != 0).then_some(Owned(data))
    }
}

unsafe fn take(this: &State, cuts: bool) {
    let wanted = if cuts { effect::MOVE } else { effect::COPY };
    unsafe {
        let done = match data_of(this, wanted) {
            Some(data) => OleSetClipboard(data.0) >= 0,
            None => false,
        };
        if !done {
            MessageBeep(0);
            return;
        }
        let ids = if cuts {
            this.selected_ids()
        } else {
            Vec::new()
        };
        *this.cut.borrow_mut() = ids;
        InvalidateRect(this.control.get(), ptr::null(), 0);
    }
}

unsafe fn paste(this: &State) {
    unsafe {
        let mut data = 0;
        let Some(folder) = own_path(this) else {
            return;
        };
        if OleGetClipboard(&mut data) < 0 || data == 0 {
            return;
        }
        let data = Owned(data);
        let files = files_in(data.0);
        if files.is_empty() {
            MessageBeep(0);
            return;
        }
        let moves = number_in(data.0).is_some_and(|wanted| wanted & effect::MOVE != 0);
        drop(data);
        if bring(this.window.get(), &files, &folder, moves) && moves {
            // Ya no están donde dice.
            OleSetClipboard(0);
        }
        this.cut.borrow_mut().clear();
        show_brought(this, &files);
    }
}

/// Enseña y elige lo que se acaba de traer a la carpeta.
pub unsafe fn show_brought(this: &State, files: &[Vec<u16>]) {
    let before = this.entries();
    unsafe { reload(this) };
    let entries = this.entries();
    // Las copias en la misma carpeta llevan otro nombre: son lo que antes no estaba.
    let is_new = |row: &usize| before.iter().all(|old| old.id != entries[*row].id);
    let mut rows: Vec<_> = (0..entries.len()).filter(is_new).collect();
    if rows.is_empty() {
        let names = files.iter().map(|file| &file[paths::name_start(file)..]);
        rows.extend(names.filter_map(|name| this.position(&element(name))));
    }
    if rows.is_empty() {
        return;
    }
    this.set_state(-1, 0, state::SELECTED);
    for &row in &rows {
        this.choose(row, choice::SELECT);
    }
    this.choose(rows[0], choice::SELECT | choice::FOCUS | choice::SHOW);
}

unsafe fn delete(this: &State) {
    const SHIFT: i32 = 0x10;
    unsafe {
        let files = chosen_files(this);
        if files.is_empty() {
            return;
        }
        // Con Mayúsculas se borra del todo.
        let undoes = match GetKeyState(SHIFT) {
            ..0 => 0,
            _ => Operation::ALLOW_UNDO as u32,
        };
        let mut operation = Operation::new(this.window.get(), undoes);
        if let Err(error) = operation.delete(&files) {
            operation.show_error(error);
        }
        reload(this);
    }
}

unsafe fn create(this: &State, is_folder: bool) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CloseHandle(handle: u64) -> i32;
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: u64,
            creation: u32,
            flags: u32,
            template: u64,
        ) -> u64;
    }
    const WRITE: u32 = 0x4000_0000;
    const ONLY_NEW: u32 = 1;
    let Some(folder) = own_path(this) else {
        return;
    };
    let name = match is_folder {
        true => "Nueva carpeta",
        false => "Nuevo documento de texto.txt",
    };
    let mut path = within(&folder, &wide(name));
    if operation::attributes(&path).is_some() {
        path = numbered_name(&path);
    }
    let result = match is_folder {
        true => operation::create_folder(&path),
        false => unsafe {
            match CreateFileW(terminated(&path).as_ptr(), WRITE, 0, 0, ONLY_NEW, 0, 0) {
                u64::MAX => Err(operation::last_error()),
                file => {
                    CloseHandle(file);
                    Ok(())
                }
            }
        },
    };
    if let Err(error) = result {
        Operation::new(this.window.get(), 0).show_error(error);
        return;
    }
    unsafe { reload(this) };
    if let Some(row) = this.position(&element(&path[paths::name_start(&path)..])) {
        let how = choice::EDIT | choice::ONLY | choice::FOCUS | choice::SHOW;
        this.choose(row, how);
    }
}

/// Va a escribirse un nombre. Falso si no se puede cambiar.
pub unsafe fn begin_edit(this: &State, row: &Row) -> bool {
    const SET_SELECTION: u32 = 0xB1;
    const SET_TEXT: u32 = 0xC;
    let entries = this.entries();
    let Some(entry) = entries.get(row.row as usize) else {
        return false;
    };
    unsafe {
        if attributes(this.folder.0, &entry.id, CAN_RENAME) == 0 {
            return false;
        }
        let edit = this.send(list::EDIT_CONTROL, 0, 0);
        let name = entries::name(this.folder.0, &entry.id, entries::form::EDITED);
        let name = name.unwrap_or_else(|| entry.name.clone());
        if name != entry.name {
            SendMessageW(edit, SET_TEXT, 0, terminated(&name).as_ptr() as u64);
        }
        // De un archivo se marca todo menos la extensión.
        let end = match paths::extension_start(&name) {
            0 => name.len(),
            _ if entry.is_folder => name.len(),
            end => end,
        };
        SendMessageW(edit, SET_SELECTION, 0, end as u64);
    }
    true
}

pub unsafe fn rename(this: &State, row: usize, new: &[u16]) {
    let entries = this.entries();
    let Some(entry) = entries.get(row).filter(|entry| entry.name != new) else {
        return;
    };
    if new.is_empty() {
        return;
    }
    unsafe {
        match entries::rename(this.folder.0, this.window.get(), &entry.id, new) {
            Ok(id) => {
                reload(this);
                // Una carpeta de un programa puede no decir la lista nueva.
                if let Some(row) = this.position(content(entries::whole(&id).as_ptr())) {
                    let how = choice::SELECT | choice::ONLY | choice::FOCUS | choice::SHOW;
                    this.choose(row, how);
                }
            }
            Err(status) => {
                Operation::new(this.window.get(), 0).show_error(status as u32 & 0xFFFF);
            }
        }
    }
}

/// Lleva lo elegido con el ratón, hasta que se suelta.
pub unsafe fn drag(this: &State) {
    #[link(name = "combase")]
    unsafe extern "system" {
        fn DoDragDrop(data: u64, source: u64, allowed: u32, effect: *mut u32) -> i32;
    }
    unsafe {
        if let Some(data) = data_of(this, effect::COPY | effect::MOVE) {
            let mut done = 0;
            // Si el que lo recibe mueve los archivos, los quita él: aquí no se borra nada.
            DoDragDrop(
                data.0,
                drop::source(),
                effect::COPY | effect::MOVE,
                &mut done,
            );
        }
        reload(this);
    }
}
