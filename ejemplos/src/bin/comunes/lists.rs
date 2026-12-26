//! `SysListView32`.

use crate::*;

pub mod lvm {
    pub const SET_BACK_COLOR: u32 = 0x1001;
    pub const SET_IMAGES: u32 = 0x1003;
    pub const COUNT: u32 = 0x1004;
    pub const DELETE: u32 = 0x1008;
    pub const DELETE_ALL: u32 = 0x1009;
    pub const NEXT: u32 = 0x100C;
    pub const RECT: u32 = 0x100E;
    pub const POSITION: u32 = 0x1010;
    pub const SET_POSITION: u32 = 0x100F;
    pub const HIT_TEST: u32 = 0x1012;
    pub const SHOW: u32 = 0x1013;
    pub const SCROLL: u32 = 0x1014;
    pub const ARRANGE: u32 = 0x1016;
    pub const EDIT_CONTROL: u32 = 0x1018;
    pub const DELETE_COLUMN: u32 = 0x101C;
    pub const COLUMN_WIDTH: u32 = 0x101D;
    pub const SET_COLUMN_WIDTH: u32 = 0x101E;
    pub const HEADER: u32 = 0x101F;
    pub const TOP: u32 = 0x1027;
    pub const PER_PAGE: u32 = 0x1028;
    pub const ORIGIN: u32 = 0x1029;
    pub const UPDATE: u32 = 0x102A;
    pub const SET_STATE: u32 = 0x102B;
    pub const STATE: u32 = 0x102C;
    pub const SET_COUNT: u32 = 0x102F;
    pub const SORT: u32 = 0x1030;
    pub const SELECTED_COUNT: u32 = 0x1032;
    pub const SPACING: u32 = 0x1033;
    pub const SET_SPACING: u32 = 0x1035;
    pub const SET_EXTENDED: u32 = 0x1036;
    pub const EXTENDED: u32 = 0x1037;
    pub const SUBITEM_RECT: u32 = 0x1038;
    pub const SUBITEM_HIT_TEST: u32 = 0x1039;
    pub const SET_ORDER: u32 = 0x103A;
    pub const ORDER: u32 = 0x103B;
    pub const SET_MARK: u32 = 0x1043;
    pub const MARK: u32 = 0x1042;
    pub const APPROXIMATE: u32 = 0x1040;
    pub const ITEM: u32 = 0x104B;
    pub const SET_ITEM: u32 = 0x104C;
    pub const INSERT: u32 = 0x104D;
    pub const SORT_BY_INDEX: u32 = 0x1051;
    pub const FIND: u32 = 0x1053;
    pub const STRING_WIDTH: u32 = 0x1057;
    pub const COLUMN: u32 = 0x105F;
    pub const SET_COLUMN: u32 = 0x1060;
    pub const INSERT_COLUMN: u32 = 0x1061;
    pub const TEXT: u32 = 0x1073;
    pub const SET_TEXT: u32 = 0x1074;
    pub const EDIT: u32 = 0x1076;
    pub const SET_VIEW: u32 = 0x108E;
    pub const VIEW: u32 = 0x108F;
    pub const INSERT_NARROW: u32 = 0x1007;
    pub const TEXT_NARROW: u32 = 0x102D;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Item {
    pub mask: u32,
    pub item: i32,
    pub column: i32,
    pub state: u32,
    pub state_mask: u32,
    pub text: u64,
    pub size: i32,
    pub image: i32,
    pub data: i64,
    pub indent: i32,
    pub group: i32,
    pub columns: u32,
    pub column_list: u64,
    pub formats: u64,
    pub group_index: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Column {
    pub mask: u32,
    pub format: i32,
    pub width: i32,
    pub text: u64,
    pub size: i32,
    pub subitem: i32,
    pub image: i32,
    pub order: i32,
    pub minimum: i32,
    pub default: i32,
    pub ideal: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
struct HitTest {
    x: i32,
    y: i32,
    flags: u32,
    item: i32,
    subitem: i32,
    group: i32,
}

#[repr(C)]
#[derive(Default)]
struct Find {
    flags: u32,
    text: u64,
    data: i64,
    point: Point,
    direction: u32,
}

pub unsafe fn describe(code: i32, l: u64) -> String {
    // SAFETY: es la estructura de cada aviso.
    unsafe {
        match code {
            // LVN_ITEMCHANGING, LVN_ITEMCHANGED... con `NMLISTVIEW`.
            -109..=-100 | -114 => {
                let numbers: [i32; 5] = field(l, 24);
                let data: i64 = field(l, 56);
                format!(" {numbers:?} dato {data}")
            }
            -177 => {
                let (mask, item): (u32, [i32; 2]) = (field(l, 24), field(l, 28));
                format!(" pide {mask:#x} de {item:?}")
            }
            -175 | -176 => format!(" {} «{}»", field::<i32>(l, 28), text_at(field(l, 48))),
            -155 => format!(" tecla {:#x}", field::<u16>(l, 24)),
            _ => String::new(),
        }
    }
}

pub fn column(list: &Control, at: i32, name: &str, width: i32, format: i32) -> i64 {
    let text = wide(name);
    let mut column = Column {
        mask: 0xF,
        format,
        width,
        text: text.as_ptr() as u64,
        subitem: at,
        ..Column::default()
    };
    list.with(lvm::INSERT_COLUMN, at as u64, &mut column)
}

pub fn insert(list: &Control, at: i32, name: &str, data: i64) -> i64 {
    let text = wide(name);
    let mut item = Item {
        mask: 5,
        item: at,
        text: text.as_ptr() as u64,
        data,
        ..Item::default()
    };
    list.with(lvm::INSERT, 0, &mut item)
}

pub fn set_text(list: &Control, at: i32, column: i32, text: &str) -> i64 {
    let text = wide(text);
    let mut item = Item {
        column,
        text: text.as_ptr() as u64,
        ..Item::default()
    };
    list.with(lvm::SET_TEXT, at as u64, &mut item)
}

pub fn text(list: &Control, at: i32, column: i32, room: i32) -> (i64, String) {
    let mut buffer = [0u16; 100];
    let mut item = Item {
        column,
        text: buffer.as_mut_ptr() as u64,
        size: room,
        ..Item::default()
    };
    let count = list.with(lvm::TEXT, at as u64, &mut item);
    (count, narrow(&buffer))
}

fn state(list: &Control, at: i32, value: u32, mask: u32) -> i64 {
    let mut item = Item {
        state: value,
        state_mask: mask,
        ..Item::default()
    };
    list.with(lvm::SET_STATE, at as i64 as u64, &mut item)
}

fn rect(list: &Control, at: i32, part: i32) -> (i64, Rect) {
    let mut area = Rect {
        left: part,
        ..Rect::default()
    };
    let found = list.with(lvm::RECT, at as u64, &mut area);
    (found, area)
}

fn states(list: &Control) -> Vec<i64> {
    let count = list.send(lvm::COUNT, 0, 0);
    (0..count)
        .map(|at| list.send(lvm::STATE, at as u64, 0xF00F))
        .collect()
}

fn names(list: &Control) -> Vec<String> {
    let count = list.send(lvm::COUNT, 0, 0);
    (0..count as i32)
        .map(|at| text(list, at, 0, 100).1)
        .collect()
}

const FRUITS: [&str; 12] = [
    "manzana", "Pera", "uva", "Higo", "melón", "Kiwi", "naranja", "limón", "Fresa", "plátano",
    "mora", "coco",
];

pub fn compare() {
    // LVN_ODCACHEHINT, NM_CUSTOMDRAW y uno sin documentar.
    quiet(&[-113, -12, -189]);
    let parent = parent();
    report(parent);
    selection(parent);
    others(parent);
    virtual_list(parent);
    let shown = shown_parent();
    labels(shown);
    quiet(&[]);
    // SAFETY: son ventanas de aquí.
    unsafe {
        DestroyWindow(shown);
        DestroyWindow(parent);
    }
}

const REPORT: u32 = 1;
const SHOW_SELECTION: u32 = 8;
const SINGLE: u32 = 4;

fn report(parent: Handle) {
    println!("detalles");
    let list = Control::new("SysListView32", REPORT, [10, 10, 300, 150], parent, 1);
    println!("  estilo {:#x} {:?}", list.style(), list.client());
    list.ask("sin columnas", lvm::COLUMN_WIDTH, 0, 0);
    for (at, name, width, format) in [(0, "Nombre", 100, 1), (1, "Tamaño", 60, 1), (2, "C", 80, 2)]
    {
        println!("  columna: {}", column(&list, at, name, width, format));
    }
    let mut buffer = [0u16; 50];
    for at in [0, 1, 2, 3, -1] {
        let mut column = Column {
            mask: 0x2F,
            text: buffer.as_mut_ptr() as u64,
            size: 50,
            ..Column::default()
        };
        let found = list.with(lvm::COLUMN, at as i64 as u64, &mut column);
        let Column {
            format,
            width,
            subitem,
            order,
            ..
        } = column;
        println!(
            "  {at}: {found} {format:#x} {width} {subitem} {order} {}",
            narrow(&buffer)
        );
    }
    let header = Control(list.send(lvm::HEADER, 0, 0) as u64);
    println!("  cabecera {:?} {:#x}", header.place(), header.style());
    println!("  mayor columna: {}", column(&list, 9, "Otra", 10, 0));
    list.ask("quitar columna", lvm::DELETE_COLUMN, 3, 0);
    list.ask("quitar columna", lvm::DELETE_COLUMN, 3, 0);
    for (data, name) in (10..).zip(FRUITS) {
        let at = logged(|| insert(&list, 1000, name, data));
        println!("  añadida {at}");
    }
    println!("  en medio: {}", logged(|| insert(&list, 2, "piña", 50)));
    list.ask("cuántas", lvm::COUNT, 0, 0);
    println!(
        "  textos: {} {}",
        logged(|| set_text(&list, 0, 1, "12 KB")),
        set_text(&list, 99, 1, "x")
    );
    set_text(&list, 0, 2, "centro");
    println!(
        "  {:?} {:?} {:?}",
        text(&list, 0, 0, 100),
        text(&list, 0, 1, 100),
        text(&list, 0, 7, 100)
    );
    println!(
        "  cortado {:?} {:?} {:?}",
        text(&list, 0, 0, 4),
        text(&list, 0, 0, 1),
        text(&list, 0, 0, 0)
    );
    let mut item = Item {
        mask: 0x1F,
        item: 2,
        state_mask: u32::MAX,
        text: buffer.as_mut_ptr() as u64,
        size: 50,
        ..Item::default()
    };
    println!(
        "  dato {} {} {}",
        list.with(lvm::ITEM, 0, &mut item),
        item.data,
        item.image
    );
    item.item = 77;
    println!("  sin dato {}", list.with(lvm::ITEM, 0, &mut item));

    println!("medidas");
    for at in [0, 1, 5, 12, 13] {
        let parts = [0, 1, 2, 3].map(|part| rect(&list, at, part));
        println!("  {at}: {parts:?}");
    }
    for (at, column, part) in [(0, 0, 0), (0, 1, 0), (0, 2, 2), (1, 2, 1), (0, 3, 0)] {
        let mut area = Rect {
            left: part,
            top: column,
            ..Rect::default()
        };
        let found = list.with(lvm::SUBITEM_RECT, at, &mut area);
        println!("  {at} {column} {part}: {found} {area:?}");
    }
    for name in ["TOP", "PER_PAGE"].iter().zip([lvm::TOP, lvm::PER_PAGE]) {
        list.ask(name.0, name.1, 0, 0);
    }
    list.ask("mostrar", lvm::SHOW, 9, 0);
    list.ask("primera", lvm::TOP, 0, 0);
    list.ask("mostrar", lvm::SHOW, 1, 0);
    list.ask("primera", lvm::TOP, 0, 0);
    list.ask("desplazar", lvm::SCROLL, 0, 40);
    list.ask("primera", lvm::TOP, 0, 0);
    let mut origin = Point::default();
    println!(
        "  origen {} {origin:?}",
        list.with(lvm::ORIGIN, 0, &mut origin)
    );
    for (x, y) in [
        (10, 30),
        (110, 30),
        (10, 5),
        (250, 60),
        (290, 60),
        (-5, 30),
        (10, 149),
        (400, 400),
    ] {
        let mut test = HitTest {
            x,
            y,
            ..HitTest::default()
        };
        let found = list.with(lvm::HIT_TEST, 0, &mut test);
        print!("  en {x} {y}: {found} {:#x}", test.flags);
        let mut test = HitTest {
            x,
            y,
            ..HitTest::default()
        };
        let found = list.with(lvm::SUBITEM_HIT_TEST, 0, &mut test);
        println!("; {found} {:#x} {}", test.flags, test.subitem);
    }
    list.ask("desplazar", lvm::SCROLL, 0, -400i64 as u64);
    let sample = wide("Texto de muestra");
    list.ask(
        "ancho de un texto",
        lvm::STRING_WIDTH,
        0,
        sample.as_ptr() as u64,
    );
    for (column, width) in [(0, 50), (1, -1), (0, -1), (2, -2), (0, -2), (5, 10)] {
        let set = list.send(lvm::SET_COLUMN_WIDTH, column, width as i64 as u64);
        let now = list.send(lvm::COLUMN_WIDTH, column, 0);
        println!("  ancho {column} {width}: {set} {now}");
    }
    println!("  aproximado {:?}", {
        let size = list.send(lvm::APPROXIMATE, 5, pair(-1, -1)) as u64;
        (low(size), high(size))
    });
    let mut order = [2, 0, 1];
    println!(
        "  orden {} {:?}",
        list.with(lvm::SET_ORDER, 3, &mut order),
        {
            let mut order = [9; 3];
            list.with(lvm::ORDER, 3, &mut order);
            order
        }
    );
    println!("  {:?} {:?}", rect(&list, 0, 0), rect(&list, 0, 2));
    println!("  cabecera {:?}", header.place());

    println!("buscar y ordenar");
    for (flags, name, data, start) in [
        (2, "naranja", 0, -1),
        (2, "NARANJA", 0, -1),
        (8, "m", 0, -1),
        (8, "m", 0, 0),
        (0x28, "m", 0, 11),
        (1, "", 50, -1),
        (1, "", 999, -1),
        (2, "nada", 0, -1),
    ] {
        let name = wide(name);
        let mut find = Find {
            flags,
            text: name.as_ptr() as u64,
            data,
            ..Find::default()
        };
        let found = list.with(lvm::FIND, start as i64 as u64, &mut find);
        println!("  {flags:#x} «{}» desde {start}: {found}", narrow(&name));
    }
    unsafe extern "system" fn by_data(first: i64, second: i64, sign: i64) -> i32 {
        ((first - second) * sign) as i32
    }
    state(&list, 3, 3, 3);
    let by_data: unsafe extern "system" fn(i64, i64, i64) -> i32 = by_data;
    println!(
        "  {}",
        logged(|| list.send(lvm::SORT, -1i64 as u64, by_data as usize as u64))
    );
    println!("  {:?} {:?}", names(&list), states(&list));
    println!(
        "  {}",
        list.send(lvm::SORT_BY_INDEX, 1, by_data as usize as u64)
    );
    println!("  {:?} {:?}", names(&list), states(&list));
    list.ask("quitar", lvm::DELETE, 1, 0);
    list.ask("quitar", lvm::DELETE, 60, 0);
    println!("  {:?}", states(&list));
    list.ask("quitar todas", lvm::DELETE_ALL, 0, 0);
    list.ask("cuántas", lvm::COUNT, 0, 0);
    logged(|| unsafe { DestroyWindow(list.0) });

    println!("ordenadas");
    for style in [0x10, 0x20] {
        let list = Control::new("SysListView32", REPORT | style, [0, 0, 200, 100], parent, 2);
        column(&list, 0, "A", 90, 0);
        let places = FRUITS.map(|name| insert(&list, 0, name, 0));
        println!("  {places:?}\n  {:?}", names(&list));
        unsafe { DestroyWindow(list.0) };
    }
}

fn selection(parent: Handle) {
    println!("selección");
    let list = Control::new(
        "SysListView32",
        REPORT | SHOW_SELECTION,
        [0, 0, 200, 150],
        parent,
        3,
    );
    column(&list, 0, "A", 90, 0);
    for (data, name) in (100..).zip(FRUITS) {
        insert(&list, 99, name, data);
    }
    println!("  {}", logged(|| state(&list, 2, 3, 3)));
    println!("  {}", logged(|| state(&list, 4, 2, 2)));
    println!("  {}", logged(|| state(&list, 4, 2, 2)));
    println!("  {}", logged(|| state(&list, 5, 1, 1)));
    println!("  {:?}", states(&list));
    list.ask("elegidas", lvm::SELECTED_COUNT, 0, 0);
    for (start, flags) in [
        (-1, 2),
        (2, 2),
        (4, 2),
        (-1, 1),
        (5, 0),
        (11, 0),
        (5, 0x100),
        (0, 0x100),
        (6, 0x102),
    ] {
        println!(
            "  siguiente {start} {flags:#x}: {}",
            list.send(lvm::NEXT, start as i64 as u64, flags)
        );
    }
    println!("  todas {}", logged(|| state(&list, -1, 0, 2)));
    println!("  {:?}", states(&list));
    list.ask("marca", lvm::MARK, 0, 0);
    list.ask("poner marca", lvm::SET_MARK, 0, 3);
    list.ask("marca", lvm::MARK, 0, 0);
    logged(|| state(&list, 0, 3, 3));
    for (name, code) in [
        ("abajo", 0x28),
        ("abajo", 0x28),
        ("arriba", 0x26),
        ("fin", 0x23),
        ("inicio", 0x24),
        ("av pág", 0x22),
        ("av pág", 0x22),
        ("re pág", 0x21),
        ("espacio", 0x20),
        ("derecha", 0x27),
        ("intro", 0x0D),
        ("supr", 0x2E),
        ("F2", 0x71),
    ] {
        list.key(name, code);
    }
    println!("  {:?}", states(&list));
    for letter in ["p", "l"] {
        logged(|| list.send(CHARACTER, letter.as_bytes()[0] as u64, 1));
        println!("  letra {letter}");
    }
    println!("  {:?}", states(&list));
    list.send(lvm::SHOW, 0, 0);
    list.click(10, 30, 0);
    list.click(10, 70, 0);
    list.click(10, 90, 8);
    list.click(10, 50, 4);
    list.click(150, 50, 0);
    println!("  {:?}", states(&list));
    logged(|| list.send(0x203, 1, pair(10, 50)));
    logged(|| pump());

    println!("casillas");
    list.ask("ampliado", lvm::SET_EXTENDED, 0, 0x24);
    list.ask("ampliado", lvm::EXTENDED, 0, 0);
    println!("  {:?} {:?}", states(&list), rect(&list, 1, 2));
    println!("  {}", logged(|| state(&list, 1, 0x2000, 0xF000)));
    println!("  {:?}", states(&list));
    logged(|| state(&list, 1, 3, 3));
    list.key("espacio", 0x20);
    println!("  añadida {}", logged(|| insert(&list, 99, "kaki", 200)));
    let mut test = HitTest {
        x: 8,
        y: 50,
        ..HitTest::default()
    };
    println!(
        "  {} {:#x}",
        list.with(lvm::HIT_TEST, 0, &mut test),
        test.flags
    );
    println!("  {:?}", states(&list));
    unsafe { DestroyWindow(list.0) };

    println!("de una en una");
    let list = Control::new(
        "SysListView32",
        REPORT | SINGLE,
        [0, 0, 200, 150],
        parent,
        4,
    );
    column(&list, 0, "A", 90, 0);
    for (data, name) in (100..).zip(FRUITS) {
        insert(&list, 99, name, data);
    }
    logged(|| state(&list, 2, 3, 3));
    logged(|| state(&list, 4, 3, 3));
    println!("  {:?}", states(&list));
    list.key("abajo", 0x28);
    list.ask("quitar la elegida", lvm::DELETE, 5, 0);
    println!("  {:?}", states(&list));
    list.ask("quitar otra", lvm::DELETE, 0, 0);
    println!("  {:?}", states(&list));
    unsafe { DestroyWindow(list.0) };
}

/// Iconos, iconos pequeños y lista.
fn others(parent: Handle) {
    for view in [0u32, 2, 3] {
        println!("vista {view}");
        let list = Control::new("SysListView32", view, [0, 0, 260, 150], parent, 5);
        let icons = images::sample(16, 3);
        let big = images::sample(32, 3);
        println!(
            "  {} {}",
            list.send(lvm::SET_IMAGES, 0, big),
            list.send(lvm::SET_IMAGES, 1, icons)
        );
        for name in FRUITS {
            insert(&list, 99, name, 0);
        }
        for at in [0, 1, 4, 11] {
            let mut place = Point::default();
            list.with(lvm::POSITION, at, &mut place);
            let parts = [0, 1, 2].map(|part| rect(&list, at as i32, part).1);
            println!("  {at}: {place:?} {parts:?}");
        }
        list.ask("vista", lvm::VIEW, 0, 0);
        list.ask("por página", lvm::PER_PAGE, 0, 0);
        list.ask("primera", lvm::TOP, 0, 0);
        println!("  separación {:?}", {
            let size = list.send(lvm::SPACING, (view != 0) as u64, 0) as u64;
            (low(size), high(size))
        });
        println!("  estilo {:#x} {:?}", list.style(), list.client());
        let mut test = HitTest {
            x: 20,
            y: 10,
            ..HitTest::default()
        };
        println!(
            "  {} {:#x}",
            list.with(lvm::HIT_TEST, 0, &mut test),
            test.flags
        );
        logged(|| state(&list, 0, 3, 3));
        for (name, code) in [
            ("abajo", 0x28),
            ("derecha", 0x27),
            ("izquierda", 0x25),
            ("arriba", 0x26),
            ("fin", 0x23),
        ] {
            list.key(name, code);
        }
        list.ask("cambiar", lvm::SET_VIEW, 1, 0);
        println!("  estilo {:#x}", list.style());
        list.ask("cambiar", lvm::SET_VIEW, 9, 0);
        unsafe { DestroyWindow(list.0) };
    }
}

fn virtual_list(parent: Handle) {
    println!("a petición");
    let list = Control::new(
        "SysListView32",
        REPORT | 0x1000 | SHOW_SELECTION,
        [0, 0, 200, 150],
        parent,
        6,
    );
    column(&list, 0, "A", 90, 0);
    ANSWER.set(Some(Box::new(|code, l| {
        if code == -177 {
            // SAFETY: es un `NMLVDISPINFOW`.
            unsafe {
                let (mask, item): (u32, i32) = (field(l, 24), field(l, 28));
                if mask & 1 != 0 {
                    let text = wide(&format!("fila {item}"));
                    let (target, room): (u64, i32) = (field(l, 48), field(l, 56));
                    for (at, unit) in text.iter().take(room as usize).enumerate() {
                        put(target, 2 * at, *unit);
                    }
                }
            }
        }
        None
    })));
    list.ask("cuántas", lvm::SET_COUNT, 1000, 0);
    list.ask("cuántas", lvm::COUNT, 0, 0);
    println!("  añadir {}", insert(&list, 0, "no", 0));
    println!("  {:?}", logged(|| text(&list, 500, 0, 100)));
    println!("  {}", logged(|| state(&list, 7, 3, 3)));
    // Windows cuenta aquí una de más.
    println!("  {}", logged(|| state(&list, -1, 2, 2)));
    println!("  {}", logged(|| state(&list, -1, 0, 2)));
    list.key("abajo", 0x28);
    list.ask("siguiente", lvm::NEXT, -1i64 as u64, 2);
    list.ask("menos", lvm::SET_COUNT, 5, 0);
    list.ask("elegidas", lvm::SELECTED_COUNT, 0, 0);
    logged(|| unsafe { DestroyWindow(list.0) });
    ANSWER.set(None);

    println!("texto a petición");
    let list = Control::new("SysListView32", REPORT, [0, 0, 200, 150], parent, 7);
    column(&list, 0, "A", 90, 0);
    ANSWER.set(Some(Box::new(|code, l| {
        if code == -177 {
            // SAFETY: es un `NMLVDISPINFOW`; el texto es para siempre.
            unsafe { put(l, 48, wide("pedido").leak().as_ptr() as u64) };
        }
        None
    })));
    let mut item = Item {
        mask: 7,
        text: u64::MAX,
        image: -1,
        data: 33,
        ..Item::default()
    };
    println!("  {}", logged(|| list.with(lvm::INSERT, 0, &mut item)));
    println!("  {:?}", logged(|| text(&list, 0, 0, 100)));
    ANSWER.set(None);
    unsafe { DestroyWindow(list.0) };
}

fn labels(parent: Handle) {
    println!("cambiar nombres");
    let list = Control::new("SysListView32", REPORT | 0x200, [0, 0, 200, 150], parent, 8);
    column(&list, 0, "A", 90, 0);
    for name in ["uno", "dos"] {
        insert(&list, 99, name, 0);
    }
    // SAFETY: es una ventana de aquí.
    unsafe { SetFocus(list.0) };
    for (new, accept, key) in [
        ("uno más", true, 0x0D),
        ("otro", false, 0x0D),
        ("tres", true, 0x1B),
    ] {
        ANSWER.set(Some(Box::new(move |code, _| {
            (code == -176).then_some(accept as u64)
        })));
        let edit = logged(|| list.send(lvm::EDIT, 0, 0)) as u64;
        println!(
            "  {} {:?} {}",
            edit != 0,
            title(edit),
            list.send(lvm::EDIT_CONTROL, 0, 0) as u64 == edit
        );
        write_label(edit, new, key);
        println!("  {:?}", names(&list));
    }
    ANSWER.set(None);
    unsafe { DestroyWindow(list.0) };
}
