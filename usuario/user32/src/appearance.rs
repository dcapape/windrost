//! What is chosen of how everything looks: the accent, light or dark, the color of the desktop and
//! its picture. It is in the registry, where Windows keeps it, and the settings window changes it.
//!
//! Dark is only for whoever asks for it with `MiosUseDarkColors`, like the programs of windrost: the
//! others count on the usual colors, and would write black on black. In Windows neither the colors
//! of `GetSysColor` change nor the controls on their own.

use crate::native::*;
use crate::paint::RedrawWindow;
use crate::theme::{Palette, USUAL_ACCENT};
use crate::window::{windows, with};
use crate::{Bool, FALSE, TRUE};
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        kinds: u32,
        kind: *mut u32,
        data: *mut u8,
        size: *mut u32,
    ) -> u32;
    fn RegSetKeyValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

const USER: u64 = 0xFFFF_FFFF_8000_0001;
const DWM: &str = r"Software\Microsoft\Windows\DWM";
const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const WALLPAPERS: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Wallpapers";
const DESKTOP: &str = r"Control Panel\Desktop";
const COLORS: &str = r"Control Panel\Colors";

/// The one of Windows, for whoever has not chosen any.
const USUAL_BACKGROUND: u32 = 0;

static IS_READ: AtomicBool = AtomicBool::new(false);
/// Whether the program has had a window: they are told of the changes. Without any, it is read each
/// time.
static HAS_WINDOWS: AtomicBool = AtomicBool::new(false);
static ACCENT: AtomicU32 = AtomicU32::new(USUAL_ACCENT);
static BACKGROUND: AtomicU32 = AtomicU32::new(USUAL_BACKGROUND);
/// The programs have been asked to be dark.
static IS_DARK: AtomicBool = AtomicBool::new(false);
/// The windows in use have the title of the color of the accent.
static HAS_COLORED_TITLES: AtomicBool = AtomicBool::new(false);
/// And this one does it.
static CAN_BE_DARK: AtomicBool = AtomicBool::new(false);

fn number(path: &str, name: &str) -> Option<u32> {
    const ONLY_DWORD: u32 = 0x10;
    let (path, name) = (wide(path), wide(name));
    let (mut value, mut size) = (0u32, 4);
    // SAFETY: the texts end in a null and there is room for a number.
    let status = unsafe {
        let target = (&raw mut value).cast();
        let (path, name) = (path.as_ptr(), name.as_ptr());
        RegGetValueW(USER, path, name, ONLY_DWORD, null_mut(), target, &mut size)
    };
    (status == 0).then_some(value)
}

/// Without the null at the end.
pub fn text(path: &str, name: &str) -> Option<Vec<u16>> {
    /// With the variables of an expandable one already replaced.
    const ONLY_TEXT: u32 = 0x2;
    const LONGEST: usize = 1024;
    let (path, name) = (wide(path), wide(name));
    let mut units = alloc::vec![0u16; LONGEST];
    let mut size = 2 * LONGEST as u32;
    // SAFETY: the texts end in a null and the size of the room is given.
    let status = unsafe {
        let target = units.as_mut_ptr().cast();
        let (path, name) = (path.as_ptr(), name.as_ptr());
        RegGetValueW(USER, path, name, ONLY_TEXT, null_mut(), target, &mut size)
    };
    if status != 0 {
        return None;
    }
    let end = units.iter().position(|&unit| unit == 0);
    units.truncate(end.unwrap_or(LONGEST));
    Some(units)
}

fn set(path: &str, name: &str, kind: u32, data: &[u8]) -> bool {
    let (path, name) = (wide(path), wide(name));
    let (at, size) = (data.as_ptr(), data.len() as u32);
    // SAFETY: the texts end in a null and the size is that of the data.
    let status = unsafe { RegSetKeyValueW(USER, path.as_ptr(), name.as_ptr(), kind, at, size) };
    if status != 0 {
        set_error(status);
    }
    status == 0
}

/// The one of `Control Panel\Colors`: the three parts, separated by spaces.
fn parse_color(text: &[u16]) -> Option<u32> {
    let mut parts = text
        .split(|&unit| unit == b' ' as u16)
        .filter(|part| !part.is_empty())
        .map(|part| {
            part.iter().try_fold(0u32, |number, &unit| {
                let digit = char::from_u32(unit.into())?.to_digit(10)?;
                Some(number * 10 + digit).filter(|&number| number <= 0xFF)
            })
        });
    let mut part = || parts.next().flatten();
    let (red, green, blue) = (part()?, part()?, part()?);
    Some(blue << 16 | green << 8 | red)
}

fn read() {
    let accent = number(DWM, "AccentColor").map(|color| color & 0xFF_FFFF);
    ACCENT.store(accent.unwrap_or(USUAL_ACCENT), Relaxed);
    IS_DARK.store(number(PERSONALIZE, "AppsUseLightTheme") == Some(0), Relaxed);
    let background = text(COLORS, "Background").and_then(|text| parse_color(&text));
    BACKGROUND.store(background.unwrap_or(USUAL_BACKGROUND), Relaxed);
    HAS_COLORED_TITLES.store(number(DWM, "ColorPrevalence") == Some(1), Relaxed);
    IS_READ.store(true, Relaxed);
}

pub fn window_created() {
    // What was read before the window may have changed since.
    if !HAS_WINDOWS.swap(true, Relaxed) {
        IS_READ.store(false, Relaxed);
    }
}

/// The registry is only read by whoever draws something, and once if it has windows.
fn chosen() -> (u32, u32, bool) {
    if !IS_READ.load(Relaxed) || !HAS_WINDOWS.load(Relaxed) {
        read();
    }
    let color = |place: &AtomicU32| place.load(Relaxed);
    (color(&ACCENT), color(&BACKGROUND), IS_DARK.load(Relaxed))
}

pub fn palette() -> Palette {
    let (accent, _, is_dark) = chosen();
    Palette {
        accent,
        is_dark: is_dark && CAN_BE_DARK.load(Relaxed),
    }
}

/// That of the desktop, where there is no picture.
pub fn background() -> u32 {
    chosen().1
}

pub fn has_colored_titles() -> bool {
    chosen();
    HAS_COLORED_TITLES.load(Relaxed)
}

/// The accent, and in the high part whether everything is dark. For `comctl32`.
#[unsafe(no_mangle)]
pub extern "system" fn MiosPalette() -> u64 {
    let palette = palette();
    u64::from(palette.is_dark) << 32 | u64::from(palette.accent)
}

/// The program knows how to be dark: it will be when that is what is chosen.
#[unsafe(no_mangle)]
pub extern "system" fn MiosUseDarkColors(use_them: Bool) -> Bool {
    let before = palette();
    CAN_BE_DARK.store(use_them != FALSE, Relaxed);
    if palette() != before {
        repaint();
    }
    TRUE
}

/// Tells the windows of the program that the colors are others, and draws them again.
fn repaint() {
    const WITH_EVERYTHING: u32 = 0x1 | 0x4 | 0x80 | 0x400;
    let all: Vec<u64> = windows().keys().copied().collect();
    for window in all {
        // The inner ones go with theirs. It may have gone while telling the others.
        if with(window, |_| ()).is_none() || info(window).is_none_or(|info| info.parent != 0) {
            continue;
        }
        crate::message::post(window, wm::SYSTEM_COLOR_CHANGE, 0, 0);
        // SAFETY: without an area it is the whole window.
        unsafe { RedrawWindow(window, null(), 0, WITH_EVERYTHING) };
    }
}

/// Some setting has changed: it looks at whether it is one of these.
pub fn refresh() {
    if !IS_READ.load(Relaxed) {
        return;
    }
    let now = || (palette(), background(), has_colored_titles());
    let before = now();
    read();
    if now() != before {
        repaint();
    }
}

/// `SPI_GETDESKWALLPAPER`: the file, or nothing if there is no picture.
pub unsafe fn wallpaper(target: *mut u16, size: u32) -> Bool {
    if target.is_null() || size == 0 {
        return FALSE;
    }
    // With a plain color, the last one is still kept there.
    const PLAIN: u32 = 1;
    let path = match number(WALLPAPERS, "BackgroundType") {
        Some(PLAIN) => Vec::new(),
        _ => text(DESKTOP, "WallPaper").unwrap_or_default(),
    };
    let count = path.len().min(size as usize - 1);
    // SAFETY: the caller guarantees that room.
    unsafe {
        target.copy_from_nonoverlapping(path.as_ptr(), count);
        target.add(count).write(0);
    }
    TRUE
}

/// `SPI_SETDESKWALLPAPER`. It is always kept: there is no other place to have it.
pub fn set_wallpaper(path: &[u16]) -> bool {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileAttributesW(path: *const u16) -> u32;
    }
    const TEXT: u32 = 1;
    const DWORD: u32 = 4;
    const PICTURE: u32 = 0;
    const FOLDER: u32 = 0x10;
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    if path.len() > 1 {
        // SAFETY: it ends in a null.
        let attributes = unsafe { GetFileAttributesW(path.as_ptr()) };
        if attributes == u32::MAX || attributes & FOLDER != 0 {
            set_error(error::FILE_NOT_FOUND);
            return false;
        }
    }
    let bytes: Vec<u8> = path.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    set(DESKTOP, "WallPaper", TEXT, &bytes)
        // It is the end of the plain color and of the slideshow.
        && set(WALLPAPERS, "BackgroundType", DWORD, &PICTURE.to_le_bytes())
}
