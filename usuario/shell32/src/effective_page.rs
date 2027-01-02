//! The page "Acceso efectivo" of the properties of a file or a folder: what a user or a group ends
//! up being able to do, after adding everything that the rules say. Windows has it in its advanced
//! options, and works it out with the same function, `AuthzAccessCheck`. That function only sees the
//! rules of the file, and so does what is marked, as in Windows. But its folder can also let it be
//! deleted and its attributes be read: here it is said next to them.

use crate::lazy::lazy;
use crate::operation::split;
use crate::property_sheet::{Control, OWN, Page, page_template, set_text};
use crate::security_page::{descriptor, name_of, whole};
use crate::text::*;
use alloc::string::String;
use alloc::vec::Vec;
use comun::access::{self, ALL};
use comun::nt::{file, integrity};
use core::ptr;

#[path = "../../permissions/src/rights.rs"]
mod rights;
use rights::RIGHTS;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LocalFree(block: u64) -> u64;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSidToSidW(text: *const u16, target: *mut *mut u8) -> i32;
    fn LookupAccountNameW(
        system: *const u16,
        name: *const u16,
        sid: *mut u8,
        size: *mut u32,
        domain: *mut u16,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
}

lazy! { c"user32.dll":
    fn GetDlgItemTextW(dialog: u64, id: i32, target: *mut u16, room: i32) -> u32;
    fn SendDlgItemMessageW(dialog: u64, id: i32, message: u32, wparam: u64, lparam: u64) -> i64;
    fn GetWindowLongPtrW(window: u64, index: i32) -> i64;
    fn SetWindowLongPtrW(window: u64, index: i32, value: i64) -> i64;
}

/// `AUTHZ_ACCESS_REQUEST`.
#[repr(C)]
pub struct Request {
    wanted: u32,
    own: u64,
    types: u64,
    type_count: u32,
    arguments: u64,
}

/// `AUTHZ_ACCESS_REPLY`.
#[repr(C)]
pub struct Reply {
    count: u32,
    granted: *mut u32,
    audit: *mut u32,
    errors: *mut u32,
}

lazy! { c"authz.dll":
    fn AuthzInitializeResourceManager(flags: u32, check: u64, groups: u64, free: u64, name: u64, manager: *mut u64) -> i32;
    fn AuthzInitializeContextFromSid(flags: u32, user: *const u8, manager: u64, expiration: u64, identifier: u64, arguments: u64, context: *mut u64) -> i32;
    fn AuthzAccessCheck(flags: u32, context: u64, request: *const Request, audit: u64, descriptor: *const u8, more: u64, more_count: u32, reply: *mut Reply, results: u64) -> i32;
    fn AuthzFreeContext(context: u64) -> i32;
    fn AuthzFreeResourceManager(manager: u64) -> i32;
}

pub const TITLE: &str = "Acceso efectivo";

mod id {
    pub const WHO: i32 = 301;
    pub const SEE: i32 = 302;
    pub const WHOSE: i32 = 303;
    /// Plus the row: everything goes first, and then each right.
    pub const RIGHT: i32 = 310;
    /// The name of each row.
    pub const NAME: i32 = 330;
}

pub struct State {
    path: Vec<u16>,
}

/// The identifier of whoever is called that, which can be an identifier already.
fn account(name: &[u16]) -> Option<Vec<u8>> {
    const LARGEST: usize = 68;
    let text = terminated(name);
    // SAFETY: the texts end in a null, the sizes are those of the blocks and what the first function
    // gives is whole.
    unsafe {
        if String::from_utf16_lossy(name).starts_with("S-1-") {
            let mut block = ptr::null_mut();
            if ConvertStringSidToSidW(text.as_ptr(), &mut block) == 0 {
                return None;
            }
            let size = 8 + *block.add(1) as usize * 4;
            let sid = core::slice::from_raw_parts(block, size).to_vec();
            LocalFree(block as u64);
            return Some(sid);
        }
        let (mut sid, mut size) = (alloc::vec![0; LARGEST], LARGEST as u32);
        let (mut domain, mut domain_size, mut kind) = ([0; 256], 256, 0);
        let found = LookupAccountNameW(
            ptr::null(),
            text.as_ptr(),
            sid.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        );
        (found != 0).then(|| {
            sid.truncate(size as usize);
            sid
        })
    }
}

/// What a folder lets do with what is inside, whatever the rules of each thing say: the right over
/// the folder, and the one that it gives.
const BY_FOLDER: [(u32, u32); 2] = [
    (file::DELETE_CHILD, file::DELETE),
    (file::READ_DATA, file::READ_ATTRIBUTES),
];

/// What an account can do with something only because of the folder where it is, or nothing if the
/// permissions of the folder cannot be seen.
fn by_folder(who: &[u8], path: &[u16]) -> Option<u32> {
    let (folder, name) = split(path);
    if name.is_empty() {
        return Some(0); // the root of a drive is in none
    }
    let rights = granted(who, &descriptor(&whole(folder))?)?;
    let given = BY_FOLDER.iter().filter(|(over, _)| rights & over != 0);
    Some(given.fold(0, |all, (_, right)| all | right))
}

/// Whether the user can delete something that its own rules do not let be deleted.
pub fn is_deleted_by_folder(path: &[u16], descriptor: &[u8]) -> bool {
    let (folder, name) = split(path);
    of_user(descriptor) & file::DELETE == 0
        && !name.is_empty()
        && crate::security_page::descriptor(&whole(folder))
            .is_some_and(|folder| of_user(&folder) & file::DELETE_CHILD != 0)
}

/// The identifier of the user, and then those of its groups.
fn own_identity() -> Vec<u8> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MiosIdentityOf(process: u64, target: *mut u8, size: u32) -> u32;
    }
    const THIS_PROCESS: u64 = u64::MAX;
    const LARGEST: u32 = 4096;
    let mut data = alloc::vec![0; LARGEST as usize];
    // SAFETY: what fits is stated.
    let size = unsafe { MiosIdentityOf(THIS_PROCESS, data.as_mut_ptr(), LARGEST) };
    data.truncate(size as usize);
    data
}

/// What those rules let the user do, without the rights of an administrator.
fn of_user(descriptor: &[u8]) -> u32 {
    let owner = access::part(descriptor, 0).and_then(access::sid);
    let Some(list) = access::part(descriptor, 3) else {
        return ALL;
    };
    let rules = access::Rules(access::rules_of(list).unwrap_or(&[]));
    let owner = owner.unwrap_or(&[]);
    let who = own_identity();
    let user = access::sid(&who).unwrap_or(access::USER);
    let by = access::Identity {
        level: integrity::MEDIUM,
        user,
        groups: who.get(user.len()..).unwrap_or(access::USUAL_GROUPS),
    };
    access::granted(rules, owner, by, access::map_generic)
}

/// Whether the user can change those permissions.
pub fn can_be_changed(descriptor: &[u8]) -> bool {
    of_user(descriptor) & file::WRITE_DAC != 0
}

/// Everything that the rules of a descriptor let an account do.
fn granted(who: &[u8], descriptor: &[u8]) -> Option<u32> {
    const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
    const NO_AUDIT: u32 = 1;
    let request = Request {
        wanted: MAXIMUM_ALLOWED,
        own: 0,
        types: 0,
        type_count: 0,
        arguments: 0,
    };
    let (mut granted, mut error) = (0, 0);
    let mut reply = Reply {
        count: 1,
        granted: &mut granted,
        audit: ptr::null_mut(),
        errors: &mut error,
    };
    let (mut manager, mut context) = (0, 0);
    // SAFETY: everything lasts for the calls, and what they give is freed once.
    let done = unsafe {
        if AuthzInitializeResourceManager(NO_AUDIT, 0, 0, 0, 0, &mut manager) == 0 {
            return None;
        }
        let user = who.as_ptr();
        let mut done = AuthzInitializeContextFromSid(0, user, manager, 0, 0, 0, &mut context);
        if done != 0 {
            let of = descriptor.as_ptr();
            done = AuthzAccessCheck(0, context, &request, 0, of, 0, 0, &mut reply, 0);
            AuthzFreeContext(context);
        }
        AuthzFreeResourceManager(manager);
        done
    };
    // With no right at all it says that access is denied, and none is granted.
    (done != 0).then_some(granted)
}

pub fn template() -> Vec<u32> {
    const BUTTON: u16 = 0x80;
    const EDIT: u16 = 0x81;
    const STATIC: u16 = 0x82;
    const TAB_STOP: u32 = 0x1_0000;
    const DISABLED: u32 = 0x0800_0000;
    const FIELD: u32 = 0x80_0000 | 0x80 | TAB_STOP;
    const CHECK: u32 = 2 | DISABLED;
    const ENDS_IN_DOTS: u32 = 0x4000 | 0x80;
    const NONE: i32 = 0xFFFF;
    let mut controls: Vec<Control> = Vec::from([
        (STATIC, 0, [8, 8, 56, 10], NONE, "Usuario o grupo:"),
        (EDIT, FIELD, [66, 6, 93, 13], id::WHO, ""),
        (BUTTON, TAB_STOP, [163, 5, 56, 14], id::SEE, "&Ver acceso"),
        (STATIC, ENDS_IN_DOTS, [8, 25, 211, 10], id::WHOSE, ""),
    ]);
    let names = ["Control total"].into_iter();
    for (at, name) in names.chain(RIGHTS.map(|right| right.1)).enumerate() {
        let y = 38 + 11 * at as u16;
        controls.push((BUTTON, CHECK, [14, y, 12, 10], id::RIGHT + at as i32, ""));
        controls.push((STATIC, 0, [28, y, 190, 10], id::NAME + at as i32, name));
    }
    page_template(&controls)
}

impl State {
    pub fn new(path: &[u16]) -> Self {
        Self { path: whole(path) }
    }

    /// Works it out for the one that is written.
    fn see(&self, dialog: u64) {
        let mut name = [0; 256];
        // SAFETY: the room is that of the text.
        let length = unsafe { GetDlgItemTextW(dialog, id::WHO, name.as_mut_ptr(), 256) };
        let name = String::from_utf16_lossy(&name[..length as usize]);
        let Some(who) = account(&wide(name.trim())).filter(|_| !name.trim().is_empty()) else {
            let text = "No hay ningún usuario ni grupo que se llame así.";
            return show(dialog, &wide(text), 0, Some(0));
        };
        let Some(descriptor) = descriptor(&self.path) else {
            let text = "No tienes permiso para ver los permisos.";
            return show(dialog, &wide(text), 0, Some(0));
        };
        match granted(&who, &descriptor) {
            Some(rights) => {
                let text = [wide("Lo que puede hacer "), name_of(&who), wide(":")].concat();
                show(dialog, &text, rights, by_folder(&who, &self.path));
            }
            None => show(dialog, &wide("No se puede calcular."), 0, Some(0)),
        }
    }
}

/// Marks the rights of its own rules and those that only its folder gives. Without the latter, it is
/// not known whether it gives them.
fn show(dialog: u64, text: &[u16], own: u32, folder: Option<u32>) {
    const SET_CHECK: u32 = 0xF1;
    set_text(dialog, id::WHOSE, text);
    let everything = (ALL & !file::SYNCHRONIZE, "Control total");
    for (at, (row, name)) in [everything].into_iter().chain(RIGHTS).enumerate() {
        let (control, is_allowed) = (id::RIGHT + at as i32, own & row == row);
        let can_come = BY_FOLDER.iter().any(|(_, right)| *right == row);
        let why = match folder {
            _ if !can_come || own & row != 0 => "",
            None => " (no se sabe si su carpeta lo permite)",
            Some(given) if given & row != 0 => " (lo permite su carpeta)",
            Some(_) => "",
        };
        set_text(
            dialog,
            id::NAME + at as i32,
            &wide(&alloc::format!("{name}{why}")),
        );
        // SAFETY: it carries no pointers.
        unsafe { SendDlgItemMessageW(dialog, control, SET_CHECK, is_allowed as u64, 0) };
    }
}

pub unsafe extern "system" fn procedure(
    dialog: u64,
    message: u32,
    wparam: u64,
    lparam: i64,
) -> i64 {
    const NC_DESTROY: u32 = 0x82;
    const INITIALIZE: u32 = 0x110;
    const COMMAND: u32 = 0x111;
    const TEXT_CHANGED: u64 = 0x300;
    // SAFETY: the state belongs to the thread of the sheet, which waits for it to close.
    unsafe {
        if message == INITIALIZE {
            let state = (*(lparam as *const Page)).parameter;
            set_text(
                dialog,
                id::WHO,
                &name_of(access::sid(&own_identity()).unwrap_or(access::USER)),
            );
            SetWindowLongPtrW(dialog, OWN, state as i64);
            (*(state as *const State)).see(dialog);
            return 1;
        }
        let Some(state) = (GetWindowLongPtrW(dialog, OWN) as *const State).as_ref() else {
            return 0;
        };
        match message {
            COMMAND if wparam == id::SEE as u64 => {
                state.see(dialog);
                1
            }
            // What is marked would be that of another one.
            COMMAND if wparam == TEXT_CHANGED << 16 | id::WHO as u64 => {
                show(dialog, &[], 0, Some(0));
                1
            }
            NC_DESTROY => {
                SetWindowLongPtrW(dialog, OWN, 0);
                0
            }
            _ => 0,
        }
    }
}
