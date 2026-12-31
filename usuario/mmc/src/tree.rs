//! The tree on the left, with the only thing that this console has.

use crate::icons;
use crate::native::*;
use ordenes::either;
use ordenes::registry::wide;

/// `TVINSERTSTRUCTW`, with its `TVITEMEXW`.
#[repr(C)]
#[derive(Default)]
struct Insert {
    parent: isize,
    after: isize,
    mask: u32,
    item: isize,
    state: [u32; 2],
    text: usize,
    size: i32,
    image: i32,
    selected_image: i32,
    children: i32,
    data: isize,
    rest: [usize; 5],
}

pub fn title() -> &'static str {
    either!("Servicios (locales)", "Services (Local)")
}

pub fn create(parent: Window, images: usize) -> Window {
    const INSERT: u32 = 0x1132;
    const SET_IMAGES: u32 = 0x1109;
    const SELECT: u32 = 0x110B;
    const SELECTED: usize = 9;
    const SHOW_SELECTION: u32 = 0x20;
    const ROOT: isize = -0x10000;
    const LAST: isize = -0xFFFE;
    const TEXT_AND_IMAGES: u32 = 1 | 2 | 0x20;
    let style = SHOW_SELECTION | ws::CHILD | ws::VISIBLE;
    let window = Window::create("SysTreeView32", "", style, (0, 0), parent, 0);
    window.send(SET_IMAGES, 0, images as isize);
    let text = wide(title());
    let mut insert = Insert {
        parent: ROOT,
        after: LAST,
        mask: TEXT_AND_IMAGES,
        text: text.as_ptr() as usize,
        image: icons::CONSOLE,
        selected_image: icons::CONSOLE,
        ..Insert::default()
    };
    let item = window.send_with(INSERT, 0, &mut insert);
    window.send(SELECT, SELECTED, item);
    window
}
