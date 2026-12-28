//! Reading and saving, as text and as RTF.

use crate::*;

pub const TEXT: u64 = 1;
pub const RTF: u64 = 2;
pub const SELECTION: u64 = 0x8000;
pub const UNICODE: u64 = 0x10;
pub const UTF8: u64 = 65001 << 16 | 0x20;

/// `EDITSTREAM`.
#[repr(C, packed(4))]
struct Stream {
    cookie: u64,
    error: u32,
    callback: unsafe extern "system" fn(u64, *mut u8, i32, *mut i32) -> u32,
}

struct Reading<'a> {
    data: &'a [u8],
    step: usize,
}

unsafe extern "system" fn give(cookie: u64, target: *mut u8, room: i32, done: *mut i32) -> u32 {
    // SAFETY: the cookie is the one from `load`, and what Windows says fits.
    unsafe {
        let reading = &mut *(cookie as *mut Reading);
        let count = reading.data.len().min(room as usize).min(reading.step);
        target.copy_from_nonoverlapping(reading.data.as_ptr(), count);
        reading.data = &reading.data[count..];
        *done = count as i32;
    }
    0
}

unsafe extern "system" fn take(cookie: u64, data: *mut u8, count: i32, done: *mut i32) -> u32 {
    // SAFETY: the cookie is the one from `save`, and Windows gives that data.
    unsafe {
        let data = std::slice::from_raw_parts(data, count as usize);
        (*(cookie as *mut Vec<u8>)).extend_from_slice(data);
        *done = count;
    }
    0
}

unsafe extern "system" fn fail(_: u64, _: *mut u8, _: i32, _: *mut i32) -> u32 {
    77
}

pub fn load(rich: &Rich, kind: u64, data: &[u8], step: usize) -> (i64, u32) {
    let mut reading = Reading { data, step };
    let mut stream = Stream {
        cookie: &raw mut reading as u64,
        error: 0,
        callback: give,
    };
    let answer = rich.with(em::STREAM_IN, kind, &mut stream);
    (answer, stream.error)
}

pub fn save(rich: &Rich, kind: u64) -> (i64, Vec<u8>) {
    let mut data = Vec::new();
    let mut stream = Stream {
        cookie: &raw mut data as u64,
        error: 0,
        callback: take,
    };
    let answer = rich.with(em::STREAM_OUT, kind, &mut stream);
    (answer, data)
}

/// Pieces with the same format.
pub fn runs(rich: &Rich) {
    let units: Vec<u16> = rich.raw().encode_utf16().collect();
    let mut last = String::new();
    let mut start = 0;
    let write = |from: usize, to: usize, what: &str| {
        if from < to {
            println!(
                "    {:?} {what}",
                String::from_utf16_lossy(&units[from..to])
            );
        }
    };
    for at in 0..units.len() {
        rich.select(at as i32, at as i32 + 1);
        let format = rich.format(true);
        let paragraph = formats::describe_paragraph(&rich.paragraph());
        let now = format!(
            "{:#x} {} {} {:#x} «{}» {:#x} {} | {paragraph}",
            format.effects & !0x400_0000,
            format.height,
            format.offset,
            format.color,
            format.name(),
            format.back,
            format.weight
        );
        if now != last {
            write(start, at, &last);
            (last, start) = (now, at);
        }
    }
    write(start, units.len(), &last);
}

const SAMPLES: [(&str, &str); 15] = [
    ("sencillo", r"{\rtf1\ansi Hola \b mundo\b0 .\par Otra}"),
    (
        "letras y colores",
        r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0\fswiss Arial;}{\f1\fmodern\fprq1 Courier New;}}{\colortbl;\red255\green0\blue0;\red0\green128\blue0;}\f0\fs24 uno \cf1 rojo \cf2\f1\fs20 verde\cf0\f0  \highlight1 fondo\highlight0  \i cursiva {\ul dentro} fuera\i0\par}",
    ),
    (
        "signos",
        "{\\rtf1\\ansi\\ansicpg1252 \\'e1\\'f1 \\u8364? \\{a\\}\\\\ a\\~b\\_c\\emdash\\endash\\lquote x\\rquote\\ldblquote y\\rdblquote\\bullet\\tab z\\line w}",
    ),
    ("un par", r"{\rtf1\ansi \u-10179?\u-8704?}"),
    (
        "saltar",
        r"{\rtf1\ansi{\*\generator Msftedit;}{\info{\title Nada}}{\stylesheet{\s0 Normal;}}{\*\raro {mas} cosas}Si{\uc0\u8364}{\uc2\u8364 ab}c}",
    ),
    (
        "párrafos",
        r"{\rtf1\ansi\pard\qc centro\par\pard\qr derecha\par\pard\li720\fi-360\ri200\tx1000\tx2000 sangrado\par\pard\qj\sb120\sa60\sl360\slmult1 junto\par\pard final}",
    ),
    (
        "listas",
        r"{\rtf1\ansi\pard{\pntext\f0\'B7\tab}{\*\pn\pnlvlblt\pnf1\pnindent0{\pntxtb\'B7}}\fi-360\li720 uno\par{\pntext\f0\'B7\tab}dos\par\pard{\pntext 3.\tab}{\*\pn\pnlvlbody\pnstart3\pndec{\pntxta .}}\fi-360\li720 tres\par\pard cuatro}",
    ),
    (
        "efectos",
        r"{\rtf1\ansi \strike a\strike0\super b\nosupersub\sub c\nosupersub\caps d\caps0\scaps e\scaps0\v f\v0\protect g\protect0\up6 h\up0\dn6 i\dn0\uldb j\ulnone\ulwave k\ul0\plain l}",
    ),
    (
        "enlaces",
        r#"{\rtf1\ansi ver {\field{\*\fldinst{HYPERLINK "http://a.es/x"}}{\fldrslt{aqui}}} y {\field{\*\fldinst{PAGE}}{\fldrslt 3}} ya}"#,
    ),
    ("sin cerrar", r"{\rtf1\ansi uno {\b dos"),
    ("de sobra", r"{\rtf1\ansi uno}} dos"),
    (
        "saltos de línea",
        "{\\rtf1\\ansi uno\r\ndos\r\n\\par\r\n tres\\\r\ncuatro}",
    ),
    (
        "tabla",
        r"{\rtf1\ansi antes\par\trowd\cellx2000\cellx4000\intbl a\cell b\cell\row\pard despu\'e9s}",
    ),
    (
        "cirílico",
        r"{\rtf1\ansi\ansicpg1251\deff0{\fonttbl{\f0\fcharset204 Arial;}{\f1\fcharset0 Arial;}}\f0\'cf\'f0\f1 \'e9}",
    ),
    ("vacío", r"{\rtf1}"),
];

fn texts() {
    let rich = Rich::new();
    rich.set("uno\rdos ñ €\rtres");
    rich.select(2, 6);
    for (name, kind) in [
        ("texto", TEXT),
        ("texto en Unicode", TEXT | UNICODE),
        ("texto en UTF-8", TEXT | UTF8),
        ("lo elegido", TEXT | SELECTION),
    ] {
        let (answer, data) = save(&rich, kind);
        println!("  {name}: {answer} {data:x?}");
    }
    for (name, kind, data) in [
        ("texto", TEXT, &b"a\r\nb\nc\r"[..]),
        ("con ñ", TEXT, b"\xF1\x80"),
        ("en UTF-8", TEXT | UTF8, "ñ€😀".as_bytes()),
        ("en Unicode", TEXT | UNICODE, b"a\0\xF1\0\r\0\n\0b\0"),
        ("no es RTF", RTF, b"hola"),
        ("nada", TEXT, b""),
    ] {
        for step in [2, 1000] {
            rich.set("antes");
            let (count, error) = load(&rich, kind, data, step);
            // Windows sometimes counts only the last thing it has read.
            println!("  leer {name}: {} {error:#x}", (count == 0) as u8);
            rich.show("queda");
        }
    }
    rich.set("abcd");
    rich.select(1, 3);
    println!(
        "  en lo elegido: {:?}",
        load(&rich, TEXT | SELECTION, b"X\r\nY", 9)
    );
    rich.show("queda");
    println!("  se deshace: {}", rich.send(em::CAN_UNDO, 0, 0));
    let mut stream = Stream {
        cookie: 0,
        error: 0,
        callback: fail,
    };
    let answer = rich.with(em::STREAM_IN, TEXT, &mut stream);
    println!("  si falla: {answer} {}", { stream.error });
    rich.show("queda");
}

pub fn compare() {
    texts();
    for (name, data) in SAMPLES {
        let rich = Rich::new();
        rich.send(em::SET_EVENTS, 0, 0x8_0003);
        let answer = logged(|| load(&rich, RTF, data.as_bytes(), 7));
        rich.send(em::SET_EVENTS, 0, 0);
        println!("  {name}: {:?} {:?}", rich.text(), rich.selection());
        if matches!(name, "tabla" | "un par") {
            // Windows has real tables, and changes the font of the drawings.
            continue;
        }
        println!("  letras y error: {answer:?}");
        runs(&rich);
        // What it saves has to read back the same.
        let (_, saved) = save(&rich, RTF);
        if std::env::args().any(|argument| argument == "rtf") {
            println!("{}", String::from_utf8_lossy(&saved));
        }
        let again = Rich::new();
        load(&again, RTF, &saved, 1000);
        println!("  vuelto a leer: {:?}", again.text());
        if name != "enlaces" {
            // Windows saves links with their color.
            runs(&again);
        }
    }
    // Inside another text.
    let rich = Rich::new();
    rich.set("abcd");
    rich.select(1, 3);
    let data = br"{\rtf1\ansi\pard\qc X\b Y\par Z}";
    println!(
        "  en lo elegido: {:?}",
        load(&rich, RTF | SELECTION, data, 1000)
    );
    rich.show("queda");
    runs(&rich);
    rich.select(2, 4);
    let (_, saved) = save(&rich, RTF | SELECTION);
    rich.set("[]");
    rich.select(1, 1);
    load(&rich, RTF | SELECTION, &saved, 1000);
    rich.show("copiado");
    rich.set(r"{\rtf1\ansi puesto con \b WM_SETTEXT}");
    rich.show("como texto");
    rich.replace(r"{\rtf1\ansi cambiado}");
    println!("  cambiado: {:?}", rich.text());
}
