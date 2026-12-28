//! The toolbar the user customizes.

use crate::*;

const DELETE: u32 = 0x416;
const BUTTON: u32 = 0x417;
const COUNT: u32 = 0x418;
const STRUCT_SIZE: u32 = 0x41E;
const AREA: u32 = 0x41D;
const AUTO_SIZE: u32 = 0x421;
const LOAD_IMAGES: u32 = 0x432;
const ADD: u32 = 0x444;
const SAVE: u32 = 0x44C;

const SEPARATOR: u8 = 1;

/// `TBBUTTON`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Button {
    image: i32,
    command: i32,
    state: u8,
    style: u8,
    reserved: [u8; 6],
    data: u64,
    text: i64,
}

/// All those that can be added: standard image, command and name.
const KNOWN: [(i32, i32, &str); 6] = [
    (0, 100, "Cortar"),
    (1, 101, "Copiar"),
    (2, 102, "Pegar"),
    (3, 103, "Deshacer"),
    (8, 104, "Guardar"),
    (14, 105, "Imprimir"),
];

fn button(at: usize) -> Button {
    let (image, command, _) = KNOWN[at];
    Button {
        image,
        command,
        state: 4,
        text: -1,
        ..Button::default()
    }
}

pub fn told(code: i32, l: u64) -> u64 {
    const GET_BUTTON: i32 = -720;
    const CAN_INSERT: i32 = -706;
    const CAN_DELETE: i32 = -707;
    const CHANGED: i32 = -708;
    const START: i32 = -703;
    const END: i32 = -704;
    match code {
        // Everything is allowed.
        CAN_INSERT | CAN_DELETE => 1,
        // SAFETY: it is an `NMTOOLBARW`.
        GET_BUTTON => unsafe {
            let at = field::<i32>(l, 24) as usize;
            if at >= KNOWN.len() {
                return 0;
            }
            ((l + 32) as *mut Button).write(button(at));
            give(field(l, 72), field(l, 64), KNOWN[at].2);
            1
        },
        CHANGED if READY.get() => {
            // SAFETY: the window is the one that notifies.
            println!("barra: {:?}", commands(Control(unsafe { field(l, 0) })));
            0
        }
        START => {
            println!("empieza a elegir");
            0
        }
        END => {
            println!("acaba de elegir");
            0
        }
        _ => 0,
    }
}

/// The commands of the buttons. A separator is a zero.
fn commands(bar: Control) -> Vec<i32> {
    (0..bar.send(COUNT, 0, 0) as u64)
        .map(|at| {
            let mut button = Button::default();
            bar.with(BUTTON, at, &mut button);
            button.command
        })
        .collect()
}

pub fn build(window: Handle) {
    const ADJUSTABLE: u32 = 0x20;
    const FLAT: u32 = 0x800;
    const TIPS: u32 = 0x100;
    const USER: u64 = 0xFFFF_FFFF_8000_0001;
    println!("== barra de herramientas");
    let style = ADJUSTABLE | FLAT | TIPS;
    let bar = Control::new("ToolbarWindow32", style, [0; 4], window, BAR);
    bar.send(STRUCT_SIZE, 32, 0);
    check(
        "los dibujos de editar",
        bar.send(LOAD_IMAGES, 0, u64::MAX),
        0,
    );
    check(
        "los de las vistas, detrás",
        bar.send(LOAD_IMAGES, 4, u64::MAX),
        15,
    );
    let gap = Button {
        style: SEPARATOR,
        ..Button::default()
    };
    let mut buttons = [button(0), button(1), gap, button(4)];
    bar.with(ADD, buttons.len() as u64, &mut buttons);
    check("los que pone", commands(bar), vec![100, 101, 0, 104]);
    // Saving them, removing them and restoring them.
    let (path, name) = (wide(r"Software\Pruebas\Piezas"), wide("Barra"));
    let mut place = [USER, path.as_ptr() as u64, name.as_ptr() as u64];
    check("guardar", bar.with(SAVE, 1, &mut place), 1);
    bar.send(DELETE, 1, 0);
    bar.send(DELETE, 0, 0);
    check("quedan dos", commands(bar), vec![0, 104]);
    check("recuperar", bar.with(SAVE, 0, &mut place), 1);
    check("los de antes", commands(bar), vec![100, 101, 0, 104]);
    let missing = wide("Otra");
    place[2] = missing.as_ptr() as u64;
    check("lo que no hay", bar.with(SAVE, 0, &mut place), 0);
    bar.send(AUTO_SIZE, 0, 0);
    // With Shift they are dragged: to another place, and outside to remove them.
    let area = |at: u64| {
        let mut area = Rect::default();
        bar.with(AREA, at, &mut area);
        area
    };
    let drag = |from: u64, x: i32, y: i32| {
        const LEFT_DOWN: u32 = 0x201;
        const LEFT_UP: u32 = 0x202;
        const SHIFT: usize = 0x10;
        let start = area(from);
        let pair = |x: i32, y: i32| (y as u16 as u64) << 16 | x as u16 as u64;
        let mut keys = [0u8; 256];
        keys[SHIFT] = 0x80;
        // SAFETY: the pointers are valid during each call.
        unsafe {
            SetKeyboardState(&keys);
            PostMessageW(bar.0, LEFT_UP, 0, pair(x, y));
            bar.send(LEFT_DOWN, 5, pair(start.left + 4, start.top + 4));
            SetKeyboardState(&[0; 256]);
        }
    };
    let last = area(3);
    drag(0, last.right - 2, last.top + 4);
    check("al final", commands(bar), vec![101, 0, 104, 100]);
    drag(3, area(0).left + 2, last.top + 4);
    check("y de vuelta", commands(bar), vec![100, 101, 0, 104]);
    drag(1, 20, 300);
    check("fuera se quita", commands(bar), vec![100, 0, 104]);
    place[2] = name.as_ptr() as u64;
    bar.with(SAVE, 0, &mut place);
}
