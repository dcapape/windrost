//! Notes in the security log about who uses the objects of a service. Only services can write them
//! (`SeAuditPrivilege`), and there is no audit policy: what is asked is written if the list of the
//! object says so (its `SACL`), and always when it is about privileges.

use crate::entries::Whole;
use crate::event_log;
use crate::permissions::AccessCheck;
use crate::privileges;
use crate::security::level_of;
use crate::text::{to_wide, wide};
use crate::{Bool, FALSE, GetLastError, TRUE, error, fail};
use alloc::vec::Vec;
use comun::access::{self, Rules};
use comun::nt::token;
use comun::privilege::AUDIT;

const PRIVILEGE_NOT_HELD: u32 = 1314;
const INVALID_DESCRIPTOR: u32 = 1338;

/// The numbers of Windows for each thing.
const OPENED: u16 = 4656;
const CLOSED: u16 = 4658;
const DELETED: u16 = 4660;
const SERVICE_CALLED: u16 = 4673;
const PRIVILEGE_USED: u16 = 4674;

type Text = Vec<u16>;

/// Who asks, which object it is, its type and its name.
struct Object {
    subsystem: Text,
    handle: u64,
    kind: Text,
    name: Text,
}

fn hexadecimal(number: u64) -> Text {
    alloc::format!("{number:#x}").encode_utf16().collect()
}

fn write(id: u16, is_success: bool, texts: Vec<Text>) -> Bool {
    match event_log::audit(id, is_success, texts) {
        Ok(()) => TRUE,
        Err(code) => fail(code),
    }
}

fn can_audit() -> bool {
    privileges::is_on(AUDIT) || {
        fail(PRIVILEGE_NOT_HELD);
        false
    }
}

/// Whether the list of an object asks for this to be written down.
unsafe fn is_watched(descriptor: *const u8, token: u64, rights: u32, is_success: bool) -> bool {
    const AUDIT_RULE: u8 = 2;
    const SUCCESS: u8 = 0x40;
    const FAILURE: u8 = 0x80;
    const INHERIT_ONLY: u8 = 8;
    // SAFETY: the caller guarantees it.
    let whole = unsafe { Whole::read(descriptor) };
    let list = whole.and_then(|whole| whole.parts[2].clone());
    let (Some(list), Some(level)) = (list, level_of(token)) else {
        return false;
    };
    let wanted = if is_success { SUCCESS } else { FAILURE };
    let mut rules = Rules(access::rules_of(&list).unwrap_or_default());
    rules.any(|rule| {
        rule.kind == AUDIT_RULE
            && rule.flags & wanted != 0
            && rule.flags & INHERIT_ONLY == 0
            && rule.rights & rights != 0
            && access::is_member(level, rule.who, access::DENY)
    })
}

/// An attempt to open something: says whether its closing also has to be written down.
unsafe fn opened(
    object: Object,
    descriptor: *const u8,
    token: u64,
    rights: u32,
    is_success: bool,
    closes: *mut Bool,
) -> Bool {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let is_watched = is_watched(descriptor, token, rights, is_success);
        if !closes.is_null() {
            *closes = (is_watched && is_success) as Bool;
        }
        if !is_watched {
            return TRUE;
        }
    }
    let handle = hexadecimal(object.handle);
    let rights = hexadecimal(rights as u64);
    let texts = [object.subsystem, object.kind, object.name, handle, rights];
    write(OPENED, is_success, texts.into())
}

unsafe fn check(
    object: Object,
    descriptor: *const u8,
    client: u64,
    wanted: u32,
    mapping: *const [u32; 4],
    granted: *mut u32,
    status: *mut Bool,
    closes: *mut Bool,
) -> Bool {
    if !can_audit() {
        return FALSE;
    }
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let none = core::ptr::null_mut();
        if AccessCheck(
            descriptor, client, wanted, mapping, 0, none, granted, status,
        ) == FALSE
        {
            return FALSE;
        }
        let is_success = *status != FALSE;
        let code = GetLastError();
        let rights = if is_success { *granted } else { wanted };
        let token = if client == 0 { token::IN_USE } else { client };
        let done = opened(object, descriptor, token, rights, is_success, closes);
        if done != FALSE && !is_success {
            fail(code);
        }
        done
    }
}

/// The same answer for each type of a list: here nothing distinguishes them.
unsafe fn check_each(
    count: u32,
    granted: *mut u32,
    status: *mut u32,
    check: impl FnOnce(*mut u32, *mut Bool) -> Bool,
) -> Bool {
    let (mut one, mut is_success) = (0, FALSE);
    if count == 0 || granted.is_null() || status.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    let done = check(&mut one, &mut is_success);
    if done != FALSE {
        let code = if is_success == FALSE {
            error::ACCESS_DENIED
        } else {
            0
        };
        for at in 0..count as usize {
            // SAFETY: the caller guarantees that there are as many.
            unsafe {
                granted.add(at).write(one);
                status.add(at).write(code);
            }
        }
    }
    done
}

fn closed(id: u16, subsystem: Text, handle: u64, is_wanted: Bool) -> Bool {
    if !can_audit() {
        return FALSE;
    }
    match is_wanted {
        FALSE => TRUE,
        _ => write(id, true, [subsystem, hexadecimal(handle)].into()),
    }
}

/// The names of a `PRIVILEGE_SET`, separated by blanks.
unsafe fn names_of(set: *const u32) -> Text {
    const MOST: u32 = 64;
    if set.is_null() {
        return Vec::new();
    }
    // SAFETY: the caller guarantees it: how many, one option, and three numbers for each one.
    let names = (0..unsafe { *set }.min(MOST) as usize).filter_map(|at| {
        let number = unsafe { set.add(2 + at * 3).read_unaligned() };
        comun::privilege::name(number).map(|(name, _)| name)
    });
    let names: Vec<_> = names.collect();
    names.join(" ").encode_utf16().collect()
}

/// Those with texts of two bytes and those with texts of one.
macro_rules! pairs {
    ($($wide:ident $narrow:ident ($($argument:ident: $kind:tt),*) => $body:expr;)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $wide($($argument: pairs!(@wide $kind)),*) -> Bool {
            // SAFETY: the caller guarantees the pointers.
            unsafe {
                $(let $argument = pairs!(@read_wide $kind $argument);)*
                $body
            }
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $narrow($($argument: pairs!(@narrow $kind)),*) -> Bool {
            // SAFETY: the caller guarantees the pointers.
            unsafe {
                $(let $argument = pairs!(@read_narrow $kind $argument);)*
                $body
            }
        }
    )* };
    (@wide text) => { *const u16 };
    (@narrow text) => { *const u8 };
    (@kind number) => { u32 };
    (@kind word) => { u64 };
    (@kind descriptor) => { *const u8 };
    (@kind numbers) => { *const u32 };
    (@kind mapping) => { *const [u32; 4] };
    (@kind rights) => { *mut u32 };
    (@kind yes) => { *mut Bool };
    (@kind truth) => { Bool };
    (@$any:ident $kind:tt) => { pairs!(@kind $kind) };
    (@read_wide text $value:ident) => { wide($value).to_vec() };
    (@read_narrow text $value:ident) => { to_wide($value) };
    (@$any:ident $kind:tt $value:ident) => { $value };
}

pairs! {
    AccessCheckAndAuditAlarmW AccessCheckAndAuditAlarmA(subsystem: text, handle: word, kind: text,
        name: text, descriptor: descriptor, wanted: number, mapping: mapping, _creation: truth,
        granted: rights, status: yes, closes: yes) => {
        let object = Object { subsystem, handle, kind, name };
        check(object, descriptor, 0, wanted, mapping, granted, status, closes)
    };
    AccessCheckByTypeAndAuditAlarmW AccessCheckByTypeAndAuditAlarmA(subsystem: text, handle: word,
        kind: text, name: text, descriptor: descriptor, _own: word, wanted: number,
        _what: number, _flags: number, _types: word, _count: number, mapping: mapping,
        _creation: truth, granted: rights, status: yes, closes: yes) => {
        let object = Object { subsystem, handle, kind, name };
        check(object, descriptor, 0, wanted, mapping, granted, status, closes)
    };
    AccessCheckByTypeResultListAndAuditAlarmW AccessCheckByTypeResultListAndAuditAlarmA(
        subsystem: text, handle: word, kind: text, name: text, descriptor: descriptor, _own: word,
        wanted: number, _what: number, _flags: number, _types: word, count: number,
        mapping: mapping, _creation: truth, granted: rights, status: rights, closes: yes) => {
        let object = Object { subsystem, handle, kind, name };
        check_each(count, granted, status, |granted, status| {
            check(object, descriptor, 0, wanted, mapping, granted, status, closes)
        })
    };
    AccessCheckByTypeResultListAndAuditAlarmByHandleW
        AccessCheckByTypeResultListAndAuditAlarmByHandleA(subsystem: text, handle: word,
        client: word, kind: text, name: text, descriptor: descriptor, _own: word,
        wanted: number, _what: number, _flags: number, _types: word, count: number,
        mapping: mapping, _creation: truth, granted: rights, status: rights, closes: yes) => {
        let object = Object { subsystem, handle, kind, name };
        check_each(count, granted, status, |granted, status| {
            check(object, descriptor, client, wanted, mapping, granted, status, closes)
        })
    };
    ObjectOpenAuditAlarmW ObjectOpenAuditAlarmA(subsystem: text, handle: word, kind: text,
        name: text, descriptor: descriptor, client: word, wanted: number, granted: number,
        _privileges: numbers, _creation: truth, is_granted: truth, closes: yes) => {
        if !can_audit() {
            return FALSE;
        }
        if Whole::read(descriptor).is_none() {
            return fail(INVALID_DESCRIPTOR);
        }
        let is_success = is_granted != FALSE;
        let rights = if is_success { granted } else { wanted };
        let object = Object { subsystem, handle, kind, name };
        opened(object, descriptor, client, rights, is_success, closes)
    };
    ObjectCloseAuditAlarmW ObjectCloseAuditAlarmA(subsystem: text, handle: word, closes: truth) =>
        closed(CLOSED, subsystem, handle, closes);
    ObjectDeleteAuditAlarmW ObjectDeleteAuditAlarmA(subsystem: text, handle: word,
        closes: truth) => closed(DELETED, subsystem, handle, closes);
    ObjectPrivilegeAuditAlarmW ObjectPrivilegeAuditAlarmA(subsystem: text, handle: word,
        _client: word, wanted: number, privileges: numbers, is_granted: truth) => {
        if !can_audit() {
            return FALSE;
        }
        let wanted = hexadecimal(wanted as u64);
        let texts = [subsystem, hexadecimal(handle), wanted, names_of(privileges)];
        write(PRIVILEGE_USED, is_granted != FALSE, texts.into())
    };
    PrivilegedServiceAuditAlarmW PrivilegedServiceAuditAlarmA(subsystem: text, service: text,
        _client: word, privileges: numbers, is_granted: truth) => {
        if !can_audit() {
            return FALSE;
        }
        let texts = [subsystem, service, names_of(privileges)];
        write(SERVICE_CALLED, is_granted != FALSE, texts.into())
    };
}
