//! The second version of the text interfaces (`ITextDocument2` and its own).

use super::*;
use std::cell::Cell;

/// `IID_ITextDocument2` and the ones that follow.
fn interface_2(last: u8) -> [u8; 16] {
    let mut id = [
        0xE0, 0xF5, 0x41, 0xC2, 0x06, 0x72, 0xD8, 0x11, 0xA2, 0xC7, 0x00, 0xA0, 0xD1, 0xD6, 0xC6,
        0xB3,
    ];
    id[0] = 0xE0 + last;
    id
}

impl Com {
    fn get_2(&self, index: usize) -> (i32, i32, i32) {
        let (mut one, mut two) = (-77, -77);
        let result = call!(self, index, &mut one => *mut i32, &mut two => *mut i32);
        (result, one, two)
    }

    fn put_2(&self, index: usize, one: i32, two: i32) -> i32 {
        call!(self, index, one => i32, two => i32)
    }

    /// A property by its number.
    fn property(&self, index: usize, kind: i32) -> String {
        let mut value = -77;
        let result = call!(self, index, kind => i32, &mut value => *mut i32);
        format!("{}{}", number(value), code(result))
    }

    fn object_2(&self, name: &str, index: usize) -> Com {
        let mut new = 0;
        let result = call!(self, index, &mut new => *mut u64);
        println!("  {name}: {result:#x} {}", new != 0);
        Com(new)
    }
}

fn read(name: &str, value: (i32, i32)) {
    println!("  {name}: {}{}", number(value.1), code(value.0));
}

impl Document {
    fn second(&self) -> Com {
        let (result, new) = self.object.query(interface_2(0));
        println!("  ITextDocument2: {result:#x} {}", new.0 == self.object.0);
        new
    }

    fn range_2(&self, from: i32, to: i32) -> Com {
        let mut new = 0;
        let result = call!(self.object, 53, from => i32, to => i32, &mut new => *mut u64);
        if result != 0 {
            println!("  sin trozo {from} {to}: {result:#x}");
        }
        Com(new)
    }
}

pub fn document() {
    let one = Document::new(SAMPLE);
    let text = one.second();
    for (name, index) in [
        ("cursor", 26),
        ("lenguas de oriente", 33),
        ("avisos", 36),
        ("tipografía", 40),
        ("versión", 41),
        ("fórmulas", 63),
    ] {
        read(name, text.get(index));
    }
    let mut window = 0u64;
    let result = call!(text, 42, &mut window => *mut u64);
    println!("  ventana: {result:#x} {}", window == one.rich.0);
    for (name, index) in [
        ("pantallas", 28),
        ("letra normal", 29),
        ("párrafo normal", 31),
        ("elegido", 38),
        ("historias", 39),
        ("historia activa", 65),
        ("la principal", 67),
        ("una nueva", 68),
    ] {
        text.object_2(name, index);
    }
    for kind in [0, 1, 2, 3, 4, 127] {
        let mut new = 0;
        let result = call!(text, 69, kind => i32, &mut new => *mut u64);
        println!("  historia {kind}: {result:#x} {}", new != 0);
        Com(new);
    }
    let mut calls = 0;
    let result = call!(text, 45, &mut calls => *mut u64);
    let back = call!(text, 55, calls => u64);
    println!("  llamadas: {result:#x} {} {back:#x}", calls != 0);
    let mut over = -77;
    for count in [0, 5, 1000, 40000] {
        let result = call!(text, 44, count => i32, &mut over => *mut i32);
        println!("  caben {count}: {result:#x} {over}");
    }
    for kind in [0, 1, 0x20, 0x100] {
        let mut area = [-77; 4];
        let [a, b, c, d] = &mut area;
        let result = call!(text, 46, kind => i32, a => *mut i32, b => *mut i32,
            c => *mut i32, d => *mut i32);
        println!(
            "  área {kind:#x}: {result:#x} {:?}",
            [area[2] - area[0], area[3] - area[1]]
        );
    }
    for index in [0, 1, 2, 15, 16, 17] {
        println!("  color de efecto {index}: {}", text.property(47, index));
    }
    println!("  cambiar color: {:#x}", text.put_2(57, 1, 0x12_3456));
    println!("  color de efecto 1: {}", text.property(47, 1));
    for kind in [
        0,
        3,
        125,
        126,
        127,
        129,
        130,
        131,
        132,
        133,
        134,
        135,
        136,
        137,
        138,
        139,
        140,
        141,
        142,
        143,
        144,
        0x4000_0001,
    ] {
        let value = text.property(50, kind);
        // The process number changes every time.
        let value = if kind == 0x4000_0001 {
            "…".into()
        } else {
            value
        };
        println!("  propiedad {kind}: {value}");
    }
    for (kind, value) in [(140, 7), (141, 1), (138, 1), (0, 1)] {
        let result = text.put_2(58, kind, value);
        println!("  poner {kind}: {result:#x} {}", text.property(50, kind));
    }
    for (value, mask) in [(1, 1), (2, 2), (0, 1), (0x10, 0x10), (0, -1)] {
        let result = text.put_2(59, value, mask);
        println!(
            "  tipografía {value} {mask}: {result:#x} {:?}",
            text.get(40)
        );
    }
    for value in [1, 0, 2, 5] {
        println!(
            "  cursor {value}: {:#x} {:?}",
            text.put(27, value),
            text.get(26)
        );
    }
    for value in [0, 1, -1, 5] {
        println!(
            "  avisar {value}: {:#x} {:?}",
            text.put(37, value),
            text.get(36)
        );
    }
    println!("  actualizar: {:#x}", text.put(61, 0));
    println!("  dibujar: {:#x}", call!(text, 62));
    println!("  avisa: {:#x}", text.put(52, 0));
    println!("  escribiendo: {:#x}", text.put(35, 0));
}

pub fn defaults() {
    let one = Document::new("uno\rdos");
    let text = one.second();
    let (font, para) = (text.object(29), text.object(31));
    println!(
        "  letra: {:?} {:?} {:?}",
        font.get_text(36),
        font.get_real(46),
        font.get(20)
    );
    println!("  párrafo: {:?} {:?}", para.get(14), para.get_real(44));
    println!("  negrita: {:#x} {:?}", font.put(21, -1), font.get(20));
    println!("  en el texto: {:?}", one.range(0, 3).font().get(20));
    println!("  de nuevo: {:?}", text.object(29).get(20));
    let copy = font.object_2("copia", 79);
    println!(
        "  tamaño: {:#x} {:?}",
        copy.put_real(47, 20.0),
        copy.get_real(46)
    );
    println!("  poner: {:#x}", text.put_object(30, &copy));
    println!(
        "  de nuevo: {:?} {:?}",
        text.object(29).get_real(46),
        text.object(29).get(20)
    );
    println!("  en el texto: {:?}", one.range(0, 3).font().get_real(46));
    let copy = para.object_2("copia", 56);
    println!("  centrado: {:#x} {:?}", copy.put(15, 1), copy.get(14));
    println!("  poner: {:#x}", text.put_object(32, &copy));
    println!("  de nuevo: {:?}", text.object(31).get(14));
    println!("  en el texto: {:?}", one.range(0, 3).para().get(14));
}

pub fn ranges() {
    let one = Document::new(SAMPLE);
    let text = one.second();
    let range = one.range_2(4, 7);
    for (name, id) in [("ITextRange2", 2), ("ITextSelection2", 1)] {
        println!("  {name}: {:#x}", range.query(interface_2(id)).0);
        let chosen = text.object(38);
        println!("  {name}: {:#x}", chosen.query(interface_2(id)).0);
    }
    for (name, index) in [
        ("letras", 68),
        ("cuenta", 71),
        ("hacia dónde", 77),
        ("primer párrafo", 82),
        ("flags", 58),
        ("tipo", 60),
    ] {
        read(name, range.get(index));
    }
    range.object_2("celdas", 69);
    range.object_2("columna", 70);
    range.object_2("tabla", 83);
    range.object_2("copia", 72).show("copia");
    range.object_2("con formato", 75).show("con formato");
    range.object_2("letra", 73);
    range.object_2("párrafo", 79);
    println!("  enlace: {:?}", range.get_text(84));
    for from in [0, 33, 34, 40, 200] {
        read("primer párrafo", one.range_2(from, from).get(82));
    }
    for value in [0, 1, 2, 3, 4, 5] {
        println!(
            "  hacia {value}: {:#x} {:?}",
            range.put(78, value),
            range.get(77)
        );
    }
    for at in [0, 1, -1, 2, 3, 4, -4, -5, 100, -100] {
        let mut letter = -77;
        let result = call!(range, 90, &mut letter => *mut i32, at => i32);
        println!("  letra {at}: {result:#x} {letter}");
    }
    println!("  inicial: {:?}", range.get_2(91));
    println!("  poner inicial: {:#x}", range.put_2(101, 2, 0));
    let mut area = [-77; 5];
    for kind in [0, 0x100, 0x20, 8] {
        let [a, b, c, d, e] = &mut area;
        let result = call!(range, 94, kind => i32, a => *mut i32, b => *mut i32,
            c => *mut i32, d => *mut i32, e => *mut i32);
        println!(
            "  rectángulo {kind:#x}: {result:#x} {} {} {}",
            area[2] - area[0],
            area[3] - area[1],
            area[4]
        );
    }
    let mut data = [-77; 9];
    let [a, b, c, d, e, f, g, h, i] = &mut data;
    let result = call!(range, 92, a => *mut i32, b => *mut i32, c => *mut i32, d => *mut i32,
        e => *mut i32, f => *mut i32, g => *mut i32, h => *mut i32, i => *mut i32);
    println!("  objeto: {result:#x} {data:?}");
    for kind in [0, 1, 2059] {
        println!("  propiedad {kind}: {}", range.property(93, kind));
    }
    println!("  poner propiedad: {:#x}", range.put_2(102, 593, 1));
}

pub fn texts() {
    let one = Document::new(SAMPLE);
    one.second();
    let range = one.range_2(29, 38);
    for flags in [0, 1, 2, 4, 8, 0x20, 0x40, 0x80, 0x400] {
        let mut text = null_mut();
        let result = call!(range, 96, flags => i32, &mut text => *mut *mut u16);
        // SAFETY: it is a text that already belongs here.
        let text = (!text.is_null()).then(|| unsafe { take_text(text) });
        println!("  leer {flags:#x}: {result:#x} {text:?}");
    }
    let end = one.range_2(80, 200);
    for flags in [0, 2, 8] {
        let mut text = null_mut();
        let result = call!(end, 96, flags => i32, &mut text => *mut *mut u16);
        // SAFETY: it is a text that already belongs here.
        let text = (!text.is_null()).then(|| unsafe { take_text(text) });
        println!("  final {flags:#x}: {result:#x} {text:?}");
    }
    let one = Document::new("abc");
    for (flags, new) in [
        (0, "uno"),
        (1, "a\r\nb"),
        (4, "cuatro"),
        (0x10, "x"),
        (0x20, "y"),
        (0x2000, "{\\rtf1 un \\b dos}"),
    ] {
        let range = one.range_2(1, 2);
        let new = bstr(new);
        let result = call!(range, 103, flags => i32, new => *mut u16);
        // SAFETY: the text belongs here.
        unsafe { SysFreeString(new) };
        println!(
            "  escribir {flags:#x}: {result:#x} {:?} {:?}",
            one.rich.raw(),
            range.place()
        );
        one.rich.set("abc");
    }
    for (text, from, to) in [
        ("vale 41", 5, 7),
        ("vale 41", 7, 7),
        ("vale U+E1", 9, 9),
        ("1F600", 5, 5),
        ("nada", 4, 4),
        ("x110000", 7, 7),
    ] {
        one.rich.set(text);
        let range = one.range_2(from, to);
        let result = call!(range, 97);
        println!(
            "  de número {text}: {result:#x} {:?} {:?}",
            one.rich.raw(),
            range.place()
        );
        let result = call!(range, 104);
        println!(
            "  a número: {result:#x} {:?} {:?}",
            one.rich.raw(),
            range.place()
        );
    }
}

pub fn links() {
    let one = Document::new("ver la página de hoy");
    one.second();
    let range = one.range_2(7, 13);
    for text in ["http://uno.es", "\"http://uno.es\""] {
        println!(
            "  poner {text}: {:#x} {:?}",
            range.put_text(85, text),
            one.rich.raw()
        );
        println!("  trozo: {:?} {:?}", range.place(), range.text());
        println!("  leer: {:?}", range.get_text(84));
        println!("  es un enlace: {:?}", range.object(73).get(81));
    }
    println!("  delante: {:?}", one.range_2(0, 2).get_text(84));
    println!(
        "  poner nada: {:#x} {:?}",
        range.put_text(85, ""),
        one.rich.raw()
    );
}

pub fn searches() {
    let one = Document::new("uno dos uno tres uno UNO unos");
    let text = one.second();
    let wanted = one.range_2(0, 3);
    for (from, to, count, flags) in [
        (4, 4, 0x3FFF_FFFF, 0),
        (4, 4, 0x3FFF_FFFF, 4),
        (12, 12, 0x3FFF_FFFF, 2),
        (12, 12, -0x3FFF_FFFF, 0),
        (0, 29, 0, 0),
        (4, 7, 0, 0),
        (4, 4, 3, 0),
    ] {
        let range = one.range_2(from, to);
        let mut found = -77;
        let result = call!(range, 89, wanted.0 => u64, count => i32, flags => i32,
            &mut found => *mut i32);
        println!(
            "  {from} {to} {count} {flags}: {result:#x} {found} {:?}",
            range.place()
        );
    }
    let chosen = text.object(38);
    chosen.set(0, 3);
    read("cuenta", chosen.get(71));
}

/// Which values each thing about a letter is tested with.
const LETTER: [(&str, usize, &[i32]); 17] = [
    ("ligaduras", 63, &[-1, 0, -9_999_998, 5]),
    ("hueco con letras", 65, &[-1, 0]),
    ("hueco con números", 67, &[-1, 0]),
    ("hueco con paréntesis", 69, &[-1, 0]),
    ("juego de letras", 71, &[1, 8, 0]),
    ("comprimir", 73, &[1, 2, 3, 0]),
    ("dato", 75, &[5, 0]),
    ("doble tachado", 77, &[-1, -9_999_998, 1]),
    ("fórmula", 82, &[-1, 0]),
    ("ancho por pares", 84, &[-1, 0]),
    ("ancho del espacio", 86, &[-1, 0]),
    ("números antiguos", 88, &[-1, 0]),
    ("encima", 90, &[-1, 0]),
    ("alto", 92, &[1, 2, 0]),
    ("escala", 94, &[150, 100, 0, 1000]),
    ("subrayado", 98, &[1, 2, 3, 0]),
    ("negrita", 20, &[-1, 0]),
];

pub fn fonts() {
    let one = Document::new("uno dos tres");
    one.second();
    let font = one.range_2(4, 7).object(73);
    for (name, id) in [("ITextFont2", 3), ("ITextFont", 0)] {
        let id = if id == 0 {
            interface(3)
        } else {
            interface_2(id)
        };
        println!("  {name}: {:#x}", font.query(id).0);
    }
    read("enlace", font.get(81));
    for (name, index, values) in LETTER {
        read(name, font.get(index));
        for &value in values {
            let result = font.put(index + 1, value);
            read(&format!("  {name} {value}, {result:#x}"), font.get(index));
        }
    }
    println!("  hueco: {:?}", font.get_real(96));
    println!(
        "  poner hueco: {:#x} {:?}",
        font.put_real(97, 2.0),
        font.get_real(96)
    );
    let all = |name: &str, font: &Com| {
        for index in [100, 101] {
            let (result, value, mask) = font.get_2(index);
            println!("  {name} {index}: {result:#x} {value:#x} {mask:#x}");
        }
    };
    let font = one.range_2(0, 3).object(73);
    all("efectos", &font);
    println!("  poner: {:#x}", font.put_2(105, 3, 7));
    all("puestos", &font);
    println!("  negrita: {:?} {:?}", font.get(20), font.get(30));
    all("varios", &one.range_2(0, 9).object(73));
    for kind in [0, 1, 0x331, 0x340] {
        println!("  propiedad {kind:#x}: {}", font.property(102, kind));
        println!(
            "  poner: {:#x} {}",
            font.put_2(107, kind, 1),
            font.property(102, kind)
        );
    }
    for index in [0, 1] {
        let (mut kind, mut value) = (-77, -77);
        let result = call!(font, 103, index => i32, &mut kind => *mut i32,
            &mut value => *mut i32);
        println!("  propiedad número {index}: {result:#x} {kind} {value}");
    }
}

pub fn paragraphs() {
    let one = Document::new("uno\rdos\rtres");
    one.second();
    let para = one.range_2(4, 7).object(79);
    println!("  ITextPara2: {:#x}", para.query(interface_2(4)).0);
    para.object_2("bordes", 55);
    for (name, index, values) in [
        ("altura", 58, &[1, 2, 3, 4, 5, 0][..]),
        ("puntuación fuera", 60, &[-1, 0]),
        ("cuadrícula", 62, &[-1, 0]),
        ("recortar", 64, &[-1, 0]),
    ] {
        read(name, para.get(index));
        for &value in values {
            let result = para.put(index + 1, value);
            read(&format!("  {name} {value}, {result:#x}"), para.get(index));
        }
    }
    let show = |name: &str, para: &Com| {
        let (result, value, mask) = para.get_2(66);
        println!("  {name}: {result:#x} {value:#x} {mask:#x}");
    };
    show("efectos", &para);
    println!("  poner: {:#x}", para.put_2(69, 0xA, 0xE));
    show("puestos", &para);
    show("varios", &one.range_2(0, 7).object(79));
    println!("  junto: {:?} {:?}", para.get(19), para.get(21));
    for kind in [0, 1] {
        println!("  propiedad {kind}: {}", para.property(67, kind));
        println!(
            "  poner: {:#x} {}",
            para.put_2(70, kind, 2),
            para.property(67, kind)
        );
    }
}

/// What is not implemented on Windows and is here.
pub fn own() {
    let one = Document::new("uno dos");
    let font = one.range_2(0, 3).object(73);
    font.put(21, -1);
    let copy = font.object(79);
    let is_same = |one: &Com, index: usize, other: &Com| {
        let mut same = -77;
        call!(one, index, other.0 => u64, &mut same => *mut i32);
        same
    };
    let same = is_same(&font, 104, &copy);
    copy.put(21, 0);
    let other = is_same(&font, 104, &copy);
    font.put_object(80, &copy);
    println!("modelo: letra {same} {other} {:?}", font.get(20));
    let para = one.range_2(0, 3).object(79);
    let copy = para.object(56);
    let same = is_same(&para, 68, &copy);
    copy.put(15, 2);
    let other = is_same(&para, 68, &copy);
    para.put_object(57, &copy);
    println!("modelo: párrafo {same} {other} {:?}", para.get(14));
    let stories = one.object.object(39);
    let mut new = 0;
    let result = call!(stories, 10, 1 => i32, &mut new => *mut u64);
    println!("modelo: historia {result:#x} {:?}", Com(new).text());
}

/// Which way an edge goes when something is typed right at it.
pub fn gravity() {
    for value in 0..4 {
        for at in [4, 7] {
            let one = Document::new("uno dos tres");
            one.second();
            let range = one.range_2(4, 7);
            let empty = one.range_2(at, at);
            range.put(78, value);
            empty.put(78, value);
            one.range_2(at, at).put_text(8, "xx");
            println!("  {value} en {at}: {:?} {:?}", range.place(), empty.place());
        }
    }
    let one = Document::new("uno dos tres");
    let text = one.second();
    let range = one.range_2(4, 7);
    for index in 61..65 {
        let mut moved = -77;
        let result = call!(range, index, 1 => i32, 1 => i32, 0 => i32, &mut moved => *mut i32);
        println!("  mover {index}: {result:#x} {:?}", range.place());
    }
    println!(
        "  escribir: {:#x} {:?}",
        range.put_text(67, "a"),
        one.rich.raw()
    );
    println!("  opciones: {:#x}", range.put(59, 0));
    let font = one.range_2(0, 3).object(73);
    font.put(93, 3);
    println!(
        "  alto: {:?} {:?} {:?}",
        font.get_real(40),
        font.get_real(46),
        font.get(56)
    );
    let story = text.object(67);
    for (name, index) in [("activa", 3), ("número", 6), ("tipo", 7)] {
        read(name, story.get(index));
    }
    println!("  poner activa: {:#x}", story.put(4, 1));
    println!("  propiedad: {}", story.property(9, 1));
    let mut new = 0;
    let result = call!(story, 10, 0 => i32, 3 => i32, &mut new => *mut u64);
    println!("  trozo: {result:#x}");
    Com(new).show("trozo");
    let mut held = null_mut();
    let result = call!(story, 11, 0 => i32, &mut held => *mut *mut u16);
    // SAFETY: it is a text that already belongs here.
    let held = (!held.is_null()).then(|| unsafe { take_text(held) });
    println!("  texto: {result:#x} {held:?}");
    let new = bstr("nuevo");
    let result = call!(story, 14, 0 => i32, new => *mut u16);
    // SAFETY: the text belongs here.
    unsafe { SysFreeString(new) };
    println!("  poner texto: {result:#x} {:?}", one.rich.raw());
}

/// The program's `ITextMsgFilter`: it keeps the letters `x` and changes the `y`.
#[repr(C)]
struct Filter {
    table: *const [*const (); 6],
    references: Cell<u32>,
}

unsafe extern "system" fn hold(this: *const Filter) -> u32 {
    // SAFETY: it is the filter of the test.
    let references = unsafe { &(*this).references };
    references.set(references.get() + 1);
    references.get()
}

unsafe extern "system" fn drop_one(this: *const Filter) -> u32 {
    // SAFETY: it is the filter of the test.
    let references = unsafe { &(*this).references };
    references.set(references.get() - 1);
    references.get()
}

unsafe extern "system" fn query(this: *const Filter, _: *const u8, target: *mut u64) -> i32 {
    // SAFETY: the destination is given by the control.
    unsafe {
        hold(this);
        *target = this as u64;
    }
    0
}

extern "system" fn refuse(_: u64) -> i32 {
    0x8000_4002_u32 as i32
}

unsafe extern "system" fn handle(
    _: *const Filter,
    message: *mut u32,
    wparam: *mut u64,
    _: *mut u64,
    answer: *mut u64,
) -> i32 {
    // SAFETY: the pointers are given by the control.
    unsafe {
        if *message != 0x102 {
            return 1;
        }
        if *wparam == b'y' as u64 {
            *wparam = b'z' as u64;
        }
        *answer = 0;
        (*wparam != b'x' as u64) as i32
    }
}

pub fn filters() {
    let table = [
        query as *const (),
        hold as *const (),
        drop_one as *const (),
        refuse as *const (),
        handle as *const (),
        refuse as *const (),
    ];
    let filter = Filter {
        table: &table,
        references: Cell::new(1),
    };
    let one = Document::new("uno");
    let text = one.second();
    let result = call!(text, 43, &filter => *const Filter);
    for letter in b"axy" {
        one.rich.send(0x102, *letter as u64, 0);
    }
    println!("  atender: {result:#x} {:?}", one.rich.raw());
    println!("  guardado: {}", filter.references.get() > 1);
}
