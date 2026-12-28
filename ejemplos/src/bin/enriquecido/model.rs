//! The text object model (`ITextDocument`), with which a program handles it without messages: the
//! document, its ranges, its selection and its formats.

use crate::*;
use std::ptr::{null, null_mut};

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn SysAllocStringLen(text: *const u16, length: u32) -> *mut u16;
    fn SysFreeString(text: *mut u16);
    fn SysStringLen(text: *const u16) -> u32;
}

const UNDEFINED: i32 = -9_999_999;
const TOGGLE: i32 = -9_999_998;
const AUTO_COLOR: i32 = -9_999_997;
const DEFAULT: i32 = -9_999_996;
const SUSPEND: i32 = -9_999_995;
const RESUME: i32 = -9_999_994;
const FORWARD: i32 = 0x3FFF_FFFF;
const BACKWARD: i32 = -FORWARD;

const CHARACTER_UNIT: i32 = 1;
const WORD: i32 = 2;
const PARAGRAPH: i32 = 4;
const LINE: i32 = 5;
const STORY: i32 = 6;
const LETTERS: i32 = 13;
const PARAGRAPHS: i32 = 14;
const UNITS: [(i32, &str); 12] = [
    (CHARACTER_UNIT, "letra"),
    (WORD, "palabra"),
    (3, "frase"),
    (PARAGRAPH, "párrafo"),
    (LINE, "línea"),
    (STORY, "todo"),
    (7, "pantalla"),
    (8, "sección"),
    (11, "ventana"),
    (LETTERS, "letras iguales"),
    (PARAGRAPHS, "párrafos iguales"),
    (16, "objeto"),
];

/// `GUID` of one of the text interfaces.
fn interface(last: u8) -> [u8; 16] {
    let mut id = [
        0xC0, 0x97, 0xC4, 0x8C, 0xDF, 0xA1, 0xCE, 0x11, 0x80, 0x98, 0, 0xAA, 0, 0x47, 0xBE, 0x5D,
    ];
    id[0] = 0xC0 + last;
    id
}

/// `VARIANT`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Value {
    kind: u64,
    data: u64,
    more: u64,
}

impl Value {
    fn number(number: i32) -> Self {
        Self {
            kind: 3,
            data: number as u32 as u64,
            more: 0,
        }
    }

    fn text(text: &str) -> Self {
        Self {
            kind: 8,
            data: bstr(text) as u64,
            more: 0,
        }
    }
}

/// Reads a text whose original is no longer needed.
pub unsafe fn take_text(text: *mut u16) -> String {
    // SAFETY: the caller guarantees it.
    unsafe {
        let units = std::slice::from_raw_parts(text, SysStringLen(text) as usize);
        let read = String::from_utf16_lossy(units);
        SysFreeString(text);
        read
    }
}

fn bstr(text: &str) -> *mut u16 {
    let units: Vec<u16> = text.encode_utf16().collect();
    // SAFETY: the units are valid during the call.
    unsafe { SysAllocStringLen(units.as_ptr(), units.len() as u32) }
}

/// Calls the function with a given number, with the arguments of whatever type they have.
macro_rules! call {
    ($object:expr, $index:expr $(, $argument:expr => $kind:ty)*) => {{
        // SAFETY: the number is that of a function of its interface with those arguments.
        unsafe {
            // One that has no name lives this way until after the call.
            let owner = &$object;
            let object = owner.0;
            let table = *(object as *const *const usize);
            let function = *table.add($index);
            let function: unsafe extern "system" fn(u64 $(, $kind)*) -> i32 =
                std::mem::transmute(function);
            function(object $(, $argument)*)
        }
    }};
}

pub mod second;

/// A reference to an object.
struct Com(u64);

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 != 0 {
            call!(self, 2);
        }
    }
}

/// A result, short if it went well.
fn code(result: i32) -> String {
    match result {
        0 => String::new(),
        1 => " (nada)".into(),
        _ => format!(" {result:#x}"),
    }
}

fn number(value: i32) -> String {
    match value {
        UNDEFINED => "varios".into(),
        AUTO_COLOR => "automático".into(),
        DEFAULT => "normal".into(),
        _ => value.to_string(),
    }
}

impl Com {
    fn query(&self, id: [u8; 16]) -> (i32, Com) {
        let mut new = 0;
        let result = call!(self, 0, id.as_ptr() => *const u8, &mut new => *mut u64);
        (result, Com(new))
    }

    fn get(&self, index: usize) -> (i32, i32) {
        let mut value = -77;
        let result = call!(self, index, &mut value => *mut i32);
        (result, value)
    }

    fn put(&self, index: usize, value: i32) -> i32 {
        call!(self, index, value => i32)
    }

    fn get_real(&self, index: usize) -> (i32, f32) {
        let mut value = -77.0;
        let result = call!(self, index, &mut value => *mut f32);
        (result, value)
    }

    fn put_real(&self, index: usize, value: f32) -> i32 {
        call!(self, index, value => f32)
    }

    fn get_text(&self, index: usize) -> (i32, Option<String>) {
        let mut text = null_mut();
        let result = call!(self, index, &mut text => *mut *mut u16);
        if text.is_null() {
            return (result, None);
        }
        // SAFETY: it is a text that already belongs here.
        (result, Some(unsafe { take_text(text) }))
    }

    fn put_text(&self, index: usize, text: &str) -> i32 {
        let text = bstr(text);
        let result = call!(self, index, text => *mut u16);
        // SAFETY: the text belongs here.
        unsafe { SysFreeString(text) };
        result
    }

    fn object(&self, index: usize) -> Com {
        let mut new = 0;
        let result = call!(self, index, &mut new => *mut u64);
        if result != 0 || new == 0 {
            println!("  sin objeto {index}: {result:#x}");
        }
        Com(new)
    }

    fn put_object(&self, index: usize, object: &Com) -> i32 {
        call!(self, index, object.0 => u64)
    }

    // Trozos.

    fn place(&self) -> (i32, i32) {
        (self.get(14).1, self.get(16).1)
    }

    fn text(&self) -> Option<String> {
        self.get_text(7).1
    }

    fn set(&self, from: i32, to: i32) -> i32 {
        call!(self, 28, from => i32, to => i32)
    }

    fn show(&self, name: &str) {
        let (from, to) = self.place();
        println!("  {name}: {from}..{to} {:?}", self.text());
    }

    /// Functions that move: `(unit, count, how much)`.
    fn go(&self, index: usize, unit: i32, count: i32) -> (i32, i32) {
        let mut moved = -77;
        let result = call!(self, index, unit => i32, count => i32, &mut moved => *mut i32);
        (result, moved)
    }

    fn font(&self) -> Com {
        self.object(18)
    }

    fn para(&self) -> Com {
        self.object(20)
    }
}

/// The document of a window.
struct Document {
    object: Com,
    rich: Rich,
}

impl Document {
    fn new(text: &str) -> Self {
        let rich = Rich::new();
        rich.set(text);
        let mut held = 0u64;
        rich.with(0x43C, 0, &mut held);
        let (result, object) = Com(held).query(interface(0));
        if result != 0 {
            println!("  no hay documento: {result:#x}");
        }
        Self { object, rich }
    }

    fn range(&self, from: i32, to: i32) -> Com {
        let mut new = 0;
        let result = call!(self.object, 24, from => i32, to => i32, &mut new => *mut u64);
        if result != 0 {
            println!("  sin trozo {from} {to}: {result:#x}");
        }
        Com(new)
    }

    fn selection(&self) -> Com {
        self.object.object(8)
    }

    fn steps(&self, index: usize, count: i32) -> (i32, i32) {
        let mut done = -77;
        let result = call!(self.object, index, count => i32, &mut done => *mut i32);
        (result, done)
    }

    fn undo(&self, count: i32) -> (i32, i32) {
        self.steps(22, count)
    }

    fn redo(&self, count: i32) -> (i32, i32) {
        self.steps(23, count)
    }
}

const SAMPLE: &str = "Uno dos, tres. Cuatro  cinco? Seis\rsiete ocho nueve diez once doce trece \
                      catorce quince dieciséis diecisiete\r\rfin-al (x)";

pub fn compare() {
    run(&[
        ("documento", document),
        ("trozos", ranges),
        ("cambios", changes),
        ("unidades", units),
        ("conjuntos", sets),
        ("buscar", search),
        ("borrar", deletions),
        ("mayúsculas", cases),
        ("letras", fonts),
        ("párrafos", paragraphs),
        ("selección", selections),
        ("deshacer", undoing),
        ("por nombre", names),
    ]);
}

/// What the second version adds.
pub fn compare_second() {
    run(&[
        ("documento", second::document),
        ("de fábrica", second::defaults),
        ("trozos", second::ranges),
        ("textos", second::texts),
        ("enlaces", second::links),
        ("buscar", second::searches),
        ("letras", second::fonts),
        ("párrafos", second::paragraphs),
        ("bordes", second::gravity),
        ("filtro", second::filters),
    ]);
}

fn run(parts: &[(&str, fn())]) {
    let only = std::env::args().nth(3);
    for &(name, part) in parts {
        if only.as_deref().is_none_or(|only| only == name) {
            println!("-- {name}");
            part();
        }
    }
}

/// The clipboard. It is not compared with Windows so as not to touch the user's.
pub fn clipboard() {
    let one = Document::new("uno dos\rtres");
    let null = || null::<Value>();
    let range = one.range(4, 7);
    range.font().put(21, -1);
    let copied = call!(range, 49, null() => *const Value);
    let mut can = 0;
    let result = call!(range, 51, null() => *const Value, 0 => i32, &mut can => *mut i32);
    println!("modelo: copiar {copied:#x}, se puede pegar {result:#x} {can}");
    let end = one.range(12, 12);
    let pasted = call!(end, 50, null() => *const Value, 0 => i32);
    let bold = one.range(12, 15).font().get(20);
    println!(
        "modelo: pegar {pasted:#x} {:?} {:?} {bold:?}",
        one.rich.raw(),
        end.place()
    );
    let cut = call!(one.range(0, 4), 48, null() => *const Value);
    println!("modelo: cortar {cut:#x} {:?}", one.rich.raw());
    // Text only.
    let pasted = call!(one.range(0, 3), 50, null() => *const Value, 13 => i32);
    println!("modelo: pegar texto {pasted:#x} {:?}", one.rich.raw());
    let empty = call!(one.range(2, 2), 49, null() => *const Value);
    println!("modelo: copiar nada {empty:#x}");
}

fn document() {
    let one = Document::new(SAMPLE);
    let document = &one.object;
    let same = |id| {
        let (result, other) = document.query(id);
        println!("  otra cara: {result:#x} {}", other.0 != 0);
    };
    let unknown = [0, 0, 0, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    let mut dispatch = unknown;
    (dispatch[1], dispatch[2]) = (4, 2);
    let mut ole = unknown;
    (ole[1], ole[2]) = (0xD, 2);
    same(unknown);
    same(dispatch);
    same(ole);
    same(interface(2));
    println!("  nombre: {:?}", document.get_text(7));
    println!("  historias: {:?}", document.get(9));
    println!("  guardado: {:?}", document.get(11));
    one.rich.replace("x");
    println!("  tras escribir: {:?}", document.get(11));
    println!("  poner: {:?} {:?}", document.put(12, -1), document.get(11));
    println!("  modificado: {}", one.rich.send(em::IS_MODIFIED, 0, 0));
    println!("  poner: {:?} {:?}", document.put(12, 0), document.get(11));
    println!("  tabulador: {:?}", document.get_real(13));
    for size in [20.0, 0.0, -3.0, 72.5] {
        let put = document.put_real(14, size);
        println!("  tabulador {size}: {put:#x} {:?}", document.get_real(13));
    }
    println!("  congelar: {:?} {:?}", document.get(18), document.get(18));
    let thaws = (document.get(19), document.get(19), document.get(19));
    println!("  descongelar: {thaws:?}");
    println!(
        "  grupo: {:#x} {:#x}",
        call!(document, 20),
        call!(document, 21)
    );

    let stories = document.object(10);
    println!("  cuenta de historias: {:?}", stories.get(9));
    let mut new = 0;
    let result = call!(stories, 8, 1 => i32, &mut new => *mut u64);
    println!("  historia 1: {result:#x} {}", Com(new).0 != 0);

    // Save, empty and open.
    let folder = std::env::temp_dir();
    for (name, flags, page) in [
        ("modelo.rtf", 0x21, 0),
        ("modelo.txt", 0x22, 1252),
        ("modelo16.txt", 0x22, 1200),
        ("modelo8.txt", 0x22, 65001),
    ] {
        let path = folder.join(name);
        let _ = std::fs::remove_file(&path);
        let value = Value::text(path.to_str().unwrap());
        let saved = call!(document, 17, &value => *const Value, flags => i32, page => i32);
        let data = std::fs::read(&path).unwrap_or_default();
        let start = data.iter().take(8).collect::<Vec<_>>();
        let size = if flags == 0x21 { 0 } else { data.len() };
        println!(
            "  guardar {name}: {saved:#x} {size} {start:?} {:?}",
            document.get(11)
        );
        println!("  nuevo: {:#x} {:?}", call!(document, 15), one.rich.raw());
        println!("  nombre: {:?}", document.get_text(7).0);
        let opened = call!(document, 16, &value => *const Value, flags & 15 => i32, page => i32);
        println!("  abrir: {opened:#x} {:?}", one.rich.raw());
        let is_same = document.get_text(7).1.as_deref() == path.to_str();
        println!("  nombre: {is_same}");
        let again = call!(document, 17, null() => *const Value, flags => i32, page => i32);
        println!("  otra vez: {again:#x}");
        let _ = std::fs::remove_file(&path);
    }
    let value = Value::text(r"C:\no\existe.txt");
    let opened = call!(document, 16, &value => *const Value, 0 => i32, 0 => i32);
    println!("  abrir uno que no hay: {opened:#x}");
    one.rich.set("a");
    let range = one.range(0, 1);
    println!("  guardado: {:?}", document.get(11));
    document.put(12, -1);
    range.put_text(8, "b");
    println!("  cambiado: {:?}", document.get(11));
    document.put(12, -1);
    range.font().put(21, -1);
    println!("  con formato: {:?}", document.get(11));
    document.put(12, -1);
    one.undo(1);
    println!("  deshecho: {:?}", document.get(11));
    document.put(12, -1);
    one.rich.send(em::SET_MODIFIED, 0, 0);
    println!("  sin modificar: {:?}", document.get(11));
    one.rich.send(em::SET_MODIFIED, 1, 0);
    println!("  modificado: {:?}", document.get(11));
}

fn ranges() {
    let one = Document::new("uno dos\rtres");
    for (from, to) in [
        (0, 3),
        (3, 0),
        (-5, 100),
        (12, 13),
        (13, 13),
        (7, 8),
        (5, -1),
    ] {
        let range = one.range(from, to);
        range.show(&format!("{from} {to}"));
        let (length, kind) = (range.get(22), range.get(23));
        println!(
            "    {length:?} {kind:?} {:?} {:?}",
            range.get(9),
            range.get(52)
        );
    }
    let range = one.range(2, 5);
    for (index, value) in [
        (15, 4),
        (15, 7),
        (17, 6),
        (17, 3),
        (17, 99),
        (15, -4),
        (15, 50),
    ] {
        let result = range.put(index, value);
        range.show(&format!("{index} con {value}{}", code(result)));
    }
    for (from, to) in [(1, 4), (4, 1), (1, 4), (-1, 99)] {
        let result = range.set(from, to);
        range.show(&format!("poner {from} {to}{}", code(result)));
    }
    range.set(2, 5);
    for start in [-1, 0, 1, 7] {
        range.set(2, 5);
        let result = range.put(24, start);
        range.show(&format!("juntar {start}{}", code(result)));
    }
    range.set(2, 5);
    let other = one.range(1, 6);
    for index in [29, 30, 31] {
        let mut value = -77;
        let result = call!(range, index, other.0 => u64, &mut value => *mut i32);
        let mut back = -77;
        call!(other, index, range.0 => u64, &mut back => *mut i32);
        println!("  comparar {index}: {result:#x} {value} {back}");
    }
    let copy = range.object(11);
    copy.show("copia");
    copy.set(0, 0);
    range.show("la otra");
    let mut value = -77;
    let result = call!(range, 31, copy.0 => u64, &mut value => *mut i32);
    println!("  iguales: {result:#x} {value}");
    println!("  letra: {:?} {:?}", range.get(9), one.range(7, 7).get(9));
    println!("  poner letra: {:#x}", range.put(10, 'É' as i32));
    range.show("queda");
    println!("  {:?}", one.rich.raw());
    let end = one.range(12, 12);
    println!(
        "  la última: {:?} {:#x}",
        end.get(9),
        end.put(10, 'z' as i32)
    );
    println!("  {:?}", one.rich.raw());
    println!("  objeto: {:x?}", range.get(57).0);
    println!(
        "  elegir: {:#x} {:?}",
        call!(range, 32),
        one.rich.selection()
    );
}

fn changes() {
    let one = Document::new("0123456789");
    let places = [
        (0, 0),
        (2, 5),
        (3, 3),
        (4, 8),
        (3, 6),
        (6, 9),
        (9, 9),
        (10, 11),
    ];
    let ranges: Vec<Com> = places.iter().map(|&(a, b)| one.range(a, b)).collect();
    let show = |name: &str| {
        let places: Vec<_> = ranges.iter().map(Com::place).collect();
        println!(
            "  {name}: {:?} {:?} {places:?}",
            one.rich.raw(),
            one.rich.selection()
        );
    };
    let reset = || {
        one.rich.set("0123456789");
        for (range, &(a, b)) in ranges.iter().zip(&places) {
            range.set(a, b);
        }
        one.rich.select(3, 6);
    };
    show("al empezar");
    let edit = |from, to, text: &str| {
        reset();
        let range = one.range(from, to);
        let result = range.put_text(8, text);
        let place = range.place();
        show(&format!(
            "{from}..{to} por {text:?}{} {place:?}",
            code(result)
        ));
        println!("    deshacer {:?}", one.undo(1));
        // On Windows, the range at the end does not take the last line break again.
        if from < 11 {
            show("deshecho");
        }
    };
    edit(3, 3, "ab");
    edit(3, 6, "ab");
    edit(3, 6, "");
    edit(3, 6, "abcde");
    edit(0, 10, "x");
    edit(0, 11, "x");
    edit(5, 5, "a\rb");
    edit(5, 5, "a\r\nb\nc");
    edit(11, 11, "z");
    edit(9, 11, "z\r");
    reset();
    one.rich.select(3, 6);
    one.rich.replace("ab");
    show("por la ventana");
    reset();
    one.rich.select(3, 6);
    one.rich.back(1);
    show("borrado por la ventana");
    one.rich.set("nuevo");
    show("otro texto");

    // With format.
    one.rich.set("uno dos tres cuatro");
    one.range(4, 7).font().put(21, -1);
    let source = one.range(2, 9).object(12);
    source.show("con formato");
    let target = one.range(13, 19);
    println!("  poner: {:#x}", target.put_object(13, &source));
    target.show("puesto");
    let mut bold = String::new();
    for at in 0..one.rich.raw().chars().count() as i32 {
        bold.push(if one.range(at, at + 1).font().get(20).1 == -1 {
            'N'
        } else {
            '.'
        });
    }
    println!("  {:?}\n   {bold}", one.rich.raw());
    let other = Document::new("aparte");
    let result = other.range(0, 2).put_object(13, &source);
    println!("  en otro: {result:#x} {:?}", other.rich.raw());
    println!("  sin nada: {:#x}", call!(target, 13, 0 => u64));
}

fn units() {
    let one = Document::new(SAMPLE);
    println!("  líneas: {}", one.rich.send(em::LINE_COUNT, 0, 0));
    one.range(4, 14).font().put(21, -1);
    let length = one.range(0, 0).get(22).1;
    for (unit, name) in UNITS {
        println!(" {name}");
        let mut line = String::new();
        let places = [
            0, 1, 4, 6, 8, 12, 14, 22, 28, 34, 35, 97, 98, 108, 109, 110, 113, 114, 119, 120,
        ];
        let places = places.into_iter().map(|at| (at, at));
        for (from, to) in places.chain([(5, 11), (4, 7), (2, 14), (30, 98), (110, 121)]) {
            let range = one.range(from, to);
            let (result, moved) = {
                let mut moved = -77;
                let result = call!(range, 25, unit => i32, &mut moved => *mut i32);
                (result, moved)
            };
            let (from, to) = range.place();
            line += &format!(" {from}-{to}/{moved}{}", code(result));
        }
        println!("  ampliar:{line}");
        for (index, name) in [(35, "mover"), (36, "principio"), (37, "final")] {
            for count in [1, -1, 2, -3] {
                if unit == 11 && count == 2 {
                    // Windows joins some ranges at the end, without further explanation.
                    continue;
                }
                let mut line = String::new();
                for (from, to) in [
                    (0, 0),
                    (5, 5),
                    (5, 11),
                    (14, 24),
                    (30, 36),
                    (40, 90),
                    (106, 106),
                    (length, length),
                ] {
                    let range = one.range(from, to);
                    let (result, moved) = range.go(index, unit, count);
                    let (from, to) = range.place();
                    line += &format!(" {from}-{to}/{moved}{}", code(result));
                }
                println!("  {name} {count}:{line}");
            }
        }
        for (index, name) in [(33, "al principio"), (34, "al final")] {
            for extend in [0, 1] {
                let mut line = String::new();
                for (from, to) in [
                    (0, 0),
                    (5, 5),
                    (5, 11),
                    (14, 24),
                    (30, 36),
                    (106, 106),
                    (length, length),
                ] {
                    let range = one.range(from, to);
                    let (result, moved) = range.go(index, unit, extend);
                    let (from, to) = range.place();
                    line += &format!(" {from}-{to}/{moved}{}", code(result));
                }
                println!("  {name} {extend}:{line}");
            }
        }
        let mut line = String::new();
        for (from, to) in [
            (0, 0),
            (5, 5),
            (5, 11),
            (30, 36),
            (106, 106),
            (length, length),
        ] {
            let mut index = -77;
            let result = call!(one.range(from, to), 26, unit => i32, &mut index => *mut i32);
            line += &format!(" {index}{}", code(result));
        }
        println!("  número:{line}");
        for extend in [0, 1] {
            let mut line = String::new();
            for index in [1, 2, 4, 50, 0, -1, -2, -50] {
                let range = one.range(5, 5);
                let result = call!(range, 27, unit => i32, index => i32, extend => i32);
                let (from, to) = range.place();
                line += &format!(" {from}-{to}{}", code(result));
            }
            println!("  ir al {extend}:{line}");
        }
    }
    let phrases = "Uno.\rDos!? tres.cuatro. «Cinco.» seis: siete...  ocho.\tnueve.\r\rdiez";
    let other = Document::new(phrases);
    let (mut at, mut line) = (0, String::new());
    while at < other.range(0, 0).get(22).1 - 1 {
        let range = other.range(at, at);
        range.go(35, 3, 1);
        line += &format!(" {}", range.place().0);
        at = range.place().0;
    }
    println!(" frases:{line}");
    let range = one.range(5, 11);
    for unit in [0, 9, 10, 12, 15, 99, -1] {
        println!(
            "  unidad {unit}: {:x?} {:x?}",
            range.go(35, unit, 1),
            range.place()
        );
        range.set(5, 11);
    }
    println!("  mover 0: {:?} {:?}", range.go(35, 1, 0), range.place());
    let result = call!(range, 35, 1 => i32, 1 => i32, null_mut() => *mut i32);
    println!("  sin decir cuánto: {result:#x} {:?}", range.place());
}

fn sets() {
    let one = Document::new("  aab, 12 b\r\tÑu 3x");
    let text = Value::text("ab ");
    let empty = Value::text("");
    let sets = [
        ("«ab »", text),
        ("vacío", empty),
        ("blancos", Value::number(0x8000_u32 as i32 | 0x8)),
        ("letras", Value::number(0x100)),
        ("mayúsculas", Value::number(0x1)),
        ("cifras", Value::number(0x4)),
        ("signos", Value::number(0x10)),
        ("espacios", Value::number(0x40)),
        (
            "nada",
            Value {
                kind: 0,
                data: 0,
                more: 0,
            },
        ),
    ];
    for (name, set) in &sets {
        println!(" {name}");
        for index in 38..=43 {
            for count in [FORWARD, BACKWARD, 2, -2] {
                let mut line = String::new();
                for (from, to) in [(0, 0), (2, 4), (6, 8), (12, 12), (9, 15), (19, 19)] {
                    let range = one.range(from, to);
                    let mut moved = -77;
                    let result = call!(range, index, set => *const Value, count => i32, &mut moved => *mut i32);
                    let (from, to) = range.place();
                    line += &format!(" {from}-{to}/{moved}{}", code(result));
                }
                println!("  {index} {count}:{line}");
            }
        }
    }
}

fn search() {
    let one = Document::new("Uno dos uno DOS unos dos\rdós");
    let range = one.range(0, 0);
    for (text, from, to, count, flags) in [
        ("dos", 0, 0, FORWARD, 0),
        ("dos", 5, 5, FORWARD, 0),
        ("dos", 4, 7, FORWARD, 0),
        ("dos", 0, 24, FORWARD, 0),
        ("DOS", 0, 0, FORWARD, 4),
        ("uno", 8, 8, FORWARD, 2),
        ("uno", 13, 13, FORWARD, 2),
        ("dos", 28, 28, BACKWARD, 0),
        ("dos", 21, 24, BACKWARD, 0),
        ("dos", 0, 0, 5, 0),
        ("dos", 0, 0, 7, 0),
        ("dos", 0, 0, 4, 0),
        ("dos", 0, 24, 0, 0),
        ("dos", 0, 3, 0, 0),
        ("no está", 0, 3, FORWARD, 0),
        ("", 0, 3, FORWARD, 0),
        ("s\rd", 0, 3, FORWARD, 0),
        ("^p", 0, 3, FORWARD, 0),
        ("d?s", 0, 3, FORWARD, 8),
    ] {
        for index in 44..=46 {
            range.set(from, to);
            let text = bstr(text);
            let mut length = -77;
            let result = call!(range, index, text => *mut u16, count => i32, flags => i32, &mut length => *mut i32);
            // SAFETY: the text belongs here.
            unsafe { SysFreeString(text) };
            println!(
                "  {index} {from}..{to} {count} {flags}: {length}{} {:?}",
                code(result),
                range.place()
            );
        }
    }
}

fn deletions() {
    let one = Document::new("");
    for (from, to, unit, count) in [
        (4, 4, 1, 1),
        (4, 4, 1, 3),
        (4, 4, 1, -2),
        (4, 8, 1, 0),
        (4, 8, 1, 1),
        (4, 8, 1, 2),
        (4, 8, 1, -1),
        (4, 4, 2, 1),
        (6, 6, 2, -1),
        (6, 6, 2, 2),
        (4, 4, 4, 1),
        (0, 0, 6, 1),
        (0, 30, 1, 1),
        (20, 20, 1, 1),
        (0, 0, 1, -1),
        (13, 13, 1, 1),
        (4, 4, 1, 0),
    ] {
        one.rich.set("uno dos tres\rcuatro");
        let range = one.range(from, to);
        let (result, moved) = range.go(47, unit, count);
        let text = one.rich.raw();
        println!(
            "  {from}..{to} {unit} {count}: {moved}{} {:?} {text:?}",
            code(result),
            range.place()
        );
        println!("    deshacer {:?} {:?}", one.undo(1), one.rich.raw());
    }
    // Protected and read-only.
    one.rich.set("uno dos tres");
    one.range(4, 7).font().put(43, -1);
    let range = one.range(4, 7);
    println!("  protegido: {:?} {:x?}", range.get(52), range.go(47, 1, 1));
    println!("    {:#x} {:?}", range.put_text(8, "x"), one.rich.raw());
    println!("    alrededor: {:?}", one.range(0, 7).get(52));
    let one = Document::new("uno dos");
    one.rich.send(0xCF, 1, 0);
    let range = one.range(0, 3);
    println!(
        "  solo lectura: {:?} {:x?}",
        range.get(52),
        range.go(47, 1, 1)
    );
    println!("    {:#x} {:?}", range.put_text(8, "x"), one.rich.raw());
    println!(
        "    {:#x} {:#x}",
        range.font().put(21, -1),
        range.para().put(15, 1)
    );
    println!("    {:?} {:?}", range.font().get(9), range.para().get(9));
    one.rich.send(0xCF, 0, 0);

    // With a limit.
    one.rich.send(em::SET_LONG_LIMIT, 0, 10);
    println!(
        "  tope: {:#x} {:?}",
        one.range(3, 3).put_text(8, "123456"),
        one.rich.raw()
    );
    println!(
        "  dentro: {:#x} {:?}",
        one.range(3, 3).put_text(8, "123"),
        one.rich.raw()
    );
}

fn cases() {
    for kind in [0, 1, 2, 4, 5, 3, 9] {
        let one = Document::new("uNO dos. tRES cuatro ñu? sí\róTRO DÍA");
        let range = one.range(1, 37);
        let result = range.put(53, kind);
        println!(
            "  {kind}: {:#x} {:?} {:?}",
            result,
            range.place(),
            one.rich.raw()
        );
        let empty = one.range(6, 6);
        println!("    vacío: {:#x} {:?}", empty.put(53, kind), one.rich.raw());
    }
    // Where sentences start.
    for text in [
        "uno. dos? tres! cuatro. cinco",
        "uno ñu? sí. ña! éa. dos",
        "uno? sí",
        "uno. sí",
        "uno ñu? tres",
        "uno\rdos.\rtres\r\rcuatro",
        "uno.  dos.\ttres",
    ] {
        let one = Document::new(text);
        one.range(0, text.len() as i32).put(53, 4);
        println!("  frases: {:?}", one.rich.raw());
    }
}

const FONT: [(usize, &str); 20] = [
    (12, "estilo"),
    (14, "versales"),
    (16, "animación"),
    (18, "fondo"),
    (20, "negrita"),
    (22, "relieve"),
    (24, "color"),
    (26, "oculto"),
    (28, "grabado"),
    (30, "cursiva"),
    (34, "idioma"),
    (38, "contorno"),
    (42, "protegido"),
    (44, "sombra"),
    (48, "versalitas"),
    (52, "tachado"),
    (54, "subíndice"),
    (56, "superíndice"),
    (58, "subrayado"),
    (60, "peso"),
];
const FONT_REAL: [(usize, &str); 4] = [
    (32, "ajuste"),
    (40, "altura"),
    (46, "tamaño"),
    (50, "separación"),
];

fn show_font(font: &Com, with_all: bool) {
    let mut line = String::new();
    for (index, name) in FONT {
        // The language depends on the machine.
        if index == 34 {
            continue;
        }
        let (result, value) = font.get(index);
        if with_all || result != 0 || value != 0 {
            line += &format!(" {name} {}{}", number(value), code(result));
        }
    }
    for (index, name) in FONT_REAL {
        let (result, value) = font.get_real(index);
        if with_all || result != 0 || value != 0.0 {
            line += &format!(" {name} {value}{}", code(result));
        }
    }
    println!("   {line} {:?}", font.get_text(36));
}

fn fonts() {
    let one = Document::new("uno dos tres\rcuatro");
    let font = one.range(4, 7).font();
    show_font(&font, true);
    let range = one.range(4, 7);
    println!("  se puede: {:?}", font.get(9));
    for (index, name) in FONT {
        // Odd weights and language zero depend on other things.
        println!(" {name}");
        for value in [
            -1, 0, 1, 2, 5, 300, TOGGLE, TOGGLE, UNDEFINED, DEFAULT, AUTO_COLOR, -7,
        ] {
            if index == 34 && value == 0 || index == 12 && value < 0 || index == 58 && value == 300
            {
                continue;
            }
            let result = font.put(index + 1, value);
            let window = {
                one.rich.select(4, 7);
                one.rich.format(true)
            };
            println!(
                "  {}{} -> {} {:#x} {} {}",
                number(value),
                code(result),
                number(font.get(index).1),
                window.effects,
                window.weight,
                window.underline,
            );
        }
        font.put(11, DEFAULT);
    }
    println!("  {:?}", range.place());
    for (index, name) in FONT_REAL {
        for value in [12.0, -2.0, 10.3, 5000.0, 1638.0, 1639.0, UNDEFINED as f32] {
            if index == 46 && value == -2.0 {
                continue;
            }
            let result = font.put_real(index + 1, value);
            println!(
                "  {name} {value}{} -> {:?}",
                code(result),
                font.get_real(index)
            );
        }
    }
    for name in [
        "Arial",
        "",
        "No existe",
        "Un nombre de letra que es demasiado largo para caber",
    ] {
        println!(
            "  letra {name:?}{} {:?}",
            code(font.put_text(37, name)),
            font.get_text(36)
        );
    }

    // What is not the same across the whole range.
    let one = Document::new("uno dos tres\rcuatro");
    let (first, second) = (one.range(0, 3).font(), one.range(4, 7).font());
    for (index, _) in FONT {
        first.put(index + 1, 1);
    }
    first.put_real(47, 20.0);
    first.put_real(41, 3.0);
    first.put_text(37, "Arial");
    second.put(59, 3);
    println!("  mezcla");
    show_font(&one.range(0, 7).font(), true);
    println!("  uno");
    show_font(&first, false);

    // Copies, which do not belong anywhere.
    let copy = second.object(7);
    let equal = |one: &Com, other: &Com| {
        let mut value = -77;
        let result = call!(one, 10, other.0 => u64, &mut value => *mut i32);
        (result, value)
    };
    println!(
        "  copia: {:?} {:?}",
        equal(&copy, &second),
        equal(&copy, &first)
    );
    println!(
        "  poner en la copia: {:#x} {:?}",
        copy.put(21, -1),
        copy.get(20)
    );
    println!(
        "  la de verdad: {:?} {:?}",
        second.get(20),
        equal(&copy, &second)
    );
    println!(
        "  aplicar: {:#x} {:?}",
        second.put_object(8, &copy),
        second.get(20)
    );
    let range = one.range(8, 12);
    println!(
        "  a otro: {:#x} {:?}",
        range.put_object(19, &first),
        range.font().get(20)
    );
    show_font(&range.font(), false);
    println!("  se puede cambiar la copia: {:?}", copy.get(9));

    // `Reset`.
    for value in [UNDEFINED, 0, 1, -1, 2, 3, 4, 10, 77, DEFAULT] {
        let font = one.range(0, 3).font();
        println!("  olvidar {}{}", number(value), code(font.put(11, value)));
        show_font(&font, false);
        let copy = font.object(7);
        println!("  en la copia{}", code(copy.put(11, value)));
        show_font(&copy, false);
    }
    // A copy with nothing in it only changes what is set in it.
    let one = Document::new("uno dos tres");
    one.range(0, 3).font().put(31, -1);
    let blank = one.range(4, 7).font().object(7);
    blank.put(11, UNDEFINED);
    show_font(&blank, false);
    blank.put(21, -1);
    println!("  aplicar: {:#x}", one.range(0, 12).put_object(19, &blank));
    show_font(&one.range(0, 3).font(), false);
    show_font(&one.range(4, 7).font(), false);
    // With nothing selected.
    let caret = one.range(3, 3);
    println!(
        "  en un sitio: {:#x} {:?}",
        caret.font().put(31, 0),
        caret.font().get(30)
    );
    caret.put_text(8, "xx");
    println!(
        "  escrito: {:?} {:?}",
        one.range(3, 5).font().get(30),
        one.rich.raw()
    );
    // A format follows its range.
    let range = one.range(0, 3);
    let font = range.font();
    let before = font.get(30);
    range.set(6, 9);
    println!("  se mueve: {before:?} {:?}", font.get(30));
}

const PARA: [(usize, &str); 13] = [
    (12, "estilo"),
    (14, "alineación"),
    (16, "guiones"),
    (19, "junto"),
    (21, "con el siguiente"),
    (26, "alineación de lista"),
    (28, "nivel"),
    (30, "primer número"),
    (34, "lista"),
    (36, "sin número"),
    (38, "página"),
    (48, "viudas"),
    (50, "tabuladores"),
];
const PARA_REAL: [(usize, &str); 7] = [
    (18, "primera línea"),
    (23, "izquierda"),
    (24, "alto de línea"),
    (32, "hueco"),
    (40, "derecha"),
    (44, "detrás"),
    (46, "delante"),
];

fn show_para(para: &Com, with_all: bool) {
    let mut line = String::new();
    for (index, name) in PARA.into_iter().chain([(25, "regla")]) {
        let (result, value) = para.get(index);
        if with_all || result != 0 || value != 0 {
            line += &format!(" {name} {}{}", number(value), code(result));
        }
    }
    for (index, name) in PARA_REAL {
        let (result, value) = para.get_real(index);
        if with_all || result != 0 || value != 0.0 {
            line += &format!(" {name} {value}{}", code(result));
        }
    }
    println!("   {line}");
}

fn show_tabs(para: &Com) {
    let count = para.get(50);
    let mut line = format!("  tabuladores {count:?}:");
    for index in -3..=count.1.clamp(0, 10) {
        let (mut place, mut align, mut leader) = (-77.0f32, -77, -77);
        let result = call!(para, 54, index => i32, &mut place => *mut f32,
            &mut align => *mut i32, &mut leader => *mut i32);
        line += &format!(" [{index}: {place} {align} {leader}{}]", code(result));
    }
    println!("{line}");
}

fn paragraphs() {
    let one = Document::new("uno\rdos\rtres");
    let para = one.range(4, 5).para();
    show_para(&para, true);
    println!("  se puede: {:?}", para.get(9));
    for (index, name) in PARA {
        if index == 50 {
            continue;
        }
        println!(" {name}");
        for value in [
            -1, 0, 1, 2, 3, 4, 5, 9, 0x10003, TOGGLE, TOGGLE, UNDEFINED, DEFAULT, -7,
        ] {
            let result = para.put(index + 1, value);
            one.rich.select(4, 5);
            let window = one.rich.paragraph();
            println!(
                "  {}{} -> {} {:#x} {} {} {:#x} {}",
                number(value),
                code(result),
                number(para.get(index).1),
                window.effects,
                window.alignment,
                window.numbering,
                window.number_style,
                window.number_start,
            );
        }
        para.put(11, DEFAULT);
    }
    for (index, name) in [
        (32, "hueco"),
        (40, "derecha"),
        (44, "detrás"),
        (46, "delante"),
    ] {
        for value in [12.0, 0.0, -2.0, 10.3, 5000.0] {
            let result = para.put_real(index + 1, value);
            println!(
                "  {name} {value}{} -> {:?}",
                code(result),
                para.get_real(index)
            );
        }
    }
    for (first, left, right) in [
        (10.0, 20.0, 5.0),
        (-10.0, 20.0, 0.0),
        (0.0, 0.0, 0.0),
        (-10.0, 5.0, -4.0),
    ] {
        let result = call!(para, 42, first => f32, left => f32, right => f32);
        one.rich.select(4, 5);
        let window = one.rich.paragraph();
        let places = (window.start, window.offset, window.right);
        println!(
            "  sangrías {first} {left} {right}{} {places:?}",
            code(result)
        );
        show_para(&para, false);
    }
    for (rule, size) in [
        (1, 5.0),
        (2, 0.0),
        (3, 15.0),
        (4, 15.0),
        (5, 1.5),
        (0, 0.0),
        (6, 1.0),
        (5, -2.0),
        (9, 0.0),
    ] {
        let result = call!(para, 43, rule => i32, size => f32);
        one.rich.select(4, 5);
        let window = one.rich.paragraph();
        let read = (para.get(25), para.get_real(24));
        println!(
            "  línea {rule} {size}{} {read:?} {} {}",
            code(result),
            window.rule,
            window.line_spacing
        );
    }

    show_tabs(&para);
    for (place, align, leader) in [
        (50.0, 0, 0),
        (20.0, 1, 1),
        (100.0, 2, 2),
        (70.0, 3, 3),
        (50.0, 2, 0),
        (0.0, 0, 0),
        (-3.0, 0, 0),
        (30.0, 9, 9),
    ] {
        let result = call!(para, 51, place => f32, align => i32, leader => i32);
        println!("  añadir {place} {align} {leader}{}", code(result));
    }
    show_tabs(&para);
    println!(
        "  quitar: {:#x} {:#x}",
        para.put_real(53, 50.0),
        para.put_real(53, 51.0)
    );
    show_tabs(&para);
    println!("  quitar todos: {:#x}", call!(para, 52));
    show_tabs(&para);

    println!("  mezcla");
    para.put(15, 1);
    para.put(35, 1);
    call!(para, 42, 10.0 => f32, 20.0 => f32, 5.0 => f32);
    show_para(&one.range(0, 5).para(), true);
    let copy = para.object(7);
    let equal = |one: &Com, other: &Com| {
        let mut value = -77;
        let result = call!(one, 10, other.0 => u64, &mut value => *mut i32);
        (result, value)
    };
    println!("  copia: {:?}", equal(&copy, &para));
    println!(
        "  cambiarla: {:#x} {:?} {:?}",
        copy.put(15, 2),
        copy.get(14),
        para.get(14)
    );
    println!("  igual: {:?}", equal(&copy, &para));
    let last = one.range(9, 9);
    println!("  a otro: {:#x}", last.put_object(21, &copy));
    show_para(&last.para(), false);
    for value in [UNDEFINED, 0, DEFAULT] {
        let copy = para.object(7);
        println!(
            "  olvidar en la copia {}{}",
            number(value),
            code(copy.put(11, value))
        );
        show_para(&copy, false);
        println!("  olvidar {}{}", number(value), code(para.put(11, value)));
        show_para(&para, false);
    }
}

fn selections() {
    let one = Document::new(SAMPLE);
    let chosen = one.selection();
    let state = |name: &str| {
        let (flags, kind) = (chosen.get(58), chosen.get(60));
        println!(
            "  {name}: {:?} {flags:?} {kind:?} {:?}",
            chosen.place(),
            one.rich.selection()
        );
    };
    state("al empezar");
    one.rich.select(5, 9);
    state("elegido");
    println!("  poner: {:#x}", chosen.set(12, 4));
    state("al revés");
    for flags in [0, 1, 4, 0] {
        println!("  marcas {flags}: {:#x}", chosen.put(59, flags));
        state("quedan");
        chosen.set(12, 4);
    }
    // Moverse.
    for (index, name, units) in [
        (61, "izquierda", &[1, 2, 3, 4][..]),
        (62, "derecha", &[1, 2, 3, 4]),
        (63, "arriba", &[5, 4, 7, 11, 1]),
        (64, "abajo", &[5, 4, 7, 11, 1]),
    ] {
        for &unit in units {
            for count in [1, 3, -1, 0] {
                for extend in [0, 1] {
                    let mut line = String::new();
                    for (from, to) in [(5, 5), (5, 20), (20, 5), (40, 40), (0, 0), (112, 112)] {
                        chosen.set(from, to);
                        let mut moved = -77;
                        let result = call!(chosen, index, unit => i32, count => i32,
                            extend => i32, &mut moved => *mut i32);
                        let (a, b) = chosen.place();
                        let flag = if chosen.get(58).1 & 1 != 0 { "<" } else { "" };
                        line += &format!(" {a}-{b}{flag}/{moved}{}", code(result));
                    }
                    println!("  {name} {unit} {count} {extend}:{line}");
                }
            }
        }
    }
    for (index, name) in [(65, "inicio"), (66, "fin")] {
        for unit in [5, 6, 4, 1, 9, 10] {
            for extend in [0, 1] {
                let mut line = String::new();
                for (from, to) in [(5, 5), (5, 20), (20, 5), (60, 60), (0, 0), (112, 112)] {
                    chosen.set(from, to);
                    let (result, moved) = chosen.go(index, unit, extend);
                    let (a, b) = chosen.place();
                    line += &format!(" {a}-{b}/{moved}{}", code(result));
                }
                println!("  {name} {unit} {extend}:{line}");
            }
        }
    }
    // Escribir.
    chosen.set(4, 7);
    println!("  escribir: {:#x}", chosen.put_text(67, "DOS\ty"));
    state("escrito");
    println!("  {:?}", one.rich.raw());
    println!("  deshacer: {:?} {:?}", one.undo(1), one.rich.raw());
    state("deshecho");
    chosen.set(4, 7);
    println!("  poner: {:#x}", chosen.put_text(8, "XY"));
    state("puesto");
    println!("  {:?}", one.undo(1));
    // The copy is not the selection.
    let copy = chosen.object(11);
    copy.set(0, 2);
    state("la copia no la mueve");
    println!("  copia con selección: {:x?}", copy.query(interface(1)).0);
    println!("  de vuelta: {:x?}", chosen.query(interface(2)).0);
    // The format of what is going to be typed.
    chosen.set(5, 5);
    println!(
        "  negrita: {:#x} {:?}",
        chosen.font().put(21, -1),
        chosen.font().get(20)
    );
    chosen.put_text(67, "N");
    println!(
        "  escrita: {:?} {:?}",
        one.range(5, 6).font().get(20),
        one.range(6, 7).font().get(20)
    );
    chosen.set(3, 3);
    chosen.font().put(21, -1);
    chosen.set(4, 4);
    println!("  se olvida: {:?}", one.range(3, 3).font().get(20));
    // Where things are seen.
    one.rich.select(0, 0);
    let range = one.range(4, 4);
    let mut points = Vec::new();
    for kind in [0, 8, 24, 0x100, 0x20, 2, 6, 0x200] {
        let (mut x, mut y) = (-77, -77);
        let result = call!(range, 54, kind => i32, &mut x => *mut i32, &mut y => *mut i32);
        points.push((result, x, y));
    }
    let (_, x, y) = points[0];
    let near = points
        .iter()
        .map(|&(result, a, b)| (result, a - x, (b - y).signum()));
    println!("  sitios: {:x?}", near.collect::<Vec<_>>());
    let mut new = 0;
    let result = call!(one.object, 25, x => i32, y + 2 => i32, &mut new => *mut u64);
    println!(
        "  desde un punto: {result:#x} {:?}",
        (new != 0).then(|| Com(new).place())
    );
    let moved = one.range(9, 12);
    for extend in [0, 1] {
        let result = call!(moved, 55, x => i32, y + 2 => i32, 0 => i32, extend => i32);
        println!(
            "  llevar a un punto {extend}: {result:#x} {:?}",
            moved.place()
        );
        moved.set(9, 12);
    }
    let many = Document::new(&"línea\r".repeat(60));
    let end = many.range(300, 303);
    for value in [0, 32, -1, 7] {
        many.rich.send(em::SCROLL_LINES, 0, -100i64 as u64);
        let result = end.put(56, value);
        let first = many.rich.send(em::FIRST_LINE, 0, 0);
        println!("  enseñar {value}: {result:#x} {}", first > 0);
    }
}

fn undoing() {
    let one = Document::new("uno dos tres");
    let text = || one.rich.raw();
    one.range(0, 3).put_text(8, "UNO");
    one.range(4, 7).put_text(8, "DOS");
    one.range(8, 12).font().put(21, -1);
    one.range(8, 12).para().put(15, 1);
    println!("  deshacer 1: {:?} {:?}", one.undo(1), text());
    println!("  deshacer 2: {:?} {:?}", one.undo(2), text());
    println!("  deshacer 5: {:?} {:?}", one.undo(5), text());
    println!("  deshacer 1: {:?} {:?}", one.undo(1), text());
    println!("  rehacer 1: {:?} {:?}", one.redo(1), text());
    println!("  rehacer 9: {:?} {:?}", one.redo(9), text());
    println!("  rehacer 1: {:?} {:?}", one.redo(1), text());
    println!("  deshacer 0: {:?} {:?}", one.undo(0), text());
    let state = |name: &str| {
        let can = one.rich.send(em::CAN_UNDO, 0, 0);
        println!("  {name}: {can} {:?}", text());
    };
    state("antes");
    println!("  encender: {:?}", one.undo(-1));
    one.range(11, 12).put_text(8, "S");
    state("encendido");
    println!("  parar: {:?}", one.undo(SUSPEND));
    one.range(0, 3).put_text(8, "a");
    state("parado");
    println!("  seguir: {:?}", one.undo(RESUME));
    one.range(0, 1).put_text(8, "b");
    state("seguido");
    println!("  deshacer: {:?}", one.undo(1));
    state("deshecho");
    println!("  olvidar: {:?}", one.undo(0));
    state("olvidado");
    println!("  sin: {:?}", one.undo(-1));
    println!("    {:?}", one.undo(-2));
    one.range(0, 1).put_text(8, "c");
    state("escrito");
    let result = call!(one.object, 22, 1 => i32, null_mut() => *mut i32);
    println!("  sin cuenta: {result:#x}");
    state("deshecho");
    let one = Document::new("uno dos tres");
    println!("  grupo: {:#x}", call!(one.object, 20));
    one.range(0, 3).put_text(8, "UNO");
    one.range(4, 7).put_text(8, "DOS");
    println!("  hasta aquí: {:#x}", call!(one.object, 21));
    println!("  deshacer: {:?} {:?}", one.undo(1), one.rich.raw());
}

fn names() {
    let one = Document::new("uno dos tres");
    let range = one.range(4, 7);
    let zero = [0u8; 16];
    for (object, name) in [
        (&range, "Text"),
        (&range, "text"),
        (&range, "MoveEnd"),
        (&range, "TypeText"),
        (&range, "Nada"),
        (&one.object, "Selection"),
        (&one.selection(), "TypeText"),
        (&one.selection(), "Font"),
        (&range.font(), "Bold"),
        (&range.para(), "SetIndents"),
        (&one.object.object(10), "Count"),
    ] {
        let wide = wide(name);
        let pointer = wide.as_ptr();
        let mut id = -77;
        let result = call!(object, 5, zero.as_ptr() => *const u8, &pointer => *const *const u16,
            1 => u32, 0 => u32, &mut id => *mut i32);
        println!("  {name}: {result:#x} {id:#x}");
    }
    #[repr(C)]
    struct Parameters {
        values: *mut Value,
        names: *const i32,
        count: u32,
        named: u32,
    }
    let invoke = |object: &Com, id: i32, how: u16, values: &mut [Value]| {
        let put = -3;
        let parameters = Parameters {
            values: values.as_mut_ptr(),
            names: &put,
            count: values.len() as u32,
            named: (how & 4 != 0) as u32,
        };
        let mut result = Value {
            kind: 0,
            data: 0,
            more: 0,
        };
        let mut wrong = 77;
        let code = call!(object, 6, id => i32, zero.as_ptr() => *const u8, 0 => u32, how => u16,
            &parameters => *const Parameters, &mut result => *mut Value,
            null_mut() => *mut u8, &mut wrong => *mut u32);
        let shown = match result.kind as u16 {
            8 => {
                let text = result.data as *mut u16;
                // SAFETY: it is a text that already belongs here.
                unsafe {
                    let units = std::slice::from_raw_parts(text, SysStringLen(text) as usize);
                    String::from_utf16_lossy(units)
                }
            }
            3 => (result.data as i32).to_string(),
            4 => f32::from_bits(result.data as u32).to_string(),
            9 => {
                drop(Com(result.data));
                "objeto".into()
            }
            other => format!("tipo {other}"),
        };
        println!("  llamar {id:#x} {how}: {code:#x} {shown} {}", wrong as i32);
    };
    invoke(&range, 0, 2, &mut []);
    invoke(&range, 0, 3, &mut []);
    invoke(&range, 0, 4, &mut [Value::text("DOS y")]);
    invoke(&range, 0, 2, &mut []);
    invoke(&range, 0x206, 2, &mut []);
    invoke(&range, 0x223, 1, &mut [Value::number(1), Value::number(2)]);
    invoke(&range, 0x223, 1, &mut [Value::number(1)]);
    invoke(&range, 0x223, 1, &mut []);
    invoke(&range, 0x223, 1, &mut [Value::number(1); 3]);
    invoke(&range, 0x223, 1, &mut [Value::text("x"), Value::number(2)]);
    invoke(&range, 0x223, 1, &mut [Value::text("1"), Value::number(2)]);
    invoke(&range, 0x9999, 1, &mut []);
    invoke(
        &one.object,
        0xF,
        1,
        &mut [Value::number(2), Value::number(0)],
    );
    invoke(&one.object, 0x5, 2, &mut []);
    invoke(&one.object, 0x5, 4, &mut [Value::number(40)]);
    invoke(&one.object, 0x5, 2, &mut []);
    invoke(
        &one.selection(),
        0x107,
        1,
        &mut [Value::number(1), Value::number(6)],
    );
    invoke(&one.selection(), 0x205, 2, &mut []);
    println!("  {:?}", one.rich.raw());
}
