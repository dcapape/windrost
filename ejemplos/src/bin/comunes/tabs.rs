//! `SysTabControl32` y `SysHeader32`.

use crate::*;

pub mod tcm {
    pub const SET_IMAGES: u32 = 0x1303;
    pub const COUNT: u32 = 0x1304;
    pub const DELETE: u32 = 0x1308;
    pub const DELETE_ALL: u32 = 0x1309;
    pub const RECT: u32 = 0x130A;
    pub const CURRENT: u32 = 0x130B;
    pub const SET_CURRENT: u32 = 0x130C;
    pub const HIT_TEST: u32 = 0x130D;
    pub const ADJUST: u32 = 0x1328;
    pub const SET_SIZE: u32 = 0x1329;
    pub const SET_PADDING: u32 = 0x132B;
    pub const ROWS: u32 = 0x132C;
    pub const FOCUS: u32 = 0x132F;
    pub const SET_FOCUS: u32 = 0x1330;
    pub const ITEM: u32 = 0x133C;
    pub const SET_ITEM: u32 = 0x133D;
    pub const INSERT: u32 = 0x133E;
}

/// `TCITEMW`.
#[repr(C)]
#[derive(Default)]
struct Item {
    mask: u32,
    state: u32,
    state_mask: u32,
    text: u64,
    size: i32,
    image: i32,
    data: i64,
}

pub fn insert(tab: &Control, at: u64, name: &str, data: i64, image: i32) -> i64 {
    let text = wide(name);
    let mut item = Item {
        mask: 0xB,
        text: text.as_ptr() as u64,
        image,
        data,
        ..Item::default()
    };
    tab.with(tcm::INSERT, at, &mut item)
}

pub fn rects(tab: &Control) -> Vec<Rect> {
    let count = tab.send(tcm::COUNT, 0, 0) as u64;
    (0..count)
        .map(|at| {
            let mut area = Rect::default();
            tab.with(tcm::RECT, at, &mut area);
            area
        })
        .collect()
}

pub fn compare() {
    let parent = parent();
    tabs(parent);
    headers(parent);
    // SAFETY: es una ventana de aquí.
    unsafe { DestroyWindow(parent) };
}

fn adjust(tab: &Control) {
    let mut area = Rect {
        left: 0,
        top: 0,
        right: 300,
        bottom: 200,
    };
    tab.with(tcm::ADJUST, 0, &mut area);
    println!("  por dentro {area:?}");
    tab.with(tcm::ADJUST, 1, &mut area);
    println!("  por fuera {area:?}");
}

fn tabs(parent: Handle) {
    println!("pestañas");
    let tab = Control::new("SysTabControl32", 0, [0, 0, 300, 200], parent, 1);
    println!("  estilo {:#x}", tab.style());
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    adjust(&tab);
    for (data, name) in (1..).zip(["General", "Aspecto", "Más opciones", "&Fin"]) {
        println!("  {}", logged(|| insert(&tab, 99, name, data, -1)));
    }
    println!("  {}", insert(&tab, 1, "II", 9, -1));
    tab.ask("cuántas", tcm::COUNT, 0, 0);
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    println!("  {:?}", rects(&tab));
    adjust(&tab);
    tab.ask("elegir", tcm::SET_CURRENT, 3, 0);
    println!("  {:?}", rects(&tab));
    tab.ask("elegir", tcm::SET_CURRENT, 30, 0);
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    tab.ask("con el teclado", tcm::FOCUS, 0, 0);
    let mut buffer = [0u16; 50];
    let mut item = Item {
        mask: 9,
        text: buffer.as_mut_ptr() as u64,
        size: 50,
        ..Item::default()
    };
    println!("  {} {}", tab.with(tcm::ITEM, 3, &mut item), item.data);
    println!("  {}", narrow(&buffer));
    for (x, y) in [(10, 10), (100, 10), (290, 10), (10, 100), (-1, 5)] {
        let mut test = [x, y, 0];
        let found = tab.with(tcm::HIT_TEST, 0, &mut test);
        println!("  en {x} {y}: {found} {:#x}", test[2]);
    }
    tab.click(10, 10, 0);
    tab.click(12, 10, 0);
    ANSWER.set(Some(Box::new(|code, _| (code == -552).then_some(1))));
    tab.click(100, 10, 0);
    ANSWER.set(None);
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    for (name, code) in [
        ("derecha", 0x27),
        ("derecha", 0x27),
        ("izquierda", 0x25),
        ("fin", 0x23),
        ("inicio", 0x24),
    ] {
        tab.key(name, code);
    }
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    tab.ask("quitar", tcm::DELETE, 0, 0);
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    tab.ask("quitar", tcm::DELETE, 2, 0);
    println!("  {:?}", rects(&tab));
    tab.send(tcm::SET_CURRENT, 1, 0);
    tab.ask("quitar", tcm::DELETE, 0, 0);
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    tab.send(tcm::SET_IMAGES, 0, images::sample(16, 3));
    insert(&tab, 0, "Con dibujo", 0, 1);
    println!("  {:?}", rects(&tab));
    println!("  separar {}", tab.send(tcm::SET_PADDING, 0, pair(20, 8)));
    println!("  {:?}", rects(&tab));
    tab.ask("vaciar", tcm::DELETE_ALL, 0, 0);
    tab.ask("elegida", tcm::CURRENT, 0, 0);
    // SAFETY: es una ventana de aquí.
    unsafe { DestroyWindow(tab.0) };

    println!("varias filas");
    let tab = Control::new("SysTabControl32", 0x200, [0, 0, 200, 200], parent, 2);
    for name in ["General", "Aspecto", "Más opciones", "Avanzado", "Fin"] {
        insert(&tab, 99, name, 0, -1);
    }
    println!("  {:?}", rects(&tab));
    tab.ask("filas", tcm::ROWS, 0, 0);
    adjust(&tab);
    tab.ask("elegir", tcm::SET_CURRENT, 4, 0);
    println!("  {:?}", rects(&tab));
    // SAFETY: es una ventana de aquí.
    unsafe { DestroyWindow(tab.0) };

    println!("del mismo ancho");
    let tab = Control::new("SysTabControl32", 0x400, [0, 0, 300, 200], parent, 3);
    for name in ["General", "Más opciones"] {
        insert(&tab, 99, name, 0, -1);
    }
    println!("  {:?}", rects(&tab));
    println!("  {:#x}", tab.send(tcm::SET_SIZE, 0, pair(70, 30)));
    println!("  {:?}", rects(&tab));
    adjust(&tab);
    // SAFETY: es una ventana de aquí.
    unsafe { DestroyWindow(tab.0) };
}

mod hdm {
    pub const COUNT: u32 = 0x1200;
    pub const DELETE: u32 = 0x1202;
    pub const LAYOUT: u32 = 0x1205;
    pub const HIT_TEST: u32 = 0x1206;
    pub const RECT: u32 = 0x1207;
    pub const INSERT: u32 = 0x120A;
    pub const ITEM: u32 = 0x120B;
    pub const SET_ITEM: u32 = 0x120C;
    pub const FROM_ORDER: u32 = 0x120F;
    pub const ORDER: u32 = 0x1211;
    pub const SET_ORDER: u32 = 0x1212;
}

/// `HDITEMW`.
#[repr(C)]
#[derive(Default)]
struct Column {
    mask: u32,
    width: i32,
    text: u64,
    bitmap: u64,
    size: i32,
    format: i32,
    data: i64,
    image: i32,
    order: i32,
    kind: u32,
    filter: u64,
    state: u32,
}

pub unsafe fn describe_header(_: i32, l: u64) -> String {
    // SAFETY: es un `NMHEADERW`.
    unsafe {
        let (at, button, item): (i32, i32, u64) = (field(l, 24), field(l, 28), field(l, 32));
        let width = match item {
            0 => 0,
            item => field::<i32>(item, 4),
        };
        format!(" {at} {button} {width}")
    }
}

fn header_rects(header: &Control) -> Vec<Rect> {
    let count = header.send(hdm::COUNT, 0, 0) as u64;
    (0..count)
        .map(|at| {
            let mut area = Rect::default();
            header.with(hdm::RECT, at, &mut area);
            area
        })
        .collect()
}

fn headers(parent: Handle) {
    println!("cabecera");
    let header = Control::new("SysHeader32", 0x82, [0, 0, 300, 25], parent, 4);
    for (at, name, width) in [(0, "Uno", 50), (9, "Dos", 80), (1, "Tres", 60)] {
        let text = wide(name);
        let mut item = Column {
            mask: 0xF,
            width,
            text: text.as_ptr() as u64,
            format: 0x4000,
            data: at,
            ..Column::default()
        };
        println!("  {}", header.with(hdm::INSERT, at as u64, &mut item));
    }
    println!("  {:?}", header_rects(&header));
    let mut area = Rect {
        left: 5,
        top: 5,
        right: 205,
        bottom: 105,
    };
    let mut position = [0u64; 5];
    let mut layout = [&raw mut area as u64, &raw mut position as u64];
    println!(
        "  sitio {} {area:?}",
        header.with(hdm::LAYOUT, 0, &mut layout)
    );
    println!(
        "  {} {} {} {}",
        low(position[2]),
        position[2] >> 32,
        low(position[3]),
        position[3] >> 32
    );
    let mut item = Column {
        mask: 0xA5,
        ..Column::default()
    };
    println!(
        "  {} {} {:#x} {} {}",
        header.with(hdm::ITEM, 2, &mut item),
        item.width,
        item.format,
        item.data,
        item.order
    );
    for (x, y) in [
        (20, 10),
        (50, 10),
        (45, 10),
        (200, 10),
        (250, 10),
        (20, 40),
        (-20, 10),
    ] {
        let mut test = [x, y, 0, 0];
        let found = header.with(hdm::HIT_TEST, 0, &mut test);
        println!("  en {x} {y}: {found} {:#x}", test[2]);
    }
    let mut order = [1, 2, 0];
    println!(
        "  {}",
        logged(|| header.with(hdm::SET_ORDER, 3, &mut order))
    );
    println!(
        "  {:?} {}",
        header_rects(&header),
        header.send(hdm::FROM_ORDER, 0, 0)
    );
    header.with(hdm::ORDER, 3, &mut order);
    println!("  {order:?}");
    // Un clic, y arrastrar un borde.
    logged(|| {
        header.send(LEFT_DOWN, 1, pair(20, 10));
        header.send(LEFT_UP, 0, pair(20, 10));
    });
    println!("  borde");
    let edge = header_rects(&header)[1].right;
    logged(|| {
        header.send(LEFT_DOWN, 1, pair(edge - 1, 10));
        header.send(0x200, 1, pair(edge + 20, 10));
        header.send(LEFT_UP, 0, pair(edge + 20, 10));
    });
    println!("  {:?}", header_rects(&header));
    let mut item = Column {
        mask: 1,
        width: 33,
        ..Column::default()
    };
    println!("  {}", logged(|| header.with(hdm::SET_ITEM, 0, &mut item)));
    println!("  {}", header.send(hdm::DELETE, 1, 0));
    println!("  {:?}", header_rects(&header));
    // SAFETY: es una ventana de aquí.
    unsafe { DestroyWindow(header.0) };
}
