//! The keyboard layouts. Like the languages, they come from this Windows and are not stored in the
//! repository: each one is a DLL that only has tables, `kbdsp.dll` for example, which are described in
//! the `kbd.h` of the Windows driver kit. `comun/src/keyboard.rs` explains the format they get here.
//!
//! The DLLs are only read: no layout is added to this Windows, and its registry is not looked at.

use crate::Result;
use comun::keyboard::{Listed, NOTHING, attribute, header, kind, mark, table, usual_language};
use std::collections::HashSet;
use std::ffi::c_void;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: usize, name: *const i8) -> *const c_void;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn LoadStringW(module: usize, id: u32, target: *mut u16, size: i32) -> i32;
}

/// Its number, its DLL, the number of its name in `input.dll`, and its name in English. The first two
/// are the variants that programs know by their number. Those of Chinese, Japanese and Korean need an
/// editor, which windrost does not have.
const LAYOUTS: &[(u32, &str, u32, &str)] = &[
    (0x0002_0409, "kbdusx", 5026, "United States-International"),
    (0x0001_0409, "kbddv", 5092, "United States-Dvorak"),
    (0x0000_041C, "kbdal", 5029, "Albanian"),
    (0x0000_0401, "kbda1", 5084, "Arabic (101)"),
    (0x0003_0401, "kbda4", 5273, "Arabic (101, Legacy)"),
    (0x0001_0401, "kbda2", 5085, "Arabic (102)"),
    (0x0002_0401, "kbda3", 5086, "Arabic (102) AZERTY"),
    (0x0000_042B, "kbdarme", 5120, "Armenian Eastern (Legacy)"),
    (0x0002_042B, "kbdarmph", 5217, "Armenian Phonetic"),
    (0x0003_042B, "kbdarmty", 5218, "Armenian Typewriter"),
    (0x0001_042B, "kbdarmw", 5121, "Armenian Western (Legacy)"),
    (0x0000_044D, "kbdinasa", 5177, "Assamese - INSCRIPT"),
    (0x0001_042C, "kbdazst", 5234, "Azerbaijani (Standard)"),
    (0x0000_082C, "kbdaze", 5115, "Azerbaijani Cyrillic"),
    (0x0000_042C, "kbdazel", 5117, "Azerbaijani Latin"),
    (0x0000_0445, "kbdinben", 5135, "Bangla"),
    (0x0002_0445, "kbdinbe2", 5178, "Bangla - INSCRIPT"),
    (0x0001_0445, "kbdinbe1", 5136, "Bangla - INSCRIPT (Legacy)"),
    (0x0000_046D, "kbdbash", 5148, "Bashkir"),
    (0x0000_0423, "kbdblr", 5052, "Belarusian"),
    (0x0001_080C, "kbdbene", 5089, "Belgian (Comma)"),
    (0x0000_0813, "kbdbe", 5001, "Belgian (Period)"),
    (0x0000_080C, "kbdbe", 5002, "Belgian French"),
    (0x0000_201A, "kbdbhc", 5155, "Bosnian (Cyrillic)"),
    (0x0003_0402, "kbdbulg", 5180, "Bulgarian"),
    (0x0001_0402, "kbdus", 5054, "Bulgarian (Latin)"),
    (
        0x0004_0402,
        "kbdbgph1",
        5195,
        "Bulgarian (Phonetic Traditional)",
    ),
    (0x0002_0402, "kbdbgph", 5173, "Bulgarian (Phonetic)"),
    (0x0000_0402, "kbdbu", 5053, "Bulgarian (Typewriter)"),
    (0x0000_1009, "kbdca", 5004, "Canadian French"),
    (0x0000_0C0C, "kbdfc", 5005, "Canadian French (Legacy)"),
    (
        0x0001_1009,
        "kbdcan",
        5110,
        "Canadian Multilingual Standard",
    ),
    (0x0000_085F, "kbdtzm", 5229, "Central Atlas Tamazight"),
    (0x0000_0492, "kbdkurd", 5199, "Central Kurdish"),
    (0x0006_0409, "kbdcmk", 5270, "Colemak"),
    (0x0000_0405, "kbdcz", 5031, "Czech"),
    (0x0001_0405, "kbdcz1", 5032, "Czech (QWERTY)"),
    (0x0002_0405, "kbdcz2", 5087, "Czech Programmers"),
    (0x0000_045C, "kbdcher", 5209, "Cherokee Nation"),
    (0x0001_045C, "kbdcherp", 5201, "Cherokee Phonetic"),
    (0x0000_0406, "kbdda", 5007, "Danish"),
    (0x0000_0439, "kbdindev", 5096, "Devanagari - INSCRIPT"),
    (0x0000_0465, "kbddiv1", 5132, "Divehi Phonetic"),
    (0x0001_0465, "kbddiv2", 5133, "Divehi Typewriter"),
    (0x0000_0413, "kbdne", 5008, "Dutch"),
    (0x0000_0C51, "kbddzo", 5235, "Dzongkha"),
    (0x0000_4009, "kbdinen", 5196, "English (India)"),
    (0x0000_0425, "kbdest", 5042, "Estonian"),
    (0x0000_0438, "kbdfo", 5108, "Faeroese"),
    (0x0000_040B, "kbdfi", 5009, "Finnish"),
    (0x0001_083B, "kbdfi1", 5137, "Finnish with Sami"),
    (0x0000_040C, "kbdfr", 5266, "French (Legacy, AZERTY)"),
    (0x0001_040C, "kbdfrna", 5264, "French (Standard, AZERTY)"),
    (0x0002_040C, "kbdfrnb", 5265, "French (Standard, BÉPO)"),
    (0x0002_0437, "kbdgeoer", 5181, "Georgian (Ergonomic)"),
    (0x0000_0437, "kbdgeo", 5119, "Georgian (Legacy)"),
    (0x0003_0437, "kbdgeome", 5215, "Georgian (MES)"),
    (0x0004_0437, "kbdgeooa", 5216, "Georgian (Old Alphabets)"),
    (0x0001_0437, "kbdgeoqw", 5182, "Georgian (QWERTY)"),
    (0x0000_0407, "kbdgr", 5011, "German"),
    (0x0001_0407, "kbdgr1", 5012, "German (IBM)"),
    (0x0002_0407, "kbdgre1", 5267, "German Extended (E1)"),
    (0x0003_0407, "kbdgre2", 5268, "German Extended (E2)"),
    (0x0000_0408, "kbdhe", 5046, "Greek"),
    (0x0001_0408, "kbdhe220", 5048, "Greek (220)"),
    (0x0003_0408, "kbdhela2", 5050, "Greek (220) Latin"),
    (0x0002_0408, "kbdhe319", 5049, "Greek (319)"),
    (0x0004_0408, "kbdhela3", 5051, "Greek (319) Latin"),
    (0x0005_0408, "kbdgkl", 5047, "Greek Latin"),
    (0x0006_0408, "kbdhept", 5122, "Greek Polytonic"),
    (0x0000_046F, "kbdgrlnd", 5170, "Greenlandic"),
    (0x0000_0474, "kbdgn", 5231, "Guarani"),
    (0x0000_0447, "kbdinguj", 5097, "Gujarati"),
    (0x0000_0468, "kbdhau", 5187, "Hausa"),
    (0x0000_0475, "kbdhaw", 5198, "Hawaiian"),
    (0x0000_040D, "kbdheb", 5083, "Hebrew"),
    (0x0002_040D, "kbdhebl3", 5214, "Hebrew (Standard)"),
    (0x0003_040D, "kbdhebsi", 5269, "Hebrew (Standard, 2018)"),
    (0x0001_0439, "kbdinhin", 5105, "Hindi Traditional"),
    (0x0000_040E, "kbdhu", 5033, "Hungarian"),
    (0x0001_040E, "kbdhu1", 5034, "Hungarian 101-key"),
    (0x0000_040F, "kbdic", 5013, "Icelandic"),
    (0x0000_0470, "kbdibo", 5188, "Igbo"),
    (0x0000_085D, "kbdiulat", 5156, "Inuktitut - Latin"),
    (0x0001_045D, "kbdinuk2", 5171, "Inuktitut - Naqittaut"),
    (0x0002_045D, "kbdinuk3", 5271, "Inuktitut - Nattilik"),
    (0x0000_1809, "kbdir", 5014, "Irish"),
    (0x0000_0410, "kbdit", 5015, "Italian"),
    (0x0001_0410, "kbdit142", 5016, "Italian (142)"),
    (0x0000_044B, "kbdinkan", 5098, "Kannada"),
    (0x0000_043F, "kbdkaz", 5113, "Kazakh"),
    (0x0000_0453, "kbdkhmr", 5161, "Khmer"),
    (0x0001_0453, "kbdkni", 5200, "Khmer (NIDA)"),
    (0x0000_0440, "kbdkyr", 5128, "Kyrgyz Cyrillic"),
    (0x0000_0454, "kbdlao", 5162, "Lao"),
    (0x0000_080A, "kbdla", 5017, "Latin American"),
    (0x0000_0426, "kbdlv", 5043, "Latvian"),
    (0x0001_0426, "kbdlv1", 5044, "Latvian (QWERTY)"),
    (0x0002_0426, "kbdlvst", 5224, "Latvian (Standard)"),
    (0x0001_0427, "kbdlt1", 5088, "Lithuanian"),
    (0x0000_0427, "kbdlt", 5045, "Lithuanian IBM"),
    (0x0002_0427, "kbdlt2", 5172, "Lithuanian Standard"),
    (0x0000_046E, "kbdsf", 5168, "Luxembourgish"),
    (0x0000_042F, "kbdmac", 5109, "Macedonian"),
    (0x0001_042F, "kbdmacst", 5174, "Macedonian - Standard"),
    (0x0000_044C, "kbdinmal", 5099, "Malayalam"),
    (0x0000_043A, "kbdmlt47", 5140, "Maltese 47-Key"),
    (0x0001_043A, "kbdmlt48", 5141, "Maltese 48-Key"),
    (0x0000_0481, "kbdmaori", 5146, "Maori"),
    (0x0000_044E, "kbdinmar", 5104, "Marathi"),
    (
        0x0000_0850,
        "kbdmonmo",
        5158,
        "Mongolian (Mongolian Script)",
    ),
    (0x0000_0450, "kbdmon", 5127, "Mongolian Cyrillic"),
    (0x0000_0461, "kbdnepr", 5169, "Nepali"),
    (0x0000_0414, "kbdno", 5018, "Norwegian"),
    (0x0000_043B, "kbdno1", 5138, "Norwegian with Sami"),
    (0x0000_0448, "kbdinori", 5100, "Odia"),
    (0x0000_0463, "kbdpash", 5159, "Pashto (Afghanistan)"),
    (0x0000_0429, "kbdfa", 5124, "Persian"),
    (0x0005_0429, "kbdfar", 5213, "Persian (Standard)"),
    (0x0001_0415, "kbdpl", 5036, "Polish (214)"),
    (0x0000_0415, "kbdpl1", 5035, "Polish (Programmers)"),
    (0x0000_0816, "kbdpo", 5019, "Portuguese"),
    (0x0000_0416, "kbdbr", 5003, "Portuguese (Brazil ABNT)"),
    (0x0001_0416, "kbdbr", 5126, "Portuguese (Brazil ABNT2)"),
    (0x0000_0446, "kbdinpun", 5101, "Punjabi"),
    (0x0000_0418, "kbdro", 5037, "Romanian (Legacy)"),
    (0x0002_0418, "kbdropr", 5176, "Romanian (Programmers)"),
    (0x0001_0418, "kbdrost", 5175, "Romanian (Standard)"),
    (0x0000_0419, "kbdru", 5055, "Russian"),
    (0x0002_0419, "kbdrum", 5203, "Russian - Mnemonic"),
    (0x0001_0419, "kbdru1", 5056, "Russian (Typewriter)"),
    (0x0000_0485, "kbdyak", 5160, "Sakha"),
    (
        0x0002_083B,
        "kbdsmsfi",
        5142,
        "Sami Extended Finland-Sweden",
    ),
    (0x0001_043B, "kbdsmsno", 5143, "Sami Extended Norway"),
    (0x0001_1809, "kbdgae", 5125, "Scottish Gaelic"),
    (0x0000_0C1A, "kbdycc", 5057, "Serbian (Cyrillic)"),
    (0x0000_081A, "kbdycl", 5038, "Serbian (Latin)"),
    (0x0000_046C, "kbdnso", 5186, "Sesotho sa Leboa"),
    (0x0000_0432, "kbdnso", 5191, "Setswana"),
    (0x0000_045B, "kbdsn1", 5166, "Sinhala"),
    (0x0001_045B, "kbdsw09", 5167, "Sinhala - Wij 9"),
    (0x0000_041B, "kbdsl", 5039, "Slovak"),
    (0x0001_041B, "kbdsl1", 5040, "Slovak (QWERTY)"),
    (0x0000_0424, "kbdcr", 5041, "Slovenian"),
    (0x0001_042E, "kbdsorex", 5164, "Sorbian Extended"),
    (0x0002_042E, "kbdsors1", 5184, "Sorbian Standard"),
    (0x0000_042E, "kbdsorst", 5163, "Sorbian Standard (Legacy)"),
    (0x0000_040A, "kbdsp", 5020, "Spanish"),
    (0x0001_040A, "kbdes", 5021, "Spanish Variation"),
    (0x0000_041A, "kbdcr", 5030, "Standard"),
    (0x0000_041D, "kbdsw", 5022, "Swedish"),
    (0x0000_083B, "kbdfi1", 5144, "Swedish with Sami"),
    (0x0000_100C, "kbdsf", 5023, "Swiss French"),
    (0x0000_0807, "kbdsg", 5024, "Swiss German"),
    (0x0000_045A, "kbdsyr1", 5130, "Syriac"),
    (0x0001_045A, "kbdsyr2", 5131, "Syriac Phonetic"),
    (0x0000_0428, "kbdtajik", 5151, "Tajik"),
    (0x0000_0449, "kbdintam", 5102, "Tamil"),
    (0x0002_0449, "kbdtam99", 5246, "Tamil 99"),
    (0x0001_0444, "kbdtt102", 5233, "Tatar"),
    (0x0000_0444, "kbdtat", 5116, "Tatar (Legacy)"),
    (0x0000_044A, "kbdintel", 5103, "Telugu"),
    (0x0000_041E, "kbdth0", 5079, "Thai Kedmanee"),
    (0x0002_041E, "kbdth2", 5081, "Thai Kedmanee (non-ShiftLock)"),
    (0x0001_041E, "kbdth1", 5080, "Thai Pattachote"),
    (
        0x0003_041E,
        "kbdth3",
        5082,
        "Thai Pattachote (non-ShiftLock)",
    ),
    (0x0000_0451, "kbdtiprc", 5154, "Tibetan (PRC)"),
    (0x0001_0451, "kbdtiprd", 5222, "Tibetan (PRC) - Updated"),
    (0x0000_105F, "kbdtifi", 5207, "Tifinagh (Basic)"),
    (0x0001_105F, "kbdtifi2", 5208, "Tifinagh (Extended)"),
    (0x0001_041F, "kbdtuf", 5059, "Turkish F"),
    (0x0000_041F, "kbdtuq", 5060, "Turkish Q"),
    (0x0000_0442, "kbdturme", 5150, "Turkmen"),
    (0x0000_0422, "kbdur", 5058, "Ukrainian"),
    (0x0002_0422, "kbdur1", 5179, "Ukrainian (Enhanced)"),
    (0x0000_0809, "kbduk", 5025, "United Kingdom"),
    (0x0000_0452, "kbdukx", 5145, "United Kingdom Extended"),
    (
        0x0003_0409,
        "kbdusl",
        5027,
        "United States-Dvorak for left hand",
    ),
    (
        0x0004_0409,
        "kbdusr",
        5028,
        "United States-Dvorak for right hand",
    ),
    (0x0000_0420, "kbdurdu", 5129, "Urdu"),
    (0x0000_0409, "kbdus", 5000, "US"),
    (0x0001_0480, "kbdughr1", 5185, "Uyghur"),
    (0x0000_0480, "kbdughr", 5165, "Uyghur (Legacy)"),
    (0x0000_0843, "kbduzb", 5114, "Uzbek Cyrillic"),
    (0x0000_042A, "kbdvntc", 5118, "Vietnamese"),
    (0x0000_0488, "kbdwol", 5190, "Wolof"),
    (0x0000_046A, "kbdyba", 5189, "Yoruba"),
];

/// `VK_TO_BIT`
#[repr(C)]
struct Held {
    key: u8,
    bit: u8,
}

/// `MODIFIERS`
#[repr(C)]
struct Modifiers {
    held: *const Held,
    last: u16,
    columns: [u8; 0],
}

/// `VK_TO_WCHAR_TABLE`
#[repr(C)]
struct Characters {
    rows: *const u8,
    columns: u8,
    size: u8,
}

/// `DEADKEY`
#[repr(C)]
struct Accent {
    letter: u16,
    accent: u16,
    both: u16,
    flags: u16,
}

/// `VSC_LPWSTR`
#[repr(C)]
struct Name {
    code: u8,
    text: *const u16,
}

/// `VSC_VK`
#[repr(C)]
struct Extended {
    code: u8,
    key: u16,
}

/// `KBDTABLES`
#[repr(C)]
struct Tables {
    modifiers: *const Modifiers,
    characters: *const Characters,
    accents: *const Accent,
    names: *const Name,
    extended_names: *const Name,
    accent_names: *const *const u16,
    codes: *const u16,
    code_count: u8,
    extended: *const Extended,
    paused: *const Extended,
    flags: u32,
    longest: u8,
    several_size: u8,
    several: *const u8,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The rows of a table, up to the one that says it is the end.
unsafe fn rows<'a, T: 'a>(
    first: *const T,
    is_last: impl Fn(&T) -> bool + 'a,
) -> impl Iterator<Item = &'a T> {
    let rows = (0..).map_while(move |at| {
        // SAFETY: the DLLs end their tables with a row of zeros.
        (!first.is_null()).then(|| unsafe { &*first.add(at) })
    });
    rows.take_while(move |row| !is_last(row))
}

unsafe fn text(start: *const u16) -> Vec<u16> {
    // SAFETY: the caller gives a text that ends in a null.
    let units = (0..).map(|at| unsafe { start.add(at).read() });
    units.take_while(|&unit| unit != 0).collect()
}

/// Some come without the marks that `kbd.h` gives them, or carry others that do not matter here.
fn key(own: u16) -> u16 {
    own & (0xFF | mark::EXTENDED | mark::NUMERIC)
}

struct Row {
    head: u16,
    kinds: u32,
    characters: Vec<u16>,
}

/// What each key types.
unsafe fn typed(tables: &Tables) -> Vec<Row> {
    const DEAD: u16 = 0xF001;
    const SEVERAL: u16 = 0xF002;
    const OF_ACCENTS: u8 = 0xFF;
    const HAS_LOCKED: u8 = 2;
    let mut all = Vec::new();
    // SAFETY: each table says how many columns and bytes its rows have.
    unsafe {
        for part in rows(tables.characters, |part| part.rows.is_null()) {
            let row = |at: usize| part.rows.add(at * part.size as usize);
            let characters = |at: usize| {
                let start = row(at).add(2).cast::<u16>();
                (0..part.columns as usize).map(move |column| start.add(column).read_unaligned())
            };
            let mut locked = None;
            for at in (0..).take_while(|&at| row(at).read() != 0) {
                let (own, attributes) = (row(at).read(), row(at).add(1).read());
                if own == OF_ACCENTS {
                    continue;
                }
                let is_locked = locked.take() == Some(own);
                if !is_locked && attributes & HAS_LOCKED != 0 {
                    locked = Some(own);
                }
                let accents: Vec<u16> = match row(at + 1).read() {
                    OF_ACCENTS => characters(at + 1).collect(),
                    _ => Vec::new(),
                };
                let mut kinds = 0;
                let characters = characters(at).enumerate().map(|(column, unit)| {
                    let (kind, unit) = match unit {
                        NOTHING => (kind::NOTHING, NOTHING),
                        DEAD => (
                            kind::ACCENT,
                            accents.get(column).copied().unwrap_or(NOTHING),
                        ),
                        SEVERAL => (kind::SEVERAL, unit),
                        unit => (kind::CHARACTER, unit),
                    };
                    kinds |= kind << (column * 2);
                    unit
                });
                let characters = characters.collect();
                let marks = attribute::CAPITALS | attribute::CAPITALS_ALT_GR;
                let mark = if is_locked { attribute::LOCKED } else { 0 };
                all.push(Row {
                    head: own as u16 | (attributes as u16) << 8 & marks | mark,
                    kinds,
                    characters,
                });
            }
        }
    }
    all
}

struct Writer(Vec<u16>);

impl Writer {
    fn table(&mut self, table: usize, width: usize, words: &[u16]) {
        self.0[header::TABLES + table * 2] = self.0.len() as u16;
        self.0[header::TABLES + table * 2 + 1] = (words.len() / width) as u16;
        self.0.extend(words);
    }
}

/// The layout in the format of windrost, and all that it types with one key.
unsafe fn convert(tables: &Tables, id: u32, device: u16, names: [&str; 2]) -> Result<Vec<u16>> {
    let mut to = Writer(vec![0; header::ALL]);
    // SAFETY: all this is what `kbd.h` says that the DLLs have.
    unsafe {
        let typed = typed(tables);
        let columns = typed.iter().map(|row| row.characters.len()).max();
        let columns = columns.ok_or("a layout without keys")?;
        to.0[0] = header::MAGIC;
        to.0[header::ID] = id as u16;
        to.0[header::ID + 1] = (id >> 16) as u16;
        to.0[header::LANGUAGE] = usual_language(id);
        to.0[header::DEVICE] = device;
        to.0[header::FLAGS] = tables.flags as u16 & (header::HAS_ALT_GR | header::SHIFT_UNLOCKS);
        to.0[header::COLUMNS] = columns as u16;
        to.0[header::LONGEST] = tables.longest as u16;

        let modifiers = tables.modifiers;
        let first = (&raw const (*modifiers).columns).cast::<u8>();
        let combinations = 0..=(*modifiers).last as usize;
        let combinations: Vec<u16> = combinations.map(|at| first.add(at).read() as u16).collect();
        to.table(table::COMBINATIONS, 1, &combinations);
        let held = rows((*modifiers).held, |row| row.key == 0);
        let held: Vec<u16> = held
            .flat_map(|row| [row.key as u16, row.bit as u16])
            .collect();
        to.table(table::HELD, 2, &held);

        let codes = std::slice::from_raw_parts(tables.codes, tables.code_count as usize);
        let codes: Vec<u16> = codes
            .iter()
            .map(|&own| key(own) & !mark::EXTENDED)
            .collect();
        to.table(table::CODES, 1, &codes);
        let extended = rows(tables.extended, |row| row.code == 0);
        let extended = extended.flat_map(|row| [row.code as u16, key(row.key) | mark::EXTENDED]);
        to.table(table::EXTENDED, 2, &extended.collect::<Vec<_>>());

        let mut keys = Vec::new();
        for row in &typed {
            let missing = columns - row.characters.len();
            let no_more = (0..missing).map(|at| kind::NOTHING << ((columns - 1 - at) * 2));
            let kinds = row.kinds | no_more.fold(0, |all, kind| all | kind);
            keys.extend([row.head, kinds as u16, (kinds >> 16) as u16]);
            keys.extend(&row.characters);
            keys.extend(std::iter::repeat_n(NOTHING, missing));
        }
        to.table(table::KEYS, 3 + columns, &keys);

        let accents = rows(tables.accents, |row| (row.letter, row.accent) == (0, 0));
        let accents = accents.flat_map(|row| [row.accent, row.letter, row.both, row.flags & 1]);
        to.table(table::ACCENTS, 4, &accents.collect::<Vec<_>>());

        let mut several = Vec::new();
        if !tables.several.is_null() {
            let row = |at: usize| tables.several.add(at * tables.several_size as usize);
            for own in (0..).map(row).take_while(|row| row.read() != 0) {
                let words = own.cast::<u16>();
                several.push(own.read() as u16);
                several.extend((1..2 + tables.longest as usize).map(|at| words.add(at).read()));
            }
        }
        to.table(table::SEVERAL, 2 + tables.longest as usize, &several);

        let mut written = Vec::new();
        for (names, mark) in [(tables.names, 0), (tables.extended_names, mark::EXTENDED)] {
            for name in rows(names, |name| name.code == 0) {
                let text = text(name.text);
                written.extend([name.code as u16 | mark, text.len() as u16]);
                written.extend(text);
            }
        }
        to.table(table::NAMES, 1, &written);
    }
    for (table, name) in [table::TITLE, table::ENGLISH].into_iter().zip(names) {
        to.table(table, 1, &name.encode_utf16().collect::<Vec<_>>());
    }
    let size = to.0.len();
    if size % 2 != 0 {
        to.0.push(0);
    }
    to.0[header::SIZE] = u16::try_from(size)?;
    Ok(to.0)
}

/// Whether what it types is drawn. A few strange letters are forgiven.
fn is_drawn(layout: &[u16], letters: &HashSet<char>) -> bool {
    let layout = comun::keyboard::Layout::new(layout).expect("it has just been written");
    let typed = (1..=0xFE).flat_map(|key| [0, 1].map(|held| layout.give(key, held, false)));
    let typed = typed.filter_map(|given| match given {
        comun::keyboard::Given::Character(unit) => char::from_u32(unit as u32),
        comun::keyboard::Given::Several(_) => Some(char::REPLACEMENT_CHARACTER),
        _ => None,
    });
    let written: Vec<char> = typed.filter(|c| !c.is_ascii()).collect();
    let known = written.iter().filter(|c| letters.contains(c)).count();
    known * 10 >= written.len() * 9
}

/// Those that type letters that are drawn, in the format of the file.
pub fn list(letters: &HashSet<char>) -> Result<Vec<u8>> {
    const FROM_SYSTEM: u32 = 0x800;
    const ONLY_TEXTS: u32 = 0x22;
    // SAFETY: they are DLLs of Windows, and these are the types of the functions.
    let names = unsafe { LoadLibraryExW(wide("input.dll").as_ptr(), 0, ONLY_TEXTS) };
    let mut found: Vec<(u32, Vec<u16>)> = Vec::new();
    let mut variants = 0;
    for &(id, file, name, english) in LAYOUTS {
        let device = match id >> 16 {
            0 => id as u16,
            _ => {
                variants += 1;
                0xF000 | variants
            }
        };
        let mut units = [0; 128];
        // SAFETY: same as above. The tables are in the DLL, which stays loaded.
        let layout = unsafe {
            let size = LoadStringW(names, name, units.as_mut_ptr(), 128);
            let own = String::from_utf16_lossy(&units[..size.max(0) as usize]);
            let own = if own.is_empty() { english } else { &own };
            let library = LoadLibraryExW(wide(&format!("{file}.dll")).as_ptr(), 0, FROM_SYSTEM);
            if library == 0 {
                continue; // this Windows does not have it
            }
            let function = GetProcAddress(library, c"KbdLayerDescriptor".as_ptr());
            if function.is_null() {
                return Err(format!("{file}.dll is not a keyboard").into());
            }
            let describe: extern "system" fn() -> *const Tables = std::mem::transmute(function);
            convert(&*describe(), id, device, [own, english])?
        };
        if is_drawn(&layout, letters) {
            found.push((id, layout));
        }
    }
    if found.is_empty() {
        return Err("Windows does not have any keyboard".into());
    }
    let mut start = 4 + found.len() * size_of::<Listed>();
    let mut file = Vec::from((found.len() as u32).to_le_bytes());
    for (id, layout) in &found {
        let size = layout.len() * 2;
        file.extend(
            [*id, start as u32, size as u32]
                .iter()
                .flat_map(|n| n.to_le_bytes()),
        );
        start += size;
    }
    let words = found.iter().flat_map(|(_, layout)| layout);
    file.extend(words.flat_map(|word| word.to_le_bytes()));
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use comun::keyboard::{Given, Layout, SPANISH, with};

    fn all() -> Vec<(u32, Vec<u16>)> {
        let file = list(&crate::drawn_letters().unwrap()).unwrap();
        let number = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let one = |at: usize| {
            let (id, start, size) = (number(at), number(at + 4), number(at + 8));
            let words = file[start..start + size].chunks(2);
            let words = words.map(|word| u16::from_le_bytes([word[0], word[1]]));
            (id as u32, words.collect())
        };
        (0..number(0)).map(|at| one(4 + at * 12)).collect()
    }

    #[test]
    fn they_type_what_they_should() {
        let all = all();
        println!("{} layouts", all.len());
        let get = |id: u32| {
            let (_, words) = all.iter().find(|(own, _)| *own == id).unwrap();
            Layout::new(words).unwrap()
        };
        let character = |c: char| Given::Character(c as u16);
        let german = get(0x407);
        assert_eq!(german.key(0x2C, false), b'Y' as u16);
        assert_eq!(
            german.give(b'Q', with::CONTROL | with::ALT, false),
            character('@')
        );
        assert_eq!(
            german.give(b'Y', with::CONTROL, false),
            Given::Character(0x19)
        );
        let french = get(0x40C);
        assert_eq!(french.key(0x10, false), b'A' as u16);
        assert_eq!(french.give(b'2', 0, false), character('é'));
        assert!(!get(0x409).has(header::HAS_ALT_GR) && french.has(header::HAS_ALT_GR));
        assert_eq!(get(0x419).give(b'A', with::SHIFT, false), character('Ф'));
        assert_eq!(
            get(0x0002_0409).give(0xDE, 0, false),
            Given::Accent('\'' as u16)
        );
    }

    /// The one that windrost carries for when there is no file.
    #[test]
    fn the_spanish_one_is_that_of_windows() {
        let all = all();
        let (_, words) = all.iter().find(|(id, _)| *id == 0x40A).unwrap();
        let (real, own) = (Layout::new(words).unwrap(), Layout::new(&SPANISH).unwrap());
        assert_eq!((real.handle(), real.id()), (own.handle(), own.id()));
        for code in 0..0x59 {
            assert_eq!(real.key(code, false), own.key(code, false), "code {code:x}");
        }
        let mut wrong = Vec::new();
        for key in 1..=0xFE {
            for held in 0..8 {
                for capitals in [false, true] {
                    let [one, other] = [real, own].map(|own| own.give(key, held, capitals));
                    if one != other {
                        wrong.push(format!(
                            "{key:x} with {held}, {capitals}: {one:x?} {other:x?}"
                        ));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
        for accent in "´`^¨~".encode_utf16() {
            for letter in 1..0x250 {
                let [one, other] = [real, own].map(|own| own.compose(accent, letter));
                if one != other {
                    wrong.push(format!("{accent:x} and {letter:x}: {one:x?} {other:x?}"));
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }
}
