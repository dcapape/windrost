//! The page: who owns the object, and what each user or group can do with it.

use crate::form::{self, *};
use crate::native::*;
use crate::object::Shown;
use crate::rules::{self, Object};
use comun::access::{ALLOW, DENY, EVERYONE, ONLY_INHERITED};
use ordenes::accounts::name_of;
use ordenes::descriptor::{Descriptor, Entry};
use ordenes::registry::wide;
use windows::Win32::Foundation::HWND;
use windows::Win32::Security::Authorization::UI::SI_PAGE_PERM;
use windows::Win32::UI::Controls::PSPCB_MESSAGE;

const NAME: u16 = 201;
const OWNER: u16 = 202;
const GROUPS: u16 = 203;
const CHANGE: u16 = 204;
const WHOSE: u16 = 205;
/// Plus twice the row, and one more if it is the one that denies.
const RIGHT: u16 = 210;
const SPECIAL: &str = "Permisos especiales";

const LIST_BOX: u16 = 0x83;
const DISABLED: u32 = 0x0800_0000;
const LIST_ADD: u32 = 0x180;
const LIST_CLEAR: u32 = 0x184;
const LIST_CHOOSE: u32 = 0x186;
const LIST_CHOSEN: u32 = 0x188;

type Callback = unsafe extern "system" fn(usize, u32, *const Page) -> u32;

/// `PROPSHEETPAGEW`, the part that all versions have.
#[repr(C)]
struct Page {
    size: u32,
    flags: u32,
    instance: usize,
    template: *const u32,
    icon: usize,
    title: *const u16,
    procedure: Procedure,
    parameter: *mut State,
    callback: Callback,
    users: usize,
}

/// `PROPSHEETHEADERW`.
#[repr(C)]
struct Sheet {
    size: u32,
    flags: u32,
    parent: usize,
    instance: usize,
    icon: usize,
    caption: *const u16,
    count: u32,
    start: usize,
    pages: *const usize,
    callback: usize,
    pictures: [usize; 3],
}

#[link(name = "comctl32")]
unsafe extern "system" {
    fn CreatePropertySheetPageW(page: *const Page) -> usize;
    fn PropertySheetW(data: *const Sheet) -> isize;
}

/// What a page has while it exists.
struct State {
    shown: Shown,
    template: Vec<u32>,
    title: Vec<u16>,
    /// What each one is allowed and denied, one bit for each row and the last one for the special
    /// ones.
    all: Vec<(Vec<u8>, [u32; 2])>,
}

fn template(shown: &Shown) -> Vec<u32> {
    const FIELD: u32 = AUTO_HSCROLL | READ_ONLY | ws::TAB_STOP;
    /// With a border and a bar, it notifies, and only whole rows are seen.
    const LIST: u32 = ws::BORDER | ws::VSCROLL | ws::TAB_STOP | 0x100 | 1;
    const CHECK: u32 = 2 | DISABLED;
    let change = match shown.is_read_only {
        true => DISABLED,
        false => ws::TAB_STOP,
    };
    let mut items = vec![
        label("Objeto:", [8, 8, 50, 10]),
        item(EDIT, FIELD, NAME, "", [58, 8, 161, 10]),
        label("Propietario:", [8, 21, 50, 10]),
        item(STATIC, 0x4080, OWNER, "", [60, 21, 159, 10]),
        label("Usuarios y grupos:", [8, 36, 211, 10]),
        item(LIST_BOX, LIST, GROUPS, "", [8, 47, 211, 44]),
        item(BUTTON, change, CHANGE, "&Editar…", [159, 95, 60, 14]),
        item(STATIC, 0x4080, WHOSE, "", [8, 116, 130, 10]),
        label("Permitir", [142, 116, 36, 10]),
        label("Denegar", [182, 116, 37, 10]),
    ];
    let names = shown.rows.iter().map(|row| row.1).chain([SPECIAL]);
    let mut y = 128;
    for (at, name) in names.enumerate() {
        let id = RIGHT + 2 * at as u16;
        items.push(label(name, [14, y, 124, 10]));
        items.push(item(BUTTON, CHECK, id, "", [152, y, 12, 10]));
        items.push(item(BUTTON, CHECK, id + 1, "", [192, y, 12, 10]));
        y += 11;
    }
    form::page([227, (y + 6).max(200)], &items)
}

/// It lasts until the sheet releases the page.
pub fn create(shown: Shown) -> usize {
    const TEMPLATE_IN_MEMORY: u32 = 1;
    const WITH_TITLE: u32 = 8;
    const WITH_CALLBACK: u32 = 0x80;
    let state = Box::new(State {
        template: template(&shown),
        title: wide(&shown.title),
        shown,
        all: Vec::new(),
    });
    let (template, title) = (state.template.as_ptr(), state.title.as_ptr());
    let state = Box::into_raw(state);
    let page = Page {
        size: size_of::<Page>() as u32,
        flags: TEMPLATE_IN_MEMORY | WITH_TITLE | WITH_CALLBACK,
        instance: 0,
        template,
        icon: 0,
        title,
        procedure,
        parameter: state,
        callback,
        users: 0,
    };
    // SAFETY: the page is whole. If it is not created, nobody else has the state.
    unsafe {
        let made = CreatePropertySheetPageW(&page);
        if made == 0 {
            drop(Box::from_raw(state));
        }
        made
    }
}

pub fn show(owner: usize, shown: Shown) -> bool {
    let caption = wide(&format!("Permisos de {}", shown.name()));
    let pages = [create(shown)];
    if pages[0] == 0 {
        return false;
    }
    let sheet = Sheet {
        size: size_of::<Sheet>() as u32,
        flags: 0,
        parent: owner,
        instance: 0,
        icon: 0,
        caption: caption.as_ptr(),
        count: 1,
        start: 0,
        pages: pages.as_ptr(),
        callback: 0,
        pictures: [0; 3],
    };
    // SAFETY: everything lasts until it is closed, and the page becomes its own.
    unsafe { PropertySheetW(&sheet) >= 0 }
}

/// The program also wants to know when the page is created and released.
unsafe extern "system" fn callback(window: usize, message: u32, page: *const Page) -> u32 {
    const RELEASED: u32 = 1;
    // SAFETY: the sheet calls with the page that it was given, and with this message only once.
    unsafe {
        let state = (*page).parameter;
        let information = (*state).shown.information.clone();
        let (window, what) = (HWND(window as *mut _), PSPCB_MESSAGE(message));
        // Many programs do not have anything to do.
        let _ = information.PropertySheetPageCallback(window, what, SI_PAGE_PERM);
        if message == RELEASED {
            drop(Box::from_raw(state));
        }
    }
    1
}

impl State {
    /// The rows that those rights fill, and the last one if there is something else.
    fn rows_of(&self, rights: u32) -> u32 {
        let rights = self.shown.map(rights);
        let (mut marks, mut told) = (0, 0);
        for (at, (row, _)) in self.shown.rows.iter().enumerate() {
            let row = self.shown.map(*row);
            if row != 0 && rights & row == row {
                marks |= 1 << at;
                told |= row;
            }
        }
        if rights & !told != 0 {
            marks |= 1 << self.shown.rows.len();
        }
        marks
    }

    /// Each one that has a rule, in order, with everything that its rules give.
    fn summary(&self, read: &Descriptor) -> Vec<(Vec<u8>, [u32; 2])> {
        let everything = [Entry {
            kind: ALLOW,
            flags: 0,
            rights: self.shown.kind().everything(),
            who: EVERYONE.to_vec(),
        }];
        // Without a list everybody can do everything.
        let list = read.list.as_deref().unwrap_or(&everything);
        let mut all: Vec<(Vec<u8>, [u32; 2], [u32; 2])> = Vec::new();
        for rule in list.iter().filter(|rule| matches!(rule.kind, ALLOW | DENY)) {
            let at = all.iter().position(|one| one.0 == rule.who);
            let at = at.unwrap_or_else(|| {
                all.push((rule.who.clone(), [0; 2], [0; 2]));
                all.len() - 1
            });
            let side = usize::from(rule.kind == DENY);
            match rule.flags & ONLY_INHERITED {
                0 => all[at].1[side] |= rule.rights,
                // What is only for what is inside is something special.
                _ => all[at].2[side] = 1 << self.shown.rows.len(),
            }
        }
        let marks = |(who, rights, inside): (Vec<u8>, [u32; 2], [u32; 2])| {
            let side = |at: usize| self.rows_of(rights[at]) | inside[at];
            (who, [side(0), side(1)])
        };
        all.into_iter().map(marks).collect()
    }

    /// Reads them again, and keeps the one that was chosen.
    fn fill(&mut self, dialog: Window) {
        let before = self.chosen(dialog).map(|(who, _)| who.clone());
        let read = self.shown.read();
        dialog.item(NAME).set_text(&self.shown.name());
        dialog.item(OWNER).set_text(&match &read {
            Ok(read) if read.owner.is_empty() => String::new(),
            Ok(read) => name_of(&read.owner),
            Err(_) => "No tienes permiso para verlo".into(),
        });
        self.all = read.map_or(Vec::new(), |read| self.summary(&read));
        let list = dialog.item(GROUPS);
        list.send(LIST_CLEAR, 0, 0);
        for (who, _) in &self.all {
            list.send(LIST_ADD, 0, wide(&name_of(who)).as_ptr() as isize);
        }
        let mut all = self.all.iter();
        let at = all.position(|(who, _)| Some(who) == before.as_ref());
        list.send(LIST_CHOOSE, at.unwrap_or(0), 0);
        self.mark(dialog);
    }

    fn chosen(&self, dialog: Window) -> Option<&(Vec<u8>, [u32; 2])> {
        let at = dialog.item(GROUPS).send(LIST_CHOSEN, 0, 0);
        self.all.get(usize::try_from(at).ok()?)
    }

    /// Marks what the chosen one can do.
    fn mark(&self, dialog: Window) {
        let chosen = self.chosen(dialog);
        dialog.item(WHOSE).set_text(&match chosen {
            Some((who, _)) => format!("Permisos de {}", name_of(who)),
            None => "Permisos".into(),
        });
        let marks = chosen.map_or([0; 2], |(_, marks)| *marks);
        for row in 0..=self.shown.rows.len() {
            for (side, marks) in marks.iter().enumerate() {
                let id = RIGHT + (2 * row + side) as u16;
                set_checked(dialog, id, marks >> row & 1 != 0);
            }
        }
    }
}

unsafe extern "system" fn procedure(dialog: usize, message: u32, w: usize, l: isize) -> isize {
    const NC_DESTROY: u32 = 0x82;
    const USER_DATA: i32 = 16;
    const CHANGED: usize = 1;
    let window = Window(dialog);
    // SAFETY: the state lasts more than the window, and is used by the thread of the sheet.
    unsafe {
        if message == wm::INIT_DIALOG {
            let state = (*(l as *const Page)).parameter;
            SetWindowLongPtrW(dialog, USER_DATA, state as isize);
            (*state).fill(window);
            return 1;
        }
        let state = GetWindowLongPtrW(dialog, USER_DATA) as *mut State;
        if state.is_null() {
            return 0;
        }
        match message {
            wm::COMMAND if w == CHANGE as usize => {
                // Its window goes on receiving messages meanwhile, so nothing of the state is held to be
                // changed.
                if rules::open(window, &(*state).shown) {
                    (*state).fill(window);
                }
                1
            }
            wm::COMMAND if w == CHANGED << 16 | GROUPS as usize => {
                (*state).mark(window);
                1
            }
            NC_DESTROY => {
                SetWindowLongPtrW(dialog, USER_DATA, 0);
                0
            }
            _ => 0,
        }
    }
}
