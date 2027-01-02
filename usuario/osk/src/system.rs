//! What is asked of the system: the layout in use, the colors, and the keys that are simulated.

use ordenes::registry::{self, Path, READ, until_null};
use osk::Letters;
use osk::keys::Stroke;
use osk::layout::Code;
use std::ptr::null;

const SHIFT: usize = 0x10;
const CONTROL: usize = 0x11;
const ALT: usize = 0x12;
const CAPS: usize = 0x14;

/// `INPUT`, with what the keyboard uses.
#[repr(C)]
struct Input {
    kind: u32,
    unused: u32,
    /// The key goes in the low half, and its code in the high one.
    key: u32,
    flags: u32,
    rest: [u32; 6],
}

const _: () = assert!(size_of::<Input>() == 40);

#[link(name = "user32")]
unsafe extern "system" {
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    fn GetKeyState(key: i32) -> i16;
    fn GetKeyboardLayout(thread: u32) -> usize;
    fn ActivateKeyboardLayout(layout: usize, flags: u32) -> usize;
    fn MapVirtualKeyExW(code: u32, kind: u32, layout: usize) -> u32;
    fn ToUnicodeEx(
        key: u32,
        scan: u32,
        state: *const [u8; 256],
        target: *mut u16,
        size: i32,
        flags: u32,
        layout: usize,
    ) -> i32;
    fn SystemParametersInfoW(what: u32, w: u32, target: *mut u32, flags: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLocaleInfoW(locale: u32, what: u32, target: *mut u16, size: i32) -> i32;
}

/// Returns whether the system has accepted them.
pub fn strike(all: &[Stroke]) -> bool {
    const KEYBOARD: u32 = 1;
    const EXTENDED: u32 = 1;
    const UP: u32 = 2;
    const SCAN: u32 = 8;
    let input = |&Stroke(Code(scan, is_extended), is_down): &Stroke| Input {
        kind: KEYBOARD,
        unused: 0,
        key: u32::from(scan) << 16,
        flags: SCAN | if is_extended { EXTENDED } else { 0 } | if is_down { 0 } else { UP },
        rest: [0; 6],
    };
    let all: Vec<Input> = all.iter().map(input).collect();
    // SAFETY: the count and the size are those of the list.
    let done = unsafe { SendInput(all.len() as u32, all.as_ptr(), size_of::<Input>() as i32) };
    done as usize == all.len()
}

/// The layout in use, by its number.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Layout(usize);

impl Layout {
    pub fn now() -> Self {
        // SAFETY: it carries no pointers.
        Self(unsafe { GetKeyboardLayout(0) })
    }

    pub fn next() {
        const NEXT: usize = 1;
        // SAFETY: the same.
        unsafe { ActivateKeyboardLayout(NEXT, 0) };
    }
}

impl Letters for Layout {
    fn give(&self, scan: u8, is_capital: bool, is_third: bool, has_caps: bool) -> String {
        const KEY_OF_CODE: u32 = 3;
        /// So that an accent does not wait for the next letter.
        const KEEP_STATE: u32 = 4;
        const DOWN: u8 = 0x80;
        let mut state = [0; 256];
        if is_capital {
            state[SHIFT] = DOWN;
        }
        if is_third {
            state[CONTROL] = DOWN;
            state[ALT] = DOWN;
        }
        state[CAPS] = has_caps.into();
        let mut text = [0; 8];
        let scan = u32::from(scan);
        // SAFETY: the size is that of the text.
        let count = unsafe {
            let key = MapVirtualKeyExW(scan, KEY_OF_CODE, self.0);
            let (target, size) = (text.as_mut_ptr(), text.len() as i32);
            ToUnicodeEx(key, scan, &state, target, size, KEEP_STATE, self.0)
        };
        // An accent alone is a negative one.
        let count = (count.unsigned_abs() as usize).min(text.len());
        let text = String::from_utf16_lossy(&text[..count]);
        match text.chars().any(|one| one.is_control() || one == ' ') {
            true => String::new(),
            false => text,
        }
    }

    fn language(&self) -> String {
        /// `LOCALE_SISO639LANGNAME`.
        const SHORT_NAME: u32 = 0x59;
        let mut text = [0; 9];
        let locale = self.0 as u32 & 0xFFFF;
        // SAFETY: the size is that of the text.
        unsafe { GetLocaleInfoW(locale, SHORT_NAME, text.as_mut_ptr(), text.len() as i32) };
        until_null(&text).to_uppercase()
    }
}

/// Whether the capitals are locked. Only in a thread without windows is it that of the whole system,
/// and not what the thread has received.
pub fn has_caps() -> bool {
    // SAFETY: it carries no pointers.
    unsafe { GetKeyState(CAPS as i32) & 1 != 0 }
}

/// How long a held key takes to repeat and then how often it does, in milliseconds.
pub fn repetition() -> [u32; 2] {
    const DELAY: u32 = 0x16;
    const SPEED: u32 = 0x0A;
    let (mut delay, mut speed) = (1, 31);
    // SAFETY: each one writes a number.
    unsafe {
        SystemParametersInfoW(DELAY, 0, &mut delay, 0);
        SystemParametersInfoW(SPEED, 0, &mut speed, 0);
    }
    // From 2.5 to 30 times per second.
    let every = 1_000_000 / (2500 + speed.min(31) * 27_500 / 31);
    [(delay.min(3) + 1) * 250, every]
}

/// What the user has chosen for the programs: whether they are dark, and the accent, as `RRGGBB`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Colors {
    pub is_dark: bool,
    pub accent: u32,
}

impl Colors {
    pub fn now() -> Self {
        const PERSONALIZE: &str =
            r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
        const WINDOW_MANAGER: &str = r"HKCU\Software\Microsoft\Windows\DWM";
        const USUAL: u32 = 0x00_78D4;
        let number = |path: &str, name: &str| {
            let key = Path::parse(path)?.open(READ).ok()?;
            let value = key.value(name).ok()?;
            registry::number(value.kind, &value.data)
        };
        // There the red goes first.
        let accent = number(WINDOW_MANAGER, "AccentColor").map(|color| {
            let [red, green, blue, ..] = color.to_le_bytes();
            u32::from_be_bytes([0, red, green, blue])
        });
        Self {
            is_dark: number(PERSONALIZE, "AppsUseLightTheme") == Some(0),
            accent: accent.unwrap_or(USUAL),
        }
    }
}

/// The part of the screen that the taskbar leaves free: left, top, right and bottom.
pub fn work_area() -> [i32; 4] {
    const WORK_AREA: u32 = 0x30;
    let mut area = [0u32; 4];
    // SAFETY: it writes four numbers.
    unsafe { SystemParametersInfoW(WORK_AREA, 0, area.as_mut_ptr(), 0) };
    area.map(|side| side as i32)
}

pub const NONE: *const u16 = null();
