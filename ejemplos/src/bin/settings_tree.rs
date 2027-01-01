//! Presses the rows of the tree of the settings window and checks that each one opens its page, and
//! only that one. Who presses is `cargo xtask test settings-tree`.

#![allow(non_snake_case)]

use std::cell::Cell;
use std::process::Command;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

// That of `C:\Windows` opens this one and ends, so it could not be closed from here.
const PROGRAM: &str = r"C:\Program Files\Gestor\configuracion\configuracion.exe";
const CLASS: &str = "WindrostSettings";
/// The corner of the window, for the places that are pressed.
const CORNER: (i32, i32) = (34, 27);

/// The title of each page and a name that only that one has.
const PAGES: [(&str, &str); 30] = [
    ("Fecha y hora", "Zona horaria"),
    ("Región", "País o región"),
    ("Números", "Separador de listas"),
    ("Moneda", "Cantidades positivas"),
    ("Idioma", "Añadir un idioma"),
    ("Red", "Dirección física"),
    // The machine of the test has no wifi card.
    ("Wi-Fi", "No hay ninguna tarjeta wifi"),
    ("IPv4", "Máscara de subred"),
    ("IPv6", "Longitud del prefijo"),
    ("Proxy", "Excepciones"),
    // Neither is there a radio, so the row to add a device is not there either.
    ("Bluetooth", "No hay ningún adaptador de Bluetooth"),
    ("Pantalla", "Resolución"),
    ("Luz nocturna", "Horario"),
    ("Tono", "Tono de pantalla"),
    ("Personalización", "Tema"),
    ("Fondo", "Color de fondo"),
    ("Colores", "Color de énfasis"),
    ("Escritorio", "Ordenar por"),
    ("Inicio", "Contenido en reproducción"),
    ("Puntero", "Tipo de puntero"),
    ("Barra de tareas", "Agrupar ventanas"),
    // There is no sound card here.
    ("Sonido", "No hay ningún dispositivo de sonido"),
    ("Programas", "Ningún programa está usando el sonido"),
    ("Teclado", "Retraso"),
    ("Distribuciones", "Añadir una distribución"),
    ("Accesibilidad", "Teclas especiales"),
    ("Ratón", "Botón principal"),
    (
        "Aplicaciones",
        "Al quitar una se abre su desinstalador, que es el que sabe qué puso.",
    ),
    ("Sistema", "Archivo de paginación"),
    ("Acerca de", "Licencia"),
];

/// The rows that go inside another one, with the one they are in.
const INSIDE: [(usize, usize); 18] = [
    (2, 1),
    (3, 1),
    (6, 5),
    (7, 5),
    (8, 5),
    (9, 5),
    (12, 11),
    (13, 11),
    (15, 14),
    (16, 14),
    (17, 14),
    (18, 14),
    (19, 14),
    (20, 14),
    (22, 21),
    (24, 23),
    (25, 23),
    (29, 28),
];

/// What is done in the tree with the mouse and the keyboard, the page that has to be left, and
/// whether its branch is open. The others never are.
const STEPS: [(&str, usize, bool); 14] = [
    ("Sonido", 21, true),
    ("Programas", 22, true),
    ("Red", 5, true),
    ("Proxy", 9, true),
    ("Región", 1, true),
    ("Moneda", 3, true),
    // The page that was inside is hidden, and the row that hides it is chosen.
    ("plegar", 1, false),
    ("desplegar", 1, true),
    // Opening another one with its mark goes to its page.
    ("la marca de Teclado", 23, true),
    ("tres abajo", 26, false),
    ("dos arriba", 21, true),
    // With the first click the rows move, and the second one lands on another.
    ("doble en Teclado", 23, true),
    ("Fecha y hora", 0, false),
    ("Idioma", 4, false),
];

/// The row that is open to see that one.
fn branch(page: usize) -> usize {
    let own = INSIDE.iter().find(|(inside, _)| *inside == page);
    own.map_or(page, |(_, parent)| *parent)
}

/// In which place it is seen, with that branch open.
fn place(page: usize, open: usize) -> usize {
    let is_seen = |page: &usize| branch(*page) == *page || branch(*page) == open;
    (0..page).filter(is_seen).count()
}

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn FindWindowExW(parent: usize, after: usize, class: *const u16, title: *const u16) -> usize;
    fn IsWindowVisible(window: usize) -> i32;
    fn SendMessageW(window: usize, message: u32, w: usize, l: usize) -> isize;
    fn PostMessageW(window: usize, message: u32, w: usize, l: usize) -> i32;
    fn SetWindowPos(
        window: usize,
        after: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn window() -> Option<usize> {
    // SAFETY: the name ends in a null.
    unsafe {
        let window = FindWindowW(wide(CLASS).as_ptr(), null());
        (window != 0 && IsWindowVisible(window) != 0).then_some(window)
    }
}

/// What its controls say, in order: the box to search, the tree, the title and those of the
/// page.
fn texts(window: usize) -> Vec<String> {
    const GET_TEXT: u32 = 0xD;
    let mut all = Vec::new();
    let mut control = 0;
    loop {
        let mut text = [0; 256];
        // SAFETY: how much fits is given.
        let size = unsafe {
            control = FindWindowExW(window, control, null(), null());
            if control == 0 {
                return all;
            }
            SendMessageW(control, GET_TEXT, text.len(), text.as_mut_ptr() as usize)
        };
        all.push(String::from_utf16_lossy(&text[..size.max(0) as usize]));
    }
}

/// The number of the chosen row, counting also those that are hidden, and those that are open.
fn rows(window: usize) -> (Option<usize>, Vec<usize>) {
    const GET_STATE: u32 = 0x1127;
    const IS_OPEN: usize = 0x20;
    const GET_NEXT: u32 = 0x110A;
    const ROOT: usize = 0;
    const NEXT: usize = 1;
    const CHILD: usize = 4;
    const CARET: usize = 9;
    fn list(tree: usize, first: usize, all: &mut Vec<usize>) {
        // SAFETY: only numbers are sent.
        let ask = |what, row| unsafe { SendMessageW(tree, GET_NEXT, what, row) as usize };
        let mut row = first;
        while row != 0 {
            all.push(row);
            list(tree, ask(CHILD, row), all);
            row = ask(NEXT, row);
        }
    }
    // SAFETY: the name ends in a null, and only numbers are sent.
    let (tree, first, wanted) = unsafe {
        let tree = FindWindowExW(window, 0, wide("SysTreeView32").as_ptr(), null());
        (
            tree,
            SendMessageW(tree, GET_NEXT, ROOT, 0) as usize,
            SendMessageW(tree, GET_NEXT, CARET, 0) as usize,
        )
    };
    let mut all = Vec::new();
    list(tree, first, &mut all);
    // SAFETY: only numbers are sent.
    let is_open =
        |row: usize| unsafe { SendMessageW(tree, GET_STATE, row, IS_OPEN) as usize & IS_OPEN != 0 };
    let open = (0..all.len()).filter(|&at| is_open(all[at])).collect();
    (all.iter().position(|&row| row == wanted), open)
}

/// How many rows the tree has, with those that are hidden.
fn count(window: usize) -> isize {
    const COUNT: u32 = 0x1105;
    // SAFETY: the name ends in a null, and only numbers are sent.
    unsafe {
        let tree = FindWindowExW(window, 0, wide("SysTreeView32").as_ptr(), null());
        SendMessageW(tree, COUNT, 0, 0)
    }
}

/// The row, the title, the pages whose controls are there and the rows that are open.
type State = (Option<usize>, String, Vec<usize>, Vec<usize>);

fn state(window: usize) -> State {
    let all = texts(window);
    let mut pages = Vec::new();
    for text in all.iter().skip(3) {
        pages.extend(PAGES.iter().position(|(_, name)| name == text));
    }
    let (chosen, open) = rows(window);
    let title = all.get(2).cloned().unwrap_or_default();
    (chosen, title, pages, open)
}

/// Presses what is seen in a place from here, which is faster than any hand.
fn press_place(window: usize, row: usize) {
    const DOWN: u32 = 0x201;
    const UP: u32 = 0x202;
    const HEIGHT: usize = 32;
    let at = (row * HEIGHT + HEIGHT / 2) << 16 | 76;
    // SAFETY: the name ends in a null, and only numbers are sent.
    unsafe {
        let tree = FindWindowExW(window, 0, wide("SysTreeView32").as_ptr(), null());
        PostMessageW(tree, DOWN, 1, at);
        PostMessageW(tree, UP, 0, at);
    }
}

/// Goes from one page to another as a person would: if it is not seen, through the one it is in.
fn press(window: usize, from: usize, to: usize) {
    let own = branch(to);
    if own != to && own != branch(from) {
        press_place(window, place(own, branch(from)));
        press_place(window, place(to, own));
    } else {
        press_place(window, place(to, branch(from)));
    }
}

fn wait(limit: Duration, what: impl Fn() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < limit {
        if what() {
            return true;
        }
        sleep(Duration::from_millis(10));
    }
    false
}

fn main() {
    const LONG: Duration = Duration::from_secs(20);
    const SHORT: Duration = Duration::from_secs(12);
    let mut child = Command::new(PROGRAM)
        .arg("hora")
        .spawn()
        .expect("no se abre");
    println!("se abre: {}", wait(LONG, || window().is_some()));
    let open = window().unwrap_or_default();
    const NO_ORDER: u32 = 0x4;
    // All the rows have to fit: the places are counted from the first one.
    const SIZE: (i32, i32) = (745, 700);
    // SAFETY: only numbers are given.
    unsafe { SetWindowPos(open, 0, CORNER.0, CORNER.1, SIZE.0, SIZE.1, NO_ORDER) };
    let is_with = |page: usize, is_open: bool| {
        let own = branch(page);
        let has_rows = INSIDE.iter().any(|(_, parent)| *parent == own);
        let opened = if is_open && has_rows {
            vec![own]
        } else {
            Vec::new()
        };
        state(open) == (Some(page), PAGES[page].0.to_owned(), vec![page], opened)
    };
    let is = |page: usize| is_with(page, true);
    println!("empieza bien: {}", wait(SHORT, || is(0)));

    let mut failures = 0;
    for (step, page, is_open) in STEPS {
        println!("pulsa {step}.");
        // The pointer takes its time to arrive. What counts is how long the window goes without
        // answering, which is what it takes to change the page.
        let longest = Cell::new(Duration::ZERO);
        let mut is_right = wait(SHORT, || {
            let start = Instant::now();
            let is_right = is_with(page, is_open);
            longest.set(longest.get().max(start.elapsed()));
            is_right
        });
        // And it stays that way, with another second of the clock.
        sleep(Duration::from_millis(1200));
        is_right &= is_with(page, is_open);
        if is_right {
            println!("  {step}: bien, {} ms", longest.get().as_millis());
        } else {
            failures += 1;
            let (row, title, pages, open) = state(open);
            println!(
                "  {step}: MAL, fila {row:?}, título {title}, páginas {pages:?}, abiertas {open:?}"
            );
        }
    }
    println!("árbol: {} pasos, {failures} fallos", STEPS.len());

    // What is written leaves only the pages that have it, and Enter opens the first one.
    const COLORS: usize = 16;
    let title = |name| state(open).1 == name;
    println!("escribe énfasis.");
    let is_found = wait(SHORT, || title(PAGES[COLORS].0));
    println!("buscado: {is_found} {}", count(open));
    println!("borra lo escrito.");
    println!(
        "todas: {}",
        wait(SHORT, || is(COLORS) && count(open) == PAGES.len() as isize)
    );

    // From each row to each of the others, going there and back.
    let (mut jumps, mut slowest) = (0, Duration::ZERO);
    let mut at = COLORS;
    for first in 0..PAGES.len() {
        // On a busy computer they take long: what is written says that it has not hung.
        println!("desde {}", PAGES[first].0);
        press(open, at, first);
        at = first;
        wait(SHORT, || is(first));
        for to in (first + 1..PAGES.len()).flat_map(|second| [second, first]) {
            let start = Instant::now();
            press(open, at, to);
            if wait(SHORT, || is(to)) {
                jumps += 1;
                slowest = slowest.max(start.elapsed());
            } else {
                println!("  de {at} a {to}: MAL, {:?}", state(open));
            }
            at = to;
        }
    }
    println!(
        "saltos: {jumps} de {}, el más lento {} ms",
        PAGES.len() * (PAGES.len() - 1),
        slowest.as_millis()
    );
    // Without waiting for any: the last one is the one that stays.
    let mut bursts = 0;
    for last in 0..PAGES.len() {
        println!("ráfaga hasta {}", PAGES[last].0);
        for step in 1..=PAGES.len() {
            let to = (last + 7 * step) % PAGES.len();
            press(open, at, to);
            at = to;
        }
        let is_there = wait(SHORT, || is(last));
        sleep(Duration::from_millis(200));
        bursts += usize::from(is_there && is(last));
    }
    println!("ráfagas: {bursts} de {}", PAGES.len());
    println!("cerrar");
    println!("cerrada: {:?}", child.wait().map(|status| status.code()));
}
