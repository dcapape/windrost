//! A small editor with buttons, which tells what is done with it.

use crate::streams::{load, save};
use crate::*;
use std::cell::Cell;

const TEXT: u64 = 7;
const BUTTONS: [&str; 8] = [
    "Negrita",
    "Cursiva",
    "Subrayado",
    "Rojo",
    "Mayor",
    "Lista",
    "Centro",
    "Guardar y leer",
];
/// The identifier of the first button.
const FIRST: u64 = 101;
const RTF: u64 = 2;

const SAMPLE: &str = r#"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Segoe UI;}{\f1 Courier New;}}
{\colortbl;\red0\green120\blue215;\red200\green0\blue0;\red255\green240\blue120;}
\pard\qc\sa120\cf1\b\fs36 Cuadro con formato\cf0\b0\fs20\par
\pard Letras en \b negrita\b0, \i cursiva\i0, \ul subrayadas\ulnone, \strike tachadas\strike0, \cf2 rojas\cf0, \highlight3 con fondo\highlight0  y \f1 de ancho fijo\f0. Tambi\'e9n H{\sub 2}O y x{\super 2}.\par
\pard\qj\sb80\sa80\fi300 Este p\'e1rrafo est\'e1 ajustado a los dos lados y tiene sangr\'eda en la primera l\'ednea, para ver c\'f3mo se reparte el espacio entre las palabras cuando no caben todas en la misma l\'ednea.\par
\pard{\pntext\'b7\tab}{\*\pn\pnlvlblt}\fi-300\li600 Pan\par{\pntext\'b7\tab}Queso\par
\pard{\pntext 1.\tab}{\*\pn\pnlvlbody\pnstart1\pndec{\pntxta.}}\fi-300\li600 Uno\par{\pntext 2.\tab}Dos\par
\pard Un enlace: http://ejemplo.es/uno y {\field{\*\fldinst{HYPERLINK "http://ejemplo.es/dos"}}{\fldrslt otro con nombre}}.\par
\pard\tx1500\tqr\tx4500 uno\tab dos\tab 3,50\par
\pard\qr A la derecha\par
\pard Final}"#;

thread_local! {
    static RICH: Cell<Handle> = const { Cell::new(0) };
}

/// The text box of the window, without destroying it when dropped.
fn with_rich<T>(action: impl FnOnce(&Rich) -> T) -> T {
    let rich = std::mem::ManuallyDrop::new(Rich(RICH.get()));
    action(&rich)
}

/// Sets or removes an effect on the selection.
fn toggle(rich: &Rich, effect: u32) {
    let old = rich.format(true);
    let is_on = old.mask & old.effects & effect != 0;
    rich.set_format(1, Format::new(effect, if is_on { 0 } else { effect }));
}

fn press(rich: &Rich, button: usize) {
    const COLOR: u32 = 0x4000_0000;
    match button {
        0..=2 => toggle(rich, 1 << button),
        3 => {
            let mut format = Format::new(COLOR, 0);
            format.color = 0x0000C8;
            rich.set_format(1, format);
        }
        4 => {
            rich.send(em::SET_SIZE, 4, 0);
        }
        5 => {
            // Bullets, with room for them.
            let mut format = Paragraph::new(0x25);
            (format.numbering, format.start, format.offset) = (1, 0, 300);
            rich.set_paragraph(format);
        }
        6 => {
            let mut format = Paragraph::new(8);
            format.alignment = 3;
            rich.set_paragraph(format);
        }
        _ => {
            let before = rich.raw();
            let (_, data) = save(rich, RTF);
            rich.set("");
            load(rich, RTF, &data, 100);
            let is_same = rich.raw() == before;
            println!("guardado y leído, igual: {is_same}");
        }
    }
}

unsafe extern "system" fn procedure(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    const MARGIN: i32 = 8;
    const TOP: i32 = 42;
    const SELECTION: u32 = 0x702;
    const LINK: u32 = 0x70B;
    const LEFT_UP: u32 = 0x202;
    // SAFETY: it is the data that Windows sends.
    unsafe {
        match message {
            // WM_SIZE.
            5 => {
                let (width, height) = ((l & 0xFFFF) as i32, (l >> 16 & 0xFFFF) as i32);
                let (width, height) = (width - 2 * MARGIN, height - TOP - MARGIN);
                MoveWindow(RICH.get(), MARGIN, TOP, width, height, 1);
            }
            // WM_SETFOCUS.
            7 => {
                SetFocus(RICH.get());
            }
            COMMAND if (w & 0xFFFF).wrapping_sub(FIRST) < BUTTONS.len() as u64 => {
                let button = ((w & 0xFFFF) - FIRST) as usize;
                with_rich(|rich| press(rich, button));
                SetFocus(RICH.get());
                println!("botón «{}»", BUTTONS[button]);
            }
            NOTIFY if field::<u64>(l, 8) == TEXT => match field::<u32>(l, 16) {
                SELECTION if field::<i32>(l, 24) != field::<i32>(l, 28) => {
                    let mut text = [0u16; 1000];
                    with_rich(|rich| rich.with(em::SELECTED_TEXT, 0, &mut text));
                    let end = text.iter().position(|&unit| unit == 0).unwrap_or(0);
                    println!("elegido {:?}", String::from_utf16_lossy(&text[..end]));
                }
                LINK if field::<u32>(l, 24) == LEFT_UP => {
                    let [from, to]: [i32; 2] = field(l, 44);
                    let text = with_rich(Rich::raw).encode_utf16().collect::<Vec<_>>();
                    let address = &text[from as usize..to as usize];
                    println!("enlace «{}»", String::from_utf16_lossy(address));
                }
                _ => {}
            },
            // WM_DESTROY.
            2 => {
                let text = with_rich(Rich::raw);
                for line in text.split('\r').filter(|line| line.contains("Pan")) {
                    println!("«{line}»");
                }
                PostQuitMessage(0);
            }
            _ => return DefWindowProcW(window, message, w, l),
        }
        0
    }
}

pub fn interactive() {
    /// With the usual border and buttons, and without drawing under the controls.
    const STYLE: u32 = 0x00CF_0000 | 0x0200_0000;
    /// Selection changes and links.
    const EVENTS: u64 = 0x0408_0000;
    register("Editor", procedure);
    let area = [60, 40, 660, 500];
    let window = create("Editor", "Cuadro con formato", STYLE, area, 0, 0);
    let mut x = 8;
    for (id, name) in (FIRST..).zip(BUTTONS) {
        let width = if name.len() > 10 { 110 } else { 68 };
        create(
            "BUTTON",
            name,
            CHILD | VISIBLE,
            [x, 8, width, 26],
            window,
            id,
        );
        x += width + 4;
    }
    let style = es::MULTILINE | es::AUTO_VERTICAL | es::WANT_RETURN | es::KEEP_SELECTION;
    let style = CHILD | VISIBLE | BORDER | VERTICAL | style;
    let rich = create("RICHEDIT50W", "", style, [8, 42, 600, 400], window, TEXT);
    RICH.set(rich);
    with_rich(|rich| {
        rich.send(em::FIND_LINKS, 1, 0);
        load(rich, RTF, SAMPLE.as_bytes(), 1000);
        rich.send(em::SET_EVENTS, 0, EVENTS);
    });
    // SAFETY: the pointers are valid during each call.
    unsafe {
        ShowWindow(window, 5);
        SetFocus(rich);
        println!("ventana lista");
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    println!("adiós");
}
