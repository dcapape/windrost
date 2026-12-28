//! Vertical tabs, on the left and on the right.

use crate::*;

const COUNT: u32 = 0x1304;
const AREA: u32 = 0x130A;
const CURRENT: u32 = 0x130B;
const HIT_TEST: u32 = 0x130D;
const ADJUST: u32 = 0x1328;
const INSERT: u32 = 0x133E;
const KEY_DOWN: u32 = 0x100;

/// `TCITEMW`.
#[repr(C)]
#[derive(Default)]
struct Item {
    mask: u32,
    state: [u32; 2],
    text: u64,
    room: i32,
    image: i32,
    data: i64,
}

pub fn told(id: u64, code: i32, _: u64) -> u64 {
    const CHANGED: i32 = -551;
    if code == CHANGED && READY.get() {
        // SAFETY: the window is the one that notifies.
        println!("pestaña cambiada en {id}");
    }
    0
}

fn area(tab: Control, at: u64) -> Rect {
    let mut area = Rect::default();
    tab.with(AREA, at, &mut area);
    area
}

pub fn build(window: Handle) {
    const VERTICAL: u32 = 0x80;
    const ON_RIGHT: u32 = 0x2;
    const MULTILINE: u32 = 0x200;
    const STOP: u32 = 0x1_0000;
    println!("== pestañas en vertical");
    for (id, side, left) in [(LEFT, 0, 10), (RIGHT, ON_RIGHT, 200)] {
        let style = VERTICAL | MULTILINE | STOP | side;
        let tab = Control::new("SysTabControl32", style, [left, 60, 180, 400], window, id);
        for name in ["General", "Seguridad", "Detalles"] {
            let text = wide(name);
            let mut item = Item {
                mask: 1,
                text: text.as_ptr() as u64,
                ..Item::default()
            };
            tab.with(INSERT, 99, &mut item);
        }
        check("son tres", tab.send(COUNT, 0, 0), 3);
        let areas = [0, 1, 2].map(|at| area(tab, at));
        check(
            "una debajo de otra",
            areas[0].bottom <= areas[1].top && areas[1].bottom <= areas[2].top,
            true,
        );
        let is_tall = |area: &Rect| area.bottom - area.top > area.right - area.left;
        check("más altas que anchas", areas.iter().all(is_tall), true);
        let is_on_side = match side {
            0 => areas[0].left < 10,
            _ => areas[0].right > 170,
        };
        check("en su lado", is_on_side, true);
        // What is left for the page, and the reverse.
        let mut page = Rect {
            right: 180,
            bottom: 400,
            ..Rect::default()
        };
        tab.with(ADJUST, 0, &mut page);
        let is_free = match side {
            0 => page.left >= areas[1].right && page.top < 10,
            _ => page.right <= areas[1].left && page.top < 10,
        };
        check("la página no las pisa", is_free, true);
        tab.with(ADJUST, 1, &mut page);
        check("y al revés", (page.right, page.bottom), (180, 400));
        let mut hit = [
            (areas[1].left + areas[1].right) / 2,
            (areas[1].top + areas[1].bottom) / 2,
            0,
        ];
        check("el punto de una", tab.with(HIT_TEST, 0, &mut hit), 1);
        tab.send(KEY_DOWN, 0x28, 1);
        check("flecha abajo", tab.send(CURRENT, 0, 0), 1);
        tab.send(KEY_DOWN, 0x26, 1);
        check("flecha arriba", tab.send(CURRENT, 0, 0), 0);
    }
}
