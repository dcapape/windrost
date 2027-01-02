//! Windows of the process: creating them, placing them, asking about them and destroying them.

use crate::class::{self, Class};
use crate::dialog::Dialog;
use crate::message::{SendMessageA, SendMessageW, call, exchange, post, send};
use crate::narrow;
use crate::native::*;
use crate::scroll::Bar;
use crate::text::{self, is_number, units, wide};
use crate::{Bool, FALSE, Procedure, TRUE, frame, mdi, menu, notice, paint};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use comun::user::{Guard, Lock};
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicI32, Ordering::Relaxed};

/// What `user32` knows about a window and the kernel does not.
pub struct Window {
    pub class: Arc<Class>,
    pub procedure: u64,
    /// Its function expects the texts of the functions ending in `A`.
    pub narrow: bool,
    pub thread: u32,
    pub instance: u64,
    /// Identifier of the child ones, or menu of the top-level ones.
    pub id: u64,
    pub user_data: u64,
    pub extra: Vec<u8>,
    pub font: u64,
    pub icons: [u64; 2],
    pub properties: Vec<(Vec<u16>, u64)>,
    /// What is drawn, with the frame.
    pub bitmap: u64,
    pub size: (i32, i32),
    /// Client area inside the window.
    pub client: Rect,
    /// Contexts lent out, and whether they are of the whole window.
    pub contexts: Vec<(u64, bool)>,
    pub own_context: u64,
    /// Place when it is neither maximized nor minimized.
    pub normal: Rect,
    pub was_maximized: bool,
    /// It has been painted as active.
    pub active: bool,
    pub system_menu: u64,
    pub layer: Option<(u32, u8, u32)>,
    /// What is seen of it if it has a shape, as given by `GetRegionData`.
    pub region: Option<Vec<u32>>,
    /// Scroll bars: horizontal, vertical and that of the `ScrollBar` control.
    pub bars: [Bar; 3],
    pub dialog: Option<Dialog>,
    /// Control with the thin border of text boxes and lists.
    pub flat: bool,
    /// The mouse is over it. Only checked in those with a thin border.
    pub hot: bool,
    /// The program has asked to know when the mouse leaves.
    pub tracking: bool,
    /// What the program has asked for its frame.
    pub look: frame::Look,
    /// It is being destroyed.
    pub dying: bool,
    /// It still has to be told its size and its place.
    pub unplaced: bool,
}

static WINDOWS: Lock<BTreeMap<u64, Window>> = Lock::new(BTreeMap::new());

pub fn windows() -> Guard<'static, BTreeMap<u64, Window>> {
    WINDOWS.lock()
}

/// Does something with a window of the process. Its function cannot be called inside.
pub fn with<T>(window: u64, action: impl FnOnce(&mut Window) -> T) -> Option<T> {
    let mut windows = WINDOWS.lock();
    let found = windows.get_mut(&window).map(action);
    drop(windows);
    if found.is_none() {
        set_error(error::INVALID_WINDOW);
    }
    found
}

/// The window that contains all of them.
pub const DESKTOP: u64 = 0x1_0000;

pub fn screen() -> Rect {
    let state = state();
    Rect::new(0, 0, state.width as i32, state.height as i32)
}

/// What the bars leave free.
pub fn work_area() -> Rect {
    let mut area = Rect::default();
    match request(operation::WORK_AREA, 0, [address(&mut area), 0, 0, 0]) {
        Ok(()) => area,
        Err(_) => screen(),
    }
}

pub fn root(window: u64) -> u64 {
    let mut window = window;
    while let Some(info) = info(window)
        && info.parent != 0
    {
        window = info.parent;
    }
    window
}

/// Title or class kept by the kernel.
pub fn kernel_text(window: u64, class: bool) -> Option<Vec<u16>> {
    let mut buffer = alloc::vec![0u16; 256];
    loop {
        let mut length = 0u32;
        let target = buffer.as_mut_ptr() as u64;
        let asked = [
            target,
            buffer.len() as u64,
            address(&mut length),
            class as u64,
        ];
        request(operation::GET_TEXT, window, asked).ok()?;
        let complete = length as usize <= buffer.len();
        buffer.resize(length as usize, 0);
        if complete {
            return Some(buffer);
        }
    }
}

pub fn set_title(window: u64, title: &[u16]) -> bool {
    let asked = [title.as_ptr() as u64, title.len() as u64, 0, 0];
    request(operation::SET_TITLE, window, asked).is_ok()
}

/// `CREATESTRUCTW` and `CREATESTRUCTA`.
#[repr(C)]
pub struct CreateStruct {
    pub parameter: u64,
    pub instance: u64,
    pub menu: u64,
    pub parent: u64,
    pub height: i32,
    pub width: i32,
    pub y: i32,
    pub x: i32,
    pub style: u32,
    pub name: u64,
    pub class: u64,
    pub ex_style: u32,
}

const USE_DEFAULT: i32 = i32::MIN;
const MESSAGE_ONLY: u64 = -3i64 as u64;

/// Where a window that does not say where is placed: cascading.
fn default_position() -> (i32, i32) {
    static NEXT: AtomicI32 = AtomicI32::new(0);
    let at = 26 * (1 + NEXT.fetch_add(1, Relaxed) % 8);
    (at, at)
}

/// Borders of a window with those styles.
fn fix_styles(style: u32, ex_style: u32) -> (u32, u32) {
    let (mut style, mut ex_style) = (style, ex_style);
    if style & style::CHILD == 0 {
        style |= ws::CLIP_SIBLINGS;
        if style & ws::POPUP == 0 {
            style |= ws::CAPTION;
        }
    }
    let framed = style & ws::CAPTION == ws::CAPTION
        || style & (ws::THICK_FRAME | ws::DIALOG_FRAME) != 0
        || ex_style & ws::EX_DIALOG_FRAME != 0;
    if framed && style & style::CHILD == 0 && ex_style & ws::EX_STATIC_EDGE == 0 {
        ex_style |= ws::EX_WINDOW_EDGE;
    }
    (style, ex_style)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWindowExW(
    ex_style: u32,
    class: u64,
    title: *const u16,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: u64,
    menu: u64,
    instance: u64,
    parameter: u64,
) -> u64 {
    let Some(class) = (unsafe { class::find(class) }) else {
        return 0;
    };
    // A title that starts with 0xFFFF is the number of a resource.
    let title = match unsafe { units(title) } {
        [0xFFFF, ..] => &[],
        title => title,
    };
    let document = (ex_style & mdi::EX_CHILD != 0).then(|| {
        let names = (class.name.as_ptr() as u64, title.as_ptr() as u64, instance);
        mdi::Created::new(parent, names, style, [x, y, width, height], parameter)
    });
    let (style, x, y, width, height, menu, parameter) = match &document {
        Some(made) => {
            let [x, y, width, height] = made.area;
            let id = mdi::Created::id(parent);
            (made.style, x, y, width, height, id, made.parameter())
        }
        None => (style, x, y, width, height, menu, parameter),
    };
    let (mut style, ex_style) = fix_styles(style, ex_style);
    let is_child = style & style::CHILD != 0;
    let hidden = parent == MESSAGE_ONLY;
    if is_child && (parent == 0 || hidden) {
        set_error(1406); // ERROR_TLW_WITH_WSCHILD
        return 0;
    }
    let parent = if hidden || parent == DESKTOP {
        0
    } else {
        parent
    };
    let screen = screen();
    let (mut x, mut y, mut width, mut height) = (x, y, width, height);
    let mut show = 5; // SW_SHOW
    if x == USE_DEFAULT {
        if y != USE_DEFAULT && y != 0 {
            show = y;
        }
        (x, y) = if is_child { (0, 0) } else { default_position() };
    }
    if width == USE_DEFAULT {
        (width, height) = match is_child {
            true => (0, 0),
            false => (screen.right * 3 / 4, screen.bottom * 3 / 4),
        };
    }
    let (owner, parent) = match is_child {
        true => (0, parent),
        false => (if parent == 0 { 0 } else { root(parent) }, 0),
    };
    let visible = style & style::VISIBLE != 0 && !hidden;
    style &= !style::VISIBLE;
    let state = style & (style::MINIMIZED | ws::MAXIMIZED);
    style &= !state;
    let frame = Rect::sized(x, y, width.max(0), height.max(0));
    let new = NewWindow {
        class: class.name.as_ptr(),
        title: title.as_ptr(),
        class_length: class.name.len() as u32,
        title_length: title.len() as u32,
        style,
        ex_style,
        parent,
        owner,
        frame,
        client: Rect::sized(0, 0, frame.width(), frame.height()),
    };
    let mut window = 0u64;
    let asked = [&raw const new as u64, address(&mut window), 0, 0];
    if request(operation::CREATE, 0, asked).is_err() {
        return 0;
    }
    let menu = match menu {
        0 if !is_child && class.menu != 0 => unsafe { menu::LoadMenuW(class.instance, class.menu) },
        menu => menu,
    };
    crate::appearance::window_created();
    windows().insert(
        window,
        Window {
            procedure: class.procedure.load(Relaxed),
            narrow: class.is_narrow(),
            thread: thread_id(),
            instance,
            id: menu,
            user_data: 0,
            extra: alloc::vec![0; class.window_extra],
            font: 0,
            icons: [0; 2],
            properties: Vec::new(),
            bitmap: 0,
            size: (0, 0),
            client: new.client,
            contexts: Vec::new(),
            own_context: 0,
            normal: frame,
            was_maximized: false,
            active: false,
            system_menu: 0,
            layer: None,
            region: None,
            bars: [Bar::default(); 3],
            dialog: None,
            flat: false,
            hot: false,
            tracking: false,
            unplaced: false,
            dying: false,
            look: frame::Look::default(),
            class: class.clone(),
        },
    );
    let narrow_text = |text: &[u16]| {
        let mut bytes = alloc::vec![0u8; text.len() * 3 + 1];
        let capacity = bytes.len() as i32;
        unsafe { text::give_narrow(text, bytes.as_mut_ptr(), capacity) };
        bytes
    };
    let ended = |text: &[u16]| -> Vec<u16> { text.iter().copied().chain([0]).collect() };
    let wide_names = (ended(title), ended(&class.name));
    let narrow_names = class
        .is_narrow()
        .then(|| (narrow_text(title), narrow_text(&class.name)));
    let (name, class_name) = match &narrow_names {
        Some((title, class)) => (title.as_ptr() as u64, class.as_ptr() as u64),
        None => (wide_names.0.as_ptr() as u64, wide_names.1.as_ptr() as u64),
    };
    let mut create = CreateStruct {
        parameter,
        instance,
        menu,
        parent: if parent != 0 { parent } else { owner },
        height: frame.height(),
        width: frame.width(),
        y,
        x,
        style: style | state | if visible { style::VISIBLE } else { 0 },
        name,
        class: class_name,
        ex_style,
    };
    let create = &raw mut create as u64;
    // SAFETY: it lives until this function returns.
    if unsafe { crate::hooks::prevents_creation(window, create) } {
        discard(window);
        return 0;
    }
    if is_sizable(style) {
        limits(window);
    }
    if send(window, wm::NC_CREATE, 0, create) == 0 {
        discard(window);
        return 0;
    }
    // Here the place is relative to the screen, also in a child one.
    let origin = info(parent).map_or((0, 0), |parent| (parent.client.left, parent.client.top));
    let client = client_for(window, &frame.offset(origin.0, origin.1), None);
    if !move_to(window, &frame, &client) {
        let error = unsafe { GetLastError() };
        send(window, wm::NC_DESTROY, 0, 0);
        discard(window);
        set_error(error);
        return 0;
    }
    if send(window, wm::CREATE, 0, create) as i32 == -1 {
        DestroyWindow(window);
        return 0;
    }
    // It may have been destroyed while being created.
    if with(window, |_| ()).is_none() {
        return 0;
    }
    if style & (style::CHILD | ws::POPUP) == 0 {
        // It will know when it is shown.
        with(window, |window| window.unplaced = true);
    } else {
        notice::sized(window, 0);
        notice::moved(window);
    }
    if is_child && ex_style & ws::EX_NO_PARENT_NOTIFY == 0 {
        send(
            parent,
            wm::PARENT_NOTIFY,
            wm::CREATE as u64 | menu << 16,
            window,
        );
    }
    if visible {
        let show = match state {
            0 => show,
            ws::MAXIMIZED => 3,
            _ => 2,
        };
        let show = if is_child && state == 0 { 8 } else { show };
        ShowWindow(window, show);
    }
    if document.is_some() {
        mdi::Created::done(parent, window);
    }
    window
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateWindowExA(
    ex_style: u32,
    class: u64,
    title: *const u8,
    style: u32,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    parent: u64,
    menu: u64,
    instance: u64,
    parameter: u64,
) -> u64 {
    let name = match is_number(class) {
        true => Vec::new(),
        false => unsafe { wide(class as *const u8) },
    };
    let class = match name.is_empty() {
        true => class,
        false => name.as_ptr() as u64,
    };
    let title = unsafe { wide(title) };
    let title = match title.is_empty() {
        true => core::ptr::null(),
        false => title.as_ptr(),
    };
    unsafe {
        CreateWindowExW(
            ex_style, class, title, style, x, y, width, height, parent, menu, instance, parameter,
        )
    }
}

/// Removes a window from everywhere, without notifying it.
fn discard(window: u64) {
    let Some(old) = windows().remove(&window) else {
        return;
    };
    paint::discard(&old);
    if old.system_menu != 0 {
        menu::DestroyMenu(old.system_menu);
    }
    let _ = request(operation::DESTROY, window, [0; 4]);
}

/// Whether the window belongs to this thread.
fn is_own(window: u64) -> bool {
    with(window, |window| window.thread) == Some(thread_id())
}

/// The children of other threads are not marked: those threads can still destroy them, and may be
/// asked to while their parent receives `WM_DESTROY`, as video players do.
fn mark_dying(window: u64) {
    if is_own(window) {
        with(window, |window| window.dying = true);
    }
    children(window).into_iter().for_each(mark_dying);
}

fn destroy_tree(window: u64) {
    let is_child = info(window).is_some_and(|info| info.parent != 0);
    send(window, wm::DESTROY, 0, 0);
    for child in children(window) {
        if is_own(child) {
            destroy_tree(child);
        } else {
            // If its thread does not attend to its messages, the kernel removes it with the parent.
            const PATIENCE: u32 = 1000;
            let _ = exchange(child, notice::DESTROY, 0, 0, PATIENCE);
        }
    }
    let menu = with(window, |window| window.id).filter(|&menu| menu != 0 && !is_child);
    send(window, wm::NC_DESTROY, 0, 0);
    if let Some(menu) = menu {
        menu::DestroyMenu(menu);
    }
    discard(window);
}

/// Destroys a window because its parent, which belongs to another thread, is being destroyed.
pub fn destroy_with_parent(window: u64) -> bool {
    if !is_own(window) || with(window, |window| window.dying) != Some(false) {
        return false;
    }
    mark_dying(window);
    destroy_tree(window);
    true
}

/// Which one the keyboard moves to when the active one is closed or hidden: its owner or the next
/// normal window, whichever program it belongs to. Auxiliary ones, such as a taskbar, only if they
/// belong to the same thread and there is no other left.
fn next_active(window: u64, owner: u64) -> Option<u64> {
    let usable = |other: u64| {
        let info = info(other).filter(|_| other != window)?;
        let unfit = info.style & (style::DISABLED | style::MINIMIZED) != 0;
        (info.visible != 0 && !unfit && info.ex_style & style::EX_NO_ACTIVATE == 0).then_some(info)
    };
    if owner != 0 && usable(owner).is_some() {
        return Some(owner);
    }
    let in_front = state().foreground == window;
    let is_own = |thread| thread == thread_id();
    let normal = |&other: &u64| {
        usable(other).is_some_and(|info| {
            info.ex_style & style::EX_TOOL == 0 && (in_front || is_own(info.thread))
        })
    };
    let own = |&other: &u64| usable(other).is_some_and(|info| is_own(info.thread));
    let all = children(0);
    let found = all.iter().copied().find(normal);
    found.or_else(|| all.iter().copied().find(own))
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyWindow(window: u64) -> Bool {
    match with(window, |window| (window.thread, window.dying)) {
        Some((thread, false)) if thread == thread_id() => {}
        Some((_, true)) => return FALSE,
        Some(_) => {
            set_error(5); // ERROR_ACCESS_DENIED
            return FALSE;
        }
        None => return FALSE,
    }
    let Some(description) = info(window) else {
        return FALSE;
    };
    if crate::hooks::prevents_destruction(window) {
        return FALSE;
    }
    // First, those it owns.
    for other in children(0) {
        if info(other).is_some_and(|other| other.owner == window) {
            DestroyWindow(other);
        }
    }
    if description.parent != 0 {
        if description.ex_style & ws::EX_NO_PARENT_NOTIFY == 0 {
            let id = with(window, |window| window.id).unwrap_or(0);
            let wparam = wm::DESTROY as u64 | id << 16;
            send(description.parent, wm::PARENT_NOTIFY, wparam, window);
        }
    } else if state().active == window {
        match next_active(window, description.owner) {
            Some(next) => {
                if info(next).is_some_and(|next| next.thread != thread_id()) {
                    // The kernel notification would arrive when it no longer exists.
                    notice::deactivated(window, next);
                }
                notice::activate(next, false);
            }
            None => notice::deactivated(window, 0),
        }
    }
    if description.style & style::VISIBLE != 0 {
        const HIDE: u32 = 0x80 | 1 | 2 | 4 | 0x10;
        SetWindowPos(window, 0, 0, 0, 0, 0, HIDE);
    }
    mark_dying(window);
    if state().focus != 0 && (state().focus == window || IsChild(window, state().focus) != 0) {
        notice::SetFocus(0);
    }
    destroy_tree(window);
    TRUE
}

/// A window inside another that has just appeared is drawn whole.
fn expose(window: u64) {
    if info(window).is_none_or(|info| info.style & style::VISIBLE == 0) {
        return;
    }
    send(window, wm::NC_PAINT, 1, 0);
    paint::invalidate(window, None, true);
    paint::erase(window);
    children(window).into_iter().for_each(expose);
}

/// `WINDOWPOS`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Position {
    pub window: u64,
    pub after: u64,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub flags: u32,
}

/// Options of `SetWindowPos`.
pub mod swp {
    pub const NO_SIZE: u32 = 0x1;
    pub const NO_MOVE: u32 = 0x2;
    pub const NO_ORDER: u32 = 0x4;
    pub const NO_REDRAW: u32 = 0x8;
    pub const NO_ACTIVATE: u32 = 0x10;
    pub const FRAME_CHANGED: u32 = 0x20;
    pub const SHOW: u32 = 0x40;
    pub const HIDE: u32 = 0x80;
    pub const NO_CHANGING: u32 = 0x400;
    /// For those who receive it: the client area is still of the same size, or in the same place. The
    /// frame can have changed.
    pub const NO_CLIENT_SIZE: u32 = 0x800;
    pub const NO_CLIENT_MOVE: u32 = 0x1000;
    /// Own: changes the maximized or minimized state.
    pub const STATE_CHANGED: u32 = 0x8000;
}

/// Place relative to the client area of the parent, or to the screen.
pub fn relative_frame(info: &WindowInfo) -> Rect {
    match self::info(info.parent) {
        Some(parent) => info.frame.offset(-parent.client.left, -parent.client.top),
        None => info.frame,
    }
}

/// Asks the window what its client area will be, relative to its corner.
fn client_for(window: u64, frame: &Rect, position: Option<(&mut Position, Rect, Rect)>) -> Rect {
    #[repr(C)]
    struct Parameters {
        areas: [Rect; 3],
        position: *mut Position,
    }
    let mut parameters = Parameters {
        areas: [*frame; 3],
        position: core::ptr::null_mut(),
    };
    let wparam = match position {
        Some((position, old, old_client)) => {
            parameters.areas = [*frame, old, old_client];
            parameters.position = position;
            1
        }
        None => 0,
    };
    send(window, wm::NC_CALC_SIZE, wparam, &raw mut parameters as u64);
    let client = parameters.areas[0].intersect(frame);
    let client = if client.is_empty() {
        let left = parameters.areas[0].left.clamp(frame.left, frame.right);
        let top = parameters.areas[0].top.clamp(frame.top, frame.bottom);
        Rect::new(left, top, left, top)
    } else {
        client
    };
    client.offset(-frame.left, -frame.top)
}

/// Takes the new place to the kernel and prepares where to draw. If there is no memory for that
/// size, nothing changes and it says so.
fn move_to(window: u64, frame: &Rect, client: &Rect) -> bool {
    const NOT_ENOUGH_MEMORY: u32 = 8;
    let size = (frame.width(), frame.height());
    let Some(new) = paint::prepare(window, size) else {
        set_error(NOT_ENOUGH_MEMORY);
        return false;
    };
    let placement = Placement {
        frame: *frame,
        client: *client,
        flags: Placement::BOUNDS,
        ..Placement::default()
    };
    let asked = [&raw const placement as u64, 0, 0, 0];
    if request(operation::PLACE, window, asked) == Err(Status::NO_MEMORY) {
        paint::give_up(window, new);
        set_error(NOT_ENOUGH_MEMORY);
        return false;
    }
    paint::resize(window, new, size, client);
    let margin = info(window).map_or(0, |info| frame::margin(info.style));
    let _ = request(operation::SET_MARGIN, window, [margin as u64, 0, 0, 0]);
    true
}

pub fn set_styles(window: u64, style: u32, ex_style: u32) {
    let _ = request(
        operation::SET_STYLE,
        window,
        [style as u64, ex_style as u64, 0, 0],
    );
}

/// Asks the owner thread to place a window, as in Windows.
fn ask_to_place(window: u64, after: u64, area: [i32; 4], flags: u32) -> Bool {
    let short = |value: i32| value.clamp(i16::MIN.into(), i16::MAX.into()) as i16 as u16;
    let area = area
        .iter()
        .rev()
        .fold(0, |all, &value| all << 16 | short(value) as u64);
    send(window, notice::PLACE, after << 32 | flags as u64, area) as Bool
}

/// Does what `ask_to_place` requests.
pub fn place_packed(window: u64, order: u64, area: u64) -> Bool {
    let [x, y, width, height] = [0, 16, 32, 48].map(|at| (area >> at) as i16 as i32);
    // With its sign: some places are negative numbers.
    let after = (order as i64 >> 32) as u64;
    SetWindowPos(window, after, x, y, width, height, order as u32)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowPos(
    window: u64,
    after: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> Bool {
    let Some(before) = info(window) else {
        return FALSE;
    };
    if before.thread != thread_id() {
        return ask_to_place(window, after, [x, y, width, height], flags);
    }
    let Some(class) = with(window, |w| w.class.clone()) else {
        return FALSE;
    };
    let old = relative_frame(&before);
    let mut position = Position {
        window,
        after,
        x,
        y,
        width,
        height,
        flags,
    };
    if flags & swp::NO_CHANGING == 0 {
        send(window, wm::POS_CHANGING, 0, &raw mut position as u64);
    }
    let flags = position.flags;
    let (width, height) = (position.width.max(0), position.height.max(0));
    let mut frame = Rect::sized(position.x, position.y, width, height);
    if flags & swp::NO_MOVE != 0 {
        frame = Rect::sized(old.left, old.top, frame.width(), frame.height());
    }
    if flags & swp::NO_SIZE != 0 {
        frame = Rect::sized(frame.left, frame.top, old.width(), old.height());
    }
    let resized = (frame.width(), frame.height()) != (old.width(), old.height());
    let moved = (frame.left, frame.top) != (old.left, old.top);
    let old_client = before.client.offset(-before.frame.left, -before.frame.top);
    let mut client = old_client;
    let minimized = before.style & style::MINIMIZED != 0;
    if (resized || flags & swp::FRAME_CHANGED != 0) && !minimized {
        let relative = old_client.offset(old.left, old.top);
        client = client_for(window, &frame, Some((&mut position, old, relative)));
    }
    let showing = flags & swp::SHOW != 0 && before.style & style::VISIBLE == 0;
    let hiding = flags & swp::HIDE != 0 && before.style & style::VISIBLE != 0;
    let reframed = client != old_client || flags & swp::FRAME_CHANGED != 0;
    if resized || moved || reframed {
        if !move_to(window, &frame, &client) {
            return FALSE;
        }
        if before.style & (style::MINIMIZED | ws::MAXIMIZED) == 0 {
            with(window, |window| window.normal = frame);
        }
    }
    if flags & swp::NO_ORDER == 0 {
        let placement = Placement {
            after: match after as i64 {
                -1 => Placement::TOPMOST,
                -2 => Placement::NOT_TOPMOST,
                _ => after,
            },
            flags: Placement::ORDER,
            ..Placement::default()
        };
        let _ = request(
            operation::PLACE,
            window,
            [&raw const placement as u64, 0, 0, 0],
        );
    }
    if (showing || hiding)
        && let Some(info) = info(window)
    {
        set_styles(window, info.style ^ style::VISIBLE, info.ex_style);
    }
    let visible = !hiding && (showing || before.style & style::VISIBLE != 0);
    if visible && !minimized && flags & swp::NO_REDRAW == 0 {
        let framed = showing || resized || reframed;
        if framed {
            send(window, wm::NC_PAINT, 1, 0);
        }
        let (width, height) = (client.width(), client.height());
        let (old_width, old_height) = (old_client.width(), old_client.height());
        let redraw = class.style & class::style::HORIZONTAL_REDRAW != 0 && width != old_width
            || class.style & class::style::VERTICAL_REDRAW != 0 && height != old_height
            || (client.left, client.top) != (old_client.left, old_client.top);
        if showing || redraw {
            paint::invalidate(window, None, true);
        } else {
            if width > old_width {
                let new = Rect::new(old_width, 0, width, height);
                paint::invalidate(window, Some(&new), true);
            }
            if height > old_height {
                let new = Rect::new(0, old_height, width, height);
                paint::invalidate(window, Some(&new), true);
            }
        }
        if framed {
            paint::erase(window);
        }
        if showing {
            children(window).into_iter().for_each(expose);
        }
    }
    if hiding && before.parent == 0 && state().foreground == window {
        match next_active(window, before.owner) {
            Some(next) => notice::activate(next, false),
            None => notice::deactivated(window, 0),
        }
    }
    let ordered = flags & (swp::NO_ORDER | swp::SHOW) != swp::NO_ORDER;
    if flags & swp::NO_ACTIVATE == 0
        && before.ex_style & style::EX_NO_ACTIVATE == 0
        && before.parent == 0
        && visible
        && ordered
        && after != Placement::BOTTOM
    {
        notice::activate(window, false);
    }
    let changed = resized || moved || reframed || showing || hiding;
    if changed || flags & (swp::STATE_CHANGED | swp::NO_ORDER) != swp::NO_ORDER {
        let size = |area: &Rect| (area.width(), area.height());
        let corner =
            |frame: &Rect, client: &Rect| (frame.left + client.left, frame.top + client.top);
        let unchanged = [
            (!resized, swp::NO_SIZE),
            (!moved, swp::NO_MOVE),
            (size(&client) == size(&old_client), swp::NO_CLIENT_SIZE),
            (
                corner(&frame, &client) == corner(&old, &old_client),
                swp::NO_CLIENT_MOVE,
            ),
        ];
        position.flags = flags & !(swp::NO_CLIENT_SIZE | swp::NO_CLIENT_MOVE);
        for (_, flag) in unchanged.into_iter().filter(|one| one.0) {
            position.flags |= flag;
        }
        if !visible && !hiding {
            position.flags |= swp::NO_REDRAW;
        }
        (position.width, position.height) = (frame.width(), frame.height());
        (position.x, position.y) = (frame.left, frame.top);
        send(window, wm::POS_CHANGED, 0, &raw mut position as u64);
    }
    if showing && with(window, |window| core::mem::take(&mut window.unplaced)) == Some(true) {
        let kind = match info(window).map_or(0, |info| info.style) {
            style if style & style::MINIMIZED != 0 => 1,
            style if style & ws::MAXIMIZED != 0 => 2,
            _ => 0,
        };
        notice::sized(window, kind);
        notice::moved(window);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn MoveWindow(
    window: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    redraw: Bool,
) -> Bool {
    let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
    let redraw = if redraw != 0 { 0 } else { swp::NO_REDRAW };
    SetWindowPos(window, 0, x, y, width, height, flags | redraw)
}

/// A group of changes. They are made as they are requested.
#[unsafe(no_mangle)]
pub extern "system" fn BeginDeferWindowPos(_: i32) -> u64 {
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn DeferWindowPos(
    group: u64,
    window: u64,
    after: u64,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    flags: u32,
) -> u64 {
    match SetWindowPos(window, after, x, y, width, height, flags) {
        FALSE => 0,
        _ => group,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn EndDeferWindowPos(_: u64) -> Bool {
    TRUE
}

/// `MINMAXINFO`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MinMax {
    pub reserved: Point,
    pub maximized_size: Point,
    pub maximized_position: Point,
    pub minimum: Point,
    pub maximum: Point,
}

/// Is it asked for the limits every time it changes size?
pub fn is_sizable(style: u32) -> bool {
    style & ws::THICK_FRAME != 0 || style & (style::CHILD | ws::POPUP) == 0
}

/// Size limits, which the window can change.
pub fn limits(window: u64) -> MinMax {
    let style = info(window).map_or(0, |info| info.style);
    let border = match style & (ws::THICK_FRAME | ws::CAPTION) {
        0 => 0,
        _ => frame::THICK,
    };
    let screen = screen();
    let size = |area: &Rect, border: i32| Point {
        x: area.width() + 2 * border,
        y: area.height() + 2 * border,
    };
    // Those without a title, like a game, also cover the bars.
    let is_plain = style & ws::CAPTION == ws::CAPTION || style & (style::CHILD | ws::POPUP) == 0;
    let work = if is_plain { work_area() } else { screen };
    let mut limits = MinMax {
        reserved: Point::default(),
        maximized_size: size(&work, border),
        maximized_position: Point {
            x: work.left - border,
            y: work.top - border,
        },
        minimum: match style & ws::CAPTION == ws::CAPTION {
            true => Point { x: 136, y: 39 },
            false => Point::default(),
        },
        maximum: size(&screen, 10),
    };
    send(window, wm::GET_MIN_MAX_INFO, 0, address(&mut limits));
    limits
}

/// Puts it where it can be seen, now that the screen has another size.
pub fn fit(window: u64) {
    let Some(info) = info(window) else {
        return;
    };
    // Those without a title, such as the taskbar, know where they have to be.
    if info.parent != 0 || info.style & ws::CAPTION != ws::CAPTION {
        return;
    }
    let area = work_area();
    let inside = |frame: Rect| {
        let left = frame.left.min(area.right - frame.width()).max(area.left);
        let top = frame.top.min(area.bottom - frame.height()).max(area.top);
        Rect::sized(left, top, frame.width(), frame.height())
    };
    // The place it goes back to when it is restored.
    with(window, |window| window.normal = inside(window.normal));
    if info.style & style::MINIMIZED != 0 {
        return;
    }
    let place = match info.style & ws::MAXIMIZED {
        0 => inside(info.frame),
        _ => {
            let limits = limits(window);
            let (at, size) = (limits.maximized_position, limits.maximized_size);
            Rect::sized(at.x, at.y, size.x, size.y)
        }
    };
    if place != info.frame {
        let (width, height) = (place.width(), place.height());
        let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
        SetWindowPos(window, 0, place.left, place.top, width, height, flags);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowWindow(window: u64, command: i32) -> Bool {
    let Some(before) = info(window) else {
        return FALSE;
    };
    if before.thread != thread_id() {
        return send(window, notice::SHOW, command as u64, 0) as Bool;
    }
    let was_visible = before.style & style::VISIBLE != 0;
    let (keep_place, keep_active) = (swp::NO_SIZE | swp::NO_MOVE, swp::NO_ACTIVATE);
    let set = |after: u64, area: Rect, flags: u32| {
        let (width, height) = (area.width(), area.height());
        SetWindowPos(window, after, area.left, area.top, width, height, flags);
    };
    let is_child = before.parent != 0;
    let quiet = if is_child {
        keep_active | swp::NO_ORDER
    } else {
        0
    };
    let minimized = before.style & style::MINIMIZED != 0;
    let maximized = before.style & ws::MAXIMIZED != 0;
    let showing = command != 0;
    if showing != was_visible {
        send(window, wm::SHOW_WINDOW, showing as u64, 0);
        if is_child && IsWindowVisible(before.parent) == 0 {
            // Neither of the two is visible: recording it is enough.
            set_styles(window, before.style ^ style::VISIBLE, before.ex_style);
            return was_visible as Bool;
        }
    }
    let change_state = |style: u32| {
        let clean = before.style & !(style::MINIMIZED | ws::MAXIMIZED);
        set_styles(window, clean | style, before.ex_style);
    };
    let state_flags = swp::SHOW | swp::FRAME_CHANGED | swp::STATE_CHANGED;
    match command {
        0 => {
            if was_visible {
                let flags = swp::HIDE | swp::NO_ORDER | keep_place | keep_active;
                set(0, Rect::default(), flags);
            }
        }
        // Minimizar.
        2 | 6 | 7 | 11 => {
            if !minimized {
                with(window, |window| window.was_maximized = maximized);
                change_state(style::MINIMIZED);
                let flags = swp::SHOW | swp::STATE_CHANGED | keep_place | keep_active;
                set(Placement::BOTTOM, Rect::default(), flags);
                if state().foreground == window {
                    match next_active(window, 0) {
                        Some(next) => notice::activate(next, false),
                        None => {
                            let _ = request(operation::SET_FOREGROUND, 0, [0; 4]);
                            notice::deactivated(window, 0);
                        }
                    }
                }
            }
        }
        // Maximizar.
        3 => {
            if !maximized || minimized {
                let limits = limits(window);
                change_state(ws::MAXIMIZED);
                let (at, size) = (limits.maximized_position, limits.maximized_size);
                set(
                    0,
                    Rect::sized(at.x, at.y, size.x, size.y),
                    state_flags | quiet,
                );
            } else {
                set(0, Rect::default(), swp::SHOW | keep_place | quiet);
            }
        }
        // Show as it is.
        5 => set(0, Rect::default(), swp::SHOW | keep_place | quiet),
        8 => {
            // A child stays in its place among the others, also when created.
            let quiet = keep_active | quiet;
            set(0, Rect::default(), swp::SHOW | keep_place | quiet);
        }
        // Restore to its size.
        _ => {
            let quiet = if command == 4 { keep_active } else { quiet };
            if !minimized && !maximized {
                set(0, Rect::default(), swp::SHOW | keep_place | quiet);
            } else if minimized
                && command == 9
                && with(window, |w| core::mem::take(&mut w.was_maximized)) == Some(true)
            {
                change_state(0);
                return ShowWindow(window, 3);
            } else {
                let normal = with(window, |window| window.normal).unwrap_or(before.frame);
                change_state(0);
                set(0, normal, state_flags | quiet);
            }
        }
    }
    was_visible as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowWindowAsync(window: u64, command: i32) -> Bool {
    let Some(info) = info(window) else {
        return FALSE;
    };
    if info.thread == thread_id() {
        return ShowWindow(window, command);
    }
    // Without waiting, in case the other thread is stuck.
    post(window, notice::SHOW, command as u64, 0);
    (info.style & style::VISIBLE != 0) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn CloseWindow(window: u64) -> Bool {
    ShowWindow(window, 6);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn OpenIcon(window: u64) -> Bool {
    ShowWindow(window, 9);
    TRUE
}

/// `WINDOWPLACEMENT`.
#[repr(C)]
pub struct WindowPlacement {
    size: u32,
    flags: u32,
    show: u32,
    minimized: Point,
    maximized: Point,
    normal: Rect,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowPlacement(
    window: u64,
    placement: *mut WindowPlacement,
) -> Bool {
    let Some(description) = info(window) else {
        return FALSE;
    };
    let normal = with(window, |window| window.normal).unwrap_or(description.frame);
    let was_maximized = with(window, |window| window.was_maximized) == Some(true);
    let none = Point { x: -1, y: -1 };
    unsafe {
        *placement = WindowPlacement {
            size: size_of::<WindowPlacement>() as u32,
            flags: if was_maximized { 2 } else { 0 },
            show: match description.style & (style::MINIMIZED | ws::MAXIMIZED) {
                0 => 1,
                ws::MAXIMIZED => 3,
                _ => 2,
            },
            minimized: none,
            maximized: none,
            normal,
        }
    };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowPlacement(
    window: u64,
    placement: *const WindowPlacement,
) -> Bool {
    let placement = unsafe { &*placement };
    let Some(description) = info(window) else {
        return FALSE;
    };
    let state = description.style & (style::MINIMIZED | ws::MAXIMIZED);
    with(window, |window| window.normal = placement.normal);
    if state == 0 {
        let area = placement.normal;
        let flags = swp::NO_ORDER | swp::NO_ACTIVATE;
        let (width, height) = (area.width(), area.height());
        SetWindowPos(window, 0, area.left, area.top, width, height, flags);
    }
    ShowWindow(window, placement.show as i32);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn BringWindowToTop(window: u64) -> Bool {
    SetWindowPos(window, 0, 0, 0, 0, 0, swp::NO_SIZE | swp::NO_MOVE)
}

#[unsafe(no_mangle)]
pub extern "system" fn EnableWindow(window: u64, enable: Bool) -> Bool {
    let Some(before) = info(window) else {
        return FALSE;
    };
    let was_disabled = before.style & style::DISABLED != 0;
    if was_disabled == (enable != 0) {
        let state = state();
        if enable == 0 && (state.focus == window || IsChild(window, state.focus) != 0) {
            notice::SetFocus(0);
        }
        set_styles(window, before.style ^ style::DISABLED, before.ex_style);
        send(window, wm::ENABLE, (enable != 0) as u64, 0);
    }
    was_disabled as Bool
}

// Preguntas.

#[unsafe(no_mangle)]
pub extern "system" fn IsWindow(window: u64) -> Bool {
    // It not existing is not an error.
    let error = unsafe { GetLastError() };
    let exists = window == DESKTOP || info(window).is_some();
    set_error(error);
    exists as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsWindowVisible(window: u64) -> Bool {
    // A minimized one counts as visible.
    let mut window = window;
    loop {
        match info(window) {
            Some(info) if info.style & style::VISIBLE == 0 => return FALSE,
            Some(info) if info.parent == 0 => return TRUE,
            Some(info) => window = info.parent,
            None => return FALSE,
        }
    }
}

fn has_style(window: u64, style: u32) -> bool {
    info(window).is_some_and(|info| info.style & style != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsWindowEnabled(window: u64) -> Bool {
    (IsWindow(window) != 0 && !has_style(window, style::DISABLED)) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsIconic(window: u64) -> Bool {
    has_style(window, style::MINIMIZED) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsZoomed(window: u64) -> Bool {
    has_style(window, ws::MAXIMIZED) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsWindowUnicode(window: u64) -> Bool {
    with(window, |window| !window.narrow).unwrap_or(true) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn IsChild(parent: u64, window: u64) -> Bool {
    let mut window = window;
    while let Some(info) = info(window)
        && info.parent != 0
    {
        if info.parent == parent {
            return TRUE;
        }
        window = info.parent;
    }
    FALSE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowRect(window: u64, area: *mut Rect) -> Bool {
    let found = match window {
        DESKTOP => screen(),
        window => match info(window) {
            Some(info) => info.frame,
            None => return FALSE,
        },
    };
    unsafe { *area = found };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetClientRect(window: u64, area: *mut Rect) -> Bool {
    let found = match window {
        DESKTOP => screen(),
        window => match info(window) {
            // Minimized, it has none.
            Some(info) if info.style & style::MINIMIZED != 0 => Rect::default(),
            Some(info) => Rect::new(0, 0, info.client.width(), info.client.height()),
            None => return FALSE,
        },
    };
    unsafe { *area = found };
    TRUE
}

/// Corner of the client area on the screen.
fn origin(window: u64) -> Option<(i32, i32)> {
    match window {
        0 | DESKTOP => Some((0, 0)),
        _ => info(window).map(|info| (info.client.left, info.client.top)),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapWindowPoints(
    from: u64,
    to: u64,
    points: *mut Point,
    count: u32,
) -> i32 {
    let (Some(from), Some(to)) = (origin(from), origin(to)) else {
        return 0;
    };
    let (x, y) = (from.0 - to.0, from.1 - to.1);
    for index in 0..count as usize {
        let point = unsafe { &mut *points.add(index) };
        (point.x, point.y) = (point.x + x, point.y + y);
    }
    pack(x, y) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ClientToScreen(window: u64, point: *mut Point) -> Bool {
    let Some((x, y)) = origin(window) else {
        return FALSE;
    };
    let point = unsafe { &mut *point };
    (point.x, point.y) = (point.x + x, point.y + y);
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ScreenToClient(window: u64, point: *mut Point) -> Bool {
    let Some((x, y)) = origin(window) else {
        return FALSE;
    };
    let point = unsafe { &mut *point };
    (point.x, point.y) = (point.x - x, point.y - y);
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn WindowFromPoint(point: Point) -> u64 {
    let mut found = 0u64;
    let asked = [
        point.x as u32 as u64,
        point.y as u32 as u64,
        address(&mut found),
        0,
    ];
    let _ = request(operation::FROM_POINT, 0, asked);
    found
}

#[unsafe(no_mangle)]
pub extern "system" fn WindowFromPhysicalPoint(point: Point) -> u64 {
    WindowFromPoint(point)
}

#[unsafe(no_mangle)]
pub extern "system" fn ChildWindowFromPointEx(window: u64, point: Point, flags: u32) -> u64 {
    let Some(outer) = info(window) else {
        return 0;
    };
    let (x, y) = (point.x + outer.client.left, point.y + outer.client.top);
    if !outer.client.contains(x, y) {
        return 0;
    }
    let skipped = |info: &WindowInfo| {
        flags & 1 != 0 && info.style & style::VISIBLE == 0
            || flags & 2 != 0 && info.style & style::DISABLED != 0
            || flags & 4 != 0 && info.ex_style & style::EX_TRANSPARENT != 0
    };
    let inside =
        |&child: &u64| info(child).is_some_and(|info| info.frame.contains(x, y) && !skipped(&info));
    children(window).into_iter().find(inside).unwrap_or(window)
}

#[unsafe(no_mangle)]
pub extern "system" fn ChildWindowFromPoint(window: u64, point: Point) -> u64 {
    ChildWindowFromPointEx(window, point, 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDesktopWindow() -> u64 {
    DESKTOP
}

#[unsafe(no_mangle)]
pub extern "system" fn GetShellWindow() -> u64 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn GetParent(window: u64) -> u64 {
    match info(window) {
        Some(info) if info.style & style::CHILD != 0 => info.parent,
        Some(info) if info.style & ws::POPUP != 0 => info.owner,
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetAncestor(window: u64, kind: u32) -> u64 {
    match (kind, info(window)) {
        (_, None) => 0,
        (1, Some(info)) if info.parent == 0 => DESKTOP,
        (1, Some(info)) => info.parent,
        (2, _) => root(window),
        (3, _) => {
            let mut top = root(window);
            while let Some(info) = info(top)
                && info.owner != 0
            {
                top = info.owner;
            }
            top
        }
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetParent(window: u64, parent: u64) -> u64 {
    let Some(before) = info(window) else {
        return 0;
    };
    let parent = if parent == DESKTOP { 0 } else { parent };
    let old = relative_frame(&before);
    let visible = ShowWindow(window, 0) != 0;
    if request(operation::SET_PARENT, window, [parent, 0, 0, 0]).is_err() {
        return 0;
    }
    let keep = swp::NO_SIZE | swp::NO_ORDER | swp::NO_ACTIVATE;
    SetWindowPos(window, 0, old.left, old.top, 0, 0, keep);
    if visible {
        ShowWindow(window, 5);
    }
    if before.parent != 0 {
        before.parent
    } else {
        DESKTOP
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindow(window: u64, relation: u32) -> u64 {
    let Some(description) = info(window) else {
        return 0;
    };
    let siblings = children(description.parent);
    let at = siblings.iter().position(|&other| other == window);
    let found = match relation {
        0 => siblings.first().copied(),
        1 => siblings.last().copied(),
        2 => at.and_then(|at| siblings.get(at + 1).copied()),
        3 => at.and_then(|at| at.checked_sub(1)).map(|at| siblings[at]),
        4 => Some(description.owner),
        5 => children(window).first().copied(),
        _ => None,
    };
    found.unwrap_or(0)
}

/// The last one that has been active among a window and those that depend on it. When activated, a
/// window moves in front of the others: it is the topmost one.
#[unsafe(no_mangle)]
pub extern "system" fn GetLastActivePopup(window: u64) -> u64 {
    let Some(description) = info(window) else {
        return 0;
    };
    if description.owner != 0 || description.style & style::CHILD != 0 {
        return window;
    }
    let belongs = |other: &u64| {
        let owner = |&other: &u64| {
            info(other)
                .map(|info| info.owner)
                .filter(|&owner| owner != 0)
        };
        core::iter::successors(Some(*other), owner).any(|other| other == window)
    };
    let input = state();
    let active = [input.active, input.foreground].into_iter();
    let visible = children(0).into_iter();
    let visible = visible.filter(|&other| info(other).is_some_and(|info| info.visible != 0));
    active
        .filter(|&other| other != 0)
        .chain(visible)
        .find(belongs)
        .unwrap_or(window)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetTopWindow(window: u64) -> u64 {
    let window = if window == DESKTOP { 0 } else { window };
    children(window).first().copied().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetNextWindow(window: u64, relation: u32) -> u64 {
    GetWindow(window, relation)
}

type Enumerator = unsafe extern "system" fn(u64, u64) -> Bool;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumWindows(function: Enumerator, parameter: u64) -> Bool {
    for window in children(0) {
        if unsafe { function(window, parameter) } == 0 {
            return FALSE;
        }
    }
    TRUE
}

unsafe fn enumerate_inside(window: u64, function: Enumerator, parameter: u64) -> bool {
    children(window).into_iter().all(|child| unsafe {
        function(child, parameter) != 0 && enumerate_inside(child, function, parameter)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumChildWindows(
    window: u64,
    function: Enumerator,
    parameter: u64,
) -> Bool {
    if matches!(window, 0 | DESKTOP) {
        return unsafe { EnumWindows(function, parameter) };
    }
    unsafe { enumerate_inside(window, function, parameter) as Bool }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumThreadWindows(
    thread: u32,
    function: Enumerator,
    parameter: u64,
) -> Bool {
    for window in children(0) {
        if info(window).is_some_and(|info| info.thread == thread)
            && unsafe { function(window, parameter) } == 0
        {
            return FALSE;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowExW(
    parent: u64,
    after: u64,
    class: u64,
    title: *const u16,
) -> u64 {
    let class_name = match class {
        0 => None,
        atom if is_number(atom) => match unsafe { class::find(atom) } {
            Some(class) => Some(class.name.clone()),
            None => return 0,
        },
        name => Some(unsafe { units(name as *const u16) }.to_vec()),
    };
    let class_name = class_name.map(|name| text::lower(&name));
    let title = (!title.is_null()).then(|| text::lower(unsafe { units(title) }));
    let parent = if parent == DESKTOP { 0 } else { parent };
    let mut list = children(parent).into_iter();
    if after != 0 {
        list.by_ref().find(|&window| window == after);
    }
    let same = |window: u64, wanted: &Option<Vec<u16>>, is_class: bool| match wanted {
        Some(wanted) => {
            kernel_text(window, is_class).is_some_and(|text| text::lower(&text) == *wanted)
        }
        None => true,
    };
    list.find(|&window| same(window, &class_name, true) && same(window, &title, false))
        .unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowW(class: u64, title: *const u16) -> u64 {
    unsafe { FindWindowExW(0, 0, class, title) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn FindWindowA(class: u64, title: *const u8) -> u64 {
    let title = unsafe { wide(title) };
    let title = match title.is_empty() {
        true => core::ptr::null(),
        false => title.as_ptr(),
    };
    if is_number(class) {
        return unsafe { FindWindowW(class, title) };
    }
    let class = unsafe { wide(class as *const u8) };
    unsafe { FindWindowW(class.as_ptr() as u64, title) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowThreadProcessId(window: u64, process: *mut u32) -> u32 {
    let Some(info) = info(window) else {
        return 0;
    };
    if !process.is_null() {
        unsafe { *process = info.process };
    }
    info.thread
}

// Datos sueltos.

const PROCEDURE: i32 = -4;
const INSTANCE: i32 = -6;
const OWNER: i32 = -8;
const ID: i32 = -12;
const STYLE: i32 = -16;
const EX_STYLE: i32 = -20;
const USER_DATA: i32 = -21;

/// Reads `size` bytes of those the class reserves for each window.
fn extra(window: &Window, index: i32, size: usize) -> Option<u64> {
    let start = usize::try_from(index).ok()?;
    let bytes = window.extra.get(start..start + size)?;
    let mut value = [0; 8];
    value[..size].copy_from_slice(bytes);
    Some(u64::from_le_bytes(value))
}

fn get_long(window: u64, index: i32, size: usize) -> u64 {
    match index {
        STYLE => info(window).map_or(0, |info| info.style as u64),
        EX_STYLE => info(window).map_or(0, |info| info.ex_style as u64),
        OWNER => info(window).map_or(0, |info| info.parent.max(info.owner)),
        _ => with(window, |window| match index {
            PROCEDURE => Some(window.procedure),
            INSTANCE => Some(window.instance),
            ID => Some(window.id),
            USER_DATA => Some(window.user_data),
            _ => extra(window, index, size),
        })
        .and_then(|found| {
            if found.is_none() {
                set_error(error::INVALID_INDEX);
            }
            found
        })
        .unwrap_or(0),
    }
}

fn set_long(window: u64, index: i32, new: u64, size: usize, narrow: bool) -> u64 {
    // So that zero is a value and not an error.
    set_error(0);
    match index {
        STYLE | EX_STYLE => {
            let Some(before) = info(window) else {
                return 0;
            };
            let old = match index {
                STYLE => before.style,
                _ => before.ex_style,
            };
            #[repr(C)]
            struct Change {
                old: u32,
                new: u32,
            }
            let mut change = Change {
                old,
                new: new as u32,
            };
            let kind = index as i64 as u64;
            send(window, wm::STYLE_CHANGING, kind, address(&mut change));
            match index {
                STYLE => set_styles(window, change.new, before.ex_style),
                _ => {
                    set_styles(window, before.style, change.new);
                    if old & !change.new & style::EX_LAYERED != 0 {
                        // The kernel forgets it too.
                        with(window, |window| window.layer = None);
                    }
                }
            }
            send(window, wm::STYLE_CHANGED, kind, address(&mut change));
            old as u64
        }
        OWNER => {
            let old = get_long(window, OWNER, 8);
            if info(window).is_some_and(|info| info.parent != 0) {
                SetParent(window, new);
            }
            old
        }
        _ => with(window, |window| match index {
            PROCEDURE => {
                window.narrow = narrow && !narrow::is_ours(new);
                core::mem::replace(&mut window.procedure, new)
            }
            INSTANCE => core::mem::replace(&mut window.instance, new),
            ID => core::mem::replace(&mut window.id, new),
            USER_DATA => core::mem::replace(&mut window.user_data, new),
            _ => match extra(window, index, size) {
                Some(old) => {
                    let at = index as usize;
                    window.extra[at..at + size].copy_from_slice(&new.to_le_bytes()[..size]);
                    old
                }
                None => 0,
            },
        })
        .unwrap_or(0),
    }
}

/// The four ways of reading and changing a value.
macro_rules! longs {
    ($($get:ident, $set:ident, $type:ty, $size:expr, $narrow:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $get(window: u64, index: i32) -> $type {
            get_long(window, index, $size) as $type
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $set(window: u64, index: i32, new: $type) -> $type {
            set_long(window, index, new as u64, $size, $narrow) as $type
        }
    )* };
}

longs! {
    GetWindowLongPtrW, SetWindowLongPtrW, i64, 8, false;
    GetWindowLongPtrA, SetWindowLongPtrA, i64, 8, true;
    GetWindowLongW, SetWindowLongW, i32, 4, false;
    GetWindowLongA, SetWindowLongA, i32, 4, true;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallWindowProcW(
    procedure: Option<Procedure>,
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    match procedure {
        Some(procedure) => call(procedure, window, message, wparam, lparam),
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CallWindowProcA(
    procedure: Option<Procedure>,
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    let Some(target) = procedure else {
        return 0;
    };
    let go = |message, wparam, lparam| call(target, window, message, wparam, lparam);
    match narrow::is_ours(target as usize as u64) {
        true => narrow::to_wide(window, message, wparam, lparam, &go),
        false => go(message, wparam, lparam),
    }
}

// Titles.

/// The window belongs to this process and expects texts of the functions ending in `W`.
pub fn is_wide(window: u64) -> Option<bool> {
    windows().get(&window).map(|window| !window.narrow)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowTextW(window: u64, title: *const u16) -> Bool {
    let empty = [0u16];
    let title = match title.is_null() {
        true => empty.as_ptr(),
        false => title,
    };
    if is_wide(window).is_some() {
        return (SendMessageW(window, wm::SET_TEXT, 0, title as u64) != 0) as Bool;
    }
    let done = set_title(window, unsafe { units(title) });
    frame::refresh(window);
    done as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowTextA(window: u64, title: *const u8) -> Bool {
    let title = match title.is_null() {
        true => c"".as_ptr().cast(),
        false => title,
    };
    if is_wide(window).is_some() {
        return (SendMessageA(window, wm::SET_TEXT, 0, title as u64) != 0) as Bool;
    }
    let title = unsafe { wide(title) };
    unsafe { SetWindowTextW(window, title.as_ptr()) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowTextW(window: u64, target: *mut u16, size: i32) -> i32 {
    if is_wide(window).is_some() && size > 0 {
        return SendMessageW(window, wm::GET_TEXT, size as u64, target as u64) as i32;
    }
    let title = kernel_text(window, false).unwrap_or_default();
    unsafe { text::give(&title, target, size) }
}

/// Without asking the window.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternalGetWindowText(
    window: u64,
    target: *mut u16,
    size: i32,
) -> i32 {
    let title = kernel_text(window, false).unwrap_or_default();
    unsafe { text::give(&title, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowTextA(window: u64, target: *mut u8, size: i32) -> i32 {
    if is_wide(window).is_some() && size > 0 {
        return SendMessageA(window, wm::GET_TEXT, size as u64, target as u64) as i32;
    }
    let title = kernel_text(window, false).unwrap_or_default();
    unsafe { text::give_narrow(&title, target, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowTextLengthW(window: u64) -> i32 {
    match is_wide(window) {
        Some(_) => SendMessageW(window, wm::GET_TEXT_LENGTH, 0, 0) as i32,
        None => kernel_text(window, false).map_or(0, |title| title.len() as i32),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowTextLengthA(window: u64) -> i32 {
    match is_wide(window) {
        Some(_) => SendMessageA(window, wm::GET_TEXT_LENGTH, 0, 0) as i32,
        // At most: a character takes up to three bytes per unit.
        None => kernel_text(window, false).map_or(0, |title| title.len() as i32 * 3),
    }
}

// Properties: named data that anyone attaches to a window.

unsafe fn property_name(name: u64) -> Vec<u16> {
    match is_number(name) {
        true => alloc::vec![0, name as u16],
        false => text::lower(unsafe { units(name as *const u16) }),
    }
}

/// Whether `EnableThemeDialogTexture` has said that a dialog goes inside a tab: it has the same
/// white background. `uxtheme.dll` records it with this property.
pub fn is_page(window: u64) -> bool {
    let name = "mi-os: en una pestaña".encode_utf16();
    let is_it =
        |(other, value): &(Vec<u16>, u64)| *value != 0 && other.iter().copied().eq(name.clone());
    with(window, |window| window.properties.iter().any(is_it)) == Some(true)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetPropW(window: u64, name: u64, value: u64) -> Bool {
    let name = unsafe { property_name(name) };
    with(window, |window| {
        window.properties.retain(|(other, _)| *other != name);
        window.properties.push((name, value));
    })
    .is_some() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetPropW(window: u64, name: u64) -> u64 {
    let name = unsafe { property_name(name) };
    let find = |window: &mut Window| {
        let found = window.properties.iter().find(|(other, _)| *other == name);
        found.map(|(_, value)| *value)
    };
    with(window, find).flatten().unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RemovePropW(window: u64, name: u64) -> u64 {
    let old = unsafe { GetPropW(window, name) };
    let name = unsafe { property_name(name) };
    with(window, |window| {
        window.properties.retain(|(other, _)| *other != name)
    });
    old
}

/// All those of a window. A name that starts with zero is a number.
pub fn properties(window: u64) -> Option<Vec<(Vec<u16>, u64)>> {
    with(window, |window| window.properties.clone())
}

// Those a dialog contains.

#[unsafe(no_mangle)]
pub extern "system" fn GetDlgItem(window: u64, id: i32) -> u64 {
    let same = |&child: &u64| with(child, |child| child.id as i32) == Some(id);
    children(window).into_iter().find(same).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDlgCtrlID(window: u64) -> i32 {
    with(window, |window| window.id as i32).unwrap_or(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetDlgItemTextW(window: u64, id: i32, text: *const u16) -> Bool {
    unsafe { SetWindowTextW(GetDlgItem(window, id), text) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDlgItemTextW(
    window: u64,
    id: i32,
    target: *mut u16,
    size: i32,
) -> i32 {
    unsafe { GetWindowTextW(GetDlgItem(window, id), target, size) }
}

#[unsafe(no_mangle)]
pub extern "system" fn SendDlgItemMessageW(
    window: u64,
    id: i32,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> u64 {
    SendMessageW(GetDlgItem(window, id), message, wparam, lparam)
}

// Transparencia.

const BY_KEY: u32 = 1;
const BY_ALPHA: u32 = 2;

#[unsafe(no_mangle)]
pub extern "system" fn SetLayeredWindowAttributes(
    window: u64,
    key: u32,
    alpha: u8,
    flags: u32,
) -> Bool {
    let mut layer = 0;
    if flags & BY_KEY != 0 {
        layer |= operation::LAYER_KEY;
    }
    if flags & BY_ALPHA != 0 {
        layer |= operation::LAYER_ALPHA;
    }
    // The kernel has the colors in screen order.
    let pixel = (key & 0xFF) << 16 | key & 0xFF00 | key >> 16 & 0xFF;
    let asked = [alpha as u64, pixel as u64, layer as u64, 0];
    if request(operation::SET_LAYER, window, asked).is_err() {
        return FALSE;
    }
    with(window, |window| window.layer = Some((key, alpha, flags)));
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetLayeredWindowAttributes(
    window: u64,
    key: *mut u32,
    alpha: *mut u8,
    flags: *mut u32,
) -> Bool {
    let Some((old_key, old_alpha, old_flags)) = with(window, |window| window.layer).flatten()
    else {
        return FALSE;
    };
    unsafe {
        if !key.is_null() {
            *key = old_key;
        }
        if !alpha.is_null() {
            *alpha = old_alpha;
        }
        if !flags.is_null() {
            *flags = old_flags;
        }
    }
    TRUE
}

/// Changes at once the place, the size and the pixels of a transparent window.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn UpdateLayeredWindow(
    window: u64,
    _: u64,
    position: *const Point,
    size: *const Point,
    source: u64,
    source_position: *const Point,
    _: u32,
    blend: *const [u8; 4],
    flags: u32,
) -> Bool {
    let mut keep = swp::NO_ORDER | swp::NO_ACTIVATE | swp::NO_REDRAW;
    let place = unsafe { position.as_ref() };
    let area = unsafe { size.as_ref() };
    if place.is_none() {
        keep |= swp::NO_MOVE;
    }
    if area.is_none() {
        keep |= swp::NO_SIZE;
    }
    let (place, area) = (
        place.copied().unwrap_or_default(),
        area.copied().unwrap_or_default(),
    );
    if SetWindowPos(window, 0, place.x, place.y, area.x, area.y, keep) == FALSE {
        return FALSE;
    }
    if source != 0 {
        let from = unsafe { source_position.as_ref() }
            .copied()
            .unwrap_or_default();
        let Some(info) = info(window) else {
            return FALSE;
        };
        let context = paint::GetWindowDC(window);
        let (width, height) = (info.frame.width(), info.frame.height());
        unsafe {
            BitBlt(
                context, 0, 0, width, height, source, from.x, from.y, SRCCOPY,
            )
        };
        paint::ReleaseDC(window, context);
        let _ = request(operation::VALIDATE, window, [0; 4]);
    }
    let [_, _, opacity, per_pixel] = unsafe { blend.as_ref() }.copied().unwrap_or([0, 0, 255, 0]);
    let mut layer = 0;
    if flags & BY_ALPHA != 0 {
        layer = match per_pixel & 1 {
            0 => operation::LAYER_ALPHA,
            _ => operation::LAYER_PIXELS,
        };
    }
    request(
        operation::SET_LAYER,
        window,
        [opacity as u64, 0, layer as u64, 0],
    )
    .is_ok() as Bool
}

/// None hides from screen captures.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowDisplayAffinity(window: u64, affinity: *mut u32) -> Bool {
    if info(window).is_none() {
        set_error(error::INVALID_WINDOW);
        return FALSE;
    }
    if affinity.is_null() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    unsafe { *affinity = 0 };
    TRUE
}

/// `WINDOWCOMPOSITIONATTRIBDATA`.
#[repr(C)]
pub struct Composition {
    which: u32,
    data: *const u32,
    size: usize,
}

/// An undocumented function used by almost all programs with rounded corners or their own shadows.
/// Of all it accepts, only how the window blends with what is behind.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetWindowCompositionAttribute(
    window: u64,
    given: *const Composition,
) -> Bool {
    const ACCENT: u32 = 19;
    /// The four numbers of `ACCENT_POLICY`; the first is the mode.
    const POLICY: usize = 16;
    // A color, a color with transparency, blurred and blurred with color.
    const TRANSPARENT: core::ops::RangeInclusive<u32> = 1..=4;
    let given = unsafe { given.as_ref() };
    let Some(given) = given.filter(|given| given.which == ACCENT && given.size >= POLICY) else {
        return FALSE;
    };
    // With another transparency set, that one rules.
    if with(window, |window| window.layer).flatten().is_some() {
        return TRUE;
    }
    // It is not blurred: what is behind is seen as is.
    let layer = match TRANSPARENT.contains(&unsafe { *given.data }) {
        true => operation::LAYER_PIXELS,
        false => 0,
    };
    request(operation::SET_LAYER, window, [255, 0, layer as u64, 0]).is_ok() as Bool
}

/// What `RGNDATAHEADER` takes up, in 32-bit numbers. The third is how many rectangles come after
/// it.
const REGION_HEADER: usize = 8;

/// If it succeeds, the region belongs to the system: the program no longer uses or deletes it.
#[unsafe(no_mangle)]
pub extern "system" fn SetWindowRgn(window: u64, region: u64, redraw: Bool) -> i32 {
    let mut data = Vec::new();
    if region != 0 {
        // SAFETY: without a destination it only says how much it takes up, and then it fits whole.
        unsafe {
            let size = GetRegionData(region, 0, null_mut());
            data.resize(size as usize / 4, 0u32);
            if size == 0 || GetRegionData(region, size, data.as_mut_ptr()) == 0 {
                return FALSE;
            }
        }
    }
    let areas = data.get(REGION_HEADER..).unwrap_or_default();
    let asked = [
        areas.as_ptr() as u64,
        data.get(2).copied().unwrap_or(0) as u64,
        (region != 0) as u64,
        0,
    ];
    if request(operation::SET_REGION, window, asked).is_err() {
        return FALSE;
    }
    with(window, |window| {
        window.region = (region != 0).then_some(data)
    });
    if region != 0 {
        unsafe { DeleteObject(region) };
    }
    if redraw != 0 {
        /// Without moving it, or changing its size, its place in the stack or the active one, and
        /// redoing the frame.
        const KEEP: u32 = 1 | 2 | 4 | 0x10 | 0x20;
        SetWindowPos(window, 0, 0, 0, 0, 0, KEEP);
    }
    TRUE
}

/// Copies into `target` the shape of a window of this program.
#[unsafe(no_mangle)]
pub extern "system" fn GetWindowRgn(window: u64, target: u64) -> i32 {
    const COPY: i32 = 5;
    let Some(data) = with(window, |window| window.region.clone()).flatten() else {
        return 0;
    };
    // SAFETY: it is data that `GetRegionData` gave.
    unsafe {
        let copy = ExtCreateRegion(null(), data.len() as u32 * 4, data.as_ptr());
        let kind = CombineRgn(target, copy, 0, COPY);
        DeleteObject(copy);
        kind
    }
}

/// The rectangle the shape of a window takes up.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowRgnBox(window: u64, area: *mut Rect) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let copy = CreateRectRgn(0, 0, 0, 0);
        let kind = GetWindowRgn(window, copy);
        if kind != 0 && !area.is_null() {
            GetRgnBox(copy, area);
        }
        DeleteObject(copy);
        kind
    }
}
