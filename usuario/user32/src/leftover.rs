//! What was left: enumerating properties, the old hooks, the "physical" names of the pointer, which
//! with a single scale are the usual ones, and what does not exist here.

use crate::icon::{GetIconInfoExW, IconInfoEx};
use crate::input::{GetCursorPos, SetCursorPos};
use crate::menu;
use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use alloc::string::String;
use alloc::vec::Vec;

const NOT_SUPPORTED: u32 = 50;
const INVALID_PARAMETER: u32 = 87;

fn refuse(error: u32) -> u64 {
    set_error(error);
    0
}

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    // No touch screens, no simulated pointers, no old text editors, no DDE with someone else's
    // identity.
    refuse(NOT_SUPPORTED) => u64 {
        CreateSyntheticPointerDevice InitializeTouchInjection InjectSyntheticPointerInput
        InjectTouchInput RegisterPointerInputTarget RegisterPointerInputTargetEx
        UnregisterPointerInputTarget UnregisterPointerInputTargetEx ConsoleControl
        SetAdditionalForegroundBoostProcesses SetProcessRestrictionExemption
        DdeSetQualityOfService ImpersonateDdeClientWindow IMPGetIMEA IMPGetIMEW IMPQueryIMEA
        IMPQueryIMEW IMPSetIMEA IMPSetIMEW SendIMEMessageExA SendIMEMessageExW WINNLSEnableIME
        WINNLSGetIMEHotkey GetAltTabInfoA GetAltTabInfoW GetUnpredictedMessagePos
        GetCIMSSM DragObject
    }
    0 => u64 { DestroySyntheticPointerDevice CancelShutdown SetDebugErrorLevel }
    FALSE => Bool { WINNLSGetEnableStatus IsWow64Message }
    // The queue of each thread has no limit.
    TRUE => Bool { SetMessageQueue SoundSentry RegisterForTooltipDismissNotification }
}

// --- Properties of a window ---

type Told = unsafe extern "system" fn(u64, u64, u64) -> Bool;
type ToldEx = unsafe extern "system" fn(u64, u64, u64, u64) -> Bool;

/// They are copied first: the function can remove the one it is seeing. Names that are a number are
/// given as a number.
unsafe fn properties(window: u64, narrow: bool, tell: &dyn Fn(u64, u64) -> Bool) -> i32 {
    let Some(all) = crate::window::properties(window) else {
        return -1;
    };
    let mut result = -1;
    for (name, value) in all {
        result = match name[..] {
            [0, number] => tell(number as u64, value),
            _ if narrow => {
                let name = String::from_utf16_lossy(&name) + "\0";
                tell(name.as_ptr() as u64, value)
            }
            _ => {
                let name: Vec<u16> = name.iter().copied().chain([0]).collect();
                tell(name.as_ptr() as u64, value)
            }
        };
        if result == FALSE {
            break;
        }
    }
    result
}

macro_rules! properties {
    ($($name:ident $extended:ident $narrow:literal;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(window: u64, told: Told) -> i32 {
            // SAFETY: it is the program's function, with what it expects.
            unsafe { properties(window, $narrow, &|name, value| told(window, name, value)) }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $extended(window: u64, told: ToldEx, data: u64) -> i32 {
            // SAFETY: igual.
            unsafe {
                properties(window, $narrow, &|name, value| told(window, name, value, data))
            }
        }
    )* };
}

properties! {
    EnumPropsW EnumPropsExW false;
    EnumPropsA EnumPropsExA true;
}

// --- Nombres antiguos ---

macro_rules! old_hooks {
    ($($name:ident = $new:ident;)*) => { $(
        /// For the thread that requests it.
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(kind: i32, procedure: Option<crate::hooks::Procedure>) -> u64 {
            // SAFETY: it has no requirements.
            crate::hooks::$new(kind, procedure, 0, unsafe { GetCurrentThreadId() })
        }
    )* };
}

old_hooks! {
    SetWindowsHookA = SetWindowsHookExA;
    SetWindowsHookW = SetWindowsHookExW;
}

macro_rules! change_menu {
    ($($name:ident = $insert:path, $modify:path, $append:path;)*) => { $(
        /// What today is five functions: the what goes among the options.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            menu: u64,
            item: u32,
            text: u64,
            id: u32,
            flags: u32,
        ) -> Bool {
            const APPEND: u32 = 0x100;
            const CHANGE: u32 = 0x80;
            const DELETE: u32 = 0x200;
            const REMOVE: u32 = 0x1000;
            let kept = flags & !(APPEND | CHANGE | DELETE | REMOVE);
            let id = id as u64;
            // SAFETY: the caller guarantees it.
            unsafe {
                match () {
                    () if flags & APPEND != 0 => $append(menu, kept, id, text),
                    () if flags & DELETE != 0 => menu::DeleteMenu(menu, item, kept),
                    () if flags & CHANGE != 0 => $modify(menu, item, kept, id, text),
                    () if flags & REMOVE != 0 => menu::RemoveMenu(menu, item, kept),
                    () => $insert(menu, item, kept, id, text),
                }
            }
        }
    )* };
}

change_menu! {
    ChangeMenuW = menu::InsertMenuW, menu::ModifyMenuW, menu::AppendMenuW;
    ChangeMenuA =
        crate::narrow_calls::InsertMenuA, crate::narrow_calls::ModifyMenuA, menu::AppendMenuA;
}

/// Whether there is any pop-up window in view.
#[unsafe(no_mangle)]
pub extern "system" fn AnyPopup() -> Bool {
    let all = children(0);
    let is_shown = |window: u64| crate::window::IsWindowVisible(window) != FALSE;
    let is_popup = |&window: &u64| crate::window::GetWindow(window, 4) != 0 && is_shown(window);
    all.iter().any(is_popup) as Bool
}

/// `CharToOemW`: both code pages are UTF-8.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CharToOemW(source: *const u16, target: *mut u8) -> Bool {
    if source.is_null() || target.is_null() || source.cast() == target.cast_const() {
        return FALSE;
    }
    // SAFETY: the caller guarantees it. The text ends in a null.
    unsafe {
        let text = String::from_utf16_lossy(crate::text::units(source)) + "\0";
        target.copy_from_nonoverlapping(text.as_ptr(), text.len());
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OemToCharW(source: *const u8, target: *mut u16) -> Bool {
    if source.is_null() || target.is_null() || source == target.cast() {
        return FALSE;
    }
    // SAFETY: the caller guarantees it. The text ends in a null.
    unsafe {
        let text = core::ffi::CStr::from_ptr(source.cast()).to_string_lossy();
        for (at, unit) in text.encode_utf16().chain([0]).enumerate() {
            *target.add(at) = unit;
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn OemToCharBuffW(
    source: *const u8,
    target: *mut u16,
    count: u32,
) -> Bool {
    if source.is_null() || target.is_null() || source == target.cast() {
        return FALSE;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let bytes = core::slice::from_raw_parts(source, count as usize);
        let text = String::from_utf8_lossy(bytes);
        for (at, unit) in text.encode_utf16().take(count as usize).enumerate() {
            *target.add(at) = unit;
        }
    }
    TRUE
}

/// The key and those that must be pressed with it to type a character of a console.
#[unsafe(no_mangle)]
pub extern "system" fn OemKeyScan(unit: u16) -> u32 {
    let key = crate::keyboard::VkKeyScanW(unit);
    if key == -1 {
        return u32::MAX;
    }
    let scan = crate::keyboard::MapVirtualKeyW(key as u32 & 0xFF, 0);
    scan & 0xFF | (key as u32 >> 8 & 0xFF) << 16
}

#[unsafe(no_mangle)]
pub extern "system" fn GetKBCodePage() -> u32 {
    65001
}

#[unsafe(no_mangle)]
pub extern "system" fn SetLastErrorEx(error: u32, _kind: u32) {
    set_error(error);
}

macro_rules! broadcasts {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(
            flags: u32,
            to: *mut u32,
            message: u32,
            wparam: u64,
            lparam: u64,
            _information: u64,
        ) -> i32 {
            crate::other::BroadcastSystemMessageW(flags, to, message, wparam, lparam)
        }
    )* };
}

broadcasts! { BroadcastSystemMessageExA BroadcastSystemMessageExW }

#[unsafe(no_mangle)]
pub extern "system" fn RegisterDeviceNotificationA(window: u64, what: u64, flags: u32) -> u64 {
    crate::watch::RegisterDeviceNotificationW(window, what, flags)
}

// --- Escritorios ---

#[unsafe(no_mangle)]
pub extern "system" fn CreateDesktopExW(
    name: *const u16,
    device: u64,
    mode: u64,
    flags: u32,
    access: u32,
    security: u64,
    _heap: u32,
    _reserved: u64,
) -> u64 {
    crate::desktop::CreateDesktopW(name, device, mode, flags, access, security)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateDesktopExA(
    name: *const u8,
    device: u64,
    mode: u64,
    flags: u32,
    access: u32,
    security: u64,
    _heap: u32,
    _reserved: u64,
) -> u64 {
    // SAFETY: the caller guarantees it.
    unsafe { crate::desktop::CreateDesktopA(name, device, mode, flags, access, security) }
}

/// The caller's function, which wants the names in bytes, and its data.
struct Narrow {
    told: unsafe extern "system" fn(*const u8, u64) -> Bool,
    data: u64,
}

unsafe extern "system" fn narrow(name: *const u16, to: u64) -> Bool {
    // SAFETY: it is what the two below set, and it lives as long as this lasts.
    unsafe {
        let to = &*(to as *const Narrow);
        let name = String::from_utf16_lossy(crate::text::units(name)) + "\0";
        (to.told)(name.as_ptr(), to.data)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDesktopsA(
    station: u64,
    told: unsafe extern "system" fn(*const u8, u64) -> Bool,
    data: u64,
) -> Bool {
    let to = Narrow { told, data };
    crate::desktop::EnumDesktopsW(station, narrow, &raw const to as u64)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumWindowStationsA(
    told: unsafe extern "system" fn(*const u8, u64) -> Bool,
    data: u64,
) -> Bool {
    let to = Narrow { told, data };
    crate::desktop::EnumWindowStationsW(narrow, &raw const to as u64)
}

/// `SECURITY_DESCRIPTOR` without owner or permissions: everyone can do everything, which is how it
/// is.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserObjectSecurity(
    _object: u64,
    _what: *const u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const SELF_RELATIVE: u16 = 0x8000;
    const INSUFFICIENT_BUFFER: u32 = 122;
    let mut descriptor = [0u8; 20];
    descriptor[0] = 1;
    descriptor[2..4].copy_from_slice(&SELF_RELATIVE.to_le_bytes());
    // SAFETY: the caller guarantees it.
    unsafe {
        if !needed.is_null() {
            *needed = descriptor.len() as u32;
        }
        if target.is_null() || (size as usize) < descriptor.len() {
            return refuse(INSUFFICIENT_BUFFER) as Bool;
        }
        target.copy_from_nonoverlapping(descriptor.as_ptr(), descriptor.len());
    }
    TRUE
}

/// It is accepted, but changes nothing: there is a single user.
#[unsafe(no_mangle)]
pub extern "system" fn SetUserObjectSecurity(object: u64, _what: u64, _security: u64) -> Bool {
    (object != 0) as Bool
}

// --- Escala ---

/// That of every program: a point is a point.
const PER_MONITOR: i64 = -4;
const DPI: u32 = 96;

#[unsafe(no_mangle)]
pub extern "system" fn GetDpiAwarenessContextForProcess(_process: u64) -> i64 {
    PER_MONITOR
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDpiForProcess(_process: u64) -> u32 {
    DPI
}

/// Only those that do not adapt to each screen have a fixed one.
#[unsafe(no_mangle)]
pub extern "system" fn GetDpiFromDpiAwarenessContext(context: i64) -> u32 {
    if matches!(context, -3 | -4) { 0 } else { DPI }
}

macro_rules! remembered {
    ($($get:ident $set:ident $($of:ident)?;)*) => { $(
        /// With a single scale it does not matter what is requested.
        #[unsafe(no_mangle)]
        pub extern "system" fn $get($($of: u64)?) -> i32 {
            $(_ = $of;)?
            0
        }
    )* };
}

remembered! {
    GetThreadDpiHostingBehavior SetThreadDpiHostingBehavior;
    GetWindowDpiHostingBehavior SetWindowDpiHostingBehavior window;
    GetDialogDpiChangeBehavior SetDialogDpiChangeBehavior window;
    GetDialogControlDpiChangeBehavior SetDialogControlDpiChangeBehavior window;
}

/// Returns the previous one.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadDpiHostingBehavior(_behavior: i32) -> i32 {
    0
}

macro_rules! dialog_changes {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(window: u64, _mask: i32, _values: i32) -> Bool {
            crate::window::IsWindow(window)
        }
    )* };
}

dialog_changes! { SetDialogDpiChangeBehavior SetDialogControlDpiChangeBehavior }

#[unsafe(no_mangle)]
pub extern "system" fn SetPhysicalCursorPos(x: i32, y: i32) -> Bool {
    SetCursorPos(x, y)
}

/// `MOUSEMOVEPOINT`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MovePoint {
    x: i32,
    y: i32,
    time: u32,
    extra: u64,
}

/// The last places of the pointer: only the current one is known.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMouseMovePointsEx(
    size: u32,
    from: *const MovePoint,
    target: *mut MovePoint,
    count: i32,
    _resolution: u32,
) -> i32 {
    const POINT_NOT_FOUND: u32 = 1171;
    const MOST: i32 = 64;
    if size as usize != size_of::<MovePoint>() || !(0..=MOST).contains(&count) {
        set_error(INVALID_PARAMETER);
        return -1;
    }
    let mut now = Point { x: 0, y: 0 };
    // SAFETY: the caller guarantees it.
    unsafe {
        GetCursorPos(&mut now);
        // Only the low part is looked at, which is what messages give.
        let is_same = |one: i32, other: i32| one as u16 == other as u16;
        if !is_same((*from).x, now.x) || !is_same((*from).y, now.y) {
            set_error(POINT_NOT_FOUND);
            return -1;
        }
        if count == 0 {
            return 0;
        }
        *target = MovePoint {
            x: now.x,
            y: now.y,
            time: GetTickCount(),
            extra: 0,
        };
    }
    1
}

// --- Menus, icons and clipboard ---

/// `MENUINFO`, to request only the help.
fn help_info(help: u32) -> crate::menu_info::MenuInfo {
    crate::menu_info::MenuInfo::with_help(help)
}

#[unsafe(no_mangle)]
pub extern "system" fn SetMenuContextHelpId(menu: u64, help: u32) -> Bool {
    // SAFETY: vive mientras dura.
    unsafe { crate::menu_info::SetMenuInfo(menu, &help_info(help)) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetMenuContextHelpId(menu: u64) -> u32 {
    let mut info = help_info(0);
    // SAFETY: igual.
    unsafe { crate::menu_info::GetMenuInfo(menu, &mut info) };
    info.help()
}

/// `ICONINFOEXA`, which up to the names is the same as the other one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetIconInfoExA(icon: u64, target: *mut u8) -> Bool {
    /// Where the number ends and the names begin.
    const NAMES: usize = 34;
    // SAFETY: the caller guarantees it. What comes before the names has the same size.
    unsafe {
        let size = target.cast::<u32>().read();
        // With the padding at the end, if counted properly, or just enough.
        if size as usize != (NAMES + 520).next_multiple_of(8) {
            return FALSE;
        }
        let mut wide: IconInfoEx = core::mem::zeroed();
        let wide = &raw mut wide;
        wide.cast::<u32>().write(size_of::<IconInfoEx>() as u32);
        if GetIconInfoExW(icon, wide) == FALSE {
            return FALSE;
        }
        target.copy_from_nonoverlapping(wide.cast(), NAMES);
        target.cast::<u32>().write(size);
        *target.add(NAMES) = 0;
        *target.add(NAMES + 260) = 0;
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PrivateExtractIconsA(
    name: *const u8,
    index: i32,
    width: i32,
    height: i32,
    icons: *mut u64,
    ids: *mut u32,
    count: u32,
    flags: u32,
) -> u32 {
    // SAFETY: the caller guarantees it.
    unsafe {
        let name = crate::text::wide(name);
        let name = name.as_ptr();
        crate::extract::PrivateExtractIconsW(name, index, width, height, icons, ids, count, flags)
    }
}

/// The pointers of the whole system cannot be changed: it disposes of the given one, as if it had
/// been set, and says no.
#[unsafe(no_mangle)]
pub extern "system" fn SetSystemCursor(_cursor: u64, _which: u32) -> Bool {
    refuse(NOT_SUPPORTED) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn SetDoubleClickTime(time: u32) -> Bool {
    // It is fixed: only requesting the current one, or the default one, is valid.
    (time == 0 || time == crate::input::GetDoubleClickTime()) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUpdatedClipboardFormats(
    target: *mut u32,
    count: u32,
    written: *mut u32,
) -> Bool {
    const INSUFFICIENT_BUFFER: u32 = 122;
    let (formats, _) = crate::clipboard::formats();
    // SAFETY: the caller guarantees it.
    unsafe {
        *written = formats.len() as u32;
        if (count as usize) < formats.len() {
            return refuse(INSUFFICIENT_BUFFER) as Bool;
        }
        target.copy_from_nonoverlapping(formats.as_ptr(), formats.len());
    }
    TRUE
}

/// The visual feedback of touches: it is all enabled and there is none.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowFeedbackSetting(
    _window: u64,
    _feedback: i32,
    _flags: u32,
    size: *mut u32,
    value: *mut Bool,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        if size.is_null() || *size != 4 || value.is_null() {
            return refuse(INVALID_PARAMETER) as Bool;
        }
    }
    // It has not been changed for this window.
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowFeedbackSetting(
    window: u64,
    _feedback: i32,
    _flags: u32,
    _size: u32,
    _value: u64,
) -> Bool {
    crate::window::IsWindow(window)
}

/// `GESTURECONFIG`: no gesture, which is what arrives.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetGestureConfig(
    window: u64,
    _reserved: u32,
    _flags: u32,
    count: *mut u32,
    _target: *mut u32,
    size: u32,
) -> Bool {
    // SAFETY: the caller guarantees it.
    unsafe {
        if crate::window::IsWindow(window) == FALSE || size != 12 || count.is_null() {
            return refuse(INVALID_PARAMETER) as Bool;
        }
        *count = 0;
    }
    TRUE
}

/// Of the program that created the window, if it is this one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowModuleFileNameW(
    window: u64,
    target: *mut u16,
    size: u32,
) -> u32 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetModuleFileNameW(module: u64, target: *mut u16, size: u32) -> u32;
    }
    const INSTANCE: i32 = -6;
    let module = crate::window::GetWindowLongPtrW(window, INSTANCE);
    if module == 0 {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    unsafe { GetModuleFileNameW(module as u64, target, size) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowModuleFileNameA(
    window: u64,
    target: *mut u8,
    size: u32,
) -> u32 {
    let mut path = [0u16; 520];
    // SAFETY: the size is its own; the caller guarantees the rest.
    unsafe {
        let length = GetWindowModuleFileNameW(window, path.as_mut_ptr(), path.len() as u32);
        let text = String::from_utf16_lossy(&path[..length as usize]);
        let Some(room) = size.checked_sub(1).filter(|_| length != 0) else {
            return 0;
        };
        let end = text.floor_char_boundary(room as usize);
        target.copy_from_nonoverlapping(text.as_ptr(), end);
        *target.add(end) = 0;
        end as u32
    }
}

macro_rules! filters {
    ($($name:ident)*) => { $(
        /// Those that filter the messages of dialog boxes, menus and bars.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(message: *mut Message, code: i32) -> Bool {
            // SAFETY: the caller guarantees it.
            unsafe { crate::hooks::filter(message, code) as Bool }
        }
    )* };
}

filters! { CallMsgFilterA CallMsgFilterW }
