//! Line layout, scrolling and mouse.

use crate::*;

#[repr(C)]
#[derive(Default, Debug, Clone, Copy, PartialEq)]
struct Point {
    x: i32,
    y: i32,
}

fn place_of(rich: &Rich, at: i32) -> (i32, i32) {
    let mut point = Point::default();
    rich.send(em::PLACE_OF, &raw mut point as u64, at as u64);
    (point.x, point.y)
}

fn at_point(rich: &Rich, x: i32, y: i32) -> i64 {
    let mut point = Point { x, y };
    rich.with(em::FROM_POINT, 0, &mut point)
}

fn prepare(style: u32) -> Rich {
    let rich = Rich::with_style(style);
    let mut base = Format::face("Segoe UI");
    (base.mask, base.height) = (base.mask | 0x8000_0000, 195);
    rich.set_format(4, base);
    rich
}

const USUAL: u32 = es::MULTILINE | es::AUTO_VERTICAL | VERTICAL;
const LONG: &str = "En un lugar de la Mancha, de cuyo nombre no quiero acordarme, no ha mucho tiempo que vivía un hidalgo de los de lanza en astillero.";

pub fn compare() {
    let rich = prepare(USUAL);
    let mut area = Rect::default();
    rich.with(em::GET_AREA, 0, &mut area);
    println!("  zona: {area:?}");
    rich.set("uno\rdos tres\r\rfin");
    for at in [0, 1, 3, 4, 8, 13, 14, 17] {
        println!("  sitio de {at}: {:?}", place_of(&rich, at));
    }
    for (x, y) in [
        (0, 0),
        (5, 5),
        (12, 20),
        (300, 20),
        (5, 45),
        (5, 200),
        (-5, -5),
    ] {
        println!("  en {x} {y}: {}", at_point(&rich, x, y));
    }
    rich.set(LONG);
    let count = rich.send(em::LINE_COUNT, 0, 0);
    let starts: Vec<i64> = (0..count)
        .map(|line| rich.send(em::LINE_START, line as u64, 0))
        .collect();
    println!("  ajustado: {count} {starts:?}");
    println!(
        "  altura de cada una: {:?}",
        starts
            .iter()
            .map(|&at| place_of(&rich, at as i32))
            .collect::<Vec<_>>()
    );
    println!("  sin ajustar: {}", rich.send(em::SET_TARGET, 0, 1));
    println!("  líneas: {}", rich.send(em::LINE_COUNT, 0, 0));
    rich.send(em::SET_TARGET, 0, 0);
    println!("  líneas: {}", rich.send(em::LINE_COUNT, 0, 0));
    // SAFETY: no lleva punteros.
    unsafe { MoveWindow(rich.0, 0, 0, 200, 60, 1) };
    println!("  más estrecho: {}", rich.send(em::LINE_COUNT, 0, 0));

    // Letters of several sizes, alignment and indents.
    let rich = prepare(USUAL);
    rich.set("pequeña GRANDE\rcentro\rderecha\rsangrado y largo\rjunto");
    rich.select(8, 14);
    let mut big = Format::new(0x8000_0000, 0);
    big.height = 480;
    rich.set_format(1, big);
    for (at, alignment) in [(15, 3), (22, 2)] {
        rich.select(at, at);
        let mut format = Paragraph::new(8);
        format.alignment = alignment;
        rich.set_paragraph(format);
    }
    rich.select(30, 30);
    let mut format = Paragraph::new(5 | 0x40 | 0x80);
    (format.start, format.offset, format.before, format.after) = (720, 360, 150, 300);
    rich.set_paragraph(format);
    // The height of the large letter depends on the font: it is measured from the second line.
    let second = place_of(&rich, 15).1;
    println!("  empieza en: {:?}", place_of(&rich, 0).0);
    for at in [15, 22, 30, 47] {
        let (x, y) = place_of(&rich, at);
        println!("  sitio de {at}: {x} y {} más abajo", y - second);
    }
    rich.set("a\tb\tc");
    println!(
        "  tabulaciones: {:?}",
        [0, 1, 2, 3, 4, 5].map(|at| place_of(&rich, at))
    );

    // Desplazamiento.
    let rich = prepare(USUAL);
    let lines: Vec<String> = (0..100).map(|line| format!("línea {line}")).collect();
    rich.set(&lines.join("\r"));
    let scroll = |name: &str| {
        let mut at = Point::default();
        rich.with(em::GET_SCROLL, 0, &mut at);
        println!("  {name}: {} {at:?}", rich.send(em::FIRST_LINE, 0, 0));
    };
    scroll("arriba");
    println!("  mover: {}", rich.send(em::SCROLL_LINES, 0, 10));
    scroll("diez líneas");
    rich.with(em::SET_SCROLL, 0, &mut Point { x: 0, y: 25 });
    scroll("a mano");
    // This far it does not go past the end, which Windows does not align to a whole line.
    rich.send(em::SCROLL_LINES, 0, 70);
    scroll("más abajo");
    rich.send(0x115, 0, 0);
    scroll("una arriba");
    rich.send(0x115, 2, 0);
    scroll("una página arriba");
    rich.send(0x115, 6, 0);
    scroll("al principio");
    rich.select(2000, 2000);
    scroll("elegido el final");

    mouse();
    sizes();
}

fn mouse() {
    const DOWN: u32 = 0x201;
    const UP: u32 = 0x202;
    const DOUBLE: u32 = 0x203;
    let rich = prepare(USUAL);
    rich.send(em::FIND_LINKS, 1, 0);
    rich.set("uno, dos tres\rver http://a.es/b aquí\rfin");
    rich.send(em::SET_EVENTS, 0, 0x408_0000);
    let mouse = |name: &str, message: u32, keys: u64, at: i32| {
        let (x, y) = place_of(&rich, at);
        logged(|| rich.send(message, keys, ((y + 5) as u64) << 16 | (x + 1) as u64));
        println!("  {name} en {at}: {:?}", rich.selection());
    };
    mouse("pulsar", DOWN, 1, 2);
    mouse("soltar", UP, 0, 2);
    mouse("pulsar dos veces", DOUBLE, 1, 6);
    mouse("soltar", UP, 0, 6);
    mouse("pulsar", DOWN, 1, 22);
    mouse("soltar", UP, 0, 22);
    // A link that stores the address separately.
    let rtf = br#"{\rtf1\ansi ver {\field{\*\fldinst{HYPERLINK "http://a.es/x"}}{\fldrslt{sitio}}} y ya}"#;
    streams::load(&rich, streams::RTF, rtf, 1000);
    println!("  {:?}", rich.raw());
    mouse("pulsar", DOWN, 1, 31);
    mouse("soltar", UP, 0, 31);
    println!(
        "  sitios: {:?} {:?} {:?}",
        place_of(&rich, 4),
        place_of(&rich, 29),
        place_of(&rich, 34)
    );
}

fn sizes() {
    let rich = prepare(es::MULTILINE);
    rich.send(em::SET_EVENTS, 0, 0x4_0000);
    REQUESTED.set(true);
    logged(|| rich.set("uno\rdos"));
    logged(|| rich.send(em::REQUEST_SIZE, 0, 0));
    logged(|| rich.set(LONG));
    REQUESTED.set(false);

    // EM_FORMATRANGE, measuring on the screen.
    let rich = prepare(USUAL);
    rich.set(&[LONG; 12].join("\r"));
    #[repr(C, packed(4))]
    struct Asked {
        context: Handle,
        target: Handle,
        area: [i32; 4],
        page: [i32; 4],
        range: [i32; 2],
    }
    // SAFETY: it only requests a screen context.
    let context = unsafe { GetDC(0) };
    let mut first = 0;
    for _ in 0..6 {
        let page = [0, 0, 4500, 3000];
        let mut asked = Asked {
            context,
            target: context,
            area: page,
            page,
            range: [first, -1],
        };
        let next = rich.with(em::FORMAT_RANGE, 0, &mut asked) as i32;
        println!("  página desde {first}: {next} {:?}", { asked.area });
        if next <= first {
            break;
        }
        first = next;
    }
    rich.send(em::FORMAT_RANGE, 0, 0);
    // SAFETY: it is the one from before.
    unsafe { ReleaseDC(0, context) };
}
