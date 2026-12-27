//! Una ventana con todos los controles, que cuenta lo que se hace con ellos.

use crate::bars::{button, tb};
use crate::lists::lvm;
use crate::tabs::tcm;
use crate::trees::tvm;
use crate::*;

const TOOLS: u64 = 1;
const TREE: u64 = 2;
const TAB: u64 = 3;
const LIST: u64 = 4;
const SLIDER: u64 = 5;
const PROGRESS: u64 = 6;
const NUMBER: u64 = 7;
const ARROWS: u64 = 8;
const STATUS: u64 = 9;
const EDIT: u64 = 10;

const FILES: [(&str, &str, &str); 14] = [
    ("Zapatos.txt", "12 KB", "Documento de texto"),
    ("canción.mp3", "4.210 KB", "Sonido"),
    ("Ábaco.png", "88 KB", "Imagen"),
    ("banco.xlsx", "31 KB", "Hoja de cálculo"),
    ("Dedal.png", "120 KB", "Imagen"),
    ("erizo.txt", "1 KB", "Documento de texto"),
    ("Farol.mp3", "3.870 KB", "Sonido"),
    ("gato.png", "2.048 KB", "Imagen"),
    ("Hilo.txt", "7 KB", "Documento de texto"),
    ("isla.png", "640 KB", "Imagen"),
    ("Jarra.xlsx", "15 KB", "Hoja de cálculo"),
    ("kilo.txt", "2 KB", "Documento de texto"),
    ("Lápiz.png", "77 KB", "Imagen"),
    ("mapa.png", "9.301 KB", "Imagen"),
];

/// Mensaje propio.
const EDITING: u32 = 0x8000;

const VIEWS: [i64; 4] = [1, 0, 2, 3];

/// Un control de la ventana.
fn item(window: Handle, id: u64) -> Control {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetDlgItem(window: Handle, id: i32) -> Handle;
    }
    // La lista y el campo están dentro de las pestañas.
    // SAFETY: no lleva punteros.
    unsafe {
        match GetDlgItem(window, id as i32) {
            0 => Control(GetDlgItem(GetDlgItem(window, TAB as i32), id as i32)),
            found => Control(found),
        }
    }
}

fn say(window: Handle, text: &str) {
    println!("{text}");
    let text = wide(text);
    item(window, STATUS).send(0x40B, 0, text.as_ptr() as u64);
}

unsafe extern "system" fn procedure(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    // SAFETY: son los datos que manda Windows.
    unsafe {
        match message {
            // WM_SIZE.
            5 => arrange(window),
            EDITING => say(window, "cambiando un nombre"),
            // WM_HSCROLL.
            0x114 if l == item(window, SLIDER).0 => {
                let position = item(window, SLIDER).send(0x400, 0, 0);
                item(window, PROGRESS).send(0x402, position as u64, 0);
                say(window, &format!("deslizador: {position}"));
            }
            COMMAND if w & 0xFFFF >= 100 => {
                let command = w as i32 & 0xFFFF;
                say(window, &format!("orden {command}"));
                if let Some(view) = VIEWS.get(command as usize - 100) {
                    item(window, LIST).send(lvm::SET_VIEW, *view as u64, 0);
                }
            }
            NOTIFY => return noticed(window, field(l, 8), field(l, 16), l),
            // WM_SETFOCUS.
            7 => {
                SetFocus(item(window, TREE).0);
            }
            2 => PostQuitMessage(0),
            _ => return DefWindowProcW(window, message, w, l),
        }
        0
    }
}

unsafe fn noticed(window: Handle, id: u64, code: i32, l: u64) -> u64 {
    // SAFETY: es la estructura de cada aviso.
    unsafe {
        match (id, code) {
            // LVN_ITEMCHANGED: solo cuando elige.
            (LIST, -101) if field::<u32>(l, 32) & !field::<u32>(l, 36) & 2 != 0 => {
                let name = lists::text(&item(window, LIST), field(l, 24), 0, 100).1;
                let count = item(window, LIST).send(lvm::SELECTED_COUNT, 0, 0);
                say(window, &format!("elegido «{name}», en total {count}"));
            }
            (LIST, -108) => {
                let column: i32 = field(l, 28);
                let list = item(window, LIST);
                say(window, &format!("ordenar por la columna {column}"));
                list.send(
                    lvm::SORT_BY_INDEX,
                    column as u64,
                    by_text as *const () as u64,
                );
            }
            (LIST, -114) => say(window, &format!("abrir {}", field::<i32>(l, 24))),
            // El cuadro todavía no está: se dice cuando ya se pueda escribir en él.
            (LIST, -175) | (TREE, -459) => {
                PostMessageW(window, EDITING, 0, 0);
            }
            // Se acepta cualquier nombre.
            (LIST, -176) | (TREE, -460) if field::<u64>(l, 48) != 0 => {
                say(window, &format!("nuevo nombre «{}»", text_at(field(l, 48))));
                return 1;
            }
            (TREE, -451) => {
                let chosen = field(l, 88 + 8);
                say(
                    window,
                    &format!("rama «{}»", trees::name(&item(window, TREE), chosen)),
                );
            }
            (TAB, -551) => {
                let current = item(window, TAB).send(tcm::CURRENT, 0, 0);
                show_page(window, current);
                say(window, &format!("pestaña {current}"));
            }
            (TOOLS, -710) => say(window, "flecha de un botón"),
            // TTN_GETDISPINFOW: `NMTTDISPINFOW` tiene sitio para 80 letras.
            (_, -530) => {
                let tip = match field::<u64>(l, 8) {
                    100 => "Detalles",
                    101 => "Iconos",
                    102 => "Iconos pequeños",
                    103 => "Lista",
                    104 => "Marcar",
                    _ => "Más cosas",
                };
                for (at, unit) in wide(tip).into_iter().enumerate() {
                    put(l, 32 + 2 * at, unit);
                }
                println!("aviso emergente «{tip}»");
            }
            _ => {}
        }
        0
    }
}

unsafe extern "system" fn by_text(first: i64, second: i64, _: i64) -> i32 {
    let window = MAIN.get();
    let list = item(window, LIST);
    let name = |at: i64| lists::text(&list, at as i32, 0, 100).1.to_lowercase();
    name(first).cmp(&name(second)) as i32
}

/// Lo que avisa la lista llega a las pestañas, que la contienen: pasa a la ventana.
unsafe extern "system" fn pass_on(tab: Handle, m: u32, w: u64, l: u64, _: u64, to: u64) -> u64 {
    // SAFETY: son los datos que manda Windows.
    unsafe {
        match m {
            NOTIFY => SendMessageW(to, m, w, l),
            _ => images::DefSubclassProc(tab, m, w, l),
        }
    }
}

fn show_page(window: Handle, current: i64) {
    // SAFETY: no llevan punteros.
    unsafe {
        ShowWindow(item(window, LIST).0, if current == 0 { 5 } else { 0 });
        ShowWindow(item(window, EDIT).0, if current == 0 { 0 } else { 5 });
    }
}

fn arrange(window: Handle) {
    let area = Control(window).client();
    let (tools, status, tab) = (item(window, TOOLS), item(window, STATUS), item(window, TAB));
    tools.send(tb::AUTO_SIZE, 0, 0);
    status.send(5, 0, 0);
    let mut parts = [area.right - 160, -1];
    status.with(0x404, 2, &mut parts);
    let (top, bottom) = (tools.place().bottom + 6, status.place().top - 6);
    let line = bottom - 28;
    // SAFETY: no llevan punteros.
    unsafe {
        let tree = item(window, TREE);
        MoveWindow(tree.0, 6, top, 190, line - top - 6, 1);
        MoveWindow(tab.0, 202, top, area.right - 208, line - top - 6, 1);
        let mut page = tab.client();
        tab.with(tcm::ADJUST, 0, &mut page);
        let (w, h) = (page.right - page.left, page.bottom - page.top);
        MoveWindow(item(window, LIST).0, page.left, page.top, w, h, 1);
        MoveWindow(
            item(window, EDIT).0,
            page.left + 8,
            page.top + 8,
            w - 16,
            23,
            1,
        );
        MoveWindow(item(window, SLIDER).0, 6, line, 190, 28, 1);
        MoveWindow(
            item(window, PROGRESS).0,
            204,
            line + 5,
            area.right - 204 - 90,
            18,
            1,
        );
        MoveWindow(item(window, NUMBER).0, area.right - 80, line + 2, 74, 23, 1);
        let number = item(window, NUMBER).0;
        item(window, ARROWS).send(0x469, number, 0);
    }
}

thread_local! {
    static MAIN: Cell<Handle> = const { Cell::new(0) };
}

fn fill(window: Handle) {
    let images = images::sample(16, 3);
    let tools = Control::new("ToolbarWindow32", 0x900, [0, 0, 0, 0], window, TOOLS);
    tools.send(tb::STRUCT_SIZE, size_of::<bars::Button>() as u64, 0);
    tools.send(tb::SET_EXTENDED, 0, 1);
    tools.send(tb::IMAGES, 0, images);
    let mut buttons = [
        button(0, 100, 2 | 4, ""),
        button(1, 101, 2 | 4, ""),
        button(2, 102, 2 | 4, ""),
        button(0, 103, 2 | 4, ""),
        button(0, 0, 1, ""),
        button(1, 104, 2, ""),
        button(2, 105, 8, ""),
        button(1, 106, 0, ""),
    ];
    buttons[0].state = 5;
    buttons[7].state = 0;
    tools.with(tb::ADD, 8, &mut buttons);

    // Con líneas, botones, la raíz y los nombres que se cambian.
    let tree = Control::new("SysTreeView32", 0x1_082F, [0; 4], window, TREE);
    tree.send(tvm::SET_IMAGES, 0, images);
    const LAST: u64 = 0xFFFF_FFFF_FFFF_0002;
    let home = trees::insert(&tree, 0, LAST, "Casa", 1);
    for name in ["Cocina", "Salón", "Alcoba", "Baño"] {
        let room = trees::insert(&tree, home, LAST, name, 2);
        for thing in ["Mesa", "Silla"] {
            trees::insert(&tree, room, LAST, thing, 3);
        }
    }
    trees::insert(&tree, 0, LAST, "Jardín", 4);
    tree.send(tvm::EXPAND, 2, home);
    tree.send(tvm::SELECT, 9, home);

    let tab = Control::new("SysTabControl32", 0x1_0000, [0; 4], window, TAB);
    for (at, name) in ["Archivos", "Buscar", "Más opciones"].iter().enumerate() {
        tabs::insert(&tab, at as u64, name, 0, -1);
    }
    let list = Control::new("SysListView32", 0x1_0209, [0; 4], tab.0, LIST);
    // Fila entera.
    list.send(lvm::SET_EXTENDED, 0, 0x20 | 0x1_0000);
    list.send(lvm::SET_IMAGES, 1, images);
    list.send(lvm::SET_IMAGES, 0, images::sample(32, 3));
    for (at, (name, width, format)) in [("Nombre", 130, 0), ("Tamaño", 80, 1), ("Tipo", 140, 0)]
        .into_iter()
        .enumerate()
    {
        lists::column(&list, at as i32, name, width, format);
    }
    for (at, (name, size, kind)) in (0..).zip(FILES) {
        lists::insert(&list, at, name, at as i64);
        lists::set_text(&list, at, 1, size);
        lists::set_text(&list, at, 2, kind);
    }
    create(
        "Edit",
        "un texto",
        CHILD | BORDER | 0x1_0080,
        [0; 4],
        tab.0,
        EDIT,
    );

    let slider = Control::new("msctls_trackbar32", 0x1_0001, [0; 4], window, SLIDER);
    slider.send(0x406, 1, pair(0, 100));
    slider.send(0x414, 10, 0);
    slider.send(0x405, 1, 40);
    let progress = Control::new("msctls_progress32", 0, [0; 4], window, PROGRESS);
    progress.send(0x402, 40, 0);
    let number = Control::new("Edit", BORDER | 0x1_2000, [0; 4], window, NUMBER);
    // Dentro del campo, a la derecha, con el número escrito y con las flechas del teclado.
    let arrows = Control::new("msctls_updown32", 2 | 4 | 0x20, [0; 4], window, ARROWS);
    arrows.send(0x469, number.0, 0);
    arrows.send(0x46F, 0, 50);
    arrows.send(0x471, 0, 7);
    let status = Control::new("msctls_statusbar32", 0x100, [0; 4], window, STATUS);
    let text = wide("14 elementos");
    status.send(0x40B, 1, text.as_ptr() as u64);
}

pub fn interactive() {
    register("Controles comunes", procedure, 16);
    let area = [60, 40, 660, 460];
    // Con el borde y los botones de siempre, y sin dibujar debajo de los controles.
    const STYLE: u32 = 0x00CF_0000 | 0x0200_0000;
    let window = create("Controles comunes", "Controles comunes", STYLE, area, 0, 0);
    MAIN.set(window);
    fill(window);
    // SAFETY: la función es de aquí.
    unsafe { images::SetWindowSubclass(item(window, TAB).0, pass_on, 1, window) };
    arrange(window);
    // SAFETY: los punteros son válidos durante cada llamada.
    unsafe {
        ShowWindow(window, 5);
        SetFocus(item(window, TREE).0);
        println!("ventana lista");
        let mut message = Message::default();
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    println!("adiós");
}
