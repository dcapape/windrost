//! The text analyzer, the files read by the program itself, the names written in them and the font
//! sets. With the same fonts, Windows gives the same.

use super::*;
use std::sync::Mutex;

const FAILED: i32 = 0x8000_4005_u32 as i32;

/// A `GUID` in memory.
type Id = (u32, u16, u16, [u8; 8]);

const fn id(number: u128) -> Id {
    (
        (number >> 96) as u32,
        (number >> 80) as u16,
        (number >> 64) as u16,
        (number as u64).to_be_bytes(),
    )
}

pub(crate) unsafe fn ask(object: Object, number: u128) -> Option<Object> {
    let mut found = ptr::null_mut();
    let id = id(number);
    let status = unsafe { call!(object, 0, *const Id: &id, *mut Object: &mut found => i32) };
    (status >= 0).then_some(found)
}

// --- The text being analyzed ---

#[repr(C)]
struct Source {
    table: *const [*const (); 8],
    text: Vec<u16>,
    is_backwards: u32,
    locale: Vec<u16>,
    numbers: Object,
}

struct Eight([*const (); 8]);
struct Seven([*const (); 7]);

// SAFETY: they are addresses of functions.
unsafe impl Sync for Eight {}
// SAFETY: like the previous one.
unsafe impl Sync for Seven {}

static SOURCE: Eight = Eight([
    same as *const (),
    counted as *const (),
    counted as *const (),
    text_at as *const (),
    text_before as *const (),
    direction as *const (),
    locale_at as *const (),
    numbers_at as *const (),
]);

unsafe fn source<'a>(this: Object) -> &'a Source {
    unsafe { &*this.cast::<Source>() }
}

/// Eight at a time, so that it has to be requested several times.
unsafe extern "system" fn text_at(
    this: Object,
    at: u32,
    text: *mut *const u16,
    length: *mut u32,
) -> i32 {
    unsafe {
        let rest = source(this).text.get(at as usize..).unwrap_or_default();
        *length = rest.len().min(8) as u32;
        *text = if rest.is_empty() {
            ptr::null()
        } else {
            rest.as_ptr()
        };
    }
    0
}

unsafe extern "system" fn text_before(
    this: Object,
    at: u32,
    text: *mut *const u16,
    length: *mut u32,
) -> i32 {
    unsafe {
        *length = at;
        *text = if at == 0 {
            ptr::null()
        } else {
            source(this).text.as_ptr()
        };
    }
    0
}

unsafe extern "system" fn direction(this: Object) -> u32 {
    unsafe { source(this).is_backwards }
}

unsafe extern "system" fn locale_at(
    this: Object,
    at: u32,
    length: *mut u32,
    name: *mut *const u16,
) -> i32 {
    unsafe {
        let source = source(this);
        *length = (source.text.len() as u32).saturating_sub(at);
        *name = source.locale.as_ptr();
    }
    0
}

unsafe extern "system" fn numbers_at(
    this: Object,
    at: u32,
    length: *mut u32,
    numbers: *mut Object,
) -> i32 {
    unsafe {
        let source = source(this);
        *length = (source.text.len() as u32).saturating_sub(at);
        *numbers = source.numbers;
        // Whoever asks releases what it is given.
        if !source.numbers.is_null() {
            call!(source.numbers, 1, => u32);
        }
    }
    0
}

/// What has been said about each run.
static TOLD: Mutex<Vec<(u32, u32, [u32; 2])>> = Mutex::new(Vec::new());

static SINK: Seven = Seven([
    same as *const (),
    counted as *const (),
    counted as *const (),
    script_told as *const (),
    breaks_told as *const (),
    level_told as *const (),
    numbers_told as *const (),
]);

unsafe extern "system" fn script_told(
    _: Object,
    at: u32,
    length: u32,
    found: *const Script,
) -> i32 {
    let found = unsafe { *found };
    let mut told = TOLD.lock().unwrap();
    told.push((at, length, [found.script as u32, found.shapes]));
    0
}

unsafe extern "system" fn breaks_told(_: Object, at: u32, length: u32, found: *const u8) -> i32 {
    let mut told = TOLD.lock().unwrap();
    let found = unsafe { std::slice::from_raw_parts(found, length as usize) };
    told.extend((at..).zip(found).map(|(at, &one)| (at, 1, [one as u32, 0])));
    0
}

unsafe extern "system" fn level_told(_: Object, at: u32, length: u32, own: u8, level: u8) -> i32 {
    TOLD.lock()
        .unwrap()
        .push((at, length, [own as u32, level as u32]));
    0
}

unsafe extern "system" fn numbers_told(_: Object, at: u32, length: u32, numbers: Object) -> i32 {
    TOLD.lock()
        .unwrap()
        .push((at, length, [!numbers.is_null() as u32, 0]));
    0
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Script {
    script: u16,
    shapes: u32,
}

impl Script {
    /// As it is passed to functions: whole in a register.
    fn whole(self) -> u64 {
        u64::from(self.shapes) << 32 | u64::from(self.script)
    }
}

struct Text {
    source: Box<Source>,
}

impl Text {
    fn new(text: &str, locale: &str, is_backwards: bool, numbers: Object) -> Self {
        Self {
            source: Box::new(Source {
                table: &SOURCE.0,
                text: text.encode_utf16().collect(),
                is_backwards: is_backwards as u32,
                locale: wide(locale),
                numbers,
            }),
        }
    }

    /// What one of the analysis functions says, in order and with contiguous parts joined.
    unsafe fn told(&self, analyzer: Object, which: usize) -> Vec<(u32, u32, [u32; 2])> {
        assert!(!self.source.table.is_null());
        let table = &raw const SINK.0;
        let sink = (&raw const table).cast_mut().cast();
        let source: Object = (&raw const *self.source).cast_mut().cast();
        let length = self.source.text.len() as u32;
        TOLD.lock().unwrap().clear();
        let status = unsafe {
            call!(analyzer, which, Object: source, u32: 0, u32: length, Object: sink => i32)
        };
        if status != 0 {
            println!("  función {which}: {status:#x}");
        }
        let mut told = std::mem::take(&mut *TOLD.lock().unwrap());
        told.sort();
        let mut joined: Vec<(u32, u32, [u32; 2])> = Vec::new();
        for (at, length, what) in told {
            match joined.last_mut() {
                Some(last) if last.2 == what && last.0 + last.1 == at => last.1 += length,
                _ => joined.push((at, length, what)),
            }
        }
        joined
    }
}

// --- Scripts, directions and breaks ---

unsafe fn script_name(analyzer: Object, script: Script) -> String {
    let mut properties = [0u32; 5];
    unsafe {
        let status = call!(analyzer, 14, u64: script.whole(),
            *mut [u32; 5]: &mut properties => i32);
        let [code, number, ahead, filler, flags] = properties;
        let code = code.to_le_bytes().map(char::from);
        let code: String = code.iter().collect();
        format!("{code} {number} {ahead} {filler:#x} {flags:#b} {status:#x}")
    }
}

unsafe fn analyze(analyzer: Object) {
    const TEXTS: [(&str, bool); 15] = [
        ("Hola, mundo. (12) Привет! αβγ", false),
        ("12, abc", false),
        ("... 12", false),
        ("", false),
        ("abc שלום 12 עולם (x)", false),
        ("abc שלום 12 עולם (x)", true),
        ("السلام عليكم 1.5%", true),
        ("a\tb\r\nc\u{AD}d\u{200B}e\u{A0}f - g-h", false),
        ("漢字かなカナ한글 กขค नमस्ते", false),
        ("e\u{301}l 😀 \u{202E}abc\u{202C} d", false),
        ("http://a.b/c?d=1&e=2 10,5 € $3", false),
        ("a/b «c» “d” ¿e? 3.º", false),
        (
            "a\u{200D}b\u{200C}c\u{FEFF}d\u{2028}e\u{2066}f\u{2069}g\u{200E}h\u{2003}i",
            false,
        ),
        (
            "a\u{202B}b\u{202A}c\u{202C}d\u{202C}e\u{2067}f\u{2069}g",
            false,
        ),
        ("a-b--c... d!e?f)g(h [i] {j} k;l:m 1-2 a%b", false),
    ];
    unsafe {
        for (text, is_backwards) in TEXTS {
            println!("analizar «{}» {is_backwards}", text.escape_debug());
            let text = Text::new(text, "es-ES", is_backwards, ptr::null_mut());
            for (at, length, [script, shapes]) in text.told(analyzer, 3) {
                let script = Script {
                    script: script as u16,
                    shapes,
                };
                let name = script_name(analyzer, script);
                println!("  escritura {at} {length} {shapes}: {name}");
            }
            println!("  niveles {:?}", text.told(analyzer, 4));
            let breaks = text.told(analyzer, 6);
            let breaks = breaks.iter().flat_map(|(_, length, [what, _])| {
                (0..*length).map(move |_| {
                    let [before, after] = [what & 3, what >> 2 & 3];
                    let space = if what >> 4 & 1 != 0 { "e" } else { "" };
                    let hyphen = if what >> 5 & 1 != 0 { "g" } else { "" };
                    format!("{before}{after}{space}{hyphen}")
                })
            });
            println!("  cortes {}", breaks.collect::<Vec<_>>().join(" "));
        }
    }
}

/// The digits specific to each language.
unsafe fn numbers(factory: Object, analyzer: Object, face: Object) {
    unsafe {
        for (method, locale) in [
            (0, "es-ES"),
            (0, "ar-EG"),
            (0, "ar-SA"),
            (0, "fa-IR"),
            (0, "hi-IN"),
            (1, "fa-IR"),
            (1, "ar-EG"),
            (2, "ar-EG"),
            (3, "ar-EG"),
            (4, "fa-IR"),
            (3, "hi-IN"),
            (3, "th-TH"),
            (4, "th-TH"),
            (3, "es-ES"),
            (9, "es-ES"),
        ] {
            let mut made: Object = ptr::null_mut();
            let name = wide(locale);
            let status = call!(factory, 22, u32: method, *const u16: name.as_ptr(), i32: 1,
                *mut Object: &mut made => i32);
            println!("cifras {method} {locale}: {status:#x} {}", !made.is_null());
            if made.is_null() {
                continue;
            }
            for text in [
                "a 1.5% 20,3 b",
                "a, b. 5. ,6 %7 8 % 1.5.3, 4 x9y .. 1..2 1,,2",
                "12 سلام 34 ab 56 سل 7",
                "-1 +2 3:4 5/6 7\u{A0}8 9$",
            ] {
                let text = Text::new(text, locale, false, made);
                println!("  tramos {:?}", text.told(analyzer, 5));
            }
            // With the others there is nothing to change.
            if method >= 3 {
                let shaped = Shaped::new(analyzer, face, "a 0123456789.,% b", false, made, &[]);
                println!("  letras {:?}", shaped.glyphs);
            }
        }
    }
}

// --- Letters of a text ---

struct Shaped {
    text: Vec<u16>,
    script: Script,
    is_backwards: bool,
    map: Vec<u16>,
    of_text: Vec<u16>,
    glyphs: Vec<u16>,
    of_glyphs: Vec<u16>,
}

/// `DWRITE_FONT_FEATURE` and `DWRITE_TYPOGRAPHIC_FEATURES`.
type Feature = (u32, u32);
#[repr(C)]
struct Features {
    list: *const Feature,
    count: u32,
}

impl Shaped {
    unsafe fn new(
        analyzer: Object,
        face: Object,
        text: &str,
        is_backwards: bool,
        numbers: Object,
        features: &[Feature],
    ) -> Self {
        let source = Text::new(text, "es-ES", is_backwards, ptr::null_mut());
        let script = unsafe { source.told(analyzer, 3) };
        let [script, shapes] = script.first().map_or([0; 2], |(_, _, what)| *what);
        let script = Script {
            script: script as u16,
            shapes,
        };
        let text = source.source.text.clone();
        let length = text.len();
        let locale = wide("es-ES");
        let (mut map, mut of_text) = (vec![0u16; length], vec![0u16; length]);
        let (mut glyphs, mut of_glyphs) = (vec![0u16; 64], vec![0u16; 64]);
        let mut count = 0u32;
        let own = Features {
            list: features.as_ptr(),
            count: features.len() as u32,
        };
        let list = [&raw const own];
        let lengths = [length as u32];
        let ranges = !features.is_empty() as u32;
        let (list, lengths) = match ranges {
            0 => (ptr::null(), ptr::null()),
            _ => (list.as_ptr(), lengths.as_ptr()),
        };
        let status = unsafe {
            call!(analyzer, 7, *const u16: text.as_ptr(), u32: length as u32, Object: face,
                i32: 0, i32: is_backwards as i32, *const Script: &script,
                *const u16: locale.as_ptr(), Object: numbers, *const *const Features: list,
                *const u32: lengths, u32: ranges, u32: 64, *mut u16: map.as_mut_ptr(),
                *mut u16: of_text.as_mut_ptr(), *mut u16: glyphs.as_mut_ptr(),
                *mut u16: of_glyphs.as_mut_ptr(), *mut u32: &mut count => i32)
        };
        if status != 0 {
            println!("  GetGlyphs: {status:#x}");
        }
        glyphs.truncate(count as usize);
        of_glyphs.truncate(count as usize);
        Self {
            text,
            script,
            is_backwards,
            map,
            of_text,
            glyphs,
            of_glyphs,
        }
    }

    unsafe fn place(
        &mut self,
        analyzer: Object,
        face: Object,
        gdi: bool,
    ) -> (Vec<f32>, Vec<[f32; 2]>) {
        let count = self.glyphs.len();
        let locale = wide("es-ES");
        let (mut advances, mut offsets) = (vec![0f32; count], vec![[0f32; 2]; count]);
        let backwards = self.is_backwards as i32;
        let status = unsafe {
            match gdi {
                false => call!(analyzer, 8, *const u16: self.text.as_ptr(),
                    *const u16: self.map.as_ptr(), *mut u16: self.of_text.as_mut_ptr(),
                    u32: self.text.len() as u32, *const u16: self.glyphs.as_ptr(),
                    *const u16: self.of_glyphs.as_ptr(), u32: count as u32, Object: face,
                    f32: 20.0, i32: 0, i32: backwards, *const Script: &self.script,
                    *const u16: locale.as_ptr(), Object: ptr::null_mut(),
                    Object: ptr::null_mut(), u32: 0, *mut f32: advances.as_mut_ptr(),
                    *mut [f32; 2]: offsets.as_mut_ptr() => i32),
                true => call!(analyzer, 9, *const u16: self.text.as_ptr(),
                    *const u16: self.map.as_ptr(), *mut u16: self.of_text.as_mut_ptr(),
                    u32: self.text.len() as u32, *const u16: self.glyphs.as_ptr(),
                    *const u16: self.of_glyphs.as_ptr(), u32: count as u32, Object: face,
                    f32: 13.0, f32: 1.0, Object: ptr::null_mut(), i32: 1, i32: 0,
                    i32: backwards, *const Script: &self.script,
                    *const u16: locale.as_ptr(), Object: ptr::null_mut(),
                    Object: ptr::null_mut(), u32: 0, *mut f32: advances.as_mut_ptr(),
                    *mut [f32; 2]: offsets.as_mut_ptr() => i32),
            }
        };
        if status != 0 {
            println!("  GetGlyphPlacements: {status:#x}");
        }
        (advances, offsets)
    }
}

/// `DWRITE_JUSTIFICATION_OPPORTUNITY`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Stretch {
    least: f32,
    most: f32,
    squeeze: f32,
    flags: u32,
}

unsafe fn shape(analyzer: Object, face: Object) {
    unsafe {
        let name = text_of(make!(face, 40));
        for text in [
            "AVATAR fi",
            "e\u{301}l\u{200B}a",
            "año (1) ",
            "a\u{AD}b",
            "",
        ] {
            // Selawik has neither the combining accent nor the zero-width space.
            if name == "Selawik" && text.contains('\u{301}') {
                continue;
            }
            println!("letras de «{}» en {name}", text.escape_debug());
            let mut shaped = Shaped::new(analyzer, face, text, false, ptr::null_mut(), &[]);
            // Of the letters: whether it starts a group, whether it is an accent and whether it
            // takes no space.
            let bits = |list: &[u16], shift: u32, mask: u16| -> Vec<u16> {
                list.iter().map(|one| one >> shift & mask).collect()
            };
            println!("  {:?} {:?}", shaped.glyphs, shaped.map);
            println!(
                "  texto {:?} letras {:?}",
                bits(&shaped.of_text, 0, 1),
                bits(&shaped.of_glyphs, 4, 7)
            );
            let (advances, offsets) = shaped.place(analyzer, face, false);
            println!("  avanzan {advances:.3?} {offsets:.2?}");
            let (gdi, _) = shaped.place(analyzer, face, true);
            println!("  en píxeles {gdi:.2?}");
            let count = shaped.glyphs.len();
            if count == 0 {
                continue;
            }
            let (mut spaced, mut moved) = (vec![0f32; count], vec![[0f32; 2]; count]);
            let status = call!(analyzer, 10, f32: 1.0, f32: 2.0, f32: 9.0,
                u32: shaped.text.len() as u32, u32: count as u32, *const u16: shaped.map.as_ptr(),
                *const f32: advances.as_ptr(), *const [f32; 2]: offsets.as_ptr(),
                *const u16: shaped.of_glyphs.as_ptr(), *mut f32: spaced.as_mut_ptr(),
                *mut [f32; 2]: moved.as_mut_ptr() => i32);
            println!("  separadas {status:#x} {spaced:.2?} {moved:.2?}");
            let mut ways = vec![Stretch::default(); count];
            let status = call!(analyzer, 16, Object: face, f32: 20.0,
                u64: shaped.script.whole(), u32: shaped.text.len() as u32,
                u32: count as u32, *const u16: shaped.text.as_ptr(),
                *const u16: shaped.map.as_ptr(), *const u16: shaped.of_glyphs.as_ptr(),
                *mut Stretch: ways.as_mut_ptr() => i32);
            let told: Vec<String> = ways
                .iter()
                .map(|w| {
                    format!(
                        "{:.2} {:.2} {:.2} {:x}",
                        w.least, w.most, w.squeeze, w.flags
                    )
                })
                .collect();
            println!("  se estiran {status:#x} {}", told.join(", "));
            let natural: f32 = advances.iter().sum();
            for more in [4.0, 30.0, 200.0, -4.0] {
                let (mut spaced, mut moved) = (vec![0f32; count], vec![[0f32; 2]; count]);
                let status = call!(analyzer, 17, f32: natural + more, u32: count as u32,
                    *const Stretch: ways.as_ptr(), *const f32: advances.as_ptr(),
                    *const [f32; 2]: offsets.as_ptr(), *mut f32: spaced.as_mut_ptr(),
                    *mut [f32; 2]: moved.as_mut_ptr() => i32);
                println!("  con {more} {status:#x} {spaced:.2?} {moved:.2?}");
            }
        }
        // With the pairs not kerned.
        let kern = u32::from_le_bytes(*b"kern");
        let shaped = Shaped::new(
            analyzer,
            face,
            "AVATAR",
            false,
            ptr::null_mut(),
            &[(kern, 0)],
        );
        println!("sin acercar {:?}", shaped.glyphs);
    }
}

unsafe fn baselines(analyzer: Object, face: Object) {
    unsafe {
        let text = Text::new("a", "es-ES", false, ptr::null_mut());
        let (_, _, [script, shapes]) = text.told(analyzer, 3)[0];
        let script = Script {
            script: script as u16,
            shapes,
        }
        .whole();
        let locale = wide("es-ES");
        for which in 0..10u32 {
            let mut found = Vec::new();
            for is_allowed in [0, 1] {
                let (mut place, mut exists) = (0i32, 0i32);
                let status = call!(analyzer, 11, Object: face, u32: which, i32: 0,
                    i32: is_allowed, u64: script, *const u16: locale.as_ptr(),
                    *mut i32: &mut place, *mut i32: &mut exists => i32);
                found.push(format!("{status:#x} {place} {exists}"));
            }
            println!("renglón {which}: {}", found.join(", "));
        }
        for text in ["abc fi", "Привет", "a\u{301}"] {
            simple(analyzer, face, text);
        }
    }
}

unsafe fn simple(analyzer: Object, face: Object, text: &str) {
    let units: Vec<u16> = text.encode_utf16().collect();
    let (mut is_simple, mut read) = (0i32, 0u32);
    let mut glyphs = vec![0u16; units.len()];
    let status = unsafe {
        call!(analyzer, 15, *const u16: units.as_ptr(), u32: units.len() as u32, Object: face,
            *mut i32: &mut is_simple, *mut u32: &mut read, *mut u16: glyphs.as_mut_ptr() => i32)
    };
    println!(
        "sencillo «{}»: {status:#x} {is_simple} {read} {glyphs:?}",
        text.escape_debug()
    );
}

unsafe fn more(analyzer: Object, face: Object) {
    unsafe {
        let text = Text::new("a", "es-ES", false, ptr::null_mut());
        let (_, _, [script, shapes]) = text.told(analyzer, 3)[0];
        let script = Script {
            script: script as u16,
            shapes,
        }
        .whole();
        let locale = wide("es-ES");
        for angle in 0..5u32 {
            for is_sideways in [0, 1] {
                let mut matrix = [0f32; 6];
                let status = call!(analyzer, 13, u32: angle, i32: is_sideways,
                    *mut [f32; 6]: &mut matrix => i32);
                let matrix = matrix.map(|value| value + 0.0);
                println!("giro {angle} {is_sideways}: {status:#x} {matrix:?}");
                let mut matrix = [0f32; 6];
                let status = call!(analyzer, 19, u32: angle, i32: is_sideways, f32: 10.0,
                    f32: 3.0, *mut [f32; 6]: &mut matrix => i32);
                let matrix = matrix.map(|value| value + 0.0);
                println!("  desde 10 3: {status:#x} {matrix:?}");
            }
        }
        for text in [
            "abc",
            "abc é\u{301}",
            "שלום",
            "a☃",
            "☃a",
            "",
            "\tab",
            "a\tb",
            "aжb",
            "é",
        ] {
            simple(analyzer, face, text);
        }
        let (mut tags, mut count) = ([0u32; 64], 0u32);
        let status = call!(analyzer, 20, Object: face, u64: script, *const u16: locale.as_ptr(),
            u32: 64, *mut u32: &mut count, *mut u32: tags.as_mut_ptr() => i32);
        let mut names: Vec<String> = tags[..count as usize]
            .iter()
            .map(|tag| tag.to_le_bytes().map(char::from).iter().collect())
            .collect();
        names.sort();
        println!("ajustes {status:#x} {names:?}");
        for tag in [b"kern", b"liga", b"sups", b"frac"] {
            let glyphs: [u16; 4] = [3, 36, 234, 235];
            let mut applies = [9u8; 4];
            let status = call!(analyzer, 21, Object: face, u64: script,
                *const u16: locale.as_ptr(), u32: u32::from_le_bytes(*tag), u32: 4,
                *const u16: glyphs.as_ptr(), *mut u8: applies.as_mut_ptr() => i32);
            println!(
                "  {}: {status:#x} {applies:?}",
                String::from_utf8_lossy(tag)
            );
        }
    }
}

// --- Files read by the program ---

/// A loader, its content and a list of files, all in the same object.
struct Own {
    table: *const [*const (); 4],
}

struct Four([*const (); 4]);
// SAFETY: they are addresses of functions.
unsafe impl Sync for Four {}

static LOADER: Four = Four([
    itself as *const (),
    counted as *const (),
    counted as *const (),
    open as *const (),
]);
static STREAM: Seven = Seven([
    itself as *const (),
    counted as *const (),
    counted as *const (),
    fragment as *const (),
    done as *const (),
    size as *const (),
    time as *const (),
]);
static LISTER: Four = Four([
    itself as *const (),
    counted as *const (),
    counted as *const (),
    list as *const (),
]);

struct Five([*const (); 5]);
// SAFETY: they are addresses of functions.
unsafe impl Sync for Five {}

static ENUMERATOR: Five = Five([
    itself as *const (),
    counted as *const (),
    counted as *const (),
    next as *const (),
    current as *const (),
]);

unsafe extern "system" fn itself(this: Object, _: *const c_void, target: *mut Object) -> i32 {
    unsafe { *target = this };
    0
}

#[repr(C)]
struct Stream {
    table: *const [*const (); 7],
    data: Vec<u8>,
}

static FOLDER: Mutex<String> = Mutex::new(String::new());

/// The key is the name of the file.
unsafe extern "system" fn open(_: Object, key: *const u8, length: u32, target: *mut Object) -> i32 {
    let name = unsafe { std::slice::from_raw_parts(key, length as usize) };
    let name = String::from_utf8_lossy(name);
    let folder = FOLDER.lock().unwrap();
    let Ok(data) = fs::read(format!("{folder}\\{name}")) else {
        return FAILED;
    };
    let stream = Box::new(Stream {
        table: &STREAM.0,
        data,
    });
    assert!(!stream.table.is_null());
    unsafe { *target = Box::into_raw(stream).cast() };
    0
}

unsafe extern "system" fn fragment(
    this: Object,
    start: *mut *const u8,
    offset: u64,
    length: u64,
    context: *mut Object,
) -> i32 {
    unsafe {
        let data = &(*this.cast::<Stream>()).data;
        *context = ptr::null_mut();
        match data.get(offset as usize..(offset + length) as usize) {
            Some(part) => *start = part.as_ptr(),
            None => return FAILED,
        }
    }
    0
}

extern "system" fn done(_: Object, _: Object) {}

unsafe extern "system" fn size(this: Object, target: *mut u64) -> i32 {
    unsafe { *target = (*this.cast::<Stream>()).data.len() as u64 };
    0
}

unsafe extern "system" fn time(_: Object, target: *mut u64) -> i32 {
    unsafe { *target = 1 };
    0
}

#[repr(C)]
struct Enumerator {
    table: *const [*const (); 5],
    factory: Object,
    names: Vec<&'static str>,
    current: &'static str,
}

unsafe extern "system" fn list(
    _: Object,
    factory: Object,
    _key: *const u8,
    _length: u32,
    target: *mut Object,
) -> i32 {
    let files = Box::new(Enumerator {
        table: &ENUMERATOR.0,
        factory,
        names: vec!["selawkb.ttf", "no hay", "Cousine-Regular.ttf", "selawk.ttf"],
        current: "",
    });
    assert!(!files.table.is_null());
    unsafe { *target = Box::into_raw(files).cast() };
    0
}

unsafe extern "system" fn next(this: Object, has_one: *mut i32) -> i32 {
    unsafe {
        let files = &mut *this.cast::<Enumerator>();
        // The one that does not exist is skipped, since with it none would come out.
        let found = files
            .names
            .pop()
            .filter(|name| *name != "no hay")
            .or_else(|| files.names.pop());
        *has_one = found.is_some() as i32;
        files.current = found.unwrap_or_default();
    }
    0
}

unsafe extern "system" fn current(this: Object, target: *mut Object) -> i32 {
    unsafe {
        let files = &*this.cast::<Enumerator>();
        custom(files.factory, files.current, target)
    }
}

static OWN: Own = Own { table: &LOADER.0 };
static LISTS: Own = Own { table: &LISTER.0 };

// SAFETY: it only carries the address of a table that does not change.
unsafe impl Sync for Own {}

fn own(one: &'static Own) -> Object {
    (&raw const *one).cast_mut().cast()
}

unsafe fn custom(factory: Object, name: &str, target: *mut Object) -> i32 {
    unsafe {
        call!(factory, 8, *const u8: name.as_ptr(), u32: name.len() as u32, Object: own(&OWN),
            *mut Object: target => i32)
    }
}

unsafe fn files(factory: Object, folder: &str) -> Object {
    folder.clone_into(&mut FOLDER.lock().unwrap());
    unsafe {
        let mut file: Object = ptr::null_mut();
        assert!(!OWN.table.is_null() && !LISTS.table.is_null());
        let status = custom(factory, "selawk.ttf", &mut file);
        println!("sin apuntar: {status:#x}");
        for (which, loader) in [(13, &OWN), (5, &LISTS)] {
            let first = call!(factory, which, Object: own(loader) => i32);
            let again = call!(factory, which, Object: own(loader) => i32);
            println!("apuntar {which}: {first:#x}, otra vez {again:#x}");
        }
        for name in ["selawk.ttf", "no hay"] {
            let mut file: Object = ptr::null_mut();
            let status = custom(factory, name, &mut file);
            let (mut key, mut length) = (ptr::null::<u8>(), 0u32);
            call!(file, 3, *mut *const u8: &mut key, *mut u32: &mut length => i32);
            let key = std::slice::from_raw_parts(key, length as usize);
            let is_own = make!(file, 4) == own(&OWN);
            println!(
                "archivo {name}: {status:#x} {} {is_own}",
                String::from_utf8_lossy(key)
            );
            let (mut known, mut kind, mut face, mut count) = (9i32, 9u32, 9u32, 9u32);
            let status = call!(file, 5, *mut i32: &mut known, *mut u32: &mut kind,
                *mut u32: &mut face, *mut u32: &mut count => i32);
            println!("  {status:#x} {known} {kind} {face} {count}");
            for (kind, index, how) in [(1u32, 0u32, 0u32), (0, 0, 0), (1, 1, 0), (1, 0, 8)] {
                let mut face: Object = ptr::null_mut();
                let status = call!(factory, 9, u32: kind, u32: 1, *const Object: &file, u32: index,
                    u32: how, *mut Object: &mut face => i32);
                println!(
                    "  crear {kind} {index} {how}: {status:#x} {}",
                    !face.is_null()
                );
            }
        }
        // A file on the disk: its key says the path.
        let path = wide(&format!("{folder}\\selawk.ttf"));
        let file = make!(factory, 7, *const u16: path.as_ptr(), Object: ptr::null_mut());
        let (mut key, mut length) = (ptr::null::<u8>(), 0u32);
        call!(file, 3, *mut *const u8: &mut key, *mut u32: &mut length => i32);
        let loader = make!(file, 4);
        let local = ask(loader, 0xB2D9F3EC_C9FE_4A11_A2EC_D86208F7C0A2).expect("no es local");
        let mut size = 0u32;
        call!(local, 4, *const u8: key, u32: length, *mut u32: &mut size => i32);
        let mut path = vec![0u16; size as usize + 1];
        let status = call!(local, 5, *const u8: key, u32: length, *mut u16: path.as_mut_ptr(),
            u32: size + 1 => i32);
        let path = String::from_utf16_lossy(&path[..size as usize]);
        println!(
            "ruta {status:#x} {}",
            path.to_lowercase().ends_with("\\selawk.ttf")
        );
        let missing = wide("C:\\no hay\\nada.ttf");
        let mut file: Object = ptr::null_mut();
        let status = call!(factory, 7, *const u16: missing.as_ptr(), Object: ptr::null_mut(),
            *mut Object: &mut file => i32);
        println!("ruta que no está: {status:#x} {}", !file.is_null());

        let mut found: Object = ptr::null_mut();
        let status = call!(factory, 4, Object: own(&LISTS), *const u8: b"x".as_ptr(), u32: 1,
            *mut Object: &mut found => i32);
        println!("colección propia: {status:#x}");
        for at in 0..call!(found, 3, => u32) {
            let family = make!(found, 4, u32: at);
            println!("  {}", text_of(make!(family, 6)));
            for font in 0..call!(family, 4, => u32) {
                one_font(make!(family, 5, u32: font));
            }
        }
        found
    }
}

/// What each style of a family tells about itself.
unsafe fn one_font(font: Object) {
    unsafe {
        let numbers = [4, 5, 6, 7, 10].map(|which| call!(font, which, => u32));
        println!("    {} {numbers:?}", text_of(make!(font, 8)));
        let mut metrics = [0u16; 10];
        call!(font, 11, *mut u16: metrics.as_mut_ptr() => ());
        println!("      mide {metrics:?}");
        let Some(font) = ask(font, 0x29748ED6_8C9C_4A6A_BE0B_D912E8538944) else {
            println!("      no es IDWriteFont3");
            return;
        };
        let mut panose = [0u8; 10];
        call!(font, 15, *mut u8: panose.as_mut_ptr() => ());
        let numbers = [17, 18, 23].map(|which| call!(font, which, => u32));
        let has = [0x41, 0x4E00].map(|c| call!(font, 22, u32: c => i32));
        println!("      {panose:?} {numbers:?} {has:?}");
    }
}

unsafe fn names(face: Object) {
    unsafe {
        for which in 0..23u32 {
            let (mut names, mut exists) = (ptr::null_mut(), 9i32);
            let status = call!(face, 42, u32: which, *mut Object: &mut names, *mut i32: &mut exists
                => i32);
            let told = match names.is_null() {
                true => String::new(),
                false => {
                    let text: String = text_of(names).chars().take(60).collect();
                    format!("{} «{}»", call!(names, 3, => u32), text.escape_debug())
                }
            };
            println!("nombre {which}: {status:#x} {exists} {told}");
        }
    }
}

// --- GDI-like metrics, pairs and outlines ---

unsafe fn measures(factory: Object, folder: &str) {
    let path = wide(&format!("{folder}\\selawk.ttf"));
    unsafe {
        let file = make!(factory, 7, *const u16: path.as_ptr(), Object: ptr::null_mut());
        for how in 0..4u32 {
            let face = make!(factory, 9, u32: 1, u32: 1, *const Object: &file, u32: 0, u32: how);
            let numbers = [3, 5, 6, 7, 22, 26, 29, 30, 31, 32, 37, 38, 39, 50];
            let numbers = numbers.map(|which| call!(face, which, => u32) & 0xFFFF);
            println!("letra {how}: {numbers:?} {}", text_of(make!(face, 41)));
            let mut metrics = [0i16; 10];
            call!(face, 8, *mut i16: metrics.as_mut_ptr() => ());
            println!("  mide {metrics:?}");
            for size in [9.0f32, 14.0, 21.5] {
                let status = call!(face, 16, f32: size, f32: 1.0, Object: ptr::null_mut(),
                    *mut i16: metrics.as_mut_ptr() => i32);
                println!("  a {size}: {status:#x} {metrics:?}");
            }
            let characters: Vec<u32> = "AVl.gñ".chars().map(u32::from).collect();
            let mut glyphs = [0u16; 6];
            call!(face, 11, *const u32: characters.as_ptr(), u32: 6, *mut u16: glyphs.as_mut_ptr()
                => i32);
            let mut sizes = [[0i32; 7]; 6];
            call!(face, 10, *const u16: glyphs.as_ptr(), u32: 6, *mut [i32; 7]: sizes.as_mut_ptr(),
                i32: 0 => i32);
            println!("  letras {sizes:?}");
            for natural in [0, 1] {
                let status = call!(face, 17, f32: 13.0, f32: 1.0, Object: ptr::null_mut(),
                    i32: natural, *const u16: glyphs.as_ptr(), u32: 6,
                    *mut [i32; 7]: sizes.as_mut_ptr(), i32: 0 => i32);
                // Windows rounds halves one way or the other depending on the case.
                let sizes = sizes.map(|one| one.map(|size| (size as f32 / 10.0).round() as i32));
                println!("  en píxeles {natural}: {status:#x} {sizes:?}");
                let mut advances = [0i32; 6];
                let status = call!(face, 24, f32: 13.0, f32: 1.0, Object: ptr::null_mut(),
                    i32: natural, i32: 0, u32: 6, *const u16: glyphs.as_ptr(),
                    *mut i32: advances.as_mut_ptr() => i32);
                println!("  avanzan {status:#x} {advances:?}");
            }
            let mut advances = [0i32; 6];
            let status = call!(face, 25, u32: 6, *const u16: glyphs.as_ptr(),
                *mut i32: advances.as_mut_ptr() => i32);
            println!("  parejas {status:#x} {advances:?}");
            let mut upright = [0u16; 6];
            let status = call!(face, 28, u32: 6, *const u16: glyphs.as_ptr(),
                *mut u16: upright.as_mut_ptr() => i32);
            println!("  de arriba abajo {status:#x} {}", upright == glyphs);
            let mut formats = 9u32;
            for last in [100, u32::MAX] {
                let status = call!(face, 49, u16: glyphs[0], u32: 0, u32: last,
                    *mut u32: &mut formats => i32);
                println!("  imágenes hasta {last}: {status:#x} {formats}");
            }
            // An emboldened curve deviates a few hundredths from the Windows one.
            let all = [glyphs[2], glyphs[0], 31];
            let is_bold = how & 1 != 0;
            for glyph in all.into_iter().take(if is_bold { 1 } else { 3 }) {
                println!("  contorno de {glyph}:");
                outline(face, &[glyph], ptr::null(), 0);
            }
        }
        let path = wide(&format!("{folder}\\Cousine-Regular.ttf"));
        let other = make!(factory, 7, *const u16: path.as_ptr(), Object: ptr::null_mut());
        for how in [0u32, 1, 2] {
            let face = make!(factory, 9, u32: 1, u32: 1, *const Object: &other, u32: 0, u32: how);
            let (glyphs, mut sizes) = ([36u16, 57, 79], [[0i32; 7]; 3]);
            call!(face, 10, *const u16: glyphs.as_ptr(), u32: 3, *mut [i32; 7]: sizes.as_mut_ptr(),
                i32: 0 => i32);
            println!("de ancho fijo {how}: {sizes:?}");
            println!("  {} {}", call!(face, 26, => u32), call!(face, 22, => u32));
            let mut advances = [0i32; 3];
            let status = call!(face, 25, u32: 3, *const u16: glyphs.as_ptr(),
                *mut i32: advances.as_mut_ptr() => i32);
            println!("  parejas {status:#x} {advances:?}");
        }
        let face = make!(factory, 9, u32: 1, u32: 1, *const Object: &file, u32: 0, u32: 0);
        names(face);
        println!("contorno hacia la izquierda:");
        let wide_steps = [90.0f32, 80.0];
        outline(face, &[167, 31], wide_steps.as_ptr(), 1);
        let run_glyphs = [36u16, 57, 68];
        let run = |advances: *const f32, level: u32| GlyphRun {
            face,
            size: 20.0,
            count: 3,
            glyphs: run_glyphs.as_ptr(),
            advances,
            offsets: ptr::null(),
            is_sideways: 0,
            level,
        };
        let own = [5.0f32, 6.0, 7.0];
        for (advances, level) in [(ptr::null(), 0), (own.as_ptr(), 0), (own.as_ptr(), 1)] {
            let mut places = [[0f32; 2]; 3];
            let origin = u64::from(2.0f32.to_bits()) << 32 | u64::from(1.0f32.to_bits());
            let status = call!(factory, 41, *const GlyphRun: &run(advances, level), u64: origin,
                *mut [f32; 2]: places.as_mut_ptr() => i32);
            println!("sitios {level}: {status:#x} {places:.2?}");
        }
        let mut signature = [0u32; 6];
        let interop = make!(factory, 17);
        let interop = ask(interop, 0x4556BE70_3ABD_4F70_90BE_421780A6F515).expect("sin GDI");
        let status = call!(interop, 9, Object: face, *mut u32: signature.as_mut_ptr() => i32);
        println!("firma {status:#x} {signature:x?}");
        for data in [*b"wOFF", *b"wOF2", *b"OTTO", [0, 1, 0, 0]] {
            let data = [&data[..], &[0; 60]].concat();
            let kind = call!(factory, 46, *const u8: data.as_ptr(), u32: 64 => u32);
            println!("envoltorio {kind}");
        }
        let queue = make!(factory, 39);
        let empty = call!(queue, 5, => i32);
        println!("descargas {empty} {}", call!(queue, 8, => u64));
        for values in [
            [2.2f32, 0.5, 0.5],
            [0.0, 0.5, 0.5],
            [2.2, -1.0, 0.5],
            [2.2, 0.5, 2.0],
        ] {
            let [gamma, contrast, color] = values;
            let mut made: Object = ptr::null_mut();
            let status = call!(factory, 32, f32: gamma, f32: contrast, f32: 0.75, f32: color,
                u32: 2, u32: 5, u32: 1, *mut Object: &mut made => i32);
            println!("ajustes {values:?}: {status:#x}");
            if made.is_null() {
                continue;
            }
            let real = [3, 4, 5, 8].map(|which| call!(made, which, => f32));
            let whole = [6, 7, 9, 10].map(|which| call!(made, which, => u32));
            println!("  {real:?} {whole:?}");
        }
    }
}

struct Ten([*const (); 10]);
// SAFETY: they are addresses of functions.
unsafe impl Sync for Ten {}

static PEN: Ten = Ten([
    same as *const (),
    counted as *const (),
    counted as *const (),
    number as *const (),
    number as *const (),
    begin as *const (),
    points::<1> as *const (),
    points::<3> as *const (),
    number as *const (),
    counted as *const (),
]);

extern "system" fn number(_: Object, _: u32) {}

unsafe extern "system" fn begin(_: Object, point: u64, _: u32) {
    let [x, y] = [point as u32, (point >> 32) as u32].map(f32::from_bits);
    println!("    desde {x:.1} {:.1}", y + 0.0);
}

unsafe extern "system" fn points<const N: usize>(_: Object, points: *const [f32; 2], count: u32) {
    let points = unsafe { std::slice::from_raw_parts(points, count as usize * N) };
    let points = points
        .iter()
        .flat_map(|point| point.map(|value| format!("{:.1}", value + 0.0)));
    println!("    hasta {}", points.collect::<Vec<_>>().join(" "));
}

unsafe fn outline(face: Object, glyphs: &[u16], advances: *const f32, is_backwards: i32) {
    let table = &raw const PEN.0;
    let sink: Object = (&raw const table).cast_mut().cast();
    unsafe {
        let status = call!(face, 14, f32: 100.0, *const u16: glyphs.as_ptr(), *const f32: advances,
            Object: ptr::null_mut(), u32: glyphs.len() as u32, i32: 0, i32: is_backwards,
            Object: sink => i32);
        assert!(status >= 0, "GetGlyphRunOutline: {status:#x}");
    }
}

/// That of a whole run, as Direct2D would give it.
pub unsafe fn run_outline(run: &GlyphRun) {
    let table = &raw const PEN.0;
    let sink: Object = (&raw const table).cast_mut().cast();
    unsafe {
        let status = call!(run.face, 14, f32: run.size, *const u16: run.glyphs,
            *const f32: run.advances, *const [f32; 2]: run.offsets, u32: run.count,
            i32: run.is_sideways, i32: (run.level % 2) as i32, Object: sink => i32);
        println!("  contorno {status:#x}");
    }
}

// --- Paso a GDI ---

/// `LOGFONTW`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Logical {
    numbers: [i32; 5],
    flags: [u8; 8],
    name: [u16; 32],
}

impl Logical {
    fn new(name: &str, weight: i32, is_italic: bool) -> Self {
        let mut own = [0; 32];
        own.iter_mut()
            .zip(name.encode_utf16())
            .for_each(|(to, unit)| *to = unit);
        Self {
            numbers: [-20, 0, 0, 0, weight],
            flags: [is_italic as u8, 0, 0, 1, 0, 0, 0, 0],
            name: own,
        }
    }

    fn told(&self) -> String {
        let name = String::from_utf16_lossy(&self.name);
        let name = name.split('\0').next().unwrap_or_default().to_string();
        format!("{:?} {:?} {name}", self.numbers, self.flags)
    }
}

unsafe fn gdi(factory: Object, collection: Object, face: Object) {
    unsafe {
        let interop = make!(factory, 17);
        let interop = ask(interop, 0x4556BE70_3ABD_4F70_90BE_421780A6F515).expect("sin GDI");
        for (name, weight, is_italic) in [
            ("Selawik", 400, false),
            ("selawik", 700, true),
            ("Cousine", 0, false),
            ("Cousine", 900, false),
            ("Selawik Bold", 400, false),
            ("No hay", 400, false),
        ] {
            let logical = Logical::new(name, weight, is_italic);
            let mut font: Object = ptr::null_mut();
            let status = call!(interop, 8, *const Logical: &logical, Object: collection,
                *mut Object: &mut font => i32);
            println!("de GDI {name} {weight} {is_italic}: {status:#x}");
            if font.is_null() {
                continue;
            }
            let numbers = [4, 6, 10].map(|which| call!(font, which, => u32));
            println!("  {} {numbers:?}", text_of(make!(font, 8)));
            let mut logical = Logical::new("", 9, false);
            let mut is_system = 9i32;
            let status = call!(interop, 4, Object: font, *mut Logical: &mut logical,
                *mut i32: &mut is_system => i32);
            println!("  a GDI: {status:#x} {is_system} {}", logical.told());
        }
        let mut logical = Logical::new("", 9, false);
        let status = call!(interop, 5, Object: face, *mut Logical: &mut logical => i32);
        println!("letra a GDI: {status:#x} {}", logical.told());

        let target = make!(interop, 7, Object: ptr::null_mut(), u32: 60, u32: 30);
        let ratio = call!(target, 5, => f32);
        let mut size = [0i32; 2];
        call!(target, 9, *mut [i32; 2]: &mut size => i32);
        println!(
            "lienzo {ratio} {size:?} {}",
            !call!(target, 4, => Object).is_null()
        );
        let parameters = make!(factory, 10);
        let run = GlyphRun {
            face,
            size: 20.0,
            count: 2,
            glyphs: [153u16, 153].as_ptr(),
            advances: ptr::null(),
            offsets: ptr::null(),
            is_sideways: 0,
            level: 0,
        };
        for x in [10.0f32, -4.0, 100.0] {
            let mut area = [9i32; 4];
            let status = call!(target, 3, f32: x, f32: 20.0, u32: 0, *const GlyphRun: &run,
                Object: parameters, u32: 0x0000FF, *mut [i32; 4]: &mut area => i32);
            println!("pintar en {x}: {status:#x} {area:?}");
        }
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn GetPixel(context: Object, x: i32, y: i32) -> u32;
        }
        let context = call!(target, 4, => Object);
        println!(
            "  dentro {:x}, fuera {:x}",
            GetPixel(context, 12, 15),
            GetPixel(context, 40, 5)
        );
        let status = call!(target, 10, u32: 8, u32: 6 => i32);
        call!(target, 9, *mut [i32; 2]: &mut size => i32);
        println!("cambiar de tamaño {status:#x} {size:?}");
    }
}

/// An uncompressed WOFF, made with the tables of a font.
unsafe fn unpack(factory: Object, folder: &str) {
    let font = fs::read(format!("{folder}\\selawk.ttf")).expect("falta la fuente");
    let word = |at: usize| u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
    let count = u16::from_be_bytes([font[4], font[5]]) as usize;
    let (mut entries, mut bodies) = (Vec::new(), Vec::new());
    for number in 0..count {
        let entry = 12 + number * 16;
        let [sum, start, length] = [4, 8, 12].map(|at| word(entry + at));
        entries.extend(&font[entry..entry + 4]);
        let place = 44 + count * 20 + bodies.len();
        for value in [place as u32, length, length, sum] {
            entries.extend(value.to_be_bytes());
        }
        bodies.extend(&font[start as usize..(start + length) as usize]);
        bodies.resize(bodies.len().next_multiple_of(4), 0);
    }
    let mut packed = b"wOFF".to_vec();
    packed.extend(&font[..4]);
    packed.extend(((44 + entries.len() + bodies.len()) as u32).to_be_bytes());
    packed.extend((count as u16).to_be_bytes());
    packed.extend([0; 2]);
    packed.extend((font.len() as u32).to_be_bytes());
    packed.extend([0; 24]);
    packed.extend(entries);
    packed.extend(bodies);
    unsafe {
        for (kind, length) in [
            (1u32, packed.len()),
            (1, 50),
            (2, packed.len()),
            (0, packed.len()),
        ] {
            let mut stream: Object = ptr::null_mut();
            let status = call!(factory, 47, u32: kind, *const u8: packed.as_ptr(),
                u32: length as u32, *mut Object: &mut stream => i32);
            let mut size = 0u64;
            if !stream.is_null() {
                call!(stream, 5, *mut u64: &mut size => i32);
            }
            println!(
                "desenvolver {kind} {}: {status:#x} {}",
                length == packed.len(),
                size > 0
            );
            if size == 0 {
                continue;
            }
            let (mut start, mut context) = (ptr::null::<u8>(), ptr::null_mut());
            let status = call!(stream, 3, *mut *const u8: &mut start, u64: 0, u64: size,
                *mut Object: &mut context => i32);
            let plain = std::slice::from_raw_parts(start, size as usize);
            println!(
                "  {status:#x} {} {}",
                plain[..4] == font[..4],
                size as usize == font.len()
            );
        }
    }
}

// --- Conjuntos ---

/// `DWRITE_FONT_PROPERTY`.
#[repr(C)]
struct Property {
    which: u32,
    value: *const u16,
    locale: *const u16,
}

unsafe fn sets(collection: Object) {
    unsafe {
        let set = make!(collection, 7);
        let count = call!(set, 3, => u32);
        println!("conjunto de {count}");
        let reference = make!(set, 4, u32: 1);
        let (mut at, mut exists) = (9u32, 9i32);
        let status = call!(set, 5, Object: reference, *mut u32: &mut at, *mut i32: &mut exists
            => i32);
        println!("  referencia {status:#x} {at} {exists}");
        let face = make!(reference, 3);
        let status = call!(set, 6, Object: face, *mut u32: &mut at, *mut i32: &mut exists => i32);
        println!("  letra {status:#x} {at} {exists}");
        for which in 0..15u32 {
            let mut list: Object = ptr::null_mut();
            let status = call!(set, 7, u32: which, *mut Object: &mut list => i32);
            let mut values = Vec::new();
            if !list.is_null() {
                for at in 0..call!(list, 3, => u32) {
                    values.push(string(list, 6, at) + "/" + &string(list, 4, at));
                }
            }
            values.sort();
            let (mut names, mut exists) = (ptr::null_mut(), 9i32);
            let one = call!(set, 9, u32: 0, u32: which, *mut i32: &mut exists,
                *mut Object: &mut names => i32);
            let first = if names.is_null() {
                String::new()
            } else {
                text_of(names)
            };
            println!("  valores {which}: {status:#x} {values:?}, {one:#x} {exists} {first}");
        }
        for (which, value, locale) in [
            (1, "Selawik", None),
            (1, "selawik", Some("en-us")),
            (1, "Selawik", Some("es-es")),
            (10, "700", None),
            (10, "700", Some("")),
            (12, "2", None),
            (4, "Nada", None),
        ] {
            let value_units = wide(value);
            let locale_units = locale.map(wide);
            let property = Property {
                which,
                value: value_units.as_ptr(),
                locale: locale_units
                    .as_ref()
                    .map_or(ptr::null(), |name| name.as_ptr()),
            };
            let mut found = 9u32;
            let status = call!(set, 10, *const Property: &property, *mut u32: &mut found => i32);
            let matching = make!(set, 12, *const Property: &property, u32: 1);
            let count = call!(matching, 3, => u32);
            println!("  con {which} {value} {locale:?}: {status:#x} {found}, {count}");
        }
        for (weight, style) in [
            (400u32, 0u32),
            (700, 2),
            (900, 0),
            (300, 1),
            (500, 0),
            (550, 0),
            (600, 0),
            (650, 0),
        ] {
            let name = wide("Selawik");
            let found = make!(set, 11, *const u16: name.as_ptr(), u32: weight, u32: 5, u32: style);
            let count = call!(found, 3, => u32);
            let all: Vec<String> = (0..count)
                .map(|at| {
                    let face = make!(make!(found, 4, u32: at), 3);
                    text_of(make!(face, 41))
                })
                .collect();
            println!("  parecidas a {weight} {style}: {all:?}");
        }
    }
}

unsafe fn string(list: Object, which: usize, at: u32) -> String {
    let mut length = 0u32;
    unsafe {
        call!(list, which, u32: at, *mut u32: &mut length => i32);
        let mut text = vec![0u16; length as usize + 1];
        call!(list, which + 1, u32: at, *mut u16: text.as_mut_ptr(), u32: length + 1 => i32);
        String::from_utf16_lossy(&text[..length as usize])
    }
}

/// Which letter corresponds to each character.
unsafe fn fallback(factory: Object, collection: Object) {
    unsafe {
        let builder = make!(factory, 27);
        let (selawik, cousine) = (wide("Selawik"), wide("Cousine"));
        for (ranges, family, scale) in [
            (&[[0x41u32, 0x5A]][..], &cousine, 1.25f32),
            (&[[0x61, 0x7A], [0x20, 0x20]][..], &selawik, 1.0),
        ] {
            let status = call!(builder, 3, *const [u32; 2]: ranges.as_ptr(),
                u32: ranges.len() as u32, *const *const u16: &family.as_ptr(), u32: 1,
                Object: collection, *const u16: ptr::null(), *const u16: ptr::null(), f32: scale
                => i32);
            println!("reserva: {status:#x}");
        }
        let fallback = make!(builder, 5);
        for (text, base) in [
            ("AB cd", None),
            ("ab CD", Some("Selawik")),
            ("ñab", Some("Cousine")),
            ("a☃☃ b", Some("Selawik")),
            ("ñ☃ Z", None),
            ("aжb", Some("Selawik")),
        ] {
            println!("repartir «{text}» desde {base:?}");
            let source = Text::new(text, "es-ES", false, ptr::null_mut());
            let object: Object = (&raw const *source.source).cast_mut().cast();
            let length = source.source.text.len() as u32;
            let name = base.map(wide);
            let name = name.as_ref().map_or(ptr::null(), |name| name.as_ptr());
            let mut at = 0;
            while at < length {
                let (mut mapped, mut font, mut scale) = (0u32, ptr::null_mut(), 0f32);
                let status = call!(fallback, 3, Object: object, u32: at, u32: length - at,
                    Object: collection, *const u16: name, u32: 400, u32: 0, u32: 5,
                    *mut u32: &mut mapped, *mut Object: &mut font, *mut f32: &mut scale => i32);
                let family = match font.is_null() {
                    true => "ninguna".to_string(),
                    false => text_of(make!(make!(font, 3), 6)),
                };
                println!("  {at} {mapped}: {status:#x} {family} {scale}");
                if mapped == 0 {
                    break;
                }
                at += mapped;
            }
        }
    }
}

pub unsafe fn run(factory: Object, folder: &str) {
    unsafe {
        let own = files(factory, folder);
        let collection = collection(factory, folder);
        let regular = face(collection, "Selawik", 400, 0);
        let analyzer = make!(factory, 21);
        let analyzer = ask(analyzer, 0x553A9FF3_5693_4DF7_B52B_74806F7F2EB9).expect("sin 2");
        analyze(analyzer);
        numbers(factory, analyzer, regular);
        shape(analyzer, regular);
        shape(analyzer, face(collection, "Cousine", 400, 0));
        baselines(analyzer, regular);
        baselines(analyzer, face(collection, "Cousine", 400, 0));
        more(analyzer, regular);
        gdi(factory, collection, regular);
        unpack(factory, folder);
        measures(factory, folder);
        sets(collection);
        fallback(factory, collection);
        call!(own, 2, => u32);
        for (which, loader) in [(14, &OWN), (6, &LISTS)] {
            let status = call!(factory, which, Object: super::analyze::own(loader) => i32);
            let again = call!(factory, which, Object: super::analyze::own(loader) => i32);
            println!("quitar {which}: {status:#x}, otra vez {again:#x}");
        }
    }
}
