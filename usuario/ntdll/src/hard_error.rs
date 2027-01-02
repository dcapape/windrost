//! The errors that a program cannot solve on its own: they are shown to whoever uses the machine,
//! who chooses what to do.

use crate::path::units;
use crate::peb;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{Status, UnicodeString};
use core::ffi::CStr;

/// What was chosen (`HARDERROR_RESPONSE`).
mod response {
    pub const NOTHING: u32 = 0;
    pub const ABORT: u32 = 2;
    pub const CANCEL: u32 = 3;
    pub const IGNORE: u32 = 4;
    pub const NO: u32 = 5;
    pub const OK: u32 = 6;
    pub const RETRY: u32 = 7;
    pub const YES: u32 = 8;
    pub const TRY_AGAIN: u32 = 9;
    pub const CONTINUE: u32 = 10;
}

const FAIL_CRITICAL_ERRORS: u32 = 1;
/// It is shown even if the program has asked for its errors not to be.
const OVERRIDE_ERROR_MODE: u32 = 0x1000_0000;
/// The text, the title, the options of `MessageBox` and how long to wait.
const SERVICE_NOTIFICATION: u32 = 0x5000_0018;
const ERROR_ICON: u32 = 0x10;
const WARNING_ICON: u32 = 0x30;
const INFORMATION_ICON: u32 = 0x40;

type Show = unsafe extern "system" fn(u64, *const u16, *const u16, u32) -> i32;

fn message_box() -> Option<Show> {
    const NAME: &CStr = c"MessageBoxW";
    let load = kernel32!("LoadLibraryW" as fn(*const u16) -> u64);
    let find = kernel32!("GetProcAddress" as fn(u64, *const u8) -> u64);
    let library: Vec<u16> = "user32.dll\0".encode_utf16().collect();
    // SAFETY: the names end in a zero, and the function is that one.
    unsafe {
        let library = load(library.as_ptr());
        if library == 0 {
            return None;
        }
        let found = find(library, NAME.as_ptr().cast());
        (found != 0).then(|| core::mem::transmute::<u64, Show>(found))
    }
}

/// What the system says about an error.
fn description(status: u32) -> String {
    const FROM_SYSTEM: u32 = 0x1000;
    const IGNORE_INSERTS: u32 = 0x200;
    let format = kernel32!("FormatMessageW" as fn(u32, u64, u32, u32, *mut u16, u32, u64) -> u32);
    let mut text = [0; 512];
    let error = crate::rtl::RtlNtStatusToDosError(Status(status));
    // SAFETY: there is room for that much.
    let written = unsafe {
        let flags = FROM_SYSTEM | IGNORE_INSERTS;
        format(flags, 0, error, 0, text.as_mut_ptr(), text.len() as u32, 0)
    };
    let text = String::from_utf16_lossy(&text[..written as usize]);
    alloc::format!("{}\n(0x{status:08X})", text.trim_end())
}

/// `parameters` are numbers, except for those that `strings` has set, which are `UNICODE_STRING`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtRaiseHardError(
    status: u32,
    count: u32,
    strings: u32,
    parameters: *const u64,
    options: u32,
    chosen: *mut u32,
) -> Status {
    const MOST: u32 = 4;
    /// Which buttons each option has. The one that shuts the computer down has none.
    const SHUTDOWN: u32 = 6;
    const DO_NOT_WAIT: u32 = 7;
    const BUTTONS: [u32; 9] = [2, 0, 1, 5, 4, 3, 0, 0, 6];
    let Some(&buttons) = BUTTONS.get(options as usize) else {
        return Status::INVALID_PARAMETER;
    };
    if count > MOST || count > 0 && parameters.is_null() {
        return Status::INVALID_PARAMETER;
    }
    if options == SHUTDOWN {
        // Windows stops with a blue screen. Here the computer restarts in an orderly way, if the
        // program has the privilege for it.
        const RESTART: u32 = 1;
        let status = unsafe { crate::syscalls::NtShutdownSystem(RESTART) };
        if status.is_success() {
            unsafe { *chosen = response::NOTHING };
        }
        return status;
    }
    let given: &[u64] = match count {
        0 => &[],
        // SAFETY: the caller guarantees it.
        _ => unsafe { core::slice::from_raw_parts(parameters, count as usize) },
    };
    let text_of = |index: usize| {
        let place = *given.get(index)?;
        // SAFETY: likewise.
        (strings >> index & 1 != 0)
            .then(|| String::from_utf16_lossy(units(unsafe { &*(place as *const UnicodeString) })))
    };
    let is_notice = status & !OVERRIDE_ERROR_MODE == SERVICE_NOTIFICATION & !OVERRIDE_ERROR_MODE;
    let mode = kernel32!("GetErrorMode" as fn() -> u32);
    // SAFETY: it has no requirements.
    let is_quiet = unsafe { mode() } & FAIL_CRITICAL_ERRORS != 0;
    if is_quiet && status & OVERRIDE_ERROR_MODE == 0 {
        unsafe { *chosen = response::NOTHING };
        return Status::SUCCESS;
    }
    let (text, title, style) = if is_notice {
        let style = given.get(2).map_or(0, |&style| style as u32);
        let (text, title) = (text_of(0), text_of(1));
        (text.unwrap_or_default(), title.unwrap_or_default(), style)
    } else {
        let mut text = description(status);
        for (index, number) in given.iter().enumerate() {
            text.push('\n');
            match text_of(index) {
                Some(more) => text.push_str(&more),
                None => text.push_str(&alloc::format!("0x{number:X}")),
            }
        }
        // SAFETY: the blocks of the process are always valid.
        let program = unsafe { units(&(*(*peb()).parameters).image_path) };
        let name = program.rsplit(|&unit| unit == b'\\' as u16).next();
        let title = String::from_utf16_lossy(name.unwrap_or_default());
        let icon = match status >> 30 {
            3 => ERROR_ICON,
            2 => WARNING_ICON,
            _ => INFORMATION_ICON,
        };
        (text, title, buttons | icon)
    };
    if options == DO_NOT_WAIT {
        return show_apart(text, title, style, chosen);
    }
    unsafe { ask(&text, &title, style, chosen) }
}

/// It is shown by `csrss.exe`, because this program may not have windows, or not be able to use them.
/// If it cannot be reached, as from a confined program, this one does.
unsafe fn ask(text: &str, title: &str, style: u32, chosen: *mut u32) -> Status {
    let (text, title) = (wide(text), wide(title));
    let answer = match crate::csr::show_notice(&text, &title, style, 0) {
        Ok(answer) => answer as i32,
        Err(_) => match message_box() {
            Some(show) => unsafe { show(0, text.as_ptr(), title.as_ptr(), style) },
            None => return Status::UNSUCCESSFUL,
        },
    };
    let answer = match answer {
        1 => response::OK,
        2 => response::CANCEL,
        3 => response::ABORT,
        4 => response::RETRY,
        5 => response::IGNORE,
        6 => response::YES,
        7 => response::NO,
        10 => response::TRY_AGAIN,
        11 => response::CONTINUE,
        _ => return Status::UNSUCCESSFUL,
    };
    unsafe { *chosen = answer };
    Status::SUCCESS
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// In another thread, without waiting for it.
fn show_apart(text: String, title: String, style: u32, chosen: *mut u32) -> Status {
    struct Notice {
        text: Vec<u16>,
        title: Vec<u16>,
        style: u32,
    }
    unsafe extern "system" fn run(notice: *mut Notice) -> u32 {
        // SAFETY: it is the one from below, which nobody else has.
        let notice = unsafe { alloc::boxed::Box::from_raw(notice) };
        let Notice { text, title, style } = &*notice;
        if crate::csr::show_notice(text, title, *style, 0).is_err()
            && let Some(show) = message_box()
        {
            unsafe { show(0, text.as_ptr(), title.as_ptr(), *style) };
        }
        0
    }
    let notice = alloc::boxed::Box::into_raw(alloc::boxed::Box::new(Notice {
        text: wide(&text),
        title: wide(&title),
        style,
    }));
    let start = kernel32!("CreateThread" as fn(u64, usize, u64, u64, u32, u64) -> u64);
    let close = kernel32!("CloseHandle" as fn(u64) -> i32);
    // SAFETY: the thread keeps the notice.
    unsafe {
        let thread = start(0, 0, run as *const () as u64, notice as u64, 0, 0);
        if thread == 0 {
            drop(alloc::boxed::Box::from_raw(notice));
            return Status::NO_MEMORY;
        }
        close(thread);
        *chosen = response::OK;
    }
    Status::SUCCESS
}
