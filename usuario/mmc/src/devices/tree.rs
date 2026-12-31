//! The tree, which keeps what is open and what is chosen when the devices change.

use super::view::Line;
use crate::native::*;
use ordenes::registry::wide;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const DELETE: u32 = 0x1101;
const EXPAND: u32 = 0x1102;
const SET_IMAGES: u32 = 0x1109;
const NEXT: u32 = 0x110A;
const SELECT: u32 = 0x110B;
const HIT_TEST: u32 = 0x1111;
const RECT: u32 = 0x1104;
const SHOW: u32 = 0x1114;
const STATE: u32 = 0x1127;
const INSERT: u32 = 0x1132;
const SELECTED: usize = 9;
const ROOT: isize = -0x10000;
/// What it notifies when another one is selected.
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
    at: Point,
    flags: u32,
    item: isize,
}

type Lines = Rc<Vec<(isize, Line)>>;

pub struct Tree {
    pub window: Window,
    /// Those that there are, with the handle of each one. The control notifies in the middle of the
    /// changes, so nobody keeps them borrowed.
    lines: RefCell<Lines>,
}

impl Tree {
    pub fn create(parent: Window, images: usize) -> Self {
        const HAS_BUTTONS: u32 = 1;
        const LINES_AT_ROOT: u32 = 4;
        const SHOW_SELECTION: u32 = 0x20;
        let style = HAS_BUTTONS | LINES_AT_ROOT | SHOW_SELECTION;
        let style = style | ws::CHILD | ws::VISIBLE | ws::TAB_STOP;
        let window = Window::create("SysTreeView32", "", style, (0, 0), parent, 0);
        window.send(SET_IMAGES, 0, images as isize);
        // With the arrows of the folders of Windows, instead of the squares of always.
        let function = lookup("uxtheme.dll", c"SetWindowTheme");
        if function != 0 {
            let theme = wide("Explorer");
            // SAFETY: it is that function, and the text ends in a null.
            unsafe {
                let set: extern "system" fn(usize, *const u16, *const u16) -> i32 =
                    std::mem::transmute(function);
                set(window.0, theme.as_ptr(), std::ptr::null());
            }
        }
        Self {
            window,
            lines: RefCell::default(),
        }
    }

    fn lines(&self) -> Lines {
        self.lines.borrow().clone()
    }

    pub fn chosen(&self) -> Option<Line> {
        let item = self.window.send(NEXT, SELECTED, 0);
        let lines = self.lines();
        let found = lines.iter().find(|one| one.0 == item);
        found.map(|one| one.1.clone())
    }

    fn is_open(&self, item: isize) -> bool {
        const OPEN: isize = 0x20;
        self.window.send(STATE, item as usize, OPEN) & OPEN != 0
    }

    /// `is_other`: they are of another view, and what was open does not count.
    pub fn set(&self, lines: Vec<Line>, is_other: bool) {
        let old = self.lines();
        if !is_other && old.iter().map(|one| &one.1).eq(&lines) {
            return;
        }
        let chosen = self.chosen().map(|one| one.key).unwrap_or_default();
        let open: HashMap<&str, bool> = old
            .iter()
            .filter(|_| !is_other)
            .map(|(item, line)| (line.key.as_str(), self.is_open(*item)))
            .collect();
        *self.lines.borrow_mut() = Rc::default();
        let new = self.window.quietly(|| {
            self.window.send(DELETE, 0, ROOT);
            // The last one of each depth.
            let mut above: Vec<isize> = Vec::new();
            let mut new = Vec::new();
            for line in lines {
                above.truncate(line.depth);
                let parent = above.last().copied().unwrap_or(ROOT);
                let item = self.insert(parent, &line);
                above.push(item);
                new.push((item, line));
            }
            for (item, line) in &new {
                const OPEN: usize = 2;
                let was_open = open.get(line.key.as_str());
                if *was_open.unwrap_or(&line.is_open) {
                    self.window.send(EXPAND, OPEN, *item);
                }
            }
            new
        });
        let item = new.iter().find(|one| one.1.key == chosen).or(new.first());
        let item = item.map_or(0, |one| one.0);
        *self.lines.borrow_mut() = Rc::new(new);
        self.window.send(SELECT, SELECTED, item);
    }

    fn insert(&self, parent: isize, line: &Line) -> isize {
        const LAST: isize = -0xFFFE;
        const TEXT_AND_IMAGES: u32 = 1 | 2 | 0x20;
        let text = wide(&line.text);
        let mut insert = Insert {
            parent,
            after: LAST,
            mask: TEXT_AND_IMAGES,
            text: text.as_ptr() as usize,
            image: line.image,
            selected_image: line.image,
            ..Insert::default()
        };
        self.window.send_with(INSERT, 0, &mut insert)
    }

    /// Chooses the first one of a device, and shows it.
    pub fn choose(&self, id: &str) {
        let lines = self.lines();
        let is_it = |line: &Line| {
            let device = line.device.as_deref();
            device.is_some_and(|one| one.eq_ignore_ascii_case(id))
        };
        if let Some((item, _)) = lines.iter().find(|one| is_it(&one.1)) {
            self.window.send(SELECT, SELECTED, *item);
            self.window.send(SHOW, 0, *item);
        }
    }

    /// Chooses the one under the mouse, as the console of Windows does before opening its menu.
    /// Returns whether there is one.
    pub fn choose_pointed(&self) -> bool {
        const ON_ITEM: u32 = 0x46;
        let mut test = HitTest {
            at: self.window.mouse(),
            ..HitTest::default()
        };
        let item = self.window.send_with(HIT_TEST, 0, &mut test);
        let is_on = item != 0 && test.flags & ON_ITEM != 0;
        if is_on {
            self.window.send(SELECT, SELECTED, item);
        }
        is_on
    }

    /// Where the menu of the chosen one is opened with the keyboard.
    pub fn below_chosen(&self) -> Point {
        const ONLY_TEXT: usize = 1;
        let item = self.window.send(NEXT, SELECTED, 0);
        let area = self.window.area();
        // The handle goes where the answer comes.
        let mut place = [0_u64; 2];
        place[0] = item as u64;
        let is_seen = self.window.send_with(RECT, ONLY_TEXT, &mut place) != 0;
        let [left, bottom] = match is_seen {
            true => [place[0] as i32, (place[1] >> 32) as i32],
            false => [40, 40],
        };
        Point {
            x: area.left + left,
            y: area.top + bottom,
        }
    }
}
