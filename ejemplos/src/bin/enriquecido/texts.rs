//! Text, positions, lines and searches.

use crate::*;

/// Piece of text with `EM_GETTEXTRANGE`.
pub fn range(rich: &Rich, first: i32, last: i32) -> String {
    #[repr(C, packed(4))]
    struct Asked(i32, i32, *mut u16);
    let mut text = [0xAAAAu16; 200];
    let count = rich.with(
        em::TEXT_RANGE,
        0,
        &mut Asked(first, last, text.as_mut_ptr()),
    );
    format!(
        "{:?} {count}",
        String::from_utf16_lossy(&text[..count.max(0) as usize])
    )
}

fn length(rich: &Rich, flags: u32, page: u32) -> i64 {
    let asked = [flags, page];
    rich.send(em::TEXT_LENGTH_EX, asked.as_ptr() as u64, 0)
}

/// `EM_GETTEXTEX`.
fn text_ex(rich: &Rich, flags: u32, page: u32, room: u32) -> String {
    let mut buffer = [0x5Au8; 400];
    let asked = [room, flags, page, 0, 0, 0, 0];
    let count = rich.send(
        em::GET_TEXT_EX,
        asked.as_ptr() as u64,
        buffer.as_mut_ptr() as u64,
    );
    if page == 1200 {
        let units: Vec<u16> = buffer
            .chunks(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|&unit| unit != 0)
            .collect();
        return format!("{:?} {count}", String::from_utf16_lossy(&units));
    }
    let end = buffer.iter().position(|&byte| byte == 0).unwrap_or(400);
    format!("{:x?} {count}", &buffer[..end])
}

fn find(rich: &Rich, flags: u64, first: i32, last: i32, text: &str) -> String {
    #[repr(C, packed(4))]
    struct Asked(i32, i32, *const u16, i32, i32);
    let text = wide(text);
    let mut asked = Asked(first, last, text.as_ptr(), -7, -7);
    let found = rich.with(em::FIND_EX, flags, &mut asked);
    let again = rich.with(em::FIND, flags, &mut asked);
    let (start, end) = (asked.3, asked.4);
    format!("{found} {again} [{start} {end}]")
}

fn classes() {
    for name in ["RICHEDIT50W", "RichEdit20W", "RichEdit20A", "RICHEDIT"] {
        let mut class = [0; 9];
        // SAFETY: the pointers are valid during the call.
        let found = unsafe { GetClassInfoW(0, wide(name).as_ptr(), &mut class) };
        println!("  clase {name}: {} {:#x}", found != 0, class[0] as u32);
    }
}

fn reading() {
    let rich = Rich::new();
    println!("  vacío: {:?} {}", rich.text(), length(&rich, 0, 1200));
    println!(
        "  poner: {}",
        rich.set("uno\r\ndos tres\n\r\rcuatro ñ€😀\r\r\nfin")
    );
    rich.show("texto");
    println!("  largo: {}", rich.send(GET_TEXT_LENGTH, 0, 0));
    for (flags, page) in [
        (0, 1200),
        (1, 1200),
        (2, 1200),
        (8, 1200),
        (0, 1252),
        (1, 65001),
        (0x10, 1200),
        (0x11, 65001),
        (8, 65001),
        (0x18, 1200),
        (9, 1200),
        (2, 65001),
        (3, 1252),
        (10, 65001),
        (0, 65001),
        (0x12, 65001),
    ] {
        println!("  largo {flags:#x} {page}: {}", length(&rich, flags, page));
    }
    for (flags, page, room) in [
        (0, 1200, 400),
        (1, 1200, 400),
        (0, 1200, 10),
        (0, 1200, 11),
        (0, 1252, 400),
        (1, 65001, 400),
        (0, 65001, 6),
    ] {
        println!(
            "  leer {flags} {page} {room}: {}",
            text_ex(&rich, flags, page, room)
        );
    }
    rich.select(2, 7);
    println!("  leer lo elegido: {}", text_ex(&rich, 2, 1200, 400));
    let mut text = [0u16; 100];
    let count = rich.with(em::SELECTED_TEXT, 0, &mut text);
    println!(
        "  elegido: {count} {:?}",
        String::from_utf16_lossy(&text[..count as usize])
    );
    for (first, last) in [
        (0, 5),
        (0, -1),
        (3, 4),
        (5, 2),
        (20, 100),
        (100, 200),
        (-1, 3),
    ] {
        println!("  trozo {first} {last}: {}", range(&rich, first, last));
    }
    for size in [0, 1, 5, 6] {
        let mut text = [0x5Au16; 10];
        let count = rich.send(GET_TEXT, size, text.as_mut_ptr() as u64);
        println!(
            "  leer {size}: {count} {:?}",
            String::from_utf16_lossy(&text)
        );
    }
}

fn selecting() {
    let rich = Rich::new();
    rich.set("uno\rdos tres\r\rfin");
    rich.send(em::SET_EVENTS, 0, 0x8_0000);
    for (first, last) in [
        (0, 3),
        (3, 0),
        (0, -1),
        (-1, -1),
        (-1, 3),
        (5, -1),
        (5, 100),
        (100, 200),
        (17, 17),
        (18, 18),
        (4, 2),
    ] {
        let answer = logged(|| rich.select(first, last));
        println!(
            "  elegir {first} {last}: {answer} {:?} {}",
            rich.selection(),
            rich.send(em::SELECTION_TYPE, 0, 0)
        );
    }
    rich.select(4, 9);
    for (first, last) in [(2, 5), (5, 2), (-1, 0), (0, -1), (3, 300), (-2, -5)] {
        let answer = rich.send(em::SET_SELECTION, first as u64, last as i64 as u64);
        println!(
            "  EM_SETSEL {first} {last}: {answer} {:?}",
            rich.selection()
        );
    }
    println!("  EM_GETSEL: {:#x}", rich.send(em::GET_SELECTION, 0, 0));
}

fn lines() {
    let rich = Rich::new();
    println!("  líneas de nada: {}", rich.send(em::LINE_COUNT, 0, 0));
    rich.set("uno\rdos tres\r\rfin\r");
    println!("  líneas: {}", rich.send(em::LINE_COUNT, 0, 0));
    rich.select(6, 9);
    for line in -1..7 {
        let mut text = [0u16; 50];
        text[0] = 50;
        let count = rich.send(em::GET_LINE, line as u64, text.as_mut_ptr() as u64);
        println!(
            "  línea {line}: empieza en {}, {count} {:?}",
            rich.send(em::LINE_START, line as u64, 0),
            String::from_utf16_lossy(&text[..count.max(0) as usize])
        );
    }
    for at in [-1, 0, 3, 4, 12, 13, 14, 16, 17, 18, 19, 50] {
        println!(
            "  en {at}: línea {} {}, largo {}",
            rich.send(em::LINE_OF, at as u64, 0),
            rich.send(em::LONG_LINE_OF, 0, at as u64),
            rich.send(em::LINE_LENGTH, at as u64, 0)
        );
    }
}

fn searching() {
    let rich = Rich::new();
    rich.set("La casa y la Casa, casado.\rcasa_2 CASA");
    for (flags, first, last, text) in [
        (1, 0, -1, "casa"),
        (5, 0, -1, "Casa"),
        (1, 4, -1, "casa"),
        (3, 14, -1, "casa"),
        (0, 40, 0, "casa"),
        (0, -1, 0, "casa"),
        (0, 38, 5, "casa"),
        (4, 30, 0, "Casa"),
        (1, 0, 6, "casa"),
        (1, 0, 7, "casa"),
        (1, 0, -1, ""),
        (1, 0, -1, "nada"),
        (1, 24, -1, ".\rc"),
        (0, 7, 3, "casa"),
        (0, 0, 20, "casa"),
        (1, 20, 0, "casa"),
        (1, 90, 100, "casa"),
    ] {
        println!(
            "  buscar {text:?} {flags} {first} {last}: {}",
            find(&rich, flags, first, last, text)
        );
    }
    rich.set("uno, dos  tres.\rcuatro");
    for code in 2..6 {
        let found: Vec<i64> = [0, 1, 3, 4, 5, 8, 9, 10, 14, 15, 16, 18, 22]
            .map(|at| rich.send(em::FIND_BREAK, code, at))
            .to_vec();
        println!("  palabras {code}: {found:?}");
    }
    let signs = "a_'-@ñ9.\t(€\u{a0}漢";
    rich.set(signs);
    let found: Vec<i64> = (0..signs.chars().count())
        .map(|at| rich.send(em::FIND_BREAK, 3, at as u64))
        .collect();
    println!("  clases: {found:?}");
}

fn replacing() {
    let rich = Rich::new();
    rich.send(em::SET_EVENTS, 0, 0x8_0003);
    logged(|| rich.set("hola"));
    rich.show("puesto");
    println!("  modificado: {}", rich.send(em::IS_MODIFIED, 0, 0));
    rich.select(1, 3);
    logged(|| rich.replace("uno\r\ndos\ntres"));
    rich.show("cambiado");
    println!("  modificado: {}", rich.send(em::IS_MODIFIED, 0, 0));
    rich.ask("no modificado", em::SET_MODIFIED, 0, 0);
    rich.select(0, 2);
    logged(|| rich.replace(""));
    rich.show("borrado");
    for (flags, page, text) in [
        (2, 1200, "nuevo"),
        (0, 1200, "todo\r\notra"),
        (1, 1200, "con vuelta"),
    ] {
        let (asked, text) = ([flags, page], wide(text));
        rich.select(1, 2);
        rich.ask(
            "EM_SETTEXTEX",
            em::SET_TEXT_EX,
            asked.as_ptr() as u64,
            text.as_ptr() as u64,
        );
        rich.show("queda");
        println!("  se puede deshacer: {}", rich.send(em::CAN_UNDO, 0, 0));
    }
    let bytes = "ca\u{F1}a\0".as_bytes();
    let asked = [0u32, 65001];
    rich.ask(
        "en UTF-8",
        em::SET_TEXT_EX,
        asked.as_ptr() as u64,
        bytes.as_ptr() as u64,
    );
    rich.show("queda");
    // SAFETY: the text ends in zero.
    unsafe { SendMessageA(rich.0, SET_TEXT, 0, c"abc".as_ptr() as u64) };
    rich.show("con la forma antigua");
}

fn limits() {
    let rich = Rich::new();
    println!("  tope: {}", rich.send(em::GET_LIMIT, 0, 0));
    rich.ask("tope 5", em::SET_LONG_LIMIT, 0, 5);
    println!("  tope: {}", rich.send(em::GET_LIMIT, 0, 0));
    rich.send(em::SET_EVENTS, 0, 3);
    logged(|| rich.type_text("abcdefg"));
    rich.show("tecleado");
    logged(|| rich.set("abcdefghi"));
    rich.show("puesto");
    rich.select(1, 2);
    logged(|| rich.replace("1234"));
    rich.show("cambiado");
    rich.ask("tope 0", em::SET_LONG_LIMIT, 0, 0);
    println!("  tope: {}", rich.send(em::GET_LIMIT, 0, 0));
}

fn single() {
    let rich = Rich::with_style(es::AUTO_HORIZONTAL);
    rich.set("uno\r\ndos");
    rich.show("una línea");
    println!("  líneas: {}", rich.send(em::LINE_COUNT, 0, 0));
    rich.type_text("a\rb\tc");
    rich.show("tecleado");
    rich.replace("x\r\ny");
    rich.show("cambiado");
    let secret = Rich::with_style(es::AUTO_HORIZONTAL | es::PASSWORD);
    secret.set("clave");
    secret.show("contraseña");
}

fn options() {
    let rich = Rich::new();
    println!(
        "  opciones: {:#x} {:#x}",
        rich.send(em::GET_OPTIONS, 0, 0),
        rich.style()
    );
    for (how, value) in [(1u64, 0x800u64), (2, 0x801), (3, 0x800), (4, 0x1), (1, 0)] {
        let answer = rich.send(em::SET_OPTIONS, how, value);
        println!(
            "  opciones {how} {value:#x}: {answer:#x}, estilo {:#x}",
            // The bar appears and disappears by itself.
            rich.style() & !VERTICAL
        );
    }
    println!(
        "  avisos: {:#x} {:#x} {:#x}",
        rich.send(em::GET_EVENTS, 0, 0),
        rich.send(em::SET_EVENTS, 0, 5),
        rich.send(em::GET_EVENTS, 0, 0)
    );
    println!("  modo: {}", rich.send(em::GET_MODE, 0, 0));
    println!(
        "  fondo: {:#x} {:#x} {:#x}",
        rich.send(em::SET_BACK, 0, 0x123456),
        rich.send(em::SET_BACK, 1, 0),
        rich.send(em::SET_BACK, 0, 0xFFFFFF)
    );
    let (mut up, mut down) = (9u32, 9u32);
    let answer = rich.send(em::GET_ZOOM, &raw mut up as u64, &raw mut down as u64);
    println!("  aumento: {answer} {up} {down}");
    println!(
        "  aumentos: {} {} {}",
        rich.send(em::SET_ZOOM, 3, 2),
        rich.send(em::SET_ZOOM, 0, 5),
        rich.send(em::SET_ZOOM, 6500, 100)
    );
    rich.send(em::GET_ZOOM, &raw mut up as u64, &raw mut down as u64);
    println!("  aumento: {up} {down}");
}

pub fn compare() {
    classes();
    reading();
    selecting();
    lines();
    searching();
    replacing();
    limits();
    single();
    options();
}
