//! The tree on the left.

use crate::icons;
use crate::native::*;
use ordenes::either;
use ordenes::registry::wide;
use std::cell::RefCell;

const DELETE: u32 = 0x1101;
const EXPAND: u32 = 0x1102;
const SET_IMAGES: u32 = 0x1109;
const NEXT: u32 = 0x110A;
const SELECT: u32 = 0x110B;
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

pub fn title() -> &'static str {
    either!("Servicios (locales)", "Services (Local)")
}

fn window(parent: Window, images: usize, more: u32) -> Window {
    const SHOW_SELECTION: u32 = 0x20;
    let style = SHOW_SELECTION | ws::CHILD | ws::VISIBLE | more;
    let window = Window::create("SysTreeView32", "", style, (0, 0), parent, 0);
    window.send(SET_IMAGES, 0, images as isize);
    window
}

fn insert(window: Window, parent: isize, name: &str, image: i32) -> isize {
    const LAST: isize = -0xFFFE;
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
}

/// The one of the services, which only have one thing.
pub fn create(parent: Window, images: usize) -> Window {
    let window = window(parent, images, 0);
    let item = insert(window, ROOT, title(), icons::CONSOLE);
    window.send(SELECT, SELECTED, item);
    window
}

/// One of a tree with several.
pub struct Node<'a> {
    /// The path of the one that contains it, which goes before.
    pub parent: Option<&'a str>,
    pub path: String,
    pub name: String,
    pub image: i32,
}

/// The one of the folders of tasks, and the one of the logs.
pub struct Folders {
    pub window: Window,
    /// The path of each one, in the order in which they are shown.
    all: RefCell<Vec<(isize, String)>>,
}

impl Folders {
    pub fn create(parent: Window, images: usize) -> Self {
        const HAS_BUTTONS: u32 = 1;
        const HAS_LINES: u32 = 2;
        const LINES_AT_ROOT: u32 = 4;
        Self {
            window: window(parent, images, HAS_BUTTONS | HAS_LINES | LINES_AT_ROOT),
            all: RefCell::default(),
        }
    }

    /// The path of the selected one.
    pub fn chosen(&self) -> String {
        let item = self.window.send(NEXT, SELECTED, 0);
        let all = self.all.borrow();
        let found = all.iter().find(|one| one.0 == item);
        found.map_or("\\".into(), |one| one.1.clone())
    }

    pub fn choose(&self, path: &str) {
        let all = self.all.borrow();
        let item = all.iter().find(|one| one.1.eq_ignore_ascii_case(path));
        let item = item.map(|one| one.0);
        drop(all);
        if let Some(item) = item {
            self.window.send(SELECT, SELECTED, item);
        }
    }

    /// Shows these, in which each one goes after the one that contains it.
    pub fn set(&self, paths: &[String]) {
        let nodes = paths.iter().map(|path| {
            let (parent, name) = path.rsplit_once('\\').unwrap_or_default();
            let parent = if parent.is_empty() { "\\" } else { parent };
            let is_inside = path != parent && paths.iter().any(|one| one == parent);
            let library = either!("Biblioteca de tareas", "Task Scheduler Library");
            Node {
                parent: is_inside.then_some(parent),
                path: path.clone(),
                name: if is_inside { name } else { library }.to_owned(),
                image: if is_inside {
                    icons::FOLDER
                } else {
                    icons::CONSOLE
                },
            }
        });
        self.fill(&nodes.collect::<Vec<_>>());
    }

    /// The same, with their names. The one that was selected still is, if it is there.
    pub fn fill(&self, nodes: &[Node]) {
        const EXPANDED: usize = 2;
        let paths = nodes.iter().map(|one| &one.path);
        if self.all.borrow().iter().map(|one| &one.1).eq(paths) {
            return;
        }
        let chosen = self.chosen();
        // It notifies in the middle, and then nobody has to have them.
        self.all.take();
        self.window.quietly(|| self.window.send(DELETE, 0, ROOT));
        let mut all: Vec<(isize, String)> = Vec::new();
        for node in nodes {
            let parent = all.iter().find(|one| Some(one.1.as_str()) == node.parent);
            let parent = parent.map_or(ROOT, |one| one.0);
            let item = insert(self.window, parent, &node.name, node.image);
            all.push((item, node.path.clone()));
            self.window.send(EXPAND, EXPANDED, parent);
        }
        let item = all.iter().find(|one| one.1 == chosen).or(all.first());
        let item = item.map_or(0, |one| one.0);
        *self.all.borrow_mut() = all;
        self.window.send(SELECT, SELECTED, item);
    }
}
