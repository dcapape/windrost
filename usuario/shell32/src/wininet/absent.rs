//! What does not exist: FTP and Gopher, pages stored on the disk and the boxes that ask the user.

use super::{error, finish};
use core::ptr;

/// They request an FTP or Gopher server, and `InternetConnectW` never returns one.
macro_rules! wrong_kind {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            finish(Err(error::INCORRECT_HANDLE_TYPE));
            0
        }
    )* };
}

wrong_kind! {
    FtpCommandA FtpCommandW FtpCreateDirectoryA FtpCreateDirectoryW FtpDeleteFileA
    FtpDeleteFileW FtpFindFirstFileA FtpFindFirstFileW FtpGetCurrentDirectoryA
    FtpGetCurrentDirectoryW FtpGetFileA FtpGetFileSize FtpGetFileW FtpOpenFileA FtpOpenFileW
    FtpPutFileA FtpPutFileW FtpRemoveDirectoryA FtpRemoveDirectoryW FtpRenameFileA
    FtpRenameFileW FtpSetCurrentDirectoryA FtpSetCurrentDirectoryW GopherCreateLocatorA
    GopherCreateLocatorW GopherFindFirstFileA GopherFindFirstFileW GopherGetAttributeA
    GopherGetAttributeW GopherOpenFileA GopherOpenFileW InternetFindNextFileA
    InternetFindNextFileW
}

/// They look for a stored page: there is none.
macro_rules! not_found {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            finish(Err(error::FILE_NOT_FOUND))
        }
    )* };
}

not_found! {
    DeleteUrlCacheEntry DeleteUrlCacheEntryA DeleteUrlCacheEntryW DeleteUrlCacheGroup
    GetUrlCacheEntryInfoA GetUrlCacheEntryInfoExA GetUrlCacheEntryInfoExW GetUrlCacheEntryInfoW
    RetrieveUrlCacheEntryFileA RetrieveUrlCacheEntryFileW SetUrlCacheEntryGroupW
    SetUrlCacheEntryInfoA SetUrlCacheEntryInfoW UnlockUrlCacheEntryFile
    UnlockUrlCacheEntryFileA UnlockUrlCacheEntryFileW
}

/// They enumerate the existing ones.
macro_rules! no_more {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u64 {
            finish(Err(error::NO_MORE_ITEMS));
            0
        }
    )* };
}

no_more! {
    FindFirstUrlCacheEntryA FindFirstUrlCacheEntryExA FindFirstUrlCacheEntryExW
    FindFirstUrlCacheEntryW FindFirstUrlCacheGroup FindNextUrlCacheEntryA
    FindNextUrlCacheEntryExW FindNextUrlCacheEntryW FindNextUrlCacheGroup
}

#[unsafe(no_mangle)]
pub extern "system" fn FindCloseUrlCache(_search: u64) -> i32 {
    finish(Ok(()))
}

/// Storing one is not possible.
macro_rules! unsupported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> i32 {
            finish(Err(error::NOT_SUPPORTED))
        }
    )* };
}

unsupported! {
    CommitUrlCacheEntryA CommitUrlCacheEntryW CreateUrlCacheEntryA CreateUrlCacheEntryW
    CreateUrlCacheGroup DetectAutoProxyUrl
}

/// With a connection there is nobody to dial.
#[unsafe(no_mangle)]
pub extern "system" fn InternetAutodial(_flags: u32, _window: u64) -> i32 {
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetAutodialHangup(_reserved: u32) -> i32 {
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub extern "system" fn InternetGoOnlineW(_url: u64, _window: u64, _flags: u32) -> i32 {
    finish(Ok(()))
}

/// It does not ask: the error stays as it was, and it is as if it had been canceled.
#[unsafe(no_mangle)]
pub extern "system" fn InternetErrorDlg(
    _window: u64,
    _request: u64,
    _error: u32,
    _flags: u32,
    _data: u64,
) -> u32 {
    const CANCELLED: u32 = 1223;
    CANCELLED
}

/// What the last FTP server answered: nothing.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetLastResponseInfoW(
    code: *mut u32,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    unsafe {
        for number in [code, size] {
            if !number.is_null() {
                ptr::write(number, 0);
            }
        }
        if !target.is_null() {
            *target = 0;
        }
    }
    finish(Ok(()))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn InternetGetLastResponseInfoA(
    code: *mut u32,
    target: *mut u8,
    size: *mut u32,
) -> i32 {
    unsafe {
        if !target.is_null() {
            *target = 0;
        }
        InternetGetLastResponseInfoW(code, ptr::null_mut(), size)
    }
}
