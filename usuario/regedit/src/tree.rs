//! The tree of keys. The ones inside are read when each one is opened.

use crate::icons;
use crate::native::*;
use ordenes::registry::{Path, READ, ROOTS, until_null, wide};

const INSERT: u32 = 0x1132;
const DELETE: u32 = 0x1101;
const EXPAND: u32 = 0x1102;
const SET_IMAGES: u32 = 0x1109;
const NEXT: u32 = 0x110A;
const SELECT: u32 = 0x110B;
const HIT_TEST: u32 = 0x1111;
const SHOW: u32 = 0x1114;
const GET_ITEM: u32 = 0x113E;
const SET_ITEM: u32 = 0x113F;
const EDIT: u32 = 0x1141;

/// `TVGN_…`.
const SIBLING: usize = 1;
const PARENT: usize = 3;
const CHILD: usize = 4;
const SELECTED: usize = 9;

const ROOT: isize = -0x10000;
const FIRST: isize = -0xFFFF;
const LAST: isize = -0xFFFE;

const HAS_TEXT: u32 = 1;
const HAS_IMAGE: u32 = 2;
const HAS_SELECTED_IMAGE: u32 = 0x20;
const HAS_CHILDREN: u32 = 0x40;
/// So as not to ask again.
const KEEP: u32 = 0x1000;
/// "Ask whether it has something inside".
const ASK: i32 = -1;

/// Avisos.
pub const ASKED: i32 = -452;
pub const EXPANDING: i32 = -454;
pub const SELECTED_OTHER: i32 = -451;
pub const START_EDIT: i32 = -459;
pub const END_EDIT: i32 = -460;

/// `TVITEMW`.
#[repr(C)]
#[derive(Default)]
pub struct Item {
    mask: u32,
    pub item: isize,
    state: u32,
    state_mask: u32,
    pub text: usize,
    size: i32,
    image: i32,
    selected_image: i32,
    children: i32,
    data: isize,
}

/// `TVINSERTSTRUCTW`.
#[repr(C)]
#[derive(Default)]
struct Insert {
    parent: isize,
    after: isize,
    item: Item,
    rest: [usize; 5],
}

/// `NMTVDISPINFOW`.
#[repr(C)]
pub struct Asked {
    notice: Notice,
    pub item: Item,
}

/// `NMTREEVIEWW`.
#[repr(C)]
pub struct Changed {
    notice: Notice,
    pub action: u32,
    pub old: Item,
    pub new: Item,
}

/// `TVHITTESTINFO`.
#[repr(C)]
#[derive(Default)]
struct HitTest {
    point: Point,
    flags: u32,
    item: isize,
}

pub fn sorted(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_cached_key(|name| name.to_lowercase());
    names
}

/// The keys inside, in the order in which they are shown. None if it cannot be looked at.
pub fn children(path: &Path) -> Vec<String> {
    let names = path.open(READ).and_then(|key| key.children());
    sorted(names.unwrap_or_default())
}

#[derive(Clone, Copy)]
pub struct Tree(pub Window);

impl Tree {
    pub fn create(parent: Window, images: usize) -> Self {
        const HAS_BUTTONS: u32 = 1;
        const LINES_AT_ROOT: u32 = 4;
        const EDIT_LABELS: u32 = 8;
        const SHOW_SELECTION: u32 = 0x20;
        let style = HAS_BUTTONS | LINES_AT_ROOT | EDIT_LABELS | SHOW_SELECTION;
        let style = style | ws::CHILD | ws::VISIBLE;
        let tree = Self(Window::create(
            "SysTreeView32",
            "",
            style,
            (0, 0),
            parent,
            0,
        ));
        tree.0.send(SET_IMAGES, 0, images as isize);
        let top = tree.insert(ROOT, LAST, "Equipo", icons::COMPUTER, icons::COMPUTER);
        for (_, name, _) in &ROOTS[..4] {
            tree.insert(top, LAST, name, icons::FOLDER, icons::OPEN_FOLDER);
        }
        tree.0.send(EXPAND, 2, top);
        tree
    }

    fn insert(self, parent: isize, after: isize, name: &str, image: i32, selected: i32) -> isize {
        let text = wide(name);
        let mut insert = Insert {
            parent,
            after,
            item: Item {
                mask: HAS_TEXT | HAS_IMAGE | HAS_SELECTED_IMAGE | HAS_CHILDREN,
                text: text.as_ptr() as usize,
                image,
                selected_image: selected,
                children: ASK,
                ..Item::default()
            },
            rest: [0; 5],
        };
        self.0.send_with(INSERT, 0, &mut insert)
    }

    fn insert_key(self, parent: isize, after: isize, name: &str) -> isize {
        self.insert(parent, after, name, icons::FOLDER, icons::OPEN_FOLDER)
    }

    fn next(self, which: usize, item: isize) -> isize {
        self.0.send(NEXT, which, item)
    }

    fn name(self, item: isize) -> String {
        let mut text = [0; 512];
        let mut data = Item {
            mask: HAS_TEXT,
            item,
            text: text.as_mut_ptr() as usize,
            size: text.len() as i32,
            ..Item::default()
        };
        self.0.send_with(GET_ITEM, 0, &mut data);
        until_null(&text)
    }

    /// Those already read from inside one, in order.
    fn known(self, item: isize) -> Vec<(isize, String)> {
        let first = self.next(CHILD, item);
        let all = std::iter::successors(Some(first), |&item| Some(self.next(SIBLING, item)));
        let all = all.take_while(|&item| item != 0);
        all.map(|item| (item, self.name(item))).collect()
    }

    /// The path of a key. None if it is "Equipo".
    pub fn path(self, item: isize) -> Option<Path> {
        let parent = self.next(PARENT, item);
        if item == 0 || parent == 0 {
            return None;
        }
        let name = self.name(item);
        match self.path(parent) {
            Some(path) => Some(path.child(&name)),
            None => Path::parse(&name),
        }
    }

    pub fn selected(self) -> isize {
        self.next(SELECTED, 0)
    }

    pub fn select(self, item: isize) {
        self.0.send(SELECT, SELECTED, item);
        self.0.send(SHOW, 0, item);
    }

    /// The one under the mouse.
    pub fn under_mouse(self) -> isize {
        let mut test = HitTest {
            point: self.0.mouse(),
            ..HitTest::default()
        };
        self.0.send_with(HIT_TEST, 0, &mut test)
    }

    /// Answers whether a key has something inside: it is only asked about the visible ones.
    pub fn answer(self, asked: &mut Asked) {
        let item = &mut asked.item;
        if item.mask & HAS_CHILDREN != 0 {
            let has_children = |path: Path| {
                let count = path.open(READ).and_then(|key| key.information());
                count.is_ok_and(|(count, _)| count > 0)
            };
            // "Equipo" always has.
            item.children = self.path(item.item).is_none_or(has_children).into();
            item.mask |= KEEP;
        }
    }

    /// Reads the keys inside one, if it has not been done already.
    pub fn fill(self, item: isize) {
        if self.next(CHILD, item) != 0 {
            return;
        }
        if let Some(path) = self.path(item) {
            let names = children(&path);
            self.0.quietly(|| {
                for name in &names {
                    self.insert_key(item, LAST, name);
                }
            });
        }
    }

    fn ask_again(self, item: isize) {
        let mut data = Item {
            mask: HAS_CHILDREN,
            item,
            children: ASK,
            ..Item::default()
        };
        self.0.send_with(SET_ITEM, 0, &mut data);
    }

    /// Updates a key and whatever has already been read from inside it.
    pub fn refresh(self, item: isize) {
        let known = self.known(item);
        let Some(path) = self.path(item) else {
            known.iter().for_each(|(root, _)| self.refresh(*root));
            return;
        };
        self.ask_again(item);
        if known.is_empty() {
            return;
        }
        let names = children(&path);
        let mut old = known.into_iter().peekable();
        let mut last = FIRST;
        for name in &names {
            // Both are in the same order: whatever is skipped is no longer there.
            while let Some((gone, _)) =
                old.next_if(|(_, known)| known.to_lowercase() < name.to_lowercase())
            {
                self.remove(gone);
            }
            last = match old.next_if(|(_, known)| known == name) {
                Some((item, _)) => {
                    self.refresh(item);
                    item
                }
                None => self.insert_key(item, last, name),
            };
        }
        old.for_each(|(gone, _)| self.remove(gone));
    }

    pub fn refresh_all(self) {
        let top = self.next(0, 0);
        self.0.quietly(|| self.refresh(top));
    }

    pub fn remove(self, item: isize) {
        self.0.send(DELETE, 0, item);
    }

    /// Selects a key, opening the ones that contain it. If it is not there, the last one there is.
    pub fn go(self, path: &Path) -> bool {
        let text = path.to_string();
        let mut item = self.next(0, 0);
        for name in text.split('\\') {
            self.fill(item);
            let same = |(_, known): &(isize, String)| known.to_lowercase() == name.to_lowercase();
            let Some((found, _)) = self.known(item).into_iter().find(same) else {
                self.select(item);
                return false;
            };
            item = found;
        }
        self.select(item);
        true
    }

    pub fn edit(self, item: isize) {
        self.0.focus();
        self.0.send(EDIT, 0, item);
    }

    /// Adds a newly created key and selects it.
    pub fn add(self, parent: isize, name: &str) -> isize {
        self.refresh(parent);
        self.fill(parent);
        let known = self.known(parent).into_iter();
        let mut found = known.filter(|(_, known)| known == name);
        let item = found.next().map_or(parent, |(item, _)| item);
        self.select(item);
        item
    }

    pub fn is_root(self, item: isize) -> bool {
        self.path(item).is_none_or(|path| path.rest.is_empty())
    }
}
