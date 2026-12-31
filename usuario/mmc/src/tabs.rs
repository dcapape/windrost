//! A row of tabs, without what goes in each one.

use crate::native::*;
use ordenes::registry::wide;

const GET_CHOSEN: u32 = 0x130B;
const SET_CHOSEN: u32 = 0x130C;
const INSERT: u32 = 0x133E;

/// `TCITEMW`.
#[repr(C)]
#[derive(Default)]
struct Item {
    mask: u32,
    state: [u32; 2],
    text: usize,
    size: i32,
    image: i32,
    data: isize,
}

#[derive(Clone, Copy)]
pub struct Tabs(pub Window);

impl Tabs {
    /// `is_below`: they are below what they show.
    pub fn create(parent: Window, id: u16, names: &[&str], is_below: bool, font: usize) -> Self {
        const BOTTOM: u32 = 2;
        let style = ws::CHILD | ws::VISIBLE | ws::TAB_STOP | if is_below { BOTTOM } else { 0 };
        let window = Window::create("SysTabControl32", "", style, (0, 0), parent, id.into());
        window.send(wm::SET_FONT, font, 1);
        for (at, name) in names.iter().enumerate() {
            const TEXT: u32 = 1;
            let text = wide(name);
            let mut item = Item {
                mask: TEXT,
                text: text.as_ptr() as usize,
                ..Item::default()
            };
            window.send_with(INSERT, at, &mut item);
        }
        Self(window)
    }

    pub fn chosen(self) -> usize {
        self.0.send(GET_CHOSEN, 0, 0).max(0) as usize
    }

    pub fn choose(self, at: usize) {
        self.0.send(SET_CHOSEN, at, 0);
    }
}
