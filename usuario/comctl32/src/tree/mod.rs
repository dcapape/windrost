//! `SysTreeView32`: items that expand and collapse.
//!
//! `mod.rs` keeps the items and handles the messages, and `view.rs` takes care of where each one
//! goes, of the drawing, of the mouse and of the keyboard.

mod messages;
mod view;

pub use messages::bold_of;

use crate::base::{
    Control, Given, Header as Notice, Typed, dispatch, give_text, notify_with, read_text, redraw,
    sorted, state, style_of, wants_wide,
};
use crate::draw::DEFAULT_COLOR;
use crate::list::Text;
use crate::native::*;
use alloc::vec::Vec;

pub mod style {
    pub const BUTTONS: u32 = 0x1;
    pub const LINES: u32 = 0x2;
    pub const LINES_AT_ROOT: u32 = 0x4;
    pub const EDIT_LABELS: u32 = 0x8;
    pub const NO_DRAG: u32 = 0x10;
    pub const SHOW_SELECTION: u32 = 0x20;
    pub const CHECK_BOXES: u32 = 0x100;
    pub const TRACK: u32 = 0x200;
    pub const SINGLE_EXPAND: u32 = 0x400;
    pub const FULL_ROW: u32 = 0x1000;
    pub const NO_SCROLL: u32 = 0x2000;
    pub const ODD_HEIGHT: u32 = 0x4000;
    pub const NO_HORIZONTAL: u32 = 0x8000;
}

pub mod is {
    pub const SELECTED: u32 = 0x2;
    pub const CUT: u32 = 0x4;
    pub const DROP_TARGET: u32 = 0x8;
    pub const BOLD: u32 = 0x10;
    pub const OPEN: u32 = 0x20;
    pub const OPENED_ONCE: u32 = 0x40;
    pub const OVERLAY: u32 = 0xF00;
    pub const IMAGE: u32 = 0xF000;
}

mod mask {
    pub const TEXT: u32 = 0x1;
    pub const IMAGE: u32 = 0x2;
    pub const DATA: u32 = 0x4;
    pub const STATE: u32 = 0x8;
    pub const HANDLE: u32 = 0x10;
    pub const SELECTED_IMAGE: u32 = 0x20;
    pub const CHILDREN: u32 = 0x40;
    pub const HEIGHT: u32 = 0x80;
}

/// Notifications. Where there are two, the form ending in `A` and the one ending in `W`.
mod tvn {
    pub const CHANGING: [i32; 2] = [-401, -450];
    pub const CHANGED: [i32; 2] = [-402, -451];
    pub const GET_INFO: [i32; 2] = [-403, -452];
    pub const EXPANDING: [i32; 2] = [-405, -454];
    pub const EXPANDED: [i32; 2] = [-406, -455];
    pub const BEGIN_DRAG: [i32; 2] = [-407, -456];
    pub const BEGIN_RIGHT_DRAG: [i32; 2] = [-408, -457];
    pub const DELETED: [i32; 2] = [-409, -458];
    pub const BEGIN_EDIT: [i32; 2] = [-410, -459];
    pub const END_EDIT: [i32; 2] = [-411, -460];
    pub const KEY_DOWN: i32 = -412;
    pub const SINGLE_EXPAND: i32 = -415;
    pub const ITEM_CHANGING: [i32; 2] = [-416, -417];
    pub const ITEM_CHANGED: [i32; 2] = [-418, -419];
    /// The check box of an item is about to change.
    pub const CHECK_CHANGING: i32 = -24;
}

/// Why the selection changes.
mod cause {
    pub const UNKNOWN: u32 = 0;
    pub const MOUSE: u32 = 1;
    pub const KEYBOARD: u32 = 2;
    /// The tree has selected it on its own.
    pub const INTERNAL: u32 = 0x1000;
}

mod expand {
    pub const CLOSE: u32 = 1;
    pub const OPEN: u32 = 2;
    pub const TOGGLE: u32 = 3;
    pub const RESET: u32 = 0x8000;
}

/// Image or children that the program says each time.
const ASK: i32 = -1;
/// In the children, let the tree check whether it has any.
const AUTO: i32 = -2;
/// The rows an item can take up.
const MOST_ROWS: i32 = 1000;

/// `TVITEMEX`. The last fields only exist in some calls.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Raw {
    mask: u32,
    item: u64,
    state: u32,
    state_mask: u32,
    text: u64,
    room: i32,
    image: i32,
    selected_image: i32,
    children: i32,
    data: u64,
}

/// `NMTREEVIEW`.
#[repr(C)]
#[derive(Default)]
struct Change {
    header: Notice,
    action: u32,
    old: Raw,
    new: Raw,
    at: Point,
}

/// `NMTVDISPINFO`.
#[repr(C)]
struct Info {
    header: Notice,
    item: Raw,
}

#[derive(Clone, Default)]
struct Node {
    parent: u64,
    previous: u64,
    next: u64,
    first: u64,
    last: u64,
    text: Text,
    image: i32,
    selected_image: i32,
    children: i32,
    data: u64,
    state: u32,
    /// Rows it takes up.
    height: i32,
    /// Row it is in, counting only what is expanded.
    row: Option<i32>,
    /// The size of its name, if known.
    width: Option<i32>,
}

pub struct Tree {
    nodes: Vec<Option<Node>>,
    free: Vec<usize>,
    /// The node the outermost ones hang from.
    root: Node,
    count: i32,
    /// What is expanded, from top to bottom.
    rows: Vec<u64>,
    is_stale: bool,
    caret: u64,
    drop_target: u64,
    font: u64,
    bold: u64,
    is_wide: bool,
    images: [u64; 2],
    height: i32,
    has_own_height: bool,
    indent: i32,
    scroll: Point,
    size: Point,
    back: u32,
    text_color: u32,
    line_color: u32,
    extended: u32,
    typed: Typed,
    editing: Option<(u64, u64)>,
    has_focus: bool,
    hot: u64,
    tips: u64,
    /// Mark between two items, and whether it goes after.
    insert_mark: Option<(u64, bool)>,
    /// The program has already used the key: it is not used to search.
    is_key_used: bool,
    waiting: u64,
}

/// What is passed as parent or as position instead of an item.
const ROOT: u64 = -0x10000i64 as u64;
const FIRST: u64 = -0xFFFFi64 as u64;
const LAST: u64 = -0xFFFEi64 as u64;
const SORTED: u64 = -0xFFFDi64 as u64;

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Tree>(window, message, w, l) }
}

fn tree<'a>(window: u64) -> Option<&'a mut Tree> {
    state::<Tree>(window)
}

impl Tree {
    /// The handles are multiples of 16, as if they were addresses.
    fn slot(item: u64) -> Option<usize> {
        (item != 0 && item.is_multiple_of(16)).then(|| (item / 16) as usize - 1)
    }

    fn node(&self, item: u64) -> Option<&Node> {
        self.nodes.get(Self::slot(item)?)?.as_ref()
    }

    fn node_mut(&mut self, item: u64) -> Option<&mut Node> {
        self.nodes.get_mut(Self::slot(item)?)?.as_mut()
    }

    /// The one that has the children: an item, or the root if there is none.
    fn holder(&self, item: u64) -> &Node {
        self.node(item).unwrap_or(&self.root)
    }

    fn holder_mut(&mut self, item: u64) -> &mut Node {
        match Self::slot(item) {
            Some(slot) if self.nodes.get(slot).is_some_and(Option::is_some) => {
                match &mut self.nodes[slot] {
                    Some(node) => node,
                    None => &mut self.root,
                }
            }
            _ => &mut self.root,
        }
    }

    fn state_of(&self, item: u64) -> u32 {
        let Some(node) = self.node(item) else {
            return 0;
        };
        let selected = if self.caret == item { is::SELECTED } else { 0 };
        let target = if self.drop_target == item {
            is::DROP_TARGET
        } else {
            0
        };
        node.state | selected | target
    }

    fn is_open(&self, item: u64) -> bool {
        self.node(item)
            .is_some_and(|node| node.state & is::OPEN != 0)
    }

    /// Whether `item` is inside `ancestor`, or is it.
    fn is_inside(&self, mut item: u64, ancestor: u64) -> bool {
        while item != 0 {
            if item == ancestor {
                return true;
            }
            item = self.node(item).map_or(0, |node| node.parent);
        }
        false
    }

    fn siblings(&self, parent: u64) -> Vec<u64> {
        let mut found = Vec::new();
        let mut item = self.holder(parent).first;
        while item != 0 {
            found.push(item);
            item = self.node(item).map_or(0, |node| node.next);
        }
        found
    }

    /// Puts a node among the children of its parent, after another, or first.
    fn link(&mut self, item: u64, parent: u64, after: u64) {
        let next = match after {
            0 => self.holder(parent).first,
            after => self.node(after).map_or(0, |node| node.next),
        };
        if let Some(node) = self.node_mut(item) {
            (node.parent, node.previous, node.next) = (parent, after, next);
        }
        match self.node_mut(after) {
            Some(node) => node.next = item,
            None => self.holder_mut(parent).first = item,
        }
        match self.node_mut(next) {
            Some(node) => node.previous = item,
            None => self.holder_mut(parent).last = item,
        }
        self.is_stale = true;
    }

    fn unlink(&mut self, item: u64) {
        let Some(node) = self.node(item) else {
            return;
        };
        let (parent, previous, next) = (node.parent, node.previous, node.next);
        match self.node_mut(previous) {
            Some(node) => node.next = next,
            None => self.holder_mut(parent).first = next,
        }
        match self.node_mut(next) {
            Some(node) => node.previous = previous,
            None => self.holder_mut(parent).last = previous,
        }
        self.is_stale = true;
    }
}

// Avisos.

fn is_wide(window: u64) -> bool {
    tree(window).is_none_or(|tree| tree.is_wide)
}

fn form(window: u64, codes: [i32; 2]) -> i32 {
    codes[is_wide(window) as usize]
}

/// What is told about an item in a notification.
fn described(window: u64, item: u64) -> Raw {
    let Some(tree) = tree(window) else {
        return Raw::default();
    };
    let Some(node) = tree.node(item) else {
        return Raw::default();
    };
    Raw {
        mask: mask::HANDLE | mask::STATE | mask::DATA | mask::IMAGE | mask::SELECTED_IMAGE,
        item,
        state: tree.state_of(item),
        state_mask: u32::MAX,
        image: node.image,
        selected_image: node.selected_image,
        children: node.children,
        data: node.data,
        ..Raw::default()
    }
}

fn tell(window: u64, codes: [i32; 2], action: u32, old: Raw, new: Raw, at: Point) -> u64 {
    let mut change = Change {
        header: Notice::default(),
        action,
        old,
        new,
        at,
    };
    notify_with(window, form(window, codes), &mut change)
}

/// Notifies the state change of an item. `NMTVITEMCHANGE`.
fn tell_state(window: u64, codes: [i32; 2], item: u64, new: u32, old: u32) -> u64 {
    #[repr(C)]
    struct ItemChange {
        header: Notice,
        changed: u32,
        item: u64,
        new: u32,
        old: u32,
        data: u64,
    }
    let node = tree(window).and_then(|tree| tree.node(item));
    let mut change = ItemChange {
        header: Notice::default(),
        changed: mask::STATE,
        item,
        new,
        old,
        data: node.map_or(0, |node| node.data),
    };
    notify_with(window, form(window, codes), &mut change)
}

/// Changes the state of an item, with its notifications.
fn change_state(window: u64, item: u64, value: u32, mask: u32) -> bool {
    let Some(found) = tree(window) else {
        return false;
    };
    if found.node(item).is_none() {
        return false;
    }
    let old = found.state_of(item);
    let new = old & !mask | value & mask;
    if old == new {
        return true;
    }
    if tell_state(window, tvn::ITEM_CHANGING, item, new, old) != 0 {
        return false;
    }
    let Some(found) = tree(window) else {
        return false;
    };
    if mask & is::SELECTED != 0 {
        if new & is::SELECTED != 0 {
            found.caret = item;
        } else if found.caret == item {
            found.caret = 0;
        }
    }
    if mask & is::DROP_TARGET != 0 {
        if new & is::DROP_TARGET != 0 {
            found.drop_target = item;
        } else if found.drop_target == item {
            found.drop_target = 0;
        }
    }
    if let Some(node) = found.node_mut(item) {
        if (new ^ old) & is::BOLD != 0 {
            // In bold it takes up more.
            node.width = None;
        }
        node.state = new & !(is::SELECTED | is::DROP_TARGET);
        if mask & is::OPEN != 0 {
            found.is_stale = true;
        }
    }
    redraw(window);
    tell_state(window, tvn::ITEM_CHANGED, item, new, old);
    true
}

/// What is still unknown about an item, which the program says.
#[derive(Default)]
struct Answer {
    text: Vec<u16>,
    image: i32,
    selected_image: i32,
    children: i32,
}

/// Asks for what the program has left for later.
fn contents(window: u64, item: u64, wanted: u32) -> Answer {
    /// Do not ask any more: it is valid forever.
    const KEEP: u32 = 0x1000;
    const ROOM: usize = 1024;
    let Some(node) = tree(window).and_then(|tree| tree.node(item)) else {
        return Answer::default();
    };
    let mut answer = Answer {
        text: match &node.text {
            Text::Own(text) if wanted & mask::TEXT != 0 => text.clone(),
            _ => Vec::new(),
        },
        image: node.image,
        selected_image: node.selected_image,
        children: match node.first {
            // Let the tree decide: if there are none inside, it has none.
            0 if node.children == AUTO => 0,
            0 => node.children,
            _ => 1,
        },
    };
    let mut missing = 0;
    for (is_missing, field) in [
        (matches!(node.text, Text::Ask), mask::TEXT),
        (node.image == ASK, mask::IMAGE),
        (node.selected_image == ASK, mask::SELECTED_IMAGE),
        (node.children == ASK, mask::CHILDREN),
    ] {
        if is_missing {
            missing |= field;
        }
    }
    missing &= wanted;
    if missing == 0 {
        return answer;
    }
    let mut buffer = alloc::vec![0u16; ROOM];
    let is_wide = is_wide(window);
    let mut info = Info {
        header: Notice::default(),
        item: Raw {
            mask: missing,
            text: buffer.as_mut_ptr() as u64,
            room: ROOM as i32,
            ..described(window, item)
        },
    };
    notify_with(window, form(window, tvn::GET_INFO), &mut info);
    if missing & mask::TEXT != 0 && info.item.text != u64::MAX {
        // SAFETY: the program leaves a text in what it is given or changes the pointer.
        answer.text = unsafe { read_text(info.item.text, !is_wide) };
    }
    if missing & mask::IMAGE != 0 {
        answer.image = info.item.image;
    }
    if missing & mask::SELECTED_IMAGE != 0 {
        answer.selected_image = info.item.selected_image;
    }
    if missing & mask::CHILDREN != 0 {
        answer.children = info.item.children;
    }
    if info.item.mask & KEEP != 0
        && let Some(node) = tree(window).and_then(|tree| tree.node_mut(item))
    {
        if missing & mask::TEXT != 0 {
            node.text = Text::Own(answer.text.clone());
        }
        if missing & mask::IMAGE != 0 {
            node.image = answer.image;
        }
        if missing & mask::SELECTED_IMAGE != 0 {
            node.selected_image = answer.selected_image;
        }
        if missing & mask::CHILDREN != 0 {
            node.children = answer.children;
        }
    }
    answer
}

fn text_of(window: u64, item: u64) -> Vec<u16> {
    contents(window, item, mask::TEXT).text
}

fn has_children(window: u64, item: u64) -> bool {
    contents(window, item, mask::CHILDREN).children != 0
}

// Elementos.

unsafe fn insert(window: u64, parent: u64, after: u64, raw: &Raw, is_narrow: bool) -> u64 {
    let Some(found) = tree(window) else {
        return 0;
    };
    let parent = if parent == ROOT { 0 } else { parent };
    if parent != 0 && found.node(parent).is_none() {
        return 0;
    }
    let mut node = Node {
        height: 1,
        ..Node::default()
    };
    unsafe { node.read(raw, is_narrow) };
    if style_of(window) & style::CHECK_BOXES != 0 && node.state & is::IMAGE == 0 {
        node.state |= 0x1000;
    }
    let own_text = match &node.text {
        Text::Own(text) => text.clone(),
        Text::Ask => Vec::new(),
    };
    let after = match after {
        FIRST => 0,
        SORTED => {
            let siblings = found.siblings(parent);
            let mut last = 0;
            for sibling in siblings {
                if crate::base::compare(&text_of(window, sibling), &own_text).is_gt() {
                    break;
                }
                last = sibling;
            }
            last
        }
        ROOT => 0,
        after if after != LAST && found.node(after).is_some_and(|node| node.parent == parent) => {
            after
        }
        _ => found.holder(parent).last,
    };
    let Some(found) = tree(window) else {
        return 0;
    };
    let slot = match found.free.pop() {
        Some(slot) => {
            found.nodes[slot] = Some(node);
            slot
        }
        None => {
            found.nodes.push(Some(node));
            found.nodes.len() - 1
        }
    };
    let item = (slot as u64 + 1) * 16;
    found.link(item, parent, after);
    found.count += 1;
    if parent != 0
        && let Some(node) = found.node_mut(parent)
        && node.children != ASK
    {
        node.children = 1;
    }
    redraw(window);
    if raw.mask & mask::STATE != 0 && raw.state & raw.state_mask & is::SELECTED != 0 {
        select(window, item, cause::UNKNOWN);
    }
    item
}

impl Node {
    unsafe fn read(&mut self, raw: &Raw, is_narrow: bool) {
        if raw.mask & mask::TEXT != 0 {
            self.text = unsafe { Text::read(raw.text, is_narrow) };
            self.width = None;
        }
        if raw.mask & mask::IMAGE != 0 {
            self.image = raw.image;
        }
        if raw.mask & mask::SELECTED_IMAGE != 0 {
            self.selected_image = raw.selected_image;
        }
        if raw.mask & mask::CHILDREN != 0 {
            self.children = raw.children;
        }
        if raw.mask & mask::DATA != 0 {
            self.data = raw.data;
        }
        if raw.mask & mask::STATE != 0 {
            let kept = raw.state_mask & !(is::SELECTED | is::DROP_TARGET);
            self.state = self.state & !kept | raw.state & kept;
        }
        if raw.mask & mask::HEIGHT != 0 {
            // SAFETY: with this option the structure has one more field after it.
            let height = unsafe { *(&raw const *raw).add(1).cast::<i32>() };
            self.height = height.clamp(1, MOST_ROWS);
        }
    }
}

/// Removes an item and what it has inside, the children first.
fn remove(window: u64, item: u64) {
    loop {
        let Some(child) = tree(window)
            .and_then(|tree| tree.node(item))
            .map(|n| n.first)
        else {
            return;
        };
        if child == 0 {
            break;
        }
        remove(window, child);
    }
    let old = Raw {
        mask: mask::HANDLE | mask::DATA,
        state: 0,
        ..described(window, item)
    };
    tell(
        window,
        tvn::DELETED,
        cause::UNKNOWN,
        old,
        Raw::default(),
        Point::default(),
    );
    let Some(found) = tree(window) else {
        return;
    };
    let Some(slot) = Tree::slot(item).filter(|_| found.node(item).is_some()) else {
        return;
    };
    let parent = found.node(item).map_or(0, |node| node.parent);
    found.unlink(item);
    found.nodes[slot] = None;
    found.free.push(slot);
    found.count -= 1;
    if found.holder(parent).first == 0
        && let Some(node) = found.node_mut(parent)
        && node.children != ASK
    {
        node.children = 0;
        node.state &= !is::OPEN;
    }
    if found.drop_target == item {
        found.drop_target = 0;
    }
    if found.hot == item {
        found.hot = 0;
    }
}

fn delete(window: u64, item: u64) -> bool {
    end_edit(window, false);
    let Some(found) = tree(window) else {
        return false;
    };
    let caret = found.caret;
    let everything = item == ROOT || item == 0;
    if !everything && found.node(item).is_none() {
        return false;
    }
    let loses_caret = caret != 0 && (everything || found.is_inside(caret, item));
    let heir = match (everything, found.node(item)) {
        (false, Some(node)) => [node.next, node.previous, node.parent]
            .into_iter()
            .find(|&other| other != 0)
            .unwrap_or(0),
        _ => 0,
    };
    let caret_state = found.state_of(caret);
    if everything {
        for item in found.siblings(0) {
            remove(window, item);
        }
    } else {
        remove(window, item);
    }
    if loses_caret {
        let without = caret_state & !is::SELECTED;
        tell_state(window, tvn::ITEM_CHANGING, caret, without, caret_state);
        if let Some(found) = tree(window) {
            found.caret = 0;
        }
        tell_state(window, tvn::ITEM_CHANGED, caret, without, caret_state);
        if heir != 0 {
            select(window, heir, cause::UNKNOWN);
        }
    }
    redraw(window);
    true
}

unsafe fn get_item(window: u64, raw: &mut Raw, is_narrow: bool) -> bool {
    let Some(found) = tree(window) else {
        return false;
    };
    let item = raw.item;
    if found.node(item).is_none() {
        return false;
    }
    raw.state = found.state_of(item);
    let wanted = raw.mask;
    let answer = contents(window, item, wanted);
    let Some(node) = tree(window).and_then(|tree| tree.node(item)) else {
        return false;
    };
    if wanted & mask::DATA != 0 {
        raw.data = node.data;
    }
    if wanted & mask::TEXT != 0 {
        unsafe { give_text(&answer.text, raw.text, raw.room, is_narrow) };
    }
    if wanted & mask::IMAGE != 0 {
        raw.image = answer.image;
    }
    if wanted & mask::SELECTED_IMAGE != 0 {
        raw.selected_image = answer.selected_image;
    }
    if wanted & mask::CHILDREN != 0 {
        raw.children = answer.children;
    }
    if wanted & mask::HEIGHT != 0 {
        // SAFETY: with this option the structure has one more field after it.
        unsafe { *(&raw mut *raw).add(1).cast::<i32>() = node.height };
    }
    true
}

unsafe fn set_item(window: u64, raw: &Raw, is_narrow: bool) -> bool {
    let Some(node) = tree(window).and_then(|tree| tree.node_mut(raw.item)) else {
        return false;
    };
    let plain = Raw {
        mask: raw.mask & !(mask::STATE | mask::HEIGHT),
        ..*raw
    };
    unsafe { node.read(&plain, is_narrow) };
    if raw.mask & mask::HEIGHT != 0 {
        // SAFETY: with this option the structure has one more field after it.
        node.height = unsafe { *(&raw const *raw).add(1).cast::<i32>() }.clamp(1, MOST_ROWS);
        if let Some(found) = tree(window) {
            found.is_stale = true;
        }
    }
    if raw.mask & mask::STATE != 0 {
        let kept = raw.state_mask & !is::SELECTED;
        change_state(window, raw.item, raw.state, kept);
    }
    redraw(window);
    true
}

/// Expands or collapses. `by_user` always notifies; messages, only the first time it is expanded.
fn open(window: u64, item: u64, how: u32, by_user: bool) -> bool {
    let Some(found) = tree(window) else {
        return false;
    };
    if found.node(item).is_none() {
        return false;
    }
    let is_open = found.is_open(item);
    let wants_open = match how & 3 {
        expand::CLOSE => false,
        expand::OPEN => true,
        expand::TOGGLE => !is_open,
        _ => return false,
    };
    if wants_open == is_open {
        return false;
    }
    if wants_open && !has_children(window, item) {
        return false;
    }
    let was_opened = tree(window).is_some_and(|t| t.state_of(item) & is::OPENED_ONCE != 0);
    let tells = by_user || !was_opened;
    let action = if wants_open {
        expand::OPEN
    } else {
        expand::CLOSE
    };
    let nothing = Raw::default();
    if tells {
        let new = described(window, item);
        if tell(
            window,
            tvn::EXPANDING,
            action,
            nothing,
            new,
            Point::default(),
        ) != 0
        {
            return false;
        }
    }
    let Some(found) = tree(window) else {
        return false;
    };
    let Some(node) = found.node_mut(item) else {
        return false;
    };
    // The program may not have put anything inside.
    if wants_open && node.first == 0 {
        return false;
    }
    match wants_open {
        true => node.state |= is::OPEN,
        false => node.state &= !is::OPEN,
    }
    found.is_stale = true;
    let caret = found.caret;
    let hides_caret = !wants_open && caret != item && found.is_inside(caret, item);
    if hides_caret && by_user {
        select(window, item, cause::UNKNOWN);
    } else if hides_caret {
        change_state(window, caret, 0, is::SELECTED);
        change_state(window, item, is::SELECTED, is::SELECTED);
    }
    if !wants_open && how & expand::RESET != 0 {
        let children = tree(window).map(|tree| tree.siblings(item));
        for child in children.unwrap_or_default() {
            remove(window, child);
        }
        if let Some(node) = tree(window).and_then(|tree| tree.node_mut(item)) {
            node.state &= !is::OPENED_ONCE;
        }
    }
    redraw(window);
    if tells {
        let new = described(window, item);
        tell(
            window,
            tvn::EXPANDED,
            action,
            nothing,
            new,
            Point::default(),
        );
    }
    if wants_open && let Some(node) = tree(window).and_then(|tree| tree.node_mut(item)) {
        node.state |= is::OPENED_ONCE;
    }
    true
}

/// Selects an item, or none, and leaves it in view.
fn select(window: u64, item: u64, cause: u32) -> bool {
    let Some(found) = tree(window) else {
        return false;
    };
    let old = found.caret;
    if item != 0 && found.node(item).is_none() {
        return false;
    }
    if old == item {
        return true;
    }
    let (from, to) = (described(window, old), described(window, item));
    if tell(window, tvn::CHANGING, cause, from, to, Point::default()) != 0 {
        return false;
    }
    if old != 0 {
        change_state(window, old, 0, is::SELECTED);
    }
    if item != 0 {
        change_state(window, item, is::SELECTED, is::SELECTED);
        view::show(window, item);
    }
    let (from, to) = (described(window, old), described(window, item));
    tell(window, tvn::CHANGED, cause, from, to, Point::default());
    true
}

/// Moves the check box of an item to the next image.
fn toggle_check(window: u64, item: u64) {
    let Some(found) = tree(window) else {
        return;
    };
    let count = match found.images[1] {
        0 => 2,
        // The first one is not used.
        images => crate::images::ImageList_GetImageCount(images) as u32 - 1,
    };
    let now = found.state_of(item) >> 12 & 0xF;
    let next = now % count.max(1) + 1;
    #[repr(C)]
    struct Check {
        header: Notice,
        item: u64,
        old: u32,
        new: u32,
    }
    let mut check = Check {
        header: Notice::default(),
        item,
        old: now,
        new: next,
    };
    if notify_with(window, tvn::CHECK_CHANGING, &mut check) == 0 {
        change_state(window, item, next << 12, is::IMAGE);
    }
}

type Order = unsafe extern "system" fn(u64, u64, u64) -> i32;

/// Sorts the children of an item, by name or as the program says.
fn sort(window: u64, parent: u64, order: Option<(Order, u64)>) -> bool {
    let Some(found) = tree(window) else {
        return false;
    };
    let parent = if parent == ROOT { 0 } else { parent };
    if parent != 0 && found.node(parent).is_none() {
        return false;
    }
    let mut children = found.siblings(parent);
    match order {
        Some((order, data)) => {
            let data_of = |item: u64| {
                let node = tree(window).and_then(|tree| tree.node(item));
                node.map_or(0, |node| node.data)
            };
            let compare = |one: usize, two: usize| {
                let (one, two) = (data_of(children[one]), data_of(children[two]));
                // SAFETY: it is the function the program gives for this.
                unsafe { order(one, two, data) }
            };
            let places = sorted(children.len(), compare);
            children = places.into_iter().map(|at| children[at]).collect();
        }
        None => {
            let mut named: Vec<(Vec<u16>, u64)> = children
                .iter()
                .map(|&item| (text_of(window, item), item))
                .collect();
            named.sort_by(|one, two| crate::base::compare(&one.0, &two.0));
            children = named.into_iter().map(|(_, item)| item).collect();
        }
    }
    let Some(found) = tree(window) else {
        return false;
    };
    let holder = found.holder_mut(parent);
    (holder.first, holder.last) = (0, 0);
    let mut last = 0;
    for item in children {
        if let Some(node) = found.node_mut(item) {
            (node.previous, node.next) = (0, 0);
        }
        found.link(item, parent, last);
        last = item;
    }
    redraw(window);
    true
}

// Cambiar nombres.

fn edit(window: u64, item: u64, text: Option<Vec<u16>>) -> u64 {
    if style_of(window) & style::EDIT_LABELS == 0 {
        return 0;
    }
    end_edit(window, false);
    if tree(window).is_none_or(|tree| tree.node(item).is_none()) {
        return 0;
    }
    view::show(window, item);
    let own = text_of(window, item);
    let Some(place) = view::label(window, item) else {
        return 0;
    };
    let Some(found) = tree(window) else {
        return 0;
    };
    let font = found.font;
    found.editing = Some((item, 0));
    let finish = (
        finish_edit as crate::label::Finish,
        crate::label::FocusBack::Before,
    );
    let edit = crate::label::begin(window, place, text.as_ref().unwrap_or(&own), font, finish);
    let Some(found) = tree(window) else {
        return 0;
    };
    found.editing = (edit != 0).then_some((item, edit));
    if edit == 0 {
        return 0;
    }
    let given = Given::new(&own, !is_wide(window));
    let mut info = Info {
        header: Notice::default(),
        item: Raw {
            mask: mask::TEXT | mask::HANDLE | mask::STATE | mask::DATA,
            text: given.address(),
            room: own.len() as i32 + 1,
            ..described(window, item)
        },
    };
    let is_refused = notify_with(window, form(window, tvn::BEGIN_EDIT), &mut info) != 0;
    // The program may have ended it already.
    let is_same = |tree: &&mut Tree| tree.editing.is_some_and(|(_, now)| now == edit);
    let Some(found) = tree(window).filter(is_same) else {
        return 0;
    };
    if is_refused {
        found.editing = None;
        crate::label::discard(edit);
        return 0;
    }
    crate::label::show(edit);
    edit
}

fn end_edit(window: u64, cancel: bool) {
    if let Some((_, edit)) = tree(window).and_then(|tree| tree.editing)
        && edit != 0
    {
        crate::label::end(edit, !cancel);
    }
}

fn finish_edit(window: u64, text: Option<Vec<u16>>) {
    let Some((item, _)) = tree(window).and_then(|tree| tree.editing.take()) else {
        return;
    };
    let is_wide = is_wide(window);
    let given = text.as_ref().map(|text| Given::new(text, !is_wide));
    let mut info = Info {
        header: Notice::default(),
        item: Raw {
            mask: mask::HANDLE
                | mask::STATE
                | mask::DATA
                | if text.is_some() { mask::TEXT } else { 0 },
            text: given.as_ref().map_or(0, Given::address),
            room: text.as_ref().map_or(0, |text| text.len() as i32 + 1),
            ..described(window, item)
        },
    };
    let is_accepted = notify_with(window, form(window, tvn::END_EDIT), &mut info) != 0;
    if let (Some(text), true) = (text, is_accepted)
        && let Some(node) = tree(window).and_then(|tree| tree.node_mut(item))
        && matches!(node.text, Text::Own(_))
    {
        node.text = Text::Own(text);
        node.width = None;
    }
    redraw(window);
}

impl Control for Tree {
    fn new(window: u64, creation: &Creation) -> Self {
        Self {
            nodes: Vec::new(),
            free: Vec::new(),
            root: Node {
                state: is::OPEN,
                ..Node::default()
            },
            count: 0,
            rows: Vec::new(),
            is_stale: true,
            caret: 0,
            drop_target: 0,
            font: 0,
            bold: 0,
            is_wide: wants_wide(window, creation.parent),
            images: [0; 2],
            height: view::normal_height(0, 0),
            has_own_height: false,
            indent: 19,
            scroll: Point::default(),
            size: Point::default(),
            back: DEFAULT_COLOR,
            text_color: DEFAULT_COLOR,
            line_color: DEFAULT_COLOR,
            extended: 0,
            typed: Typed::default(),
            editing: None,
            has_focus: false,
            hot: 0,
            tips: 0,
            insert_mark: None,
            is_key_used: false,
            waiting: 0,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        // SAFETY: the pointers of each message are those its documentation says.
        unsafe { messages::handle(window, message, w, l) }
    }
}
