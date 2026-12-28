//! Image lists, functions placed in front of a window's own, tooltips and memory.

use crate::*;

#[repr(C)]
#[derive(Default)]
struct ImageInfo {
    image: Handle,
    mask: Handle,
    unused: [i32; 2],
    area: Rect,
}

type Added = unsafe extern "system" fn(Handle, u32, u64, u64, u64, u64) -> u64;

#[link(name = "comctl32")]
unsafe extern "system" {
    pub fn ImageList_Create(w: i32, h: i32, flags: u32, first: i32, grow: i32) -> Handle;
    pub fn ImageList_Destroy(list: Handle) -> i32;
    pub fn ImageList_GetImageCount(list: Handle) -> i32;
    fn ImageList_SetImageCount(list: Handle, count: u32) -> i32;
    fn ImageList_GetIconSize(list: Handle, w: *mut i32, h: *mut i32) -> i32;
    fn ImageList_SetIconSize(list: Handle, w: i32, h: i32) -> i32;
    fn ImageList_Add(list: Handle, image: Handle, mask: Handle) -> i32;
    pub fn ImageList_AddMasked(list: Handle, image: Handle, color: u32) -> i32;
    fn ImageList_ReplaceIcon(list: Handle, at: i32, icon: Handle) -> i32;
    fn ImageList_Remove(list: Handle, at: i32) -> i32;
    fn ImageList_SetBkColor(list: Handle, color: u32) -> u32;
    fn ImageList_GetBkColor(list: Handle) -> u32;
    fn ImageList_Draw(list: Handle, at: i32, dc: Handle, x: i32, y: i32, style: u32) -> i32;
    fn ImageList_GetImageInfo(list: Handle, at: i32, info: *mut ImageInfo) -> i32;
    fn ImageList_GetIcon(list: Handle, at: i32, flags: u32) -> Handle;
    fn ImageList_Duplicate(list: Handle) -> Handle;
    pub fn SetWindowSubclass(window: Handle, added: Added, id: u64, data: u64) -> i32;
    fn GetWindowSubclass(window: Handle, added: Added, id: u64, data: *mut u64) -> i32;
    fn RemoveWindowSubclass(window: Handle, added: Added, id: u64) -> i32;
    pub fn DefSubclassProc(window: Handle, message: u32, w: u64, l: u64) -> u64;
}

/// A plain square with a pink background, which will be transparent.
pub fn picture(size: i32, count: i32) -> Handle {
    const COLORS: [u32; 3] = [0x0000C0, 0x00A000, 0xC00000];
    // SAFETY: everything is created here.
    unsafe {
        let screen = GetDC(0);
        let context = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, size * count, size);
        ReleaseDC(0, screen);
        let old = SelectObject(context, bitmap);
        for at in 0..count {
            let paint = |inset: i32, color: u32| {
                let brush = CreateSolidBrush(color);
                let old = SelectObject(context, brush);
                let side = size - 2 * inset;
                PatBlt(context, at * size + inset, inset, side, side, 0xF0_0021);
                SelectObject(context, old);
                DeleteObject(brush);
            };
            paint(0, 0xFF00FF);
            paint(size / 8, COLORS[at as usize % 3]);
        }
        SelectObject(context, old);
        DeleteDC(context);
        bitmap
    }
}

pub fn sample(size: i32, count: i32) -> Handle {
    // SAFETY: everything is created here.
    unsafe {
        let list = ImageList_Create(size, size, 0x21, count, 4);
        let bitmap = picture(size, count);
        ImageList_AddMasked(list, bitmap, 0xFF00FF);
        DeleteObject(bitmap);
        list
    }
}

pub fn compare() {
    lists();
    subclasses();
    tips();
    memory();
}

fn lists() {
    println!("listas de imágenes");
    // SAFETY: everything is created here, and the pointers are valid.
    unsafe {
        let list = ImageList_Create(16, 16, 0x21, 2, 2);
        println!("  {}", ImageList_GetImageCount(list));
        let bitmap = picture(16, 3);
        println!("  {}", ImageList_AddMasked(list, bitmap, 0xFF00FF));
        println!("  {}", ImageList_Add(list, bitmap, 0));
        println!("  {}", ImageList_GetImageCount(list));
        let icon = LoadIconW(0, 32512);
        println!("  {}", ImageList_ReplaceIcon(list, -1, icon));
        println!("  {}", ImageList_ReplaceIcon(list, 1, icon));
        println!("  {}", ImageList_ReplaceIcon(list, 50, icon));
        let (mut w, mut h) = (0, 0);
        println!("  {} {w} {h}", ImageList_GetIconSize(list, &mut w, &mut h));
        println!("  {} {w} {h}", ImageList_GetIconSize(list, &mut w, &mut h));
        let mut info = ImageInfo::default();
        println!("  {}", ImageList_GetImageInfo(list, 1, &mut info));
        println!("  {:?} {} {}", info.area, info.image != 0, info.mask != 0);
        println!("  {}", ImageList_GetImageInfo(list, 40, &mut info));
        println!(
            "  fondo {:#x} {:#x} {:#x}",
            ImageList_GetBkColor(list),
            ImageList_SetBkColor(list, 0x123456),
            ImageList_GetBkColor(list)
        );
        ImageList_SetBkColor(list, u32::MAX);

        let screen = GetDC(0);
        let context = CreateCompatibleDC(screen);
        let target = CreateCompatibleBitmap(screen, 40, 40);
        ReleaseDC(0, screen);
        let old = SelectObject(context, target);
        for style in [0, 1, 0x10] {
            PatBlt(context, 0, 0, 40, 40, 0xFF_0062);
            println!(
                "  dibujar {}",
                ImageList_Draw(list, 2, context, 5, 5, style)
            );
            let points = [(4, 4), (5, 5), (7, 7), (12, 12), (20, 20), (21, 21)];
            println!("  {:x?}", points.map(|(x, y)| GetPixel(context, x, y)));
        }
        println!("  dibujar {}", ImageList_Draw(list, 30, context, 5, 5, 0));
        let icon = ImageList_GetIcon(list, 0, 0);
        let mut data = IconInfo::default();
        println!("  icono {} {}", GetIconInfo(icon, &mut data), data.icon);
        DestroyIcon(icon);
        println!(
            "  quitar {} {} {}",
            ImageList_Remove(list, 0),
            ImageList_Remove(list, 99),
            ImageList_GetImageCount(list)
        );
        let copy = ImageList_Duplicate(list);
        println!("  {} {}", copy != 0, ImageList_GetImageCount(copy));
        println!(
            "  {} {}",
            ImageList_SetImageCount(copy, 10),
            ImageList_GetImageCount(copy)
        );
        println!(
            "  {} {}",
            ImageList_Remove(copy, -1),
            ImageList_GetImageCount(copy)
        );
        println!(
            "  {} {}",
            ImageList_SetIconSize(list, 20, 20),
            ImageList_GetImageCount(list)
        );
        println!("  {} {}", ImageList_Destroy(copy), ImageList_Destroy(list));
        println!("  {} {}", ImageList_Destroy(0), ImageList_GetImageCount(0));
        SelectObject(context, old);
        DeleteObject(target);
        DeleteObject(bitmap);
        DeleteDC(context);
    }
}

unsafe extern "system" fn added(
    window: Handle,
    message: u32,
    w: u64,
    l: u64,
    id: u64,
    data: u64,
) -> u64 {
    // SAFETY: it is the data that Windows gives.
    unsafe {
        if message == 0x8001 {
            println!("    {id} con {data}: {w} {l}");
            if id == 2 && w == 7 {
                RemoveWindowSubclass(window, added, 2);
            }
            return DefSubclassProc(window, message, w + 1, l) + 1;
        }
        if message == 0x82 {
            println!("    {id}: se destruye");
        }
        DefSubclassProc(window, message, w, l)
    }
}

unsafe extern "system" fn base(window: Handle, message: u32, w: u64, l: u64) -> u64 {
    if message == 0x8001 {
        println!("    base: {w} {l}");
        return 100;
    }
    // SAFETY: it is the data that Windows gives.
    unsafe { DefWindowProcW(window, message, w, l) }
}

fn subclasses() {
    println!("subclases");
    register("base", base, 0);
    // SAFETY: the functions are from here.
    unsafe {
        let window = create("base", "", POPUP, [-4000, -3000, 50, 50], 0, 0);
        println!(
            "  {}",
            [1, 2, 3]
                .map(|id| SetWindowSubclass(window, added, id, id * 10))
                .iter()
                .sum::<i32>()
        );
        println!("  {}", SendMessageW(window, 0x8001, 0, 5));
        println!("  {}", SetWindowSubclass(window, added, 1, 77));
        let mut data = 0;
        println!(
            "  {} {data}",
            GetWindowSubclass(window, added, 1, &mut data)
        );
        println!("  {}", GetWindowSubclass(window, added, 1, &mut data));
        println!(
            "  {data} {}",
            GetWindowSubclass(window, added, 9, &mut data)
        );
        println!("  {}", SendMessageW(window, 0x8001, 6, 5));
        println!("  {}", SendMessageW(window, 0x8001, 0, 5));
        println!(
            "  {} {}",
            RemoveWindowSubclass(window, added, 3),
            RemoveWindowSubclass(window, added, 3)
        );
        println!("  {}", SendMessageW(window, 0x8001, 0, 5));
        println!("  {}", SetWindowSubclass(0, added, 1, 1));
        DestroyWindow(window);
    }
}

/// `TOOLINFOW`.
#[repr(C)]
#[derive(Default)]
pub struct Tool {
    pub size: u32,
    pub flags: u32,
    pub window: Handle,
    pub id: u64,
    pub area: Rect,
    pub instance: u64,
    pub text: u64,
    pub data: u64,
    pub reserved: u64,
}

pub unsafe fn describe_tip(code: i32, l: u64) -> String {
    // SAFETY: it is an `NMTTDISPINFOW`.
    match code {
        -530 => unsafe { format!(" {:#x}", field::<u32>(l, 192)) },
        _ => String::new(),
    }
}

fn tips() {
    println!("avisos emergentes");
    let parent = parent();
    let tip = Control(create(
        "tooltips_class32",
        "",
        POPUP | 1,
        [0, 0, 0, 0],
        parent,
        0,
    ));
    println!("  estilo {:#x}", tip.style());
    tip.send(SET_FONT, font(), 0);
    let text = wide("Un aviso");
    let tool = |id: u64, text: u64| Tool {
        size: size_of::<Tool>() as u32,
        window: parent,
        id,
        area: Rect {
            left: 10,
            top: 10,
            right: 50,
            bottom: 30,
        },
        text,
        ..Tool::default()
    };
    println!(
        "  poner {}",
        tip.with(0x432, 0, &mut tool(1, text.as_ptr() as u64))
    );
    println!("  poner {}", tip.with(0x432, 0, &mut tool(2, u64::MAX)));
    tip.ask("cuántos", 0x40D, 0, 0);
    let mut buffer = [0u16; 100];
    let mut read = tool(1, buffer.as_mut_ptr() as u64);
    tip.with(0x438, 100, &mut read);
    println!("  «{}»", narrow(&buffer));
    ANSWER.set(Some(Box::new(|code, l| {
        if code == -530 {
            // SAFETY: it is an `NMTTDISPINFOW`; the text lasts forever.
            unsafe { put(l, 24, wide("pedido").leak().as_ptr() as u64) };
        }
        None
    })));
    let mut read = tool(2, buffer.as_mut_ptr() as u64);
    logged(|| tip.with(0x438, 100, &mut read));
    println!("  «{}»", narrow(&buffer));
    ANSWER.set(None);
    for kind in [0, 1, 2, 3] {
        print!("  {}", tip.send(0x415, kind, 0));
    }
    println!();
    tip.ask("esperar", 0x403, 3, 100);
    tip.ask("esperar", 0x415, 3, 0);
    tip.ask("todas", 0x403, 0, 200);
    for kind in [1, 2, 3] {
        print!("  {}", tip.send(0x415, kind, 0));
    }
    println!();
    tip.ask("ancho máximo", 0x419, 0, 0);
    tip.ask("ancho máximo", 0x418, 0, 150);
    tip.ask("ancho máximo", 0x419, 0, 0);
    println!("  quitar {}", tip.with(0x433, 0, &mut tool(1, 0)));
    tip.ask("cuántos", 0x40D, 0, 0);
    println!("  {}", tip.with(0x435, 0, &mut tool(1, 0)));
    // SAFETY: they are windows from here.
    unsafe {
        DestroyWindow(tip.0);
        DestroyWindow(parent);
    }
}

/// The pointer lists that many programs use, and that are looked up by number.
fn memory() {
    println!("listas de punteros");
    #[link(name = "comctl32")]
    unsafe extern "system" {
        fn DPA_Create(grow: i32) -> Handle;
        fn DPA_InsertPtr(list: Handle, at: i32, pointer: u64) -> i32;
        fn DPA_GetPtr(list: Handle, at: i64) -> u64;
        fn DPA_DeletePtr(list: Handle, at: i32) -> u64;
        fn DPA_Destroy(list: Handle) -> i32;
        fn DSA_Create(size: i32, grow: i32) -> Handle;
        fn DSA_InsertItem(list: Handle, at: i32, item: *const u32) -> i32;
        fn DSA_GetItemPtr(list: Handle, at: i32) -> *const u32;
        fn DSA_Destroy(list: Handle) -> i32;
    }
    // SAFETY: the lists are created here.
    unsafe {
        let list = DPA_Create(4);
        println!(
            "  {:?}",
            [(0, 5), (0, 6), (0x7FFF_FFFF, 7), (1, 8)].map(|(at, p)| DPA_InsertPtr(list, at, p))
        );
        println!("  {:?}", [0, 1, 2, 3, 4].map(|at| DPA_GetPtr(list, at)));
        println!("  {} {}", DPA_DeletePtr(list, 1), DPA_DeletePtr(list, 9));
        println!(
            "  {:?} {}",
            [0, 1, 2, 3].map(|at| DPA_GetPtr(list, at)),
            DPA_Destroy(list)
        );
        let list = DSA_Create(4, 2);
        println!("  {:?}", [3, 4].map(|item| DSA_InsertItem(list, 0, &item)));
        println!(
            "  {} {} {}",
            *DSA_GetItemPtr(list, 0),
            DSA_GetItemPtr(list, 5).is_null(),
            DSA_Destroy(list)
        );
    }
}
