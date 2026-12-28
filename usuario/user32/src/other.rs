//! Assorted queries and commands that belong nowhere else.

use crate::icon::{self, IconInfo};
use crate::message::send;
use crate::native::*;
use crate::text::units;
use crate::window::{self, ShowWindow, UpdateLayeredWindow, with};
use crate::{Bool, FALSE, TRUE, frame, input, system};
use alloc::vec::Vec;

const NOT_SUPPORTED: u32 = 50;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn WaitForSingleObject(handle: u64, ms: u32) -> u32;
    fn GetProcessId(process: u64) -> u32;
}

/// `CURSORINFO`.
#[repr(C)]
pub struct CursorInfo {
    size: u32,
    flags: u32,
    cursor: u64,
    at: Point,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCursorInfo(target: *mut CursorInfo) -> Bool {
    const SHOWING: u32 = 1;
    // SAFETY: the caller guarantees it.
    let Some(target) = (unsafe { target.as_mut() }) else {
        return FALSE;
    };
    if target.size as usize != size_of::<CursorInfo>() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let state = state();
    target.flags = if input::is_cursor_shown() { SHOWING } else { 0 };
    target.cursor = input::GetCursor();
    target.at = Point {
        x: state.x,
        y: state.y,
    };
    TRUE
}

// Keyboards: there is only the Spanish one.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKeyboardLayoutList(count: i32, target: *mut u64) -> i32 {
    if count > 0 && !target.is_null() {
        // SAFETY: at least one fits.
        unsafe { *target = input::GetKeyboardLayout(0) };
    }
    1
}

/// With another one it gives the current one, as Windows does when it does not have it.
#[unsafe(no_mangle)]
pub extern "system" fn LoadKeyboardLayoutW(_name: *const u16, _flags: u32) -> u64 {
    input::GetKeyboardLayout(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn ActivateKeyboardLayout(layout: u64, _flags: u32) -> u64 {
    /// The next and the previous one, which are the same.
    const RELATIVE: [u64; 2] = [0, 1];
    let own = input::GetKeyboardLayout(0);
    if layout == own || RELATIVE.contains(&layout) {
        return own;
    }
    set_error(error::INVALID_PARAMETER);
    0
}

/// The last one cannot be removed.
#[unsafe(no_mangle)]
pub extern "system" fn UnloadKeyboardLayout(_layout: u64) -> Bool {
    FALSE
}

// Pantallas.

/// `DISPLAY_DEVICEW`.
#[repr(C)]
pub struct DisplayDevice {
    size: u32,
    name: [u16; 32],
    description: [u16; 128],
    flags: u32,
    id: [u16; 128],
    key: [u16; 128],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayDevicesW(
    adapter: *const u16,
    index: u32,
    target: *mut DisplayDevice,
    flags: u32,
) -> Bool {
    // SAFETY: the caller guarantees it; the other one only checks whether there is a name.
    unsafe {
        let mut found = core::mem::MaybeUninit::<system::DisplayDevice>::zeroed();
        let found = found.as_mut_ptr();
        if system::EnumDisplayDevicesA(adapter.cast(), index, found, flags) == FALSE {
            return FALSE;
        }
        let (found, target) = (&*found, &mut *target);
        let copy = |target: &mut [u16], source: &[u8]| {
            let units = target.iter_mut().zip(source);
            units.for_each(|(unit, &byte)| *unit = byte as u16);
        };
        copy(&mut target.name, &found.name);
        copy(&mut target.description, &found.description);
        target.flags = found.flags;
        copy(&mut target.id, &found.id);
        copy(&mut target.key, &found.key);
    }
    TRUE
}

/// The screen is not changed through here: these return the error.
#[unsafe(no_mangle)]
pub extern "system" fn SetDisplayConfig(_: u32, _: u64, _: u32, _: u64, _: u32) -> u32 {
    NOT_SUPPORTED
}

#[unsafe(no_mangle)]
pub extern "system" fn DisplayConfigSetDeviceInfo(_: u64) -> u32 {
    NOT_SUPPORTED
}

/// Everything is seen at the same scale: the points are the same.
#[unsafe(no_mangle)]
pub extern "system" fn PhysicalToLogicalPointForPerMonitorDPI(_: u64, _: *mut Point) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn LogicalToPhysicalPointForPerMonitorDPI(_: u64, _: *mut Point) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn PhysicalToLogicalPoint(_: u64, _: *mut Point) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn LogicalToPhysicalPoint(_: u64, _: *mut Point) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsValidDpiAwarenessContext(context: i64) -> Bool {
    (-5..=-1).contains(&context) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn InheritWindowMonitor(window: u64, _other: u64) -> Bool {
    window::IsWindow(window)
}

/// From left to right.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessDefaultLayout(layout: *mut u32) -> Bool {
    if layout.is_null() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *layout = 0 };
    TRUE
}

/// It is not set the other way around.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDefaultLayout(layout: u32) -> Bool {
    if layout == 0 {
        return TRUE;
    }
    set_error(NOT_SUPPORTED);
    FALSE
}

// Procesos.

/// Waits for a newly opened program to show something and handle its messages.
#[unsafe(no_mangle)]
pub extern "system" fn WaitForInputIdle(process: u64, ms: u32) -> u32 {
    const STEP: u32 = 20;
    const FAILED: u32 = u32::MAX;
    const STILL_RUNNING: u32 = 0x102;
    // SAFETY: they only look at a handle of the program.
    unsafe {
        let id = GetProcessId(process);
        if id == 0 {
            return FAILED;
        }
        let mut waited = 0;
        loop {
            let is_ready = |&window: &u64| {
                info(window).is_some_and(|info| info.process == id)
                    && system::IsHungAppWindow(window) == FALSE
            };
            if children(0).iter().any(is_ready) {
                return 0;
            }
            if ms != u32::MAX && waited >= ms {
                return STILL_RUNNING;
            }
            // If it ends, it was not a program with windows.
            if WaitForSingleObject(process, STEP) != STILL_RUNNING {
                return FAILED;
            }
            waited += STEP;
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn IsGUIThread(_convert: Bool) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsImmersiveProcess(_process: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn DisableProcessWindowsGhosting() {}

/// It only limits the processes of a job, which are not limited here.
#[unsafe(no_mangle)]
pub extern "system" fn UserHandleGrantAccess(_object: u64, _job: u64, _grant: Bool) -> Bool {
    TRUE
}

/// There is no session to lock.
#[unsafe(no_mangle)]
pub extern "system" fn LockWorkStation() -> Bool {
    set_error(NOT_SUPPORTED);
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn LockSetForegroundWindow(_how: u32) -> Bool {
    TRUE
}

/// As if there were no permission: input cannot be blocked.
#[unsafe(no_mangle)]
pub extern "system" fn BlockInput(_block: Bool) -> Bool {
    const ACCESS_DENIED: u32 = 5;
    set_error(ACCESS_DENIED);
    FALSE
}

/// The reason why a program does not want a shutdown. Nobody asks for it when shutting down, so it
/// is only stored.
static REASONS: comun::user::Lock<Vec<(u64, Vec<u16>)>> = comun::user::Lock::new(Vec::new());

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShutdownBlockReasonCreate(window: u64, reason: *const u16) -> Bool {
    if with(window, |_| ()).is_none() {
        return FALSE;
    }
    // SAFETY: the caller guarantees it.
    let reason = unsafe { units(reason) }.to_vec();
    let mut reasons = REASONS.lock();
    reasons.retain(|(other, _)| *other != window);
    reasons.push((window, reason));
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ShutdownBlockReasonDestroy(window: u64) -> Bool {
    let mut reasons = REASONS.lock();
    let before = reasons.len();
    reasons.retain(|(other, _)| *other != window);
    (reasons.len() != before) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShutdownBlockReasonQuery(
    window: u64,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    let reasons = REASONS.lock();
    let Some((_, reason)) = reasons.iter().find(|(other, _)| *other == window) else {
        return FALSE;
    };
    // SAFETY: the caller guarantees it.
    unsafe {
        let room = size.replace(reason.len() as u32 + 1);
        crate::text::give(reason, target, room as i32);
    }
    TRUE
}

// Mensajes.

type Answered = unsafe extern "system" fn(u64, u32, u64, u64);

/// Sends the message and reports the answer. It waits right here, without going on in the meantime.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageCallbackW(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    answered: Option<Answered>,
    data: u64,
) -> Bool {
    const EVERYONE: u64 = 0xFFFF;
    let targets = match window {
        EVERYONE => children(0),
        window => [window].into(),
    };
    for window in targets {
        if info(window).is_none() {
            return FALSE;
        }
        let result = send(window, message, wparam, lparam);
        if let Some(answered) = answered {
            // SAFETY: it is the program's function for this.
            unsafe { answered(window, message, data, result) };
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SendMessageCallbackA(
    window: u64,
    message: u32,
    wparam: u64,
    lparam: u64,
    answered: Option<Answered>,
    data: u64,
) -> Bool {
    unsafe { SendMessageCallbackW(window, message, wparam, lparam, answered, data) }
}

/// To all top-level windows, waiting for their answer or not.
#[unsafe(no_mangle)]
pub extern "system" fn BroadcastSystemMessageW(
    flags: u32,
    _to: *mut u32,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> i32 {
    const QUERY: u32 = 1;
    const POST: u32 = 0x10;
    const DENY: u64 = 0x424D_5144;
    for window in children(0) {
        if flags & POST != 0 {
            crate::message::post(window, message, wparam, lparam);
        } else if send(window, message, wparam, lparam) == DENY && flags & QUERY != 0 {
            return 0;
        }
    }
    1
}

#[unsafe(no_mangle)]
pub extern "system" fn BroadcastSystemMessageA(
    flags: u32,
    to: *mut u32,
    message: u32,
    wparam: u64,
    lparam: u64,
) -> i32 {
    BroadcastSystemMessageW(flags, to, message, wparam, lparam)
}

#[unsafe(no_mangle)]
pub extern "system" fn IsWinEventHookInstalled(_event: u32) -> Bool {
    FALSE
}

// Ventanas.

#[unsafe(no_mangle)]
pub extern "system" fn RealChildWindowFromPoint(window: u64, point: Point) -> u64 {
    // Without those that are not visible or the transparent ones.
    window::ChildWindowFromPointEx(window, point, 1 | 4)
}

/// Hides or shows again those that depend on a window.
#[unsafe(no_mangle)]
pub extern "system" fn ShowOwnedPopups(owner: u64, show: Bool) -> Bool {
    const HIDDEN: &str = "mi-os: escondida con su dueña\0";
    if info(owner).is_none() {
        return FALSE;
    }
    let name: Vec<u16> = HIDDEN.encode_utf16().collect();
    let name = name.as_ptr() as u64;
    for window in children(0) {
        let Some(info) = info(window).filter(|info| info.owner == owner) else {
            continue;
        };
        // Only those hidden this way come back. SAFETY: the name ends in a null.
        unsafe {
            if show == FALSE && info.visible != 0 {
                window::SetPropW(window, name, 1);
                ShowWindow(window, 0);
            } else if show != FALSE && window::RemovePropW(window, name) != 0 {
                ShowWindow(window, 8);
            }
        }
    }
    TRUE
}

/// `UPDATELAYEREDWINDOWINFO`.
#[repr(C)]
pub struct LayerInfo {
    size: u32,
    context: u64,
    position: *const Point,
    area: *const Point,
    source: u64,
    source_position: *const Point,
    key: u32,
    blend: *const [u8; 4],
    flags: u32,
    dirty: *const Rect,
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn UpdateLayeredWindowIndirect(
    window: u64,
    given: *const LayerInfo,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        let Some(given) = given.as_ref() else {
            set_error(error::INVALID_PARAMETER);
            return FALSE;
        };
        UpdateLayeredWindow(
            window,
            given.context,
            given.position,
            given.area,
            given.source,
            given.source_position,
            given.key,
            given.blend,
            given.flags,
        )
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowContextHelpId(window: u64, _id: u32) -> Bool {
    window::IsWindow(window)
}

/// Windows do not snap to the sides.
#[unsafe(no_mangle)]
pub extern "system" fn IsWindowArranged(_window: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowWord(window: u64, index: i32) -> u16 {
    let read = |window: &mut window::Window| {
        let bytes = window.extra.get(index as usize..index as usize + 2)?;
        Some(u16::from_le_bytes([bytes[0], bytes[1]]))
    };
    let found = usize::try_from(index)
        .ok()
        .and(with(window, read))
        .flatten();
    if found.is_none() {
        set_error(error::INVALID_INDEX);
    }
    found.unwrap_or(0)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowWord(window: u64, index: i32, new: u16) -> u16 {
    let old = GetWindowWord(window, index);
    with(window, |window| {
        let bytes = window.extra.get_mut(index as usize..index as usize + 2);
        if let Some(bytes) = bytes {
            bytes.copy_from_slice(&new.to_le_bytes());
        }
    });
    old
}

/// `TITLEBARINFO`: where the title is, and the state of it and of each button.
#[repr(C)]
pub struct TitleInfo {
    size: u32,
    area: Rect,
    states: [u32; 6],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetTitleBarInfo(window: u64, target: *mut TitleInfo) -> Bool {
    const FOCUSABLE: u32 = 0x10_0000;
    const INVISIBLE: u32 = 0x8000;
    const UNAVAILABLE: u32 = 1;
    // SAFETY: the caller guarantees it.
    let (Some(info), Some(target)) = (info(window), unsafe { target.as_mut() }) else {
        return FALSE;
    };
    if target.size as usize != size_of::<TitleInfo>() {
        set_error(error::INVALID_PARAMETER);
        return FALSE;
    }
    let style = info.style;
    let has_title = style & ws::CAPTION == ws::CAPTION;
    let bottom = info.client.top - (frame::bar_area(window).is_some() as i32) * frame::MENU;
    target.area = Rect::new(
        info.client.left,
        bottom - frame::CAPTION,
        info.client.right,
        bottom,
    );
    let button = |bit: u32| match style & (ws::MINIMIZE_BOX | ws::MAXIMIZE_BOX) {
        _ if style & ws::SYSTEM_MENU == 0 => INVISIBLE,
        0 if bit != 0 => INVISIBLE,
        boxes if bit != 0 && boxes & bit == 0 => UNAVAILABLE,
        _ => 0,
    };
    // The title, one that is not used, minimize, maximize, help and close.
    target.states = [
        FOCUSABLE | if has_title { 0 } else { INVISIBLE },
        0,
        button(ws::MINIMIZE_BOX),
        button(ws::MAXIMIZE_BOX),
        INVISIBLE,
        button(0),
    ];
    TRUE
}

/// Where to put a window that comes out of a point, without leaving the screen or covering an area.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CalculatePopupWindowPosition(
    anchor: *const Point,
    size: *const Point,
    flags: u32,
    exclude: *const Rect,
    target: *mut Rect,
) -> Bool {
    const CENTER: u32 = 4;
    const RIGHT: u32 = 8;
    const MIDDLE: u32 = 0x10;
    const BOTTOM: u32 = 0x20;
    const VERTICAL: u32 = 0x40;
    const WORK_AREA: u32 = 0x1_0000;
    // SAFETY: the caller guarantees it.
    unsafe {
        let (Some(anchor), Some(size), Some(target)) =
            (anchor.as_ref(), size.as_ref(), target.as_mut())
        else {
            set_error(error::INVALID_PARAMETER);
            return FALSE;
        };
        let limit = match flags & WORK_AREA {
            0 => window::screen(),
            _ => window::work_area(),
        };
        let x = match flags {
            flags if flags & RIGHT != 0 => anchor.x - size.x,
            flags if flags & CENTER != 0 => anchor.x - size.x / 2,
            _ => anchor.x,
        };
        let y = match flags {
            flags if flags & BOTTOM != 0 => anchor.y - size.y,
            flags if flags & MIDDLE != 0 => anchor.y - size.y / 2,
            _ => anchor.y,
        };
        let inside = |x: i32, y: i32| {
            let x = x.min(limit.right - size.x).max(limit.left);
            let y = y.min(limit.bottom - size.y).max(limit.top);
            Rect::sized(x, y, size.x, size.y)
        };
        let mut place = inside(x, y);
        if let Some(exclude) = exclude.as_ref()
            && !place.intersect(exclude).is_empty()
        {
            let around = match flags & VERTICAL {
                0 => [
                    inside(exclude.right, y),
                    inside(exclude.left - size.x, y),
                    inside(x, exclude.bottom),
                    inside(x, exclude.top - size.y),
                ],
                _ => [
                    inside(x, exclude.bottom),
                    inside(x, exclude.top - size.y),
                    inside(exclude.right, y),
                    inside(exclude.left - size.x, y),
                ],
            };
            let free = |place: &Rect| place.intersect(exclude).is_empty();
            place = around.into_iter().find(free).unwrap_or(place);
        }
        *target = place;
    }
    TRUE
}

/// Removes from the clipping of a context what the window still has to draw.
#[unsafe(no_mangle)]
pub extern "system" fn ExcludeUpdateRgn(context: u64, window: u64) -> i32 {
    let area = info(window).map_or(Rect::default(), |info| info.update);
    // SAFETY: it only changes the clipping.
    unsafe { ExcludeClipRect(context, area.left, area.top, area.right, area.bottom) }
}

/// Waits to see whether, with the button pressed, it is dragged or released.
#[unsafe(no_mangle)]
pub extern "system" fn DragDetect(window: u64, start: Point) -> Bool {
    const DISTANCE: i32 = 4;
    let mut dragged = false;
    frame::drag(window, |message| match message.message {
        wm::LEFT_UP => false,
        wm::KEY_DOWN => message.wparam != key::ESCAPE,
        wm::MOUSE_MOVE => {
            let far = |a: i32, b: i32| (a - b).abs() >= DISTANCE;
            dragged = far(message.x, start.x) || far(message.y, start.y);
            !dragged
        }
        _ => true,
    });
    dragged as Bool
}

/// The old help programs no longer exist in Windows either.
#[unsafe(no_mangle)]
pub extern "system" fn WinHelpW(_: u64, _: *const u16, _: u32, _: u64) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn WinHelpA(_: u64, _: *const u8, _: u32, _: u64) -> Bool {
    FALSE
}

// Punteros e iconos.

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateCursor(
    _: u64,
    hot_x: i32,
    hot_y: i32,
    width: i32,
    height: i32,
    mask: *const u8,
    color: *const u8,
) -> u64 {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateBitmap(width: i32, height: i32, planes: u32, depth: u32, bits: *const u8) -> u64;
    }
    // SAFETY: the caller guarantees the sizes.
    unsafe {
        let mask = CreateBitmap(width, height, 1, 1, mask);
        let color = CreateBitmap(width, height, 1, 1, color);
        let info = IconInfo::cursor((hot_x as u32, hot_y as u32), mask, color);
        let cursor = icon::CreateIconIndirect(&info);
        DeleteObject(mask);
        DeleteObject(color);
        cursor
    }
}

/// The number of the image that best suits a size, in a group from the resources.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupIconIdFromDirectoryEx(
    data: *const u8,
    is_icon: Bool,
    width: i32,
    _height: i32,
    _flags: u32,
) -> i32 {
    const HEADER: usize = 6;
    const ENTRY: usize = 14;
    if data.is_null() {
        return 0;
    }
    let wanted = if width == 0 { 32 } else { width };
    // SAFETY: the group says how many it carries.
    unsafe {
        let count = data.add(4).cast::<u16>().read_unaligned() as usize;
        let entries = core::slice::from_raw_parts(data.add(HEADER), count * ENTRY);
        let choices = entries.as_chunks::<ENTRY>().0.iter().map(|entry| {
            // In pointers, the width takes up two bytes.
            let width = match is_icon {
                FALSE => u16::from_le_bytes([entry[0], entry[1]]) as i32,
                _ => entry[0] as i32,
            };
            let width = if width == 0 { 256 } else { width };
            let depth = u16::from_le_bytes([entry[6], entry[7]]);
            let id = u16::from_le_bytes([entry[12], entry[13]]);
            ((width < wanted, (width - wanted).abs(), !depth), id)
        });
        choices.min().map_or(0, |(_, id)| id as i32)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn LookupIconIdFromDirectory(data: *const u8, is_icon: Bool) -> i32 {
    unsafe { LookupIconIdFromDirectoryEx(data, is_icon, 0, 0, 0) }
}
