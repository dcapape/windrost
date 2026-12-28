//! The names written in a font file: that of the family, that of the style, the author, the
//! license…

use crate::fonts::Font;
use crate::strings::{ENGLISH, Named, english};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use ttf_parser::{Face, PlatformId, name_id};

/// The most common Windows languages. With any other, the name is not given.
const LANGUAGES: [(u16, &str); 60] = [
    (0x0409, ENGLISH),
    (0x0401, "ar-sa"),
    (0x0402, "bg-bg"),
    (0x0403, "ca-es"),
    (0x0404, "zh-tw"),
    (0x0405, "cs-cz"),
    (0x0406, "da-dk"),
    (0x0407, "de-de"),
    (0x0408, "el-gr"),
    (0x040A, "es-es_tradnl"),
    (0x040B, "fi-fi"),
    (0x040C, "fr-fr"),
    (0x040D, "he-il"),
    (0x040E, "hu-hu"),
    (0x040F, "is-is"),
    (0x0410, "it-it"),
    (0x0411, "ja-jp"),
    (0x0412, "ko-kr"),
    (0x0413, "nl-nl"),
    (0x0414, "nb-no"),
    (0x0415, "pl-pl"),
    (0x0416, "pt-br"),
    (0x0418, "ro-ro"),
    (0x0419, "ru-ru"),
    (0x041A, "hr-hr"),
    (0x041B, "sk-sk"),
    (0x041D, "sv-se"),
    (0x041E, "th-th"),
    (0x041F, "tr-tr"),
    (0x0420, "ur-pk"),
    (0x0421, "id-id"),
    (0x0422, "uk-ua"),
    (0x0423, "be-by"),
    (0x0424, "sl-si"),
    (0x0425, "et-ee"),
    (0x0426, "lv-lv"),
    (0x0427, "lt-lt"),
    (0x0429, "fa-ir"),
    (0x042A, "vi-vn"),
    (0x042B, "hy-am"),
    (0x042D, "eu-es"),
    (0x042F, "mk-mk"),
    (0x0436, "af-za"),
    (0x0437, "ka-ge"),
    (0x0439, "hi-in"),
    (0x043E, "ms-my"),
    (0x043F, "kk-kz"),
    (0x0445, "bn-in"),
    (0x0449, "ta-in"),
    (0x044A, "te-in"),
    (0x0456, "gl-es"),
    (0x0804, "zh-cn"),
    (0x0807, "de-ch"),
    (0x0809, "en-gb"),
    (0x080A, "es-mx"),
    (0x080C, "fr-be"),
    (0x0816, "pt-pt"),
    (0x0C04, "zh-hk"),
    (0x0C0A, "es-es"),
    (0x0C0C, "fr-ca"),
];

/// A name in each language it is in.
pub fn all(face: &Face, id: u16) -> Vec<Named> {
    let names = face.names().into_iter();
    let names = names.filter(|name| name.name_id == id && name.platform_id == PlatformId::Windows);
    let mut found: Vec<Named> = Vec::new();
    for name in names {
        let language = LANGUAGES.iter().find(|(own, _)| *own == name.language_id);
        let Some((_, language)) = language else {
            continue;
        };
        let (units, _) = name.name.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|&b| u16::from_be_bytes(b)).collect();
        let text = String::from_utf16_lossy(&units);
        if !text.is_empty() && found.iter().all(|(own, _)| own != language) {
            found.push((language.to_string(), text));
        }
    }
    found
}

/// The one used for everything: in English or, if it is not there, the first one.
pub fn one(face: &Face, id: u16) -> Option<String> {
    let names = all(face, id);
    let found = names.iter().find(|(language, _)| language == ENGLISH);
    found.or(names.first()).map(|(_, name)| name.clone())
}

/// That of the whole family, not the one for those that only have four styles.
pub fn family(face: &Face) -> Option<String> {
    one(face, name_id::TYPOGRAPHIC_FAMILY).or_else(|| one(face, name_id::FAMILY))
}

impl Font {
    /// The name of its style.
    pub fn style_name(&self) -> String {
        let own = one(&self.face, name_id::TYPOGRAPHIC_SUBFAMILY)
            .or_else(|| one(&self.face, name_id::SUBFAMILY))
            .unwrap_or_else(|| "Regular".to_string());
        match (self.is_bold_simulated, self.is_simulated) {
            (false, false) => own,
            (true, false) => "Bold".to_string(),
            (false, true) if text_is_plain(&own) => "Oblique".to_string(),
            (false, true) => own + " Oblique",
            (true, true) => "Bold Oblique".to_string(),
        }
    }

    pub fn is_symbol(&self) -> bool {
        const SYMBOL: u16 = 0;
        let map = self.face.tables().cmap;
        map.is_some_and(|map| {
            let mut tables = map.subtables.into_iter();
            tables.any(|t| t.platform_id == PlatformId::Windows && t.encoding_id == SYMBOL)
        })
    }

    /// `DWRITE_INFORMATIONAL_STRING_ID`.
    pub fn told(&self, which: u32) -> Vec<Named> {
        const WIN32_FAMILY: u32 = 11;
        const WIN32_STYLE: u32 = 12;
        const FULL: u32 = 16;
        /// Which name of the file each one is, from 1.
        const IDS: [u16; 19] = [
            0, 5, 7, 8, 9, 12, 10, 11, 13, 14, 1, 2, 16, 17, 19, 4, 6, 20, 21,
        ];
        let Some(&id) = which.checked_sub(1).and_then(|at| IDS.get(at as usize)) else {
            return Vec::new();
        };
        let is_simulated = self.is_simulated || self.is_bold_simulated;
        match which {
            // With the name it has on this system, which may not be that of the file.
            WIN32_FAMILY if self.is_renamed => english(&self.family),
            FULL if self.is_renamed || is_simulated => {
                let style = self.style_name();
                match style == "Regular" {
                    true => english(&self.family),
                    false => english(&[&self.family, " ", &style].concat()),
                }
            }
            WIN32_STYLE if is_simulated => english(match (self.weight > 550, self.is_italic) {
                (true, true) => "Bold Italic",
                (true, false) => "Bold",
                _ => "Italic",
            }),
            _ => all(&self.face, id),
        }
    }
}

fn text_is_plain(style: &str) -> bool {
    matches!(style, "Regular" | "Normal" | "Book")
}
