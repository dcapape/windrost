//! In which language the texts are given. The commands only have Spanish; `firewall.exe` also has
//! English, and shares some texts with them.

use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetUserPreferredUILanguages(
        flags: u32,
        count: *mut u32,
        names: *mut u16,
        size: *mut u32,
    ) -> i32;
}

static IS_ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn is_english() -> bool {
    IS_ENGLISH.load(Ordering::Relaxed)
}

/// The first of those languages that there is. Whoever has neither is more likely to know English.
fn chooses_english(names: &str) -> bool {
    let mut known = names.split('\0').filter_map(|name| {
        match name.split('-').next()?.to_lowercase().as_str() {
            "es" => Some(false),
            "en" => Some(true),
            _ => None,
        }
    });
    known.next().unwrap_or(true)
}

/// For what always has to be in English.
pub fn use_english() {
    IS_ENGLISH.store(true, Ordering::Relaxed);
}

/// From now on, that of the user. Without calling this, it is Spanish.
pub fn follow_user() {
    const BY_NAME: u32 = 8;
    let (mut count, mut size) = (0, 0);
    // SAFETY: the first time it only says how much it needs, and the second one there is that much.
    let names = unsafe {
        GetUserPreferredUILanguages(BY_NAME, &mut count, null_mut(), &mut size);
        let mut names = vec![0; size as usize];
        match GetUserPreferredUILanguages(BY_NAME, &mut count, names.as_mut_ptr(), &mut size) {
            0 => return,
            _ => names,
        }
    };
    let names = String::from_utf16_lossy(&names);
    IS_ENGLISH.store(chooses_english(&names), Ordering::Relaxed);
}

/// One of the two texts, in Spanish and in English. Only that one is made.
#[macro_export]
macro_rules! either {
    ($spanish:expr, $english:expr $(,)?) => {
        match $crate::language::is_english() {
            true => $english,
            false => $spanish,
        }
    };
}

#[cfg(test)]
mod tests {
    use super::chooses_english;

    #[test]
    fn the_first_one_there_is() {
        assert!(!chooses_english("es-ES\0en-US\0\0"));
        assert!(chooses_english("en-GB\0es-ES\0\0"));
        assert!(!chooses_english("de-DE\0es-MX\0en-US\0\0"));
        assert!(chooses_english("de-DE\0\0"));
        assert!(chooses_english("EN\0\0"));
    }
}
