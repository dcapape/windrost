//! `SysTreeView32`.

use crate::*;

pub mod tvm {
    pub const DELETE: u32 = 0x1101;
    pub const EXPAND: u32 = 0x1102;
    pub const RECT: u32 = 0x1104;
    pub const COUNT: u32 = 0x1105;
    pub const INDENT: u32 = 0x1106;
    pub const SET_INDENT: u32 = 0x1107;
    pub const SET_IMAGES: u32 = 0x1109;
    pub const NEXT: u32 = 0x110A;
    pub const SELECT: u32 = 0x110B;
    pub const EDIT_CONTROL: u32 = 0x110F;
    pub const VISIBLE_COUNT: u32 = 0x1110;
    pub const HIT_TEST: u32 = 0x1111;
    pub const SORT: u32 = 0x1113;
    pub const SHOW: u32 = 0x1114;
    pub const SORT_WITH: u32 = 0x1115;
    pub const END_EDIT: u32 = 0x1116;
    pub const HEIGHT: u32 = 0x111C;
    pub const SET_HEIGHT: u32 = 0x111B;
    pub const STATE: u32 = 0x1127;
    pub const SET_EXTENDED: u32 = 0x112C;
    pub const INSERT: u32 = 0x1132;
    pub const ITEM: u32 = 0x113E;
    pub const SET_ITEM: u32 = 0x113F;
    pub const EDIT: u32 = 0x1141;
}

/// `TVITEMW`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Item {
    pub mask: u32,
    pub item: u64,
    pub state: u32,
    pub state_mask: u32,
    pub text: u64,
    pub size: i32,
    pub image: i32,
    pub selected_image: i32,
    pub children: i32,
    pub data: i64,
}

/// `TVINSERTSTRUCTW`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Insert {
    parent: u64,
    after: u64,
    item: Item,
    rest: [u64; 5],
}

#[repr(C)]
#[derive(Default)]
struct HitTest {
    x: i32,
    y: i32,
    flags: u32,
    item: u64,
}

pub const ROOT: u64 = -0x10000i64 as u64;
const FIRST: u64 = -0xFFFFi64 as u64;
pub const LAST: u64 = -0xFFFEi64 as u64;
const SORTED: u64 = -0xFFFDi64 as u64;

pub unsafe fn describe(code: i32, l: u64) -> String {
    // SAFETY: es la estructura de cada aviso.
    unsafe {
        match code {
            -451 | -450 | -454 | -455 | -456 | -458 => {
                let action: u32 = field(l, 24);
                let old: (u32, i64) = (field(l, 48), field(l, 80));
                let new: (u32, i64) = (field(l, 104), field(l, 136));
                let is_old = matches!(code, -451 | -450 | -458);
                match is_old {
                    true => format!(
                        " {action} de {} {:#x} a {} {:#x}",
                        old.1, old.0, new.1, new.0
                    ),
                    false => format!(" {action} a {} {:#x}", new.1, new.0),
                }
            }
            -452 => format!(
                " pide {:#x}, dato {}",
                field::<u32>(l, 24),
                field::<i64>(l, 72)
            ),
            -459 | -460 => format!(" «{}»", text_at(field(l, 48))),
            -412 => format!(" tecla {:#x}", field::<u16>(l, 24)),
            _ => String::new(),
        }
    }
}

pub fn insert(tree: &Control, parent: u64, after: u64, name: &str, data: i64) -> u64 {
    let text = wide(name);
    let mut insert = Insert {
        parent,
        after,
        item: Item {
            mask: 7,
            text: text.as_ptr() as u64,
            data,
            ..Item::default()
        },
        rest: [0; 5],
    };
    tree.with(tvm::INSERT, 0, &mut insert) as u64
}

fn read(tree: &Control, item: u64) -> (i64, String, i64, u32, i32) {
    let mut buffer = [0u16; 50];
    let mut data = Item {
        mask: 0x4D,
        item,
        state_mask: u32::MAX,
        text: buffer.as_mut_ptr() as u64,
        size: 50,
        ..Item::default()
    };
    let found = tree.with(tvm::ITEM, 0, &mut data);
    (found, narrow(&buffer), data.data, data.state, data.children)
}

pub fn name(tree: &Control, item: u64) -> String {
    match item {
        0 => "-".into(),
        _ => read(tree, item).1,
    }
}

fn rect(tree: &Control, item: u64, text: bool) -> (i64, Rect) {
    let mut area = Rect::default();
    // SAFETY: el elemento va en la propia estructura.
    unsafe { put(&raw mut area as u64, 0, item) };
    let found = tree.with(tvm::RECT, text as u64, &mut area);
    match found {
        0 => (0, Rect::default()),
        _ => (found, area),
    }
}

/// Todo el árbol, en orden.
fn whole(tree: &Control) -> String {
    fn branch(tree: &Control, first: u64, out: &mut Vec<String>) {
        let mut item = first;
        while item != 0 {
            out.push(name(tree, item));
            let child = tree.send(tvm::NEXT, 4, item) as u64;
            if child != 0 {
                out.push("(".into());
                branch(tree, child, out);
                out.push(")".into());
            }
            item = tree.send(tvm::NEXT, 1, item) as u64;
        }
    }
    let mut out = Vec::new();
    branch(tree, tree.send(tvm::NEXT, 0, 0) as u64, &mut out);
    out.join(" ")
}

pub fn compare() {
    // NM_CUSTOMDRAW: Windows lo manda aunque no se vea.
    quiet(&[-12]);
    let parent = parent();
    basics(parent);
    // NM_SETFOCUS y NM_KILLFOCUS: dependen de cuál sea la ventana activa.
    quiet(&[-12, -7, -8]);
    keys(parent);
    quiet(&[-12]);
    let shown = shown_parent();
    more(shown);
    quiet(&[]);
    // SAFETY: son ventanas de aquí.
    unsafe {
        DestroyWindow(shown);
        DestroyWindow(parent);
    }
}

const FULL: u32 = 7;

fn basics(parent: Handle) {
    println!("árbol");
    let tree = Control::new("SysTreeView32", FULL, [10, 10, 200, 150], parent, 1);
    println!("  estilo {:#x} {:?}", tree.style(), tree.client());
    let home = logged(|| insert(&tree, ROOT, LAST, "casa", 1));
    let garden = insert(&tree, 0, LAST, "jardín", 2);
    let kitchen = insert(&tree, home, LAST, "cocina", 3);
    let bath = insert(&tree, home, FIRST, "baño", 4);
    let room = insert(&tree, home, bath, "alcoba", 5);
    let oven = insert(&tree, kitchen, SORTED, "horno", 6);
    insert(&tree, kitchen, SORTED, "Fregadero", 7);
    insert(&tree, kitchen, SORTED, "nevera", 8);
    println!("  {}", whole(&tree));
    tree.ask("cuántos", tvm::COUNT, 0, 0);
    tree.ask("caben", tvm::VISIBLE_COUNT, 0, 0);
    tree.ask("alto", tvm::HEIGHT, 0, 0);
    tree.ask("sangría", tvm::INDENT, 0, 0);
    for item in [home, garden, kitchen, oven] {
        println!(
            "  {:?} {:?} {:?}",
            read(&tree, item),
            rect(&tree, item, false),
            rect(&tree, item, true)
        );
    }
    for (what, item) in [(2, home), (0x11, home)] {
        println!(
            "  abrir {what:#x}: {}",
            logged(|| tree.send(tvm::EXPAND, what, item))
        );
        println!("  {:?}", read(&tree, item));
    }
    for (what, item) in [
        (1, home),
        (2, home),
        (3, home),
        (3, home),
        (1, garden),
        (2, kitchen),
    ] {
        println!(
            "  abrir {what:#x}: {}",
            logged(|| tree.send(tvm::EXPAND, what, item))
        );
        println!("  {:?} {:?}", read(&tree, item), rect(&tree, oven, true));
    }
    for item in [garden, kitchen, bath, room] {
        println!(
            "  {:?} {:?}",
            rect(&tree, item, false),
            rect(&tree, item, true)
        );
    }
    println!("  elegir {}", logged(|| tree.send(tvm::SELECT, 9, oven)));
    println!("  {}", whole(&tree));
    println!("  {:?} {:?}", read(&tree, oven), read(&tree, kitchen));
    for (what, item) in [
        (0, 0),
        (1, kitchen),
        (2, kitchen),
        (3, oven),
        (4, home),
        (5, 0),
        (6, home),
        (7, garden),
        (8, 0),
        (9, 0),
        (10, 0),
    ] {
        println!(
            "  {what}: {}",
            name(&tree, tree.send(tvm::NEXT, what, item) as u64)
        );
    }
    for (x, y) in [
        (5, 5),
        (8, 9),
        (25, 9),
        (150, 9),
        (30, 27),
        (-3, 5),
        (60, 149),
        (300, 300),
    ] {
        let mut test = HitTest {
            x,
            y,
            ..HitTest::default()
        };
        let found = tree.with(tvm::HIT_TEST, 0, &mut test) as u64;
        println!("  en {x} {y}: {} {:#x}", name(&tree, found), test.flags);
    }
    println!("  {}", logged(|| tree.send(tvm::SELECT, 9, garden)));
    println!("  cerrar {}", logged(|| tree.send(tvm::EXPAND, 1, home)));
    println!("  {}", logged(|| tree.send(tvm::SELECT, 9, bath)));
    println!("  cerrar {}", logged(|| tree.send(tvm::EXPAND, 1, home)));
    println!("  {}", name(&tree, tree.send(tvm::NEXT, 9, 0) as u64));
    println!("  quitar {}", logged(|| tree.send(tvm::DELETE, 0, kitchen)));
    println!("  {}", whole(&tree));
    println!("  quitar {}", logged(|| tree.send(tvm::DELETE, 0, home)));
    println!("  {}", whole(&tree));
    println!("  vaciar {}", logged(|| tree.send(tvm::DELETE, 0, ROOT)));
    tree.ask("cuántos", tvm::COUNT, 0, 0);
    // SAFETY: es una ventana de aquí.
    logged(|| unsafe { DestroyWindow(tree.0) });
}

fn keys(parent: Handle) {
    println!("teclado");
    let tree = Control::new("SysTreeView32", FULL | 0x20, [0, 0, 200, 80], parent, 2);
    for (data, branch) in (10..).step_by(10).zip(["uno", "dos", "tres", "cuatro"]) {
        let item = insert(&tree, 0, LAST, branch, data);
        for leaf in 1..4 {
            insert(&tree, item, LAST, &format!("{branch} {leaf}"), data + leaf);
        }
    }
    logged(|| tree.send(tvm::SELECT, 9, tree.send(tvm::NEXT, 0, 0) as u64));
    for (name, code) in [
        ("abajo", 0x28),
        ("derecha", 0x27),
        ("derecha", 0x27),
        ("derecha", 0x27),
        ("izquierda", 0x25),
        ("izquierda", 0x25),
        ("más", 0x6B),
        ("menos", 0x6D),
        ("asterisco", 0x6A),
        ("fin", 0x23),
        ("inicio", 0x24),
        ("av pág", 0x22),
        ("re pág", 0x21),
        ("supr", 0x2E),
        ("atrás", 0x08),
    ] {
        tree.key(name, code);
    }
    logged(|| tree.send(CHARACTER, 0x0D, 1));
    println!(
        "  primera {}",
        name(&tree, tree.send(tvm::NEXT, 5, 0) as u64)
    );
    println!("  estilo {:#x} {:?}", tree.style(), tree.client());
    let first = tree.send(tvm::NEXT, 0, 0) as u64;
    println!("  mostrar {}", tree.send(tvm::SHOW, 0, first));
    println!(
        "  primera {}",
        name(&tree, tree.send(tvm::NEXT, 5, 0) as u64)
    );
    let area = rect(&tree, first, true).1;
    println!("  {area:?}");
    tree.click(area.left + 5, area.top + 5, 0);
    tree.click(area.left - 10, area.top + 9, 0);
    // SAFETY: es una ventana de aquí.
    unsafe { DestroyWindow(tree.0) };
}

fn more(parent: Handle) {
    println!("imágenes, casillas y orden");
    let tree = Control::new(
        "SysTreeView32",
        FULL | 0x100 | 8,
        [0, 0, 200, 150],
        parent,
        3,
    );
    tree.ask("alto", tvm::HEIGHT, 0, 0);
    let items = ["b", "a", "c"].map(|name| insert(&tree, 0, LAST, name, name.as_bytes()[0] as i64));
    println!("  {:?}", read(&tree, items[0]));
    tree.send(tvm::SET_IMAGES, 0, images::sample(16, 3));
    println!("  {:?}", rect(&tree, items[0], true));
    tree.ask("alto", tvm::SET_HEIGHT, 25, 0);
    tree.ask("alto", tvm::HEIGHT, 0, 0);
    tree.ask("sangría", tvm::SET_INDENT, 30, 0);
    println!("  {:?}", rect(&tree, items[1], true));
    println!("  {:#x}", tree.send(tvm::STATE, items[0], 0xF000));
    let mut change = Item {
        mask: 8,
        item: items[0],
        state: 0x2000,
        state_mask: 0xF000,
        ..Item::default()
    };
    println!("  {}", logged(|| tree.with(tvm::SET_ITEM, 0, &mut change)));
    println!("  {:#x}", tree.send(tvm::STATE, items[0], 0xF000));
    logged(|| tree.send(tvm::SELECT, 9, items[1]));
    tree.key("espacio", 0x20);
    println!("  {:#x}", tree.send(tvm::STATE, items[1], 0xF000));
    println!("  ordenar {} {}", tree.send(tvm::SORT, 0, 0), whole(&tree));
    unsafe extern "system" fn backwards(first: i64, second: i64, _: i64) -> i32 {
        (second - first) as i32
    }
    let backwards: unsafe extern "system" fn(i64, i64, i64) -> i32 = backwards;
    let mut sort = [ROOT, backwards as usize as u64, 0];
    println!(
        "  {} {}",
        tree.with(tvm::SORT_WITH, 0, &mut sort),
        whole(&tree)
    );

    println!("cambiar nombres");
    // SAFETY: es una ventana de aquí.
    unsafe { SetFocus(tree.0) };
    for (new, accept, key) in [
        ("uno más", true, 0x0D),
        ("otro", false, 0x0D),
        ("tres", true, 0x1B),
    ] {
        ANSWER.set(Some(Box::new(move |code, _| {
            (code == -460).then_some(accept as u64)
        })));
        let edit = logged(|| tree.send(tvm::EDIT, 0, items[0])) as u64;
        println!(
            "  {} {:?} {}",
            edit != 0,
            title(edit),
            tree.send(tvm::EDIT_CONTROL, 0, 0) as u64 == edit
        );
        write_label(edit, new, key);
        println!("  {}", whole(&tree));
    }
    println!("a petición");
    ANSWER.set(Some(Box::new(|code, l| {
        if code == -452 {
            // SAFETY: es un `NMTVDISPINFOW`; el texto es para siempre.
            unsafe {
                put(l, 48, wide("pedido").leak().as_ptr() as u64);
                put(l, 68, 1);
            }
        }
        None
    })));
    let mut new = Insert {
        after: LAST,
        item: Item {
            mask: 0x45,
            text: u64::MAX,
            children: -1,
            data: 9,
            ..Item::default()
        },
        ..Insert::default()
    };
    let item = tree.with(tvm::INSERT, 0, &mut new) as u64;
    println!("  {:?}", logged(|| read(&tree, item)));
    println!("  {}", logged(|| tree.send(tvm::EXPAND, 2, item)));
    ANSWER.set(None);
    // SAFETY: es una ventana de aquí.
    unsafe { DestroyWindow(tree.0) };
}
