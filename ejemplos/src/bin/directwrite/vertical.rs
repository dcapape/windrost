//! Text from top to bottom: the letters lying on their side, what they measure upright and the
//! boxes in which text is written in columns.

use super::*;
use crate::made::{Made, collection_of, glyphs};

/// `IDWriteTextRenderer1`: like the other one, with which way each run is rotated.
struct Fourteen([*const (); 14]);

// SAFETY: they are addresses of functions.
unsafe impl Sync for Fourteen {}

static RENDERER_1: Fourteen = Fourteen([
    renderer_1 as *const (),
    counted as *const (),
    counted as *const (),
    is_not_snapped as *const (),
    transform as *const (),
    density as *const (),
    old as *const (),
    old as *const (),
    old as *const (),
    old as *const (),
    draw_turned as *const (),
    draw_turned_line::<true> as *const (),
    draw_turned_line::<false> as *const (),
    draw_turned_object as *const (),
]);

unsafe extern "system" fn renderer_1(this: Object, id: *const u128, target: *mut Object) -> i32 {
    const ONE: u128 = 0xB19DB574_957DE4AA_427E22A0_D3E0E934;
    unsafe {
        if id.read_unaligned() == ONE {
            *target = this;
            return 0;
        }
        same(this, id.cast(), target)
    }
}

extern "system" fn old() -> i32 {
    println!("  se ha llamado a una de las antiguas");
    0
}

unsafe extern "system" fn draw_turned(
    _: Object,
    layout: Object,
    x: f32,
    y: f32,
    angle: u32,
    measuring: u32,
    run: *const GlyphRun,
    description: *const Description,
    effect: Object,
) -> i32 {
    unsafe {
        print!("  giro {angle}, tumbado {}:", (*run).is_sideways);
        draw_run(
            layout,
            ptr::null_mut(),
            x,
            y,
            measuring,
            run,
            description,
            effect,
        )
    }
}

unsafe extern "system" fn draw_turned_line<const IS_BELOW: bool>(
    _: Object,
    _: Object,
    x: f32,
    y: f32,
    angle: u32,
    line: *const [f32; 6],
    effect: Object,
) -> i32 {
    unsafe {
        let [_, _, _, height, reading, flow] = *line;
        let numbers = match IS_BELOW {
            true => [reading, flow],
            false => [height, reading],
        };
        print!("  giro {angle}, sentidos {:?}:", numbers.map(f32::to_bits));
        draw_line::<IS_BELOW>(ptr::null_mut(), ptr::null_mut(), x, y, line, effect)
    }
}

unsafe extern "system" fn draw_turned_object(
    _: Object,
    _: Object,
    x: f32,
    y: f32,
    angle: u32,
    _object: Object,
    is_sideways: i32,
    is_backwards: i32,
    _effect: Object,
) -> i32 {
    println!("  objeto en {x:.2} {y:.2}, giro {angle} {is_sideways} {is_backwards}");
    0
}

/// The test fonts: `una` without vertical metrics and another one with them.
pub unsafe fn fonts(factory: Object, folder: &str) -> [Object; 2] {
    unsafe {
        let plain = face(collection(factory, folder), "Cousine", 400, 0);
        let mut font = Made::read(&format!("{folder}\\Cousine-Regular.ttf"));
        font.add_characters(plain);
        let first = font.whole();
        let own = glyphs(plain, "HAgl([-\u{2D}");
        font.add_heights(
            &[(own[0], 2500, 100), (own[1], 1800, -50), (own[2], 0, 300)],
            (2048, 200),
        );
        let mut pairs = [(own[4], own[5]), (own[0], own[3])];
        pairs.sort_unstable();
        font.add_upright(&pairs);
        [first, font.whole()].map(|font| collection_of(factory, &[font]))
    }
}

const TEXT: &str = "HAgl(,\u{4E00}\u{300C}\u{30FC}";

unsafe fn measures(face: Object) {
    unsafe {
        let glyphs = glyphs(face, TEXT);
        let count = glyphs.len();
        println!("letras {glyphs:?}");
        for is_sideways in [0, 1] {
            let mut sizes = vec![[0i32; 7]; count];
            let status = call!(face, 10, *const u16: glyphs.as_ptr(), u32: count as u32,
                *mut [i32; 7]: sizes.as_mut_ptr(), i32: is_sideways => i32);
            println!("tumbadas {is_sideways}: {status:#x}");
            for size in sizes {
                println!("  {size:?}");
            }
            let mut advances = vec![0i32; count];
            let status = call!(face, 23, u32: count as u32, *const u16: glyphs.as_ptr(),
                *mut i32: advances.as_mut_ptr(), i32: is_sideways => i32);
            println!("  avanzan {status:#x} {advances:?}");
            let status = call!(face, 24, f32: 13.0, f32: 1.0, Object: ptr::null_mut(), i32: 0,
                i32: is_sideways, u32: count as u32, *const u16: glyphs.as_ptr(),
                *mut i32: advances.as_mut_ptr() => i32);
            println!("  en píxeles {status:#x} {advances:?}");
            let mut sizes = vec![[0i32; 7]; count];
            let status = call!(face, 17, f32: 13.0, f32: 1.0, Object: ptr::null_mut(), i32: 0,
                *const u16: glyphs.as_ptr(), u32: count as u32,
                *mut [i32; 7]: sizes.as_mut_ptr(), i32: is_sideways => i32);
            println!("  en píxeles {status:#x}");
            for size in sizes {
                println!("  {size:?}");
            }
        }
        let mut upright = vec![0u16; count];
        let status = call!(face, 28, u32: count as u32, *const u16: glyphs.as_ptr(),
            *mut u16: upright.as_mut_ptr() => i32);
        let has = call!(face, 29, => i32);
        println!("de pie {has} {status:#x} {upright:?}");
    }
}

unsafe fn pictures(factory: Object, face: Object, text: &str) {
    unsafe {
        let glyphs = glyphs(face, text);
        let own = [30.0f32, 25.0, 20.0];
        let moved = [[0.0f32, 0.0], [1.0, 2.0], [0.0, 0.0]];
        for level in [0, 1] {
            for (advances, offsets) in [(ptr::null(), ptr::null()), (own.as_ptr(), moved.as_ptr())]
            {
                let run = GlyphRun {
                    face,
                    size: 20.0,
                    count: 3,
                    glyphs: glyphs.as_ptr(),
                    advances,
                    offsets,
                    is_sideways: 1,
                    level,
                };
                let mut places = [[0f32; 2]; 3];
                let status = call!(factory, 41, *const GlyphRun: &run, [f32; 2]: [10.0, 50.0],
                    *mut [f32; 2]: places.as_mut_ptr() => i32);
                println!(
                    "nivel {level} {}: {status:#x} {places:.2?}",
                    advances.is_null()
                );
                let analysis = make!(factory, 31, *const GlyphRun: &run, Object: ptr::null_mut(),
                    u32: 5, u32: 0, u32: 1, u32: 1, f32: 10.0, f32: 50.0);
                let mut area = [0i32; 4];
                let status = call!(analysis, 3, u32: 0, *mut [i32; 4]: &mut area => i32);
                // With simulated bold and italic, the edge sometimes falls right between two
                // pixels.
                if call!(face, 6, => u32) != 3 {
                    println!("  tapa {status:#x} {area:?}");
                }
                crate::analyze::run_outline(&run);
            }
        }
    }
}

unsafe fn boxes(factory: Object, collection: Object) {
    let mixed = "ab\u{4E00}\u{300C}\u{30FC} (c) \u{5D0}\u{5D1} H\u{4E8C}1\u{3002}";
    unsafe {
        let format = layout::format(factory, collection, "Cousine", 16.0);
        for (reading, flow, room) in [
            (2, 0, [100.0, 60.0]),
            (0, 3, [100.0, 60.0]),
            (2, 3, [100.0, 60.0]),
            (2, 2, [100.0, 60.0]),
            (3, 3, [100.0, 60.0]),
            (3, 2, [100.0, 60.0]),
            (0, 1, [60.0, 100.0]),
            (1, 1, [60.0, 100.0]),
            (2, 3, [100.0, 600.0]),
        ] {
            let text = layout::Laid::new(factory, format, mixed, room);
            text.set(6, reading);
            text.set(7, flow);
            call!(text.layout, 36, i32: 1, Range: Range { start: 0, length: 5 } => i32);
            call!(text.layout, 37, i32: 1, Range: Range { start: 0, length: 3 } => i32);
            text.lines();
            text.clusters();
            text.measures();
            text.positions();
            text.range(0, 100);
            text.points(&[[1.0, 1.0], [50.0, 30.0], [95.0, 30.0], [70.0, 59.0]]);
            text.draw(10.0, 20.0);
            text.draw_with(&RENDERER_1.0, 10.0, 20.0);
        }
        // With the letters stacked, aligned differently and with another spacing.
        for (stacked, align, paragraph) in [(1, 0, 0), (0, 1, 1), (0, 2, 2)] {
            let text = layout::Laid::new(factory, format, mixed, [100.0, 80.0]);
            text.set(6, 2);
            text.set(7, 3);
            text.set(3, align);
            text.set(4, paragraph);
            let id: [u32; 4] = [0x1093C18F, 0x43F08D5E, 0x170964B0, 0x5E521B31];
            let mut more: Object = ptr::null_mut();
            let status = call!(text.layout, 0, *const [u32; 4]: &id, *mut Object: &mut more => i32);
            println!("  la segunda: {status:#x}");
            let status = call!(more, 72, u32: stacked => i32);
            println!(
                "  de pie {stacked}: {status:#x} {}",
                call!(more, 73, => u32)
            );
            text.lines();
            text.draw_with(&RENDERER_1.0, 10.0, 20.0);
        }
    }
}

// --- How each character goes ---

/// `IDWriteTextAnalysisSource1`: a text, with its letters upright or on their side and its level.
#[repr(C)]
struct Source {
    table: *const [*const (); 9],
    text: Vec<u16>,
    is_stacked: u32,
    level: u8,
}

struct Nine([*const (); 9]);
struct Eight([*const (); 8]);

// SAFETY: they are addresses of functions.
unsafe impl Sync for Nine {}
// SAFETY: like the previous one.
unsafe impl Sync for Eight {}

static SOURCE: Nine = Nine([
    itself as *const (),
    counted as *const (),
    counted as *const (),
    text_at as *const (),
    old as *const (),
    direction as *const (),
    old as *const (),
    old as *const (),
    orientation_at as *const (),
]);

static SINK: Eight = Eight([
    itself as *const (),
    counted as *const (),
    counted as *const (),
    old as *const (),
    old as *const (),
    old as *const (),
    old as *const (),
    orientation_told as *const (),
]);

unsafe extern "system" fn itself(this: Object, _: *const c_void, target: *mut Object) -> i32 {
    unsafe { *target = this };
    0
}

unsafe extern "system" fn text_at(
    this: Object,
    at: u32,
    text: *mut *const u16,
    length: *mut u32,
) -> i32 {
    unsafe {
        let source = &*this.cast::<Source>();
        let rest = source.text.get(at as usize..).unwrap_or_default();
        *length = rest.len() as u32;
        *text = if rest.is_empty() {
            ptr::null()
        } else {
            rest.as_ptr()
        };
    }
    0
}

extern "system" fn direction(_: Object) -> u32 {
    2
}

unsafe extern "system" fn orientation_at(
    this: Object,
    at: u32,
    length: *mut u32,
    orientation: *mut u32,
    level: *mut u8,
) -> i32 {
    unsafe {
        let source = &*this.cast::<Source>();
        *length = source.text.len() as u32 - at;
        *orientation = source.is_stacked;
        *level = source.level;
    }
    0
}

static TOLD: std::sync::Mutex<Vec<(u32, u32, [u32; 4])>> = std::sync::Mutex::new(Vec::new());

unsafe extern "system" fn orientation_told(
    _: Object,
    at: u32,
    length: u32,
    angle: u32,
    level: u32,
    is_sideways: i32,
    is_backwards: i32,
) -> i32 {
    let what = [angle, level & 0xFF, is_sideways as u32, is_backwards as u32];
    TOLD.lock().unwrap().push((at, length, what));
    0
}

unsafe fn orientation(analyzer: Object, text: &str, is_stacked: u32, level: u8) {
    let source = Source {
        table: &SOURCE.0,
        text: text.encode_utf16().collect(),
        is_stacked,
        level,
    };
    assert!(!source.table.is_null());
    let sink = &raw const SINK.0;
    unsafe {
        let status = call!(analyzer, 12, *const Source: &source, u32: 0,
            u32: source.text.len() as u32, *const *const [*const (); 8]: &sink => i32);
        println!("sentido {is_stacked} {level} {status:#x}");
    }
    for (at, length, what) in TOLD.lock().unwrap().drain(..) {
        println!("  {at:x}+{length:x} {what:?}");
    }
}

unsafe fn orientations(factory: Object) {
    unsafe {
        let analyzer = make!(factory, 21);
        let analyzer = crate::analyze::ask(analyzer, 0x80DCDDC3_5AE3_4BA5_9D54_E3F9A3A2CB5C)
            .or_else(|| crate::analyze::ask(analyzer, 0x553A9FF3_5693_4DF7_B52B_74806F7F2EB9))
            .expect("sin la 1");
        let text = "ab (c)\u{301}. \u{4E00}\u{301}\u{300C}\u{30FC}1 \u{5D0}\u{5D1} \u{628}\u{20AC}\u{2026}";
        for (is_stacked, level) in [(0, 0), (0, 1), (1, 0), (1, 1), (1, 2)] {
            orientation(analyzer, text, is_stacked, level);
        }
    }
}

pub unsafe fn run(factory: Object, folder: &str) {
    unsafe {
        orientations(factory);
        for (at, collection) in fonts(factory, folder).into_iter().enumerate() {
            let face = face(collection, "Cousine", 400, 0);
            measures(face);
            pictures(factory, face, "Hg(");
            // With simulated italic and bold.
            println!("fingidas");
            pictures(factory, self::face(collection, "Cousine", 700, 2), "HHH");
            boxes(factory, collection);
            // With vertical metrics of its own, the rest goes the same.
            if at == 0 {
                more_boxes(factory, collection);
            }
        }
    }
}

unsafe fn more_boxes(factory: Object, collection: Object) {
    let turned = |text: &layout::Laid| unsafe {
        text.set(6, 2);
        text.set(7, 3);
    };
    let told = |text: &layout::Laid| unsafe {
        text.lines();
        text.measures();
        text.positions();
        text.range(1, 10);
        text.draw_with(&RENDERER_1.0, 10.0, 20.0);
    };
    let text = "uno \u{4E00}\u{4E8C} dos tres";
    unsafe {
        let format = layout::format(factory, collection, "Cousine", 16.0);
        // With larger letters in the middle, underlined.
        let laid = layout::Laid::new(factory, format, text, [200.0, 80.0]);
        turned(&laid);
        call!(laid.layout, 35, f32: 30.0, Range: Range { start: 5, length: 3 } => i32);
        call!(laid.layout, 36, i32: 1, Range: Range { start: 0, length: 15 } => i32);
        call!(laid.layout, 37, i32: 1, Range: Range { start: 0, length: 15 } => i32);
        told(&laid);
        // With the lines at another spacing, in both directions.
        for flow in [2, 3] {
            for (method, height, baseline) in [(1u32, 30.0f32, 20.0f32), (2, 1.5, 1.2)] {
                let laid = layout::Laid::new(factory, format, text, [200.0, 80.0]);
                laid.set(6, 2);
                laid.set(7, flow);
                call!(laid.layout, 10, u32: method, f32: height, f32: baseline => i32);
                told(&laid);
            }
        }
        // Trimmed and justified.
        let sign = make!(factory, 20, Object: format);
        for (reading, flow, sign) in [
            (2, 2, sign),
            (2, 3, sign),
            (2, 3, ptr::null_mut()),
            (0, 0, sign),
            (0, 0, ptr::null_mut()),
        ] {
            let laid = layout::Laid::new(factory, format, text, [30.0, 60.0]);
            if reading == 0 {
                call!(laid.layout, 29, f32: 30.0 => i32);
            }
            laid.set(6, reading);
            laid.set(7, flow);
            laid.set(3, 3);
            let options = [1u32, 0, 0];
            call!(laid.layout, 9, *const [u32; 3]: &options, Object: sign => i32);
            told(&laid);
            for (start, length) in [(4, 3), (6, 20), (0, 4), (2, 0), (7, 0), (3, 12)] {
                println!("  desde {start}, {length}");
                laid.range(start, length);
            }
            laid.points(&[[5.0, 5.0], [15.0, 35.0], [15.0, 55.0]]);
        }
        layout::with_object(factory, format, text, 4, |laid| {
            turned(laid);
            told(laid);
        });
        for room in [[f32::INFINITY, 80.0], [200.0, f32::INFINITY]] {
            let laid = layout::Laid::new(factory, format, text, room);
            turned(&laid);
            told(&laid);
        }
        for (stacked, reading) in [(1u32, 2), (1, 3), (0, 3)] {
            let laid = layout::Laid::new(factory, format, "a \u{5D0}(\u{5D1}) (b", [200.0, 300.0]);
            laid.set(6, reading);
            laid.set(7, 3);
            call!(laid.layout, 72, u32: stacked => i32);
            told(&laid);
        }
        // A simulated bold and a simulated italic.
        let laid = layout::Laid::new(factory, format, text, [200.0, 80.0]);
        turned(&laid);
        call!(laid.layout, 32, u32: 700, Range: Range { start: 0, length: 5 } => i32);
        call!(laid.layout, 33, u32: 2, Range: Range { start: 3, length: 5 } => i32);
        told(&laid);
        for reading in [0, 2] {
            let laid = layout::Laid::new(factory, format, "u d da\u{4E00}", [200.0, 80.0]);
            laid.set(6, reading);
            laid.set(7, reading);
            call!(laid.layout, 32, u32: 700, Range: Range { start: 0, length: 5 } => i32);
            told(&laid);
            let laid = layout::Laid::new(factory, format, "d da\u{4E00}", [200.0, 80.0]);
            laid.set(6, reading);
            laid.set(7, reading);
            call!(laid.layout, 33, u32: 2, Range: Range { start: 0, length: 5 } => i32);
            told(&laid);
        }
        pieces(factory, format);
        // As in GDI.
        let units: Vec<u16> = text.encode_utf16().collect();
        let layout = make!(factory, 19, *const u16: units.as_ptr(), u32: units.len() as u32,
            Object: format, f32: 200.0, f32: 80.0, f32: 1.0, Object: ptr::null_mut(), i32: 0);
        let laid = layout::Laid {
            layout,
            length: units.len() as u32,
        };
        println!("como en GDI");
        turned(&laid);
        told(&laid);
    }
}

/// Which runs a text with several scripts is split into.
unsafe fn pieces(factory: Object, format: Object) {
    let hebrew = "\u{5D0}\u{5D1}";
    let mixed = format!("ab\u{4E00} cd\u{4E8C} {hebrew} ef\u{4E00} gh");
    let accented = "ab\u{4E00} e\u{301} cd\u{4E8C}, \u{3B1}\u{3B2} \u{43B}\u{4E00}".to_string();
    let after = format!("{hebrew} ab\u{4E00} cd");
    let inside = format!("ab\u{4E00}{hebrew}cd\u{4E8C}ef");
    for text in [mixed, accented, after, inside] {
        for (reading, underlined) in [(0, 0..0), (0, 8..20), (0, 11..20), (1, 0..30), (2, 0..0)] {
            unsafe {
                let laid = layout::Laid::new(factory, format, &text, [400.0, 400.0]);
                laid.set(6, reading);
                laid.set(7, if reading == 2 { 3 } else { 0 });
                let (start, length) = (underlined.start, underlined.len() as u32);
                call!(laid.layout, 36, i32: 1, Range: Range { start, length } => i32);
                laid.draw_with(&RENDERER_1.0, 10.0, 20.0);
            }
        }
    }
}
