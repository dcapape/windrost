//! The functions of Windows for the accounts of this computer (`netapi32`), for `net` and for
//! `lusrmgr.msc`.

pub const DISABLED: u32 = 2;
pub const WITHOUT_PASSWORD: u32 = 0x20;
pub const CANNOT_CHANGE: u32 = 0x40;
pub const NORMAL: u32 = 0x200;
pub const SCRIPT: u32 = 1;
pub const NEVER_EXPIRES: u32 = 0x1_0000;

/// `USER_INFO_3`.
#[repr(C)]
pub struct UserInfo {
    pub name: *const u16,
    pub password: *const u16,
    pub password_age: u32,
    pub kind: u32,
    pub home: *const u16,
    pub comment: *const u16,
    pub flags: u32,
    pub script: *const u16,
    pub rights: u32,
    pub full_name: *const u16,
    pub user_comment: *const u16,
    pub parameters: *const u16,
    pub computers: *const u16,
    pub last_logon: u32,
    pub last_logoff: u32,
    pub expires: u32,
    pub most_storage: u32,
    pub units_per_week: u32,
    pub hours: *const u8,
    pub bad_passwords: u32,
    pub logons: u32,
    pub server: *const u16,
    pub country: u32,
    pub code_page: u32,
    pub id: u32,
    pub group: u32,
    pub profile: *const u16,
    pub drive: *const u16,
    pub is_expired: u32,
}

const _: () = assert!(size_of::<UserInfo>() == 184);

#[repr(C)]
pub struct GroupInfo {
    pub name: *const u16,
    pub comment: *const u16,
}

#[link(name = "netapi32", kind = "raw-dylib")]
unsafe extern "system" {
    pub fn NetUserEnum(
        server: *const u16,
        level: u32,
        filter: u32,
        target: *mut *mut u8,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
        resume: *mut u32,
    ) -> u32;
    pub fn NetUserGetInfo(s: *const u16, name: *const u16, level: u32, target: *mut *mut u8)
    -> u32;
    pub fn NetUserAdd(s: *const u16, level: u32, one: *const u8, wrong: *mut u32) -> u32;
    pub fn NetUserSetInfo(
        server: *const u16,
        name: *const u16,
        level: u32,
        one: *const u8,
        wrong: *mut u32,
    ) -> u32;
    pub fn NetUserDel(server: *const u16, name: *const u16) -> u32;
    pub fn NetUserGetLocalGroups(
        server: *const u16,
        name: *const u16,
        level: u32,
        flags: u32,
        target: *mut *mut u8,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
    ) -> u32;
    pub fn NetLocalGroupEnum(
        server: *const u16,
        level: u32,
        target: *mut *mut u8,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
        resume: *mut u64,
    ) -> u32;
    pub fn NetLocalGroupGetInfo(
        server: *const u16,
        name: *const u16,
        level: u32,
        target: *mut *mut u8,
    ) -> u32;
    pub fn NetLocalGroupGetMembers(
        server: *const u16,
        name: *const u16,
        level: u32,
        target: *mut *mut u8,
        preferred: u32,
        read: *mut u32,
        total: *mut u32,
        resume: *mut u64,
    ) -> u32;
    pub fn NetLocalGroupAdd(s: *const u16, level: u32, one: *const u8, wrong: *mut u32) -> u32;
    pub fn NetLocalGroupSetInfo(
        server: *const u16,
        name: *const u16,
        level: u32,
        one: *const u8,
        wrong: *mut u32,
    ) -> u32;
    pub fn NetLocalGroupDel(server: *const u16, name: *const u16) -> u32;
    pub fn NetLocalGroupAddMembers(
        server: *const u16,
        name: *const u16,
        level: u32,
        members: *const u8,
        count: u32,
    ) -> u32;
    pub fn NetLocalGroupDelMembers(
        server: *const u16,
        name: *const u16,
        level: u32,
        members: *const u8,
        count: u32,
    ) -> u32;
    pub fn NetUserModalsGet(server: *const u16, level: u32, target: *mut *mut u8) -> u32;
    pub fn NetUserModalsSet(
        server: *const u16,
        level: u32,
        given: *const u32,
        wrong: *mut u32,
    ) -> u32;
    pub fn NetApiBufferFree(block: *mut u8) -> u32;
}

pub const ALL: u32 = u32::MAX;

/// # Safety
/// It is null, or ends in a null.
pub unsafe fn text(from: *const u16) -> String {
    if from.is_null() {
        return String::new();
    }
    // SAFETY: the caller guarantees that it ends in a null.
    unsafe {
        let length = (0..).take_while(|&at| *from.add(at) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(from, length))
    }
}

/// What `NetApiBufferFree` has to free.
pub struct Block(pub *mut u8);

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: it comes from one of these functions, or is null.
        unsafe { NetApiBufferFree(self.0) };
    }
}
