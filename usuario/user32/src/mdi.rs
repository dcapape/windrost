//! Windows with others inside (MDI): the one that contains them, of the class `MDIClient`, and what
//! the main one and the inner ones do on their own.

use crate::default::{DefWindowProcA, DefWindowProcW};
use crate::frame::command;
use crate::menu::{
    AppendMenuW, CheckMenuItem, DrawMenuBar, GetMenu, GetMenuItemCount, RemoveMenu, SetMenu,
};
use crate::message::send;
use crate::native::*;
use crate::notice::SetFocus;
use crate::text::{units, wide};
use crate::window::{
    self, CreateStruct, CreateWindowExW, DestroyWindow, IsWindow, MinMax, SetWindowPos, ShowWindow,
    swp, with,
};
use crate::{Bool, FALSE, TRUE};
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::user::Lock;

pub const CLASS: &str = "MDIClient";
/// `WS_EX_MDICHILD`.
pub const EX_CHILD: u32 = 0x40;

mod order {
    pub const CREATE: u32 = 0x220;
    pub const DESTROY: u32 = 0x221;
    pub const ACTIVATE: u32 = 0x222;
    pub const RESTORE: u32 = 0x223;
    pub const NEXT: u32 = 0x224;
    pub const MAXIMIZE: u32 = 0x225;
    pub const TILE: u32 = 0x226;
    pub const CASCADE: u32 = 0x227;
    pub const ARRANGE_ICONS: u32 = 0x228;
    pub const GET_ACTIVE: u32 = 0x229;
    pub const SET_MENU: u32 = 0x230;
    pub const REFRESH_MENU: u32 = 0x234;
}

/// What is known about each window with others inside.
#[derive(Default)]
struct Client {
    active: u64,
    /// The number of the first inner one; the rest follow.
    first_id: u32,
    made: i32,
    /// The menu where they are listed, and how many of its items there are now.
    menu: u64,
    listed: i32,
    /// The buttons added to the bar when the inner one is maximized.
    has_buttons: bool,
    /// The title of the main one, without that of the inner one.
    title: Option<Vec<u16>>,
}

static CLIENTS: Lock<BTreeMap<u64, Client>> = Lock::new(BTreeMap::new());

fn change<T>(client: u64, action: impl FnOnce(&mut Client) -> T) -> Option<T> {
    CLIENTS.lock().get_mut(&client).map(action)
}

/// `MDICREATESTRUCTW`.
#[repr(C)]
pub struct Document {
    class: u64,
    title: u64,
    owner: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    style: u32,
    parameter: u64,
}

impl Document {
    /// The same, with the texts in another form. The second value is those texts.
    pub unsafe fn widened(address: u64) -> (Self, [Vec<u16>; 2]) {
        // SAFETY: the sender of the message guarantees it.
        unsafe {
            let given = (address as *const Self).read_unaligned();
            let (class_text, class) = crate::desktop::wide_name(given.class);
            let title_text = wide(given.title as *const u8);
            let title = match title_text.is_empty() {
                true => 0,
                false => title_text.as_ptr() as u64,
            };
            let texts = [class_text, title_text];
            let document = Self {
                class,
                title,
                ..given
            };
            (document, texts)
        }
    }
}

fn active(client: u64) -> u64 {
    let active = change(client, |client| client.active).unwrap_or(0);
    if active != 0 && info(active).is_some_and(|info| info.parent == client) {
        active
    } else {
        0
    }
}

fn is_maximized(window: u64) -> bool {
    info(window).is_some_and(|info| info.style & ws::MAXIMIZED != 0)
}

/// Where the next one falls, cascading, and at what size.
fn staggered(client: u64, at: i32) -> Rect {
    const STEP: i32 = crate::frame::CAPTION + crate::frame::THICK;
    let area = info(client).map_or(Rect::default(), |info| info.client);
    let (width, height) = (area.width(), area.height());
    let steps = (height / 3 / STEP).max(1);
    let corner = at % steps * STEP;
    Rect::sized(corner, corner, width * 3 / 4, height * 3 / 4)
}

/// What must be known about one that is being created inside.
pub struct Created {
    pub style: u32,
    pub area: [i32; 4],
    document: Document,
}

impl Created {
    /// From what the program has requested, gives the styles and the place that correspond to it.
    pub fn new(
        client: u64,
        (class, title, owner): (u64, u64, u64),
        style: u32,
        [x, y, width, height]: [i32; 4],
        parameter: u64,
    ) -> Self {
        const ALL_STYLES: u32 = 1;
        const DEFAULT: i32 = i32::MIN;
        const ALWAYS: u32 = style::CHILD | ws::CLIP_SIBLINGS | 0x0200_0000;
        const FRAMED: u32 =
            ws::CAPTION | ws::SYSTEM_MENU | ws::THICK_FRAME | ws::MINIMIZE_BOX | ws::MAXIMIZE_BOX;
        let chosen = info(client).is_some_and(|info| info.style & ALL_STYLES != 0);
        let style = match chosen {
            true => style | ALWAYS,
            false => style & !ws::POPUP | ALWAYS | FRAMED | style::VISIBLE,
        };
        let next = |client: &mut Client| {
            client.made += 1;
            client.made - 1
        };
        let place = staggered(client, change(client, next).unwrap_or(0));
        let (x, y) = match x {
            DEFAULT => (place.left, place.top),
            _ => (x, y),
        };
        let (width, height) = match width {
            DEFAULT | 0 => (place.width(), place.height()),
            _ => (
                width,
                if height == DEFAULT {
                    place.height()
                } else {
                    height
                },
            ),
        };
        Self {
            style,
            area: [x, y, width, height],
            document: Document {
                class,
                title,
                owner,
                x,
                y,
                width,
                height,
                style,
                parameter,
            },
        }
    }

    /// What the window receives when it is created.
    pub fn parameter(&self) -> u64 {
        &raw const self.document as u64
    }

    /// The number that corresponds to it: the first one that no other has.
    pub fn id(client: u64) -> u64 {
        let first = change(client, |client| client.first_id).unwrap_or(0) as u64;
        let used: Vec<u64> = children(client)
            .into_iter()
            .filter_map(|child| with(child, |child| child.id))
            .collect();
        let free = (first..).find(|id| !used.contains(id));
        free.unwrap_or(first)
    }

    /// It is now created: it is the active one.
    pub fn done(client: u64, window: u64) {
        if change(client, |_| ()).is_none() || IsWindow(window) == FALSE {
            return;
        }
        activate(client, window);
        list(client);
    }
}

/// Brings one of the inner ones to the front, or none if it is zero.
fn activate(client: u64, window: u64) {
    let old = active(client);
    if old == window {
        return;
    }
    let was_maximized = is_maximized(old);
    change(client, |client| client.active = window);
    if old != 0 {
        send(old, wm::NC_ACTIVATE, 0, 0);
        send(old, order::ACTIVATE, old, window);
    }
    if window != 0 {
        if was_maximized && !is_maximized(window) {
            ShowWindow(window, 3);
        }
        SetWindowPos(window, 0, 0, 0, 0, 0, swp::NO_SIZE | swp::NO_MOVE);
        send(window, wm::NC_ACTIVATE, 1, 0);
        send(window, order::ACTIVATE, old, window);
        if was_maximized && is_maximized(old) {
            ShowWindow(old, 4);
        }
        let focus = state().focus;
        if focus != window && window::IsChild(window, focus) == FALSE {
            SetFocus(window);
        }
    }
    check(client);
    decorate(client);
}

/// A window has been clicked: if it is inside one of these, activates it.
pub fn clicked(window: u64) {
    if CLIENTS.lock().is_empty() {
        return;
    }
    let mut window = window;
    while let Some(info) = info(window).filter(|info| info.parent != 0) {
        if change(info.parent, |_| ()).is_some() {
            return activate(info.parent, window);
        }
        window = info.parent;
    }
}

fn next(client: u64, from: u64, backwards: bool) {
    let all = children(client);
    let from = if from == 0 { active(client) } else { from };
    let Some(at) = all.iter().position(|&child| child == from) else {
        return;
    };
    let usable = |&&child: &&u64| {
        info(child).is_some_and(|info| {
            info.style & style::VISIBLE != 0 && info.style & style::DISABLED == 0
        })
    };
    // Forward goes to the one underneath, and this one moves to the bottom.
    let found = match backwards {
        false => all[at + 1..].iter().chain(&all[..at]).find(usable),
        true => all[..at]
            .iter()
            .rev()
            .chain(all[at + 1..].iter().rev())
            .find(usable),
    };
    if let Some(&found) = found {
        if !backwards {
            const BOTTOM: u64 = 1;
            let keep = swp::NO_SIZE | swp::NO_MOVE | swp::NO_ACTIVATE;
            SetWindowPos(from, BOTTOM, 0, 0, 0, 0, keep);
        }
        activate(client, found);
    }
}

fn destroy(client: u64, window: u64) {
    if active(client) == window {
        next(client, window, false);
        if active(client) == window {
            activate(client, 0);
        }
    }
    DestroyWindow(window);
    list(client);
    decorate(client);
}

/// Those that are visible and not minimized, from bottom to top.
fn arranged(client: u64) -> Vec<u64> {
    let mut all = children(if client == window::DESKTOP { 0 } else { client });
    all.retain(|&child| {
        info(child).is_some_and(|info| {
            let hidden = info.style & (style::MINIMIZED | style::DISABLED) != 0;
            info.visible != 0 && !hidden && info.owner == 0
        })
    });
    all.reverse();
    all
}

fn place(window: u64, area: &Rect) {
    if is_maximized(window) {
        ShowWindow(window, 4);
    }
    let (width, height) = (area.width(), area.height());
    let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
    SetWindowPos(window, 0, area.left, area.top, width, height, flags);
}

fn cascade(client: u64, windows: &[u64]) {
    for (at, &window) in windows.iter().enumerate() {
        place(window, &staggered(client, at as i32));
    }
}

/// In a grid: horizontally there are more rows than columns, and vertically the other way around.
fn tile(area: &Rect, windows: &[u64], horizontally: bool) {
    let count = windows.len() as i32;
    if count == 0 {
        return;
    }
    let short = count.isqrt();
    let (width, height) = (area.width(), area.height());
    let mut at = 0;
    for line in 0..short {
        // The last ones get one more.
        let along = count / short + (line >= short - count % short) as i32;
        for cell in 0..along {
            let edge = |size: i32, part: i32, parts: i32| size * part / parts;
            let (across, down) = match horizontally {
                true => (
                    [edge(width, line, short), edge(width, line + 1, short)],
                    [edge(height, cell, along), edge(height, cell + 1, along)],
                ),
                false => (
                    [edge(width, cell, along), edge(width, cell + 1, along)],
                    [edge(height, line, short), edge(height, line + 1, short)],
                ),
            };
            let area =
                Rect::new(across[0], down[0], across[1], down[1]).offset(area.left, area.top);
            place(windows[at], &area);
            at += 1;
        }
    }
}

fn title_of(window: u64) -> Vec<u16> {
    window::kernel_text(window, false).unwrap_or_default()
}

/// Removes from the menu the ones it listed and adds the ones there are.
fn list(client: u64) {
    const BY_POSITION: u32 = 0x400;
    const SEPARATOR: u32 = 0x800;
    const MOST: usize = 9;
    let taken = change(client, |client| {
        (
            client.menu,
            client.first_id,
            core::mem::take(&mut client.listed),
        )
    });
    let Some((menu, first_id, listed)) = taken.filter(|(menu, ..)| *menu != 0) else {
        return;
    };
    for _ in 0..listed {
        let last = GetMenuItemCount(menu) - 1;
        if last >= 0 {
            RemoveMenu(menu, last as u32, BY_POSITION);
        }
    }
    let mut all: Vec<(u64, u64)> = children(client)
        .into_iter()
        .filter_map(|child| Some((with(child, |child| child.id)?, child)))
        .filter(|(id, _)| *id >= first_id as u64)
        .collect();
    all.sort_unstable();
    all.truncate(MOST);
    if !all.is_empty() {
        // SAFETY: the texts end in a null.
        unsafe {
            AppendMenuW(menu, SEPARATOR, 0, 0);
            for (at, (id, window)) in all.iter().enumerate() {
                let number = alloc::format!("&{} ", at + 1);
                let text: Vec<u16> = number
                    .encode_utf16()
                    .chain(title_of(*window))
                    .chain([0])
                    .collect();
                AppendMenuW(menu, 0, *id, text.as_ptr() as u64);
            }
        }
        change(client, |client| client.listed = all.len() as i32 + 1);
    }
    check(client);
}

/// Checks the active one in the menu.
fn check(client: u64) {
    const CHECKED: u32 = 8;
    let Some(menu) = change(client, |client| client.menu).filter(|&menu| menu != 0) else {
        return;
    };
    let active = active(client);
    for child in children(client) {
        if let Some(id) = with(child, |child| child.id as u32) {
            CheckMenuItem(menu, id, if child == active { CHECKED } else { 0 });
        }
    }
}

/// With the inner one maximized, its buttons go in the bar of the main one, and its title after
/// that of the main one.
fn decorate(client: u64) {
    const AT_RIGHT: u32 = 0x4000;
    const BUTTONS: [(u64, u16); 3] = [
        (command::MINIMIZE, 0x2013),
        (command::RESTORE, 0x2750),
        (command::CLOSE, 0x00D7),
    ];
    let Some(frame) = info(client).map(|info| info.parent) else {
        return;
    };
    let active = active(client);
    let maximized = active != 0 && is_maximized(active);
    let menu = GetMenu(frame);
    let had = change(client, |client| {
        core::mem::replace(&mut client.has_buttons, maximized && menu != 0)
    });
    if menu != 0 && had != Some(maximized) {
        for (id, sign) in BUTTONS {
            match maximized {
                // SAFETY: the text ends in a null.
                true => unsafe {
                    AppendMenuW(menu, AT_RIGHT, id, [sign, 0].as_ptr() as u64);
                },
                false => {
                    RemoveMenu(menu, id as u32, 0);
                }
            }
        }
        DrawMenuBar(frame);
    }
    show_title(frame, client);
}

fn show_title(frame: u64, client: u64) {
    let Some(mut title) = change(client, |client| client.title.clone()).flatten() else {
        return;
    };
    let active = active(client);
    if active != 0 && is_maximized(active) {
        title.extend(" - [".encode_utf16());
        title.extend(title_of(active));
        title.push(b']' as u16);
    }
    if title_of(frame) != title {
        window::set_title(frame, &title);
        crate::frame::refresh(frame);
    }
}

fn set_menu(client: u64, frame_menu: u64, window_menu: u64) -> u64 {
    let Some(frame) = info(client).map(|info| info.parent) else {
        return 0;
    };
    let old = GetMenu(frame);
    if frame_menu != 0 && frame_menu != old {
        // The buttons belong to the menu being removed.
        for id in [command::MINIMIZE, command::RESTORE, command::CLOSE] {
            if change(client, |client| client.has_buttons) == Some(true) {
                RemoveMenu(old, id as u32, 0);
            }
        }
        change(client, |client| client.has_buttons = false);
        SetMenu(frame, frame_menu);
    }
    if window_menu != 0 {
        list_nothing(client);
        change(client, |client| client.menu = window_menu);
        list(client);
    }
    decorate(client);
    old
}

/// Removes from the previous menu the ones it listed.
fn list_nothing(client: u64) {
    const BY_POSITION: u32 = 0x400;
    let taken = change(client, |client| {
        (client.menu, core::mem::take(&mut client.listed))
    });
    let (menu, listed) = taken.unwrap_or_default();
    for _ in 0..listed {
        let last = GetMenuItemCount(menu) - 1;
        if last >= 0 {
            RemoveMenu(menu, last as u32, BY_POSITION);
        }
    }
}

/// Function of the window that contains the others.
pub unsafe extern "system" fn procedure(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    match message {
        wm::NC_CREATE => {
            // SAFETY: it is a `CREATESTRUCTW`, and its data, a `CLIENTCREATESTRUCT` or nothing.
            let given = unsafe {
                let create = &*(lparam as *const CreateStruct);
                (create.parameter as *const (u64, u32)).as_ref()
            };
            let (menu, first_id) = given.copied().unwrap_or((0, 0));
            let client = Client {
                menu,
                first_id,
                ..Client::default()
            };
            CLIENTS.lock().insert(window, client);
        }
        wm::NC_DESTROY => {
            CLIENTS.lock().remove(&window);
        }
        wm::SET_FOCUS => {
            let active = active(window);
            if active != 0 {
                SetFocus(active);
            }
            return 0;
        }
        wm::SIZE => {
            let active = active(window);
            if active != 0 && is_maximized(active) {
                let limits = window::limits(active);
                let (at, size) = (limits.maximized_position, limits.maximized_size);
                let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
                SetWindowPos(active, 0, at.x, at.y, size.x, size.y, flags);
            }
        }
        order::CREATE => {
            // SAFETY: it is an `MDICREATESTRUCTW`.
            return unsafe {
                let given = &*(lparam as *const Document);
                CreateWindowExW(
                    EX_CHILD,
                    given.class,
                    given.title as *const u16,
                    given.style,
                    given.x,
                    given.y,
                    given.width,
                    given.height,
                    window,
                    0,
                    given.owner,
                    given.parameter,
                )
            };
        }
        order::DESTROY => {
            destroy(window, wparam);
            return 0;
        }
        order::ACTIVATE => {
            if info(wparam).is_some_and(|info| info.parent == window) {
                if info(wparam).is_some_and(|info| info.style & style::MINIMIZED != 0) {
                    ShowWindow(wparam, 9);
                }
                activate(window, wparam);
            }
            return 0;
        }
        order::RESTORE | order::MAXIMIZE => {
            ShowWindow(wparam, if message == order::RESTORE { 9 } else { 3 });
            decorate(window);
            return 0;
        }
        order::NEXT => {
            next(window, wparam, lparam != 0);
            return 0;
        }
        order::TILE | order::CASCADE => {
            const HORIZONTALLY: u64 = 1;
            let all = arranged(window);
            let area = info(window).map_or(Rect::default(), |info| {
                Rect::new(0, 0, info.client.width(), info.client.height())
            });
            match message {
                order::CASCADE => cascade(window, &all),
                _ => tile(&area, &all, wparam & HORIZONTALLY != 0),
            }
            decorate(window);
            return 1;
        }
        order::ARRANGE_ICONS => return 0,
        order::GET_ACTIVE => {
            let active = active(window);
            // SAFETY: it is where to store whether it is maximized, or nothing.
            if let Some(maximized) = unsafe { (lparam as *mut Bool).as_mut() } {
                *maximized = is_maximized(active) as Bool;
            }
            return active;
        }
        order::SET_MENU => return set_menu(window, wparam, lparam),
        order::REFRESH_MENU => {
            list(window);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(window, message, wparam, lparam)
}

fn frame_procedure(
    window: u64,
    client: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    narrow: bool,
) -> u64 {
    if client != 0 {
        match message {
            wm::COMMAND => {
                const SYSTEM: u32 = 0xF000;
                let id = wparam as u32 & 0xFFFF;
                let active = active(client);
                let first = change(client, |client| client.first_id).unwrap_or(u32::MAX);
                if id >= SYSTEM {
                    if active != 0 && is_maximized(active) {
                        send(active, wm::SYSTEM_COMMAND, id as u64, lparam);
                    }
                    return 0;
                }
                let same = |&child: &u64| with(child, |child| child.id as u32) == Some(id);
                if id >= first
                    && let Some(child) = children(client).into_iter().find(same)
                {
                    send(client, order::ACTIVATE, child, 0);
                    return 0;
                }
            }
            wm::NC_ACTIVATE => {
                let active = active(client);
                if active != 0 {
                    send(active, wm::NC_ACTIVATE, wparam, lparam);
                }
            }
            wm::SET_FOCUS => {
                SetFocus(client);
                return 0;
            }
            wm::SIZE => {
                window::MoveWindow(client, 0, 0, low(lparam), high(lparam), TRUE);
            }
            wm::SET_TEXT => {
                // SAFETY: it is a text ending in a null.
                let title = unsafe {
                    match narrow {
                        true => {
                            let mut title = wide(lparam as *const u8);
                            title.pop();
                            title
                        }
                        false => units(lparam as *const u16).to_vec(),
                    }
                };
                change(client, |client| client.title = Some(title));
                show_title(window, client);
                return 1;
            }
            _ => {}
        }
    }
    match narrow {
        true => DefWindowProcA(window, message, wparam, lparam),
        false => DefWindowProcW(window, message, wparam, lparam),
    }
}

fn child_procedure(window: u64, message: u32, wparam: u64, lparam: u64, narrow: bool) -> u64 {
    const CHILD_ACTIVATE: u32 = 0x22;
    const NEXT_WINDOW: u64 = 0xF040;
    const PREVIOUS_WINDOW: u64 = 0xF050;
    let client = info(window).map_or(0, |info| info.parent);
    let go = || match narrow {
        true => DefWindowProcA(window, message, wparam, lparam),
        false => DefWindowProcW(window, message, wparam, lparam),
    };
    match message {
        wm::CLOSE => {
            send(client, order::DESTROY, window, 0);
            0
        }
        wm::SET_FOCUS | CHILD_ACTIVATE => {
            activate(client, window);
            go()
        }
        wm::GET_MIN_MAX_INFO => {
            // SAFETY: it is a `MINMAXINFO`.
            let limits = unsafe { &mut *(lparam as *mut MinMax) };
            let Some((outer, own)) = info(client).zip(info(window)) else {
                return go();
            };
            // Exactly its client area is seen: the frame stays outside.
            let mut area = Rect::new(0, 0, outer.client.width(), outer.client.height());
            // SAFETY: the rectangle is our own.
            unsafe { crate::frame::AdjustWindowRectEx(&mut area, own.style, FALSE, own.ex_style) };
            limits.maximized_position = Point {
                x: area.left,
                y: area.top,
            };
            limits.maximized_size = Point {
                x: area.width(),
                y: area.height(),
            };
            limits.maximum.x = limits.maximum.x.max(area.width());
            limits.maximum.y = limits.maximum.y.max(area.height());
            0
        }
        wm::SYSTEM_COMMAND => match wparam & 0xFFF0 {
            NEXT_WINDOW => send(client, order::NEXT, window, 0),
            PREVIOUS_WINDOW => send(client, order::NEXT, window, 1),
            command::MOVE | command::SIZE if is_maximized(window) => 0,
            _ => go(),
        },
        wm::SIZE => {
            decorate(client);
            go()
        }
        wm::SET_TEXT => {
            let done = go();
            list(client);
            decorate(client);
            done
        }
        _ => go(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DefFrameProcW(
    window: u64,
    client: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    frame_procedure(window, client, message, wparam, lparam, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn DefFrameProcA(
    window: u64,
    client: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    frame_procedure(window, client, message, wparam, lparam, true)
}

#[unsafe(no_mangle)]
pub extern "system" fn DefMDIChildProcW(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    child_procedure(window, message, wparam, lparam, false)
}

#[unsafe(no_mangle)]
pub extern "system" fn DefMDIChildProcA(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    child_procedure(window, message, wparam, lparam, true)
}

/// Ctrl+F4 closes the inner one, and Ctrl+F6 or Ctrl+Tab move to another.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn TranslateMDISysAccel(client: u64, message: *const Message) -> Bool {
    const F4: u64 = 0x73;
    const F6: u64 = 0x75;
    // SAFETY: the caller guarantees it.
    let message = unsafe { &*message };
    let held = |key: u64| crate::input::GetKeyState(key as i32) < 0;
    let active = active(client);
    if message.message != wm::KEY_DOWN || active == 0 || !held(key::CONTROL) || held(0x12) {
        return FALSE;
    }
    match message.wparam {
        F4 => send(active, wm::SYSTEM_COMMAND, command::CLOSE, 0),
        F6 | key::TAB => send(client, order::NEXT, active, held(key::SHIFT) as u64),
        _ => return FALSE,
    };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMDIWindowW(
    class: u64,
    title: *const u16,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    client: u64,
    instance: u64,
    parameter: u64,
) -> u64 {
    unsafe {
        CreateWindowExW(
            EX_CHILD, class, title, style, x, y, width, height, client, 0, instance, parameter,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateMDIWindowA(
    class: u64,
    title: *const u8,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    client: u64,
    instance: u64,
    parameter: u64,
) -> u64 {
    unsafe {
        window::CreateWindowExA(
            EX_CHILD, class, title, style, x, y, width, height, client, 0, instance, parameter,
        )
    }
}

/// Minimized ones do not leave an icon to arrange.
#[unsafe(no_mangle)]
pub extern "system" fn ArrangeIconicWindows(_window: u64) -> u32 {
    0
}

/// The given ones, or those a window has inside.
unsafe fn chosen(window: u64, count: u32, given: *const u64) -> Vec<u64> {
    match given.is_null() {
        true => arranged(window),
        // SAFETY: the caller guarantees that there are `count`.
        false => unsafe { core::slice::from_raw_parts(given, count as usize) }.to_vec(),
    }
}

fn area_for(window: u64, area: Option<&Rect>) -> Rect {
    match (area, info(window)) {
        (Some(area), _) => *area,
        (None, Some(info)) => Rect::new(0, 0, info.client.width(), info.client.height()),
        (None, None) => window::work_area(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn TileWindows(
    window: u64,
    how: u32,
    area: *const Rect,
    count: u32,
    given: *const u64,
) -> u16 {
    const HORIZONTALLY: u32 = 1;
    // SAFETY: the caller guarantees it.
    unsafe {
        let all = chosen(window, count, given);
        let area = area_for(window, area.as_ref());
        tile(&area, &all, how & HORIZONTALLY != 0);
        all.len() as u16
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CascadeWindows(
    window: u64,
    _how: u32,
    area: *const Rect,
    count: u32,
    given: *const u64,
) -> u16 {
    const STEP: i32 = crate::frame::CAPTION + crate::frame::THICK;
    // SAFETY: the caller guarantees it.
    unsafe {
        let all = chosen(window, count, given);
        let area = area_for(window, area.as_ref());
        let steps = (area.height() / 3 / STEP).max(1);
        for (at, &window) in all.iter().enumerate() {
            let corner = at as i32 % steps * STEP;
            let (width, height) = (area.width() * 3 / 4, area.height() * 3 / 4);
            let place_at = Rect::sized(area.left + corner, area.top + corner, width, height);
            place(window, &place_at);
        }
        all.len() as u16
    }
}
