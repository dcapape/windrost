//! The page "Seguridad" of the properties of a file or a folder: who owns it, and what each user or
//! group can do. It only shows them: `permissions.exe` changes them, and it opens as an administrator
//! if they are needed.

use crate::effective_page;
use crate::execute::{Information, ShellExecuteExW};
use crate::lazy::lazy;
use crate::operation::DIRECTORY;
use crate::property_sheet::{Control, OWN, Page, page_template, set_text};
use crate::text::*;
use alloc::string::String;
use alloc::vec::Vec;
use comun::access::{
    self, ALL, ALLOW, DENY, EXECUTE, LIST_PART, MODIFY, ONLY_INHERITED, OWNER_PART, READ, Rules,
    WRITE, are_alike, map_generic, part,
};
use comun::nt::file::{READ_CONTROL, SYNCHRONIZE, WRITE_DAC};
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        how: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        size: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: u64,
        system_size: u32,
    ) -> i32;
    fn LocalFree(block: u64) -> u64;
    fn WaitForSingleObject(handle: u64, milliseconds: u32) -> u32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertSidToStringSidW(id: u64, target: *mut *mut u16) -> i32;
    fn GetFileSecurityW(
        name: *const u16,
        parts: u32,
        target: *mut u8,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetFileSecurityW(name: *const u16, parts: u32, descriptor: *const u8) -> i32;
    fn LookupAccountSidW(
        system: *const u16,
        sid: *const u8,
        name: *mut u16,
        name_size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
}

lazy! { c"user32.dll":
    fn EnableWindow(window: u64, enable: i32) -> i32;
    fn GetParent(window: u64) -> u64;
    fn KillTimer(window: u64, id: u64) -> i32;
    fn SendDlgItemMessageW(dialog: u64, id: i32, message: u32, wparam: u64, lparam: u64) -> i64;
    fn SetForegroundWindow(window: u64) -> i32;
    fn SetTimer(window: u64, id: u64, period: u32, routine: u64) -> u64;
    fn GetWindowLongPtrW(window: u64, index: i32) -> i64;
    fn SetWindowLongPtrW(window: u64, index: i32, value: i64) -> i64;
}

pub const TITLE: &str = "Seguridad";
const PROGRAM: &str = r"C:\Windows\System32\permissions.exe";

mod id {
    pub const NAME: i32 = 201;
    pub const OWNER: i32 = 202;
    pub const GROUPS: i32 = 203;
    pub const EDIT: i32 = 204;
    pub const WHOSE: i32 = 205;
    pub const NOTICE: i32 = 206;
    /// Plus twice the row, and one more if it is the one that denies.
    pub const RIGHT: i32 = 210;
}

/// The groups of rights that Windows shows. What is in none of them is "Permisos especiales".
const ROWS: [(&str, u32); 5] = [
    ("Control total", ALL),
    ("Modificar", MODIFY),
    ("Lectura y ejecución", READ | EXECUTE),
    ("Lectura", READ),
    // Unlike the others, it does not include reading the permissions.
    ("Escritura", WRITE & !READ_CONTROL),
];
const SPECIAL: &str = "Permisos especiales";

/// What somebody is allowed and denied, one bit for each row and the last one for the special ones.
#[derive(Default, Clone, Copy, PartialEq)]
struct Marks([u32; 2]);

pub struct State {
    /// Those of several things are only shown if they are the same.
    paths: Vec<Vec<u16>>,
    /// Each one that has a rule, with what is marked.
    all: Vec<(Vec<u8>, Marks)>,
    /// The program that changes them, while it is open.
    editor: u64,
}

/// Whether the drive keeps permissions.
fn has_permissions(path: &[u16]) -> bool {
    const PERSISTENT_ACLS: u32 = 8;
    let [drive, COLON, ..] = path[..] else {
        return false; // those of another computer are not known
    };
    let root = terminated(&[drive, COLON, BACKSLASH]);
    let (mut flags, none) = (0, ptr::null_mut());
    // SAFETY: the text ends in a null, and what is not wanted can be null.
    let done = unsafe {
        let name = ptr::null_mut();
        GetVolumeInformationW(root.as_ptr(), name, 0, none, none, &mut flags, 0, 0)
    };
    done != 0 && flags & PERSISTENT_ACLS != 0
}

/// Its owner and its list, as a descriptor.
pub fn descriptor(path: &[u16]) -> Option<Vec<u8>> {
    let name = terminated(path);
    let mut data = alloc::vec![0; 1024];
    loop {
        let (size, mut needed) = (data.len() as u32, 0);
        let parts = OWNER_PART | LIST_PART;
        // SAFETY: the text ends in a null and the block has that size.
        let done =
            unsafe { GetFileSecurityW(name.as_ptr(), parts, data.as_mut_ptr(), size, &mut needed) };
        match done {
            0 if needed > size => data.resize(needed as usize, 0),
            0 => return None,
            _ => return Some(data),
        }
    }
}

/// Something has been moved here: besides its own rules, it has those that its folder gives. It may
/// not be possible, and then it has those that it had.
pub fn inherit_again(path: &[u16]) {
    if let Some(data) = descriptor(path) {
        let name = terminated(path);
        // SAFETY: the text ends in a null, and the descriptor is whole. What is inherited in it does
        // not count: the system works it out.
        unsafe { SetFileSecurityW(name.as_ptr(), LIST_PART, data.as_ptr()) };
    }
}

/// The one that all of them have, or an error that says whether it is because they differ.
fn common(paths: &[Vec<u16>]) -> Result<Vec<u8>, bool> {
    let is_folder = |path: &[u16]| crate::info::attributes(path) & DIRECTORY != 0;
    let read = |path: &[u16]| descriptor(path).ok_or(false);
    let (first, rest) = paths.split_first().ok_or(false)?;
    let (found, kind) = (read(first)?, is_folder(first));
    for path in rest {
        if !are_alike(&found, &read(path)?, is_folder(path) == kind) {
            return Err(true);
        }
    }
    Ok(found)
}

/// The path of a drive needs its slash: without it, it would be the current folder.
pub fn whole(path: &[u16]) -> Vec<u16> {
    let mut path = path.to_vec();
    if let [_, COLON] = path[..] {
        path.push(BACKSLASH);
    }
    path
}

/// Its name with its domain, or the identifier itself if it has none.
pub fn name_of(sid: &[u8]) -> Vec<u16> {
    let (mut name, mut domain) = ([0; 256], [0; 256]);
    let (mut size, mut domain_size, mut kind) = (256, 256, 0);
    // SAFETY: the sizes are those of the blocks, and the identifier is whole. The second text comes
    // from the function and ends in a null.
    unsafe {
        let (whose, to) = (sid.as_ptr(), domain.as_mut_ptr());
        let own = name.as_mut_ptr();
        if LookupAccountSidW(
            ptr::null(),
            whose,
            own,
            &mut size,
            to,
            &mut domain_size,
            &mut kind,
        ) != 0
        {
            let mut whole = domain[..domain_size as usize].to_vec();
            if !whole.is_empty() {
                whole.push(BACKSLASH);
            }
            whole.extend(&name[..size as usize]);
            return whole;
        }
        let mut text = ptr::null_mut();
        if ConvertSidToStringSidW(whose as u64, &mut text) == 0 {
            return Vec::new();
        }
        let copy = units(text).to_vec();
        LocalFree(text as u64);
        copy
    }
}

/// The rows that those rights fill, and the last one if there is something else.
fn rows_of(rights: u32) -> u32 {
    // Waiting for a file is always allowed, and is not said when denying.
    let rights = map_generic(rights) & !SYNCHRONIZE;
    let (mut marks, mut told) = (0, 0);
    for (at, (_, row)) in ROWS.iter().enumerate() {
        let row = row & !SYNCHRONIZE;
        if rights & row == row {
            marks |= 1 << at;
            told |= row;
        }
    }
    if rights & !told != 0 {
        marks |= 1 << ROWS.len();
    }
    marks
}

/// Each one that has a rule, in order, with everything that its rules give.
fn summary(list: Option<&[u8]>) -> Vec<(Vec<u8>, Marks)> {
    let Some(list) = list else {
        // Without a list everybody can do everything.
        return Vec::from([(access::EVERYONE.to_vec(), Marks([rows_of(ALL), 0]))]);
    };
    /// What is allowed and denied, and whether some of it is only for what is inside.
    type Given = ([u32; 2], [bool; 2]);
    let mut all: Vec<(Vec<u8>, Given)> = Vec::new();
    for rule in Rules(access::rules_of(list).unwrap_or_default()) {
        let side = match rule.kind {
            ALLOW => 0,
            DENY => 1,
            _ => continue,
        };
        let at = all.iter().position(|(who, _)| who == rule.who);
        let at = at.unwrap_or_else(|| {
            all.push((rule.who.to_vec(), Given::default()));
            all.len() - 1
        });
        let (rights, inside) = &mut all[at].1;
        match rule.flags & ONLY_INHERITED {
            0 => rights[side] |= rule.rights,
            _ => inside[side] = true,
        }
    }
    let marks = |(rights, inside): Given| {
        let side = |at: usize| rows_of(rights[at]) | (inside[at] as u32) << ROWS.len();
        Marks([side(0), side(1)])
    };
    all.into_iter()
        .map(|(who, given)| (who, marks(given)))
        .collect()
}

/// Whether this program cannot change them.
fn needs_administrator(path: &[u16]) -> bool {
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const BACKUP: u32 = 0x0200_0000;
    let (name, how) = (terminated(path), OPEN_EXISTING);
    // SAFETY: the text ends in a null.
    unsafe {
        let opened = CreateFileW(name.as_ptr(), WRITE_DAC, SHARE_ALL, 0, how, BACKUP, 0);
        if opened != u64::MAX {
            CloseHandle(opened);
            return false;
        }
    }
    // It may only be that it cannot be waited for, which is not needed to change them.
    !descriptor(path).is_some_and(|data| effective_page::can_be_changed(&data))
}

pub fn template() -> Vec<u32> {
    const BUTTON: u16 = 0x80;
    const EDIT: u16 = 0x81;
    const STATIC: u16 = 0x82;
    const LIST_BOX: u16 = 0x83;
    const TAB_STOP: u32 = 0x1_0000;
    const DISABLED: u32 = 0x0800_0000;
    /// Read-only, and it scrolls if it does not fit: this way it can be copied.
    const FIELD: u32 = 0x800 | 0x80 | TAB_STOP;
    /// With a border and a bar, it notifies, and only whole rows are seen.
    const GROUPS: u32 = 0x80_0000 | 0x20_0000 | TAB_STOP | 0x100 | 1;
    const CHECK: u32 = 2 | DISABLED;
    const ENDS_IN_DOTS: u32 = 0x4000 | 0x80;
    const NONE: i32 = 0xFFFF;
    let label = |place, text| (STATIC, 0, place, NONE, text);
    let mut controls: Vec<Control> = Vec::from([
        label([8, 8, 50, 10], "Objeto:"),
        (EDIT, FIELD, [58, 8, 161, 10], id::NAME, ""),
        label([8, 21, 50, 10], "Propietario:"),
        (STATIC, ENDS_IN_DOTS, [60, 21, 159, 10], id::OWNER, ""),
        label([8, 36, 211, 10], "Usuarios y grupos:"),
        (LIST_BOX, GROUPS, [8, 47, 211, 44], id::GROUPS, ""),
        (STATIC, 0, [8, 97, 148, 18], id::NOTICE, ""),
        (BUTTON, TAB_STOP, [159, 95, 60, 14], id::EDIT, "&Editar…"),
        (STATIC, ENDS_IN_DOTS, [8, 116, 130, 10], id::WHOSE, ""),
        label([142, 116, 36, 10], "Permitir"),
        label([182, 116, 37, 10], "Denegar"),
    ]);
    let names = ROWS.iter().map(|row| row.0).chain([SPECIAL]);
    for (at, name) in names.enumerate() {
        let (y, id) = (128 + 11 * at as u16, id::RIGHT + 2 * at as i32);
        controls.push(label([14, y, 124, 10], name));
        controls.push((BUTTON, CHECK, [152, y, 12, 10], id, ""));
        controls.push((BUTTON, CHECK, [192, y, 12, 10], id + 1, ""));
    }
    page_template(&controls)
}

impl State {
    /// Nothing if a drive where they are does not have permissions.
    pub fn new(paths: &[Vec<u16>]) -> Option<Self> {
        let paths: Vec<_> = paths.iter().map(|path| whole(path)).collect();
        paths
            .iter()
            .all(|path| has_permissions(path))
            .then(|| Self {
                paths,
                all: Vec::new(),
                editor: 0,
            })
    }

    /// Reads them again, and keeps the one that was chosen.
    fn fill(&mut self, dialog: u64) {
        const ADD: u32 = 0x180;
        const CLEAR: u32 = 0x184;
        const CHOOSE: u32 = 0x186;
        const SHIELD: u32 = 0x160C;
        let before = self.chosen(dialog).map(|(who, _)| who.clone());
        let read = common(&self.paths);
        let owner = read.as_ref().ok();
        let owner = match (owner.and_then(|data| access::sid(part(data, 0)?)), &read) {
            (Some(owner), _) => name_of(owner),
            (_, Err(true)) => wide("(varios)"),
            _ => wide("No tienes permiso para verlo"),
        };
        set_text(dialog, id::OWNER, &owner);
        let notice = match read {
            Err(true) => "Tienen permisos distintos: Editar los iguala.",
            // Whoever removes the right to delete a file expects it not to be deleted.
            Ok(ref data) if self.is_deleted_by_folder(data) => {
                "Puedes eliminarlo aunque aquí no se permita: lo permite su carpeta."
            }
            _ => "Para cambiar los permisos, pulsa Editar.",
        };
        set_text(dialog, id::NOTICE, &wide(notice));
        self.all = match &read {
            Ok(data) => summary(part(data, 3)),
            Err(_) => Vec::new(),
        };
        let send = |control, message, wparam, lparam| {
            // SAFETY: the texts, which are what the pointers lead to, end in a null.
            unsafe { SendDlgItemMessageW(dialog, control, message, wparam, lparam) }
        };
        send(id::GROUPS, CLEAR, 0, 0);
        for (who, _) in &self.all {
            let name = terminated(&name_of(who));
            send(id::GROUPS, ADD, 0, name.as_ptr() as u64);
        }
        let at = self
            .all
            .iter()
            .position(|(who, _)| Some(who) == before.as_ref());
        send(id::GROUPS, CHOOSE, at.unwrap_or(0) as u64, 0);
        let shield = self.needs_administrator() as u64;
        send(id::EDIT, SHIELD, 0, shield);
        self.show(dialog);
    }

    fn chosen(&self, dialog: u64) -> Option<&(Vec<u8>, Marks)> {
        const CHOSEN: u32 = 0x188;
        // SAFETY: it carries no pointers.
        let at = unsafe { SendDlgItemMessageW(dialog, id::GROUPS, CHOSEN, 0, 0) };
        self.all.get(usize::try_from(at).ok()?)
    }

    /// Marks what the chosen one can do.
    fn show(&self, dialog: u64) {
        const SET_CHECK: u32 = 0xF1;
        let chosen = self.chosen(dialog);
        let whose = match chosen {
            Some((who, _)) => [wide("Permisos de "), name_of(who)].concat(),
            None => wide("Permisos"),
        };
        set_text(dialog, id::WHOSE, &whose);
        let marks = chosen.map_or(Marks::default(), |(_, marks)| *marks).0;
        for row in 0..=ROWS.len() {
            for (side, marks) in marks.iter().enumerate() {
                let control = id::RIGHT + 2 * row as i32 + side as i32;
                let is_marked = (marks >> row & 1) as u64;
                // SAFETY: it carries no pointers.
                unsafe { SendDlgItemMessageW(dialog, control, SET_CHECK, is_marked, 0) };
            }
        }
    }

    fn is_deleted_by_folder(&self, descriptor: &[u8]) -> bool {
        let paths = &self.paths[..];
        matches!(paths, [one] if effective_page::is_deleted_by_folder(one, descriptor))
    }

    fn needs_administrator(&self) -> bool {
        self.paths.iter().any(|path| needs_administrator(path))
    }

    /// Opens the program that changes them. Meanwhile, this window waits.
    fn edit(&mut self, dialog: u64) {
        const KEEP_PROCESS: u32 = 0x40;
        const NORMAL: i32 = 1;
        /// What fits in the line of a program, with some room for its name.
        const LONGEST: usize = 32_000;
        let mut arguments = String::new();
        for path in &self.paths {
            // The slashes before the closing quote count double.
            let slash = match path.last() {
                Some(&BACKSLASH) => "\\",
                _ => "",
            };
            let path = String::from_utf16_lossy(path);
            arguments.push_str(&alloc::format!("\"{path}{slash}\" "));
        }
        let arguments = terminated(&wide(&arguments));
        if arguments.len() > LONGEST {
            let text = "Son demasiados elementos para cambiarlos a la vez. Elige menos.";
            // SAFETY: it carries no pointers.
            return crate::sheet::warns(unsafe { GetParent(dialog) }, TITLE, text);
        }
        let verb = match self.needs_administrator() {
            true => "runas",
            false => "open",
        };
        let (verb, program) = (terminated(&wide(verb)), terminated(&wide(PROGRAM)));
        // SAFETY: all the texts end in a null and last for the whole call.
        unsafe {
            let sheet = GetParent(dialog);
            let mut information = Information::new(sheet, NORMAL);
            information.mask = KEEP_PROCESS;
            information.verb = verb.as_ptr();
            information.file = program.as_ptr();
            information.arguments = arguments.as_ptr();
            // The user may not have agreed.
            if ShellExecuteExW(&mut information) == 0 || information.process == 0 {
                return;
            }
            self.editor = information.process;
            EnableWindow(sheet, 0);
            SetTimer(dialog, TIMER, 100, 0);
        }
    }

    /// Whether the program has ended, once.
    fn has_finished(&mut self) -> bool {
        // SAFETY: the handle is from here and is closed once.
        unsafe {
            if self.editor == 0 || WaitForSingleObject(self.editor, 0) != 0 {
                return false;
            }
            CloseHandle(self.editor);
        }
        self.editor = 0;
        true
    }
}

const TIMER: u64 = 1;

pub unsafe extern "system" fn procedure(
    dialog: u64,
    message: u32,
    wparam: u64,
    lparam: i64,
) -> i64 {
    const NC_DESTROY: u32 = 0x82;
    const INITIALIZE: u32 = 0x110;
    const COMMAND: u32 = 0x111;
    const TIMER_MESSAGE: u32 = 0x113;
    const SELECTION_CHANGED: u64 = 1;
    // SAFETY: the state belongs to the thread of the sheet, which waits for it to close.
    unsafe {
        if message == INITIALIZE {
            let state = (*(lparam as *const Page)).parameter;
            SetWindowLongPtrW(dialog, OWN, state as i64);
            let state = &mut *(state as *mut State);
            match &state.paths[..] {
                [one] => set_text(dialog, id::NAME, one),
                all => {
                    let text = alloc::format!("{} elementos", all.len());
                    set_text(dialog, id::NAME, &wide(&text));
                }
            }
            state.fill(dialog);
            return 1;
        }
        let Some(state) = (GetWindowLongPtrW(dialog, OWN) as *mut State).as_mut() else {
            return 0;
        };
        match message {
            COMMAND if wparam == id::EDIT as u64 => {
                state.edit(dialog);
                1
            }
            COMMAND if wparam == SELECTION_CHANGED << 16 | id::GROUPS as u64 => {
                state.show(dialog);
                1
            }
            TIMER_MESSAGE => {
                if state.has_finished() {
                    let sheet = GetParent(dialog);
                    KillTimer(dialog, TIMER);
                    EnableWindow(sheet, 1);
                    SetForegroundWindow(sheet);
                    state.fill(dialog);
                }
                1
            }
            NC_DESTROY => {
                SetWindowLongPtrW(dialog, OWN, 0);
                if state.editor != 0 {
                    CloseHandle(state.editor);
                    state.editor = 0;
                }
                0
            }
            _ => 0,
        }
    }
}
