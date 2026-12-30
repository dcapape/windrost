//! The tree with the views.

use crate::icons;
use crate::native::*;
use crate::rows::View;
use ordenes::either;
use ordenes::registry::wide;

const INSERT: u32 = 0x1132;
const EXPAND: u32 = 0x1102;
const SET_IMAGES: u32 = 0x1109;
const NEXT: u32 = 0x110A;
const SELECT: u32 = 0x110B;
const HIT_TEST: u32 = 0x1111;
/// `TVGN_CARET`.
const SELECTED: usize = 9;

/// Aviso.
pub const SELECTED_OTHER: i32 = -451;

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

/// `TVHITTESTINFO`.
#[repr(C)]
#[derive(Default)]
struct HitTest {
    point: Point,
    flags: u32,
    item: isize,
}

pub struct Tree {
    pub window: Window,
    items: Vec<(isize, View)>,
}

impl Tree {
    pub fn create(parent: Window, images: usize) -> Self {
        const HAS_BUTTONS: u32 = 1;
        const LINES_AT_ROOT: u32 = 4;
        const SHOW_SELECTION: u32 = 0x20;
        const ROOT: isize = -0x10000;
        const LAST: isize = -0xFFFE;
        let style = HAS_BUTTONS | LINES_AT_ROOT | SHOW_SELECTION | ws::CHILD | ws::VISIBLE;
        let window = Window::create("SysTreeView32", "", style, (0, 0), parent, 0);
        window.send(SET_IMAGES, 0, images as isize);
        let insert = |parent, name: &str, image| {
            const TEXT_AND_IMAGES: u32 = 1 | 2 | 0x20;
            let text = wide(name);
            let mut insert = Insert {
                parent,
                after: LAST,
                mask: TEXT_AND_IMAGES,
                text: text.as_ptr() as usize,
                image,
                selected_image: image,
                ..Insert::default()
            };
            window.send_with(INSERT, 0, &mut insert)
        };
        let top = insert(ROOT, View::Overview.title(), icons::SHIELD);
        let inbound = insert(top, View::Inbound.title(), icons::INBOUND);
        let outbound = insert(top, View::Outbound.title(), icons::OUTBOUND);
        // It has nothing of its own: it shows the first one.
        let watch = insert(top, either!("Supervisión", "Monitoring"), icons::WATCH);
        let connections = insert(watch, View::Connections.title(), icons::CONNECTIONS);
        let blocked = insert(watch, View::Blocked.title(), icons::BLOCKS);
        for parent in [top, watch] {
            window.send(EXPAND, 2, parent);
        }
        let items = vec![
            (top, View::Overview),
            (inbound, View::Inbound),
            (outbound, View::Outbound),
            (connections, View::Connections),
            (blocked, View::Blocked),
            (watch, View::Connections),
        ];
        Self { window, items }
    }

    pub fn view(&self) -> View {
        let item = self.window.send(NEXT, SELECTED, 0);
        let found = self.items.iter().find(|one| one.0 == item);
        found.map_or(View::Overview, |one| one.1)
    }

    pub fn select(&self, view: View) {
        if let Some((item, _)) = self.items.iter().find(|one| one.1 == view) {
            self.window.send(SELECT, SELECTED, *item);
        }
    }

    /// Selects the one under the mouse, if there is one.
    pub fn select_under_mouse(&self) -> bool {
        let mut test = HitTest {
            point: self.window.mouse(),
            ..HitTest::default()
        };
        let item = self.window.send_with(HIT_TEST, 0, &mut test);
        if item != 0 {
            self.window.send(SELECT, SELECTED, item);
        }
        item != 0
    }
}
