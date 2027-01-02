//! What there is of the accounts and what can be done with them, with the functions of Windows.

use crate::icons;
use crate::rows::{Cell, Row, Thing};
use ordenes::either;
use ordenes::net_api::*;
use ordenes::registry::wide;
use std::ptr::{null, null_mut};

pub type Result<T = ()> = std::result::Result<T, u32>;

#[derive(Clone, PartialEq, Default)]
pub struct User {
    pub name: String,
    pub full_name: String,
    pub comment: String,
    pub script: String,
    pub home: String,
    pub is_disabled: bool,
    pub must_change: bool,
    pub cannot_change: bool,
}

#[derive(Clone, PartialEq, Default)]
pub struct Group {
    pub name: String,
    pub comment: String,
}

/// An account that is in a group.
#[derive(Clone, PartialEq)]
pub struct Member {
    pub name: String,
    pub sid: Vec<u8>,
}

fn check(error: u32) -> Result {
    match error {
        0 => Ok(()),
        error => Err(error),
    }
}

/// What one of the functions that give many gives, each one with this structure.
fn many<S, T>(
    ask: impl FnOnce(*mut *mut u8, *mut u32, *mut u32) -> u32,
    read: impl Fn(&S) -> T,
) -> Result<Vec<T>> {
    let (mut target, mut count, mut total) = (null_mut(), 0, 0);
    let error = ask(&mut target, &mut count, &mut total);
    let block = Block(target);
    check(error)?;
    if block.0.is_null() {
        return Ok(Vec::new());
    }
    // SAFETY: each call asks for the level of its structure, and the block lasts until the end.
    let all = unsafe { std::slice::from_raw_parts(block.0.cast::<S>(), count as usize) };
    Ok(all.iter().map(read).collect())
}

fn read_user(info: &UserInfo) -> User {
    // SAFETY: the texts of the structure are valid while it is.
    let text = |from| unsafe { text(from) };
    User {
        name: text(info.name),
        full_name: text(info.full_name),
        comment: text(info.comment),
        script: text(info.script),
        home: text(info.home),
        is_disabled: info.flags & DISABLED != 0,
        must_change: info.is_expired != 0,
        cannot_change: info.flags & CANNOT_CHANGE != 0,
    }
}

pub fn users() -> Result<Vec<User>> {
    many(
        // SAFETY: the pointers are valid.
        |target, read, total| unsafe {
            NetUserEnum(null(), 3, 0, target, ALL, read, total, null_mut())
        },
        read_user,
    )
}

pub fn groups() -> Result<Vec<Group>> {
    many(
        // SAFETY: the pointers are valid.
        |target, read, total| unsafe {
            NetLocalGroupEnum(null(), 1, target, ALL, read, total, null_mut())
        },
        // SAFETY: the texts of the structure are valid while it is.
        |info: &GroupInfo| unsafe {
            Group {
                name: text(info.name),
                comment: text(info.comment),
            }
        },
    )
}

fn info_of(name: &str) -> Result<Block> {
    let mut target = null_mut();
    // SAFETY: the name ends in a null, and the block goes to `target`.
    let error = unsafe { NetUserGetInfo(null(), wide(name).as_ptr(), 3, &mut target) };
    let block = Block(target);
    check(error)?;
    Ok(block)
}

pub fn user(name: &str) -> Result<User> {
    let block = info_of(name)?;
    // SAFETY: with level 3 it is this structure.
    Ok(read_user(unsafe { &*block.0.cast::<UserInfo>() }))
}

pub fn group(name: &str) -> Result<Group> {
    const NO_SUCH_GROUP: u32 = 1376;
    let found = groups()?.into_iter().find(|one| one.name == name);
    found.ok_or(NO_SUCH_GROUP)
}

/// The names of the groups it is in.
pub fn groups_of(name: &str) -> Result<Vec<String>> {
    let name = wide(name);
    let mut all = many(
        // SAFETY: the name ends in a null, and the pointers are valid.
        |target, read, total| unsafe {
            NetUserGetLocalGroups(null(), name.as_ptr(), 0, 0, target, ALL, read, total)
        },
        // SAFETY: with level 0 there is only the name.
        |name: &*const u16| unsafe { text(*name) },
    )?;
    all.sort_by_key(|one| one.to_lowercase());
    Ok(all)
}

/// `LOCALGROUP_MEMBERS_INFO_2`.
#[repr(C)]
struct MemberInfo {
    sid: *const u8,
    kind: u32,
    name: *const u16,
}

pub fn members(group: &str) -> Result<Vec<Member>> {
    let group = wide(group);
    let mut all = many(
        // SAFETY: the name ends in a null, and the pointers are valid.
        |target, read, total| unsafe {
            let name = group.as_ptr();
            NetLocalGroupGetMembers(null(), name, 2, target, ALL, read, total, null_mut())
        },
        // SAFETY: its name and its identifier are valid, and this one says its size.
        |info: &MemberInfo| unsafe {
            let length = 8 + 4 * *info.sid.add(1) as usize;
            Member {
                name: short(&text(info.name)).into(),
                sid: std::slice::from_raw_parts(info.sid, length).to_vec(),
            }
        },
    )?;
    all.sort_by_key(|one| one.name.to_lowercase());
    Ok(all)
}

/// Those of this computer go without its name.
fn short(name: &str) -> &str {
    match name.split_once('\\') {
        Some((domain, name)) if domain.eq_ignore_ascii_case(comun::COMPUTER) => name,
        _ => name,
    }
}

/// Every account, as what a group can have, by name.
pub fn candidates() -> Result<Vec<Member>> {
    let all = users()?.into_iter().filter_map(|user| {
        let sid = ordenes::accounts::account(&user.name)?;
        Some(Member {
            name: user.name,
            sid,
        })
    });
    let mut all: Vec<Member> = all.collect();
    all.sort_by_key(|one| one.name.to_lowercase());
    Ok(all)
}

// --- Changes ---

/// Without the password, which is not in `user`. The texts have to last as long as the structure.
struct Texts([Vec<u16>; 5]);

impl Texts {
    fn of(user: &User) -> Self {
        let User {
            name,
            full_name,
            comment,
            script,
            home,
            ..
        } = user;
        Self([name, full_name, comment, script, home].map(|text| wide(text)))
    }

    fn put(&self, user: &User, info: &mut UserInfo) {
        let [name, full_name, comment, script, home] = &self.0;
        info.name = name.as_ptr();
        info.full_name = full_name.as_ptr();
        info.comment = comment.as_ptr();
        info.script = script.as_ptr();
        info.home = home.as_ptr();
        /// It also says whether the password has to change.
        const EXPIRED: u32 = 0x80_0000;
        info.flags &= !(DISABLED | CANNOT_CHANGE | EXPIRED);
        for (is_it, flag) in [
            (user.is_disabled, DISABLED),
            (user.cannot_change, CANNOT_CHANGE),
        ] {
            info.flags |= if is_it { flag } else { 0 };
        }
        info.is_expired = user.must_change.into();
    }
}

/// It is also put among the users, as the console of Windows does.
pub fn create_user(user: &User, password: &str) -> Result {
    const USERS: &str = "Users";
    const ALREADY_IN: u32 = 1378;
    let (texts, password) = (Texts::of(user), wide(password));
    // SAFETY: with zeros, all its pointers are null.
    let mut info: UserInfo = unsafe { std::mem::zeroed() };
    info.password = password.as_ptr();
    info.kind = 1;
    info.flags = SCRIPT | NORMAL | NEVER_EXPIRES;
    info.expires = ALL;
    texts.put(user, &mut info);
    // SAFETY: it is a `USER_INFO_3`, and its texts last until the end.
    check(unsafe { NetUserAdd(null(), 3, (&raw const info).cast(), null_mut()) })?;
    let sid = ordenes::accounts::account(&user.name).unwrap_or_default();
    match change_member(USERS, &sid, true) {
        Err(ALREADY_IN) => Ok(()),
        result => result,
    }
}

/// Changes everything except the name.
pub fn set_user(user: &User) -> Result {
    let block = info_of(&user.name)?;
    let (texts, name) = (Texts::of(user), wide(&user.name));
    // SAFETY: with level 3 it is this structure, nobody else uses the block, and the texts last until
    // the end.
    check(unsafe {
        let info = &mut *block.0.cast::<UserInfo>();
        texts.put(user, info);
        info.password = null();
        let info = (&raw const *info).cast();
        NetUserSetInfo(null(), name.as_ptr(), 3, info, null_mut())
    })
}

/// A level whose structure is only a pointer to a text.
fn set_text_of_user(name: &str, level: u32, text: &str) -> Result {
    let (name, text) = (wide(name), wide(text));
    let one = text.as_ptr();
    // SAFETY: it is that structure, and the text lasts until the end.
    check(unsafe {
        let one = (&raw const one).cast();
        NetUserSetInfo(null(), name.as_ptr(), level, one, null_mut())
    })
}

pub fn set_password(name: &str, password: &str) -> Result {
    set_text_of_user(name, 1003, password)
}

pub fn rename_user(name: &str, new: &str) -> Result {
    set_text_of_user(name, 0, new)
}

pub fn delete_user(name: &str) -> Result {
    // SAFETY: the name ends in a null.
    check(unsafe { NetUserDel(null(), wide(name).as_ptr()) })
}

pub fn create_group(group: &Group) -> Result {
    let (name, comment) = (wide(&group.name), wide(&group.comment));
    let info = GroupInfo {
        name: name.as_ptr(),
        comment: comment.as_ptr(),
    };
    // SAFETY: it is a `LOCALGROUP_INFO_1`, and its texts last until the end.
    check(unsafe { NetLocalGroupAdd(null(), 1, (&raw const info).cast(), null_mut()) })
}

fn set_text_of_group(name: &str, level: u32, text: &str) -> Result {
    let (name, text) = (wide(name), wide(text));
    let one = text.as_ptr();
    // SAFETY: the structure of these levels is a pointer to a text, which lasts until the end.
    check(unsafe {
        let one = (&raw const one).cast();
        NetLocalGroupSetInfo(null(), name.as_ptr(), level, one, null_mut())
    })
}

pub fn set_group_comment(name: &str, comment: &str) -> Result {
    set_text_of_group(name, 1002, comment)
}

pub fn rename_group(name: &str, new: &str) -> Result {
    set_text_of_group(name, 0, new)
}

pub fn delete_group(name: &str) -> Result {
    // SAFETY: the name ends in a null.
    check(unsafe { NetLocalGroupDel(null(), wide(name).as_ptr()) })
}

pub fn change_member(group: &str, sid: &[u8], is_added: bool) -> Result {
    const NO_MAPPING: u32 = 1332;
    if sid.is_empty() {
        return Err(NO_MAPPING);
    }
    let (group, one) = (wide(group), sid.as_ptr());
    let one = (&raw const one).cast();
    // SAFETY: `LOCALGROUP_MEMBERS_INFO_0` is a pointer to an identifier, which says its size.
    check(unsafe {
        match is_added {
            true => NetLocalGroupAddMembers(null(), group.as_ptr(), 0, one, 1),
            false => NetLocalGroupDelMembers(null(), group.as_ptr(), 0, one, 1),
        }
    })
}

// --- What is shown ---

pub fn user_row(user: &User) -> Row {
    let cells = [&user.name, &user.full_name, &user.comment];
    Row {
        cells: cells.map(|text| Cell(text.clone())).into(),
        image: match user.is_disabled {
            true => icons::DISABLED_USER,
            false => icons::USER,
        },
        thing: Thing(user.name.clone()),
        time: 0,
    }
}

pub fn group_row(group: &Group) -> Row {
    Row {
        cells: [&group.name, &group.comment]
            .map(|text| Cell(text.clone()))
            .into(),
        image: icons::GROUP,
        thing: Thing(group.name.clone()),
        time: 0,
    }
}

/// What each error means.
pub fn words(code: u32) -> String {
    let text = match code {
        5 => either!(
            "Acceso denegado. Puede que haga falta abrir la ventana como administrador.",
            "Access is denied. It may take opening the window as an administrator."
        ),
        1371 => either!(
            "Esa operación no se puede hacer con una cuenta o un grupo que viene con windrost.",
            "That operation cannot be done with an account or a group that comes with windrost."
        ),
        1322 | 2452 => either!(
            "Tiene que quedar al menos un administrador que pueda iniciar sesión.",
            "There has to be at least one administrator who can sign in."
        ),
        1376 | 2220 => either!("El grupo ya no existe.", "The group no longer exists."),
        1377 | 1387 => either!(
            "Esa cuenta ya no está en el grupo.",
            "That account is no longer in the group."
        ),
        1378 => either!(
            "Esa cuenta ya está en el grupo.",
            "That account is already in the group."
        ),
        1379 | 2223 => either!(
            "Ya hay un grupo con ese nombre.",
            "There is already a group with that name."
        ),
        2221 => either!("La cuenta ya no existe.", "The account no longer exists."),
        2224 | 1316 => either!(
            "Ya hay una cuenta con ese nombre.",
            "There is already an account with that name."
        ),
        87 | 123 | 2202 => either!(
            "Ese nombre no es válido. No puede estar vacío, acabar en un punto ni tener ninguno de \
             estos signos: \" / \\ [ ] : ; | = , + * ? < > @",
            "That name is not valid. It cannot be empty, end in a period or have any of these \
             characters: \" / \\ [ ] : ; | = , + * ? < > @"
        ),
        2245 => either!(
            "La contraseña no cumple las normas: es demasiado larga o no es válida.",
            "The password does not meet the rules: it is too long or not valid."
        ),
        code => return std::io::Error::from_raw_os_error(code as i32).to_string(),
    };
    text.into()
}
