//! System metrics, monitors and other queries.

use crate::graphics;
use crate::native::*;
use crate::text::{give, give_narrow};
use crate::window::{screen, work_area};
use crate::{Bool, FALSE, TRUE, frame};
use alloc::vec::Vec;
use comun::nt::power;

const DPI: u32 = 96;
const NOT_SUPPORTED: u32 = 50;

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemMetrics(index: i32) -> i32 {
    let screen = screen();
    match index {
        0 | 78 => screen.right,                          // CXSCREEN, CXVIRTUALSCREEN
        1 | 79 => screen.bottom,                         // CYSCREEN, CYVIRTUALSCREEN
        16 => work_area().width(),                       // CXFULLSCREEN
        17 => work_area().height() - frame::CAPTION,     // CYFULLSCREEN
        2 | 3 | 20 | 21 => 17,                           // scroll bars
        23 => crate::mouse::options().is_swapped as i32, // SWAPBUTTON
        4 | 51 => frame::CAPTION,                        // CYCAPTION, CYSMCAPTION
        5 | 6 => 1,                                      // CXBORDER, CYBORDER
        7 | 8 => 3,                                      // CXFIXEDFRAME, CYFIXEDFRAME
        9 | 10 => 17,                                    // CYVTHUMB, CXHTHUMB
        11..=14 => 32,                                   // icons and pointers
        15 | 55 => frame::MENU - (index == 55) as i32,   // CYMENU, CYMENUSIZE
        19 | 75 => 1,                                    // MOUSEPRESENT, MOUSEWHEELPRESENT
        28 | 34 => 136,                                  // CXMIN, CXMINTRACK
        29 | 35 => 39,                                   // CYMIN, CYMINTRACK
        30 | 31 | 54 => 36 - (index == 31) as i32 * 14 - (index == 54) as i32 * 17,
        32 | 33 => frame::THICK,                       // CXFRAME, CYFRAME
        36 | 37 => 4,                                  // CXDOUBLECLK, CYDOUBLECLK
        38 | 39 => 75,                                 // CXICONSPACING, CYICONSPACING
        43 => 3,                                       // CMOUSEBUTTONS
        45 | 46 => 2,                                  // CXEDGE, CYEDGE
        47 | 48 => 160,                                // CXMINSPACING
        49 | 50 => 16,                                 // CXSMICON, CYSMICON
        52 | 53 => 22,                                 // CXSMSIZE
        57 => 160,                                     // CXMINIMIZED
        58 => 31,                                      // CYMINIMIZED
        59 => screen.right + 20,                       // CXMAXTRACK
        60 => screen.bottom + 20,                      // CYMAXTRACK
        61 => work_area().width() + 2 * frame::THICK,  // CXMAXIMIZED
        62 => work_area().height() + 2 * frame::THICK, // CYMAXIMIZED
        68 | 69 => 4,                                  // CXDRAG, CYDRAG
        71 | 72 => 15,                                 // CXMENUCHECK, CYMENUCHECK
        80 | 81 => 1,                                  // CMONITORS, SAMEDISPLAYFORMAT
        _ => 0,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemMetricsForDpi(index: i32, _: u32) -> i32 {
    GetSystemMetrics(index)
}

/// `LOGFONTW` of the system texts.
fn system_font() -> [u16; 46] {
    let mut font = [0u16; 46];
    font[0] = -12i16 as u16;
    font[1] = u16::MAX;
    font[8] = 400;
    let name = "Segoe UI".encode_utf16();
    font[14..]
        .iter_mut()
        .zip(name)
        .for_each(|(target, unit)| *target = unit);
    font
}

/// Changes what the bars leave free. Without a rectangle, it is the whole screen.
unsafe fn set_work_area(area: *const Rect, flags: u32) -> Bool {
    const TELL_ALL: u32 = 2;
    const SET_WORK_AREA: u64 = 0x2F;
    let mut area = match area.is_null() {
        true => screen(),
        false => unsafe { area.read_unaligned() },
    };
    if request(operation::WORK_AREA, 0, [address(&mut area), 1, 0, 0]).is_err() {
        return FALSE;
    }
    if flags & TELL_ALL != 0 {
        for window in children(0) {
            crate::message::post(window, wm::SETTING_CHANGE, SET_WORK_AREA, 0);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemParametersInfoW(
    action: u32,
    parameter: u32,
    target: *mut u8,
    flags: u32,
) -> Bool {
    let write = |value: i32| {
        if !target.is_null() {
            unsafe { target.cast::<i32>().write_unaligned(value) };
        }
        TRUE
    };
    // SAFETY: the caller guarantees what each action asks for.
    if let Some(done) = unsafe { crate::keyboard::parameter(action, parameter, target, flags) } {
        return done;
    }
    // SAFETY: the same.
    if let Some(done) = unsafe { crate::mouse::parameter(action, parameter, target, flags) } {
        return done;
    }
    match action {
        0x30 => {
            // SPI_GETWORKAREA
            unsafe { target.cast::<Rect>().write_unaligned(work_area()) };
            TRUE
        }
        0x2F => unsafe { set_work_area(target.cast(), flags) }, // SPI_SETWORKAREA
        0x1F => {
            // SPI_GETICONTITLELOGFONT
            unsafe { target.cast::<[u16; 46]>().write_unaligned(system_font()) };
            TRUE
        }
        0x29 => {
            // SPI_GETNONCLIENTMETRICS: nine metrics and five fonts among them.
            const FONT: usize = 92;
            const LEAST: u32 = 500;
            if parameter < LEAST {
                return FALSE;
            }
            unsafe {
                let numbers = |at: usize, values: &[i32]| {
                    for (index, value) in values.iter().enumerate() {
                        target
                            .add(at + index * 4)
                            .cast::<i32>()
                            .write_unaligned(*value);
                    }
                };
                let font = |at: usize| {
                    target
                        .add(at)
                        .cast::<[u16; 46]>()
                        .write_unaligned(system_font())
                };
                numbers(4, &[1, 17, 17, 36, 22]);
                font(24);
                numbers(24 + FONT, &[22, 22]);
                font(32 + FONT);
                numbers(32 + 2 * FONT, &[19, 19]);
                font(40 + 2 * FONT);
                font(40 + 3 * FONT);
                font(40 + 4 * FONT);
                if parameter > LEAST {
                    numbers(40 + 5 * FONT, &[4]);
                }
            }
            TRUE
        }
        // SPI_GETDESKWALLPAPER, with the size in units.
        0x73 => unsafe { crate::appearance::wallpaper(target.cast(), parameter) },
        0x14 => unsafe { set_wallpaper(target.cast(), flags) }, // SPI_SETDESKWALLPAPER
        0x57 => crate::pointers::load() as Bool,                // SPI_SETCURSORS
        0x26 => write(1),                                       // SPI_GETDRAGFULLWINDOWS
        0x4A => write(1),                                       // SPI_GETFONTSMOOTHING
        0x42 => FALSE,                                          // SPI_GETHIGHCONTRAST
        // With grays: windrost fonts do not use the three colors of each pixel.
        0x200A => write(1),          // SPI_GETFONTSMOOTHINGTYPE
        0x200C => write(1400),       // SPI_GETFONTSMOOTHINGCONTRAST
        0x1002..=0x2000 => write(0), // efectos: ninguno
        _ => FALSE,
    }
}

unsafe fn set_wallpaper(path: *const u16, flags: u32) -> Bool {
    /// `SPIF_SENDCHANGE`.
    const TELL_ALL: u32 = 2;
    const SET_WALLPAPER: u64 = 0x14;
    // Null, and also -1, ask for the one of the system, which has none.
    let path = match path as i64 {
        0 | -1 => &[],
        // SAFETY: whoever calls ends the text in a null.
        _ => unsafe { crate::text::units(path) },
    };
    if !crate::appearance::set_wallpaper(path) {
        return FALSE;
    }
    if flags & TELL_ALL != 0 {
        for window in children(0) {
            crate::message::post(window, wm::SETTING_CHANGE, SET_WALLPAPER, 0);
        }
    }
    TRUE
}

/// `LOGFONTA` from `LOGFONTW`: 28 bytes of numbers and 32 of the name.
unsafe fn narrow_font(source: *const u8, target: *mut u8) {
    const NAME: usize = 28;
    unsafe {
        target.copy_from_nonoverlapping(source, NAME);
        let name = source.add(NAME).cast::<[u16; 32]>().read_unaligned();
        let length = name.iter().position(|&unit| unit == 0).unwrap_or(32);
        target.add(NAME).write_bytes(0, 32);
        give_narrow(&name[..length], target.add(NAME), 32);
    }
}

/// Only what carries texts changes: the fonts and the wallpaper.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemParametersInfoA(
    action: u32,
    parameter: u32,
    target: *mut u8,
    flags: u32,
) -> Bool {
    const SET_WALLPAPER: u32 = 0x14;
    const GET_WALLPAPER: u32 = 0x73;
    const ICON_FONT: u32 = 0x1F;
    const METRICS: u32 = 0x29;
    const WIDE_FONT: usize = 92;
    const NARROW_FONT: usize = 60;
    const LEAST: u32 = 340;
    match action {
        SET_WALLPAPER if !matches!(target as i64, 0 | -1) => unsafe {
            let path = crate::text::wide(target);
            SystemParametersInfoW(action, parameter, path.as_ptr() as *mut u8, flags)
        },
        GET_WALLPAPER if !target.is_null() && parameter != 0 => unsafe {
            let mut path = [0u16; 1024];
            let done = SystemParametersInfoW(action, 1024, path.as_mut_ptr().cast(), flags);
            let length = path.iter().position(|&unit| unit == 0).unwrap_or(0);
            target.write_bytes(0, parameter as usize);
            give_narrow(&path[..length], target, parameter as i32);
            done
        },
        ICON_FONT => unsafe {
            let mut font = [0u8; WIDE_FONT];
            let done = SystemParametersInfoW(action, 0, font.as_mut_ptr(), flags);
            narrow_font(font.as_ptr(), target);
            done
        },
        METRICS if parameter < LEAST => FALSE,
        METRICS => unsafe {
            const SIZE: usize = 504;
            let mut metrics = [0u8; SIZE];
            let source = metrics.as_mut_ptr();
            let done = SystemParametersInfoW(action, SIZE as u32, source, flags);
            // Metrics that come before each font, the first of them the size.
            let (mut from, mut to) = (4, 4);
            for numbers in [5, 2, 2, 0, 0] {
                let bytes = numbers * 4;
                target.add(to).copy_from(source.add(from), bytes);
                (from, to) = (from + bytes, to + bytes);
                narrow_font(source.add(from), target.add(to));
                (from, to) = (from + WIDE_FONT, to + NARROW_FONT);
            }
            if parameter > LEAST {
                target.add(to).copy_from(source.add(from), 4);
            }
            done
        },
        _ => unsafe { SystemParametersInfoW(action, parameter, target, flags) },
    }
}

/// Nobody subscribes to these notifications here, which are for screen readers.
#[unsafe(no_mangle)]
pub extern "system" fn NotifyWinEvent(_event: u32, _window: u64, _object: i32, _child: i32) {}

/// They cannot be requested either: it returns that there is no notification.
#[unsafe(no_mangle)]
pub extern "system" fn SetWinEventHook(
    _first: u32,
    _last: u32,
    _module: u64,
    _function: u64,
    _process: u32,
    _thread: u32,
    _flags: u32,
) -> u64 {
    set_error(NOT_SUPPORTED);
    0
}

/// What nobody can have opened or registered before.
macro_rules! unsupported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> Bool {
            set_error(NOT_SUPPORTED);
            FALSE
        }
    )* };
}

unsupported! {
    UnhookWinEvent RegisterShellHookWindow DeregisterShellHookWindow
    GetTouchInputInfo CloseTouchInputHandle
}

/// These return the error instead of recording it. The existing monitor is already reported by the
/// older functions.
macro_rules! no_paths {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            NOT_SUPPORTED
        }
    )* };
}

no_paths! { GetDisplayConfigBufferSizes QueryDisplayConfig DisplayConfigGetDeviceInfo }

/// Whether the program of the window has gone five seconds without looking at its messages or
/// waiting for them.
#[unsafe(no_mangle)]
pub extern "system" fn IsHungAppWindow(window: u64) -> Bool {
    let mut hung = 0u32;
    let asked = [address(&mut hung), 0, 0, 0];
    let _ = request(operation::IS_HUNG, window, asked);
    (hung != 0) as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SystemParametersInfoForDpi(
    action: u32,
    parameter: u32,
    target: *mut u8,
    flags: u32,
    _: u32,
) -> Bool {
    unsafe { SystemParametersInfoW(action, parameter, target, flags) }
}

// There is only one monitor.

const MONITOR: u64 = 0x3_0001;
const NAME: &str = "\\\\.\\DISPLAY1";

fn monitor_for(inside: bool, flags: u32) -> u64 {
    if inside || flags != 0 { MONITOR } else { 0 }
}

#[unsafe(no_mangle)]
pub extern "system" fn MonitorFromWindow(window: u64, flags: u32) -> u64 {
    let inside = info(window).is_some_and(|info| !info.frame.intersect(&screen()).is_empty());
    monitor_for(inside, flags)
}

#[unsafe(no_mangle)]
pub extern "system" fn MonitorFromPoint(point: Point, flags: u32) -> u64 {
    monitor_for(screen().contains(point.x, point.y), flags)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MonitorFromRect(area: *const Rect, flags: u32) -> u64 {
    let inside = !unsafe { &*area }.intersect(&screen()).is_empty();
    monitor_for(inside, flags)
}

/// `MONITORINFO`, which the name can follow.
#[repr(C)]
pub struct MonitorInfo {
    size: u32,
    monitor: Rect,
    work: Rect,
    flags: u32,
}

unsafe fn monitor_info(monitor: u64, target: *mut MonitorInfo) -> bool {
    const PRIMARY: u32 = 1;
    if monitor != MONITOR {
        set_error(1461); // ERROR_INVALID_MONITOR_HANDLE
        return false;
    }
    let target = unsafe { &mut *target };
    (target.monitor, target.work, target.flags) = (screen(), work_area(), PRIMARY);
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMonitorInfoW(monitor: u64, target: *mut MonitorInfo) -> Bool {
    if !unsafe { monitor_info(monitor, target) } {
        return FALSE;
    }
    unsafe {
        if (*target).size as usize > size_of::<MonitorInfo>() {
            let name: alloc::vec::Vec<u16> = NAME.encode_utf16().collect();
            give(&name, target.add(1).cast(), 32);
        }
    }
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetMonitorInfoA(monitor: u64, target: *mut MonitorInfo) -> Bool {
    if !unsafe { monitor_info(monitor, target) } {
        return FALSE;
    }
    unsafe {
        if (*target).size as usize > size_of::<MonitorInfo>() {
            let name: alloc::vec::Vec<u16> = NAME.encode_utf16().collect();
            give_narrow(&name, target.add(1).cast(), 32);
        }
    }
    TRUE
}

type MonitorEnumerator = unsafe extern "system" fn(u64, u64, *const Rect, u64) -> Bool;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayMonitors(
    context: u64,
    clip: *const Rect,
    function: MonitorEnumerator,
    parameter: u64,
) -> Bool {
    let mut area = screen();
    if let Some(clip) = unsafe { clip.as_ref() } {
        area = area.intersect(clip);
    }
    if area.is_empty() {
        return TRUE;
    }
    unsafe { function(MONITOR, context, &area, parameter) }
}

// Everything is seen at 96 dots per inch, so what the program knows does not matter.

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDPIAware() -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn IsProcessDPIAware() -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDpiAwarenessContext(_: i64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn SetThreadDpiAwarenessContext(_: i64) -> i64 {
    -4 // DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadDpiAwarenessContext() -> i64 {
    -4
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowDpiAwarenessContext(_: u64) -> i64 {
    -4
}

#[unsafe(no_mangle)]
pub extern "system" fn GetAwarenessFromDpiAwarenessContext(_: i64) -> i32 {
    2
}

#[unsafe(no_mangle)]
pub extern "system" fn AreDpiAwarenessContextsEqual(first: i64, second: i64) -> Bool {
    (first == second) as Bool
}

#[unsafe(no_mangle)]
pub extern "system" fn EnableNonClientDpiScaling(_: u64) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDpiForSystem() -> u32 {
    DPI
}

#[unsafe(no_mangle)]
pub extern "system" fn GetDpiForWindow(_: u64) -> u32 {
    DPI
}

/// It is from `shcore.dll`, and returns an `HRESULT`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetDpiForMonitor(
    _monitor: u64,
    _kind: i32,
    across: *mut u32,
    down: *mut u32,
) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { (*across, *down) = (DPI, DPI) };
    0
}

/// `PROCESS_DPI_AWARENESS`: each screen with its scale. Here all are like that from the start. With
/// a single scale it does not matter what is requested, so it is accepted.
const PER_MONITOR: i32 = 2;

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessDpiAwareness(wanted: i32) -> i32 {
    const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
    match wanted {
        0..=PER_MONITOR => 0,
        _ => E_INVALIDARG,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessDpiAwareness(_process: u64, target: *mut i32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = PER_MONITOR };
    0
}

/// How much everything is enlarged, as a percentage.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetScaleFactorForMonitor(_monitor: u64, target: *mut u32) -> i32 {
    // SAFETY: the caller guarantees it.
    unsafe { *target = DPI * 100 / 96 };
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn MessageBeep(_: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetWindowContextHelpId(_: u64) -> u32 {
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn SetWindowDisplayAffinity(_: u64, _: u32) -> Bool {
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn RegisterTouchWindow(_: u64, _: u32) -> Bool {
    FALSE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessWindowStation() -> u64 {
    0x4_0001
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadDesktop(_: u32) -> u64 {
    0x4_0005
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetUserObjectInformationW(
    object: u64,
    what: i32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    const FLAGS: i32 = 1;
    const NAME: i32 = 2;
    const KIND: i32 = 3;
    /// It is visible on the screen.
    const VISIBLE: u16 = 1;
    let is_station = object == GetProcessWindowStation();
    let text = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let answer = match (what, is_station) {
        // Whether it is inherited, a gap and the options, four bytes each.
        (FLAGS, _) => [0, 0, 0, 0, is_station as u16 * VISIBLE, 0].into(),
        (NAME, true) => text("WinSta0"),
        (NAME, false) => text("Default"),
        (KIND, true) => text("WindowStation"),
        (KIND, false) => text("Desktop"),
        _ => {
            set_error(error::INVALID_PARAMETER);
            return FALSE;
        }
    };
    let bytes = answer.len() * 2;
    // SAFETY: the caller guarantees it.
    unsafe {
        if !needed.is_null() {
            *needed = bytes as u32;
        }
        if target.is_null() || (size as usize) < bytes {
            set_error(error::INSUFFICIENT_BUFFER);
            return FALSE;
        }
        target.copy_from_nonoverlapping(answer.as_ptr().cast(), bytes);
    }
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn GetGuiResources(_: u64, _: u32) -> u32 {
    0
}

// The text cursor: an inverted rectangle, without blinking.

struct Caret {
    window: u64,
    size: (i32, i32),
    at: (i32, i32),
    /// Times it has been hidden minus those it has been shown.
    hidden: i32,
}

static CARET: comun::user::Lock<Option<Caret>> = comun::user::Lock::new(None);

fn draw_caret(caret: &Caret) {
    if caret.hidden <= 0 {
        let context = crate::paint::GetDC(caret.window);
        let area = Rect::sized(caret.at.0, caret.at.1, caret.size.0, caret.size.1);
        unsafe { graphics::InvertRect(context, &area) };
        crate::paint::ReleaseDC(caret.window, context);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn CreateCaret(window: u64, _: u64, width: i32, height: i32) -> Bool {
    DestroyCaret();
    *CARET.lock() = Some(Caret {
        window,
        size: (width.max(1), height.max(1)),
        at: (0, 0),
        hidden: 1,
    });
    TRUE
}

/// Erases the cursor, changes something and draws it again.
fn change_caret(change: impl FnOnce(&mut Caret)) -> Bool {
    let Some(mut caret) = CARET.lock().take() else {
        return FALSE;
    };
    draw_caret(&caret);
    change(&mut caret);
    draw_caret(&caret);
    *CARET.lock() = Some(caret);
    TRUE
}

/// Removes the cursor from a window while drawing, and puts it back.
pub fn cover_caret(window: u64, covered: bool) {
    let is_here = CARET
        .lock()
        .as_ref()
        .is_some_and(|caret| caret.window == window);
    if is_here {
        change_caret(|caret| caret.hidden += if covered { 1 } else { -1 });
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn DestroyCaret() -> Bool {
    let done = change_caret(|caret| caret.hidden = 1);
    *CARET.lock() = None;
    done
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCaretPos(x: i32, y: i32) -> Bool {
    change_caret(|caret| caret.at = (x, y))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetCaretPos(point: *mut Point) -> Bool {
    let at = CARET.lock().as_ref().map_or((0, 0), |caret| caret.at);
    unsafe { *point = Point { x: at.0, y: at.1 } };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn ShowCaret(_: u64) -> Bool {
    change_caret(|caret| caret.hidden -= 1)
}

#[unsafe(no_mangle)]
pub extern "system" fn HideCaret(_: u64) -> Bool {
    change_caret(|caret| caret.hidden += 1)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCaretBlinkTime() -> u32 {
    u32::MAX // INFINITE: no parpadea
}

#[unsafe(no_mangle)]
pub extern "system" fn SetCaretBlinkTime(_: u32) -> Bool {
    TRUE
}

/// Shuts down, restarts or signs out. As in Windows, it returns right away: the kernel asks the
/// programs with `WM_QUERYENDSESSION`, also this one, and tells them with `WM_ENDSESSION`. When signing
/// out, only those of whoever leaves.
#[unsafe(no_mangle)]
pub extern "system" fn ExitWindowsEx(flags: u32, _reason: u32) -> Bool {
    const SHUTDOWN: u32 = 1;
    const REBOOT: u32 = 2;
    const POWER_OFF: u32 = 8;
    const RESTART_APPS: u32 = 0x40;
    /// Even if they are hung is the usual here: `EWX_FORCEIFHUNG` changes nothing.
    const FORCE: u32 = 4;
    let action = if flags & (REBOOT | RESTART_APPS) != 0 {
        power::REBOOT
    } else if flags & (SHUTDOWN | POWER_OFF) != 0 {
        power::OFF
    } else {
        // `EWX_LOGOFF` is zero.
        power::SIGN_OUT
    };
    let forced = flags & FORCE != 0;
    request(operation::END, 0, [action as u64, forced as u64, 0, 0]).is_ok() as Bool
}

/// `DISPLAY_DEVICEA`.
#[repr(C)]
pub struct DisplayDevice {
    size: u32,
    pub name: [u8; 32],
    pub description: [u8; 128],
    pub flags: u32,
    pub id: [u8; 128],
    pub key: [u8; 128],
}

/// The only screen there is, or its monitor if the name of the screen is given.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplayDevicesA(
    adapter: *const u8,
    index: u32,
    device: *mut DisplayDevice,
    _flags: u32,
) -> Bool {
    const ATTACHED_AND_PRIMARY: u32 = 5;
    if index != 0 {
        return FALSE;
    }
    let (suffix, description) = match adapter.is_null() {
        true => ("", "Adaptador de pantalla"),
        false => ("\\Monitor0", "Monitor"),
    };
    let copy = |target: &mut [u8], texts: &[&str]| {
        target.fill(0);
        let bytes = texts.iter().flat_map(|text| text.bytes());
        target
            .iter_mut()
            .zip(bytes)
            .for_each(|(to, from)| *to = from);
    };
    let device = unsafe { &mut *device };
    copy(&mut device.name, &[NAME, suffix]);
    copy(&mut device.description, &[description]);
    device.flags = ATTACHED_AND_PRIMARY;
    device.id = [0; 128];
    device.key = [0; 128];
    TRUE
}

/// How much everything is enlarged on a screen, as a percentage. It is also from `shcore.dll`.
#[unsafe(no_mangle)]
pub extern "system" fn GetScaleFactorForDevice(_device: u32) -> i32 {
    100
}

/// Is it being destroyed? When it can be asked, either it is whole or it is no longer there.
#[unsafe(no_mangle)]
pub extern "system" fn IsWindowInDestroy(_window: u64) -> Bool {
    FALSE
}

/// Which layer a window is in: all of them, in the ordinary one of the desktop.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetWindowBand(window: u64, target: *mut u32) -> Bool {
    const DESKTOP: u32 = 1;
    if target.is_null() || crate::window::IsWindow(window) == FALSE {
        return FALSE;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = DESKTOP };
    TRUE
}
