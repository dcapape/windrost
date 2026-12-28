//! The browser that a program embeds in its window (`IExplorerBrowser`): one view after another,
//! with the folders that have been visited.

use super::native::*;
use super::{Settings, VIEW, entries, mode};
use crate::class::done;
use crate::folder::{FOLDER, FOLDER_2, list_of, of_list};
use crate::info::shell_attributes;
use crate::item::SHGetIDListFromObject;
use crate::items::{content, elements, resolve};
use crate::object::{Object, Table, guid, interface, method};
use crate::owned::{Owned, Part, ask, id_bytes, part_query};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, FILE_NOT_FOUND, S_FALSE, S_OK};
use alloc::vec::Vec;
use core::cell::{Cell, RefCell};
use core::ptr;

const EXPLORER: u128 = 0xDFD3B6B5_C10C_4BE9_85F6_A66969F402F6;
const WINDOW: u128 = interface(0x114);
const BROWSER: u128 = interface(0x214E2);
const SERVICES: u128 = 0x6D5140C1_7436_11CE_8034_00AA006009FA;
const WITH_SITE: u128 = 0xFC4801A3_2BA9_11CF_A229_00AA003D7352;
const INPUT: u128 = 0x68284FAA_6A48_11D0_8C78_00C04FD918B4;
const EVENTS: u128 = 0x361BBDC7_E6EE_4E13_BE58_58E2240C810F;

const CLASS: &str = "ExplorerBrowserControl";
const CANCELLED: i32 = 0x8007_04C7_u32 as i32;

struct Browser {
    window: Cell<u64>,
    view: RefCell<Owned>,
    view_window: Cell<u64>,
    /// The lists that have been visited, without the final zeros, and which one is current.
    visited: RefCell<Vec<Vec<u8>>>,
    at: Cell<usize>,
    settings: Cell<Settings>,
    options: Cell<u32>,
    listeners: RefCell<Vec<(u32, Owned)>>,
    next: Cell<u32>,
    site: RefCell<Owned>,
}

type This = Object<Browser>;

static TABLE: Table<18> = Table([
    query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    begin as *const (),
    destroy as *const (),
    set_area as *const (),
    done as *const (), // SetPropertyBag
    done as *const (), // SetEmptyText
    set_settings as *const (),
    advise as *const (),
    unadvise as *const (),
    set_options as *const (),
    options as *const (),
    browse_list as *const (),
    browse_object as *const (),
    fill_from as *const (),
    remove_all as *const (),
    current_view as *const (),
]);

static BROWSER_TABLE: Table<18> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    host_window as *const (),
    done as *const (),   // ContextSensitiveHelp
    refuse as *const (), // InsertMenusSB
    refuse as *const (), // SetMenuSB
    refuse as *const (), // RemoveMenusSB
    done as *const (),   // SetStatusTextSB
    done as *const (),   // EnableModelessSB
    host_key as *const (),
    host_browse as *const (),
    host_stream as *const (),
    host_control as *const (),
    host_send as *const (),
    host_view as *const (),
    done as *const (),   // OnViewWindowActive
    refuse as *const (), // SetToolbarItems
]);

static SERVICES_TABLE: Table<4> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    service as *const (),
]);

static SITE_TABLE: Table<5> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    set_site as *const (),
    site as *const (),
]);

static INPUT_TABLE: Table<6> = Table([
    part_query as *const (),
    Part::add_reference as *const (),
    Part::release as *const (),
    activate as *const (),
    has_focus as *const (),
    host_accelerator as *const (),
]);

/// For `CoCreateInstance`.
pub unsafe extern "system" fn create(_: u64, id: *const u8, target: *mut u64) -> i32 {
    let browser = Browser {
        window: Cell::new(0),
        view: RefCell::new(Owned(0)),
        view_window: Cell::new(0),
        visited: RefCell::new(Vec::new()),
        at: Cell::new(0),
        settings: Cell::new(Settings {
            mode: mode::DETAILS,
            flags: 0,
        }),
        options: Cell::new(0),
        listeners: RefCell::new(Vec::new()),
        next: Cell::new(1),
        site: RefCell::new(Owned(0)),
    };
    unsafe { crate::item::hand_over(This::create(&TABLE, browser), id, target) }
}

unsafe fn own<'a>(this: u64) -> &'a Browser {
    &unsafe { This::at(this) }.data
}

/// The browser that something is part of.
unsafe fn whole<'a>(part: u64) -> (u64, &'a Browser) {
    unsafe {
        let this = Part::at(part).data.0;
        (this, own(this))
    }
}

unsafe extern "system" fn query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let whole = Owned::new(this);
        *target = match guid(id) {
            WINDOW | BROWSER => Part::create(&BROWSER_TABLE, whole),
            SERVICES => Part::create(&SERVICES_TABLE, whole),
            WITH_SITE => Part::create(&SITE_TABLE, whole),
            INPUT => Part::create(&INPUT_TABLE, whole),
            _ => return crate::object::query(this, id, target, &[EXPLORER]),
        };
    }
    S_OK
}

extern "system" fn refuse(_: u64) -> i32 {
    E_NOTIMPL
}

// --- The window ---

unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    const DATA: i32 = -21;
    unsafe {
        if message == wm::NC_CREATE {
            SetWindowLongPtrW(window, DATA, *(l as *const u64));
        }
        let this = GetWindowLongPtrW(window, DATA);
        if this == 0 {
            return DefWindowProcW(window, message, w, l);
        }
        let browser = own(this);
        match message {
            wm::SIZE => {
                let (width, height) = (l as u16 as i32, (l >> 16) as u16 as i32);
                MoveWindow(browser.view_window.get(), 0, 0, width, height, 1);
                return 0;
            }
            wm::SET_FOCUS => {
                SetFocus(browser.view_window.get());
                return 0;
            }
            wm::ERASE if browser.view_window.get() != 0 => return 1,
            wm::NC_DESTROY => {
                browser.window.set(0);
                SetWindowLongPtrW(window, DATA, 0);
            }
            _ => {}
        }
        DefWindowProcW(window, message, w, l)
    }
}

unsafe extern "system" fn begin(
    this: u64,
    parent: u64,
    area: *const Rect,
    settings: *const Settings,
) -> i32 {
    const STYLE: u32 = 0x4000_0000 | 0x1000_0000 | 0x400_0000 | 0x200_0000;
    const WHITE: u64 = 6;
    unsafe {
        let browser = own(this);
        if browser.window.get() != 0 {
            return E_FAIL;
        }
        if let Some(settings) = settings.as_ref() {
            browser.settings.set(*settings);
        }
        let area = area.as_ref().copied().unwrap_or_default();
        let name = terminated(&wide(CLASS));
        let class = Class {
            size: size_of::<Class>() as u32,
            procedure: Some(procedure),
            cursor: LoadCursorW(0, 32512),
            back: WHITE,
            name: name.as_ptr() as u64,
            ..Class::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            0,
            name.as_ptr(),
            ptr::null(),
            STYLE,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            parent,
            0,
            0,
            this,
        );
        browser.window.set(window);
        if window == 0 { E_FAIL } else { S_OK }
    }
}

unsafe extern "system" fn destroy(this: u64) -> i32 {
    unsafe {
        let browser = own(this);
        let _alive = Owned::new(this);
        leave_view(browser);
        let window = browser.window.get();
        if window != 0 {
            DestroyWindow(window);
        }
        let listeners = browser.listeners.take();
        let site = browser.site.replace(Owned(0));
        drop((listeners, site));
    }
    S_OK
}

/// Removes the current view.
unsafe fn leave_view(browser: &Browser) {
    type Simple = unsafe extern "system" fn(u64) -> i32;
    let old = browser.view.replace(Owned(0));
    browser.view_window.set(0);
    if old.0 != 0 {
        unsafe {
            method::<Simple>(old.0, 13)(old.0);
            method::<Simple>(old.0, 10)(old.0);
        }
    }
}

/// The position may go in a group of windows that move together: here it is moved right away. Since
/// it does not fit in a register, the position arrives by address.
unsafe extern "system" fn set_area(this: u64, _group: *mut u64, area: *const Rect) -> i32 {
    unsafe {
        let area = *area;
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        match MoveWindow(
            own(this).window.get(),
            area.left,
            area.top,
            width,
            height,
            1,
        ) {
            0 => E_FAIL,
            _ => S_OK,
        }
    }
}

unsafe extern "system" fn set_settings(this: u64, settings: *const Settings) -> i32 {
    unsafe {
        let Some(settings) = settings.as_ref() else {
            return E_INVALIDARG;
        };
        let browser = own(this);
        browser.settings.set(*settings);
        let view = browser.view.borrow().clone();
        match ask(view.0, super::FOLDER_VIEW) {
            Some(view) => {
                type SetMode = unsafe extern "system" fn(u64, u32) -> i32;
                method::<SetMode>(view.0, 4)(view.0, settings.mode)
            }
            None => S_OK,
        }
    }
}

unsafe extern "system" fn set_options(this: u64, options: u32) -> i32 {
    unsafe { own(this) }.options.set(options);
    S_OK
}

unsafe extern "system" fn options(this: u64, target: *mut u32) -> i32 {
    unsafe { *target = own(this).options.get() };
    S_OK
}

/// The absolute lists of whatever is in an object: data, several things, those of a folder or a
/// single one.
unsafe fn lists_in(thing: u64) -> Result<Vec<Vec<u8>>, i32> {
    type Count = unsafe extern "system" fn(u64, *mut u32) -> i32;
    type At = unsafe extern "system" fn(u64, u32, *mut u64) -> i32;
    type Next = unsafe extern "system" fn(u64, u32, *mut u64, *mut u32) -> i32;
    const ARRAY: u128 = 0xB63EA76D_1F85_456F_A19C_48159EFA858B;
    const ITEMS: u128 = 0x70629033_E363_4A28_A567_0DB78006E6D7;
    const LISTS: u128 = interface(0x214F2);
    unsafe {
        if ask(thing, FOLDER).is_some() {
            let own = list_of(thing).ok_or(E_INVALIDARG)?;
            let found = entries::list(thing, 0, false)?;
            return Ok(found
                .iter()
                .map(|one| [&own[..], &one.id].concat())
                .collect());
        }
        let mut array = ask(thing, ARRAY).unwrap_or(Owned(0));
        if array.0 == 0 && ask(thing, crate::data::DATA_OBJECT).is_some() {
            let id = id_bytes(ARRAY);
            let mut made = 0;
            let make = crate::item::SHCreateShellItemArrayFromDataObject;
            match make(thing, id.as_ptr(), &mut made) {
                S_OK => array = Owned(made),
                status => return Err(status),
            }
        }
        let mut all = Vec::new();
        if array.0 != 0 {
            let mut count = 0;
            method::<Count>(array.0, 7)(array.0, &mut count);
            for at in 0..count {
                let mut item = 0;
                let status = method::<At>(array.0, 8)(array.0, at, &mut item);
                if status < 0 {
                    return Err(status);
                }
                all.push(crate::results::list_of(Owned(item).0)?);
            }
            return Ok(all);
        }
        // One by one, as `IShellItem` or as a list.
        let (list, is_item) = match (ask(thing, ITEMS), ask(thing, LISTS)) {
            (Some(items), _) => (items, true),
            (_, Some(lists)) => (lists, false),
            _ => return Ok([crate::results::list_of(thing)?].into()),
        };
        let (mut one, mut count) = (0, 0);
        while method::<Next>(list.0, 3)(list.0, 1, &mut one, &mut count) == S_OK && one != 0 {
            if is_item {
                all.push(crate::results::list_of(Owned(one).0)?);
            } else {
                let one = one as *mut u8;
                all.push(content(one).to_vec());
                free(one);
            }
            one = 0;
        }
        Ok(all)
    }
}

/// Shows together things from anywhere. Without anything, an empty folder that the program will
/// fill (`IResultsFolder`).
unsafe extern "system" fn fill_from(this: u64, thing: u64, flags: u32) -> i32 {
    type Select = unsafe extern "system" fn(u64, *const u8, u32) -> i32;
    /// Go to where it is, and select it.
    const SELECT: u32 = 0x100;
    unsafe {
        let all = match thing {
            0 => Vec::new(),
            thing => match lists_in(thing) {
                Ok(all) => all,
                Err(status) => return status,
            },
        };
        if flags & SELECT == 0 {
            let folder = Owned(crate::results::new(all));
            return show(this, &folder, &[]);
        }
        let last = |list: &[u8]| elements(list).last().map_or(0, <[u8]>::len);
        let parent = |list: &[u8]| list[..list.len() - last(list)].to_vec();
        let Some(first) = all.first().map(|list| parent(list)) else {
            return E_INVALIDARG;
        };
        let status = browse_list(this, entries::whole(&first).as_ptr(), 0);
        if status < 0 {
            return status;
        }
        let view = own(this).view.borrow().clone();
        let mut how = super::choice::SELECT | super::choice::ONLY | super::choice::SHOW;
        for list in all.iter().filter(|list| parent(list) == first) {
            let child = entries::whole(&list[first.len()..]);
            method::<Select>(view.0, 14)(view.0, child.as_ptr(), how);
            how &= !super::choice::ONLY;
        }
    }
    S_OK
}

/// Only what has been filled by hand is emptied.
unsafe extern "system" fn remove_all(this: u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    const UNEXPECTED: i32 = 0x8000_FFFF_u32 as i32;
    unsafe {
        let view = own(this).view.borrow().clone();
        let Some(view) = ask(view.0, super::FOLDER_VIEW) else {
            return UNEXPECTED;
        };
        let (mut folder, id) = (0, id_bytes(FOLDER));
        let status = method::<Query>(view.0, 5)(view.0, id.as_ptr(), &mut folder);
        if status < 0 {
            return status;
        }
        match crate::results::empty(Owned(folder).0) {
            true => S_OK,
            false => UNEXPECTED,
        }
    }
}

unsafe extern "system" fn current_view(this: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    if target.is_null() || id.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let view = own(this).view.borrow().clone();
        match view.0 {
            0 => E_FAIL,
            view => method::<Query>(view, 0)(view, id, target),
        }
    }
}

// --- The notifications ---

unsafe extern "system" fn advise(this: u64, listener: u64, target: *mut u32) -> i32 {
    unsafe {
        let Some(listener) = ask(listener, EVENTS) else {
            return E_INVALIDARG;
        };
        let browser = own(this);
        let number = browser.next.replace(browser.next.get() + 1);
        browser.listeners.borrow_mut().push((number, listener));
        if !target.is_null() {
            *target = number;
        }
    }
    S_OK
}

unsafe extern "system" fn unadvise(this: u64, number: u32) -> i32 {
    let browser = unsafe { own(this) };
    let at = {
        let listeners = browser.listeners.borrow();
        listeners.iter().position(|(known, _)| *known == number)
    };
    match at {
        Some(at) => {
            let removed = browser.listeners.borrow_mut().swap_remove(at);
            drop(removed);
            S_OK
        }
        None => E_INVALIDARG,
    }
}

/// Notifies everyone. Returns whether none of them objects.
unsafe fn tell(browser: &Browser, event: usize, value: u64) -> bool {
    type Tell = unsafe extern "system" fn(u64, u64) -> i32;
    let listeners = browser.listeners.borrow().clone();
    listeners.iter().fold(true, |all, (_, listener)| {
        (unsafe { method::<Tell>(listener.0, event)(listener.0, value) }) >= 0 && all
    })
}

mod event {
    pub const PENDING: usize = 3;
    pub const VIEW: usize = 4;
    pub const COMPLETE: usize = 5;
    pub const FAILED: usize = 6;
}

// --- Going to a folder ---

/// Shows a folder. The list goes without the final zeros.
unsafe fn show(this: u64, folder: &Owned, list: &[u8]) -> i32 {
    type Get = unsafe extern "system" fn(u64, u64, *const u8, *mut u64) -> i32;
    type Create =
        unsafe extern "system" fn(u64, u64, *const Settings, u64, *const Rect, *mut u64) -> i32;
    type Activate = unsafe extern "system" fn(u64, u32) -> i32;
    const NO_FOCUS: u32 = 1;
    const WITH_FOCUS: u32 = 2;
    unsafe {
        let browser = own(this);
        let _alive = Owned::new(this);
        let window = browser.window.get();
        if window == 0 {
            return E_FAIL;
        }
        let pidl = entries::whole(list);
        let pidl = pidl.as_ptr() as u64;
        if !tell(browser, event::PENDING, pidl) {
            tell(browser, event::FAILED, pidl);
            return CANCELLED;
        }
        let mut view = 0;
        let id = id_bytes(VIEW);
        let status = method::<Get>(folder.0, 8)(folder.0, window, id.as_ptr(), &mut view);
        if status < 0 {
            tell(browser, event::FAILED, pidl);
            return status;
        }
        let view = Owned(view);
        let old_window = browser.view_window.get();
        let had_focus = old_window != 0 && IsChild(old_window, GetFocus()) != 0;
        // The current one says how the next one should be displayed.
        let old = browser.view.borrow().clone();
        if old.0 != 0 {
            type Current = unsafe extern "system" fn(u64, *mut Settings) -> i32;
            let mut settings = browser.settings.get();
            method::<Current>(old.0, 11)(old.0, &mut settings);
            browser.settings.set(settings);
        }
        let (mut area, mut view_window) = (Rect::default(), 0);
        GetClientRect(window, &mut area);
        let host = Owned(Part::create(&BROWSER_TABLE, Owned::new(this)));
        let settings = browser.settings.get();
        let status =
            method::<Create>(view.0, 9)(view.0, old.0, &settings, host.0, &area, &mut view_window);
        drop(old);
        if status < 0 {
            tell(browser, event::FAILED, pidl);
            return status;
        }
        leave_view(browser);
        browser.view_window.set(view_window);
        *browser.view.borrow_mut() = view.clone();
        tell(browser, event::VIEW, view.0);
        let how = if had_focus { WITH_FOCUS } else { NO_FOCUS };
        method::<Activate>(view.0, 7)(view.0, how);
        tell(browser, event::COMPLETE, pidl);
    }
    S_OK
}

/// Goes to a list, if it is a folder that exists.
unsafe fn go(this: u64, list: &[u8]) -> i32 {
    const FOLDER_BIT: u32 = 0x2000_0000;
    let place = unsafe { resolve(entries::whole(list).as_ptr()) };
    match place {
        Some(crate::items::Place::Path(path)) if !crate::paths::exists(&path) => FILE_NOT_FOUND,
        Some(place) if shell_attributes(&place) & FOLDER_BIT != 0 => unsafe {
            show(this, &Owned(of_list(list)), list)
        },
        _ => E_INVALIDARG,
    }
}

unsafe extern "system" fn browse_list(this: u64, list: *const u8, how: u32) -> i32 {
    const RELATIVE: u32 = 0x1000;
    const PARENT: u32 = 0x2000;
    const BACK: u32 = 0x4000;
    const FORWARD: u32 = 0x8000;
    const ONLY_ONCE: u32 = 1;
    unsafe {
        let browser = own(this);
        if browser.options.get() & ONLY_ONCE != 0 && browser.view.borrow().0 != 0 {
            return CANCELLED;
        }
        let (visited, at) = (browser.visited.borrow().clone(), browser.at.get());
        if how & (BACK | FORWARD) != 0 {
            let to = match how & BACK {
                0 => at + 1,
                _ => at.wrapping_sub(1),
            };
            let Some(list) = visited.get(to) else {
                return E_FAIL;
            };
            let status = go(this, list);
            if status >= 0 {
                browser.at.set(to);
            }
            return status;
        }
        let current = visited.get(at).map_or(&[][..], |list| &list[..]);
        let wanted = if how & PARENT != 0 {
            let Some(last) = elements(current).last() else {
                return E_FAIL;
            };
            current[..current.len() - last.len()].to_vec()
        } else if how & RELATIVE != 0 {
            [current, content(list)].concat()
        } else {
            content(list).to_vec()
        };
        let status = go(this, &wanted);
        if status >= 0 {
            remember(browser, wanted);
        }
        status
    }
}

/// Records the current location. What was ahead is forgotten.
fn remember(browser: &Browser, list: Vec<u8>) {
    let mut visited = browser.visited.borrow_mut();
    let at = browser.at.get();
    if visited.get(at) == Some(&list) {
        return;
    }
    visited.truncate(at + 1);
    visited.push(list);
    browser.at.set(visited.len() - 1);
}

/// A folder or anything that can say which one it is.
unsafe extern "system" fn browse_object(this: u64, object: u64, how: u32) -> i32 {
    unsafe {
        if object == 0 {
            return browse_list(this, ptr::null(), how);
        }
        let folder = match ask(object, FOLDER_2) {
            Some(folder) => Some(folder),
            None => ask(object, FOLDER),
        };
        if let Some(folder) = folder {
            let list = list_of(folder.0).unwrap_or_default();
            let status = show(this, &folder, &list);
            if status >= 0 {
                remember(own(this), list);
            }
            return status;
        }
        let mut list = ptr::null_mut();
        let status = SHGetIDListFromObject(object, &mut list);
        if status < 0 {
            return status;
        }
        let status = browse_list(this, list, how);
        free(list);
        status
    }
}

// --- `IShellBrowser`, what the view asks of it ---

unsafe extern "system" fn host_window(this: u64, target: *mut u64) -> i32 {
    unsafe { *target = whole(this).1.window.get() };
    S_OK
}

extern "system" fn host_key(_: u64, _message: u64, _id: u16) -> i32 {
    S_FALSE
}

unsafe extern "system" fn host_browse(this: u64, list: *const u8, how: u32) -> i32 {
    unsafe { browse_list(whole(this).0, list, how) }
}

unsafe extern "system" fn host_stream(_: u64, _access: u32, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

unsafe extern "system" fn host_control(_: u64, _which: u32, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    E_NOTIMPL
}

extern "system" fn host_send(_: u64, _which: u32, _: u32, _: u64, _: u64, _: u64) -> i32 {
    E_NOTIMPL
}

unsafe extern "system" fn host_view(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let id = id_bytes(VIEW);
        current_view(whole(this).0, id.as_ptr(), target)
    }
}

// --- The other parts ---

/// What does not belong to the browser itself is asked of the program.
unsafe extern "system" fn service(
    this: u64,
    wanted: *const u8,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    type Service = unsafe extern "system" fn(u64, *const u8, *const u8, *mut u64) -> i32;
    const TOP: u128 = 0x4C96BE40_915C_11CF_99D3_00AA004AE837;
    if wanted.is_null() || id.is_null() || target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let (explorer, browser) = whole(this);
        if matches!(guid(wanted), BROWSER | TOP | EXPLORER) {
            return query(explorer, id, target);
        }
        let site = browser.site.borrow().clone();
        match ask(site.0, SERVICES) {
            Some(site) => method::<Service>(site.0, 3)(site.0, wanted, id, target),
            None => E_NOTIMPL,
        }
    }
}

unsafe extern "system" fn set_site(this: u64, site: u64) -> i32 {
    unsafe {
        let new = Owned::new(site);
        let old = whole(this).1.site.replace(new);
        drop(old);
    }
    S_OK
}

unsafe extern "system" fn site(this: u64, id: *const u8, target: *mut u64) -> i32 {
    type Query = unsafe extern "system" fn(u64, *const u8, *mut u64) -> i32;
    unsafe {
        *target = 0;
        let site = whole(this).1.site.borrow().clone();
        match site.0 {
            0 => E_FAIL,
            site => method::<Query>(site, 0)(site, id, target),
        }
    }
}

unsafe extern "system" fn activate(this: u64, on: i32, _message: u64) -> i32 {
    if on != 0 {
        unsafe { SetFocus(whole(this).1.view_window.get()) };
    }
    S_OK
}

unsafe extern "system" fn has_focus(this: u64) -> i32 {
    unsafe {
        let window = whole(this).1.window.get();
        if IsChild(window, GetFocus()) != 0 {
            S_OK
        } else {
            S_FALSE
        }
    }
}

unsafe extern "system" fn host_accelerator(this: u64, message: u64) -> i32 {
    type Key = unsafe extern "system" fn(u64, u64) -> i32;
    unsafe {
        let view = whole(this).1.view.borrow().clone();
        match view.0 {
            0 => S_FALSE,
            view => method::<Key>(view, 5)(view, message),
        }
    }
}
