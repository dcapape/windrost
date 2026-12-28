//! The scripts and how the text of each one behaves (`DWRITE_SCRIPT_PROPERTIES`).

use unicode_script::Script;

/// Name and number in the ISO 15924 standard, how many characters to look at so as not to split a
/// cluster, and the rest in `FLAGS`.
type Known = (&'static str, u16, u8, u8);

/// It is stretched by lengthening the join between letters, not the spaces.
const JOINED: u8 = 1 << 7;

/// The first seven, as Windows gives them: the caret only falls between clusters, separates words,
/// discrete letters, in a grid, is distributed within the cluster, connected at the top and
/// cursive.
#[rustfmt::skip]
const KNOWN: [Known; 159] = [
    ("Adlm", 166, 8, 0x22), ("Aghb", 239, 8, 0x6), ("Ahom", 338, 8, 0x6),
    ("Arab", 160, 8, 0x62 | JOINED), ("Armi", 124, 1, 0x6), ("Armn", 230, 1, 0x6),
    ("Avst", 134, 8, 0x6), ("Bali", 360, 15, 0x1), ("Bamu", 435, 8, 0x6), ("Bass", 259, 8, 0x6),
    ("Batk", 365, 8, 0x6), ("Beng", 325, 15, 0x23), ("Bhks", 334, 8, 0x23), ("Bopo", 285, 1, 0xc),
    ("Brah", 300, 8, 0x6), ("Buhd", 372, 8, 0x4), ("Cakm", 349, 8, 0x7), ("Cans", 440, 1, 0x6),
    ("Cari", 201, 1, 0x4), ("Cham", 358, 8, 0x7), ("Cher", 445, 1, 0x6), ("Chrs", 109, 8, 0x62),
    ("Copt", 204, 8, 0x6), ("Cpmn", 402, 8, 0xc), ("Cprt", 403, 1, 0x4), ("Cyrl", 220, 8, 0x6),
    ("Deva", 315, 15, 0x23), ("Diak", 342, 8, 0x3), ("Dogr", 328, 8, 0x23),
    ("Dupl", 755, 8, 0x62), ("Egyp", 50, 15, 0xd), ("Elym", 128, 1, 0x4), ("Ethi", 430, 8, 0x6),
    ("Gara", 164, 8, 0x6), ("Geor", 240, 1, 0x6), ("Glag", 225, 1, 0x6), ("Gong", 312, 8, 0x23),
    ("Gonm", 313, 8, 0x3), ("Goth", 206, 1, 0x6), ("Gran", 343, 15, 0x7), ("Grek", 200, 1, 0x6),
    ("Gujr", 320, 15, 0x7), ("Gukh", 397, 8, 0x7), ("Guru", 310, 15, 0x23), ("Hang", 286, 8, 0xf),
    ("Hani", 500, 8, 0xc), ("Hano", 371, 8, 0x4), ("Hatr", 127, 8, 0x6), ("Hebr", 125, 8, 0x7),
    ("Hira", 410, 8, 0xc), ("Hluw", 80, 8, 0xe), ("Hmng", 450, 8, 0x7), ("Hmnp", 451, 8, 0x3),
    ("Hung", 176, 8, 0x6), ("Ital", 210, 1, 0x6), ("Java", 361, 15, 0x5), ("Kali", 357, 8, 0x6),
    ("Kana", 411, 8, 0xc), ("Kawi", 368, 15, 0x5), ("Khar", 305, 15, 0x5), ("Khmr", 355, 8, 0x15),
    ("Khoj", 322, 15, 0x7), ("Kits", 288, 8, 0xd), ("Knda", 345, 15, 0x7), ("Krai", 396, 8, 0x6),
    ("Kthi", 317, 15, 0x23), ("Lana", 351, 8, 0x5), ("Laoo", 356, 8, 0x15), ("Latn", 215, 1, 0x6),
    ("Lepc", 335, 8, 0x7), ("Limb", 336, 8, 0x7), ("Lina", 400, 1, 0xc), ("Linb", 401, 1, 0xc),
    ("Lisu", 399, 1, 0x6), ("Lyci", 202, 1, 0x6), ("Lydi", 116, 1, 0x6), ("Mahj", 314, 8, 0x6),
    ("Maka", 366, 8, 0x3), ("Mand", 140, 8, 0x62 | JOINED), ("Mani", 139, 8, 0x62 | JOINED),
    ("Marc", 332, 8, 0x3), ("Medf", 265, 8, 0x6), ("Mend", 438, 1, 0x6), ("Merc", 101, 1, 0x6),
    ("Mero", 100, 1, 0xe), ("Mlym", 347, 15, 0x7), ("Modi", 324, 15, 0x23),
    ("Mong", 145, 8, 0x62), ("Mroo", 199, 8, 0x6), ("Mtei", 337, 8, 0x7), ("Mult", 323, 8, 0x3),
    ("Mymr", 350, 15, 0x7), ("Nagm", 295, 8, 0x6), ("Nand", 311, 8, 0x23), ("Narb", 106, 1, 0x6),
    ("Newa", 333, 8, 0x23), ("Nkoo", 165, 8, 0x62), ("Nshu", 499, 1, 0xc), ("Olck", 261, 1, 0x6),
    ("Onao", 296, 8, 0x6), ("Orkh", 175, 1, 0x6), ("Orya", 327, 15, 0x7), ("Osge", 219, 8, 0x6),
    ("Ougr", 143, 8, 0x62), ("Palm", 126, 8, 0x6), ("Pauc", 263, 8, 0x6), ("Perm", 227, 8, 0x6),
    ("Phli", 131, 1, 0x6), ("Phlp", 132, 8, 0x62 | JOINED), ("Phnx", 115, 1, 0x4),
    ("Plrd", 282, 8, 0x5), ("Prti", 130, 1, 0x6), ("Rjng", 363, 8, 0x5), ("Rohg", 167, 8, 0x62),
    ("Runr", 211, 1, 0x4), ("Samr", 123, 8, 0x6), ("Sarb", 105, 1, 0x6), ("Saur", 344, 8, 0x7),
    ("Shaw", 281, 1, 0x6), ("Shrd", 319, 8, 0x7), ("Sidd", 302, 8, 0x21), ("Sind", 318, 8, 0x7),
    ("Sinh", 348, 8, 0x7), ("Sogd", 141, 8, 0x62), ("Sogo", 142, 8, 0x2), ("Sora", 398, 8, 0x7),
    ("Soyo", 329, 8, 0x1), ("Sund", 362, 8, 0x7), ("Sunu", 274, 8, 0x6), ("Sylo", 316, 8, 0x23),
    ("Syrc", 135, 8, 0x62 | JOINED), ("Tagb", 373, 8, 0x6), ("Takr", 321, 8, 0x7),
    ("Tale", 353, 1, 0x6), ("Talu", 354, 8, 0x7), ("Taml", 346, 15, 0x7), ("Tang", 520, 8, 0xc),
    ("Tavt", 359, 8, 0x15), ("Telu", 340, 15, 0x7), ("Tfng", 120, 8, 0x7), ("Tglg", 370, 8, 0x6),
    ("Thaa", 170, 8, 0x7), ("Thai", 352, 8, 0x15), ("Tibt", 330, 8, 0x7), ("Tirh", 326, 15, 0x23),
    ("Tnsa", 275, 8, 0x6), ("Todr", 229, 8, 0x6), ("Toto", 294, 8, 0x6), ("Tutg", 341, 8, 0x7),
    ("Ugar", 40, 1, 0xc), ("Vaii", 470, 1, 0x6), ("Vith", 228, 8, 0x6), ("Wara", 262, 8, 0x6),
    ("Wcho", 283, 8, 0x3), ("Xpeo", 30, 1, 0xe), ("Xsux", 20, 1, 0xc), ("Yezi", 192, 8, 0x6),
    ("Yiii", 460, 1, 0xc), ("Zanb", 339, 8, 0x1),
];

/// The number they are given to programs with: their place in the list, from 1. 0 is none.
pub fn number(script: Script) -> u16 {
    let name = script.short_name();
    let found = KNOWN.binary_search_by(|(own, ..)| (*own).cmp(name));
    found.map_or(0, |at| at as u16 + 1)
}

fn known(number: u16) -> Option<&'static Known> {
    KNOWN.get((number as usize).checked_sub(1)?)
}

pub fn script(number: u16) -> Script {
    known(number)
        .and_then(|(name, ..)| Script::from_short_name(name))
        .unwrap_or(Script::Common)
}

/// The one for characters that are not visible.
pub const HIDDEN: u16 = u16::MAX;

/// `DWRITE_SCRIPT_PROPERTIES`.
#[repr(C)]
pub struct Properties {
    code: [u8; 4],
    number: u32,
    ahead: u32,
    /// Which character it is stretched with.
    filler: u32,
    flags: u32,
}

pub fn properties(number: u16) -> Properties {
    const HIDDEN_NAME: Known = ("Zyyy", 998, 1, 0b110);
    const NONE: Known = ("Zzzz", 999, 15, 0);
    const BAR: u32 = 0x640;
    let &(name, number, ahead, flags) = match number {
        HIDDEN => &HIDDEN_NAME,
        _ => known(number).unwrap_or(&NONE),
    };
    Properties {
        code: name.as_bytes().try_into().unwrap_or_default(),
        number: number.into(),
        ahead: ahead.into(),
        filler: if flags & JOINED != 0 { BAR } else { ' '.into() },
        flags: (flags & !JOINED).into(),
    }
}
