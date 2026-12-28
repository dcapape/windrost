//! A text in a box: where it breaks, how it is aligned, what is trimmed, the lines that underline
//! it, the objects it has inside and what is under each point. With the same fonts, Windows gives
//! the same.

use super::*;

/// Each function of `IDWriteTextLayout3`, by its number.
mod at {
    pub const ALIGN: usize = 3;
    pub const PARAGRAPH: usize = 4;
    pub const WRAP: usize = 5;
    pub const READING: usize = 6;
    pub const TRIMMING: usize = 9;
    pub const SPACING: usize = 10;
    pub const FAMILY: usize = 31;
    pub const WEIGHT: usize = 32;
    pub const SIZE: usize = 35;
    pub const UNDERLINE: usize = 36;
    pub const STRIKE: usize = 37;
    pub const EFFECT: usize = 38;
    pub const INLINE: usize = 39;
    pub const LOCALE: usize = 41;
    pub const LINES: usize = 59;
    pub const METRICS: usize = 60;
    pub const OVERHANG: usize = 61;
    pub const CLUSTERS: usize = 62;
    pub const LEAST: usize = 63;
    pub const POINT: usize = 64;
    pub const RANGE: usize = 66;
    pub const KERNING: usize = 67;
    pub const CHARACTERS: usize = 69;
}

pub unsafe fn format(factory: Object, collection: Object, family: &str, size: f32) -> Object {
    let (name, locale) = (wide(family), wide("es-ES"));
    unsafe {
        make!(factory, 15, *const u16: name.as_ptr(), Object: collection, u32: 400, u32: 0,
            u32: 5, f32: size, *const u16: locale.as_ptr())
    }
}

pub struct Laid {
    pub layout: Object,
    pub length: u32,
}

impl Laid {
    pub unsafe fn new(factory: Object, format: Object, text: &str, room: [f32; 2]) -> Self {
        let units: Vec<u16> = text.encode_utf16().collect();
        let length = units.len() as u32;
        println!("«{}» en {room:?}", text.escape_debug());
        let layout = unsafe {
            make!(factory, 18, *const u16: units.as_ptr(), u32: length, Object: format,
                f32: room[0], f32: room[1])
        };
        Self { layout, length }
    }

    /// The ones that change a number of the whole text.
    pub unsafe fn set(&self, which: usize, value: u32) {
        let status = unsafe { call!(self.layout, which, u32: value => i32) };
        println!("  cambio {which} a {value}: {status:#x}");
    }

    pub unsafe fn lines(&self) {
        unsafe {
            let (mut lines, mut count) = ([[0u32; 6]; 16], 0u32);
            let status = call!(self.layout, at::LINES, *mut [u32; 6]: lines.as_mut_ptr(),
                u32: 16, *mut u32: &mut count => i32);
            for [length, trailing, newline, height, baseline, trimmed] in &lines[..count as usize] {
                println!(
                    "  línea {length} {trailing} {newline} {trimmed}: {:.2} {:.2}",
                    f32::from_bits(*height),
                    f32::from_bits(*baseline)
                );
            }
            let mut metrics = [0f32; 9];
            call!(self.layout, at::METRICS, *mut f32: metrics.as_mut_ptr() => i32);
            // On Windows some zeros have a minus sign.
            let metrics = metrics.map(|value| value + 0.0);
            let [levels, lines] = [metrics[7], metrics[8]].map(f32::to_bits);
            println!("  {status:#x} ocupa {:.2?} {levels} {lines}", &metrics[..7]);
        }
    }

    pub unsafe fn draw(&self, x: f32, y: f32) {
        unsafe { self.draw_with(&RENDERER.0, x, y) };
    }

    pub unsafe fn draw_with<const N: usize>(&self, table: &[*const (); N], x: f32, y: f32) {
        let renderer = Renderer {
            table: ptr::from_ref(table).cast(),
        };
        assert!(!renderer.table.is_null());
        let target = (&raw const renderer).cast_mut().cast();
        let status = unsafe {
            call!(self.layout, 58, Object: ptr::null_mut(), Object: target, f32: x, f32: y => i32)
        };
        println!("  dibujar: {status:#x}");
    }

    unsafe fn show(&self) {
        unsafe {
            self.lines();
            self.draw(10.0, 20.0);
        }
    }

    pub unsafe fn clusters(&self) {
        #[repr(C)]
        #[derive(Clone, Copy)]
        struct Cluster(f32, u16, u16);
        unsafe {
            let (mut all, mut count) = ([Cluster(0.0, 0, 0); 64], 0u32);
            let status = call!(self.layout, at::CLUSTERS, *mut Cluster: all.as_mut_ptr(),
                u32: 64, *mut u32: &mut count => i32);
            let all = all[..count as usize].iter();
            let all: Vec<String> = all
                .map(|Cluster(width, length, flags)| {
                    let names = ['p', 'e', 'l', 'g', 'd'].into_iter().enumerate();
                    let flags: String = names
                        .filter(|(bit, _)| flags >> bit & 1 != 0)
                        .map(|(_, name)| name)
                        .collect();
                    format!("{length}{flags}:{width:.2}")
                })
                .collect();
            println!("  grupos {status:#x}: {}", all.join(" "));
        }
    }

    /// The whole width and height, at intervals.
    pub unsafe fn points(&self, points: &[[f32; 2]]) {
        for &[x, y] in points {
            let (mut after, mut inside, mut hit) = (0i32, 0i32, Hit::default());
            unsafe {
                let status = call!(self.layout, at::POINT, f32: x, f32: y, *mut i32: &mut after,
                    *mut i32: &mut inside, *mut Hit: &mut hit => i32);
                println!(
                    "  punto {x} {y}: {status:#x} {after} {inside} {}",
                    told(&hit)
                );
            }
        }
    }

    pub unsafe fn range(&self, start: u32, length: u32) {
        let (mut all, mut count) = ([(); 12].map(|()| Hit::default()), 0u32);
        unsafe {
            let status = call!(self.layout, at::RANGE, u32: start, u32: length, f32: 100.0,
                f32: 200.0, *mut Hit: all.as_mut_ptr(), u32: 12, *mut u32: &mut count => i32);
            println!("  trozo {start} {length}: {status:#x}");
        }
        for hit in &all[..count as usize] {
            println!("    {}", told(hit));
        }
    }

    pub unsafe fn positions(&self) {
        for at in 0..=self.length {
            let (mut x, mut y, mut hit) = (0.0f32, 0.0f32, Hit::default());
            let (mut x2, mut y2) = (0.0f32, 0.0f32);
            unsafe {
                call!(self.layout, 65, u32: at, i32: 1, *mut f32: &mut x2, *mut f32: &mut y2,
                    *mut Hit: &mut hit => i32);
                call!(self.layout, 65, u32: at, i32: 0, *mut f32: &mut x, *mut f32: &mut y,
                    *mut Hit: &mut hit => i32);
            }
            println!("  sitio {at}: {x:.2} {x2:.2} {y:.2}, {}", told(&hit));
        }
    }

    pub unsafe fn measures(&self) {
        let (mut ink, mut least) = ([0f32; 4], 0f32);
        unsafe {
            let one = call!(self.layout, at::OVERHANG, *mut [f32; 4]: &mut ink => i32);
            let two = call!(self.layout, at::LEAST, *mut f32: &mut least => i32);
            let ink = ink.map(|side| side + 0.0);
            println!("  tinta {one:#x} {ink:.1?}, ancho mínimo {two:#x} {least:.2}");
        }
    }
}

fn told(hit: &Hit) -> String {
    format!(
        "{} {} [{:.2} {:.2} {:.2} {:.2}] {} {} {}",
        hit.start,
        hit.length,
        hit.left,
        hit.top,
        hit.width,
        hit.height,
        hit.level,
        hit.is_text,
        hit.is_trimmed
    )
}

const LONG: &str = "El veloz murciélago hindú comía feliz cardillo y supercalifragilístico-kiwi.";

fn part(start: u32, length: u32) -> Range {
    Range { start, length }
}

pub unsafe fn run(factory: Object, collection: Object) {
    unsafe {
        let format = format(factory, collection, "Selawik", 14.0);
        wrapping(factory, collection, format);
        alignment(factory, format);
        spacing(factory, format);
        trimming(factory, format);
        decorated(factory, format);
        inside(factory, format);
        getters(factory, format);
        separated(factory, format);
        both_ways(factory, collection);
        found(factory, format);
    }
}

unsafe fn wrapping(factory: Object, collection: Object, format: Object) {
    for mode in 0..5 {
        for room in [120.0, 60.0] {
            unsafe {
                let text = Laid::new(factory, format, LONG, [room, 300.0]);
                text.set(at::WRAP, mode);
                text.lines();
                text.measures();
            }
        }
    }
    for text in [
        "uno  dos   tres    \ncuatro cinco",
        "a\u{AD}bc d\te f/g-h",
        "   uno",
        "",
        "uno\n",
        "uno  ",
        "uno\r\n\r\n dos",
    ] {
        unsafe {
            let text = Laid::new(factory, format, text, [30.0, 300.0]);
            text.show();
            text.clusters();
            text.measures();
        }
    }
    unsafe {
        let format = self::format(factory, collection, "Cousine", 14.0);
        for text in ["a\u{A0}b\u{A0}\u{A0} c\u{A0}\u{A0}", "ab  cd\t\t e"] {
            let text = Laid::new(factory, format, text, [45.0, 300.0]);
            text.show();
            text.clusters();
            text.measures();
        }
    }
}

unsafe fn alignment(factory: Object, format: Object) {
    for (align, paragraph, reading) in [
        (1, 0, 0),
        (2, 1, 0),
        (3, 2, 0),
        (0, 2, 1),
        (1, 1, 1),
        (2, 0, 1),
        (3, 0, 1),
    ] {
        unsafe {
            let text = Laid::new(
                factory,
                format,
                "uno dos tres  \ncuatro cinco",
                [60.0, 200.0],
            );
            text.set(at::ALIGN, align);
            text.set(at::PARAGRAPH, paragraph);
            text.set(at::READING, reading);
            text.show();
            text.clusters();
        }
    }
}

unsafe fn spacing(factory: Object, format: Object) {
    for (method, line, baseline) in [(1, 30.0, 20.0), (2, 1.5, 1.2), (2, 0.5, 1.0)] {
        unsafe {
            let text = Laid::new(factory, format, "uno dos\ntres", [500.0, 200.0]);
            let status = call!(text.layout, at::SPACING, u32: method, f32: line, f32: baseline
                => i32);
            println!("  líneas {method} {line} {baseline}: {status:#x}");
            text.show();
            text.range(1, 9);
            text.positions();
            text.points(&[[5.0, 2.0], [5.0, 28.0]]);
            text.measures();
        }
    }
    unsafe {
        let text = Laid::new(factory, format, "uno dos", [500.0, 200.0]);
        println!(
            "  mal: {:#x} {:#x} {:#x}",
            call!(text.layout, at::SPACING, u32: 1, f32: -1.0, f32: 5.0 => i32),
            call!(text.layout, at::ALIGN, u32: 9 => i32),
            call!(text.layout, 28, f32: -1.0 => i32)
        );
    }
}

unsafe fn trimming(factory: Object, format: Object) {
    unsafe {
        let sign = make!(factory, 20, Object: format);
        let mut measures = [0f32; 4];
        call!(sign, 4, *mut [f32; 4]: &mut measures => i32);
        let (mut ink, mut breaks) = ([0f32; 4], [9u32; 2]);
        call!(sign, 5, *mut [f32; 4]: &mut ink => i32);
        let [before, after] = &mut breaks;
        call!(sign, 6, *mut u32: before, *mut u32: after => i32);
        println!(
            "puntos: {:.2?} {} {ink:.1?} {breaks:?}",
            &measures[..3],
            measures[3].to_bits()
        );
        for (granularity, wrap, room, with_sign, text) in [
            (1, 1, [100.0, 50.0], true, LONG),
            (2, 1, [100.0, 50.0], true, LONG),
            (1, 1, [100.0, 50.0], false, LONG),
            (1, 0, [100.0, 40.0], true, LONG),
            (
                2,
                0,
                [100.0, 40.0],
                true,
                "uno dos supercalifragilístico tres",
            ),
            (1, 1, [5.0, 50.0], true, LONG),
            (1, 1, [100.0, 50.0], true, "corto"),
        ] {
            let text = Laid::new(factory, format, text, room);
            text.set(at::WRAP, wrap);
            let sign = if with_sign { sign } else { ptr::null_mut() };
            let options = [granularity, 0u32, 0];
            let status = call!(text.layout, at::TRIMMING, *const [u32; 3]: &options,
                Object: sign => i32);
            println!("  recorte {granularity} {with_sign}: {status:#x}");
            text.show();
            text.measures();
            text.range(0, text.length);
            text.points(&[[95.0, 5.0], [500.0, 5.0]]);
        }
        let path = r"C:\uno\dos\tres\cuatro\cinco.txt";
        for count in [1, 2] {
            let text = Laid::new(factory, format, path, [130.0, 50.0]);
            text.set(at::WRAP, 1);
            let options = [1, '\\' as u32, count];
            call!(text.layout, at::TRIMMING, *const [u32; 3]: &options, Object: sign => i32);
            text.show();
        }
        release(sign);
    }
}

unsafe fn decorated(factory: Object, format: Object) {
    unsafe {
        let text = Laid::new(factory, format, "uno dos tres cuatro", [80.0, 200.0]);
        call!(text.layout, at::UNDERLINE, i32: 1, Range: part(2, 9) => i32);
        call!(text.layout, at::STRIKE, i32: 1, Range: part(4, 12) => i32);
        call!(text.layout, at::SIZE, f32: 20.0, Range: part(5, 2) => i32);
        // Any object will do: it is only given back to whoever paints.
        call!(text.layout, at::EFFECT, Object: format, Range: part(8, 4) => i32);
        text.show();
        text.positions();
        text.range(1, 15);
        text.points(&[[30.0, 1.0], [50.0, 1.0], [50.0, 26.0]]);
        let text = Laid::new(factory, format, "uno dos  ", [800.0, 200.0]);
        call!(text.layout, at::UNDERLINE, i32: 1, Range: part(0, 100) => i32);
        text.draw(0.0, 0.0);
    }
}

// --- An object inside the text ---

struct Inline(*const [*const (); 7]);

unsafe extern "system" fn itself(this: Object, _: *const c_void, target: *mut Object) -> i32 {
    unsafe { *target = this };
    0
}

unsafe extern "system" fn draw_it(
    _: Object,
    _: Object,
    _renderer: Object,
    x: f32,
    y: f32,
    is_sideways: i32,
    is_backwards: i32,
    effect: Object,
) -> i32 {
    let has_effect = !effect.is_null();
    println!("  objeto en {x:.2} {y:.2} {is_sideways} {is_backwards} {has_effect}");
    0
}

unsafe extern "system" fn its_size(_: Object, target: *mut [f32; 4]) -> i32 {
    unsafe { *target = [30.0, 40.0, 32.0, 0.0] };
    0
}

unsafe extern "system" fn its_ink(_: Object, target: *mut [f32; 4]) -> i32 {
    unsafe { *target = [1.0, 2.0, 3.0, 4.0] };
    0
}

unsafe extern "system" fn its_breaks(_: Object, before: *mut u32, after: *mut u32) -> i32 {
    unsafe { (*before, *after) = (0, 0) };
    0
}

unsafe fn inside(factory: Object, format: Object) {
    let table = [
        itself as *const (),
        counted as *const (),
        counted as *const (),
        draw_it as *const (),
        its_size as *const (),
        its_ink as *const (),
        its_breaks as *const (),
    ];
    let object = Inline(&table);
    assert!(!object.0.is_null());
    let object: Object = (&raw const object).cast_mut().cast();
    unsafe {
        for room in [500.0, 50.0] {
            let text = Laid::new(factory, format, "uno XY dos", [room, 200.0]);
            let status = call!(text.layout, at::INLINE, Object: object, Range: part(4, 2) => i32);
            println!("  objeto: {status:#x}");
            text.show();
            text.clusters();
            text.positions();
            text.range(0, 10);
            text.range(5, 1);
            text.points(&[[10.0, 1.0], [30.0, 5.0], [55.0, 5.0], [10.0, 40.0]]);
            text.measures();
        }
    }
}

/// A text with an object in place of those two characters.
pub unsafe fn with_object(
    factory: Object,
    format: Object,
    text: &str,
    start: u32,
    show: impl Fn(&Laid),
) {
    let table = [
        itself as *const (),
        counted as *const (),
        counted as *const (),
        draw_it as *const (),
        its_size as *const (),
        its_ink as *const (),
        its_breaks as *const (),
    ];
    let object = Inline(&table);
    assert!(!object.0.is_null());
    let object: Object = (&raw const object).cast_mut().cast();
    unsafe {
        let laid = Laid::new(factory, format, text, [200.0, 80.0]);
        call!(laid.layout, at::INLINE, Object: object, Range: part(start, 2) => i32);
        show(&laid);
    }
}

unsafe fn getters(factory: Object, format: Object) {
    unsafe {
        let text = Laid::new(factory, format, "uno dos tres", [500.0, 200.0]);
        let layout = text.layout;
        call!(layout, at::WEIGHT, u32: 700, Range: part(4, 3) => i32);
        call!(layout, at::SIZE, f32: 20.0, Range: part(6, 3) => i32);
        call!(layout, at::UNDERLINE, i32: 1, Range: part(0, 4) => i32);
        let (family, locale) = (wide("Cousine"), wide("en-GB"));
        call!(layout, at::FAMILY, *const u16: family.as_ptr(), Range: part(2, 4) => i32);
        call!(layout, at::LOCALE, *const u16: locale.as_ptr(), Range: part(8, 90) => i32);
        for at in [0, 3, 5, 8, 11, 12, 50] {
            print!("  en {at}:");
            // Family, weight, style, width, size, underline, strikethrough and language.
            for which in [45, 47, 48, 49, 50, 51, 52, 56] {
                let (mut value, mut range) = (0u32, part(0, 0));
                let status = call!(layout, which, u32: at, *mut u32: &mut value,
                    *mut Range: &mut range => i32);
                let Range { start, length } = range;
                let value = if which == 50 {
                    f32::from_bits(value) as u32
                } else {
                    value
                };
                print!(" {status:x}/{value} {start}+{length}");
            }
            println!();
        }
        let (mut name, mut range) = ([0u16; 20], part(0, 0));
        let status = call!(layout, 46, u32: 3, *mut u16: name.as_mut_ptr(), u32: 20,
            *mut Range: &mut range => i32);
        println!("  familia: {status:#x} {}", until_null(&name));
        let status = call!(layout, 57, u32: 9, *mut u16: name.as_mut_ptr(), u32: 20,
            *mut Range: &mut range => i32);
        println!("  idioma: {status:#x} {}", until_null(&name));
        let status = call!(layout, 46, u32: 3, *mut u16: name.as_mut_ptr(), u32: 3,
            *mut Range: &mut range => i32);
        println!("  no cabe: {status:#x}");
        let (mut effect, mut range): (Object, _) = (ptr::null_mut(), part(0, 0));
        let status = call!(layout, 53, u32: 3, *mut Object: &mut effect,
            *mut Range: &mut range => i32);
        println!(
            "  efecto: {status:#x} {} {}",
            effect.is_null(),
            range.length
        );
        println!(
            "  caja: {} {}",
            call!(layout, 42, => f32),
            call!(layout, 43, => f32)
        );
    }
}

unsafe fn separated(factory: Object, format: Object) {
    unsafe {
        let text = Laid::new(factory, format, "AVATAR AVATAR", [500.0, 200.0]);
        let mut more: Object = ptr::null_mut();
        let id: [u32; 4] = [0x9064D822, 0x465C80A7, 0x65DF86A9, 0xEB8F8BF7];
        let status = call!(text.layout, 0, *const [u32; 4]: &id, *mut Object: &mut more => i32);
        println!("  la siguiente interfaz: {status:#x}");
        let status = call!(more, at::KERNING, i32: 0, Range: part(0, 6) => i32);
        println!("  sin acercar: {status:#x}");
        text.show();
        let status = call!(more, at::CHARACTERS, f32: 1.0, f32: 3.0, f32: 0.0,
            Range: part(7, 3) => i32);
        println!("  separadas: {status:#x}");
        text.show();
        text.clusters();
        let status = call!(more, at::CHARACTERS, f32: 0.0, f32: 0.0, f32: 25.0,
            Range: part(0, 3) => i32);
        println!("  anchas: {status:#x}");
        text.draw(0.0, 0.0);
        text.clusters();
    }
}

/// Hebrew, which goes from right to left, mixed with the rest.
unsafe fn both_ways(factory: Object, collection: Object) {
    unsafe {
        let format = format(factory, collection, "Cousine", 14.0);
        const MIXED: &str = "abc אבג 123 def";
        const ALL: &str = "שלום עולם, 25% טוב";
        for (reading, room, text) in [
            (0, 500.0, MIXED),
            (1, 500.0, MIXED),
            (0, 60.0, MIXED),
            (1, 60.0, MIXED),
            (1, 500.0, ALL),
            (1, 80.0, ALL),
            (0, 500.0, "a (אב) b"),
        ] {
            let text = Laid::new(factory, format, text, [room, 200.0]);
            text.set(at::READING, reading);
            call!(text.layout, at::UNDERLINE, i32: 1, Range: part(1, 4) => i32);
            text.show();
            text.clusters();
            text.positions();
            text.range(2, 7);
            text.points(&[
                [-5.0, 5.0],
                [20.0, 5.0],
                [38.0, 5.0],
                [450.0, 5.0],
                [30.0, 25.0],
            ]);
        }
    }
}

unsafe fn found(factory: Object, format: Object) {
    unsafe {
        let text = Laid::new(factory, format, "uno dos  \ntres\t.", [60.0, 200.0]);
        text.points(&[
            [-5.0, -5.0],
            [2.0, 5.0],
            [7.0, 5.0],
            [30.0, 5.0],
            [55.0, 5.0],
            [400.0, 5.0],
            [5.0, 25.0],
            [40.0, 25.0],
            [5.0, 100.0],
            [400.0, 100.0],
        ]);
        text.range(0, 100);
        text.range(3, 0);
        text.range(2, 9);
        text.positions();
        let mut count = 0u32;
        let status = call!(text.layout, at::RANGE, u32: 0, u32: 100, f32: 0.0, f32: 0.0,
            *mut Hit: ptr::null_mut(), u32: 0, *mut u32: &mut count => i32);
        println!("  no cabe: {status:#x} {count}");
        let status = call!(text.layout, at::CLUSTERS, *mut u64: ptr::null_mut(), u32: 0,
            *mut u32: &mut count => i32);
        println!("  no cabe: {status:#x} {count}");
        // A combining mark, which joins its letter.
        let text = Laid::new(factory, format, "e\u{301}l\u{200B}la x", [500.0, 200.0]);
        text.show();
        text.clusters();
        text.positions();
        text.measures();
    }
}

fn until_null(text: &[u16]) -> String {
    let end = text
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

unsafe fn release(object: Object) {
    unsafe { call!(object, 2, => u32) };
}
