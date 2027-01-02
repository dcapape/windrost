//! Light or dark: that of the system, unless the user chooses another one here, which is remembered.

use crate::native::{Window, lookup};
use ordenes::registry::{DWORD, Path, READ, WRITE};

const OWN: &str = r"HKCU\Software\windrost\viewer";
const SYSTEM: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

/// Colors, as `AARRGGBB`.
#[derive(Clone, Copy)]
pub struct Colors {
    pub back: u32,
    /// The other color behind what is transparent.
    pub tile: u32,
    pub text: u32,
    pub line: u32,
    pub accent: u32,
}

const LIGHT: Colors = Colors {
    back: 0xFFF7_F7F8,
    tile: 0xFFE6_E7EA,
    text: 0xFF2A_2D33,
    line: 0xFFCF_D2D8,
    accent: 0xFF00_5FB8,
};
const DARK: Colors = Colors {
    back: 0xFF17_181A,
    tile: 0xFF25_272A,
    text: 0xFFD8_DADF,
    line: 0xFF45_484E,
    accent: 0xFF6C_B8F6,
};

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    /// What the user has chosen here.
    pub own: Option<bool>,
    pub is_dark: bool,
}

fn number(path: &str, name: &str) -> Option<u32> {
    let value = Path::parse(path)?.open(READ).ok()?.value(name).ok()?;
    Some(u32::from_le_bytes(value.data.try_into().ok()?))
}

impl Theme {
    fn with(own: Option<bool>) -> Self {
        let system = || number(SYSTEM, "AppsUseLightTheme") == Some(0);
        Self {
            own,
            is_dark: own.unwrap_or_else(system),
        }
    }

    pub fn read() -> Self {
        Self::with(match number(OWN, "Dark") {
            Some(0) => Some(false),
            Some(1) => Some(true),
            _ => None,
        })
    }

    /// With nothing, it goes back to that of the system.
    pub fn choose(own: Option<bool>) -> Self {
        const AS_SYSTEM: u32 = 2;
        let value = own.map_or(AS_SYSTEM, u32::from);
        // If it cannot be kept, it lasts as long as the window.
        if let Some(Ok((key, _))) = Path::parse(OWN).map(|path| path.create(WRITE)) {
            let _ = key.set("Dark", DWORD, &value.to_le_bytes());
        }
        Self::with(own)
    }

    pub fn colors(self) -> Colors {
        if self.is_dark { DARK } else { LIGHT }
    }

    /// For what the system draws: the menus and the title, which takes the color of the window.
    pub fn apply(self, window: Window) {
        const USE_DARK: u32 = 20;
        const BORDER: u32 = 34;
        const TITLE: u32 = 35;
        const TEXT: u32 = 36;
        let own = lookup("user32.dll", c"MiosUseDarkColors");
        if own != 0 {
            // SAFETY: it is the one of windrost, which carries no pointers.
            unsafe {
                let use_them: extern "system" fn(i32) -> i32 = std::mem::transmute(own);
                use_them(self.is_dark.into());
            }
        }
        let set = lookup("dwmapi.dll", c"DwmSetWindowAttribute");
        if set == 0 {
            return;
        }
        let colors = self.colors();
        let swapped = |color: u32| (color & 0xFF_FFFF).swap_bytes() >> 8;
        let all = [
            (USE_DARK, self.is_dark.into()),
            (TITLE, swapped(colors.back)),
            (TEXT, swapped(colors.text)),
            (BORDER, swapped(colors.line)),
        ];
        // SAFETY: that is how the function is, and each value has four bytes. What an older system does
        // not know, it refuses.
        unsafe {
            type Set = unsafe extern "system" fn(usize, u32, *const u32, u32) -> i32;
            let set: Set = std::mem::transmute(set);
            for (what, value) in all {
                set(window.0, what, &value, 4);
            }
        }
    }
}
