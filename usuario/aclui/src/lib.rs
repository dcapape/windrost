//! `aclui.dll`: the page "Seguridad" for what each program keeps, which it describes with
//! `ISecurityInformation`. The page shows who can do what, and its button opens the same dialogs that
//! change the permissions of the files and of the keys.
//!
//! Compared with Windows, what is accepted in those dialogs is given to the program at once, and not
//! when the sheet is accepted. There are no pages for the audits, the owner or the effective access.

#![allow(non_snake_case)]

// They are shared with the registry editor, which uses other parts of them.
#[allow(dead_code)]
#[path = "../../regedit/src/form.rs"]
mod form;
#[allow(dead_code)]
#[path = "../../regedit/src/native.rs"]
mod native;
mod object;
mod page;
#[path = "../../regedit/src/rules.rs"]
mod rules;

use native::Window;
use object::Shown;
use std::ffi::c_void;
use windows::Win32::Foundation::{E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK};
use windows::Win32::Security::Authorization::UI::{
    ISecurityInformation, SI_PAGE_ADVPERM, SI_PAGE_OWNER, SI_PAGE_PERM, SI_PAGE_TAKEOWNERSHIP,
};
use windows::core::{HRESULT, Interface};

/// That of the messages.
fn title() -> &'static str {
    "Seguridad"
}

fn system_error(code: u32) -> String {
    std::io::Error::from_raw_os_error(code as i32).to_string()
}

/// The object of whoever calls, with a use of its own.
///
/// # Safety
/// It is null or one of those.
unsafe fn taken(information: *mut c_void) -> Option<ISecurityInformation> {
    // SAFETY: whoever calls guarantees it.
    unsafe { ISecurityInformation::from_raw_borrowed(&information).cloned() }
}

/// # Safety
/// As on Windows: `information` is an `ISecurityInformation`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateSecurityPage(information: *mut c_void) -> usize {
    // SAFETY: whoever calls guarantees it.
    let Some(information) = (unsafe { taken(information) }) else {
        return 0;
    };
    Shown::new(information).map_or(0, page::create)
}

/// Opens a window with only that page. Whether it could be shown.
///
/// # Safety
/// As on Windows: `information` is an `ISecurityInformation`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EditSecurity(owner: usize, information: *mut c_void) -> i32 {
    // SAFETY: whoever calls guarantees it.
    let Some(information) = (unsafe { taken(information) }) else {
        return 0;
    };
    let shown = Shown::new(information);
    shown.is_ok_and(|shown| page::show(owner, shown)) as i32
}

/// Opens directly the dialog that changes them. It says whether something has been saved.
///
/// # Safety
/// As on Windows: `information` is an `ISecurityInformation`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn EditSecurityAdvanced(
    owner: usize,
    information: *mut c_void,
    page: i32,
) -> HRESULT {
    // SAFETY: whoever calls guarantees it.
    let Some(information) = (unsafe { taken(information) }) else {
        return E_INVALIDARG;
    };
    // The upper half says which of the pages is opened first, and here all of it is in one.
    let known = [
        SI_PAGE_PERM,
        SI_PAGE_ADVPERM,
        SI_PAGE_OWNER,
        SI_PAGE_TAKEOWNERSHIP,
    ];
    if !known.iter().any(|one| one.0 == page & 0xFFFF) {
        return E_NOTIMPL;
    }
    match Shown::new(information) {
        Ok(shown) if shown.is_read_only => E_INVALIDARG,
        Ok(shown) => match rules::open(Window(owner), &shown) {
            true => S_OK,
            false => S_FALSE,
        },
        Err(error) => error.code(),
    }
}
