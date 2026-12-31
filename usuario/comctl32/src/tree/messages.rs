//! Messages of the tree.

use super::view::{self, arrange};
use super::*;
use crate::base::{is_pressed, nm, notify, parent_of, shared};
use crate::draw::{NO_COLOR, theme};
use crate::images::size_of_images;

mod tvm {
    pub const INSERT_A: u32 = 0x1100;
    pub const DELETE: u32 = 0x1101;
    pub const EXPAND: u32 = 0x1102;
    pub const RECT: u32 = 0x1104;
    pub const COUNT: u32 = 0x1105;
    pub const INDENT: u32 = 0x1106;
    pub const SET_INDENT: u32 = 0x1107;
    pub const IMAGES: u32 = 0x1108;
    pub const SET_IMAGES: u32 = 0x1109;
    pub const NEXT: u32 = 0x110A;
    pub const SELECT: u32 = 0x110B;
    pub const ITEM_A: u32 = 0x110C;
    pub const SET_ITEM_A: u32 = 0x110D;
    pub const EDIT_A: u32 = 0x110E;
    pub const EDIT_CONTROL: u32 = 0x110F;
    pub const SHOWN: u32 = 0x1110;
    pub const HIT_TEST: u32 = 0x1111;
    pub const DRAG_IMAGE: u32 = 0x1112;
    pub const SORT: u32 = 0x1113;
    pub const SHOW: u32 = 0x1114;
    pub const SORT_WITH: u32 = 0x1115;
    pub const END_EDIT: u32 = 0x1116;
    pub const SET_TIPS: u32 = 0x1118;
    pub const TIPS: u32 = 0x1119;
    pub const SET_MARK: u32 = 0x111A;
    pub const SET_HEIGHT: u32 = 0x111B;
    pub const HEIGHT: u32 = 0x111C;
    pub const SET_BACK_COLOR: u32 = 0x111D;
    pub const SET_TEXT_COLOR: u32 = 0x111E;
    pub const BACK_COLOR: u32 = 0x111F;
    pub const TEXT_COLOR: u32 = 0x1120;
    pub const STATE: u32 = 0x1127;
    pub const SET_LINE_COLOR: u32 = 0x1128;
    pub const LINE_COLOR: u32 = 0x1129;
    pub const ID_TO_ITEM: u32 = 0x112A;
    pub const ITEM_TO_ID: u32 = 0x112B;
    pub const SET_EXTENDED: u32 = 0x112C;
    pub const EXTENDED: u32 = 0x112D;
    pub const INSERT_W: u32 = 0x1132;
    pub const ITEM_W: u32 = 0x113E;
    pub const SET_ITEM_W: u32 = 0x113F;
    pub const EDIT_W: u32 = 0x1141;
    pub const SELECTED_COUNT: u32 = 0x1146;
}

/// Which item is requested starting from another.
mod which {
    pub const FIRST: u32 = 0;
    pub const NEXT: u32 = 1;
    pub const PREVIOUS: u32 = 2;
    pub const PARENT: u32 = 3;
    pub const CHILD: u32 = 4;
    pub const FIRST_SHOWN: u32 = 5;
    pub const NEXT_SHOWN: u32 = 6;
    pub const PREVIOUS_SHOWN: u32 = 7;
    pub const DROP_TARGET: u32 = 8;
    pub const CARET: u32 = 9;
    pub const LAST_OPEN: u32 = 10;
}

/// `TVHITTESTINFO`.
#[repr(C)]
struct HitTest {
    at: Point,
    flags: u32,
    item: u64,
}

fn related(window: u64, which: u32, item: u64) -> u64 {
    let Some(found) = tree(window) else {
        return 0;
    };
    let item = if item == ROOT { 0 } else { item };
    let node = found.node(item);
    match which {
        which::FIRST => found.root.first,
        which::NEXT => node.map_or(0, |node| node.next),
        which::PREVIOUS => node.map_or(0, |node| node.previous),
        which::PARENT => node.map_or(0, |node| node.parent),
        which::CHILD => found.holder(item).first,
        which::FIRST_SHOWN => view::first_shown(window),
        which::NEXT_SHOWN => view::neighbour(window, item, 1),
        which::PREVIOUS_SHOWN => view::neighbour(window, item, -1),
        which::DROP_TARGET => found.drop_target,
        which::CARET => found.caret,
        which::LAST_OPEN => view::last_open(window),
        _ => 0,
    }
}

/// The same font in bold, for the items that ask for it.
pub fn bold_of(font: u64) -> u64 {
    const BOLD: i32 = 700;
    let mut description = LogFont {
        height: 0,
        width: 0,
        escapement: 0,
        orientation: 0,
        weight: 0,
        italic: 0,
        underline: 0,
        strike_out: 0,
        charset: 0,
        precision: [0; 4],
        name: [0; 32],
    };
    let size = size_of::<LogFont>() as i32;
    // SAFETY: the whole description fits.
    unsafe {
        GetObjectW(
            crate::draw::font_or_default(font),
            size,
            (&raw mut description).cast(),
        );
        description.weight = BOLD;
        CreateFontIndirectW(&description)
    }
}

/// Height of the rows, if the program has not said another.
fn update_height(found: &mut Tree) {
    if !found.has_own_height {
        let image = size_of_images(found.images[0]).map_or(0, |size| size.1);
        found.height = view::normal_height(found.font, image);
    }
}

pub unsafe fn handle(window: u64, message: u32, w: u64, l: u64) -> u64 {
    let Some(found) = tree(window) else {
        return 0;
    };
    unsafe {
        match message {
            wm::CREATE => {
                found.bold = bold_of(0);
                0
            }
            wm::DESTROY => {
                for item in found.siblings(0) {
                    remove(window, item);
                }
                if let Some(found) = tree(window) {
                    DeleteObject(found.bold);
                }
                0
            }
            wm::NOTIFY_FORMAT => {
                const NARROW: u64 = 1;
                const WIDE: u64 = 2;
                const AGAIN: u64 = 4;
                if l == AGAIN {
                    found.is_wide = wants_wide(window, parent_of(window));
                }
                if found.is_wide { WIDE } else { NARROW }
            }
            wm::SET_UNICODE => {
                let old = found.is_wide;
                found.is_wide = w != 0;
                old as u64
            }
            wm::GET_UNICODE => found.is_wide as u64,
            wm::COMMAND => crate::label::forward(window, found.editing, w, l),
            wm::SIZE | wm::STYLE_CHANGED => {
                arrange(window);
                redraw(window);
                0
            }
            wm::SET_FONT => {
                found.font = w;
                DeleteObject(found.bold);
                found.bold = bold_of(w);
                update_height(found);
                for node in found.nodes.iter_mut().flatten() {
                    node.width = None;
                }
                arrange(window);
                redraw(window);
                0
            }
            wm::GET_FONT => found.font,
            wm::SET_FOCUS | wm::KILL_FOCUS => {
                found.has_focus = message == wm::SET_FOCUS;
                redraw(window);
                // When the keyboard arrives there is always one selected, unless another is being
                // dragged.
                const LEFT_BUTTON: i32 = 1;
                if let Some(found) = tree(window)
                    && found.has_focus
                    && found.caret == 0
                    && found.root.first != 0
                    && !is_pressed(LEFT_BUTTON)
                {
                    select(window, found.root.first, cause::INTERNAL);
                }
                let code = match message {
                    wm::SET_FOCUS => nm::FOCUS,
                    _ => nm::NO_FOCUS,
                };
                notify(window, code);
                0
            }
            wm::ENABLE => {
                redraw(window);
                0
            }
            wm::GET_DIALOG_CODE => {
                const ARROWS: u64 = 1;
                const CHARACTERS: u64 = 0x80;
                ARROWS | CHARACTERS
            }
            wm::KEY_DOWN => {
                view::key_down(window, w);
                0
            }
            wm::CHAR => {
                view::typed(window, w as u16);
                0
            }
            wm::LEFT_DOWN => {
                view::left_down(window, l);
                0
            }
            wm::LEFT_DOUBLE => {
                view::double_click(window, l);
                0
            }
            wm::RIGHT_DOWN => {
                view::right_down(window, l);
                0
            }
            wm::RIGHT_UP => 0,
            wm::MOUSE_MOVE => {
                view::mouse_move(window, l);
                0
            }
            wm::MOUSE_LEAVE => {
                if core::mem::take(&mut found.hot) != 0 {
                    redraw(window);
                }
                0
            }
            wm::TIMER => {
                view::timer(window, w);
                0
            }
            wm::CONTEXT_MENU if l as u32 == u32::MAX => {
                let at = view::menu_place(window);
                DefWindowProcW(window, message, w, pack(at.x, at.y))
            }
            wm::VERTICAL_SCROLL | wm::HORIZONTAL_SCROLL => {
                view::scroll(window, w, message == wm::VERTICAL_SCROLL);
                0
            }
            wm::WHEEL => {
                view::wheel(window, w);
                0
            }
            wm::ERASE_BACKGROUND => 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                arrange(window);
                let font = tree(window).map_or(0, |tree| tree.font);
                crate::draw::paint(window, w, font, |context, area, update| {
                    view::draw(window, context, area, update)
                });
                0
            }

            tvm::INSERT_A | tvm::INSERT_W => {
                // `TVINSERTSTRUCT`.
                #[repr(C)]
                struct Insert {
                    parent: u64,
                    after: u64,
                    item: Raw,
                }
                let new = l as *const Insert;
                let is_narrow = message == tvm::INSERT_A;
                let item = insert(window, (*new).parent, (*new).after, &(*new).item, is_narrow);
                arrange(window);
                item
            }
            tvm::DELETE => {
                let done = delete(window, l);
                arrange(window);
                done as u64
            }
            tvm::EXPAND => {
                let done = open(window, l, w as u32, false);
                arrange(window);
                done as u64
            }
            tvm::RECT => {
                let target = l as *mut Rect;
                let item = target.cast::<u64>().read_unaligned();
                arrange(window);
                match view::area(window, item, w != 0) {
                    Some(area) => {
                        *target = area;
                        1
                    }
                    None => 0,
                }
            }
            tvm::COUNT => found.count as u64,
            tvm::INDENT => found.indent as u64,
            tvm::SET_INDENT => {
                found.indent = (w as i32).max(5);
                arrange(window);
                redraw(window);
                0
            }
            tvm::IMAGES => found.images[(w == 2) as usize],
            tvm::SET_IMAGES => {
                let old = core::mem::replace(&mut found.images[(w == 2) as usize], l);
                update_height(found);
                arrange(window);
                redraw(window);
                old
            }
            tvm::NEXT => related(window, w as u32, l),
            tvm::SELECT => {
                let item = if l == ROOT { 0 } else { l };
                match w as u32 & 0xF {
                    which::CARET => select(window, item, cause::UNKNOWN) as u64,
                    which::DROP_TARGET => view::point_out(window, item) as u64,
                    which::FIRST_SHOWN => {
                        view::show_first(window, item);
                        1
                    }
                    _ => 0,
                }
            }
            tvm::ITEM_A | tvm::ITEM_W => {
                get_item(window, &mut *(l as *mut Raw), message == tvm::ITEM_A) as u64
            }
            tvm::SET_ITEM_A | tvm::SET_ITEM_W => {
                set_item(window, &*(l as *const Raw), message == tvm::SET_ITEM_A) as u64
            }
            // As in Windows, without removing what was not requested.
            tvm::STATE => found.state_of(w) as u64,
            tvm::EDIT_A | tvm::EDIT_W => {
                let text = match w {
                    0 => None,
                    text => Some(read_text(text, message == tvm::EDIT_A)),
                };
                edit(window, l, text)
            }
            tvm::EDIT_CONTROL => found.editing.map_or(0, |(_, edit)| edit),
            tvm::END_EDIT => {
                end_edit(window, w != 0);
                1
            }
            tvm::SHOWN => view::shown_count(window) as u64,
            tvm::HIT_TEST => {
                let test = &mut *(l as *mut HitTest);
                (test.item, test.flags) = view::hit_test(window, test.at.x, test.at.y);
                test.item
            }
            tvm::SORT => sort(window, l, None) as u64,
            tvm::SORT_WITH => {
                let [parent, order, data] = *(l as *const [u64; 3]);
                if order == 0 {
                    return 0;
                }
                let order: Order = core::mem::transmute(order as usize);
                sort(window, parent, Some((order, data))) as u64
            }
            tvm::SHOW => view::show(window, l) as u64,
            tvm::DRAG_IMAGE => {
                let image = contents(window, l, mask::IMAGE).image;
                let Some(found) = tree(window) else {
                    return 0;
                };
                let images = found.images[0];
                let icon = crate::images::ImageList_GetIcon(images, image, 0);
                if icon == 0 {
                    return 0;
                }
                let (width, height) = size_of_images(images).unwrap_or((1, 1));
                let new = crate::images::ImageList_Create(width, height, 0x21, 1, 1);
                crate::images::ImageList_AddIcon(new, icon);
                DestroyIcon(icon);
                new
            }
            tvm::TIPS => found.tips,
            tvm::SET_TIPS => core::mem::replace(&mut found.tips, w),
            tvm::SET_MARK => {
                found.insert_mark = (l != 0).then_some((l, w != 0));
                redraw(window);
                1
            }
            tvm::HEIGHT => found.height as u64,
            tvm::SET_HEIGHT => {
                let old = found.height;
                found.has_own_height = w as i32 > 0;
                if w as i32 > 0 {
                    let is_odd = style_of(window) & style::ODD_HEIGHT != 0;
                    found.height = w as i32 & if is_odd { !0 } else { !1 };
                    found.height = found.height.max(1);
                } else {
                    update_height(found);
                }
                arrange(window);
                redraw(window);
                old as u64
            }
            tvm::SET_BACK_COLOR | tvm::SET_TEXT_COLOR | tvm::SET_LINE_COLOR => {
                let place = match message {
                    tvm::SET_BACK_COLOR => &mut found.back,
                    tvm::SET_TEXT_COLOR => &mut found.text_color,
                    _ => &mut found.line_color,
                };
                let new = match l as u32 {
                    NO_COLOR => DEFAULT_COLOR,
                    color => color,
                };
                let old = core::mem::replace(place, new);
                redraw(window);
                match old {
                    DEFAULT_COLOR if message != tvm::SET_LINE_COLOR => u32::MAX as i32 as u64,
                    old => old as u64,
                }
            }
            tvm::BACK_COLOR => match found.back {
                DEFAULT_COLOR => u32::MAX as i32 as u64,
                color => color as u64,
            },
            tvm::TEXT_COLOR => match found.text_color {
                DEFAULT_COLOR => theme::text() as i32 as u64,
                color => color as u64,
            },
            tvm::LINE_COLOR => found.line_color as u64,
            tvm::ID_TO_ITEM | tvm::ITEM_TO_ID => w,
            tvm::EXTENDED => found.extended as u64,
            tvm::SET_EXTENDED => {
                let mask = if w == 0 { u32::MAX } else { w as u32 };
                let old = found.extended;
                found.extended = old & !mask | l as u32 & mask;
                0
            }
            tvm::SELECTED_COUNT => (found.caret != 0) as u64,
            _ => shared(window, message, w, l),
        }
    }
}
