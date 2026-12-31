//! The permissions of files, of `advapi32`: reading them, changing them and working out what they
//! allow. The kernel stores them and applies them (see `fs/permissions.rs` there), but only in `C:`.
//! Everything else belongs to everyone, which is what Windows says of a FAT disk.

use crate::entries::Whole;
use crate::file::{CreateFileW, Handle};
use crate::memory::LocalAlloc;
use crate::native::NtSecurityControl;
use crate::registry::{RegCloseKey, security as keys};
use crate::security::{GetLengthSid, IsValidSid, level_of};
use crate::text::{pointer, to_wide, wide};
use crate::{Bool, FALSE, GetLastError, TRUE, check, error, fail};
use alloc::vec::Vec;
use comun::access::{self, EVERYONE, Rules};
use comun::nt::{Status, file, integrity, rights, security, token};
use core::{ptr, slice};

const INVALID_ACL: u32 = 1336;
const INVALID_DESCRIPTOR: u32 = 1338;
/// `SE_FILE_OBJECT` and `SE_KERNEL_OBJECT`.
const IS_FILE: u32 = 1;
const IS_KERNEL_OBJECT: u32 = 6;
/// `SE_REGISTRY_KEY` and `SE_REGISTRY_WOW64_32KEY`.
const IS_KEY: u32 = 4;
const IS_KEY_32: u32 = 12;

// --- Leer ---

/// That of what has no permissions: it belongs to everyone, and there is no list.
fn of_everyone(wanted: u32) -> Vec<u8> {
    let asked = |part| (wanted & part != 0).then(|| EVERYONE.to_vec());
    let whole = Whole {
        control: access::LIST_PRESENT,
        parts: [
            asked(access::OWNER_PART),
            asked(access::GROUP_PART),
            None,
            None,
        ],
    };
    whole.bytes()
}

/// Those of a registry key, if it is one.
fn of_key(object: u64, wanted: u32) -> Option<Result<Vec<u8>, u32>> {
    keys::is_key(object).then(|| keys::read(object, wanted))
}

/// Copies it if it fits, and says how much it takes.
unsafe fn give(data: &[u8], target: *mut u8, size: u32, needed: *mut u32) -> Bool {
    unsafe {
        if !needed.is_null() {
            *needed = data.len() as u32;
        }
        if target.is_null() || (size as usize) < data.len() {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(data.as_ptr(), data.len());
    }
    TRUE
}

/// The parts that are asked for, in a single block.
pub fn read(object: u64, wanted: u32) -> Result<Vec<u8>, Status> {
    let mut data = Vec::new();
    loop {
        let (at, size) = (data.as_mut_ptr() as u64, data.len() as u64);
        let mut needed = 0;
        // SAFETY: the kernel checks the handle, and the block has that size.
        let status =
            unsafe { NtSecurityControl(security::QUERY, object, wanted, at, size, &mut needed) };
        match status {
            Status::SUCCESS => {
                data.truncate(needed as usize);
                return Ok(data);
            }
            // Someone may change them in the meantime.
            Status::BUFFER_TOO_SMALL => data.resize(needed as usize, 0),
            Status::NOT_SUPPORTED | Status::OBJECT_TYPE_MISMATCH => return Ok(of_everyone(wanted)),
            status => return Err(status),
        }
    }
}

/// Changes the parts that are given.
pub fn write(object: u64, given: u32, descriptor: *const u8) -> Result<(), Status> {
    let (at, none) = (descriptor as u64, ptr::null_mut());
    // SAFETY: the kernel checks the handle and the addresses.
    match unsafe { NtSecurityControl(security::SET, object, given, at, 0, none) } {
        Status::SUCCESS => Ok(()),
        Status::OBJECT_TYPE_MISMATCH => Err(Status::NOT_SUPPORTED),
        status => Err(status),
    }
}

/// A file or a folder, only for its permissions.
unsafe fn open(name: *const u16, access: u32) -> Option<Handle> {
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const BACKUP: u32 = 0x0200_0000;
    if name.is_null() {
        fail(error::INVALID_PARAMETER);
        return None;
    }
    // SAFETY: the caller guarantees the name.
    let handle = unsafe {
        CreateFileW(
            name,
            access,
            SHARE_ALL,
            ptr::null(),
            OPEN_EXISTING,
            BACKUP,
            0,
        )
    };
    (handle != u64::MAX).then(|| Handle(handle))
}

/// A key that is closed when it is no longer used.
struct Key(u64);

impl Drop for Key {
    fn drop(&mut self) {
        RegCloseKey(self.0);
    }
}

/// The one with a name such as `MACHINE\SOFTWARE`, only for its permissions.
unsafe fn open_key(name: *const u16, kind: u32, access: u32) -> Result<Key, u32> {
    const VIEW_32: u32 = 0x200;
    if name.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    let view = if kind == IS_KEY_32 { VIEW_32 } else { 0 };
    // SAFETY: the caller guarantees the name.
    keys::open_named(unsafe { wide(name) }, access, view).map(Key)
}

/// What the handle needs for those changes.
fn needed_for(given: u32) -> u32 {
    const BY_OWNER: u32 = access::OWNER_PART | access::GROUP_PART | access::LABEL_PART;
    let mut needed = 0;
    if given & access::LIST_PART != 0 {
        needed |= file::WRITE_DAC;
    }
    if given & BY_OWNER != 0 {
        needed |= file::WRITE_OWNER;
    }
    needed
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetKernelObjectSecurity(
    object: u64,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    match of_key(object, wanted) {
        Some(Ok(data)) => return unsafe { give(&data, target, size, needed) },
        Some(Err(code)) => return fail(code),
        None => {}
    }
    match read(object, wanted) {
        Ok(data) => unsafe { give(&data, target, size, needed) },
        Err(status) => check(status),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityW(
    name: *const u16,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe {
        match open(name, file::READ_CONTROL) {
            Some(opened) => GetKernelObjectSecurity(opened.0, wanted, target, size, needed),
            None => FALSE,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetFileSecurityA(
    name: *const u8,
    wanted: u32,
    target: *mut u8,
    size: u32,
    needed: *mut u32,
) -> Bool {
    unsafe {
        let name = to_wide(name);
        GetFileSecurityW(pointer(&name), wanted, target, size, needed)
    }
}

/// Returns the error code, and a block that is released with `LocalFree`. The other pointers are to
/// inside it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityInfo(
    object: u64,
    kind: u32,
    wanted: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    list: *mut u64,
    audit: *mut u64,
    descriptor: *mut u64,
) -> u32 {
    let data = match kind {
        IS_KEY | IS_KEY_32 => match keys::read(object, wanted) {
            Ok(data) => data,
            Err(code) => return code,
        },
        IS_KERNEL_OBJECT if keys::is_key(object) => match keys::read(object, wanted) {
            Ok(data) => data,
            Err(code) => return code,
        },
        IS_FILE | IS_KERNEL_OBJECT => match read(object, wanted) {
            Ok(data) => data,
            Err(status) => {
                check(status);
                return GetLastError();
            }
        },
        _ => of_everyone(wanted),
    };
    let block = LocalAlloc(0, data.len());
    if block.is_null() {
        return error::NOT_ENOUGH_MEMORY;
    }
    // SAFETY: the block is new and of that size, and the caller guarantees the rest.
    unsafe {
        block.copy_from_nonoverlapping(data.as_ptr(), data.len());
        let place = |index: usize| {
            let at = data[4 + index * 4..].first_chunk().copied();
            match u32::from_le_bytes(at.unwrap_or_default()) as usize {
                0 => ptr::null_mut(),
                at => block.add(at),
            }
        };
        for (target, index) in [(owner, 0), (group, 1), (audit.cast(), 2), (list.cast(), 3)] {
            if !target.is_null() {
                *target = place(index);
            }
        }
        if !descriptor.is_null() {
            *descriptor = block as u64;
        }
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    wanted: u32,
    owner: *mut *mut u8,
    group: *mut *mut u8,
    list: *mut u64,
    audit: *mut u64,
    descriptor: *mut u64,
) -> u32 {
    if kind == IS_KEY || kind == IS_KEY_32 {
        return match unsafe { open_key(name, kind, file::READ_CONTROL) } {
            Ok(key) => {
                let (key, kind) = (key.0, IS_KEY);
                // SAFETY: the caller guarantees the pointers.
                unsafe { GetSecurityInfo(key, kind, wanted, owner, group, list, audit, descriptor) }
            }
            Err(code) => code,
        };
    }
    unsafe {
        match open(name, file::READ_CONTROL) {
            Some(opened) => {
                let opened = &opened;
                GetSecurityInfo(
                    opened.0, kind, wanted, owner, group, list, audit, descriptor,
                )
            }
            None => GetLastError(),
        }
    }
}

// --- Cambiar ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetKernelObjectSecurity(
    object: u64,
    given: u32,
    descriptor: *const u8,
) -> Bool {
    if keys::is_key(object) {
        // SAFETY: the caller guarantees the descriptor.
        return match unsafe { keys::RegSetKeySecurity(object, given, descriptor) } {
            0 => TRUE,
            code => fail(code),
        };
    }
    match write(object, given, descriptor) {
        Ok(()) => TRUE,
        Err(status) => check(status),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityW(
    name: *const u16,
    given: u32,
    descriptor: *const u8,
) -> Bool {
    unsafe {
        match open(name, needed_for(given)) {
            Some(opened) => SetKernelObjectSecurity(opened.0, given, descriptor),
            None => FALSE,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetFileSecurityA(
    name: *const u8,
    given: u32,
    descriptor: *const u8,
) -> Bool {
    unsafe {
        let name = to_wide(name);
        SetFileSecurityW(pointer(&name), given, descriptor)
    }
}

/// These functions also count what the folder gives, unless the opposite is asked for.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetSecurityInfo(
    object: u64,
    kind: u32,
    given: u32,
    owner: *const u8,
    group: *const u8,
    list: *const u8,
    audit: *const u8,
) -> u32 {
    let is_key =
        matches!(kind, IS_KEY | IS_KEY_32) || kind == IS_KERNEL_OBJECT && keys::is_key(object);
    if kind != IS_FILE && kind != IS_KERNEL_OBJECT && !is_key {
        return error::NOT_SUPPORTED;
    }
    let sid = |part, sid: *const u8| {
        if given & part == 0 || unsafe { IsValidSid(sid) } == FALSE {
            return None;
        }
        // SAFETY: it is valid, and so it is as long as it says.
        Some(unsafe { slice::from_raw_parts(sid, GetLengthSid(sid) as usize) }.to_vec())
    };
    let rules = |parts, list: *const u8| {
        if given & parts == 0 || list.is_null() {
            return None;
        }
        // SAFETY: the caller guarantees that it is a list, which says its size.
        Some(unsafe { slice::from_raw_parts(list, crate::acl::list_size(list)) }.to_vec())
    };
    let mut control = 0;
    if given & access::LIST_PART != 0 {
        control |= access::LIST_PRESENT | access::AUTO_INHERITED;
    }
    if given & access::LABEL_PART != 0 {
        control |= access::AUDIT_PRESENT;
    }
    let whole = Whole {
        control,
        parts: [
            sid(access::OWNER_PART, owner),
            sid(access::GROUP_PART, group),
            rules(access::LABEL_PART, audit),
            rules(access::LIST_PART, list),
        ],
    };
    if is_key {
        return keys::write(object, given, &whole).err().unwrap_or(0);
    }
    match write(object, given, whole.bytes().as_ptr()) {
        Ok(()) => 0,
        Err(status) => {
            check(status);
            GetLastError()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedSecurityInfoW(
    name: *const u16,
    kind: u32,
    given: u32,
    owner: *const u8,
    group: *const u8,
    list: *const u8,
    audit: *const u8,
) -> u32 {
    if kind == IS_KEY || kind == IS_KEY_32 {
        return match unsafe { open_key(name, kind, keys::needed_for(given)) } {
            // SAFETY: the caller guarantees the pointers.
            Ok(key) => unsafe { SetSecurityInfo(key.0, IS_KEY, given, owner, group, list, audit) },
            Err(code) => code,
        };
    }
    if kind != IS_FILE {
        return error::NOT_SUPPORTED;
    }
    unsafe {
        match open(name, needed_for(given)) {
            Some(opened) => SetSecurityInfo(opened.0, kind, given, owner, group, list, audit),
            None => GetLastError(),
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetNamedSecurityInfoA(
    name: *const u8,
    kind: u32,
    given: u32,
    owner: *const u8,
    group: *const u8,
    list: *const u8,
    audit: *const u8,
) -> u32 {
    unsafe {
        let name = to_wide(name);
        SetNamedSecurityInfoW(pointer(&name), kind, given, owner, group, list, audit)
    }
}

/// The permissions that someone has decided for a file, to give them to the one that takes its
/// place. `None` if it only has those of its folder.
pub fn decided(object: u64) -> Option<Vec<u8>> {
    let data = read(object, access::LIST_PART).ok()?;
    // SAFETY: it comes from the kernel.
    let whole = unsafe { Whole::read(data.as_ptr()) }?;
    let is_own = match &whole.parts[3] {
        None => true,
        Some(list) => Rules(access::rules_of(list)?).any(|r| r.flags & access::INHERITED == 0),
    };
    (is_own || whole.control & access::PROTECTED != 0).then_some(data)
}

// --- What they allow ---

/// `GENERIC_MAPPING`: what read, write, execute and all mean.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MapGenericMask(wanted: *mut u32, mapping: *const [u32; 4]) {
    unsafe { *wanted = map(*wanted, &*mapping) };
}

fn map(wanted: u32, mapping: &[u32; 4]) -> u32 {
    let mut mapped = wanted;
    for (index, meaning) in mapping.iter().enumerate() {
        let generic = 1 << (31 - index);
        if wanted & generic != 0 {
            mapped = mapped & !generic | meaning;
        }
    }
    mapped
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn AccessCheck(
    descriptor: *const u8,
    client: u64,
    wanted: u32,
    mapping: *const [u32; 4],
    _privileges: u64,
    _privileges_size: *mut u32,
    granted: *mut u32,
    result: *mut Bool,
) -> Bool {
    if mapping.is_null() || granted.is_null() || result.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    let (whole, mapping) = unsafe { (Whole::read(descriptor), &*mapping) };
    let Some(whole) = whole else {
        return fail(INVALID_DESCRIPTOR);
    };
    let client = if client == 0 { token::IN_USE } else { client };
    let Some(level) = level_of(client) else {
        return FALSE;
    };
    let Some(confined) = crate::container::data_of(client) else {
        return FALSE;
    };
    let all = match &whole.parts[3] {
        None if !confined.is_empty() => 0,
        // Without a list everything is allowed.
        None => mapping[3] | wanted & !rights::GENERIC,
        Some(list) => {
            let Some(rules) = access::rules_of(list) else {
                return fail(INVALID_ACL);
            };
            let owner = whole.parts[0].as_deref().unwrap_or_default();
            let mut all = access::granted(Rules(rules), owner, level, |given| map(given, mapping));
            if level >= integrity::HIGH {
                all |= file::WRITE_OWNER;
            }
            if !confined.is_empty() {
                all &=
                    access::Confined(&confined).granted(Rules(rules), |given| map(given, mapping));
            }
            all
        }
    };
    let specific = map(wanted, mapping) & !rights::MAXIMUM_ALLOWED;
    let is_allowed = specific & !all == 0 && (wanted & rights::MAXIMUM_ALLOWED == 0 || all != 0);
    unsafe {
        *result = is_allowed as Bool;
        *granted = match is_allowed {
            false => 0,
            true if wanted & rights::MAXIMUM_ALLOWED != 0 => all,
            true => specific,
        };
    }
    if !is_allowed {
        fail(error::ACCESS_DENIED);
    }
    TRUE
}

/// `TRUSTEE` identified by a `SID`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BuildTrusteeWithSidW(trustee: *mut u64, sid: u64) {
    // Another one, operation, form (zero: it is a `SID`), type and who.
    unsafe { trustee.copy_from_nonoverlapping([0, 0, 0, sid].as_ptr(), 4) };
}

/// What a list lets someone do, who may be the user or one of its groups.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetEffectiveRightsFromAclW(
    list: *const u8,
    trustee: *const [u64; 4],
    target: *mut u32,
) -> u32 {
    unsafe { effective(list, trustee, target, false) }
}

pub unsafe fn effective(
    list: *const u8,
    trustee: *const [u64; 4],
    target: *mut u32,
    narrow: bool,
) -> u32 {
    if trustee.is_null() || target.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let who = match crate::entries::who(&*trustee, narrow) {
            Ok(who) => who,
            Err(code) => return code,
        };
        if list.is_null() {
            *target = access::ALL;
            return 0;
        }
        let list = slice::from_raw_parts(list, crate::acl::list_size(list));
        let Some(rules) = access::rules_of(list) else {
            return INVALID_ACL;
        };
        let (mut allowed, mut denied) = (0, 0);
        for rule in Rules(rules).filter(|rule| rule.flags & access::ONLY_INHERITED == 0) {
            // The user belongs to all of them, and a group only to everyone.
            let is_it = rule.who == who
                || rule.who == EVERYONE
                || who == access::USER && access::is_member(integrity::HIGH, rule.who, rule.kind);
            match rule.kind {
                access::ALLOW if is_it => allowed |= access::map_generic(rule.rights) & !denied,
                access::DENY if is_it => denied |= access::map_generic(rule.rights) & !allowed,
                _ => {}
            }
        }
        *target = allowed;
    }
    0
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetSecurityDescriptorControl(
    descriptor: *const u8,
    control: *mut u16,
    revision: *mut u32,
) -> Bool {
    unsafe {
        if !crate::acl::is_descriptor(descriptor) {
            return fail(INVALID_DESCRIPTOR);
        }
        *control = crate::acl::control(descriptor).read_unaligned();
        *revision = *descriptor as u32;
    }
    TRUE
}
