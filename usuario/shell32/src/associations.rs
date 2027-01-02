//! Which programs open each type of file: those offered by "Open with" (`IAssocHandler`), the one
//! that is always used and what is answered to `AssocQueryStringW`.
//!
//! The user chooses it and it is stored in the registry, where Windows does. There is no list of
//! what each program can open, so all those with windows are offered.

use crate::data::files_in;
use crate::execute::{associated, class_command, launch, search};
use crate::info::{has_windows, launched};
use crate::items::Found;
use crate::lazy::lazy;
use crate::object::{Object, Table, query};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, E_NOTIMPL, S_FALSE, S_OK, paths};
use alloc::vec::Vec;
use core::ptr::{null, null_mut};
use core::sync::atomic::{AtomicUsize, Ordering::Relaxed};

const QUOTE: u16 = b'"' as u16;
const CURRENT_USER: u64 = 0xFFFF_FFFF_8000_0001;
const TEXT: u32 = 1;
/// Those that have been chosen for that type, from last to first.
const CHOSEN: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\FileExts\";
const MOST_CHOSEN: usize = 8;
/// Where `gestor` leaves the commands of what it installs.
const COMMANDS: &str = r"C:\Program Files\Gestor\bin\";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FindClose(search: u64) -> i32;
    fn FindFirstFileW(path: *const u16, target: *mut Found) -> u64;
    fn FindNextFileW(search: u64, target: *mut Found) -> i32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn RegSetKeyValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        kind: u32,
        data: *const u8,
        size: u32,
    ) -> u32;
}

lazy! { c"version.dll":
    fn GetFileVersionInfoSizeW(name: *const u16, handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(name: *const u16, handle: u32, size: u32, target: *mut u8) -> i32;
    fn VerQueryValueW(block: *const u8, path: *const u16, value: *mut *const u8, size: *mut u32) -> i32;
}

// --- The registry ---

fn read(path: &[u16], name: &str) -> Option<Vec<u16>> {
    read_from(CURRENT_USER, path, name)
}

/// A text of a class of files (`.txt`, `txtfile\DefaultIcon`…).
pub fn class_value(class: &[u16], name: &str) -> Option<Vec<u16>> {
    const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
    read_from(CLASSES, class, name)
}

fn read_from(root: u64, path: &[u16], name: &str) -> Option<Vec<u16>> {
    const TEXTS: u32 = 2;
    let (path, name) = (terminated(path), terminated(&wide(name)));
    let mut text = alloc::vec![0; 1024];
    let mut size = size_of_val(&text[..]) as u32;
    // SAFETY: the texts end in a null and the available room is stated.
    let status = unsafe {
        let (path, name, data) = (path.as_ptr(), name.as_ptr(), text.as_mut_ptr());
        RegGetValueW(root, path, name, TEXTS, null_mut(), data, &mut size)
    };
    let length = text.iter().position(|&c| c == 0)?;
    text.truncate(length);
    (status == 0 && length > 0).then_some(text)
}

fn write(path: &[u16], name: &str, text: &[u16]) -> bool {
    let (path, name, text) = (terminated(path), terminated(&wide(name)), terminated(text));
    let size = size_of_val(&text[..]) as u32;
    // SAFETY: the texts end in a null and their size is given.
    unsafe {
        let (path, name, data) = (path.as_ptr(), name.as_ptr(), text.as_ptr().cast());
        RegSetKeyValueW(CURRENT_USER, path, name, TEXT, data, size) == 0
    }
}

fn chosen_key(extension: &[u16]) -> Vec<u16> {
    [&wide(CHOSEN)[..], extension, &wide(r"\OpenWithList")].concat()
}

/// Each one has a letter, and `MRUList` puts them in order.
fn letter(at: usize) -> alloc::string::String {
    char::from(b'a' + at as u8).into()
}

fn chosen(extension: &[u16]) -> Vec<Vec<u16>> {
    let key = chosen_key(extension);
    let order = read(&key, "MRUList").unwrap_or_default();
    let letters = order.iter().take(MOST_CHOSEN);
    let names = letters.filter_map(|&c| char::from_u32(c as u32));
    names
        .filter_map(|name| read(&key, name.encode_utf8(&mut [0; 4])))
        .collect()
}

fn remember(extension: &[u16], program: &[u16]) {
    let mut programs = chosen(extension);
    programs.retain(|other| !same(other, program));
    programs.insert(0, program.to_vec());
    programs.truncate(MOST_CHOSEN);
    let key = chosen_key(extension);
    let mut order = Vec::new();
    for (at, program) in programs.iter().enumerate() {
        write(&key, &letter(at), program);
        order.extend(wide(&letter(at)));
    }
    write(&key, "MRUList", &order);
}

/// Makes files of that type always open with that program.
fn make_default(extension: &[u16], program: &[u16]) -> bool {
    let Some((_, letters)) = extension.split_first().filter(|(_, rest)| !rest.is_empty()) else {
        return false;
    };
    let classes = wide(r"Software\Classes\");
    let class = [letters, &wide("_auto_file")].concat();
    let command = [&classes[..], &class, &wide(r"\shell\open\command")].concat();
    let line = [&[QUOTE], program, &wide("\" \"%1\"")].concat();
    write(&command, "", &line) && write(&[&classes, extension].concat(), "", &class)
}

// --- The programs ---

/// The real program, if it is one of the launchers of `gestor`.
fn real(path: Vec<u16>) -> Vec<u16> {
    launched(&path).unwrap_or(path)
}

/// The program that a command line opens.
fn program_of(line: &[u16]) -> Option<Vec<u16>> {
    let name = match line {
        [QUOTE, rest @ ..] => rest.split(|&c| c == QUOTE).next()?,
        _ => line.split(|&c| c == b' ' as u16).next()?,
    };
    let is_whole = matches!(name, [_, COLON, ..]);
    let path = if is_whole {
        name.to_vec()
    } else {
        search(None, name)?
    };
    Some(real(path))
}

fn usual(extension: &[u16]) -> Option<Vec<u16>> {
    program_of(&associated(extension)?)
}

/// The notepad that would be used when typing "notepad", without going through that command.
pub fn notepad() -> Option<Vec<u16>> {
    let known = ["notepad0", "notepad"].map(wide);
    known.iter().find_map(|name| search(None, name)).map(real)
}

/// The player that comes with windrost, unless the user has removed it. Rustyard keeps it, and the only
/// command that it has for it is a `.cmd`.
pub fn media_player() -> Option<Vec<u16>> {
    // It is only installed for the user that windrost comes with.
    let path = wide(r"%LOCALAPPDATA%\rustyard\apps\playforge\PlayForge.exe");
    let path = crate::execute::expanded(&path);
    paths::exists(&path).then_some(path)
}

/// Whether it is a type of video or sound, or a list of them.
pub fn is_media(extension: &[u16]) -> bool {
    const KINDS: [&str; 37] = [
        ".3gp", ".aac", ".ac3", ".aif", ".aiff", ".amr", ".ape", ".asf", ".avi", ".divx", ".flac",
        ".flv", ".m2ts", ".m3u", ".m3u8", ".m4a", ".m4b", ".m4v", ".mka", ".mkv", ".mov", ".mp2",
        ".mp3", ".mp4", ".mpeg", ".mpg", ".mts", ".oga", ".ogg", ".ogv", ".opus", ".pls", ".vob",
        ".wav", ".webm", ".wma", ".wmv",
    ];
    KINDS.iter().any(|kind| same(extension, &wide(kind)))
}

/// The one that opens pictures, and videos if there is no player. It is always there.
pub const VIEWER: &str = r"C:\Windows\System32\viewer.exe";

/// Whether the viewer opens that type. They are those of `usuario/viewer/src/folder.rs`.
pub fn is_picture(extension: &[u16]) -> bool {
    const KINDS: [&str; 12] = [
        ".jpg", ".jpeg", ".jpe", ".jfif", ".png", ".apng", ".gif", ".bmp", ".dib", ".tif", ".tiff",
        ".ico",
    ];
    KINDS.iter().any(|kind| same(extension, &wide(kind)))
}

pub fn is_video(extension: &[u16]) -> bool {
    const KINDS: [&str; 7] = [".mp4", ".m4v", ".mov", ".3gp", ".mkv", ".webm", ".avi"];
    KINDS.iter().any(|kind| same(extension, &wide(kind)))
}

/// The browser for addresses and web pages, unless the registry names another one: our build of
/// Sanderling, if the user has installed it.
pub fn browser() -> Option<Vec<u16>> {
    // Not in `PATH`: whatever is in the current folder would go first.
    let path = [wide(COMMANDS), wide("sanderling.exe")].concat();
    paths::exists(&path).then(|| real(path))
}

/// Those the user has installed and that have windows.
fn installed() -> Vec<Vec<u16>> {
    const NOT_FOUND: u64 = u64::MAX;
    let (folder, mut found, mut programs) = (wide(COMMANDS), Found::new(), Vec::new());
    let pattern = terminated(&[&folder[..], &wide("*.exe")].concat());
    // SAFETY: the text ends in a null and the search is closed at the end.
    unsafe {
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == NOT_FOUND {
            return programs;
        }
        loop {
            programs.push(real([&folder[..], found.name()].concat()));
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
    programs.retain(|program| has_windows(program));
    programs
}

/// Those offered for a type, without repeats and with the usual one first. The recommended ones are
/// that one and those that have been chosen at some point.
fn programs(extension: &[u16], only_recommended: bool) -> Vec<Vec<u16>> {
    let mut all: Vec<_> = usual(extension).into_iter().collect();
    all.extend(chosen(extension));
    if is_picture(extension) || is_video(extension) {
        all.push(wide(VIEWER));
    }
    if all.is_empty() || !only_recommended {
        all.extend(notepad());
    }
    if !only_recommended {
        all.extend(installed());
    }
    let mut result: Vec<Vec<u16>> = Vec::new();
    for program in all {
        let is_new = !result.iter().any(|other| same(other, &program));
        // It may no longer be installed.
        if is_new && paths::exists(&program) {
            result.push(program);
        }
    }
    result
}

/// The name of a program: what it says itself or, if it says nothing, its file.
fn shown_name(program: &[u16]) -> Vec<u16> {
    described(program).unwrap_or_else(|| {
        let name = &program[paths::name_start(program)..];
        name[..paths::extension_start(name)].to_vec()
    })
}

fn described(program: &[u16]) -> Option<Vec<u16>> {
    let path = terminated(program);
    let (mut value, mut size) = (null(), 0);
    // SAFETY: the texts end in a null, and what is found is inside `block`.
    unsafe {
        let length = GetFileVersionInfoSizeW(path.as_ptr(), null_mut());
        let mut block = alloc::vec![0; length as usize];
        if length == 0 || GetFileVersionInfoW(path.as_ptr(), 0, length, block.as_mut_ptr()) == 0 {
            return None;
        }
        let languages = terminated(&wide(r"\VarFileInfo\Translation"));
        if VerQueryValueW(block.as_ptr(), languages.as_ptr(), &mut value, &mut size) == 0
            || size < 4
        {
            return None;
        }
        let [language, page] = value.cast::<[u16; 2]>().read_unaligned();
        let name = alloc::format!(r"\StringFileInfo\{language:04x}{page:04x}\FileDescription");
        let name = terminated(&wide(&name));
        if VerQueryValueW(block.as_ptr(), name.as_ptr(), &mut value, &mut size) == 0 {
            return None;
        }
        let text = units(value.cast());
        let end = text.iter().rposition(|&c| c != b' ' as u16)?;
        Some(text[..=end].to_vec())
    }
}

/// Opens it and remembers it for the next time. It is also used by the dialog for choosing a
/// program, which is in `comdlg32`. Without `open`, it only sets it for good.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn OpenWithProgram(
    program: *const u16,
    file: *const u16,
    open: i32,
    always: i32,
) -> i32 {
    let (program, file) = unsafe { (units(program), units(file)) };
    let extension = &file[paths::extension_start(file)..];
    if !extension.is_empty() {
        remember(extension, program);
        if always != 0 && !make_default(extension, program) {
            return E_FAIL;
        }
    }
    match open {
        0 => S_OK,
        _ => start(program, file),
    }
}

fn start(program: &[u16], file: &[u16]) -> i32 {
    const SHOW: i32 = 1;
    let line = [
        &[QUOTE],
        program,
        &[QUOTE, b' ' as u16, QUOTE],
        file,
        &[QUOTE],
    ]
    .concat();
    let folder = &file[..paths::name_start(file)];
    match launch(program, &line, folder, SHOW, true) {
        Ok(process) => {
            crate::execute::close(process);
            S_OK
        }
        Err(error) => (0x8007_0000 | error) as i32,
    }
}

// --- `IAssocHandler` ---

const HANDLER: u128 = 0xF04061AC_1659_4A3F_A954_775AA57FC083;
const HANDLER_LIST: u128 = 0x973810AE_9599_4B88_9E4D_6EE98C9552DA;

struct Choice {
    extension: Vec<u16>,
    program: Vec<u16>,
}

type Handler = Object<Choice>;

static HANDLER_TABLE: Table<10> = Table([
    handler_query as *const (),
    Handler::add_reference as *const (),
    Handler::release as *const (),
    handler_path as *const (),
    handler_name as *const (),
    handler_icon as *const (),
    handler_is_recommended as *const (),
    handler_make_default as *const (),
    handler_invoke as *const (),
    handler_invoker as *const (),
]);

unsafe extern "system" fn handler_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[HANDLER]) }
}

unsafe fn give(target: *mut *mut u16, text: &[u16]) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe { *target = allocated(text) };
    S_OK
}

unsafe extern "system" fn handler_path(this: u64, target: *mut *mut u16) -> i32 {
    unsafe { give(target, &Handler::at(this).data.program) }
}

unsafe extern "system" fn handler_name(this: u64, target: *mut *mut u16) -> i32 {
    unsafe { give(target, &shown_name(&Handler::at(this).data.program)) }
}

unsafe extern "system" fn handler_icon(this: u64, target: *mut *mut u16, index: *mut i32) -> i32 {
    unsafe {
        if !index.is_null() {
            *index = 0;
        }
        give(target, &Handler::at(this).data.program)
    }
}

unsafe extern "system" fn handler_is_recommended(this: u64) -> i32 {
    let Choice { extension, program } = unsafe { &Handler::at(this).data };
    let mut known = programs(extension, true).into_iter();
    match known.any(|other| same(&other, program)) {
        true => S_OK,
        false => S_FALSE,
    }
}

unsafe extern "system" fn handler_make_default(this: u64, _description: *const u16) -> i32 {
    let Choice { extension, program } = unsafe { &Handler::at(this).data };
    match make_default(extension, program) {
        true => S_OK,
        false => E_FAIL,
    }
}

unsafe extern "system" fn handler_invoke(this: u64, object: u64) -> i32 {
    let Choice { extension, program } = unsafe { &Handler::at(this).data };
    if object == 0 {
        return E_INVALIDARG;
    }
    let files = unsafe { files_in(object) };
    if files.is_empty() {
        return E_FAIL;
    }
    if !extension.is_empty() {
        remember(extension, program);
    }
    let mut results = files.iter().map(|file| start(program, file));
    results.find(|&status| status != S_OK).unwrap_or(S_OK)
}

unsafe extern "system" fn handler_invoker(_: u64, _object: u64, target: *mut u64) -> i32 {
    if !target.is_null() {
        unsafe { *target = 0 };
    }
    E_NOTIMPL
}

struct Choices {
    extension: Vec<u16>,
    programs: Vec<Vec<u16>>,
    next: AtomicUsize,
}

type List = Object<Choices>;

static LIST_TABLE: Table<4> = Table([
    list_query as *const (),
    List::add_reference as *const (),
    List::release as *const (),
    list_next as *const (),
]);

unsafe extern "system" fn list_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[HANDLER_LIST]) }
}

unsafe extern "system" fn list_next(
    this: u64,
    asked: u32,
    target: *mut u64,
    given: *mut u32,
) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let choices = unsafe { &List::at(this).data };
    let start = choices.next.load(Relaxed);
    let rest = choices.programs[start..].iter().take(asked as usize);
    let mut count = 0;
    for program in rest {
        let choice = Choice {
            extension: choices.extension.clone(),
            program: program.clone(),
        };
        unsafe { *target.add(count) = Handler::create(&HANDLER_TABLE, choice) };
        count += 1;
    }
    choices.next.store(start + count, Relaxed);
    if !given.is_null() {
        unsafe { *given = count as u32 };
    }
    if count == asked as usize {
        S_OK
    } else {
        S_FALSE
    }
}

/// The programs a type of file can be opened with.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHAssocEnumHandlers(
    extension: *const u16,
    filter: u32,
    target: *mut u64,
) -> i32 {
    const RECOMMENDED: u32 = 1;
    if target.is_null() {
        return E_INVALIDARG;
    }
    let extension = match extension.is_null() {
        true => Vec::new(),
        false => unsafe { units(extension) }.to_vec(),
    };
    let choices = Choices {
        programs: programs(&extension, filter & RECOMMENDED != 0),
        extension,
        next: AtomicUsize::new(0),
    };
    unsafe { *target = List::create(&LIST_TABLE, choices) };
    S_OK
}

// --- Preguntas ---

/// The class of an extension, or the one given.
pub fn class_of(name: &[u16]) -> Vec<u16> {
    match name.first() {
        Some(&c) if c == b'.' as u16 => class_value(name, "").unwrap_or(name.to_vec()),
        _ => name.to_vec(),
    }
}

/// For a type of file or a class, what it is opened with and what the registry says about it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn AssocQueryStringW(
    flags: u32,
    kind: u32,
    name: *const u16,
    extra: *const u16,
    target: *mut u16,
    size: *mut u32,
) -> i32 {
    const NO_ASSOCIATION: i32 = 0x8007_0483_u32 as i32;
    const TOO_SMALL: i32 = 0x8000_4003_u32 as i32;
    const BY_PROGRAM: u32 = 2;
    const COMMAND: u32 = 1;
    const PROGRAM: u32 = 2;
    const PROGRAM_NAME: u32 = 4;
    const CLASS_NAME: u32 = 3;
    const TIP: u32 = 11;
    const CONTENT: u32 = 14;
    const ICON: u32 = 15;
    const CLASS_ID: u32 = 20;
    if name.is_null() || size.is_null() {
        return E_INVALIDARG;
    }
    let (name, verb) = unsafe { (units(name), units(extra)) };
    if flags & BY_PROGRAM != 0 {
        return NO_ASSOCIATION;
    }
    let class = class_of(name);
    let inside = |more: &str| [&class[..], &wide(more)].concat();
    let line = match name.first() {
        // Print, edit… only if the class says how.
        _ if !(verb.is_empty() || same(verb, &wide("open"))) => class_value(
            &[&inside(r"\shell\")[..], verb, &wide(r"\command")].concat(),
            "",
        ),
        Some(&c) if c == b'.' as u16 => associated(name),
        _ => class_command(name),
    };
    let answer = line.and_then(|line| match kind {
        COMMAND => Some(line),
        PROGRAM => program_of(&line),
        PROGRAM_NAME => program_of(&line).map(|program| shown_name(&program)),
        _ => None,
    });
    let answer = answer.or_else(|| match kind {
        CLASS_NAME => class_value(&class, "FriendlyTypeName").or(class_value(&class, "")),
        TIP => class_value(&class, "InfoTip"),
        CONTENT => crate::mime::of_extension(name),
        ICON => class_value(&inside(r"\DefaultIcon"), ""),
        CLASS_ID => class_value(name, ""),
        _ => None,
    });
    let Some(answer) = answer else {
        return NO_ASSOCIATION;
    };
    unsafe {
        let room = *size as usize;
        *size = answer.len() as u32 + 1;
        if target.is_null() {
            return S_FALSE;
        }
        if room <= answer.len() {
            return TOO_SMALL;
        }
        put(target, &answer);
    }
    S_OK
}
