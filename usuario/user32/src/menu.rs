//! Menus, their bars and the keyboard shortcuts.

use crate::frame::{self, command};
use crate::graphics::{self, draw_text, fill, measure, theme, without_prefix};
use crate::icon::resource;
use crate::message::{DispatchMessageW, GetMessageW, PostQuitMessage, post, send};
use crate::native::*;
use crate::notice::{ReleaseCapture, SetCapture};
use crate::paint::{BeginPaint, EndPaint, GetDC, GetWindowDC, ReleaseDC};
use crate::text::{give, units, wide};
use crate::window::{self, CreateWindowExW, DestroyWindow, SetWindowPos, ShowWindow, with};
use crate::{Bool, FALSE, TRUE, class, input, menu_info};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::{Guard, Lock};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

/// Options of an item.
mod mf {
    pub const GRAYED: u32 = 0x1;
    pub const DISABLED: u32 = 0x2;
    pub const CHECKED: u32 = 0x8;
    pub const POPUP: u32 = 0x10;
    pub const BY_POSITION: u32 = 0x400;
    pub const SEPARATOR: u32 = 0x800;
    pub const DEFAULT: u32 = 0x1000;
    /// Those that belong to the state and not to the type.
    pub const STATE: u32 = GRAYED | DISABLED | CHECKED | 0x80 | DEFAULT;
    /// Types whose content is not a text.
    pub const NOT_TEXT: u32 = 0x4 | 0x100;
    /// In a bar, aligned to the right along with those that follow it.
    pub const AT_RIGHT: u32 = 0x4000;
}

#[derive(Clone, Default)]
struct Item {
    kind: u32,
    state: u32,
    id: u64,
    submenu: u64,
    text: Vec<u16>,
    data: u64,
    /// Drawings for when it is not checked and for when it is, instead of the usual mark. They
    /// belong to the program.
    marks: [u64; 2],
}

impl Item {
    fn is_separator(&self) -> bool {
        self.kind & mf::SEPARATOR != 0
    }

    fn is_enabled(&self) -> bool {
        self.state & (mf::GRAYED | mf::DISABLED) == 0 && !self.is_separator()
    }
}

static MENUS: Lock<BTreeMap<u64, Vec<Item>>> = Lock::new(BTreeMap::new());

fn menus() -> Guard<'static, BTreeMap<u64, Vec<Item>>> {
    MENUS.lock()
}

fn items(menu: u64) -> Vec<Item> {
    menus().get(&menu).cloned().unwrap_or_default()
}

/// Those that hang from its items.
pub fn submenus(menu: u64) -> Vec<u64> {
    let items = items(menu);
    let submenus = items.iter().map(|item| item.submenu);
    submenus.filter(|&submenu| submenu != 0).collect()
}

fn create(items: Vec<Item>) -> u64 {
    const FIRST: u64 = 0x5_0001;
    let mut menus = menus();
    let menu = (0..).map(|at| FIRST + at * 2);
    let menu = menu.into_iter().find(|menu| !menus.contains_key(menu));
    let menu = menu.expect("siempre quedan");
    menus.insert(menu, items);
    menu
}

/// Where an item is: in which menu and at which position. By number, each hanging menu is entered
/// before going on with the next item. The number of one that has a menu hanging only counts if
/// there is no other, and of several the last one is used.
fn locate(
    menus: &BTreeMap<u64, Vec<Item>>,
    menu: u64,
    item: u32,
    flags: u32,
) -> Option<(u64, usize)> {
    let items = menus.get(&menu)?;
    if flags & mf::BY_POSITION != 0 {
        return ((item as usize) < items.len()).then_some((menu, item as usize));
    }
    let mut with_submenu = None;
    for (at, other) in items.iter().enumerate() {
        let is_same = other.id as u32 == item;
        if other.submenu == 0 {
            if is_same {
                return Some((menu, at));
            }
            continue;
        }
        let inner = locate(menus, other.submenu, item, flags);
        if inner.is_some() {
            return inner;
        }
        if is_same {
            with_submenu = Some((menu, at));
        }
    }
    with_submenu
}

fn with_item<T>(
    menu: u64,
    item: u32,
    flags: u32,
    action: impl FnOnce(&mut Item) -> T,
) -> Option<T> {
    let mut menus = menus();
    let (menu, at) = locate(&menus, menu, item, flags)?;
    menus.get_mut(&menu)?.get_mut(at).map(action)
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateMenu() -> u64 {
    create(Vec::new())
}

#[unsafe(no_mangle)]
pub extern "system" fn CreatePopupMenu() -> u64 {
    create(Vec::new())
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyMenu(menu: u64) -> Bool {
    let Some(items) = menus().remove(&menu) else {
        set_error(error::INVALID_MENU);
        return FALSE;
    };
    menu_info::forget(menu);
    for item in items.iter().filter(|item| item.submenu != 0) {
        DestroyMenu(item.submenu);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsMenu(menu: u64) -> Bool {
    menus().contains_key(&menu) as Bool
}

/// An item as described by `AppendMenu` and company.
unsafe fn item_from(flags: u32, id: u64, text: u64, narrow: bool) -> Item {
    let is_text = flags & (mf::NOT_TEXT | mf::SEPARATOR) == 0 && text != 0;
    let text = match (is_text, narrow) {
        (false, _) => Vec::new(),
        (true, false) => unsafe { units(text as *const u16) }.to_vec(),
        (true, true) => {
            let mut text = unsafe { wide(text as *const u8) };
            text.pop();
            text
        }
    };
    let empty = text.is_empty() && flags & (mf::POPUP | mf::NOT_TEXT) == 0;
    Item {
        // One with nothing is a separator.
        kind: flags & (mf::SEPARATOR | mf::AT_RIGHT)
            | if empty && id == 0 { mf::SEPARATOR } else { 0 },
        // A separator cannot be chosen.
        state: flags & mf::STATE
            | match flags & mf::SEPARATOR {
                0 => 0,
                _ => mf::GRAYED | mf::DISABLED,
            },
        id,
        submenu: if flags & mf::POPUP != 0 { id } else { 0 },
        text,
        ..Item::default()
    }
}

fn insert(menu: u64, before: u32, flags: u32, item: Item) -> Bool {
    let mut menus = menus();
    let place = locate(&menus, menu, before, flags);
    let (menu, at) = place.unwrap_or((menu, usize::MAX));
    let Some(items) = menus.get_mut(&menu) else {
        set_error(error::INVALID_MENU);
        return FALSE;
    };
    let at = at.min(items.len());
    items.insert(at, item);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuW(
    menu: u64,
    before: u32,
    flags: u32,
    id: u64,
    text: u64,
) -> Bool {
    insert(menu, before, flags, unsafe {
        item_from(flags, id, text, false)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AppendMenuW(menu: u64, flags: u32, id: u64, text: u64) -> Bool {
    let item = unsafe { item_from(flags, id, text, false) };
    insert(menu, u32::MAX, mf::BY_POSITION, item)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AppendMenuA(menu: u64, flags: u32, id: u64, text: u64) -> Bool {
    let item = unsafe { item_from(flags, id, text, true) };
    insert(menu, u32::MAX, mf::BY_POSITION, item)
}

/// If no other menu is given, the item keeps the one it had hanging: this is how programs change
/// the text of their bar. One that is replaced by another is destroyed.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ModifyMenuW(
    menu: u64,
    item: u32,
    flags: u32,
    id: u64,
    text: u64,
) -> Bool {
    let new = unsafe { item_from(flags, id, text, false) };
    let change = |item: &mut Item| {
        item.kind = new.kind;
        item.state = new.state;
        item.id = new.id;
        if flags & mf::SEPARATOR == 0 {
            item.text = new.text;
        }
        match new.submenu {
            0 => 0,
            other if other == item.submenu => 0,
            other => core::mem::replace(&mut item.submenu, other),
        }
    };
    let Some(old) = with_item(menu, item, flags, change) else {
        return FALSE;
    };
    if old != 0 {
        DestroyMenu(old);
    }
    TRUE
}

/// Removes an item and returns the menu that hung from it.
fn remove(menu: u64, item: u32, flags: u32) -> Option<u64> {
    let mut menus = menus();
    let (menu, at) = locate(&menus, menu, item, flags)?;
    Some(menus.get_mut(&menu)?.remove(at).submenu)
}

#[unsafe(no_mangle)]
pub extern "system" fn RemoveMenu(menu: u64, item: u32, flags: u32) -> Bool {
    remove(menu, item, flags).is_some() as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn DeleteMenu(menu: u64, item: u32, flags: u32) -> Bool {
    match remove(menu, item, flags) {
        Some(submenu) => {
            if submenu != 0 {
                DestroyMenu(submenu);
            }
            TRUE
        }
        None => FALSE,
    }
}

/// Changes some bits of the state and returns the previous ones, or -1.
fn set_state(menu: u64, item: u32, flags: u32, mask: u32) -> i32 {
    let change = |item: &mut Item| {
        let old = item.state & mask;
        item.state = item.state & !mask | flags & mask;
        old as i32
    };
    with_item(menu, item, flags, change).unwrap_or(-1)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnableMenuItem(menu: u64, item: u32, flags: u32) -> i32 {
    set_state(menu, item, flags, mf::GRAYED | mf::DISABLED)
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckMenuItem(menu: u64, item: u32, flags: u32) -> i32 {
    set_state(menu, item, flags, mf::CHECKED)
}

#[unsafe(no_mangle)]
pub extern "system" fn CheckMenuRadioItem(
    menu: u64,
    first: u32,
    last: u32,
    chosen: u32,
    flags: u32,
) -> Bool {
    for item in first..=last {
        let mark = if item == chosen { mf::CHECKED } else { 0 };
        set_state(menu, item, flags & mf::BY_POSITION | mark, mf::CHECKED);
    }
    TRUE
}

/// Its number or its position, or -1 if there is none.
#[unsafe(no_mangle)]
pub extern "system" fn GetMenuDefaultItem(menu: u64, by_position: u32, _flags: u32) -> u32 {
    let items = items(menu);
    let found = items.iter().position(|item| item.state & mf::DEFAULT != 0);
    found.map_or(u32::MAX, |at| match by_position {
        0 => items[at].id as u32,
        _ => at as u32,
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenuDefaultItem(menu: u64, item: u32, by_position: u32) -> Bool {
    if let Some(items) = menus().get_mut(&menu) {
        items.iter_mut().for_each(|item| item.state &= !mf::DEFAULT);
    }
    let flags = if by_position != 0 { mf::BY_POSITION } else { 0 };
    (set_state(menu, item, flags | mf::DEFAULT, mf::DEFAULT) >= 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuItemCount(menu: u64) -> i32 {
    menus().get(&menu).map_or(-1, |items| items.len() as i32)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuItemID(menu: u64, at: i32) -> u32 {
    let item = with_item(menu, at as u32, mf::BY_POSITION, |item| {
        (item.id, item.submenu)
    });
    match item {
        Some((id, 0)) => id as u32,
        _ => u32::MAX,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSubMenu(menu: u64, at: i32) -> u64 {
    with_item(menu, at as u32, mf::BY_POSITION, |item| item.submenu).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuState(menu: u64, item: u32, flags: u32) -> u32 {
    let state = |item: &mut Item| match item.submenu {
        0 => item.state | item.kind,
        submenu => (items(submenu).len() as u32) << 8 | item.state | mf::POPUP,
    };
    // `items` also takes the lock: a copy is made first.
    let copy = with_item(menu, item, flags, |item| item.clone());
    copy.map_or(u32::MAX, |mut item| state(&mut item))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuStringW(
    menu: u64,
    item: u32,
    target: *mut u16,
    capacity: i32,
    flags: u32,
) -> i32 {
    match with_item(menu, item, flags, |item| item.text.clone()) {
        Some(text) if target.is_null() || capacity == 0 => text.len() as i32,
        Some(text) => unsafe { give(&text, target, capacity) },
        None => 0,
    }
}

/// `MENUITEMINFOW`.
#[repr(C)]
pub struct ItemInfo {
    size: u32,
    mask: u32,
    kind: u32,
    state: u32,
    id: u32,
    submenu: u64,
    checked: u64,
    unchecked: u64,
    data: u64,
    pub text: u64,
    pub count: u32,
    bitmap: u64,
}

impl ItemInfo {
    /// It carries a text to set.
    pub fn carries_text(&self) -> bool {
        let is_text = self.kind & (mf::NOT_TEXT | mf::SEPARATOR) == 0;
        self.text != 0 && (self.mask & mask::TEXT != 0 || self.mask & mask::TYPE != 0 && is_text)
    }

    /// It wants the current text.
    pub fn asks_text(&self) -> bool {
        self.mask & (mask::TYPE | mask::TEXT) != 0
    }
}

mod mask {
    pub const STATE: u32 = 0x1;
    pub const ID: u32 = 0x2;
    pub const SUBMENU: u32 = 0x4;
    pub const MARKS: u32 = 0x8;
    pub const TYPE: u32 = 0x10;
    pub const DATA: u32 = 0x20;
    pub const TEXT: u32 = 0x40;
    pub const KIND: u32 = 0x100;
}

unsafe fn apply(item: &mut Item, info: &ItemInfo) {
    if info.mask & mask::STATE != 0 {
        item.state = info.state;
    }
    if info.mask & mask::ID != 0 {
        item.id = info.id as u64;
    }
    if info.mask & mask::SUBMENU != 0 {
        item.submenu = info.submenu;
    }
    if info.mask & mask::MARKS != 0 {
        item.marks = [info.unchecked, info.checked];
    }
    if info.mask & mask::DATA != 0 {
        item.data = info.data;
    }
    if info.mask & (mask::TYPE | mask::KIND) != 0 {
        item.kind = info.kind;
    }
    let with_text = info.mask & mask::TEXT != 0
        || info.mask & mask::TYPE != 0 && info.kind & (mf::NOT_TEXT | mf::SEPARATOR) == 0;
    if with_text && info.text != 0 {
        item.text = unsafe { units(info.text as *const u16) }.to_vec();
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InsertMenuItemW(
    menu: u64,
    before: u32,
    by_position: Bool,
    info: *const ItemInfo,
) -> Bool {
    let mut item = Item::default();
    unsafe { apply(&mut item, &*info) };
    let flags = if by_position != 0 { mf::BY_POSITION } else { 0 };
    insert(menu, before, flags, item)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetMenuItemInfoW(
    menu: u64,
    item: u32,
    by_position: Bool,
    info: *const ItemInfo,
) -> Bool {
    let flags = if by_position != 0 { mf::BY_POSITION } else { 0 };
    with_item(menu, item, flags, |item| unsafe { apply(item, &*info) }).is_some() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuItemInfoW(
    menu: u64,
    item: u32,
    by_position: Bool,
    info: *mut ItemInfo,
) -> Bool {
    let flags = if by_position != 0 { mf::BY_POSITION } else { 0 };
    let Some(item) = with_item(menu, item, flags, |item| item.clone()) else {
        return FALSE;
    };
    let info = unsafe { &mut *info };
    info.kind = item.kind;
    info.state = item.state;
    info.id = item.id as u32;
    info.submenu = item.submenu;
    info.data = item.data;
    [info.unchecked, info.checked] = item.marks;
    if info.mask & (mask::TYPE | mask::TEXT) != 0 {
        let capacity = info.count as i32;
        let count = unsafe { give(&item.text, info.text as *mut u16, capacity) };
        info.count = match info.text {
            0 => item.text.len() as u32,
            _ => count as u32,
        };
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenuItemBitmaps(
    menu: u64,
    item: u32,
    flags: u32,
    unchecked: u64,
    checked: u64,
) -> Bool {
    let set = |item: &mut Item| item.marks = [unchecked, checked];
    if with_item(menu, item, flags, set).is_some() {
        return TRUE;
    }
    set_error(match IsMenu(menu) {
        FALSE => error::INVALID_MENU,
        _ => error::MENU_ITEM_NOT_FOUND,
    });
    FALSE
}

/// The check mark of an item measures fifteen by fifteen.
#[unsafe(no_mangle)]
pub extern "system" fn GetMenuCheckMarkDimensions() -> i32 {
    15 << 16 | 15
}

/// Highlights an item of the bar or stops doing so. Here only the mouse highlights.
#[unsafe(no_mangle)]
pub extern "system" fn HiliteMenuItem(_window: u64, menu: u64, item: u32, flags: u32) -> Bool {
    with_item(menu, item, flags, |_| ()).is_some() as Bool
}

/// Where an item of the bar of a window is on the screen.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuItemRect(
    window: u64,
    menu: u64,
    item: u32,
    target: *mut Rect,
) -> Bool {
    let places = bar_of(window)
        .filter(|&bar| bar == menu)
        .and(frame::bar_area(window))
        .map(|area| screen_places(&items(menu), &area));
    let Some(place) = places.and_then(|places| places.get(item as usize).copied()) else {
        return FALSE;
    };
    // SAFETY: the caller guarantees it.
    unsafe { *target = place };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn MenuItemFromPoint(window: u64, menu: u64, point: Point) -> i32 {
    let places = bar_of(window)
        .filter(|&bar| bar == menu)
        .and(frame::bar_area(window))
        .map(|area| screen_places(&items(menu), &area))
        .unwrap_or_default();
    let at = places
        .iter()
        .position(|place| place.contains(point.x, point.y));
    at.map_or(-1, |at| at as i32)
}

// Menus from the resources.

/// Reads consecutive numbers and texts.
struct Reader<'a> {
    data: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn half(&mut self) -> Option<u16> {
        let bytes = self.data.get(self.at..self.at + 2)?;
        self.at += 2;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    fn word(&mut self) -> Option<u32> {
        Some(self.half()? as u32 | (self.half()? as u32) << 16)
    }

    fn text(&mut self) -> Option<Vec<u16>> {
        let mut text = Vec::new();
        loop {
            match self.half()? {
                0 => return Some(text),
                unit => text.push(unit),
            }
        }
    }

    fn align(&mut self) {
        self.at = self.at.next_multiple_of(4);
    }

    /// Formato antiguo.
    fn menu(&mut self) -> Option<u64> {
        const END: u32 = 0x80;
        let mut items = Vec::new();
        loop {
            let flags = self.half()? as u32;
            let is_popup = flags & mf::POPUP != 0;
            let id = if is_popup { 0 } else { self.half()? as u64 };
            let text = self.text()?;
            let submenu = if is_popup { self.menu()? } else { 0 };
            let empty = !is_popup && id == 0 && text.is_empty();
            items.push(Item {
                kind: flags & mf::AT_RIGHT | if empty { mf::SEPARATOR } else { 0 },
                state: flags & (mf::GRAYED | mf::DISABLED | mf::CHECKED),
                id: if is_popup { submenu } else { id },
                submenu,
                text,
                ..Item::default()
            });
            if flags & END != 0 {
                return Some(create(items));
            }
        }
    }

    /// `MENUEX` format.
    fn extended(&mut self) -> Option<u64> {
        const HAS_ITEMS: u16 = 1;
        const END: u16 = 0x80;
        let mut items = Vec::new();
        loop {
            self.align();
            let (kind, state, id) = (self.word()?, self.word()?, self.word()?);
            let flags = self.half()?;
            let text = self.text()?;
            let mut submenu = 0;
            if flags & HAS_ITEMS != 0 {
                self.align();
                self.word()?; // ayuda
                submenu = self.extended()?;
            }
            items.push(Item {
                kind,
                state,
                id: id as u64,
                submenu,
                text,
                ..Item::default()
            });
            if flags & END != 0 {
                return Some(create(items));
            }
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadMenuIndirectW(template: *const u8) -> u64 {
    // Without knowing how long it is, it is trusted to end where it says.
    const LIMIT: usize = 1 << 16;
    let data = unsafe { core::slice::from_raw_parts(template, LIMIT) };
    parse(data)
}

fn parse(data: &[u8]) -> u64 {
    let mut reader = Reader { data, at: 0 };
    let (Some(version), Some(offset)) = (reader.half(), reader.half()) else {
        return 0;
    };
    reader.at += offset as usize;
    let menu = match version {
        0 => reader.menu(),
        _ => reader.extended(),
    };
    menu.unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadMenuW(module: u64, name: u64) -> u64 {
    const MENU: u64 = 4;
    unsafe { resource(module, MENU, name) }.map_or(0, parse)
}

// Barras.

/// The menu of a window, if it is one of those that have a bar.
pub fn bar_of(window: u64) -> Option<u64> {
    let menu = with(window, |window| window.id)?;
    let has_items = menus().get(&menu).is_some_and(|items| !items.is_empty());
    let is_child = || info(window).is_some_and(|info| info.style & style::CHILD != 0);
    (has_items && !is_child()).then_some(menu)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenu(window: u64) -> u64 {
    let menu = with(window, |window| window.id).unwrap_or(0);
    if IsMenu(menu) != 0 { menu } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenu(window: u64, menu: u64) -> Bool {
    if with(window, |window| window.id = menu).is_none() {
        return FALSE;
    }
    DrawMenuBar(window)
}

#[unsafe(no_mangle)]
pub extern "system" fn DrawMenuBar(window: u64) -> Bool {
    // Appearing or disappearing changes the client area.
    const FRAME_CHANGED: u32 = 0x20 | 1 | 2 | 4 | 0x10;
    SetWindowPos(window, 0, 0, 0, 0, 0, FRAME_CHANGED)
}

/// Menu font, selected into the context. Returns the previous one.
fn use_font(context: u64) -> u64 {
    unsafe {
        SetBkMode(context, 1);
        SelectObject(context, GetStockObject(DEFAULT_GUI_FONT))
    }
}

/// Place of each item of a bar.
fn bar_places(context: u64, items: &[Item], area: &Rect) -> Vec<Rect> {
    const PADDING: i32 = 7;
    let mut x = area.left;
    let place = |item: &Item| {
        let width = measure(context, &without_prefix(&item.text).0).x + 2 * PADDING;
        let place = Rect::new(x, area.top, x + width, area.bottom);
        x += width;
        place
    };
    let mut places: Vec<Rect> = items.iter().map(place).collect();
    let free = (area.right - x).max(0);
    if let Some(first) = items.iter().position(|item| item.kind & mf::AT_RIGHT != 0) {
        for place in &mut places[first..] {
            place.left += free;
            place.right += free;
        }
    }
    places
}

/// The same when not drawing.
fn screen_places(items: &[Item], area: &Rect) -> Vec<Rect> {
    let context = GetDC(0);
    let font = use_font(context);
    let places = bar_places(context, items, area);
    unsafe { SelectObject(context, font) };
    ReleaseDC(0, context);
    places
}

/// `MENUBARINFO`.
#[repr(C)]
pub struct BarInfo {
    size: u32,
    area: Rect,
    menu: u64,
    /// The window of the one that hangs from the item, if it is open.
    submenu: u64,
    focused: u32,
}

const _: () = assert!(size_of::<BarInfo>() == 48);

/// Where the items of a drop-down menu are on the screen, from top to bottom.
fn popup_places(items: &[Item], area: &Rect) -> Vec<Rect> {
    let mut y = area.top + EDGE;
    let place = |item: &Item| {
        let height = match item.is_separator() {
            true => SEPARATOR_HEIGHT,
            false => ITEM_HEIGHT,
        };
        y += height;
        Rect::new(area.left + EDGE, y - height, area.right - EDGE, y)
    };
    items.iter().map(place).collect()
}

/// The menu of a window, its place on the screen and those of its items.
fn described(window: u64, object: i32) -> Option<(u64, Rect, Vec<Rect>)> {
    const SYSTEM: i32 = -1;
    const BAR: i32 = -3;
    const POPUP: i32 = -4;
    match object {
        BAR => {
            let (menu, area) = (bar_of(window)?, frame::bar_area(window)?);
            Some((menu, area, screen_places(&items(menu), &area)))
        }
        SYSTEM => {
            let info = info(window).filter(|info| info.style & ws::SYSTEM_MENU != 0)?;
            let (left, top) = (info.frame.left, info.frame.top);
            let area = Rect::new(
                left,
                top,
                info.client.left + frame::CAPTION,
                info.client.top,
            );
            Some((GetSystemMenu(window, FALSE), area, alloc::vec![area]))
        }
        POPUP => {
            let class = window::kernel_text(window, true)?;
            if !class.iter().copied().eq(CLASS.encode_utf16()) {
                set_error(error::INVALID_MENU);
                return None;
            }
            let menu = with(window, |window| window.user_data)?;
            let area = info(window)?.client;
            Some((menu, area, popup_places(&items(menu), &area)))
        }
        _ => None,
    }
}

/// With zero in `item` it gives the whole menu and, otherwise, that item counting from one. It does
/// not say whether any is open.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMenuBarInfo(
    window: u64,
    object: i32,
    item: i32,
    target: *mut BarInfo,
) -> Bool {
    let target = unsafe { &mut *target };
    if target.size as usize != size_of::<BarInfo>() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let Some((menu, whole, places)) = described(window, object) else {
        return FALSE;
    };
    let area = match item {
        0 => Some(&whole),
        _ => usize::try_from(item - 1).ok().and_then(|at| places.get(at)),
    };
    let Some(&area) = area else {
        return FALSE;
    };
    (target.area, target.menu, target.submenu, target.focused) = (area, menu, 0, 0);
    TRUE
}

const ONE_LINE_CENTERED: u32 = 0x25;
const ONE_LINE_LEFT: u32 = 0x24;
const ONE_LINE_RIGHT: u32 = 0x26;

/// The background, with the brush the program has set.
fn fill_back(context: u64, area: &Rect, menu: u64, color: u32) {
    match menu_info::background(menu) {
        // SAFETY: it is a handle; if it is not valid, it is rejected.
        Some(brush) => unsafe {
            crate::graphics::FillRect(context, area, brush);
        },
        None => fill(context, area, color),
    }
}

pub fn draw_bar(context: u64, menu: u64, area: &Rect, selected: Option<usize>) {
    let items = items(menu);
    fill_back(context, area, menu, theme::window());
    let font = use_font(context);
    let places = bar_places(context, &items, area);
    for (at, (item, place)) in items.iter().zip(places).enumerate() {
        if selected == Some(at) {
            fill(context, &place, theme::menu_hot());
        }
        let color = if item.is_enabled() {
            theme::text()
        } else {
            graphics::GetSysColor(graphics::GRAY_TEXT)
        };
        unsafe { SetTextColor(context, color) };
        draw_text(context, &item.text, &place, ONE_LINE_CENTERED);
    }
    unsafe { SelectObject(context, font) };
}

// Drop-down menus.

const ITEM_HEIGHT: i32 = 22;
const SEPARATOR_HEIGHT: i32 = 7;
const EDGE: i32 = 3;
/// Space for the check mark, to the left of the text.
const MARKS: i32 = 28;

struct Level {
    menu: u64,
    window: u64,
    frame: Rect,
    /// On the screen.
    places: Vec<Rect>,
    selected: Option<usize>,
}

struct Tracker {
    owner: u64,
    levels: Vec<Level>,
    /// The bar it hangs from: its menu, the places of its items and which one is open or
    /// highlighted.
    bar: Option<(u64, Vec<Rect>, usize)>,
    /// When moving to another one of the bar, it opens. After pressing Alt it is only highlighted,
    /// until going down into one.
    opens: bool,
}

/// What is done when receiving something while a menu is open.
enum Next {
    Continue,
    Close,
    Choose(u64),
}

/// Text and, after the tab, the shortcut.
fn split(text: &[u16]) -> (&[u16], &[u16]) {
    match text.iter().position(|&unit| unit == b'\t' as u16) {
        Some(at) => (&text[..at], &text[at + 1..]),
        None => (text, &[]),
    }
}

pub const CLASS: &str = "#32768";

/// Function of the menu windows: they are only drawn.
pub unsafe extern "system" fn procedure(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    match message {
        wm::PAINT => {
            let mut paint = core::mem::MaybeUninit::uninit();
            unsafe {
                let context = BeginPaint(window, paint.as_mut_ptr());
                draw_popup(window, context);
                EndPaint(window, paint.as_ptr());
            }
            0
        }
        wm::MOUSE_ACTIVATE => 3, // MA_NOACTIVATE
        _ => crate::default::DefWindowProcW(window, message, wparam, lparam),
    }
}

fn draw_popup(window: u64, context: u64) {
    let Some((menu, selected)) = with(window, |window| {
        let selected = window
            .extra
            .first_chunk()
            .map(|&bytes| u64::from_le_bytes(bytes));
        (window.user_data, selected.unwrap_or(0))
    }) else {
        return;
    };
    let mut area = Rect::default();
    unsafe { window::GetClientRect(window, &mut area) };
    fill_back(context, &area, menu, theme::menu());
    graphics::frame(context, &area, theme::menu_border());
    let font = use_font(context);
    let items = items(menu);
    let places = popup_places(&items, &area);
    for (at, (item, line)) in items.iter().zip(places).enumerate() {
        if item.is_separator() {
            let middle = line.top + SEPARATOR_HEIGHT / 2;
            fill(
                context,
                &Rect::new(line.left + MARKS, middle, line.right, middle + 1),
                theme::menu_line(),
            );
            continue;
        }
        // The position plus one is stored, so that zero means none.
        if selected == at as u64 + 1 {
            fill(context, &line, theme::menu_hot());
        }
        let color = match item.is_enabled() {
            true => theme::text(),
            false => graphics::GetSysColor(graphics::GRAY_TEXT),
        };
        unsafe { SetTextColor(context, color) };
        let checked = item.state & mf::CHECKED != 0;
        let mark = Rect::sized(line.left + 6, line.top + 4, 14, 14);
        match item.marks[checked as usize] {
            0 if checked => draw_check(context, &mark, color),
            0 => {}
            bitmap => {
                let back = if selected == at as u64 + 1 {
                    theme::menu_hot()
                } else {
                    theme::menu()
                };
                draw_bitmap(context, &mark, bitmap, back);
            }
        }
        let (text, shortcut) = split(&item.text);
        let inner = Rect::new(line.left + MARKS, line.top, line.right - 20, line.bottom);
        draw_text(context, text, &inner, ONE_LINE_LEFT);
        if !shortcut.is_empty() {
            draw_text(context, shortcut, &inner, ONE_LINE_RIGHT);
        }
        if item.submenu != 0 {
            for step in 0..4 {
                let (x, y) = (line.right - 12 + step, line.top + ITEM_HEIGHT / 2);
                fill(
                    context,
                    &Rect::new(x, y - 3 + step, x + 1, y + 4 - step),
                    color,
                );
            }
        }
    }
    unsafe { SelectObject(context, font) };
}

/// Draws a bitmap centered in `area`, without leaving the row. A one-bit one goes with the text
/// color over the background color.
fn draw_bitmap(context: u64, area: &Rect, bitmap: u64, back: u32) {
    let Some((width, height)) = crate::icon::size_of_bitmap(bitmap) else {
        return;
    };
    let (width, height) = (width.min(MARKS - 2), height.min(ITEM_HEIGHT));
    let x = (area.left + area.right - width) / 2;
    let y = (area.top + area.bottom - height) / 2;
    // SAFETY: they are handles; those that are not valid are rejected.
    unsafe {
        let source = CreateCompatibleDC(context);
        let old = SelectObject(source, bitmap);
        let old_back = SetBkColor(context, back);
        BitBlt(context, x, y, width, height, source, 0, 0, SRCCOPY);
        SetBkColor(context, old_back);
        SelectObject(source, old);
        DeleteDC(source);
    }
}

fn draw_check(context: u64, area: &Rect, color: u32) {
    for at in 0..9 {
        let y = if at < 3 { 6 + at } else { 10 - at + 1 };
        fill(
            context,
            &Rect::sized(area.left + 2 + at, area.top + y, 1, 2),
            color,
        );
    }
}

impl Tracker {
    /// Opens a menu with a corner at that point of the screen. If it does not fit, it goes to the
    /// other side of `avoid`. `align` says which corner it is, as in `TrackPopupMenu`.
    fn open(&mut self, menu: u64, at: usize, corner: Point, avoid: Rect, align: u32) {
        const CENTER: u32 = 0x04;
        const RIGHT: u32 = 0x08;
        const MIDDLE: u32 = 0x10;
        const BOTTOM: u32 = 0x20;
        send(self.owner, wm::INIT_MENU_POPUP, menu, at as u64);
        let items = items(menu);
        let context = GetDC(0);
        let font = use_font(context);
        let (mut texts, mut shortcuts, mut height) = (0, 0, 2 * EDGE);
        for item in &items {
            let (text, shortcut) = split(&item.text);
            texts = texts.max(measure(context, &without_prefix(text).0).x);
            shortcuts = shortcuts.max(measure(context, shortcut).x);
            height += if item.is_separator() {
                SEPARATOR_HEIGHT
            } else {
                ITEM_HEIGHT
            };
        }
        unsafe { SelectObject(context, font) };
        ReleaseDC(0, context);
        let gap = if shortcuts > 0 { 24 } else { 0 };
        let width = 2 * EDGE + MARKS + texts + gap + shortcuts + 24;
        let screen = window::screen();
        let before = |size: i32, half: u32, whole: u32| match align {
            align if align & half != 0 => size / 2,
            align if align & whole != 0 => size,
            _ => 0,
        };
        let mut x = corner.x - before(width, CENTER, RIGHT);
        let mut y = corner.y - before(height, MIDDLE, BOTTOM);
        if x + width > screen.right {
            x = if avoid.is_empty() || avoid.width() > width {
                screen.right
            } else {
                avoid.left
            } - width;
        }
        if y + height > screen.bottom {
            y = if avoid.is_empty() || self.bar.is_none() {
                screen.bottom
            } else {
                avoid.top
            } - height;
        }
        let frame = Rect::sized(x.max(0), y.max(0), width, height);
        let mut top = frame.top + EDGE;
        let places = items.iter().map(|item| {
            let height = if item.is_separator() {
                SEPARATOR_HEIGHT
            } else {
                ITEM_HEIGHT
            };
            top += height;
            Rect::new(frame.left + EDGE, top - height, frame.right - EDGE, top)
        });
        let places = places.collect();
        let class: Vec<u16> = CLASS.encode_utf16().chain([0]).collect();
        let ex_style = style::EX_TOPMOST | style::EX_TOOL | style::EX_NO_ACTIVATE;
        let window = unsafe {
            CreateWindowExW(
                ex_style,
                class.as_ptr() as u64,
                core::ptr::null(),
                ws::POPUP,
                frame.left,
                frame.top,
                width,
                height,
                self.owner,
                0,
                0,
                0,
            )
        };
        with(window, |window| window.user_data = menu);
        const SHOW_QUIETLY: i32 = 8;
        ShowWindow(window, SHOW_QUIETLY);
        self.levels.push(Level {
            menu,
            window,
            frame,
            places,
            selected: None,
        });
    }

    fn close_below(&mut self, kept: usize) {
        while self.levels.len() > kept {
            if let Some(level) = self.levels.pop() {
                DestroyWindow(level.window);
            }
        }
    }

    fn select(&mut self, level: usize, selected: Option<usize>, open: bool) {
        let Some(shown) = self.levels.get_mut(level) else {
            return;
        };
        if shown.selected != selected {
            shown.selected = selected;
            let mark = selected.map_or(0, |at| at as u64 + 1);
            with(shown.window, |window| {
                window.extra[..8].copy_from_slice(&mark.to_le_bytes())
            });
            crate::paint::invalidate(shown.window, None, false);
            self.close_below(level + 1);
        }
        let shown = &self.levels[level];
        let Some(at) = selected else {
            return;
        };
        let items = items(shown.menu);
        let Some(item) = items.get(at) else {
            return;
        };
        if open && item.submenu != 0 && item.is_enabled() && self.levels.len() == level + 1 {
            let place = shown.places[at];
            let corner = Point {
                x: place.right,
                y: place.top - EDGE,
            };
            self.open(item.submenu, at, corner, place, 0);
        }
    }

    /// Moves to another of the menus of the bar.
    fn open_bar(&mut self, at: usize) {
        self.close_below(0);
        let Some((bar, places, current)) = &mut self.bar else {
            return;
        };
        *current = at;
        let (bar, place) = (*bar, places[at]);
        if let Some(area) = frame::bar_area(self.owner)
            && let Some(info) = info(self.owner)
        {
            let context = GetWindowDC(self.owner);
            let area = area.offset(-info.frame.left, -info.frame.top);
            draw_bar(context, bar, &area, Some(at));
            ReleaseDC(self.owner, context);
        }
        let item = items(bar).get(at).cloned().unwrap_or_default();
        if self.opens && item.submenu != 0 && item.is_enabled() {
            let corner = Point {
                x: place.left,
                y: place.bottom,
            };
            self.open(item.submenu, at, corner, place, 0);
        }
    }

    /// With the keyboard, opens one of the bar at its first item, or chooses it if it is a command.
    fn enter_bar(&mut self, at: usize) -> Next {
        self.opens = true;
        self.open_bar(at);
        if !self.levels.is_empty() {
            self.select(0, Some(0), false);
            return Next::Continue;
        }
        let bar = self.bar.as_ref().map_or(0, |bar| bar.0);
        match items(bar).get(at) {
            Some(item) if item.is_enabled() && item.submenu == 0 => Next::Choose(item.id),
            _ => Next::Continue,
        }
    }

    fn mouse(&mut self, message: &Message, released_once: &mut bool) -> Next {
        let (x, y) = (message.x, message.y);
        let is_down = matches!(
            message.message,
            wm::LEFT_DOWN | wm::RIGHT_DOWN | wm::LEFT_DOUBLE
        );
        let is_up = matches!(message.message, wm::LEFT_UP | wm::RIGHT_UP);
        let level = self
            .levels
            .iter()
            .rposition(|level| level.frame.contains(x, y));
        if let Some(level) = level {
            let places = &self.levels[level].places;
            let at = places.iter().position(|place| place.contains(x, y));
            self.select(level, at, true);
            let item = at.and_then(|at| items(self.levels[level].menu).get(at).cloned());
            return match item {
                Some(item) if is_up && item.is_enabled() && item.submenu == 0 => {
                    Next::Choose(item.id)
                }
                _ => Next::Continue,
            };
        }
        if let Some((bar, places, current)) = &self.bar
            && let Some(at) = places.iter().position(|place| place.contains(x, y))
        {
            if at != *current || is_down && !self.opens {
                self.opens |= is_down;
                self.open_bar(at);
            } else if is_down {
                return Next::Close;
            } else if is_up && self.levels.is_empty() {
                // An item of the bar that is a command.
                let item = items(*bar).get(at).cloned().unwrap_or_default();
                if item.is_enabled() && item.submenu == 0 {
                    return Next::Choose(item.id);
                }
            }
            return Next::Continue;
        }
        if is_down {
            return Next::Close;
        }
        if is_up && !core::mem::replace(released_once, true) {
            return Next::Continue;
        }
        // Outside all of them, nothing stays highlighted in the last one.
        if message.message == wm::MOUSE_MOVE && !self.levels.is_empty() {
            self.select(self.levels.len() - 1, None, false);
        }
        Next::Continue
    }

    fn key(&mut self, key: u64) -> Next {
        const ESCAPE: u64 = 0x1B;
        const RETURN: u64 = 0x0D;
        const LEFT: u64 = 0x25;
        const UP: u64 = 0x26;
        const RIGHT: u64 = 0x27;
        const DOWN: u64 = 0x28;
        const MENU: u64 = 0x12;
        let depth = self.levels.len();
        let current = self.levels.last().map(|level| (level.menu, level.selected));
        let entries = current.map_or(Vec::new(), |(menu, _)| items(menu));
        let selected = current.and_then(|(_, selected)| selected);
        let chosen = selected.and_then(|at| entries.get(at));
        let move_bar = |tracker: &mut Self, step: isize| {
            if let Some((_, places, at)) = &tracker.bar {
                let count = places.len() as isize;
                let at = (*at as isize + step).rem_euclid(count);
                tracker.open_bar(at as usize);
                tracker.select(0, Some(0), false);
            }
        };
        match key {
            MENU => return Next::Close,
            // From the first one it goes back to the bar, which stays highlighted.
            ESCAPE if depth == 1 && self.bar.is_some() => {
                self.close_below(0);
                self.opens = false;
            }
            ESCAPE if depth <= 1 => return Next::Close,
            ESCAPE => self.close_below(depth - 1),
            LEFT if depth > 1 => self.close_below(depth - 1),
            LEFT => move_bar(self, -1),
            RIGHT if chosen.is_some_and(|item| item.submenu != 0) => {
                self.select(depth - 1, selected, true);
                self.select(depth, Some(0), false);
            }
            RIGHT => move_bar(self, 1),
            UP | DOWN if depth > 0 => {
                let count = entries.len();
                let step = if key == DOWN { 1 } else { count - 1 };
                let mut at = selected.unwrap_or(if key == DOWN { count - 1 } else { 0 });
                for _ in 0..count {
                    at = (at + step) % count;
                    if !entries[at].is_separator() {
                        break;
                    }
                }
                self.select(depth - 1, Some(at), false);
            }
            UP | DOWN | RETURN if depth == 0 => {
                if let Some((.., at)) = self.bar {
                    let next = self.enter_bar(at);
                    // The arrows open, but do not choose a command.
                    return if key == RETURN { next } else { Next::Continue };
                }
            }
            RETURN => return self.press(selected),
            _ => {}
        }
        Next::Continue
    }

    /// Chooses an item of the last open menu.
    fn press(&mut self, at: Option<usize>) -> Next {
        let depth = self.levels.len();
        let (Some(level), Some(at)) = (self.levels.last(), at) else {
            return Next::Continue;
        };
        match items(level.menu).get(at) {
            Some(item) if item.is_enabled() && item.submenu == 0 => Next::Choose(item.id),
            Some(_) => {
                self.select(depth - 1, Some(at), true);
                self.select(depth, Some(0), false);
                Next::Continue
            }
            None => Next::Continue,
        }
    }

    /// The underlined letter of an item.
    fn letter(&mut self, unit: u16) -> Next {
        let Some(level) = self.levels.last() else {
            let bar = self.bar.as_ref().map_or(0, |bar| bar.0);
            return match with_letter(&items(bar), unit) {
                Some(at) => self.enter_bar(at),
                None => Next::Continue,
            };
        };
        let found = with_letter(&items(level.menu), unit);
        self.press(found)
    }

    /// Serves the user until something is chosen or the menu is dismissed.
    fn run(mut self) -> u64 {
        SetCapture(self.owner);
        input::SetCursor(crate::icon::cursor(cursor::ARROW));
        let mut chosen = 0;
        let mut released_once = false;
        loop {
            let mut message = Message::default();
            if unsafe { GetMessageW(&mut message, 0, 0, 0) } <= 0 {
                PostQuitMessage(message.wparam as i32);
                break;
            }
            if state().capture != self.owner {
                unsafe { DispatchMessageW(&message) };
                break;
            }
            let next = match message.message {
                message::MOUSE_FIRST..=message::MOUSE_LAST => {
                    self.mouse(&message, &mut released_once)
                }
                wm::KEY_DOWN | wm::SYSTEM_KEY_DOWN => {
                    let next = self.key(message.wparam);
                    // The keys the menu handles do not give a character.
                    if !matches!(message.wparam, 0x0D | 0x12 | 0x1B | 0x25..=0x28) {
                        unsafe { crate::message::TranslateMessage(&message) };
                    }
                    next
                }
                wm::KEY_UP | wm::SYSTEM_KEY_UP => Next::Continue,
                wm::CHAR | wm::SYSTEM_CHAR => self.letter(message.wparam as u16),
                _ => {
                    unsafe { DispatchMessageW(&message) };
                    // It may have called `EndMenu`.
                    match state().capture == self.owner {
                        true => Next::Continue,
                        false => Next::Close,
                    }
                }
            };
            match next {
                Next::Continue => {}
                Next::Close => break,
                Next::Choose(id) => {
                    chosen = id;
                    break;
                }
            }
        }
        self.close_below(0);
        if state().capture == self.owner {
            ReleaseCapture();
        }
        if self.bar.is_some() {
            frame::refresh(self.owner);
        }
        chosen
    }
}

fn with_letter(items: &[Item], unit: u16) -> Option<usize> {
    let upper = |unit: u16| crate::text::lower(&[unit]);
    let wanted = upper(unit);
    items.iter().position(|item| {
        let (text, underlined) = without_prefix(&item.text);
        let letter = text.get(underlined.unwrap_or(0));
        letter.is_some_and(|&letter| upper(letter) == wanted)
    })
}

/// Opens a standalone menu and returns what was chosen.
fn track(menu: u64, owner: u64, corner: Point, align: u32) -> u64 {
    send(owner, wm::ENTER_MENU_LOOP, 1, 0);
    send(owner, wm::INIT_MENU, menu, 0);
    let mut tracker = Tracker {
        owner,
        levels: Vec::new(),
        bar: None,
        opens: true,
    };
    tracker.open(menu, 0, corner, Rect::default(), align);
    let chosen = tracker.run();
    send(owner, wm::EXIT_MENU_LOOP, 1, 0);
    chosen
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TrackPopupMenuEx(
    menu: u64,
    flags: u32,
    x: i32,
    y: i32,
    owner: u64,
    _: u64,
) -> Bool {
    const NO_NOTIFY: u32 = 0x80;
    const RETURN_COMMAND: u32 = 0x100;
    if IsMenu(menu) == 0 || info(owner).is_none() {
        set_error(error::INVALID_MENU);
        return FALSE;
    }
    let chosen = track(menu, owner, Point { x, y }, flags);
    if flags & RETURN_COMMAND != 0 {
        return chosen as Bool;
    }
    if chosen != 0 && flags & NO_NOTIFY == 0 {
        post(owner, wm::COMMAND, chosen & 0xFFFF, 0);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TrackPopupMenu(
    menu: u64,
    flags: u32,
    x: i32,
    y: i32,
    _: i32,
    owner: u64,
    _: u64,
) -> Bool {
    unsafe { TrackPopupMenuEx(menu, flags, x, y, owner, 0) }
}

#[unsafe(no_mangle)]
pub extern "system" fn EndMenu() -> Bool {
    ReleaseCapture()
}

/// Serves the bar of a window, because of a click or the keyboard. With zero in `key` the first one
/// is highlighted, without opening it.
pub fn track_bar(window: u64, click: Option<(i32, i32)>, key: u32) {
    let (Some(bar), Some(area)) = (bar_of(window), frame::bar_area(window)) else {
        return;
    };
    send(window, wm::ENTER_MENU_LOOP, 0, 0);
    send(window, wm::INIT_MENU, bar, 0);
    let entries = items(bar);
    let places = screen_places(&entries, &area);
    let first = match click {
        Some((x, y)) => places.iter().position(|place| place.contains(x, y)),
        None if key == 0 => Some(0),
        None => with_letter(&entries, key as u16),
    };
    let mut chosen = 0;
    if let Some(first) = first {
        let mut tracker = Tracker {
            owner: window,
            levels: Vec::new(),
            bar: Some((bar, places, first)),
            opens: click.is_some(),
        };
        let next = if click.is_none() && key != 0 {
            tracker.enter_bar(first)
        } else {
            tracker.open_bar(first);
            Next::Continue
        };
        chosen = match next {
            Next::Choose(id) => {
                frame::refresh(window);
                id
            }
            _ => tracker.run(),
        };
    }
    send(window, wm::EXIT_MENU_LOOP, 0, 0);
    if chosen != 0 {
        post(window, wm::COMMAND, chosen & 0xFFFF, 0);
    }
}

// System menu: the one of the title icon.

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemMenu(window: u64, reset: Bool) -> u64 {
    let Some(old) = with(window, |window| core::mem::take(&mut window.system_menu)) else {
        return 0;
    };
    if reset != 0 {
        if old != 0 {
            DestroyMenu(old);
        }
        return 0;
    }
    if old != 0 {
        with(window, |window| window.system_menu = old);
        return old;
    }
    let order = |id: u64, text: &str| Item {
        id,
        kind: if id == 0 { mf::SEPARATOR } else { 0 },
        text: text.encode_utf16().collect(),
        ..Item::default()
    };
    let menu = create(alloc::vec![
        order(command::RESTORE, "&Restaurar"),
        order(command::MOVE, "&Mover"),
        order(command::SIZE, "&Tamaño"),
        order(command::MINIMIZE, "Mi&nimizar"),
        order(command::MAXIMIZE, "Ma&ximizar"),
        order(0, ""),
        order(command::CLOSE, "&Cerrar\tAlt+F4"),
    ]);
    with(window, |window| window.system_menu = menu);
    menu
}

pub fn track_system(window: u64, x: i32, y: i32) {
    let Some(info) = info(window) else {
        return;
    };
    if info.style & ws::SYSTEM_MENU == 0 {
        return;
    }
    let menu = GetSystemMenu(window, FALSE);
    let (maximized, style) = (info.style & ws::MAXIMIZED != 0, info.style);
    for (id, enabled) in [
        (command::RESTORE, maximized),
        (command::MOVE, !maximized),
        (command::SIZE, !maximized && style & ws::THICK_FRAME != 0),
        (command::MINIMIZE, style & ws::MINIMIZE_BOX != 0),
        (
            command::MAXIMIZE,
            !maximized && style & ws::MAXIMIZE_BOX != 0,
        ),
    ] {
        EnableMenuItem(menu, id as u32, if enabled { 0 } else { mf::GRAYED });
    }
    let chosen = track(menu, window, Point { x, y }, 0);
    if chosen != 0 {
        send(window, wm::SYSTEM_COMMAND, chosen, pack(x, y));
    }
}

/// Alt has been pressed and, for now, nothing else.
static ALT_ALONE: AtomicBool = AtomicBool::new(false);

pub fn remember_alt(alone: bool) {
    ALT_ALONE.store(alone, Relaxed);
}

pub fn take_alt() -> bool {
    ALT_ALONE.swap(false, Relaxed)
}

// Keyboard shortcuts.

/// `ACCEL`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Accelerator {
    flags: u8,
    key: u16,
    command: u16,
}

static TABLES: Lock<BTreeMap<u64, Vec<Accelerator>>> = Lock::new(BTreeMap::new());

fn add_table(table: Vec<Accelerator>) -> u64 {
    let mut tables = TABLES.lock();
    let handle = tables.last_key_value().map_or(0x6_0001, |last| last.0 + 2);
    tables.insert(handle, table);
    handle
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateAcceleratorTableW(
    table: *const Accelerator,
    count: i32,
) -> u64 {
    if count < 1 {
        return 0;
    }
    add_table(unsafe { core::slice::from_raw_parts(table, count as usize) }.to_vec())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LoadAcceleratorsW(module: u64, name: u64) -> u64 {
    const ACCELERATORS: u64 = 9;
    let Some(data) = (unsafe { resource(module, ACCELERATORS, name) }) else {
        return 0;
    };
    let entries = data.as_chunks::<8>().0.iter().map(|entry| Accelerator {
        flags: entry[0],
        key: u16::from_le_bytes([entry[2], entry[3]]),
        command: u16::from_le_bytes([entry[4], entry[5]]),
    });
    add_table(entries.collect())
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyAcceleratorTable(table: u64) -> Bool {
    TABLES.lock().remove(&table).is_some() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CopyAcceleratorTableW(
    table: u64,
    target: *mut Accelerator,
    capacity: i32,
) -> i32 {
    let tables = TABLES.lock();
    let Some(table) = tables.get(&table) else {
        return 0;
    };
    if target.is_null() {
        return table.len() as i32;
    }
    let count = table.len().min(capacity.max(0) as usize);
    unsafe { core::ptr::copy_nonoverlapping(table.as_ptr(), target, count) };
    count as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateAcceleratorW(
    window: u64,
    table: u64,
    message: *const Message,
) -> i32 {
    const VIRTUAL_KEY: u8 = 1;
    const SHIFT: u8 = 4;
    const CONTROL: u8 = 8;
    const ALT: u8 = 0x10;
    let message = unsafe { &*message };
    let by_key = match message.message {
        wm::KEY_DOWN | wm::SYSTEM_KEY_DOWN => true,
        wm::CHAR | wm::SYSTEM_CHAR => false,
        _ => return 0,
    };
    let is_down = |key: i32| input::GetKeyState(key) < 0;
    let mut held = 0;
    for (key, flag) in [(0x10, SHIFT), (0x11, CONTROL), (0x12, ALT)] {
        if is_down(key) {
            held |= flag;
        }
    }
    let matches = |entry: &&Accelerator| {
        let wanted = entry.flags & (SHIFT | CONTROL | ALT);
        entry.key as u64 == message.wparam
            && (entry.flags & VIRTUAL_KEY != 0) == by_key
            && if by_key {
                wanted == held
            } else {
                wanted & ALT == held & ALT
            }
    };
    let found = TABLES
        .lock()
        .get(&table)
        .and_then(|t| t.iter().find(matches).copied());
    let Some(found) = found else {
        return 0;
    };
    // The window never sees the key, and when Alt is released it would think it was pressed on its
    // own.
    remember_alt(false);
    // The one in the high part says it comes from a shortcut.
    send(window, wm::COMMAND, 1 << 16 | found.command as u64, 0);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateAcceleratorA(
    window: u64,
    table: u64,
    message: *const Message,
) -> i32 {
    unsafe { TranslateAcceleratorW(window, table, message) }
}

pub fn register(instance: u64) {
    let class = class::ClassEx {
        size: size_of::<class::ClassEx>() as u32,
        style: 0,
        procedure: Some(procedure),
        class_extra: 0,
        window_extra: 16,
        instance,
        icon: 0,
        cursor: crate::icon::cursor(cursor::ARROW),
        background: 0,
        menu: 0,
        name: 0,
        small_icon: 0,
    };
    class::add(&class, CLASS.encode_utf16().collect(), false);
}
