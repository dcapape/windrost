//! The languages in which programs show their texts: those the user prefers, in order, and those a
//! program chooses for itself or for one of its threads. The formats of dates and numbers are
//! something else (`locale.rs`).

use crate::locale::Language;
use crate::registry::{read_languages, save_languages};
use crate::text::{copy_text, wide};
use crate::thread::GetCurrentThreadId;
use crate::{Bool, TRUE, error, fail};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use comun::user::Lock;

type Names = Vec<String>;

/// Read once: a program that is already open stays in the language it started in, as in Windows.
static USER: Lock<Option<Names>> = Lock::new(None);
static PROCESS: Lock<Names> = Lock::new(Vec::new());
/// Of each thread that has chosen.
static THREADS: Lock<Vec<(u32, Names)>> = Lock::new(Vec::new());

/// The one that every program has, for when it does not have the others.
const COMMON: Language = Language::English;

/// What `MAKELANGID` puts together: the language goes in the first bits.
const LANGUAGE_BITS: u16 = 0x3FF;

/// Those of the system, which are also those of who has not chosen.
fn of_system() -> Names {
    [Language::SYSTEM, COMMON]
        .map(|one| one.name().to_string())
        .into()
}

fn of_user() -> Names {
    let mut user = USER.lock();
    let known = || {
        let mut names = read_languages();
        names.retain(|name| Language::by_name(name).is_some());
        if names.is_empty() { of_system() } else { names }
    };
    user.get_or_insert_with(known).clone()
}

fn of_process() -> Names {
    PROCESS.lock().clone()
}

fn of_thread() -> Names {
    let own = GetCurrentThreadId();
    let threads = THREADS.lock();
    let found = threads.iter().find(|(thread, _)| *thread == own);
    found.map(|(_, names)| names.clone()).unwrap_or_default()
}

/// The number of a language, which without a country only has that of the language.
fn number(name: &str) -> u16 {
    let number = Language::by_name(name).map_or(0, Language::number) as u16;
    match name.contains('-') {
        true => number,
        false => number & LANGUAGE_BITS,
    }
}

/// Those to look for, from the first to the last one, without repeating any.
fn in_use() -> Names {
    let mut all = Names::new();
    for name in [of_thread(), of_process(), of_user()].into_iter().flatten() {
        if !all.contains(&name) {
            all.push(name);
        }
    }
    all
}

/// Behind each one goes the language without its country, which is what other countries have.
fn with_neutral(names: Names) -> Names {
    let mut all = Names::new();
    for name in names {
        let neutral = name.split('-').next().unwrap_or_default().to_string();
        for name in [name, neutral] {
            if !all.contains(&name) {
                all.push(name);
            }
        }
    }
    all
}

/// The folders where the texts of a program may be.
pub fn folders() -> Names {
    let mut all = in_use();
    all.push(COMMON.name().to_string());
    with_neutral(all)
}

/// Whether the texts of windrost itself, which are only in two languages, are given in Spanish.
pub fn is_spanish() -> bool {
    in_use().first().is_some_and(|name| name.starts_with("es"))
}

/// And the numbers those texts have inside a file.
pub fn numbers() -> Vec<u16> {
    in_use().iter().map(|name| number(name)).collect()
}

// --- The functions ---

const BY_NUMBER: u32 = 4;
const BY_NAME: u32 = 8;

/// The texts one after the other, with an empty one at the end. The size, with everything, goes
/// into `size`.
unsafe fn deliver(
    names: &[String],
    flags: u32,
    count: *mut u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    if size.is_null() || flags & BY_NUMBER != 0 && flags & BY_NAME != 0 {
        return fail(error::INVALID_PARAMETER);
    }
    let mut list: Vec<u16> = Vec::new();
    for name in names {
        match flags & BY_NUMBER {
            0 => list.extend(name.encode_utf16()),
            _ => list.extend(alloc::format!("{:04X}", number(name)).encode_utf16()),
        }
        list.push(0);
    }
    if list.is_empty() {
        list.push(0);
    }
    let needed = list.len() as u32 + 1;
    // SAFETY: whoever calls gives the size of the room.
    unsafe {
        if !count.is_null() {
            *count = names.len() as u32;
        }
        let room = size.replace(needed);
        if target.is_null() && room == 0 {
            return TRUE;
        }
        if target.is_null() || room < needed {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        copy_text(&list, target, room);
    }
    TRUE
}

macro_rules! lists {
    ($($name:ident $from:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            flags: u32,
            count: *mut u32,
            target: *mut u16,
            size: *mut u32,
        ) -> Bool {
            unsafe { deliver(&$from(), flags, count, target, size) }
        }
    )* };
}

lists! {
    GetUserPreferredUILanguages of_user
    GetSystemPreferredUILanguages of_system
    GetProcessPreferredUILanguages of_process
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetThreadPreferredUILanguages(
    flags: u32,
    count: *mut u32,
    target: *mut u16,
    size: *mut u32,
) -> Bool {
    const WITH_SYSTEM: u32 = 0x10;
    const WITH_USER: u32 = 0x20;
    const ONLY_THREAD: u32 = 0x40;
    let mut names = of_thread();
    if flags & ONLY_THREAD == 0 {
        if flags & WITH_USER != 0 || names.is_empty() {
            names = in_use();
        }
        if flags & WITH_SYSTEM != 0 {
            names.extend(of_system());
        }
        if flags & (WITH_SYSTEM | WITH_USER) != 0 {
            names = with_neutral(names);
        }
    }
    unsafe { deliver(&names, flags, count, target, size) }
}

/// A list like those that are delivered, with what is known of it.
unsafe fn received(flags: u32, languages: *const u16) -> Names {
    let mut names = Names::new();
    let mut at = languages;
    // SAFETY: whoever calls ends the list in an empty text.
    unsafe {
        while !at.is_null() && *at != 0 {
            let text = wide(at);
            at = at.add(text.len() + 1);
            let text = String::from_utf16_lossy(text);
            let name = match flags & BY_NUMBER {
                0 => Language::by_name(&text).map(|_| text),
                _ => {
                    let number = u32::from_str_radix(&text, 16).ok();
                    let language = number.and_then(Language::by_number);
                    language.map(|language| language.name().to_string())
                }
            };
            names.extend(name);
        }
    }
    names
}

fn set_thread(names: Names) {
    let own = GetCurrentThreadId();
    let mut threads = THREADS.lock();
    threads.retain(|(thread, _)| *thread != own);
    if !names.is_empty() {
        threads.push((own, names));
    }
}

fn set_process(names: Names) {
    *PROCESS.lock() = names;
}

macro_rules! choose {
    ($($name:ident $set:ident)*) => { $(
        /// Without a list it goes back to that of the user.
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $name(
            flags: u32,
            languages: *const u16,
            count: *mut u32,
        ) -> Bool {
            // The others only leave out languages that the console could not draw.
            let is_list = !languages.is_null() || flags & !(BY_NUMBER | BY_NAME) == 0;
            unsafe {
                let names = received(flags, languages);
                if !count.is_null() {
                    *count = names.len() as u32;
                }
                if is_list {
                    $set(names);
                }
            }
            TRUE
        }
    )* };
}

choose! {
    SetThreadPreferredUILanguages set_thread
    SetProcessPreferredUILanguages set_process
}

fn first(names: &[String]) -> u16 {
    names.first().map_or(0, |name| number(name))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadUILanguage() -> u16 {
    first(&in_use())
}

#[unsafe(no_mangle)]
pub extern "system" fn GetUserDefaultUILanguage() -> u16 {
    first(&of_user())
}

#[unsafe(no_mangle)]
pub extern "system" fn GetSystemDefaultUILanguage() -> u16 {
    Language::SYSTEM.number() as u16
}

/// Zero goes back to that of the user.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadUILanguage(language: u16) -> u16 {
    let known = Language::by_number(language.into());
    if language == 0 {
        set_thread(Names::new());
    } else if let Some(known) = known {
        set_thread([known.name().to_string()].into());
    }
    GetThreadUILanguage()
}

/// Chooses those of the user, by name and in order. In Windows only its own settings can do it, so
/// this one has a name of its own.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosSetUserLanguages(languages: *const u16) -> Bool {
    let names = unsafe { received(BY_NAME, languages) };
    if names.is_empty() {
        return fail(error::INVALID_PARAMETER);
    }
    match save_languages(&names) {
        Ok(()) => {
            *USER.lock() = Some(names);
            TRUE
        }
        Err(error) => fail(error),
    }
}
