//! The fonts of the system, by families.

use crate::folder::{self, SUBSTITUTES};
use crate::font::{self, Font};

pub struct Family {
    pub name: String,
    /// From the thinnest to the boldest, and each one before its italic.
    pub fonts: Vec<&'static Font>,
    /// The font of Windows that whoever asks for it gets this one.
    pub stands_for: Option<&'static str>,
    /// It comes from a file that the user has opened.
    pub is_open: bool,
}

/// The icons of the windows, which do not say what they are called.
const ICONS: &str = "Iconos";

/// Those that `gdi32.dll` has always given for those of Windows.
const OLD_SUBSTITUTES: [(&str, &str); 5] = [
    (ICONS, "Segoe Fluent Icons"),
    ("Arimo", "Arial"),
    ("Cousine", "Courier New"),
    ("Selawik", "Segoe UI"),
    ("Tinos", "Times New Roman"),
];

fn stands_for(name: &str) -> Option<&'static str> {
    let old = OLD_SUBSTITUTES.iter().find(|one| one.0 == name);
    let new = || SUBSTITUTES.iter().find(|one| one.own == name);
    old.map(|one| one.1).or_else(|| Some(new()?.windows))
}

fn families(fonts: Vec<Font>, is_open: bool) -> Vec<Family> {
    let mut families: Vec<Family> = Vec::new();
    for font in fonts {
        let found = families.iter_mut().find(|one| one.name == font.family);
        let family = match found {
            Some(family) => family,
            None => {
                families.push(Family {
                    name: font.family.clone(),
                    fonts: Vec::new(),
                    stands_for: stands_for(&font.family),
                    is_open,
                });
                families.last_mut().unwrap()
            }
        };
        // Some are twice, with their name and with that of Windows.
        let is_same = |one: &&Font| one.style == font.style && one.data == font.data;
        if !family.fonts.iter().any(|one| is_same(one)) {
            family.fonts.push(Box::leak(Box::new(font)));
        }
    }
    for family in &mut families {
        family
            .fonts
            .sort_by_key(|font| (font.weight, font.is_italic));
    }
    families.sort_by_key(|family| family.name.to_lowercase());
    families
}

/// All those in `C:\Windows\Fonts`.
pub fn system() -> Vec<Family> {
    let mut fonts = Vec::new();
    for path in folder::everything() {
        if let Some(data) = folder::map(&path) {
            let path = String::from_utf16_lossy(&path[..path.len() - 1]);
            let mut found = font::of_file(&path, data);
            for font in &mut found {
                if font.file().eq_ignore_ascii_case("iconos.ttf") {
                    font.family = ICONS.into();
                }
            }
            fonts.extend(found);
        }
    }
    families(fonts, false)
}

/// Those of a file, if it is a font. It is read whole, so that it can be changed or deleted.
pub fn open(path: &str) -> std::io::Result<Vec<Family>> {
    let data = std::fs::read(path)?;
    let path = std::path::absolute(path)?.display().to_string();
    let fonts = font::of_file(&path, Vec::leak(data));
    match fonts.is_empty() {
        true => Err(std::io::ErrorKind::InvalidData.into()),
        false => Ok(families(fonts, true)),
    }
}
