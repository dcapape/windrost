//! What a program does rarely, or does wrong: senseless comparisons, changing the control while it
//! is notifying, sizes that go out of range.

use crate::bars::{button, tb};
use crate::lists::lvm;
use crate::*;

pub fn compare() {
    // NM_CUSTOMDRAW depends on when it is drawn.
    quiet(&[-12]);
    let parent = parent();
    let shown = shown_parent();
    order(parent);
    columns(parent);
    edits(shown);
    trees(shown);
    bars(parent);
    pointers();
    images();
    quiet(&[]);
    // SAFETY: they are windows from here.
    unsafe {
        DestroyWindow(shown);
        DestroyWindow(parent);
    }
}

/// It never says that two are equal, and does not agree with itself.
unsafe extern "system" fn nonsense(one: u64, two: u64, _: u64) -> i32 {
    if (one ^ two).count_ones() % 2 == 0 {
        1
    } else {
        -1
    }
}

/// All that matters is that all of them are still there, not in what order.
fn order(parent: Handle) {
    println!("orden sin sentido");
    const COUNT: i64 = 200;
    let list = Control::new("SysListView32", 1, [0, 0, 200, 150], parent, 20);
    lists::column(&list, 0, "A", 90, 0);
    for at in 0..COUNT {
        lists::insert(&list, at as i32, &format!("{at}"), at);
    }
    let compare = nonsense as *const () as u64;
    println!("  lista {}", list.send(lvm::SORT, 0, compare));
    let mut names: Vec<i64> = (0..COUNT)
        .filter_map(|at| lists::text(&list, at as i32, 0, 20).1.parse().ok())
        .collect();
    names.sort_unstable();
    println!("  {}", names.into_iter().eq(0..COUNT));
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(list.0) };
}

fn columns(parent: Handle) {
    println!("formato de una columna");
    const FORMAT: u32 = 1;
    const IMAGE: u32 = 0x10;
    let list = Control::new("SysListView32", 1, [0, 0, 200, 150], parent, 21);
    lists::column(&list, 0, "A", 50, 0);
    lists::column(&list, 1, "B", 50, 1);
    let format = || {
        let mut column = lists::Column {
            mask: FORMAT,
            ..lists::Column::default()
        };
        list.with(lvm::COLUMN, 1, &mut column);
        column.format
    };
    println!("  {:#x}", format());
    for (mask, value) in [(IMAGE, 0), (FORMAT, 2), (FORMAT | IMAGE, 1), (FORMAT, 0)] {
        const SET_COLUMN: u32 = 0x1060;
        let mut column = lists::Column {
            mask,
            format: value,
            ..lists::Column::default()
        };
        let done = list.with(SET_COLUMN, 1, &mut column);
        println!("  {mask:#x} {value}: {done} {:#x}", format());
    }
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(list.0) };
}

/// The box for changing a name already exists when the notification is sent.
fn edits(parent: Handle) {
    const EDIT_LABELS: u32 = 0x200;
    for refuse in [false, true] {
        println!("cuadro al avisar, se niega: {refuse}");
        let list = Control::new(
            "SysListView32",
            1 | EDIT_LABELS,
            [0, 0, 200, 150],
            parent,
            22,
        );
        lists::column(&list, 0, "A", 90, 0);
        lists::insert(&list, 0, "uno", 0);
        // SAFETY: it is a window from here.
        unsafe { SetFocus(list.0) };
        let window = list.0;
        ANSWER.set(Some(Box::new(move |code, _| {
            (code == -175).then(|| {
                let edit = Control(window).send(lvm::EDIT_CONTROL, 0, 0) as u64;
                println!("  existe {}", edit != 0);
                // SAFETY: the text is valid during the call.
                unsafe { SetWindowTextW(edit, wide("del programa").as_ptr()) };
                refuse as u64
            })
        })));
        let edit = list.send(lvm::EDIT, 0, 0) as u64;
        println!("  {} «{}»", edit != 0, title(edit));
        println!("  {}", list.send(lvm::EDIT_CONTROL, 0, 0) != 0);
        ANSWER.set(None);
        // SAFETY: it is a window from here.
        unsafe { DestroyWindow(list.0) };
    }
}

fn trees(parent: Handle) {
    println!("árbol");
    const LINES_AND_BUTTONS: u32 = 7;
    let other = Control::new("Button", 0, [300, 0, 50, 20], parent, 23);
    let tree = Control::new(
        "SysTreeView32",
        LINES_AND_BUTTONS,
        [0, 0, 200, 150],
        parent,
        24,
    );
    // SAFETY: they are windows from here.
    unsafe { SetFocus(other.0) };
    let first = trees::insert(&tree, 0, 0, "uno", 1);
    trees::insert(&tree, 0, 0, "dos", 2);
    const CARET: u64 = 9;
    let chosen = || trees::name(&tree, tree.send(trees::tvm::NEXT, CARET, 0) as u64);
    println!("  {}", chosen());
    // SAFETY: the same.
    logged(|| unsafe { SetFocus(tree.0) });
    println!("  {}", chosen());
    tree.send(trees::tvm::DELETE, 0, first);
    println!("  {}", chosen());
    // A click without having the keyboard selects only that one.
    tree.send(trees::tvm::SELECT, CARET, 0);
    trees::insert(&tree, 0, 0, "tres", 3);
    // SAFETY: the same.
    unsafe { SetFocus(other.0) };
    tree.click(45, 24, 0);
    println!("  {}", chosen());
    // SAFETY: the same.
    unsafe {
        DestroyWindow(tree.0);
        DestroyWindow(other.0);
    }
}

fn bars(parent: Handle) {
    println!("separador con número");
    const SEPARATOR: u8 = 1;
    let bar = Control::new("ToolbarWindow32", 0x4C, [0, 0, 300, 30], parent, 25);
    bar.send(tb::STRUCT_SIZE, size_of::<bars::Button>() as u64, 0);
    let mut buttons = [
        button(-2, 10, 0, ""),
        button(60, 20, SEPARATOR, ""),
        button(-2, 30, 0, ""),
    ];
    println!("  {}", bar.with(tb::ADD, 3, &mut buttons));
    for command in [10, 20, 30, 40] {
        println!("  {command}: {}", bar.send(tb::TO_INDEX, command, 0));
    }
    let mut area = Rect::default();
    println!("  {}", bar.with(tb::RECT_OF, 20, &mut area));
    println!("  ancho {}", area.right - area.left);
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(bar.0) };

    println!("quitar un botón mientras se quita otro");
    let bar = Control::new("ToolbarWindow32", 0x4C, [0, 0, 300, 30], parent, 26);
    bar.send(tb::STRUCT_SIZE, size_of::<bars::Button>() as u64, 0);
    bar.with(tb::ADD, 1, &mut [button(-2, 10, 0, "")]);
    let window = bar.0;
    let is_first = Cell::new(true);
    ANSWER.set(Some(Box::new(move |code, _| {
        const DELETING: i32 = -703;
        if code == DELETING && is_first.replace(false) {
            Control(window).send(tb::DELETE, 0, 0);
        }
        None
    })));
    bar.send(tb::DELETE, 0, 0);
    ANSWER.set(None);
    println!("  quedan {}", bar.send(tb::COUNT, 0, 0));
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(bar.0) };

    println!("marcas de un deslizador enorme");
    const AUTO_TICKS: u32 = 1;
    let slider = Control::new("msctls_trackbar32", AUTO_TICKS, [0, 0, 300, 30], parent, 27);
    slider.send(0x408, 0, 1000);
    slider.send(0x414, 7, 0);
    println!("  {}", slider.send(0x410, 0, 0));
    println!("  {:?}", [0, 1, 141].map(|at| slider.send(0x403, at, 0)));
    // SAFETY: it is a window from here.
    unsafe { DestroyWindow(slider.0) };
}

type Compare = unsafe extern "system" fn(u64, u64, u64) -> i32;
type Merge = unsafe extern "system" fn(u32, u64, u64, u64) -> u64;

#[link(name = "comctl32")]
unsafe extern "system" {
    fn DPA_Create(grow: i32) -> Handle;
    fn DPA_InsertPtr(list: Handle, at: i32, pointer: u64) -> i32;
    fn DPA_GetPtr(list: Handle, at: i64) -> u64;
    fn DPA_Destroy(list: Handle) -> i32;
    fn DPA_Sort(list: Handle, compare: Compare, data: u64) -> i32;
    fn DPA_Merge(
        target: Handle,
        source: Handle,
        options: u32,
        compare: Compare,
        merge: Merge,
        data: u64,
    ) -> i32;
}

fn pointers() {
    println!("juntar listas de punteros");
    unsafe extern "system" fn by_value(one: u64, two: u64, _: u64) -> i32 {
        one.cmp(&two) as i32
    }
    unsafe extern "system" fn first(_: u32, one: u64, _: u64, _: u64) -> u64 {
        one
    }
    const END: i32 = i32::MAX;
    // SAFETY: the lists are created here.
    unsafe {
        let filled = |items: &[u64]| {
            let list = DPA_Create(4);
            for &item in items {
                DPA_InsertPtr(list, END, item);
            }
            list
        };
        // It is read like this, with a macro.
        let count = |list: Handle| *(list as *const i32);
        let all = |list| -> Vec<u64> {
            (0..count(list))
                .map(|at| DPA_GetPtr(list, at as i64))
                .collect()
        };
        for (name, options) in [("normal", 2), ("unión", 4), ("intersección", 8)] {
            const SORTED: u32 = 1;
            let (one, two) = (filled(&[1, 3, 5, 7]), filled(&[2, 3, 7, 9]));
            DPA_Merge(one, two, SORTED | options, by_value, first, 0);
            println!("  {name}: {:?}", all(one));
            DPA_Destroy(one);
            DPA_Destroy(two);
        }
        // `DPA_FastDeleteLastPtr` only lowers the count.
        let list = filled(&[1, 2, 3]);
        *(list as *mut i32) -= 1;
        DPA_InsertPtr(list, END, 9);
        println!("  {:?}", all(list));
        DPA_Destroy(list);
        let numbers: Vec<u64> = (0..200).collect();
        let list = filled(&numbers);
        DPA_Sort(list, nonsense, 0);
        let mut sorted = all(list);
        sorted.sort_unstable();
        println!("  {}", sorted == numbers);
        DPA_Destroy(list);
    }
}

/// `IMAGELISTDRAWPARAMS`.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Drawing {
    size: u32,
    list: Handle,
    at: i32,
    context: Handle,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    source_x: i32,
    source_y: i32,
    back: u32,
    fore: u32,
    style: u32,
    operation: u32,
    state: u32,
    alpha: u32,
    effect: u32,
}

fn images() {
    println!("dibujar un trozo de una imagen");
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn ImageList_DrawIndirect(asked: *const Drawing) -> i32;
        fn ImageList_SetIconSize(list: Handle, w: i32, h: i32) -> i32;
        fn ImageList_GetIconSize(list: Handle, w: *mut i32, h: *mut i32) -> i32;
    }
    const NO_COLOR: u32 = u32::MAX;
    const TRANSPARENT: u32 = 1;
    /// Overlay number 5, which nobody has chosen.
    const OVERLAY: u32 = 5 << 8;
    // SAFETY: everything is created here, and the pointers are valid.
    unsafe {
        let list = images::sample(16, 2);
        let screen = GetDC(0);
        let context = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, 40, 40);
        let old = SelectObject(context, bitmap);
        for (source, size, style) in [
            ((0, 0), (0, 0), 0),
            ((4, 4), (0, 0), 0),
            ((8, 0), (100, 4), 0),
            ((0, 0), (0, 0), OVERLAY),
        ] {
            let asked = Drawing {
                size: size_of::<Drawing>() as u32,
                list,
                context,
                width: size.0,
                height: size.1,
                source_x: source.0,
                source_y: source.1,
                back: NO_COLOR,
                fore: NO_COLOR,
                style: TRANSPARENT | style,
                ..Drawing::default()
            };
            println!(
                "  {source:?} {size:?}: {}",
                ImageList_DrawIndirect(&asked) != 0
            );
        }
        SelectObject(context, old);
        DeleteObject(bitmap);
        DeleteDC(context);
        ReleaseDC(0, screen);
        let (mut width, mut height) = (0, 0);
        println!("  {}", ImageList_SetIconSize(list, 0, -5));
        ImageList_GetIconSize(list, &mut width, &mut height);
        println!("  {width} {height}");
        images::ImageList_Destroy(list);
    }
}
