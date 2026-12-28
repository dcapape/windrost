//! The view of a folder (`IShellView`): a window with a list of what is in it, which a program puts
//! inside its own. The program acts as the browser (`IShellBrowser`): it is asked to change folder
//! and told what gets selected.

pub mod browser;
mod commands;
mod entries;
mod groups;
mod manager;
mod native;
mod parts;

use crate::class::done;
use crate::folder::list_of;
use crate::object::{Object, Table, guid, interface, method, release};
use crate::owned::{Owned, Part, ask};
use crate::system_images::{self, side};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_OUTOFMEMORY, S_FALSE, S_OK, columns};
use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::ptr;
use entries::Entry;
use native::*;

pub const VIEW: u128 = interface(0x214E3);
const FOLDER_VIEW: u128 = 0xCDE725B0_CCC9_4519_917E_325D72FAB4CE;
const FOLDER_VIEW_2: u128 = 0x1AF3A467_214F_4298_908E_06B03E0B39F9;
const COLUMNS: u128 = 0xD8EC27BB_3F3B_4042_B10A_4ACFD924D453;
const COMMON_BROWSER: u128 = interface(0x214F1);

/// How it is displayed (`FOLDERVIEWMODE`).
mod mode {
    pub const ICONS: u32 = 1;
    pub const SMALL_ICONS: u32 = 2;
    pub const LIST: u32 = 3;
    pub const DETAILS: u32 = 4;
    pub const THUMBNAILS: u32 = 5;
    pub const TILES: u32 = 6;
    pub const CONTENT: u32 = 8;
}

/// View options (`FOLDERFLAGS`).
mod option {
    pub const AUTO_ARRANGE: u32 = 1;
    pub const DESKTOP: u32 = 0x20;
    pub const SINGLE: u32 = 0x40;
    pub const NO_EDGE: u32 = 0x200;
    pub const ALIGN_LEFT: u32 = 0x800;
    pub const NO_HEADERS: u32 = 0x80_0000;
}

/// What is requested when selecting something (`SVSI_*`).
mod choice {
    pub const SELECT: u32 = 1;
    pub const EDIT: u32 = 3;
    pub const ONLY: u32 = 4;
    pub const SHOW: u32 = 8;
    pub const FOCUS: u32 = 0x10;
    pub const MARK: u32 = 0x40;
}

/// `FOLDERSETTINGS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Settings {
    mode: u32,
    flags: u32,
}

const CLASS: &str = "SHELLDLL_DefView";
const LIST_ID: u64 = 1;
/// The selection has changed: it is reported once it stops changing.
const SELECTION_CHANGED: u32 = wm::APP + 1;
/// Something has changed in the folder.
const FOLDER_CHANGED: u32 = wm::APP + 2;
const REFRESH_TIMER: u64 = 1;

pub struct State {
    folder: Owned,
    /// The function of the program that created the view. It is only stored.
    _callback: Owned,
    /// The program, or zero while there is no window.
    host: RefCell<Owned>,
    /// The same one, if it is an open or save box.
    common: RefCell<Option<Owned>>,
    window: Cell<u64>,
    control: Cell<u64>,
    mode: Cell<u32>,
    flags: Cell<u32>,
    icon_side: Cell<i32>,
    entries: RefCell<Rc<Vec<Entry>>>,
    column: Cell<usize>,
    descending: Cell<bool>,
    /// The column they are grouped by, and whether in reverse.
    group: Cell<Option<usize>>,
    groups_descending: Cell<bool>,
    /// The columns that are not shown, one per bit, and the width they had.
    hidden_columns: Cell<u32>,
    widths: Cell<[i32; COMPUTER_COLUMNS]>,
    shows_hidden: Cell<bool>,
    /// What has been cut, which is shown lighter.
    cut: RefCell<Vec<Vec<u8>>>,
    is_quiet: Cell<bool>,
    is_told: Cell<bool>,
    changes: Cell<u32>,
    /// What is being dragged over it.
    dragged: RefCell<Vec<Vec<u16>>>,
    /// Someone else's menu that is open, to give it its messages.
    menu: Cell<u64>,
}

pub type View = Object<State>;

static TABLE: Table<16> = Table([
    query as *const (),
    View::add_reference as *const (),
    View::release as *const (),
    window as *const (),
    done as *const (), // ContextSensitiveHelp
    key as *const (),
    done as *const (), // EnableModeless
    activate as *const (),
    refresh as *const (),
    create as *const (),
    destroy as *const (),
    settings as *const (),
    pages as *const (),
    save as *const (),
    select as *const (),
    item_object as *const (),
]);

/// A view of a folder, which may belong to the program.
pub unsafe fn new(folder: u64, callback: u64) -> u64 {
    let state = unsafe {
        State {
            folder: Owned::new(folder),
            _callback: Owned::new(callback),
            host: RefCell::new(Owned(0)),
            common: RefCell::new(None),
            window: Cell::new(0),
            control: Cell::new(0),
            mode: Cell::new(mode::ICONS),
            flags: Cell::new(0),
            icon_side: Cell::new(32),
            entries: RefCell::new(Rc::new(Vec::new())),
            column: Cell::new(columns::NAME),
            descending: Cell::new(false),
            group: Cell::new(None),
            groups_descending: Cell::new(false),
            hidden_columns: Cell::new(0),
            widths: Cell::new([0; COMPUTER_COLUMNS]),
            shows_hidden: Cell::new(false),
            cut: RefCell::new(Vec::new()),
            is_quiet: Cell::new(false),
            is_told: Cell::new(false),
            changes: Cell::new(0),
            dragged: RefCell::new(Vec::new()),
            menu: Cell::new(0),
        }
    };
    View::create(&TABLE, state)
}

unsafe fn state<'a>(this: u64) -> &'a State {
    &unsafe { View::at(this) }.data
}

unsafe extern "system" fn query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let part = match guid(id) {
            FOLDER_VIEW | FOLDER_VIEW_2 => {
                Part::create(&parts::FOLDER_VIEW_TABLE, Owned::new(this))
            }
            COLUMNS => Part::create(&manager::TABLE, Owned::new(this)),
            _ => return crate::object::query(this, id, target, &[VIEW, interface(0x114)]),
        };
        *target = part;
    }
    S_OK
}

// --- The list ---

impl State {
    fn send(&self, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: any pointers it carries are valid during the call.
        unsafe { SendMessageW(self.control.get(), message, w, l) }
    }

    fn entries(&self) -> Rc<Vec<Entry>> {
        self.entries.borrow().clone()
    }

    /// The next item with a state, or `None`.
    fn next(&self, from: i32, state: u32) -> Option<usize> {
        let found = self.send(list::NEXT, from as i64 as u64, state as u64) as i32;
        usize::try_from(found).ok()
    }

    fn selected(&self) -> Vec<usize> {
        let mut rows = Vec::new();
        let mut last = -1;
        while let Some(row) = self.next(last, state::SELECTED) {
            rows.push(row);
            last = row as i32;
        }
        rows
    }

    fn selected_ids(&self) -> Vec<Vec<u8>> {
        let entries = self.entries();
        let rows = self.selected().into_iter();
        rows.filter_map(|row| Some(entries.get(row)?.id.clone()))
            .collect()
    }

    fn set_state(&self, row: i32, new: u32, mask: u32) {
        let row_state = Row {
            state: new,
            state_mask: mask,
            ..Row::default()
        };
        self.send(
            list::SET_STATE,
            row as i64 as u64,
            &raw const row_state as u64,
        );
    }

    fn position(&self, id: &[u8]) -> Option<usize> {
        self.entries.borrow().iter().position(|one| one.id == id)
    }

    fn choose(&self, row: usize, how: u32) {
        let at = row as i32;
        if how & choice::ONLY != 0 {
            self.set_state(-1, 0, state::SELECTED);
        }
        let selected = if how & choice::SELECT != 0 {
            state::SELECTED
        } else {
            0
        };
        self.set_state(at, selected, state::SELECTED);
        if how & choice::FOCUS != 0 {
            self.set_state(at, state::FOCUSED, state::FOCUSED);
        }
        if how & choice::MARK != 0 {
            self.send(list::SET_MARK, 0, row as u64);
        }
        if how & choice::SHOW != 0 {
            self.send(list::SHOW, row as u64, 0);
        }
        if how & choice::EDIT == choice::EDIT {
            // SAFETY: no lleva punteros.
            unsafe { SetFocus(self.control.get()) };
            self.send(list::EDIT, row as u64, 0);
        }
    }

    fn is_editing(&self) -> bool {
        self.send(list::EDIT_CONTROL, 0, 0) != 0
    }
}

/// `LVCOLUMNW`.
#[repr(C)]
struct Column {
    mask: u32,
    format: i32,
    width: i32,
    text: u64,
    rest: [u32; 8],
}

const COMPUTER_COLUMNS: usize = 16;

/// The width of a column of that many characters.
fn pixels_of(letters: i32) -> i32 {
    /// The width of a character, more or less.
    const LETTER: i32 = 6;
    letters * LETTER + 12
}

unsafe fn default_width(this: &State, column: usize) -> i32 {
    let details = unsafe { entries::details(this.folder.0, None, column) };
    details.map_or(0, |(_, letters, _)| pixels_of(letters))
}

unsafe fn add_columns(this: &State) {
    const HAS_ALL: u32 = 7;
    let mut count = 0;
    while count < COMPUTER_COLUMNS {
        let Some((text, width, is_right)) =
            (unsafe { entries::details(this.folder.0, None, count) })
        else {
            break;
        };
        let text = terminated(&text);
        let column = Column {
            mask: HAS_ALL,
            format: is_right as i32,
            width: pixels_of(width),
            text: text.as_ptr() as u64,
            rest: [0; 8],
        };
        this.send(list::INSERT_COLUMN, count as u64, &raw const column as u64);
        count += 1;
    }
    // As in Explorer: the date after the name and the size at the end.
    const ON_DISK: [usize; 4] = [columns::NAME, columns::TIME, columns::KIND, columns::SIZE];
    const IN_BIN: [usize; 5] = [
        columns::NAME,
        columns::ORIGIN,
        columns::TIME,
        columns::SIZE,
        columns::KIND,
    ];
    let order: &[usize] = match count {
        4 => &ON_DISK,
        5 if commands::is_bin(this) => &IN_BIN,
        _ => &[],
    };
    if !order.is_empty() {
        let order: Vec<i32> = order.iter().map(|&column| column as i32).collect();

        this.send(list::SET_ORDER, order.len() as u64, order.as_ptr() as u64);
    }
}

/// Indicates which column it is sorted by.
unsafe fn show_order(this: &State) {
    /// `HDITEMW`.
    #[repr(C)]
    #[derive(Default)]
    struct Item {
        mask: u32,
        width: i32,
        text: u64,
        image: u64,
        size: i32,
        format: i32,
        rest: [u64; 5],
    }
    const FORMAT: u32 = 4;
    const STRING: i32 = 0x4000;
    const UP: i32 = 0x400;
    const DOWN: i32 = 0x200;
    let header = this.send(list::HEADER, 0, 0);
    if header == 0 {
        return;
    }
    for column in 0.. {
        let Some((.., is_right)) = (unsafe { entries::details(this.folder.0, None, column) })
        else {
            break;
        };
        let arrow = match (column == this.column.get(), this.descending.get()) {
            (false, _) => 0,
            (_, false) => UP,
            (_, true) => DOWN,
        };
        let item = Item {
            mask: FORMAT,
            format: STRING | arrow | is_right as i32,
            ..Item::default()
        };
        let item = &raw const item as u64;
        unsafe { SendMessageW(header, list::HEADER_SET, column as u64, item) };
        if column >= COMPUTER_COLUMNS {
            break;
        }
    }
}

/// Sets the appropriate icons and layout.
unsafe fn apply_mode(this: &State) {
    const SMALL: u64 = 1;
    let (view, side) = match this.mode.get() {
        mode::SMALL_ICONS => (2, 16),
        mode::LIST => (3, 16),
        mode::DETAILS => (1, 16),
        mode::TILES | mode::CONTENT => (4, 48),
        mode::THUMBNAILS => (0, this.icon_side.get().max(48)),
        _ => (0, this.icon_side.get()),
    };
    let large = match side {
        ..=32 => side::LARGE,
        33..=48 => side::EXTRA_LARGE,
        _ => side::JUMBO,
    };
    this.send(list::SET_IMAGES, 0, system_images::list(large));
    this.send(list::SET_IMAGES, SMALL, system_images::list(side::SMALL));
    this.send(list::SET_VIEW, view, 0);
}

unsafe fn set_mode(this: &State, new: u32) -> i32 {
    if !(mode::ICONS..=mode::CONTENT).contains(&new) {
        return E_INVALIDARG;
    }
    this.mode.set(new);
    if this.control.get() != 0 {
        unsafe { apply_mode(this) };
    }
    S_OK
}

/// Posts a message to a view.
pub unsafe fn post(window: u64, message: u32) {
    unsafe { PostMessageW(window, message, 0, 0) };
}

/// Reads the folder again, without losing the selection.
unsafe fn reload(this: &State) -> i32 {
    const NO_SCROLL: u64 = 2;
    if this.control.get() == 0 {
        return E_FAIL;
    }
    let (folder, window) = (this.folder.0, this.window.get());
    let hidden = this.shows_hidden.get();
    let (mut entries, status) = match unsafe { entries::list(folder, window, hidden) } {
        Ok(entries) => (entries, S_OK),
        Err(status) => (Vec::new(), status),
    };
    let (column, descending) = (this.column.get(), this.descending.get());
    unsafe { entries::sort(folder, &mut entries, column, descending) };
    entries.retain(|entry| this.is_included(entry));
    let groups = groups::arrange(this, &mut entries);

    let old = this.entries();
    let selected = this.selected_ids();
    let focused = this.next(-1, state::FOCUSED);
    let focused = focused.and_then(|row| Some(old.get(row)?.id.clone()));
    let was_quiet = this.is_quiet.replace(true);
    this.set_state(-1, 0, state::SELECTED | state::FOCUSED);
    let count = entries.len();
    *this.entries.borrow_mut() = Rc::new(entries);
    this.send(list::SET_COUNT, count as u64, NO_SCROLL);
    groups::show(this, &groups);
    for id in &selected {
        if let Some(row) = this.position(id) {
            this.set_state(row as i32, state::SELECTED, state::SELECTED);
        }
    }
    let focused = focused.and_then(|id| this.position(&id));
    if count > 0 {
        let row = focused.unwrap_or(0) as i32;
        this.set_state(row, state::FOCUSED, state::FOCUSED);
    }
    this.is_quiet.set(was_quiet);
    unsafe {
        InvalidateRect(this.control.get(), ptr::null(), 1);
        this.tell_status();
    }
    status
}

/// Sorts by a column.
unsafe fn sort(this: &State, column: usize, descending: bool) {
    this.column.set(column);
    this.descending.set(descending);
    unsafe {
        reload(this);
        show_order(this);
    }
    if let Some(row) = this.next(-1, state::FOCUSED) {
        this.send(list::SHOW, row as u64, 0);
    }
}

// --- The program ---

impl State {
    fn host(&self) -> Owned {
        self.host.borrow().clone()
    }

    /// An open or save box may not want something to be shown.
    fn is_included(&self, entry: &Entry) -> bool {
        type Include = unsafe extern "system" fn(u64, u64, *const u8) -> i32;
        let Some(common) = self.common.borrow().clone() else {
            return true;
        };
        let id = entries::whole(&entry.id);
        // SAFETY: the list ends in zeros.
        unsafe { method::<Include>(common.0, 5)(common.0, self.this(), id.as_ptr()) != S_FALSE }
    }

    fn this(&self) -> u64 {
        // SAFETY: every `State` is inside an object, in which they go last.
        let offset = core::mem::offset_of!(View, data);
        ptr::from_ref(self) as u64 - offset as u64
    }

    /// Tells the box that something has changed (`CDBOSC_*`).
    unsafe fn tell_state(&self, what: u32) {
        type Tell = unsafe extern "system" fn(u64, u64, u32) -> i32;
        let common = self.common.borrow().clone();
        if let Some(common) = common {
            unsafe { method::<Tell>(common.0, 4)(common.0, self.this(), what) };
        }
    }

    /// How many things there are or are selected, in the program's status bar.
    unsafe fn tell_status(&self) {
        type Say = unsafe extern "system" fn(u64, *const u16) -> i32;
        let host = self.host();
        if host.0 == 0 {
            return;
        }
        let text = match self.send(list::SELECTED_COUNT, 0, 0) {
            0 => match self.entries.borrow().len() {
                1 => wide("1 elemento"),
                count => wide(&alloc::format!("{count} elementos")),
            },
            1 => wide("1 elemento seleccionado"),
            count => wide(&alloc::format!("{count} elementos seleccionados")),
        };
        unsafe { method::<Say>(host.0, 8)(host.0, terminated(&text).as_ptr()) };
    }
}

// --- `IShellView` ---

unsafe extern "system" fn window(this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let window = unsafe { state(this) }.window.get();
    unsafe { *target = window };
    if window == 0 { E_FAIL } else { S_OK }
}

/// `MSG`, the part that is looked at.
#[repr(C)]
struct Message {
    window: u64,
    message: u32,
    key: u64,
}

/// The keys that belong to the view. While a name is being typed, none.
unsafe extern "system" fn key(this: u64, message: *const Message) -> i32 {
    unsafe {
        let this = state(this);
        let Some(message) = message.as_ref() else {
            return E_INVALIDARG;
        };
        let is_key = matches!(message.message, wm::KEY_DOWN | wm::SYSTEM_KEY_DOWN);
        if !is_key || this.control.get() == 0 || this.is_editing() {
            return S_FALSE;
        }
        let command = commands::of_key(message.key as u16);
        match command {
            Some(command) => {
                commands::run(this, command);
                S_OK
            }
            None => S_FALSE,
        }
    }
}

unsafe extern "system" fn activate(this: u64, how: u32) -> i32 {
    const NOT_ACTIVE: u32 = 0;
    const WITH_FOCUS: u32 = 2;
    type Active = unsafe extern "system" fn(u64, u64) -> i32;
    let state = unsafe { state(this) };
    if state.window.get() == 0 {
        return E_FAIL;
    }
    if how == NOT_ACTIVE {
        return S_OK;
    }
    unsafe {
        let host = state.host();
        if host.0 != 0 {
            method::<Active>(host.0, 16)(host.0, this);
        }
        if how == WITH_FOCUS {
            SetFocus(state.control.get());
        }
        state.tell_status();
    }
    S_OK
}

unsafe extern "system" fn refresh(this: u64) -> i32 {
    unsafe { reload(state(this)) }
}

fn register_class() {
    const ARROW: u64 = 32512;
    let name = terminated(&wide(CLASS));
    // SAFETY: the data lasts for the whole call. If it is already registered, it just fails.
    unsafe {
        let class = Class {
            size: size_of::<Class>() as u32,
            style: 8, // doble clic
            procedure: Some(procedure),
            cursor: LoadCursorW(0, ARROW),
            name: name.as_ptr() as u64,
            ..Class::default()
        };
        RegisterClassExW(&class);
        InitCommonControlsEx(&[8, 1]);
    }
}

unsafe extern "system" fn create(
    this: u64,
    _previous: u64,
    asked: *const Settings,
    host: u64,
    area: *const Rect,
    target: *mut u64,
) -> i32 {
    type Window = unsafe extern "system" fn(u64, *mut u64) -> i32;
    const STYLE: u32 = 0x4000_0000 | 0x1000_0000 | 0x400_0000 | 0x200_0000 | 0x1_0000;
    if host == 0 || area.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let own = state(this);
        if own.window.get() != 0 {
            return E_FAIL;
        }
        let mut parent = 0;
        let status = method::<Window>(host, 3)(host, &mut parent);
        if status < 0 {
            return status;
        }
        if let Some(asked) = asked.as_ref() {
            let known = (mode::ICONS..=mode::CONTENT).contains(&asked.mode);
            own.mode.set(if known { asked.mode } else { mode::DETAILS });
            own.flags.set(asked.flags);
        }
        *own.host.borrow_mut() = Owned::new(host);
        *own.common.borrow_mut() = ask(host, COMMON_BROWSER);
        parts::load(own);
        register_class();
        let (class, area) = (terminated(&wide(CLASS)), *area);
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            ptr::null(),
            STYLE,
            area.left,
            area.top,
            width,
            height,
            parent,
            0,
            0,
            this,
        );
        if window == 0 {
            forget_host(own);
            return E_OUTOFMEMORY;
        }
        fill(own);
        *target = window;
    }
    S_OK
}

unsafe fn forget_host(this: &State) {
    let host = this.host.replace(Owned(0));
    let common = this.common.take();
    drop((host, common));
}

/// The list, filling the whole interior.
unsafe fn fill(this: &State) {
    const LIST_STYLE: u32 = 0x4000_0000 | 0x1000_0000 | 0x1_0000;
    const SINGLE: u32 = 4;
    const SHOW_ALWAYS: u32 = 8;
    const SHARE_IMAGES: u32 = 0x40;
    const ARRANGE: u32 = 0x100;
    const EDIT_LABELS: u32 = 0x200;
    const ALIGN_LEFT: u32 = 0x800;
    const VIRTUAL: u32 = 0x1000;
    const NO_HEADERS: u32 = 0x4000;
    const EDGE: u32 = 0x200;
    // The full row is selected and it is drawn without flickering.
    const EXTENDED: u64 = 0x20 | 0x1_0000;
    let flags = this.flags.get();
    let mut style = LIST_STYLE | SHOW_ALWAYS | SHARE_IMAGES | EDIT_LABELS | VIRTUAL | ARRANGE;
    let pairs = [
        (option::SINGLE, SINGLE),
        (option::ALIGN_LEFT, ALIGN_LEFT),
        (option::NO_HEADERS, NO_HEADERS),
    ];
    for (asked, bits) in pairs {
        if flags & asked != 0 {
            style |= bits;
        }
    }
    let is_plain = flags & (option::NO_EDGE | option::DESKTOP) != 0;
    let extended = if is_plain { 0 } else { EDGE };
    unsafe {
        let window = this.window.get();
        let class = terminated(&wide("SysListView32"));
        let title = terminated(&wide("FolderView"));
        let mut area = Rect::default();
        GetClientRect(window, &mut area);
        let control = CreateWindowExW(
            extended,
            class.as_ptr(),
            title.as_ptr(),
            style,
            0,
            0,
            area.right,
            area.bottom,
            window,
            LIST_ID,
            0,
            0,
        );
        this.control.set(control);
        this.send(list::SET_EXTENDED, EXTENDED, EXTENDED);
        this.send(list::SET_CALLBACK, state::CUT as u64, 0);
        add_columns(this);
        apply_mode(this);
        reload(this);
        show_order(this);
        let target = Part::create(&parts::DROP_TABLE, Owned::new(this.this()));
        // Without `OleInitialize` it is not possible, and the view goes on without it.
        RegisterDragDrop(window, target);
        release(target);
        crate::results::watch(this.folder.0, window, FOLDER_CHANGED);
        if let Some(list) = list_of(this.folder.0) {
            this.changes.set(crate::changes::tell_window(
                window,
                &entries::whole(&list),
                FOLDER_CHANGED,
            ));
        }
    }
}

unsafe extern "system" fn destroy(this: u64) -> i32 {
    unsafe {
        let own = state(this);
        if own.window.get() == 0 {
            return E_FAIL;
        }
        DestroyWindow(own.window.get());
        forget_host(own);
    }
    S_OK
}

unsafe extern "system" fn settings(this: u64, target: *mut Settings) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let state = unsafe { state(this) };
    let settings = Settings {
        mode: state.mode.get(),
        flags: state.flags.get(),
    };
    unsafe { target.write(settings) };
    S_OK
}

/// There are no option pages to add.
extern "system" fn pages(_: u64, _reserved: u32, _add: u64, _data: u64) -> i32 {
    S_OK
}

unsafe extern "system" fn save(this: u64) -> i32 {
    unsafe { parts::save(state(this)) }
}

unsafe extern "system" fn select(this: u64, id: *const u8, how: u32) -> i32 {
    unsafe {
        let state = state(this);
        if state.control.get() == 0 {
            return E_FAIL;
        }
        let id = crate::items::content(id);
        if id.is_empty() {
            // If not told which one, nothing is left selected.
            state.set_state(-1, 0, state::SELECTED);
            return S_OK;
        }
        if state.position(id).is_none() {
            // It may have just been created.
            reload(state);
        }
        match state.position(id) {
            Some(row) => {
                state.choose(row, how);
                S_OK
            }
            None => E_INVALIDARG,
        }
    }
}

/// The selection or everything, as a menu, data or several things.
unsafe extern "system" fn item_object(
    this: u64,
    which: u32,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    const BACKGROUND: u32 = 0;
    const SELECTION: u32 = 1;
    const ALL: u32 = 2;
    const CHECKED: u32 = 3;
    const KIND: u32 = 0xF;
    const MENU: u128 = interface(0x214E4);
    const ITEMS: u128 = 0xB63EA76D_1F85_456F_A19C_48159EFA858B;
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let own = state(this);
        let ids = match which & KIND {
            BACKGROUND => {
                if guid(id) == MENU {
                    *target = Part::create(&parts::MENU_TABLE, Owned::new(this));
                    return S_OK;
                }
                type Get = unsafe extern "system" fn(u64, u64, *const u8, *mut u64) -> i32;
                let folder = own.folder.0;
                return method::<Get>(folder, 8)(folder, own.window.get(), id, target);
            }
            SELECTION | CHECKED => own.selected_ids(),
            ALL => own.entries().iter().map(|one| one.id.clone()).collect(),
            _ => return E_INVALIDARG,
        };
        match guid(id) {
            ITEMS => parts::items(own, &ids, id, target),
            _ => entries::object(own.folder.0, own.window.get(), &ids, id, target),
        }
    }
}

// --- The window ---

unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    const DATA: i32 = -21;
    unsafe {
        if message == wm::NC_CREATE {
            // The last argument of `CreateWindowEx` is the first field of the structure.
            let view = *(l as *const u64);
            View::add_reference(view);
            SetWindowLongPtrW(window, DATA, view);
            state(view).window.set(window);
        }
        let view = GetWindowLongPtrW(window, DATA);
        if view == 0 {
            return DefWindowProcW(window, message, w, l);
        }
        let this = state(view);
        match message {
            wm::NC_DESTROY => {
                RevokeDragDrop(window);
                crate::changes::forget(this.changes.replace(0));
                crate::results::watch(this.folder.0, 0, 0);
                this.window.set(0);
                this.control.set(0);
                *this.entries.borrow_mut() = Rc::new(Vec::new());
                SetWindowLongPtrW(window, DATA, 0);
                View::release(view);
            }
            wm::SIZE => {
                let (width, height) = (l as u16 as i32, (l >> 16) as u16 as i32);
                MoveWindow(this.control.get(), 0, 0, width, height, 1);
                return 0;
            }
            wm::SET_FOCUS => {
                SetFocus(this.control.get());
                return 0;
            }
            wm::ERASE => return 1,
            wm::NOTIFY if (*(l as *const Notice)).window == this.control.get() => {
                return notice(this, l);
            }
            wm::CONTEXT_MENU => {
                commands::context_menu(this, l as u32);
                return 0;
            }
            wm::OPEN_MENU | wm::DRAW_ITEM | wm::MEASURE_ITEM if this.menu.get() != 0 => {
                type Handle = unsafe extern "system" fn(u64, u32, u64, u64) -> i32;
                let menu = this.menu.get();
                method::<Handle>(menu, 6)(menu, message, w, l);
                return 0;
            }
            SELECTION_CHANGED => {
                const SELECTION: u32 = 2;
                this.is_told.set(false);
                let _alive = Owned::new(view);
                this.tell_status();
                this.tell_state(SELECTION);
                return 0;
            }
            FOLDER_CHANGED => {
                const SOON_MS: u32 = 150;
                SetTimer(window, REFRESH_TIMER, SOON_MS, 0);
                return 0;
            }
            wm::TIMER if w == REFRESH_TIMER => {
                // While a name is being typed, it waits.
                if !this.is_editing() && this.menu.get() == 0 {
                    KillTimer(window, REFRESH_TIMER);
                    reload(this);
                }
                return 0;
            }
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}

/// `NMLISTVIEW`, the part that is looked at.
#[repr(C)]
struct Listed {
    header: Notice,
    row: i32,
    column: i32,
    new: u32,
    old: u32,
    changed: u32,
}

unsafe fn notice(this: &State, l: u64) -> u64 {
    const SET_FOCUS: u32 = 0;
    const KILL_FOCUS: u32 = 1;
    unsafe {
        let _alive = Owned::new(this.this());
        let listed = &*(l as *const Listed);
        let body = l + size_of::<Notice>() as u64;
        match listed.header.code {
            told::GET_INFO => fill_row(this, &mut *(body as *mut Row)),
            told::CHANGED | told::RANGE_CHANGED => {
                if !this.is_quiet.get() && !this.is_told.replace(true) {
                    PostMessageW(this.window.get(), SELECTION_CHANGED, 0, 0);
                }
            }
            told::COLUMN => {
                let column = listed.column as usize;
                let again = column == this.column.get();
                sort(this, column, again && !this.descending.get());
            }
            told::DOUBLE_CLICK if listed.row >= 0 => commands::run(this, commands::OPEN),
            told::RETURN => commands::run(this, commands::OPEN),
            told::KEY => {
                let key = *(body as *const u16);
                if let Some(command) = commands::of_key(key) {
                    commands::run(this, command);
                }
            }
            told::DRAG | told::RIGHT_DRAG => commands::drag(this),
            told::FOCUS => {
                type Active = unsafe extern "system" fn(u64, u64) -> i32;
                let host = this.host();
                if host.0 != 0 {
                    method::<Active>(host.0, 16)(host.0, this.this());
                }
                this.tell_state(SET_FOCUS);
            }
            told::NO_FOCUS => this.tell_state(KILL_FOCUS),
            told::BEGIN_EDIT => return !commands::begin_edit(this, &*(body as *const Row)) as u64,
            told::END_EDIT => {
                let row = &*(body as *const Row);
                if row.text != 0 {
                    let name = units(row.text as *const u16).to_vec();
                    commands::rename(this, row.row as usize, &name);
                }
            }
            told::FIND => return find(this, body) as i64 as u64,
            _ => {}
        }
    }
    0
}

unsafe fn fill_row(this: &State, row: &mut Row) {
    const TEXT: u32 = 1;
    const IMAGE: u32 = 2;
    const STATE: u32 = 8;
    let entries = this.entries();
    let Some(entry) = entries.get(row.row as usize) else {
        return;
    };
    if row.mask & TEXT != 0 && row.size > 0 {
        let text = match row.column {
            0 => entry.name.clone(),
            column => unsafe { entries::text(this.folder.0, entry, column as usize) },
        };
        let length = text.len().min(row.size as usize - 1);
        // SAFETY: the list says how much fits.
        unsafe { put(row.text as *mut u16, &text[..length]) };
    }
    if row.mask & IMAGE != 0 {
        row.image = entry.image;
    }
    if row.mask & STATE != 0 {
        let is_cut = this.cut.borrow().contains(&entry.id);
        row.state = if is_cut { state::CUT } else { 0 };
    }
}

/// What starts with the text being typed.
unsafe fn find(this: &State, body: u64) -> i32 {
    /// `NMLVFINDITEM`, after the header.
    #[repr(C)]
    struct Wanted {
        start: i32,
        flags: u64,
        text: u64,
    }
    let (start, text) = unsafe {
        let wanted = &*(body as *const Wanted);
        (
            wanted.start.max(0) as usize,
            units(wanted.text as *const u16),
        )
    };
    let entries = this.entries();
    let count = entries.len();
    let rows = (0..count).map(|at| (start + at) % count);
    let matches = |row: &usize| {
        let name = &entries[*row].name;
        name.get(..text.len())
            .is_some_and(|start| same(start, text))
    };
    rows.into_iter().find(matches).map_or(-1, |row| row as i32)
}

/// `SFV_CREATE`.
#[repr(C)]
pub struct Creation {
    size: u32,
    folder: u64,
    outer: u64,
    callback: u64,
}

comun::numbered! {
    SHCreateShellFolderView: SHCreateShellFolderView = 256;
}

/// The usual view for a program's folder.
unsafe extern "system" fn SHCreateShellFolderView(asked: *const Creation, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        match asked.as_ref() {
            Some(asked)
                if asked.size as usize == size_of::<Creation>()
                    && asked.folder != 0
                    && asked.outer == 0 =>
            {
                *target = new(asked.folder, asked.callback);
                S_OK
            }
            _ => E_INVALIDARG,
        }
    }
}
