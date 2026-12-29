//! Character and paragraph formatting, and links.

use crate::*;

const BOLD: u32 = 1;
const ITALIC: u32 = 2;
const UNDERLINE: u32 = 4;
const PROTECTED: u32 = 0x10;
const LINK: u32 = 0x20;
const COLOR: u32 = 0x4000_0000;
const SIZE: u32 = 0x8000_0000;
const SELECTION: u64 = 1;
const WORD: u64 = 2;
const ALL: u64 = 4;

pub fn describe(format: &Format) -> String {
    format!(
        "{:#x} {:#x} {} {} {:#x} «{}» {} {:#x} {} {}",
        format.mask,
        format.effects,
        format.height,
        format.offset,
        format.color,
        format.name(),
        format.weight,
        format.back,
        format.spacing,
        format.underline,
    )
}

pub fn describe_paragraph(format: &Paragraph) -> String {
    format!(
        "{:#x} n{} e{:#x} [{} {} {}] a{} {:?} [{} {} {} {}] {} {} {}",
        format.mask,
        format.numbering,
        format.effects,
        format.start,
        format.right,
        format.offset,
        format.alignment,
        &format.tabs[..format.tab_count.clamp(0, 32) as usize],
        format.before,
        format.after,
        format.line_spacing,
        format.rule,
        format.number_start,
        format.number_style,
        format.number_tab,
    )
}

/// Whether it is underlined when a program gives the effect, the kind of line or both. Giving back
/// what was read from something that is not underlined must not underline it.
pub fn underlines() {
    const KIND: u32 = 0x80_0000;
    const BOTH: u32 = UNDERLINE | KIND;
    let rich = Rich::new();
    rich.set("hola");
    for before in [0, UNDERLINE] {
        let mut all = Vec::new();
        for (mask, effects, kind) in [
            (KIND, 0, 0),
            (KIND, 0, 1),
            (KIND, 0, 8),
            (BOTH, 0, 0),
            (BOTH, 0, 1),
            (BOTH, 0, 8),
            (BOTH, UNDERLINE, 0),
            (BOTH, UNDERLINE, 1),
            (BOTH, UNDERLINE, 8),
            (UNDERLINE, UNDERLINE, 0),
            (UNDERLINE, 0, 8),
        ] {
            rich.set_format(ALL, Format::new(UNDERLINE, before));
            let mut asked = Format::new(mask, effects);
            asked.underline = kind;
            rich.set_format(ALL, asked);
            let now = rich.format(false);
            all.push((now.effects & UNDERLINE != 0, now.underline));
        }
        println!("  subrayado, antes {before}: {all:?}");
    }
    let mut same = rich.format(false);
    rich.set_format(ALL, Format::new(UNDERLINE, 0));
    same.effects = rich.format(false).effects;
    rich.set_format(ALL, same);
    let now = rich.format(false).effects & UNDERLINE != 0;
    println!("  subrayado al devolver lo leído: {now}");
}

fn letters() {
    let rich = Rich::new();
    println!("  normal: {}", describe(&rich.format(false)));
    let whole = rich.format(false);
    println!(
        "  completo: {} {} {} {}",
        whole.size, whole.charset, whole.pitch, whole.underline_color
    );
    println!("  tipo: {}", describe(&rich.format(true)));
    let mut base = Format::face("Segoe UI");
    (base.mask, base.height) = (base.mask | SIZE, 200);
    println!("  poner a todo: {}", rich.set_format(ALL, base));
    println!("  normal: {}", describe(&rich.format(false)));
    rich.set("uno dos tres\rcuatro cinco");
    rich.select(4, 7);
    println!(
        "  negrita: {}",
        rich.set_format(SELECTION, Format::new(BOLD, BOLD))
    );
    rich.select(6, 10);
    let mut red = Format::new(COLOR | ITALIC, ITALIC);
    red.color = 0xFF;
    println!("  roja: {}", rich.set_format(SELECTION, red));
    for (first, last) in [
        (4, 6),
        (4, 7),
        (0, 24),
        (4, 4),
        (5, 5),
        (7, 7),
        (10, 10),
        (11, 12),
        (24, 24),
        (6, 7),
    ] {
        rich.select(first, last);
        println!("  de {first} a {last}: {}", describe(&rich.format(true)));
    }
    // With nothing selected, it is for what is typed.
    rich.select(2, 2);
    println!(
        "  al escribir: {}",
        rich.set_format(SELECTION, Format::new(UNDERLINE, UNDERLINE))
    );
    println!("  tipo: {}", describe(&rich.format(true)));
    rich.type_text("X");
    println!("  tipo: {}", describe(&rich.format(true)));
    rich.select(2, 3);
    println!("  escrita: {}", describe(&rich.format(true)));
    rich.select(2, 2);
    println!("  delante: {}", describe(&rich.format(true)));
    rich.select(16, 16);
    println!(
        "  a la palabra: {}",
        rich.set_format(SELECTION | WORD, Format::new(BOLD, BOLD))
    );
    for (first, last) in [(13, 14), (14, 20), (20, 21)] {
        rich.select(first, last);
        println!("  de {first} a {last}: {}", describe(&rich.format(true)));
    }
    rich.select(1, 2);
    rich.set("otra vez");
    println!("  tras cambiar el texto: {}", describe(&rich.format(true)));
    // The old size, and one that is not valid.
    let mut old = Format::new(BOLD, BOLD);
    old.size = 92;
    println!("  antiguo: {}", rich.set_format(ALL, old));
    println!("  normal: {}", describe(&rich.format(false)));
    old.size = 50;
    println!("  no vale: {}", rich.set_format(ALL, old));
    println!("  tipo: {}", describe(&rich.format(true)));
    let mut weight = Format::new(0x40_0000, 0);
    weight.weight = 600;
    rich.set_format(ALL, weight);
    println!("  con grosor: {}", describe(&rich.format(true)));
    let mut back = Format::new(0x400_0000, 0);
    back.back = 0x00FFFF;
    rich.set_format(ALL, back);
    println!("  con fondo: {}", describe(&rich.format(true)));
    let mut double = Format::new(0x80_0000, 0);
    double.underline = 3;
    rich.set_format(ALL, double);
    println!("  subrayado doble: {}", describe(&rich.format(true)));
    rich.set_format(ALL, Format::new(0x3_0000, 0x1_0000));
    println!("  subíndice: {}", describe(&rich.format(true)));
    rich.send(em::SET_SELECTION, 0, u64::MAX);
    for change in [2i64, 1, 1, 3, 12, 30, -1, -40, -9, -20] {
        let answer = rich.send(em::SET_SIZE, change as u64, 0);
        println!("  tamaño {change}: {answer} {}", rich.format(true).height);
    }
    rich.set("a");
    rich.select(0, 1);
    println!("  tras cambiar el texto: {}", describe(&rich.format(true)));
    rich.set_format(0, Format::new(BOLD | ITALIC, ITALIC));
    println!(
        "  normal cambiada: {} {:#x}",
        describe(&rich.format(false)),
        rich.format(true).effects
    );
    rich.set("b");
    println!("  tras cambiar el texto: {}", describe(&rich.format(true)));
    let font = {
        #[link(name = "gdi32")]
        unsafe extern "system" {
            fn CreateFontW(
                h: i32,
                w: i32,
                e: i32,
                o: i32,
                weight: i32,
                italic: u32,
                under: u32,
                strike: u32,
                charset: u32,
                out: u32,
                clip: u32,
                quality: u32,
                pitch: u32,
                name: *const u16,
            ) -> Handle;
        }
        let name = wide("Courier New");
        // SAFETY: the name is valid during the call.
        unsafe { CreateFontW(-16, 0, 0, 0, 700, 0, 1, 0, 0, 0, 0, 0, 0, name.as_ptr()) }
    };
    rich.send(0x30, font, 0);
    println!("  con WM_SETFONT: {}", describe(&rich.format(true)));
    println!("  normal: {}", describe(&rich.format(false)));
}

fn paragraphs() {
    let rich = Rich::new();
    println!("  normal: {}", describe_paragraph(&rich.paragraph()));
    rich.set("uno\rdos\rtres\rcuatro");
    rich.select(5, 9);
    let mut centered = Paragraph::new(8);
    centered.alignment = 3;
    println!("  centrar: {}", rich.set_paragraph(centered));
    for at in [0, 4, 8, 13] {
        rich.select(at, at);
        println!("  en {at}: {}", describe_paragraph(&rich.paragraph()));
    }
    rich.select(0, 10);
    println!("  varios: {}", describe_paragraph(&rich.paragraph()));
    let mut list = Paragraph::new(0x20 | 1 | 4 | 0x10 | 0x40 | 0x80 | 0x100);
    (list.numbering, list.start, list.offset) = (1, 300, 200);
    (list.tab_count, list.tabs[0], list.tabs[1]) = (2, 1000, 3000);
    (list.before, list.after, list.rule) = (100, 50, 2);
    rich.select(1, 1);
    println!("  lista: {}", rich.set_paragraph(list));
    println!("  queda: {}", describe_paragraph(&rich.paragraph()));
    // Relative, and what a new paragraph inherits.
    let mut more = Paragraph::new(0x8000_0000);
    more.start = 100;
    rich.set_paragraph(more);
    println!("  más sangría: {}", describe_paragraph(&rich.paragraph()));
    rich.select(3, 3);
    rich.type_text("\rnuevo");
    println!("  nuevo: {}", describe_paragraph(&rich.paragraph()));
    rich.show("texto");
    // When two are joined, that of the second or that of the first applies.
    rich.select(8, 9);
    rich.replace("");
    println!("  juntos: {}", describe_paragraph(&rich.paragraph()));
    rich.set("a\rb");
    println!(
        "  tras cambiar el texto: {}",
        describe_paragraph(&rich.paragraph())
    );
    let mut wrong = Paragraph::new(8);
    wrong.alignment = 9;
    println!("  no vale: {}", rich.set_paragraph(wrong));
    println!("  queda: {}", describe_paragraph(&rich.paragraph()));
}

fn protected() {
    let rich = Rich::new();
    rich.set("uno dos tres");
    rich.select(4, 7);
    rich.set_format(SELECTION, Format::new(PROTECTED, PROTECTED));
    rich.send(em::SET_EVENTS, 0, 0x20_0000);
    for forbid in [true, false] {
        FORBID.set(forbid);
        rich.select(5, 6);
        logged(|| rich.type_text("X"));
        rich.show("tecleado");
        logged(|| rich.replace("Y"));
        rich.show("cambiado");
        logged(|| rich.set_format(SELECTION, Format::new(BOLD, BOLD)));
    }
    rich.send(em::SET_EVENTS, 0, 0);
    rich.select(5, 6);
    rich.type_text("Z");
    rich.show("sin avisos");
}

/// Which pieces are links.
fn links_in(rich: &Rich) -> Vec<(usize, usize)> {
    let count = rich.text().replace("\r\n", "\r").encode_utf16().count();
    let is_link = |at: usize| {
        rich.select(at as i32, at as i32 + 1);
        rich.format(true).effects & LINK != 0
    };
    let mut found: Vec<(usize, usize)> = Vec::new();
    for at in (0..count).filter(|&at| is_link(at)) {
        match found.last_mut() {
            Some(last) if last.1 == at => last.1 = at + 1,
            _ => found.push((at, at + 1)),
        }
    }
    found
}

fn links() {
    let rich = Rich::new();
    println!(
        "  busca enlaces: {} {} {}",
        rich.send(em::FINDS_LINKS, 0, 0),
        rich.send(em::FIND_LINKS, 1, 0),
        rich.send(em::FINDS_LINKS, 0, 0)
    );
    for text in [
        "ver http://ejemplo.es/a?b=1&c=2 y ya",
        "https://a.b.c/d_e-f. Otra (http://x.es) fin",
        "www.ejemplo.es y ftp.ejemplo.es",
        "correo: mailto:yo@ejemplo.es, o yo@ejemplo.es",
        "file://c/uno.txt, ftp://sitio/x; news:grupo",
        "nada http:// aquí https:/x",
        "<http://a.es/b c> \"http://d.es\" 'http://e.es'",
        "xhttp://a.es http://a.es/ñ\rhttp://b.es!",
        "HTTP://GRANDE.ES/X tel:12345 \\\\equipo\\carpeta",
        "http://a.es/(uno) http://a.es/b, http://a.es/b...",
        "http://a.es:80/x#y http://1.2.3.4/ http://a",
    ] {
        rich.set(text);
        println!("  {text:?}: {:?}", links_in(&rich));
    }
    rich.set("");
    rich.type_text("ir a http://a.es ya");
    println!("  al teclear: {:?}", links_in(&rich));
    rich.select(12, 13);
    rich.type_text(" ");
    println!("  al partirlo: {:?}", links_in(&rich));
    rich.set("http://a.es");
    rich.select(0, 11);
    println!("  enlace: {}", describe(&rich.format(true)));
    rich.send(em::FIND_LINKS, 0, 0);
    rich.set("http://a.es");
    println!("  sin buscar: {:?}", links_in(&rich));
}

pub fn compare() {
    letters();
    paragraphs();
    protected();
    links();
}
