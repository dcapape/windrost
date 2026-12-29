//! SVG drawings (`ID2D1SvgDocument`): how they are painted, and how their elements are read and
//! changed.

use crate::com::*;
use crate::context::Board;

const CONTEXT_5: u128 = 0x7836D248_68CC_4DF6_B9E8_DE991BF62EB7;
const PAINT: u128 = 0xD59BAB0A_68A2_455B_A5DC_9EB2854E2490;
const PATH: u128 = 0xC095E4F4_BB98_43D6_9745_4D1B84EC9888;
const POINTS: u128 = 0x9DBE4C0D_3572_4DD9_9825_5530813BB712;
const DASHES: u128 = 0xF1C0CA52_92A3_4F00_B4CE_F35691EFD9D9;

const CREATE: usize = 115;
const DRAW: usize = 116;

const SIDE: u32 = 100;
const WHITE: Color = [1.0; 4];

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateStreamOnHGlobal(memory: u64, releases: i32, target: *mut u64) -> i32;
}

unsafe fn stream(text: &[u8]) -> Object {
    let (mut stream, mut count, mut place) = (0, 0, 0);
    unsafe {
        CreateStreamOnHGlobal(0, 1, &mut stream);
        call!(stream, 4, *const u8: text.as_ptr(), u32: text.len() as u32,
            *mut u32: &mut count => i32);
        call!(stream, 5, i64: 0, u32: 0, *mut u64: &mut place => i32);
    }
    stream
}

unsafe fn document(context: Object, text: &[u8]) -> Result<Object, i32> {
    unsafe {
        let (stream, mut made) = (stream(text), 0);
        let size = Spot(SIDE as f32, SIDE as f32);
        let status = call!(context, CREATE, u64: stream, Spot: size, *mut u64: &mut made => i32);
        release(stream);
        if status < 0 { Err(status) } else { Ok(made) }
    }
}

/// Each drawing, without the outer `svg`, and the spots to look at.
type Drawing = (&'static str, &'static str, &'static [(u32, u32)]);

const DRAWINGS: [Drawing; 26] = [
    (
        "figuras",
        r##"<rect x="10" y="10" width="20" height="20" fill="red"/>
        <circle cx="50" cy="20" r="10" fill="#0f0"/>
        <ellipse cx="80" cy="20" rx="15" ry="8" fill="rgb(0,0,255)"/>
        <polygon points="10,90 30,90 20,60" fill="orange"/>
        <polyline points="40,90 60,90 50,60" fill="purple"/>
        <line x1="70" y1="75" x2="95" y2="75" stroke="teal" stroke-width="10"/>
        <rect x="70" y="35" width="20" height="20" rx="10" fill="gray"/>"##,
        &[
            (20, 20),
            (50, 20),
            (80, 20),
            (20, 80),
            (50, 80),
            (80, 75),
            (80, 45),
            (71, 36),
            (5, 5),
        ],
    ),
    (
        "caminos",
        r#"<path d="M10 10h20v20h-20z" fill="red"/>
        <path d="m40 10 20 0 0 20-20 0Z m5 5v10h10v-10z" fill="blue" fill-rule="evenodd"/>
        <path d="M70 20a10 10 0 1 1 20 0a10 10 0 1 1-20 0" fill="green"/>
        <path d="M10 60c0-20 30-20 30 0s-30 20-30 0" fill="navy"/>
        <path d="M50 60q15-25 30 0t0 20h-30z" fill="maroon"/>"#,
        &[
            (20, 20),
            (42, 20),
            (50, 20),
            (80, 20),
            (25, 60),
            (12, 48),
            (65, 55),
            (65, 75),
        ],
    ),
    (
        "herencia",
        r##"<g fill="red" stroke="blue" stroke-width="6">
        <rect x="10" y="10" width="20" height="20"/>
        <rect x="50" y="10" width="20" height="20" fill="inherit" stroke="none"/>
        <rect x="10" y="50" width="20" height="20" style="fill:lime;stroke:none"/>
        <g color="aqua"><rect x="50" y="50" width="20" height="20" fill="currentColor"/></g></g>"##,
        &[
            (20, 20),
            (10, 20),
            (60, 20),
            (50, 20),
            (20, 60),
            (60, 60),
            (50, 60),
        ],
    ),
    (
        "opacidad",
        r#"<rect width="50" height="50" fill="black" fill-opacity=".5"/>
        <rect x="50" width="50" height="50" fill="black" opacity="0.25"/>
        <g opacity=".5"><rect y="50" width="60" height="50" fill="red"/>
        <rect x="40" y="50" width="60" height="50" fill="blue"/></g>"#,
        &[(20, 20), (70, 20), (20, 70), (50, 70), (80, 70)],
    ),
    (
        "transformaciones",
        r#"<rect width="10" height="10" fill="red" transform="translate(20 20) scale(2)"/>
        <rect width="20" height="20" fill="blue" transform="rotate(90 50 50)"/>
        <rect width="10" height="10" fill="green" transform="matrix(1 0 0 1 50 70)"/>
        <g transform="translate(10,60)"><rect width="10" height="10" transform="skewX(45)"/></g>"#,
        &[(30, 30), (90, 10), (55, 75), (18, 65), (12, 69), (45, 45)],
    ),
    (
        "vista",
        r#"<svg x="10" y="10" width="40" height="20" viewBox="0 0 10 10">
        <rect width="10" height="10" fill="red"/></svg>
        <svg x="50" y="50" width="40" height="20" viewBox="0 0 10 10" preserveAspectRatio="none">
        <rect width="10" height="10" fill="blue"/></svg>
        <svg y="50" width="40" height="20" viewBox="0 0 10 10"
        preserveAspectRatio="xMinYMin slice"><rect width="10" height="10" fill="green"/></svg>"#,
        &[
            (30, 20),
            (15, 20),
            (45, 20),
            (55, 60),
            (85, 60),
            (5, 60),
            (35, 60),
            (20, 80),
        ],
    ),
    (
        "porcentajes",
        r#"<rect x="50%" y="50%" width="50%" height="25%" fill="red"/>
        <circle cx="25%" cy="25%" r="10%" fill="blue"/>"#,
        &[(75, 60), (75, 80), (25, 25), (25, 33), (25, 37)],
    ),
    (
        "gradiente",
        r##"<linearGradient id="a"><stop offset="0" stop-color="red"/>
        <stop offset="1" stop-color="blue"/></linearGradient>
        <linearGradient id="b" href="#a" xlink:href="#a" x2="0" y2="100%"/>
        <linearGradient id="c" gradientUnits="userSpaceOnUse" x1="0" x2="20" spreadMethod="repeat">
        <stop offset="50%" stop-color="lime"/><stop offset="50%" stop-color="black"/>
        </linearGradient>
        <rect width="100" height="20" fill="url(#a)"/>
        <rect y="30" width="20" height="40" fill="url(#b)"/>
        <rect y="80" width="100" height="20" fill="url(#c)"/>"##,
        &[
            (1, 10),
            (50, 10),
            (98, 10),
            (10, 31),
            (10, 50),
            (10, 68),
            (5, 90),
            (15, 90),
            (45, 90),
        ],
    ),
    (
        "gradiente redondo",
        r##"<radialGradient id="a"><stop offset="0" stop-color="white"/>
        <stop offset="1" stop-color="black" stop-opacity=".5"/></radialGradient>
        <radialGradient id="b" cx="75" cy="25" r="20" gradientUnits="userSpaceOnUse">
        <stop stop-color="red"/><stop offset="1" stop-color="blue"/></radialGradient>
        <rect width="50" height="50" fill="url(#a)"/>
        <rect x="50" width="50" height="50" fill="url(#b)"/>"##,
        &[(25, 25), (25, 12), (2, 25), (75, 25), (65, 25), (52, 25)],
    ),
    (
        "sin el gradiente",
        r##"<rect width="50" height="50" fill="url(#no) red"/>
        <rect x="50" width="50" height="50" fill="url(#no)"/>
        <rect y="50" width="50" height="50" fill="url(#no) none"/>"##,
        &[(25, 25), (75, 25), (25, 75)],
    ),
    (
        "recortes",
        r##"<clipPath id="a"><circle cx="25" cy="25" r="20"/></clipPath>
        <clipPath id="b" clipPathUnits="objectBoundingBox"><rect width=".5" height="1"/></clipPath>
        <rect width="50" height="50" fill="red" clip-path="url(#a)"/>
        <rect x="50" width="50" height="50" fill="blue" clip-path="url(#b)"/>"##,
        &[(25, 25), (3, 3), (60, 25), (90, 25)],
    ),
    (
        "repetidos",
        r##"<defs><rect id="a" width="20" height="20"/><g id="b" fill="green">
        <use xlink:href="#a"/></g></defs>
        <use xlink:href="#a" x="10" y="10" fill="red"/>
        <use xlink:href="#b" transform="translate(50,50)"/>"##,
        &[(20, 20), (5, 5), (60, 60), (45, 45)],
    ),
    (
        "rayas",
        r#"<path d="M0 10h100" stroke="black" stroke-width="10" stroke-dasharray="20"/>
        <path d="M0 40h100" stroke="black" stroke-width="10" stroke-dasharray="20 10"
        stroke-dashoffset="20"/>
        <path d="M20 70h60" stroke="black" stroke-width="20" stroke-linecap="square"/>"#,
        &[
            (10, 10),
            (30, 10),
            (50, 10),
            (5, 40),
            (20, 40),
            (35, 40),
            (12, 70),
            (5, 70),
            (88, 70),
        ],
    ),
    (
        "esquinas",
        r#"<g fill="none" stroke="black" stroke-width="20">
        <path d="M20 45v-25h25"/><path d="M60 45v-25h25" stroke-linejoin="bevel"/>
        <path d="M20 95v-25h25" stroke-linejoin="round"/></g>"#,
        &[(11, 11), (51, 11), (55, 19), (11, 61), (15, 65), (40, 20)],
    ),
    (
        "escondidos",
        r#"<rect width="50" height="50" fill="red" display="none"/>
        <g visibility="hidden"><rect x="50" width="50" height="50"/>
        <rect y="50" width="50" height="50" visibility="visible" fill="blue"/></g>"#,
        &[(25, 25), (75, 25), (25, 75)],
    ),
    (
        "imagen",
        concat!(
            r#"<g fill="red"><image x="10" y="10" width="40" height="40" xlink:href=""#,
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAAHklEQVR4nGP8z8Dwn4GBgYERTDIwMDIw/IcxG0EkAHSHBYEfHmLOAAAAAElFTkSuQmCC",
            r#""/></g>
            <image y="60" width="20" height="40" preserveAspectRatio="none" xlink:href=""#,
            "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAQAAAACCAYAAAB/qH1jAAAAHklEQVR4nGP8z8Dwn4GBgYERTDIwMDIw/IcxG0EkAHSHBYEfHmLOAAAAAElFTkSuQmCC",
            r#""/>
            <image x="50" y="50" width="50" height="50" xlink:href="nada.png"/>"#
        ),
        &[
            (15, 25),
            (45, 25),
            (15, 38),
            (45, 38),
            (30, 13),
            (3, 65),
            (17, 65),
            (3, 95),
            (75, 75),
        ],
    ),
    (
        "unidades",
        r#"<rect width="0.5in" height="36pt" fill="red"/>
        <rect x="50" width="1cm" height="20px" fill="blue"/>"#,
        &[(45, 45), (49, 10), (60, 10), (86, 10), (89, 10)],
    ),
    (
        "texto",
        r#"<text x="10" y="50" font-size="60">Hola</text>"#,
        &[(20, 40)],
    ),
    (
        "otros",
        r#"<a><rect width="50" height="50" fill="red"/></a>
        <switch><rect x="50" width="50" height="50" fill="red"/></switch>
        <symbol><rect y="50" width="50" height="50" fill="red"/></symbol>
        <raro><rect x="50" y="50" width="50" height="50" fill="red"/></raro>"#,
        &[(25, 25), (75, 25), (25, 75), (75, 75)],
    ),
    (
        "fuera",
        r#"<rect x="-10" y="-10" width="30" height="30" fill="red"/>
        <rect x="90" y="90" width="30" height="30" fill="blue"/>"#,
        &[(5, 5), (25, 25), (95, 95)],
    ),
    (
        "mal un valor",
        r#"<rect width="50" height="50" fill="rojo"/>
        <rect x="50" width="50" height="50" fill="red" transform="girar(3)"/>
        <path d="M0 50h50v50L" fill="blue"/>"#,
        &[(25, 25), (75, 25), (40, 60)],
    ),
    (
        "un css",
        r#"<style>.a{fill:red}</style><rect class="a" width="50" height="50"/>"#,
        &[(25, 25)],
    ),
    (
        "máscara",
        r##"<mask id="a"><rect width="25" height="50" fill="white"/></mask>
        <rect width="50" height="50" fill="red" mask="url(#a)"/>"##,
        &[(10, 25), (40, 25)],
    ),
    (
        "marcado",
        r#"<!-- nada --><rect width="50" height="50" fill="&#114;ed"/><![CDATA[ ]]>"#,
        &[(25, 25)],
    ),
    (
        "alfa",
        r##"<rect width="50" height="50" fill="#ff000080"/>
        <rect x="50" width="50" height="50" fill="rgba(255,0,0,0.5)"/>
        <rect y="50" width="50" height="50" fill="hsl(0,100%,50%)"/>
        <rect x="50" y="50" width="50" height="50" fill="transparent"/>"##,
        &[(25, 25), (75, 25), (25, 75), (75, 75)],
    ),
    (
        "raya fina",
        r#"<g transform="scale(10)"><path d="M1 1h8" stroke="red" stroke-width="1"
        vector-effect="non-scaling-stroke"/></g>"#,
        &[(50, 10), (50, 13)],
    ),
];

const START: &str =
    r#"<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink""#;

unsafe fn drawings(board: &Board, context: Object) {
    for (name, text, spots) in DRAWINGS {
        let text = format!("{START}>{text}</svg>");
        unsafe {
            match document(context, text.as_bytes()) {
                Ok(document) => {
                    board.show(name, WHITE, spots, |_| {
                        call!(context, DRAW, u64: document => ());
                    });
                    release(document);
                }
                Err(status) => println!("  {name}: no se abre {status:#x}"),
            }
        }
    }
}

/// How the outermost one is placed, and which documents are valid.
unsafe fn whole(board: &Board, context: Object) {
    const FILL: &str = r#"<rect width="10" height="10" fill="red"/>"#;
    let plain = FILL.to_string();
    let all = [
        ("con medidas", format!(r#"{START} width="50" height="50" viewBox="0 0 10 10">{FILL}</svg>"#)),
        ("sin medidas", format!(r#"{START} viewBox="0 0 10 10">{FILL}</svg>"#)),
        ("con sitio", format!(r#"{START} x="50" y="50" viewBox="0 0 10 10">{FILL}</svg>"#)),
        ("se sale", format!(r#"{START} width="5" height="5">{FILL}</svg>"#)),
        ("cortado por fuera", format!(r#"{START} width="5" height="5" overflow="hidden">{FILL}</svg>"#)),
        ("sin lengua", format!(r#"<svg viewBox="0 0 10 10">{FILL}</svg>"#)),
        ("sin svg", plain),
        ("vacío", String::new()),
        ("cortado", format!("{START}>{FILL}")),
        ("mal cerrado", format!("{START}><g>{FILL}</svg>")),
        ("con cabecera", format!("<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd\">\n{START} viewBox=\"0 0 10 10\">{FILL}</svg>")),
        ("con entidades", format!("<!DOCTYPE svg [<!ENTITY uno \"10\">]>{START} viewBox=\"0 0 &uno; 10\">{FILL}</svg>")),
        ("con prefijo", r#"<s:svg xmlns:s="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><s:rect width="10" height="10" fill="red"/></s:svg>"#.into()),
    ];
    let spots = [(2, 2), (8, 8), (40, 40), (60, 60), (95, 95)];
    for (name, text) in all {
        unsafe {
            match document(context, text.as_bytes()) {
                Ok(document) => {
                    board.show(name, WHITE, &spots, |_| {
                        call!(context, DRAW, u64: document => ());
                    });
                    release(document);
                }
                Err(status) => println!("  {name}: no se abre {}", status < 0),
            }
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The tag of an element, or «nada», and releases it.
unsafe fn told(element: Object) -> String {
    if element == 0 {
        return "nada".into();
    }
    unsafe {
        let tag = tag(element);
        release(element);
        tag
    }
}

unsafe fn tag(element: Object) -> String {
    unsafe {
        let length = call!(element, 6 => u32);
        let mut text = vec![0u16; length as usize + 1];
        call!(element, 5, *mut u16: text.as_mut_ptr(), u32: length + 1 => i32);
        let is_text = call!(element, 7 => i32) != 0;
        let text = String::from_utf16_lossy(&text[..length as usize]);
        if is_text { "texto".into() } else { text }
    }
}

unsafe fn found(document: Object, id: &str) -> Object {
    let mut found = 0;
    unsafe { call!(document, 8, *const u16: wide(id).as_ptr(), *mut u64: &mut found => i32) };
    found
}

/// An attribute as text: 0 all of it, and 1 only the identifier.
unsafe fn string(element: Object, name: &str, kind: u32) -> Result<String, bool> {
    unsafe {
        let (name, mut length) = (wide(name), 0);
        let status = call!(element, 33, *const u16: name.as_ptr(), u32: kind,
            *mut u32: &mut length => i32);
        if status < 0 {
            return Err(false);
        }
        let mut text = vec![0u16; length as usize + 1];
        let status = call!(element, 32, *const u16: name.as_ptr(), u32: kind,
            *mut u16: text.as_mut_ptr(), u32: length + 1 => i32);
        if status < 0 {
            return Err(true);
        }
        Ok(String::from_utf16_lossy(&text[..length as usize]))
    }
}

/// The name of an attribute by its number.
unsafe fn attribute(element: Object, index: u32) -> String {
    unsafe {
        let mut length = 0;
        call!(element, 22, u32: index, *mut u32: &mut length, u64: 0 => i32);
        let mut text = vec![0u16; length as usize + 1];
        call!(element, 21, u32: index, *mut u16: text.as_mut_ptr(), u32: length + 1, u64: 0
            => i32);
        String::from_utf16_lossy(&text[..length as usize])
    }
}

unsafe fn set_string(element: Object, name: &str, kind: u32, value: &str) -> bool {
    unsafe {
        call!(element, 29, *const u16: wide(name).as_ptr(), u32: kind,
            *const u16: wide(value).as_ptr() => i32)
            >= 0
    }
}

unsafe fn pod<const N: usize>(element: Object, name: &str, kind: u32) -> Result<[f32; N], bool> {
    unsafe {
        let mut value = [0.0f32; N];
        let status = call!(element, 31, *const u16: wide(name).as_ptr(), u32: kind,
            *mut f32: value.as_mut_ptr(), u32: N as u32 * 4 => i32);
        if status < 0 { Err(false) } else { Ok(value) }
    }
}

unsafe fn number(element: Object, name: &str, kind: u32) -> Result<u32, bool> {
    unsafe { pod::<1>(element, name, kind) }.map(|[value]| value.to_bits())
}

const TREE: &str = r##"<title>Un título</title>
<g id="grupo" fill="red" opacity="0.5"><rect id="uno" x="1" y="10%" width="20" height="30"
transform="translate(3 4)" style="stroke:blue"/><circle id="dos" fill="inherit" r="5"/></g>
<path id="tres" d="M1 2L3 4H5z" stroke="url(#grad) red" stroke-dasharray="1 2 3%"
stroke-linecap="round" stroke-linejoin="bevel" fill-rule="evenodd"/>
<polygon id="cuatro" points="1,2 3,4"/><linearGradient id="grad" spreadMethod="reflect"/>"##;

unsafe fn elements(context: Object) {
    unsafe {
        let text = format!(r#"{START} viewBox="0 0 50 50">{TREE}</svg>"#);
        let document = document(context, text.as_bytes()).expect("documento");
        let mut size = Spot(0.0, 0.0);
        call!(document, 5, *mut Spot: &mut size => *mut Spot);
        println!("  mide {} {}", size.0, size.1);
        let mut root = 0;
        call!(document, 7, *mut u64: &mut root => ());
        let mut child = 0;
        call!(root, 10, *mut u64: &mut child => ());
        let mut names = Vec::new();
        while child != 0 {
            names.push(tag(child));
            let mut next = 0;
            call!(root, 13, u64: child, *mut u64: &mut next => i32);
            release(child);
            child = next;
        }
        println!("  {} tiene {names:?}", tag(root));
        let mut view = [0.0f32; 4];
        let status = call!(root, 31, *const u16: wide("viewBox").as_ptr(), u32: 12,
            *mut [f32; 4]: &mut view, u32: 16 => i32);
        println!("  vista {} {view:?}", status >= 0);
        println!("  no está: {}", told(found(document, "nadie")));

        let one = found(document, "uno");
        let mut parent = 0;
        call!(one, 8, *mut u64: &mut parent => ());
        println!("  uno: {}, dentro de {}", tag(one), told(parent));
        println!("  x {:?}", pod::<1>(one, "x", 0));
        println!(
            "  y {:?}",
            pod::<2>(one, "y", 13).map(|[value, kind]| (value, kind.to_bits()))
        );
        println!("  no dicho {:?}", pod::<1>(one, "rx", 0));
        println!("  no existe {:?}", pod::<1>(one, "raro", 0));
        println!("  matriz {:?}", pod::<6>(one, "transform", 8));
        println!("  raya {:?}", pod::<4>(one, "stroke", 1));
        println!("  ancho {:?}", string(one, "width", 0));
        for name in ["x", "rx", "stroke", "fill"] {
            let mut inherited = 9;
            let is_there = call!(one, 19, *const u16: wide(name).as_ptr(),
                *mut i32: &mut inherited => i32);
            println!("  {name}: dicho {is_there}, heredado {inherited}");
        }
        let names: Vec<String> = (0..call!(one, 20 => u32))
            .map(|at| attribute(one, at))
            .collect();
        println!("  dice {names:?}");
        println!("  x como longitud {:?}", pod::<2>(one, "x", 13).is_ok());
        println!("  y como número {:?}", pod::<1>(one, "y", 0));
        println!("  raya como número {:?}", pod::<1>(one, "stroke", 0));

        let two = found(document, "dos");
        let mut inherited = 9;
        let is_there = call!(two, 19, *const u16: wide("fill").as_ptr(),
            *mut i32: &mut inherited => i32);
        println!("  dos: dicho {is_there}, heredado {inherited}");

        let three = found(document, "tres");
        println!("  tres: extremos {:?}", number(three, "stroke-linecap", 5));
        println!("  esquinas {:?}", number(three, "stroke-linejoin", 6));
        println!("  relleno {:?}", number(three, "fill-rule", 2));
        println!(
            "  raya {:?} {:?}",
            string(three, "stroke", 0),
            string(three, "stroke", 1)
        );
        println!(
            "  identificador {:?} {:?}",
            string(three, "id", 0),
            string(three, "id", 1)
        );
        objects(document, three);
        changes(context, document, root, one, two);
        for object in [three, two, one, root] {
            release(object);
        }
        println!("  documento: quedan {}", release(document));
    }
}

unsafe fn object(element: Object, name: &str, kind: u128) -> Object {
    unsafe {
        let mut made = 0;
        let status = call!(element, 30, *const u16: wide(name).as_ptr(),
            *const [u8; 16]: &id(kind), *mut u64: &mut made => i32);
        println!("  objeto {name}: {} {}", status >= 0, made != 0);
        made
    }
}

unsafe fn objects(document: Object, three: Object) {
    unsafe {
        let stroke = object(three, "stroke", PAINT);
        let mut color = [0.0f32; 4];
        call!(stroke, 9, *mut Color: &mut color => ());
        let mut name = [0u16; 10];
        call!(stroke, 11, *mut u16: name.as_mut_ptr(), u32: 10 => i32);
        let length = call!(stroke, 12 => u32) as usize;
        println!(
            "  pintura {} {color:?} {}",
            call!(stroke, 7 => u32),
            String::from_utf16_lossy(&name[..length])
        );
        let mut owner = 0;
        call!(stroke, 4, *mut u64: &mut owner => ());
        println!("  de {}", told(owner));
        call!(stroke, 6, u32: 1 => i32);
        call!(stroke, 8, *const Color: &[0.0, 1.0, 0.0, 1.0] => i32);
        println!("  ahora {:?}", pod::<4>(three, "stroke", 1));
        release(stroke);

        let dashes = object(three, "stroke-dasharray", DASHES);
        let mut all = [(0.0f32, 9u32); 3];
        let count = call!(dashes, 11 => u32);
        call!(dashes, 9, *mut (f32, u32): all.as_mut_ptr(), u32: 3, u32: 0 => i32);
        println!("  rayas {count} {all:?}");
        release(dashes);

        let path = object(three, "d", PATH);
        let (count, numbers) = (call!(path, 13 => u32), call!(path, 9 => u32));
        let mut commands = vec![9u32; count as usize];
        let mut all = vec![0.0f32; numbers as usize];
        call!(path, 12, *mut u32: commands.as_mut_ptr(), u32: count, u32: 0 => i32);
        call!(path, 8, *mut f32: all.as_mut_ptr(), u32: numbers, u32: 0 => i32);
        println!("  camino {commands:?} {all:?}");
        let geometry = make!(path, 14, u32: 1);
        let mut bounds = [0.0f32; 4];
        call!(geometry, 4, u64: 0, *mut Rect: &mut bounds => i32);
        println!("  ocupa {bounds:?}");
        release(geometry);
        release(path);

        let four = found(document, "cuatro");
        let points = object(four, "points", POINTS);
        let mut all = [[0.0f32; 2]; 2];
        let count = call!(points, 9 => u32);
        call!(points, 8, *mut Point: all.as_mut_ptr(), u32: 2, u32: 0 => i32);
        println!("  puntos {count} {all:?}");
        let outside = call!(points, 8, *mut Point: all.as_mut_ptr(), u32: 2, u32: 1 => i32);
        println!("  de más {}", outside >= 0);
        let nothing = object(four, "stroke", PAINT);
        for object in [nothing, points, four] {
            if object != 0 {
                release(object);
            }
        }
        let new = make!(document, 11, u32: 1, *const Color: &[1.0, 0.0, 0.0, 1.0], u64: 0);
        let four = found(document, "cuatro");
        let name = wide("fill");
        let set = || call!(four, 27, *const u16: name.as_ptr(), u64: new => i32) >= 0;
        println!("  poner {} y otra vez {}", set(), set());
        println!("  puesto {:?}", pod::<4>(four, "fill", 1));
        let set = call!(three, 27, *const u16: name.as_ptr(), u64: new => i32) >= 0;
        println!("  y a otro {set}");
        release(new);
        release(four);
    }
}

unsafe fn changes(context: Object, document: Object, root: Object, one: Object, two: Object) {
    unsafe {
        let set = set_string(one, "fill", 0, "lime");
        println!("  escribir {set} {:?}", pod::<4>(one, "fill", 1));
        println!("  mal escrito {}", set_string(one, "fill", 0, "verdoso"));
        println!("  otro nombre {}", set_string(one, "raro", 0, "1"));
        println!(
            "  a otro {} {:?}",
            set_string(one, "fill", 1, "grad"),
            string(one, "fill", 1)
        );
        let value = 7.5f32;
        let status = call!(one, 28, *const u16: wide("x").as_ptr(), u32: 0,
            *const f32: &value, u32: 4 => i32);
        println!("  número {} {:?}", status >= 0, pod::<1>(one, "x", 0));
        let status = call!(one, 28, *const u16: wide("x").as_ptr(), u32: 0,
            *const f32: &value, u32: 8 => i32);
        println!("  de otro tamaño {}", status >= 0);
        let name = wide("x");
        let remove = || call!(one, 23, *const u16: name.as_ptr() => i32) >= 0;
        println!("  quitar {} y otra vez {}", remove(), remove());

        // Two goes before one, and a new one at the end.
        let group = found(document, "grupo");
        println!(
            "  mover {}",
            call!(group, 14, u64: two, u64: one => i32) >= 0
        );
        let mut first = 0;
        call!(group, 10, *mut u64: &mut first => ());
        println!("  primero {}", told(first));
        println!("  dentro de sí {}", call!(group, 15, u64: root => i32) >= 0);
        let mut made = 0;
        let status = call!(group, 17, u64: two => i32);
        println!("  sacar {}", status >= 0);
        let mut parent = 9;
        call!(two, 8, *mut u64: &mut parent => ());
        println!("  sin nadie {}", told(parent));
        let status =
            call!(group, 18, *const u16: wide("rect").as_ptr(), *mut u64: &mut made => i32);
        println!("  nuevo {}", status >= 0 && made != 0);
        if made != 0 {
            release(made);
        }
        release(group);

        let text = format!(r#"{START}><rect id="nuevo" width="9"/></svg>"#);
        let stream = stream(text.as_bytes());
        let mut loose = 0;
        let status = call!(document, 10, u64: stream, *mut u64: &mut loose => i32);
        println!(
            "  leer otro {} {}",
            status >= 0,
            told(found(document, "nuevo"))
        );
        release(stream);
        if loose != 0 {
            println!("  añadirlo {}", call!(root, 15, u64: loose => i32) >= 0);
            println!("  ya está {}", told(found(document, "nuevo")));
            release(loose);
        }

        let stream = self::stream(b"");
        let status = call!(document, 9, u64: stream, u64: 0 => i32);
        let mut place = 0;
        call!(stream, 5, i64: 0, u32: 0, *mut u64: &mut place => i32);
        let mut bytes = vec![0u8; 8192];
        let mut count = 0;
        call!(stream, 3, *mut u8: bytes.as_mut_ptr(), u32: 8192, *mut u32: &mut count => i32);
        release(stream);
        let again = self::document(context, &bytes[..count as usize]);
        println!(
            "  guardar {} y volver a leer {}",
            status >= 0,
            again.is_ok()
        );
        if let Ok(again) = again {
            println!("  con lo mismo {}", told(found(again, "cuatro")));
            release(again);
        }
        let text = String::from_utf8_lossy(&bytes[..count as usize]);
        println!("{}", text.replace("\r\n", "\n"));
        println!(
            "  líneas de Windows {}",
            text.lines().count() == text.matches("\r\n").count() + 1
        );
    }
}

const TAGS: [&str; 26] = [
    "svg",
    "g",
    "defs",
    "use",
    "title",
    "desc",
    "path",
    "rect",
    "circle",
    "ellipse",
    "line",
    "polyline",
    "polygon",
    "image",
    "linearGradient",
    "radialGradient",
    "stop",
    "clipPath",
    "text",
    "a",
    "symbol",
    "switch",
    "style",
    "mask",
    "pattern",
    "raro",
];

/// Attributes and a value that suits each one.
const NAMES: [(&str, &str); 68] = [
    ("id", "a"),
    ("class", "a"),
    ("style", "fill:red"),
    ("lang", "es"),
    ("xml:space", "default"),
    ("x", "1"),
    ("y", "1"),
    ("width", "1"),
    ("height", "1"),
    ("rx", "1"),
    ("ry", "1"),
    ("cx", "1"),
    ("cy", "1"),
    ("r", "1"),
    ("fx", "1"),
    ("fy", "1"),
    ("fr", "1"),
    ("x1", "1"),
    ("y1", "1"),
    ("x2", "1"),
    ("y2", "1"),
    ("d", "M1 1"),
    ("points", "1 1"),
    ("pathLength", "1"),
    ("href", "#a"),
    ("xlink:href", "#a"),
    ("viewBox", "0 0 1 1"),
    ("preserveAspectRatio", "none"),
    ("version", "1.1"),
    ("baseProfile", "tiny"),
    ("transform", "scale(2)"),
    ("gradientTransform", "scale(2)"),
    ("gradientUnits", "userSpaceOnUse"),
    ("spreadMethod", "pad"),
    ("offset", "1"),
    ("clipPathUnits", "userSpaceOnUse"),
    ("color", "red"),
    ("fill", "red"),
    ("fill-opacity", "1"),
    ("fill-rule", "nonzero"),
    ("stroke", "red"),
    ("stroke-opacity", "1"),
    ("stroke-width", "1"),
    ("stroke-dasharray", "1"),
    ("stroke-dashoffset", "1"),
    ("stroke-linecap", "butt"),
    ("stroke-linejoin", "miter"),
    ("stroke-miterlimit", "4"),
    ("opacity", "1"),
    ("display", "none"),
    ("visibility", "hidden"),
    ("overflow", "hidden"),
    ("clip", "auto"),
    ("clip-path", "url(#a)"),
    ("clip-rule", "nonzero"),
    ("stop-color", "red"),
    ("stop-opacity", "1"),
    ("mask", "none"),
    ("filter", "none"),
    ("vector-effect", "none"),
    ("paint-order", "normal"),
    ("font-size", "1"),
    ("shape-rendering", "auto"),
    ("color-interpolation", "sRGB"),
    ("enable-background", "new"),
    ("image-rendering", "auto"),
    ("pointer-events", "none"),
    ("raro", "1"),
];

/// Which elements there are, what can go inside them and what each one can say.
unsafe fn names(context: Object) {
    unsafe {
        let document = document(context, format!("{START}/>").as_bytes()).expect("documento");
        for tag in TAGS {
            let mut root = 0;
            call!(document, 7, *mut u64: &mut root => ());
            let create = |parent: Object, tag: &str| {
                let mut made = 0;
                let tag = wide(tag);
                let status =
                    call!(parent, 18, *const u16: tag.as_ptr(), *mut u64: &mut made => i32);
                (status >= 0).then_some(made)
            };
            let Some(own) = create(root, tag) else {
                println!("  {tag}: no se crea");
                release(root);
                continue;
            };
            let said: Vec<&str> = NAMES
                .into_iter()
                .filter(|(name, value)| set_string(own, name, 0, value))
                .map(|(name, _)| name)
                .collect();
            let inside: Vec<&str> = TAGS
                .into_iter()
                .filter(|tag| create(own, tag).map(release).is_some())
                .collect();
            println!("  {tag}: dice {said:?}, tiene {inside:?}");
            release(own);
            release(root);
        }
        release(document);
    }
}

/// How each value is kept.
unsafe fn kept(context: Object) {
    const ALL: [(&str, &str); 80] = [
        ("fill", "red"),
        ("fill", "RED"),
        ("fill", "#abc"),
        ("fill", "rgb(1,2,3)"),
        ("fill", "rgb(10%, 20%, 30%)"),
        ("fill", "rgb( 300 , -5 , 1.5 )"),
        ("fill", "none"),
        ("fill", "currentColor"),
        ("fill", "currentcolor"),
        ("fill", "url(#a)"),
        ("fill", "url(#a) none"),
        ("fill", "url(#a) currentColor"),
        ("fill", "url('#a')"),
        ("fill", " red "),
        ("fill", "inherit"),
        ("fill", ""),
        ("stroke-width", "3px"),
        ("stroke-width", "1em"),
        ("stroke-width", "1ex"),
        ("stroke-width", "2pt"),
        ("stroke-width", "1mm"),
        ("stroke-width", "50%"),
        ("stroke-width", "-1"),
        ("stroke-width", "1e1"),
        ("stroke-width", ".5"),
        ("stroke-width", "0.1"),
        ("stroke-width", "3 px"),
        ("stroke-width", "1rem"),
        ("stroke-width", "inherit"),
        ("stroke-miterlimit", "0.5"),
        ("opacity", "2"),
        ("opacity", "50%"),
        ("opacity", "-1"),
        ("stroke-dasharray", "none"),
        ("stroke-dasharray", "1,2 , 3px"),
        ("stroke-dasharray", "1 -2"),
        (
            "d",
            "M1 2l3-4H5V6h7v8C1 2 3 4 5 6c1 2 3 4 5 6S1 2 3 4s1 2 3 4Q1 2 3 4q1 2 3 4T1 2t1 2A1 2 3 0 1 4 5a1 2 3 104 5z",
        ),
        ("d", "m1 2 3 4 5 6"),
        ("d", "M1 2 L3"),
        ("d", "L1 2"),
        ("d", ""),
        ("d", "M1.5.5-1e2 3"),
        ("transform", "translate(1)"),
        ("transform", "translate(1,2) scale(2)"),
        ("transform", "rotate(90)"),
        ("transform", "rotate(90 1 2)"),
        ("transform", "scale(2"),
        ("transform", ""),
        ("transform", "matrix(1,0,0,1,0.5,0)"),
        ("visibility", "collapse"),
        ("display", "block"),
        ("fill-rule", "nonzero"),
        ("fill-rule", "Nonzero"),
        ("stroke-linejoin", "miter"),
        ("clip-path", "url(#a)"),
        ("clip-path", "none"),
        ("id", "a b"),
        ("stroke-dashoffset", "-3"),
        ("fill", "rgb(300,0,0)"),
        ("fill", "rgb(-5,0,0)"),
        ("fill", "rgb(1.5,0,0)"),
        ("fill", "rgb(110%,0%,0%)"),
        ("fill", "rgb(1 2 3)"),
        ("fill", "rgb(10%,2,3)"),
        ("fill", "rgb(1,2)"),
        ("fill", "RGB(1,2,3)"),
        ("fill", "#ABCD"),
        ("fill", "url(#a"),
        ("fill", "url( #a )"),
        ("fill", "url(#a) azul"),
        ("fill", "url(#a) inherit"),
        ("stroke-width", "1pc"),
        ("stroke-width", "1PX"),
        ("stroke-width", "123456.78"),
        ("stroke-width", "0.00001"),
        ("stroke-width", "1234567"),
        ("stroke-linejoin", "arcs"),
        ("stop-color", "currentColor"),
        ("transform", "translate(1,2),scale(2)"),
        ("d", "M1 2 3 4z5 6"),
    ];
    unsafe {
        let text = format!(r#"{START}><path id="a"/></svg>"#);
        let document = document(context, text.as_bytes()).expect("documento");
        for (name, value) in ALL {
            let own = found(document, "a");
            let is_set = set_string(own, name, 0, value);
            println!("  {name} «{value}»: {is_set} {:?}", string(own, name, 0));
            call!(own, 23, *const u16: wide(name).as_ptr() => i32);
            set_string(own, "id", 0, "a");
            release(own);
        }
        let text = format!(
            r##"{START} viewBox="0,0 5.5 6" preserveAspectRatio="xMidYMid" overflow="scroll">
            <svg id="a" viewBox="0 0 -1 1" preserveAspectRatio="defer xMinYMin slice"/>
            <linearGradient id="b" xlink:href="#a" href="#c" x1="1%"/><linearGradient><stop id="c" offset="50%"/></linearGradient>
            <polygon id="d" points="1 2 3"/><clipPath id="e" clipPathUnits="raro"/></svg>"##
        );
        let document_2 = self::document(context, text.as_bytes()).expect("documento");
        for (id, names) in [
            ("a", &["viewBox", "preserveAspectRatio"][..]),
            ("b", &["xlink:href", "href", "x1", "x2"]),
            ("c", &["offset"]),
            ("d", &["points"]),
            ("e", &["clipPathUnits"]),
        ] {
            let own = found(document_2, id);
            for name in names {
                let all = [string(own, name, 0), string(own, name, 1)];
                println!("  {id} {name}: {all:?}");
            }
            if id == "b" {
                let other = set_string(own, "xlink:href", 1, "d");
                println!("  otro {other} {:?}", string(own, "xlink:href", 0));
            }
            release(own);
        }
        let mut root = 0;
        call!(document_2, 7, *mut u64: &mut root => ());
        for name in ["viewBox", "preserveAspectRatio", "overflow"] {
            println!("  raíz {name}: {:?}", string(root, name, 0));
        }
        release(root);
        release(document_2);
        release(document);
    }
}

/// Pieces of an image, with and without a color.
unsafe fn sprites(board: &Board, context: Object) {
    unsafe {
        let pixels = [
            [0xFFFF_0000; 4],
            [0xFF00_FF00; 4],
            [0xFF00_00FF; 4],
            [0xFFFF_FFFF; 4],
        ];
        let bitmap = board.bitmap(4, 4, pixels.as_flattened());
        let batch = make!(context, 106);
        let areas = [
            [0.0f32, 0.0, 20.0, 20.0],
            [30.0, 0.0, 50.0, 20.0],
            [0.0, 30.0, 20.0, 50.0],
        ];
        let parts = [[0u32, 0, 4, 1], [0, 2, 4, 3], [0, 3, 4, 4]];
        let status = call!(batch, 4, u32: 3, *const Rect: areas.as_ptr(),
            *const [u32; 4]: parts.as_ptr(), u64: 0, u64: 0, u32: 16, u32: 16, u32: 0, u32: 0
            => i32);
        println!("  añadidos {} {}", status >= 0, call!(batch, 7 => u32));
        let color: Color = [0.0, 0.5, 0.0, 1.0];
        let matrix: Matrix = [1.0, 0.0, 0.0, 1.0, 50.0, 0.0];
        let status = call!(batch, 5, u32: 2, u32: 1, u64: 0, u64: 0, *const Color: &color,
            *const Matrix: &matrix, u32: 0, u32: 0, u32: 0, u32: 0 => i32);
        println!("  cambiado {}", status >= 0);
        board.show(
            "trozos",
            WHITE,
            &[(10, 10), (40, 10), (10, 40), (60, 40)],
            |_| {
                // Sprites do not go with smoothed edges.
                call!(context, 32, u32: 1 => ());
                call!(context, 107, u64: batch, u32: 0, u32: 3, u64: bitmap, u32: 0, u32: 0 => ());
                call!(context, 32, u32: 0 => ());
            },
        );
        release(batch);
        release(bitmap);
    }
}

pub fn run(factory: Object) {
    let board = Board::new(factory, SIDE, SIDE);
    let context = ask(board.context, &id(CONTEXT_5)).expect("sin ID2D1DeviceContext5");
    unsafe {
        drawings(&board, context);
        whole(&board, context);
        elements(context);
        names(context);
        kept(context);
        sprites(&board, context);
    }
    release(context);
}
