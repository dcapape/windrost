//! The other faces of a view: `IFolderView2`, with which a program controls it; the place where
//! something is dropped (`IDropTarget`) and the folder's menu (`IContextMenu`).

use super::commands::is_bin;
use super::commands::{fill_background, own_path, run, show_brought};
use super::native::*;
use super::{State, View, choice, entries, item_object, mode, option, reload, set_mode, sort};
use crate::class::done;
use crate::data::files_in;
use crate::drop::{effect, effect_of, finish};
use crate::folder::{Property, column_of, list_of, property_of};
use crate::item::{SHCreateShellItemArrayFromIDLists, from_list, hand_over};
use crate::items::{content, give};
use crate::object::{Table, method};
use crate::owned::{Part, part_query};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use alloc::vec::Vec;

unsafe fn view<'a>(this: u64) -> &'a State {
    unsafe { &View::at(Part::at(this).data.0).data }
}

/// The absolute list of something in the folder, if it can be known.
unsafe fn absolute(this: &State, id: &[u8]) -> Option<Vec<u8>> {
    unsafe {
        match crate::results::inside(this.folder.0, id) {
            Some(list) => Some(list.to_vec()),
            None => Some([&list_of(this.folder.0)?[..], id].concat()),
        }
    }
}

/// Several things in the folder, as `IShellItemArray`.
pub unsafe fn items(this: &State, ids: &[Vec<u8>], id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        let lists = ids
            .iter()
            .map(|id| Some(entries::whole(&absolute(this, id)?)));
        let Some(lists) = lists.collect::<Option<Vec<_>>>() else {
            return E_NOTIMPL;
        };
        let lists: Vec<_> = lists.iter().map(|list| list.as_ptr()).collect();
        let mut array = 0;
        let count = lists.len() as u32;
        match SHCreateShellItemArrayFromIDLists(count, lists.as_ptr(), &mut array) {
            S_OK => hand_over(array, id, target),
            status => status,
        }
    }
}

// --- `IFolderView` e `IFolderView2` ---

pub static FOLDER_VIEW_TABLE: Table<42> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    current_mode as *const (),
    set_current_mode as *const (),
    folder as *const (),
    item as *const (),
    item_count as *const (),
    all_items as *const (),
    marked as *const (),
    focused as *const (),
    item_position as *const (),
    spacing as *const (),
    spacing as *const (),
    is_arranged as *const (),
    select_row as *const (),
    select_several as *const (),
    set_group as *const (),
    group as *const (),
    refuse as *const (), // SetViewProperty
    refuse as *const (), // GetViewProperty
    refuse as *const (), // SetTileViewProperties
    refuse as *const (), // SetExtendedTileViewProperties
    done as *const (),   // SetText
    set_flags as *const (),
    flags as *const (),
    sort_count as *const (),
    set_sort as *const (),
    get_sort as *const (),
    item_as as *const (),
    visible as *const (),
    next_selected as *const (),
    selection as *const (),
    selection_state as *const (),
    run_verb as *const (),
    set_mode_and_size as *const (),
    mode_and_size as *const (),
    refuse as *const (), // SetGroupSubsetCount
    refuse as *const (), // GetGroupSubsetCount
    set_redraw as *const (),
    is_same_folder as *const (),
    begin_rename as *const (),
]);

extern "system" fn refuse(_: u64) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn current_mode(this: u64, target: *mut u32) -> i32 {
    unsafe { *target = view(this).mode.get() };
    S_OK
}

unsafe extern "system" fn set_current_mode(this: u64, mode: u32) -> i32 {
    unsafe { set_mode(view(this), mode) }
}

unsafe extern "system" fn folder(this: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    if id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let own = view(this);
        let folder = own.folder.0;
        let status = method::<Query>(folder, 0)(folder, id, target);
        match list_of(folder) {
            // Also as `IShellItem`.
            Some(list) if status < 0 => hand_over(from_list(&list), id, target),
            _ => status,
        }
    }
}

unsafe extern "system" fn item(this: u64, row: i32, target: *mut *mut u8) -> i32 {
    unsafe {
        *target = core::ptr::null_mut();
        match view(this).entries().get(row as usize) {
            Some(entry) => give(target, &entry.id),
            None => E_INVALIDARG,
        }
    }
}

/// What is being referred to (`SVGIO_*`).
const KIND: u32 = 0xF;
const SELECTION: u32 = 1;

unsafe extern "system" fn item_count(this: u64, which: u32, target: *mut i32) -> i32 {
    unsafe {
        let own = view(this);
        *target = match which & KIND {
            SELECTION => own.send(list::SELECTED_COUNT, 0, 0) as i32,
            _ => own.entries().len() as i32,
        };
    }
    S_OK
}

unsafe extern "system" fn all_items(this: u64, which: u32, id: *const u8, target: *mut u64) -> i32 {
    unsafe { item_object(Part::at(this).data.0, which, id, target) }
}

/// Stores the number of an item, or -1.
unsafe fn row(found: Option<usize>, target: *mut i32) -> i32 {
    unsafe { *target = found.map_or(-1, |row| row as i32) };
    if found.is_some() { S_OK } else { S_FALSE }
}

unsafe extern "system" fn marked(this: u64, target: *mut i32) -> i32 {
    unsafe {
        let found = view(this).send(list::MARK, 0, 0) as i32;
        row(usize::try_from(found).ok(), target)
    }
}

unsafe extern "system" fn focused(this: u64, target: *mut i32) -> i32 {
    unsafe { row(view(this).next(-1, state::FOCUSED), target) }
}

unsafe extern "system" fn item_position(this: u64, id: *const u8, target: *mut Point) -> i32 {
    unsafe {
        let own = view(this);
        match own.position(content(id)) {
            Some(row) => {
                own.send(list::POSITION, row as u64, target as u64);
                S_OK
            }
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn spacing(this: u64, target: *mut Point) -> i32 {
    unsafe {
        let own = view(this);
        let is_small = matches!(
            own.mode.get(),
            mode::SMALL_ICONS | mode::LIST | mode::DETAILS
        );
        let packed = own.send(list::SPACING, is_small as u64, 0);
        if !target.is_null() {
            *target = Point {
                x: packed as u16 as i32,
                y: (packed >> 16) as u16 as i32,
            };
        }
    }
    S_OK
}

/// The list always puts them in their place.
extern "system" fn is_arranged(_: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn select_row(this: u64, row: i32, how: u32) -> i32 {
    unsafe {
        let own = view(this);
        match usize::try_from(row) {
            Ok(row) if row < own.entries().len() => {
                own.choose(row, how);
                S_OK
            }
            _ => E_INVALIDARG,
        }
    }
}

/// The positions do not change: each one is in its own.
unsafe extern "system" fn select_several(
    this: u64,
    count: u32,
    ids: *const *const u8,
    _places: *const Point,
    how: u32,
) -> i32 {
    if ids.is_null() && count > 0 {
        return E_INVALIDARG;
    }
    unsafe {
        let own = view(this);
        if how & choice::ONLY != 0 {
            own.set_state(-1, 0, state::SELECTED);
        }
        for at in 0..count as usize {
            if let Some(row) = own.position(content(*ids.add(at))) {
                own.choose(row, how & !choice::ONLY);
            }
        }
    }
    S_OK
}

/// Groups them by a property. Without any, removes the groups.
unsafe extern "system" fn set_group(this: u64, property: *const Property, ascending: i32) -> i32 {
    unsafe {
        let is_none = property.is_null() || *property.cast::<[u8; 20]>() == [0; 20];
        let column = match is_none {
            true => None,
            false => match column_of(&*property) {
                Some(column) => Some(column),
                None => return E_INVALIDARG,
            },
        };
        super::groups::set(view(this), column, ascending == 0);
    }
    S_OK
}

unsafe extern "system" fn group(this: u64, target: *mut Property, ascending: *mut i32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let own = view(this);
        let column = own.group.get();
        match column.and_then(|column| property_of(column, is_bin(own))) {
            Some(property) => target.write(property),
            None => target.cast::<[u8; 20]>().write_unaligned([0; 20]),
        }
        if !ascending.is_null() {
            *ascending = !own.groups_descending.get() as i32;
        }
    }
    S_OK
}

unsafe extern "system" fn set_flags(this: u64, mask: u32, flags: u32) -> i32 {
    let own = unsafe { view(this) };
    own.flags.set(own.flags.get() & !mask | flags & mask);
    S_OK
}

unsafe extern "system" fn flags(this: u64, target: *mut u32) -> i32 {
    unsafe { *target = view(this).flags.get() | option::AUTO_ARRANGE };
    S_OK
}

/// `SORTCOLUMN`.
#[repr(C)]
struct Sorted {
    property: Property,
    /// One, or minus one for reverse.
    direction: i32,
}

unsafe extern "system" fn sort_count(_: u64, target: *mut i32) -> i32 {
    unsafe { *target = 1 };
    S_OK
}

unsafe extern "system" fn set_sort(this: u64, columns: *const Sorted, count: i32) -> i32 {
    if columns.is_null() || count < 1 {
        return E_INVALIDARG;
    }
    unsafe {
        // Ties are broken by name, whatever is requested.
        let first = &*columns;
        match column_of(&first.property) {
            Some(column) => sort(view(this), column, first.direction < 0),
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

unsafe extern "system" fn get_sort(this: u64, target: *mut Sorted, count: i32) -> i32 {
    if target.is_null() || count < 1 {
        return E_INVALIDARG;
    }
    unsafe {
        let own = view(this);
        let Some(property) = property_of(own.column.get(), is_bin(own)) else {
            return E_FAIL;
        };
        let direction = if own.descending.get() { -1 } else { 1 };
        target.write(Sorted {
            property,
            direction,
        });
    }
    S_OK
}

/// One, as `IShellItem`.
unsafe extern "system" fn item_as(this: u64, row: i32, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let own = view(this);
        let entries = own.entries();
        let Some(entry) = entries.get(row as usize) else {
            return E_INVALIDARG;
        };
        match absolute(own, &entry.id) {
            Some(list) => hand_over(from_list(&list), id, target),
            None => E_NOTIMPL,
        }
    }
}

/// The next fully visible one, or the previous one.
unsafe extern "system" fn visible(this: u64, start: i32, before: i32, target: *mut i32) -> i32 {
    unsafe {
        let own = view(this);
        let mut whole = Rect::default();
        GetClientRect(own.control.get(), &mut whole);
        let is_seen = |row: &usize| {
            let mut area = Rect::default();
            own.send(list::RECT, *row as u64, &raw mut area as u64);
            area.top >= 0 && area.top < whole.bottom && area.left < whole.right
        };
        let count = own.entries().len();
        let start = start.max(-1);
        let found = match before {
            0 => ((start + 1) as usize..count).find(is_seen),
            _ => (0..count.min(start.max(0) as usize)).rev().find(is_seen),
        };
        row(found, target)
    }
}

unsafe extern "system" fn next_selected(this: u64, start: i32, target: *mut i32) -> i32 {
    unsafe { row(view(this).next(start, state::SELECTED), target) }
}

/// The selection. With nothing selected, the folder itself, if wanted.
unsafe extern "system" fn selection(this: u64, or_folder: i32, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let own = view(this);
        let ids = own.selected_ids();
        let mut array = 0;
        if !ids.is_empty() {
            let id = crate::owned::id_bytes(0xB63EA76D_1F85_456F_A19C_48159EFA858B);
            return items(own, &ids, id.as_ptr(), target);
        }
        let Some(list) = list_of(own.folder.0).filter(|_| or_folder != 0) else {
            return S_FALSE;
        };
        let list = entries::whole(&list);
        let status = SHCreateShellItemArrayFromIDLists(1, &list.as_ptr(), &mut array);
        *target = array;
        status
    }
}

unsafe extern "system" fn selection_state(this: u64, id: *const u8, target: *mut u32) -> i32 {
    unsafe {
        let own = view(this);
        let Some(row) = own.position(content(id)) else {
            return E_INVALIDARG;
        };
        let mask = (state::SELECTED | state::FOCUSED) as u64;
        let found = own.send(list::STATE, row as u64, mask) as u32;
        let mut result = 0;
        if found & state::SELECTED != 0 {
            result |= choice::SELECT;
        }
        if found & state::FOCUSED != 0 {
            result |= choice::FOCUS;
        }
        *target = result;
    }
    S_OK
}

/// Runs a command from its menu on the selection. If not told which one, opens it.
unsafe extern "system" fn run_verb(this: u64, verb: *const core::ffi::c_char) -> i32 {
    unsafe {
        let command = match verb.is_null() {
            true => Some(super::commands::OPEN),
            false => super::commands::of_verb(core::ffi::CStr::from_ptr(verb).to_bytes()),
        };
        match command {
            Some(command) => {
                run(view(this), command);
                S_OK
            }
            None => E_INVALIDARG,
        }
    }
}

unsafe extern "system" fn set_mode_and_size(this: u64, mode: u32, side: i32) -> i32 {
    unsafe {
        let own = view(this);
        if side > 0 {
            own.icon_side.set(side);
        }
        set_mode(own, mode)
    }
}

unsafe extern "system" fn mode_and_size(this: u64, mode: *mut u32, side: *mut i32) -> i32 {
    unsafe {
        let own = view(this);
        *mode = own.mode.get();
        *side = match own.mode.get() {
            mode::SMALL_ICONS | mode::LIST | mode::DETAILS => 16,
            mode::TILES | mode::CONTENT => 48,
            _ => own.icon_side.get(),
        };
    }
    S_OK
}

unsafe extern "system" fn set_redraw(this: u64, on: i32) -> i32 {
    const SET_REDRAW: u32 = 0xB;
    unsafe {
        let own = view(this);
        own.send(SET_REDRAW, on as u64, 0);
        if on != 0 {
            InvalidateRect(own.control.get(), core::ptr::null(), 1);
        }
    }
    S_OK
}

extern "system" fn is_same_folder(_: u64) -> i32 {
    S_FALSE
}

unsafe extern "system" fn begin_rename(this: u64) -> i32 {
    unsafe { run(view(this), super::commands::RENAME) };
    S_OK
}

// --- Soltar algo encima ---

pub static DROP_TABLE: Table<7> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    enter as *const (),
    over as *const (),
    leave as *const (),
    dropped as *const (),
]);

/// The folder under the mouse and its position in the list, or the one being shown.
unsafe fn folder_at(this: &State, at: u64) -> (Option<usize>, Option<Vec<u16>>) {
    /// `LVHITTESTINFO`.
    #[repr(C)]
    #[derive(Default)]
    struct Hit {
        at: Point,
        flags: u32,
        row: i32,
        rest: [i32; 2],
    }
    let mut hit = Hit {
        at: Point {
            x: at as i32,
            y: (at >> 32) as i32,
        },
        ..Hit::default()
    };
    unsafe { ScreenToClient(this.control.get(), &mut hit.at) };
    this.send(list::HIT_TEST, 0, &raw mut hit as u64);
    let entries = this.entries();
    let row = usize::try_from(hit.row).ok();
    let under = row.and_then(|row| entries.get(row).filter(|entry| entry.is_folder));
    match under {
        Some(entry) => (row, entry.path.clone()),
        None => (None, own_path(this)),
    }
}

/// Marks the folder it would be dropped into.
fn mark(this: &State, row: Option<usize>) {
    if this.next(-1, state::DROP_HERE) == row {
        return;
    }
    let was_quiet = this.is_quiet.replace(true);
    this.set_state(-1, 0, state::DROP_HERE);
    if let Some(row) = row {
        this.set_state(row as i32, state::DROP_HERE, state::DROP_HERE);
    }
    this.is_quiet.set(was_quiet);
}

unsafe extern "system" fn enter(this: u64, data: u64, keys: u32, at: u64, effect: *mut u32) -> i32 {
    if data == 0 || effect.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let files = files_in(data);
        *view(this).dragged.borrow_mut() = files;
        over(this, keys, at, effect)
    }
}

unsafe extern "system" fn over(this: u64, keys: u32, at: u64, effect: *mut u32) -> i32 {
    unsafe {
        let own = view(this);
        let (row, folder) = folder_at(own, at);
        *effect = match folder {
            Some(folder) => choose(&own.dragged.borrow(), &folder, keys, *effect),
            None => effect::NONE,
        };
        mark(own, row.filter(|_| *effect != effect::NONE));
    }
    S_OK
}

/// Moving something to where it already is does nothing.
fn choose(files: &[Vec<u16>], folder: &[u16], keys: u32, allowed: u32) -> u32 {
    let folder = folder.strip_suffix(&[BACKSLASH]).unwrap_or(folder);
    let is_here = |file: &Vec<u16>| same(crate::operation::split(file).0, folder);
    match effect_of(files, folder, keys, allowed) {
        effect::MOVE if files.iter().all(is_here) => effect::NONE,
        effect => effect,
    }
}

unsafe extern "system" fn leave(this: u64) -> i32 {
    unsafe {
        let own = view(this);
        own.dragged.borrow_mut().clear();
        mark(own, None);
    }
    S_OK
}

unsafe extern "system" fn dropped(
    this: u64,
    data: u64,
    keys: u32,
    at: u64,
    effect: *mut u32,
) -> i32 {
    if data == 0 || effect.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let own = view(this);
        let (row, folder) = folder_at(own, at);
        leave(this);
        let files = files_in(data);
        let allowed = core::mem::replace(&mut *effect, effect::NONE);
        if let Some(folder) = folder {
            let wanted = choose(&files, &folder, keys, allowed);
            *effect = finish(own.window.get(), &files, &folder, wanted);
            match (wanted, row) {
                (effect::NONE, _) => {}
                (_, None) => show_brought(own, &files),
                _ => _ = reload(own),
            }
        }
    }
    S_OK
}

// --- The folder's menu ---

pub static MENU_TABLE: Table<6> = Table([
    menu_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    menu_fill as *const (),
    menu_run as *const (),
    menu_describe as *const (),
]);

unsafe extern "system" fn menu_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    const MENU: u128 = crate::object::interface(0x214E4);
    unsafe { crate::object::query(this, id, target, &[MENU]) }
}

unsafe extern "system" fn menu_fill(
    this: u64,
    menu: u64,
    at: u32,
    first: u32,
    last: u32,
    flags: u32,
) -> i32 {
    const ONLY_DEFAULT: u32 = 1;
    if flags & ONLY_DEFAULT != 0 || last.saturating_sub(first) < super::commands::COUNT {
        return S_OK;
    }
    unsafe { fill_background(view(this), menu, at, first) as i32 }
}

unsafe extern "system" fn menu_run(this: u64, asked: *const u8) -> i32 {
    /// Where the command is in `CMINVOKECOMMANDINFO`.
    const VERB: usize = 16;
    if asked.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let verb = asked.add(VERB).cast::<u64>().read();
        let command = match verb {
            ..0x1_0000 => Some(verb as u32),
            verb => {
                let verb = core::ffi::CStr::from_ptr(verb as *const _).to_bytes();
                super::commands::of_verb(verb)
            }
        };
        match command.filter(|command| (1..super::commands::COUNT).contains(command)) {
            Some(command) => {
                run(view(this), command);
                S_OK
            }
            None => E_INVALIDARG,
        }
    }
}

extern "system" fn menu_describe(
    _: u64,
    _index: u64,
    _what: u32,
    _reserved: u64,
    _target: u64,
    _size: u32,
) -> i32 {
    E_NOTIMPL
}

// --- How it was the last time ---

/// What is saved in the place that the program gives.
const MARK: u32 = u32::from_le_bytes(*b"mios");

unsafe fn stream(this: &State, access: u32) -> Option<crate::owned::Owned> {
    type Stream = unsafe extern "system" fn(u64, u32, *mut u64) -> i32;
    let host = this.host();
    let mut stream = 0;
    unsafe {
        let status = method::<Stream>(host.0, 12)(host.0, access, &mut stream);
        (status == S_OK && stream != 0).then_some(crate::owned::Owned(stream))
    }
}

type Move = unsafe extern "system" fn(u64, *mut u32, u32, *mut u32) -> i32;

/// Which column it was sorted by. The rest is given by the program when creating the window.
pub unsafe fn load(this: &State) {
    const READ: u32 = 0;
    unsafe {
        let Some(stream) = stream(this, READ) else {
            return;
        };
        let (mut data, mut count) = ([0u32; 6], 0);
        let size = size_of_val(&data) as u32;
        method::<Move>(stream.0, 3)(stream.0, data.as_mut_ptr(), size, &mut count);
        // The group part may be missing.
        const LEAST: u32 = 16;
        if count >= LEAST && data[0] == MARK {
            this.column.set(data[1] as usize);
            this.descending.set(data[2] != 0);
            this.shows_hidden.set(data[3] != 0);
            this.group.set((data[4] as usize).checked_sub(1));
            this.groups_descending.set(data[5] != 0);
        }
    }
}

pub unsafe fn save(this: &State) -> i32 {
    const WRITE: u32 = 1;
    if this.window.get() == 0 {
        return E_FAIL;
    }
    unsafe {
        let Some(stream) = stream(this, WRITE) else {
            return S_FALSE;
        };
        let (column, descending) = (this.column.get(), this.descending.get());
        let hidden = this.shows_hidden.get();
        let group = this.group.get().map_or(0, |column| column as u32 + 1);
        let is_down = this.groups_descending.get();
        let mut data = [
            MARK,
            column as u32,
            descending as u32,
            hidden as u32,
            group,
            is_down as u32,
        ];
        let size = size_of_val(&data) as u32;
        let mut count = 0;
        method::<Move>(stream.0, 4)(stream.0, data.as_mut_ptr(), size, &mut count)
    }
}
