//! The modes of the screen: `EnumDisplaySettings` and `ChangeDisplaySettings`; and, only in windrost,
//! the colors it is shown with.

use crate::native::*;
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;
use comun::nt::Status;
use comun::window::{DisplayColors, DisplayMode, display};
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// `DEVMODEW`, which takes 220 bytes, almost all of them about printers, and `DEVMODEA`, where the
/// two names take up half. The numbers go in two groups, which are the same in both.
const WIDE: [usize; 2] = [72, 168];
const NARROW: [usize; 2] = [40, 104];

/// The fields of the first group: which ones are filled in, the place of the screen, the quarter
/// turns and how it is stretched.
const FIELDS: usize = 0;
const TURN: usize = 3;
/// Those of the second one.
const BITS: usize = 0;
const WIDTH: usize = 1;
const HEIGHT: usize = 2;
const FREQUENCY: usize = 4;

/// `DM_*`.
mod has {
    pub const TURN: u32 = 0x80;
    pub const BITS: u32 = 0x4_0000;
    pub const WIDTH: u32 = 0x8_0000;
    pub const HEIGHT: u32 = 0x10_0000;
    pub const FREQUENCY: u32 = 0x40_0000;
    pub const ALL: u32 = TURN | BITS | WIDTH | HEIGHT | 0x20_0000 | FREQUENCY;
}

/// The card does not say it, and it does not matter: nothing waits for the screen.
const HERTZ: u32 = 60;

/// The current mode, and the sizes that can be set.
fn modes() -> (DisplayMode, Vec<[u32; 2]>) {
    let mut mode = DisplayMode::NONE;
    let mut sizes: Vec<[u32; 2]> = Vec::new();
    loop {
        let mut count = 0_u32;
        let (room, sizes_at) = (sizes.len(), sizes.as_mut_ptr() as u64);
        let parameters = [
            address(&mut mode),
            sizes_at,
            room as u64,
            address(&mut count),
        ];
        if request(operation::DISPLAY_MODES, 0, parameters).is_err() {
            return (mode, Vec::new());
        }
        sizes.resize(count as usize, [0; 2]);
        if count as usize <= room {
            return (mode, sizes);
        }
    }
}

unsafe fn describe(index: u32, target: *mut u8, places: [usize; 2]) -> Bool {
    const CURRENT: u32 = u32::MAX;
    const REGISTRY: u32 = u32::MAX - 1;
    let (mode, sizes) = modes();
    let size = match index {
        CURRENT | REGISTRY => Some([mode.width, mode.height]),
        _ => sizes.get(index as usize).copied(),
    };
    let Some([width, height]) = size else {
        return FALSE;
    };
    let first = [has::ALL, 0, 0, mode.turn, 0];
    let second = [32, width, height, 0, HERTZ];
    for (place, values) in places.into_iter().zip([first, second]) {
        // SAFETY: the caller guarantees that it is one of those structures.
        unsafe { target.add(place).cast::<[u32; 5]>().write_unaligned(values) };
    }
    TRUE
}

/// `DISP_CHANGE_*`.
mod answer {
    pub const DONE: i32 = 0;
    pub const FAILED: i32 = -1;
    pub const BAD_MODE: i32 = -2;
    pub const NOT_SAVED: i32 = -3;
}

unsafe fn change(source: *const u8, flags: u32, places: [usize; 2]) -> i32 {
    const SAVE: u32 = 1;
    const ONLY_TEST: u32 = 2;
    const FULL_SCREEN: u32 = 4;
    const NO_RESET: u32 = 0x1000_0000;
    let mut wanted = if flags & ONLY_TEST == 0 && flags & NO_RESET == 0 {
        display::SET
    } else {
        0
    };
    if source.is_null() {
        // The one that was saved.
        return match request(operation::SET_DISPLAY_MODE, 0, [0, wanted as u64, 0, 0]) {
            Ok(()) => answer::DONE,
            Err(_) => answer::FAILED,
        };
    }
    let [first, second] =
        // SAFETY: the caller guarantees that it is one of those structures.
        places.map(|place| unsafe { source.add(place).cast::<[u32; 5]>().read_unaligned() });
    let (mut mode, _) = modes();
    let given = |field: u32| first[FIELDS] & field != 0;
    if given(has::BITS) && !matches!(second[BITS], 0 | 32)
        || given(has::FREQUENCY) && !matches!(second[FREQUENCY], 0 | 1 | HERTZ)
    {
        return answer::BAD_MODE;
    }
    if given(has::TURN) {
        mode.turn = first[TURN];
    }
    if given(has::WIDTH) {
        mode.width = second[WIDTH];
    }
    if given(has::HEIGHT) {
        mode.height = second[HEIGHT];
    }
    if flags & SAVE != 0 && flags & ONLY_TEST == 0 {
        wanted |= display::SAVE;
    }
    if flags & FULL_SCREEN != 0 {
        wanted |= display::BORROW;
    }
    let parameters = [address(&mut mode), wanted as u64, 0, 0];
    match request(operation::SET_DISPLAY_MODE, 0, parameters) {
        Ok(()) => answer::DONE,
        Err(Status::NOT_SUPPORTED) => answer::BAD_MODE,
        Err(_) if wanted == display::SAVE => answer::NOT_SAVED,
        Err(_) => answer::FAILED,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsW(_: u64, mode: u32, target: *mut u8) -> Bool {
    unsafe { describe(mode, target, WIDE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsA(_: u64, mode: u32, target: *mut u8) -> Bool {
    unsafe { describe(mode, target, NARROW) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsExW(
    _: u64,
    mode: u32,
    target: *mut u8,
    _: u32,
) -> Bool {
    unsafe { describe(mode, target, WIDE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn EnumDisplaySettingsExA(
    _: u64,
    mode: u32,
    target: *mut u8,
    _: u32,
) -> Bool {
    unsafe { describe(mode, target, NARROW) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsW(mode: *const u8, flags: u32) -> i32 {
    unsafe { change(mode, flags, WIDE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsA(mode: *const u8, flags: u32) -> i32 {
    unsafe { change(mode, flags, NARROW) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsExW(
    _: u64,
    mode: *const u8,
    _: u64,
    flags: u32,
    _: u64,
) -> i32 {
    unsafe { change(mode, flags, WIDE) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ChangeDisplaySettingsExA(
    _: u64,
    mode: *const u8,
    _: u64,
    flags: u32,
    _: u64,
) -> i32 {
    unsafe { change(mode, flags, NARROW) }
}

/// The colors the screen is shown with. Only in windrost: it is what the settings window asks.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosGetDisplayColors(target: *mut DisplayColors) -> Bool {
    let parameters = [target as u64, 0, 0, 0];
    request(operation::DISPLAY_COLORS, 0, parameters).is_ok() as Bool
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSetDisplayColors(colors: *const DisplayColors) -> Bool {
    let parameters = [colors as u64, 0, 0, 0];
    request(operation::SET_DISPLAY_COLORS, 0, parameters).is_ok() as Bool
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocalTime(time: *mut [u16; 8]);
}

/// Turns the night light on and off when its time comes. The taskbar calls it from time to time:
/// the kernel does not know the time zone. In between it stays as the user leaves it, and whoever
/// changes the hours sees to it that it is as it should.
#[unsafe(no_mangle)]
pub extern "system" fn MiosFollowNightLight() {
    /// Nobody has looked yet: the time may have come with the machine turned off.
    const NEVER: u64 = 0;
    const NO_HOURS: u64 = 1;
    const LOOKED: u64 = 2;
    /// The hours there were the last time, and whether it was night.
    static BEFORE: AtomicU64 = AtomicU64::new(NEVER);
    let mut colors = DisplayColors::PLAIN;
    let mut time = [0; 8];
    // SAFETY: both fill in variables of ours.
    unsafe {
        if MiosGetDisplayColors(ptr::from_mut(&mut colors)) == FALSE {
            return;
        }
        GetLocalTime(&mut time);
    }
    if colors.is_scheduled == 0 {
        BEFORE.store(NO_HOURS, Relaxed);
        return;
    }
    let is_night = colors.is_night(time[4] as u32 * 60 + time[5] as u32) as u32;
    let hours = (colors.start as u64) << 32 | (colors.end as u64) << 16 | LOOKED;
    let before = BEFORE.swap(hours | is_night as u64, Relaxed);
    let has_come = before == NEVER || before == hours | (is_night ^ 1) as u64;
    if has_come && colors.is_warm != is_night {
        colors.is_warm = is_night;
        // SAFETY: it is a variable of ours.
        unsafe { MiosSetDisplayColors(&colors) };
    }
}
