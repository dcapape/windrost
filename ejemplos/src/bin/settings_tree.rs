//! Presses the rows of the tree of the settings window and checks that each one opens its page, and
//! only that one. Who presses is `cargo xtask test settings-tree`.

#![allow(non_snake_case)]

use std::cell::Cell;
use std::process::Command;
use std::ptr::null;
use std::thread::sleep;
use std::time::{Duration, Instant};

const PROGRAM: &str = r"C:\Windows\configuracion.exe";
const CLASS: &str = "WindrostSettings";
/// The corner of the window, for the places that are pressed.
const CORNER: (i32, i32) = (34, 27);

/// The title of each page and a name that only that one has.
const PAGES: [(&str, &str); 14] = [
    ("Fecha y hora", "Zona horaria"),
    ("Región", "País o región"),
    ("Números", "Separador de listas"),
    ("Moneda", "Cantidades positivas"),
    ("Red", "Dirección física"),
    ("IPv4", "Máscara de subred"),
    ("IPv6", "Longitud del prefijo"),
    ("Proxy", "Excepciones"),
    ("Pantalla", "Resolución"),
    ("Luz nocturna", "Horario"),
    ("Tono", "Tono de pantalla"),
    // There is no sound card here.
    ("Sonido", "No hay ningún dispositivo"),
    (
        "Programas",
        "Aquí aparecen los programas que usan el sonido. Ahora no hay ninguno.",
    ),
    ("Acerca de", "Licencia"),
];

/// What is done in the tree with the mouse and the keyboard, and the page that has to be left.
const STEPS: [(&str, usize); 18] = [
    ("fila 1", 1),
    ("fila 2", 2),
    ("fila 3", 3),
    ("fila 4", 4),
    ("fila 5", 5),
    ("fila 6", 6),
    ("fila 7", 7),
    ("fila 8", 8),
    ("fila 9", 9),
    ("fila 10", 10),
    ("fila 11", 11),
    ("fila 12", 12),
    ("fila 13", 13),
    ("fila 3 otra vez", 3),
    // The page that was inside is hidden, and the row that hides it is chosen.
    ("plegar", 1),
    ("desplegar", 1),
    ("tres abajo", 4),
    ("dos arriba", 2),
];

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

/// What its controls say, in order: the tree, the title and those of the page.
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

/// The number of the chosen row, counting also those that are hidden.
fn chosen(window: usize) -> Option<usize> {
    const GET_NEXT: u32 = 0x110A;
    const ROOT: usize = 0;
    const NEXT: usize = 1;
    const CHILD: usize = 4;
    const CARET: usize = 9;
    fn count(tree: usize, first: usize, wanted: usize, at: &mut usize) -> bool {
        // SAFETY: only numbers are sent.
        let ask = |what, row| unsafe { SendMessageW(tree, GET_NEXT, what, row) as usize };
        let mut row = first;
        while row != 0 {
            if row == wanted {
                return true;
            }
            *at += 1;
            if count(tree, ask(CHILD, row), wanted, at) {
                return true;
            }
            row = ask(NEXT, row);
        }
        false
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
    let mut at = 0;
    (wanted != 0 && count(tree, first, wanted, &mut at)).then_some(at)
}

/// The row, the title and the pages whose controls are there.
fn state(window: usize) -> (Option<usize>, String, Vec<usize>) {
    let all = texts(window);
    let mut pages = Vec::new();
    for text in all.iter().skip(2) {
        pages.extend(PAGES.iter().position(|(_, name)| name == text));
    }
    (
        chosen(window),
        all.get(1).cloned().unwrap_or_default(),
        pages,
    )
}

/// Presses a row from here, which is faster than any hand.
fn press(window: usize, row: usize) {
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
    const NO_SIZE_OR_ORDER: u32 = 0x1 | 0x4;
    // SAFETY: only numbers are given.
    unsafe { SetWindowPos(open, 0, CORNER.0, CORNER.1, 0, 0, NO_SIZE_OR_ORDER) };
    let is = |page: usize| state(open) == (Some(page), PAGES[page].0.to_owned(), vec![page]);
    println!("empieza bien: {}", wait(SHORT, || is(0)));

    let mut failures = 0;
    for (step, page) in STEPS {
        println!("pulsa {step}.");
        // The pointer takes its time to arrive. What counts is how long the window goes without
        // answering, which is what it takes to change the page.
        let longest = Cell::new(Duration::ZERO);
        let mut is_right = wait(SHORT, || {
            let start = Instant::now();
            let is_right = is(page);
            longest.set(longest.get().max(start.elapsed()));
            is_right
        });
        // And it stays that way, with another second of the clock.
        sleep(Duration::from_millis(1200));
        is_right &= is(page);
        if is_right {
            println!("  {step}: bien, {} ms", longest.get().as_millis());
        } else {
            failures += 1;
            let (row, title, pages) = state(open);
            println!("  {step}: MAL, fila {row:?}, título {title}, páginas {pages:?}");
        }
    }
    println!("árbol: {} pasos, {failures} fallos", STEPS.len());

    // From each row to each of the others.
    let (mut jumps, mut slowest) = (0, Duration::ZERO);
    for from in 0..PAGES.len() {
        for to in (0..PAGES.len()).filter(|&to| to != from) {
            press(open, from);
            let is_there = wait(SHORT, || is(from));
            let start = Instant::now();
            press(open, to);
            if is_there && wait(SHORT, || is(to)) {
                jumps += 1;
                slowest = slowest.max(start.elapsed());
            } else {
                println!("  de {from} a {to}: MAL, {:?}", state(open));
            }
        }
    }
    println!(
        "saltos: {jumps} de 182, el más lento {} ms",
        slowest.as_millis()
    );
    // Without waiting for any: the last one is the one that stays.
    let mut bursts = 0;
    for last in 0..PAGES.len() {
        for step in 1..=PAGES.len() {
            press(open, (last + 5 * step) % PAGES.len());
        }
        let is_there = wait(SHORT, || is(last));
        sleep(Duration::from_millis(200));
        bursts += usize::from(is_there && is(last));
    }
    println!("ráfagas: {bursts} de 14");
    println!("cerrar");
    println!("cerrada: {:?}", child.wait().map(|status| status.code()));
}
