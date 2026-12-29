//! Groups in the list.

use crate::*;

const COUNT: u32 = 0x1004;
const DELETE: u32 = 0x1008;
const NEXT: u32 = 0x100C;
const ITEM_AREA: u32 = 0x100E;
const ITEM: u32 = 0x104B;
const SET_ITEM: u32 = 0x104C;
const INSERT: u32 = 0x104D;
const INSERT_COLUMN: u32 = 0x1061;
const SET_TEXT: u32 = 0x1074;
const SET_VIEW: u32 = 0x108E;
const KEY_DOWN: u32 = 0x100;

const GROUP_STATE: u32 = 0x105C;
const GROUP_AREA: u32 = 0x1062;
const INSERT_GROUP: u32 = 0x1091;
const SET_GROUP: u32 = 0x1093;
const GROUP: u32 = 0x1095;
const REMOVE_GROUP: u32 = 0x1096;
const GROUP_COUNT: u32 = 0x1098;
const ENABLE_GROUPS: u32 = 0x109D;
const SORT_GROUPS: u32 = 0x109E;
const HAS_GROUP: u32 = 0x10A1;
const IS_ENABLED: u32 = 0x10AF;

const HEADER: u32 = 1;
const FOOTER: u32 = 2;
const STATE: u32 = 4;
const ID: u32 = 0x10;
const ALIGN: u32 = 8;
const SUBTITLE: u32 = 0x100;
const ABOVE: u32 = 0x400;
const BELOW: u32 = 0x800;
const IMAGE: u32 = 0x1000;
const SUBSET: u32 = 0x8000;
const TASK: u32 = 0x200;
const ITEMS: u32 = 0x4000;
const COLLAPSED: u32 = 1;
const COLLAPSIBLE: u32 = 8;
const PARTIAL: u32 = 0x40;

#[link(name = "comctl32")]
unsafe extern "system" {
    fn ImageList_Create(width: i32, height: i32, flags: u32, count: i32, grow: i32) -> u64;
    fn ImageList_ReplaceIcon(images: u64, at: i32, icon: u64) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn LoadIconW(module: u64, name: u64) -> u64;
}

/// `LVITEMW`.
#[repr(C)]
#[derive(Default)]
struct Item {
    mask: u32,
    item: i32,
    column: i32,
    state: [u32; 2],
    text: u64,
    room: i32,
    image: i32,
    data: u64,
    indent: i32,
    group: i32,
    rest: [u64; 4],
}

/// `LVCOLUMNW`.
#[repr(C)]
#[derive(Default)]
struct Column {
    mask: u32,
    format: i32,
    width: i32,
    text: u64,
    room: i32,
    rest: [i32; 6],
}

/// `LVGROUP`.
#[repr(C)]
#[derive(Default)]
struct Group {
    size: u32,
    mask: u32,
    header: u64,
    header_room: i32,
    footer: u64,
    footer_room: i32,
    id: i32,
    state_mask: u32,
    state: u32,
    align: u32,
    subtitle: u64,
    subtitle_room: i32,
    task: u64,
    task_room: i32,
    above: u64,
    above_room: i32,
    below: u64,
    below_room: i32,
    images: [i32; 2],
    first: i32,
    count: u32,
    subset: u64,
    subset_room: i32,
}

impl Group {
    fn new(mask: u32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            mask,
            ..Self::default()
        }
    }
}

pub fn told(code: i32, l: u64) -> u64 {
    if !READY.get() {
        return 0;
    }
    // SAFETY: it is the structure of each notification.
    unsafe {
        match code {
            -184 => println!(
                "orden del grupo {}",
                field::<i32>(l, 24 + 16 + 96 + 4168 + 4)
            ),
            -188 => {
                let [id, new, old] = field::<[i32; 3]>(l, 24);
                if (new ^ old) & PARTIAL as i32 != 0 {
                    println!("grupo {id}: entero");
                }
                if (new ^ old) & COLLAPSED as i32 != 0 {
                    println!("grupo {id}: plegado {}", new & 1);
                }
            }
            _ => {}
        }
    }
    0
}

fn insert(list: Control, name: &str, size: &str, group: i32) {
    let (name, size) = (wide(name), wide(size));
    let at = list.send(COUNT, 0, 0) as i32;
    let mut item = Item {
        mask: 0x101,
        item: at,
        text: name.as_ptr() as u64,
        group,
        ..Item::default()
    };
    list.with(INSERT, 0, &mut item);
    let mut item = Item {
        column: 1,
        text: size.as_ptr() as u64,
        ..Item::default()
    };
    list.with(SET_TEXT, at as u64, &mut item);
}

fn add_group(list: Control, id: i32, name: &str, footer: &str, task: &str) -> i64 {
    let [name, footer, task, subtitle] = [name, footer, task, "En el disco C:"].map(wide);
    let mut group = Group {
        header: name.as_ptr() as u64,
        footer: footer.as_ptr() as u64,
        task: task.as_ptr() as u64,
        subtitle: subtitle.as_ptr() as u64,
        id,
        state: COLLAPSIBLE,
        state_mask: COLLAPSIBLE,
        ..Group::new(HEADER | FOOTER | TASK | STATE | ID | if id == 7 { SUBTITLE } else { 0 })
    };
    list.with(INSERT_GROUP, u64::MAX, &mut group)
}

fn area(list: Control, at: u64) -> Rect {
    let mut area = Rect::default();
    list.with(ITEM_AREA, at, &mut area);
    area
}

unsafe extern "system" fn by_number(one: i32, two: i32, _: u64) -> i32 {
    one - two
}

pub fn build(window: Handle) {
    const REPORT: u32 = 1;
    const SHOW_SELECTION: u32 = 8;
    const BORDER: u32 = 0x0080_0000;
    const STOP: u32 = 0x1_0000;
    println!("== grupos");
    let style = REPORT | SHOW_SELECTION | BORDER | STOP;
    let list = Control::new("SysListView32", style, [390, 60, 340, 400], window, LIST);
    // Fila entera.
    list.send(0x1036, 0x20, 0x20);
    for (at, (name, width)) in [("Nombre", 180), ("Tamaño", 90)].into_iter().enumerate() {
        let text = wide(name);
        let mut column = Column {
            mask: 6,
            width,
            text: text.as_ptr() as u64,
            ..Column::default()
        };
        list.with(INSERT_COLUMN, at as u64, &mut column);
    }
    check("apagados al principio", list.send(IS_ENABLED, 0, 0), 0);
    check("encenderlos", list.send(ENABLE_GROUPS, 1, 0), 1);
    check("otra vez no cambia", list.send(ENABLE_GROUPS, 1, 0), 0);
    check("el primero", add_group(list, 7, "Programas", "", ""), 0);
    check(
        "el segundo",
        add_group(list, 3, "Documentos", "Tres en total", "Ver más"),
        1,
    );
    check("el que está vacío", add_group(list, 5, "Vacío", "", ""), 2);
    check(
        "repetido no se puede",
        add_group(list, 3, "Otro", "", ""),
        -1,
    );
    check("cuántos", list.send(GROUP_COUNT, 0, 0), 3);
    check("está el 5", list.send(HAS_GROUP, 5, 0), 1);
    check("no está el 4", list.send(HAS_GROUP, 4, 0), 0);
    // Alternating, so that the order is not that of the numbers.
    for (name, size, group) in [
        ("notas.txt", "4 KB", 3),
        ("cmd.exe", "120 KB", 7),
        ("carta.txt", "2 KB", 3),
        ("reg.exe", "60 KB", 7),
        ("foto.png", "900 KB", 3),
    ] {
        insert(list, name, size, group);
    }
    let tops = [0, 1, 2, 3, 4].map(|at| area(list, at).top);
    check(
        "cada uno con su grupo",
        tops[1] < tops[3] && tops[3] < tops[0] && tops[0] < tops[2] && tops[2] < tops[4],
        true,
    );
    let mut text = [0u16; 40];
    let mut group = Group {
        header: text.as_mut_ptr() as u64,
        header_room: 40,
        ..Group::new(HEADER | ITEMS)
    };
    check("sus datos", list.with(GROUP, 3, &mut group), 3);
    check("el título", narrow(&text), "Documentos".into());
    check("lo que lleva", (group.first, group.count), (0, 3));
    let mut item = Item {
        mask: 0x100,
        item: 1,
        ..Item::default()
    };
    list.with(ITEM, 0, &mut item);
    check("el grupo de uno", item.group, 7);
    let mut header = Rect {
        top: 1,
        ..Rect::default()
    };
    check("sitio del título", list.with(GROUP_AREA, 3, &mut header), 1);
    check(
        "entre los dos",
        header.top >= area(list, 3).bottom && header.bottom <= tops[0],
        true,
    );
    // The keyboard follows the visible order.
    let mut focus = Item {
        state: [3, 3],
        ..Item::default()
    };
    list.with(0x102B, 1, &mut focus);
    list.send(KEY_DOWN, 0x28, 1);
    list.send(KEY_DOWN, 0x28, 1);
    check("flecha abajo dos veces", list.send(NEXT, u64::MAX, 1), 0);
    // Plegar.
    let mut group = Group {
        state: COLLAPSED,
        state_mask: COLLAPSED,
        ..Group::new(STATE)
    };
    CODES.with_borrow_mut(Vec::clear);
    check("plegar", list.with(SET_GROUP, 7, &mut group), 7);
    let told = CODES.with_borrow(|codes| codes.contains(&-188));
    check("avisa", told, true);
    check(
        "plegado",
        list.send(GROUP_STATE, 7, COLLAPSED as u64),
        COLLAPSED as i64,
    );
    check("sube lo de debajo", area(list, 0).top < tops[0], true);
    group.state = 0;
    list.with(SET_GROUP, 7, &mut group);
    check("y vuelve", area(list, 0).top, tops[0]);
    // Changing group, sorting them and removing one.
    item.group = 3;
    list.with(SET_ITEM, 0, &mut item);
    check("pasa al otro", area(list, 1).top > tops[3], true);
    item.group = 7;
    list.with(SET_ITEM, 0, &mut item);
    list.send(SORT_GROUPS, by_number as *const () as u64, 0);
    check("ordenados", area(list, 0).top < area(list, 1).top, true);
    check("quitar", list.send(REMOVE_GROUP, 5, 0), 1);
    // With icons.
    list.send(SET_VIEW, 0, 0);
    let areas = [0, 2, 4, 1].map(|at| area(list, at));
    check("en la misma fila", areas[0].top, areas[1].top);
    check(
        "el otro grupo, debajo",
        areas[3].top > areas[2].bottom,
        true,
    );
    check("desde la izquierda", areas[3].left, areas[0].left);
    list.send(SET_VIEW, 1, 0);
    // Without groups, the usual order.
    list.send(ENABLE_GROUPS, 0, 0);
    check("sin grupos", area(list, 0).top < area(list, 1).top, true);
    list.send(ENABLE_GROUPS, 1, 0);
    insert(list, "sobra", "", 3);
    list.send(DELETE, 5, 0);
    check("quedan cinco", list.send(COUNT, 0, 0), 5);
    described(list);
}

/// A group with an image and descriptions, which only shows its first row.
fn described(list: Control) {
    const SET_IMAGES: u32 = 0x1003;
    const OF_GROUPS: u64 = 3;
    const SET_ROWS: u32 = 0x10BE;
    const ROWS: u32 = 0x10BF;
    const INFORMATION: u64 = 32516;
    // SAFETY: the icon is one of the system.
    let images = unsafe {
        let images = ImageList_Create(32, 32, 0x21, 1, 1);
        ImageList_ReplaceIcon(images, -1, LoadIconW(0, INFORMATION));
        images
    };
    list.send(SET_IMAGES, OF_GROUPS, images);
    let texts = [
        "Con más",
        "Descripción de arriba",
        "Y la de abajo",
        "Ver los tres",
    ];
    let [name, above, below, subset] = texts.map(wide);
    let mut group = Group {
        header: name.as_ptr() as u64,
        above: above.as_ptr() as u64,
        below: below.as_ptr() as u64,
        subset: subset.as_ptr() as u64,
        id: 9,
        align: 2,
        state: PARTIAL,
        state_mask: PARTIAL,
        ..Group::new(HEADER | STATE | ALIGN | ID | ABOVE | BELOW | IMAGE | SUBSET)
    };
    check(
        "con descripciones",
        list.with(INSERT_GROUP, u64::MAX, &mut group),
        2,
    );
    for name in ["uno", "dos", "tres"] {
        insert(list, name, "", 9);
    }
    let link = || {
        let mut link = Rect {
            top: 3,
            ..Rect::default()
        };
        list.with(GROUP_AREA, 9, &mut link);
        link
    };
    check("sin límite no hay enlace", link().bottom - link().top, 0);
    list.send(SET_ROWS, 1, 0);
    check("filas", list.send(ROWS, 0, 0), 1);
    check(
        "el enlace, tras la primera",
        link().top,
        area(list, 5).bottom,
    );
    check("la segunda no se ve", area(list, 6).top < 0, true);
    let mut above = [0u16; 40];
    let mut group = Group {
        above: above.as_mut_ptr() as u64,
        above_room: 40,
        ..Group::new(ABOVE)
    };
    list.with(GROUP, 9, &mut group);
    check("la descripción", narrow(&above), texts[1].into());
}
