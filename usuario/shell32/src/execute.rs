//! Opening things like the explorer (`ShellExecute`): programs, command files and documents, with
//! the program the registry says or, if they are text, with the notepad. Internet addresses go to the
//! browser.

use crate::associations::{VIEWER, browser, is_media, is_picture, is_video, media_player, notepad};
use crate::explorer::choose_program;
use crate::items::{COMPUTER_NAME, Place, resolve};
use crate::more::open_folder;
use crate::text::*;
use crate::{bin, link, paths, property_sheet};
use alloc::vec::Vec;
use core::ptr::{null, null_mut};

const DIRECTORY: u32 = 0x10;
const INVALID_ATTRIBUTES: u32 = u32::MAX;
const QUOTE: u16 = b'"' as u16;

const FILE_NOT_FOUND: u32 = 2;
const INVALID_PARAMETER: u32 = 87;
const NO_ASSOCIATION: u32 = 1155;

/// `STARTUPINFOW`.
#[repr(C)]
#[derive(Default)]
pub struct Startup {
    size: u32,
    reserved: u64,
    desktop: u64,
    title: u64,
    place: [u32; 7],
    flags: u32,
    show: u16,
    extra_size: u16,
    extra: u64,
    standard: [u64; 3],
}

const _: () = assert!(size_of::<Startup>() == 104);

/// `PROCESS_INFORMATION`.
#[repr(C)]
#[derive(Default)]
pub struct Created {
    process: u64,
    thread: u64,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    pub fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        variables: u64,
        folder: *const u16,
        startup: *const Startup,
        result: *mut Created,
    ) -> i32;
    pub fn CreateProcessAsUserW(
        token: u64,
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        variables: u64,
        folder: *const u16,
        startup: *const Startup,
        result: *mut Created,
    ) -> i32;
    fn ExpandEnvironmentStringsW(text: *const u16, target: *mut u16, size: u32) -> u32;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn GetLastError() -> u32;
    fn RegGetValueW(
        key: u64,
        path: *const u16,
        name: *const u16,
        flags: u32,
        kind: *mut u32,
        data: *mut u16,
        size: *mut u32,
    ) -> u32;
    fn SearchPathW(
        folders: *const u16,
        name: *const u16,
        extension: *const u16,
        size: u32,
        target: *mut u16,
        name_part: *mut *mut u16,
    ) -> u32;
    fn MiosElevate(
        program: *const u16,
        line: *const u16,
        folder: *const u16,
        show: i32,
        same_console: i32,
    ) -> u64;
    fn MiosIsElevated() -> i32;
    fn SetLastError(error: u32);
}

/// `SHELLEXECUTEINFOW`.
#[repr(C)]
pub struct Information {
    size: u32,
    pub mask: u32,
    window: u64,
    pub verb: *const u16,
    pub file: *const u16,
    pub arguments: *const u16,
    pub folder: *const u16,
    show: i32,
    /// More than 32 if it went well; otherwise, one of the old errors.
    instance: u64,
    list: *const u8,
    class: u64,
    key: u64,
    hot_key: u32,
    icon: u64,
    pub process: u64,
}

const _: () = assert!(size_of::<Information>() == 112);

impl Information {
    pub fn new(window: u64, show: i32) -> Self {
        Self {
            size: size_of::<Self>() as u32,
            mask: 0,
            window,
            verb: null(),
            file: null(),
            arguments: null(),
            folder: null(),
            show,
            instance: 0,
            list: null(),
            class: 0,
            key: 0,
            hot_key: 0,
            icon: 0,
            process: 0,
        }
    }
}

type Result<T> = core::result::Result<T, u32>;

fn attributes(path: &[u16]) -> u32 {
    // SAFETY: the text ends in a null.
    unsafe { GetFileAttributesW(terminated(path).as_ptr()) }
}

pub fn expanded(text: &[u16]) -> Vec<u16> {
    let text = terminated(text);
    // SAFETY: the text ends in a null and how much fits is given.
    unsafe {
        let size = ExpandEnvironmentStringsW(text.as_ptr(), null_mut(), 0);
        let mut target = alloc::vec![0; size as usize];
        ExpandEnvironmentStringsW(text.as_ptr(), target.as_mut_ptr(), size);
        target.pop();
        target
    }
}

/// Searches for a file where a command line would. Without folders, in those of `PATH`.
pub fn search(folders: Option<&[u16]>, name: &[u16]) -> Option<Vec<u16>> {
    let (folders, name) = (folders.map(terminated), terminated(name));
    let folders = folders.as_ref().map_or(null(), |folders| folders.as_ptr());
    [".exe", ".com", ".bat", ".cmd"]
        .iter()
        .find_map(|extension| {
            let extension = terminated(&wide(extension));
            let mut target = alloc::vec![0; 1024];
            let (size, none) = (target.len() as u32, null_mut());
            // SAFETY: the texts end in a null and the available room is stated.
            let length = unsafe {
                let (name, extension) = (name.as_ptr(), extension.as_ptr());
                SearchPathW(folders, name, extension, size, target.as_mut_ptr(), none)
            };
            if !(1..size).contains(&length) {
                return None;
            }
            target.truncate(length as usize);
            Some(target)
        })
}

/// Finds what has to be opened. The folder it is going to be opened in is checked first.
fn locate(name: &[u16], folder: &[u16]) -> Result<Vec<u16>> {
    if attributes(name) & DIRECTORY != 0 && attributes(name) != INVALID_ATTRIBUTES {
        return Ok(name.to_vec());
    }
    let there = (!folder.is_empty())
        .then(|| search(Some(folder), name))
        .flatten();
    if let Some(path) = there.or_else(|| search(None, name)) {
        return Ok(path);
    }
    // `SearchPathW` assumes that a name without an extension lacks it.
    if attributes(name) != INVALID_ATTRIBUTES {
        return Ok(name.to_vec());
    }
    // Addresses, such as `https:`, are not files: they lack the program.
    Err(match scheme(name) {
        Some(_) => NO_ASSOCIATION,
        None => FILE_NOT_FOUND,
    })
}

/// What an address starts with, such as `https`. A single letter is a disk.
fn scheme(name: &[u16]) -> Option<&[u16]> {
    let scheme = &name[..name.iter().position(|&c| c == COLON)?];
    let is_part = |&c: &u16| {
        let others = [b'-', b'+', b'.'].map(u16::from);
        is_letter(c) || others.contains(&c) || (b'0' as u16..=b'9' as u16).contains(&c)
    };
    (scheme.len() > 1 && is_letter(scheme[0]) && scheme.iter().all(is_part)).then_some(scheme)
}

/// Whether a class of the registry is for addresses. Those of files do not open them.
fn is_protocol(class: &[u16]) -> bool {
    const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
    const ANY: u32 = 0xFFFF;
    let (class, name) = (terminated(class), terminated(&wide("URL Protocol")));
    // SAFETY: the texts end in a null, and only whether the value is there is asked.
    unsafe {
        let (class, name, none) = (class.as_ptr(), name.as_ptr(), null_mut());
        RegGetValueW(CLASSES, class, name, ANY, null_mut(), null_mut(), none) == 0
    }
}

fn is_web(scheme: &[u16]) -> bool {
    ["http", "https"].iter().any(|web| same(scheme, &wide(web)))
}

/// The pages of the Windows settings: Windrost Update is that of the updates, and the settings window
/// has the rest. What the registry says does not count, or any program could take their place.
const SETTINGS: &str = "ms-settings:";
const UPDATES: &str = "ms-settings:windowsupdate";

/// The command line that opens an address.
fn address_command(address: &[u16]) -> Option<Vec<u16>> {
    let scheme = scheme(address)?;
    if starts_with(address, UPDATES) {
        return Some(wide(r#""C:\Windows\System32\windrost-update.exe""#));
    }
    let is_settings = starts_with(address, SETTINGS);
    if !is_settings && !is_web(scheme) && !is_protocol(scheme) {
        return None;
    }
    // Whoever wrote the address must not be able to add options for the program: neither with
    // quotes nor with a bar in front of the one that closes.
    let bars = address.iter().rev().take_while(|&&c| c == b'\\' as u16);
    let (start, bars) = address.split_at(address.len() - bars.count());
    let mut safe = Vec::with_capacity(address.len());
    for &c in start {
        match c {
            QUOTE => safe.extend(wide("%22")),
            _ => safe.push(c),
        }
    }
    bars.iter().for_each(|_| safe.extend(wide("%5C")));
    let line = match is_settings {
        true => wide(r#""C:\Windows\configuracion.exe" "%1""#),
        false => class_command(scheme)?,
    };
    Some(filled(&line, &safe, &[]))
}

/// The command line of the browser, if there is one.
fn browser_command() -> Option<Vec<u16>> {
    Some([&[QUOTE], &browser()?[..], &wide("\" \"%1\"")].concat())
}

/// The main text of a key of `HKEY_CLASSES_ROOT`, if it is not empty.
fn class_text(key: &[u16]) -> Option<Vec<u16>> {
    const CLASSES: u64 = 0xFFFF_FFFF_8000_0000;
    /// Also those with variables, which are expanded automatically.
    const TEXTS: u32 = 2;
    let mut text = alloc::vec![0; 1024];
    let mut size = size_of_val(&text[..]) as u32;
    let key = terminated(key);
    // SAFETY: the text ends in a null and how much fits is given.
    let status = unsafe {
        let data = text.as_mut_ptr();
        RegGetValueW(
            CLASSES,
            key.as_ptr(),
            null(),
            TEXTS,
            null_mut(),
            data,
            &mut size,
        )
    };
    let length = text.iter().position(|&c| c == 0)?;
    text.truncate(length);
    (status == 0 && length > 0).then_some(text)
}

/// The command line of a class of files or of addresses.
pub fn class_command(class: &[u16]) -> Option<Vec<u16>> {
    let own = class_text(&[class, &wide(r"\shell\open\command")].concat());
    own.or_else(|| is_web(class).then(browser_command).flatten())
}

/// The command line to open files with that extension, with "%1" where the path goes.
pub fn associated(extension: &[u16]) -> Option<Vec<u16>> {
    let of_class = class_text(extension).and_then(|class| class_command(&class));
    of_class.or_else(|| class_command(extension)).or_else(|| {
        if same(extension, &wide(".reg")) {
            return Some(wide(r#""C:\Windows\regedit.exe" "%1""#));
        }
        if same(extension, &wide(".msi")) {
            return Some(wide(r#""C:\Windows\System32\msiexec.exe" /i "%1""#));
        }
        if same(extension, &wide(".msp")) {
            return Some(wide(r#""C:\Windows\System32\msiexec.exe" /p "%1""#));
        }
        if same(extension, &wide(".msc")) {
            return Some(wide(r#""C:\Windows\System32\mmc.exe" "%1" %*"#));
        }
        if is_media(extension)
            && let Some(player) = media_player()
        {
            return Some([&[QUOTE], &player[..], &wide("\" \"%1\"")].concat());
        }
        if is_picture(extension) || is_video(extension) {
            return Some([&[QUOTE], &wide(VIEWER)[..], &wide("\" \"%1\"")].concat());
        }
        if same(extension, &wide(".wav")) {
            return Some(wide(r#""C:\Windows\System32\player.exe" "%1""#));
        }
        let fonts = [".ttf", ".otf", ".ttc", ".otc"];
        if fonts.iter().any(|kind| same(extension, &wide(kind))) {
            return Some(wide(r#""C:\Windows\System32\fontview.exe" "%1""#));
        }
        let pages = [".htm", ".html", ".xht", ".xhtml"];
        if pages.iter().any(|kind| same(extension, &wide(kind))) {
            return browser_command();
        }
        let texts = [".txt", ".log", ".ini"];
        let is_text = texts.iter().any(|kind| same(extension, &wide(kind)));
        let notepad = is_text.then(notepad).flatten()?;
        Some([&[QUOTE], &notepad[..], &wide("\" \"%1\"")].concat())
    })
}

/// Puts the path and the arguments in their place.
fn filled(line: &[u16], path: &[u16], arguments: &[u16]) -> Vec<u16> {
    let (mut result, mut rest, mut placed) = (Vec::new(), line.iter(), false);
    while let Some(&c) = rest.next() {
        if c != b'%' as u16 {
            result.push(c);
            continue;
        }
        match rest.next().map(|&c| c as u8) {
            Some(b'1' | b'l' | b'L' | b'v' | b'V') => {
                placed = true;
                result.extend(path);
            }
            Some(b'*') => result.extend(arguments),
            Some(b'%') => result.push(c),
            // The rest are for things that do not exist.
            _ => {}
        }
    }
    if !placed {
        result.extend([&wide(" \"")[..], path, &[QUOTE]].concat());
    }
    result
}

/// The program and the command line a file is opened with. Without a program, it is the first one
/// in the line.
fn command(path: &[u16], arguments: &[u16]) -> Result<(Vec<u16>, Vec<u16>)> {
    let mut line = [&[QUOTE], path, &[QUOTE]].concat();
    if !arguments.is_empty() {
        line.push(b' ' as u16);
        line.extend(arguments);
    }
    let extension = &path[paths::extension_start(path)..];
    let is_any = |kinds: [&str; 2]| kinds.iter().any(|kind| same(extension, &wide(kind)));
    if is_any([".exe", ".com"]) {
        Ok((path.to_vec(), line))
    } else if is_any([".bat", ".cmd"]) {
        let interpreter = wide(r"C:\Windows\System32\cmd.exe");
        // The outer quotes are removed by the interpreter.
        let line = [&wide("cmd.exe /c \"")[..], &line, &[QUOTE]].concat();
        Ok((interpreter, line))
    } else {
        let line = associated(extension).ok_or(NO_ASSOCIATION)?;
        Ok((Vec::new(), filled(&line, path, arguments)))
    }
}

/// The same as `launch`, with the rights of an administrator: the user is asked. It never has the
/// console of whoever opens it.
fn elevate(program: &[u16], line: &[u16], folder: &[u16], show: i32) -> Result<u64> {
    let [program, line, folder] = [program, line, folder].map(terminated);
    // SAFETY: the texts end in a null.
    unsafe {
        match MiosElevate(program.as_ptr(), line.as_ptr(), folder.as_ptr(), show, 0) {
            0 => Err(GetLastError()),
            process => Ok(process),
        }
    }
}

/// Opens a program and returns the process, which has to be closed. If it is not said which one, it
/// is the first one in the line. If it is a console one, it can have its own. If it needs the
/// rights of an administrator, they are asked for.
pub fn launch(
    program: &[u16],
    line: &[u16],
    folder: &[u16],
    show: i32,
    own_console: bool,
) -> Result<u64> {
    const ELEVATION_REQUIRED: u32 = 740;
    match launch_as_is(program, line, folder, show, own_console) {
        Err(ELEVATION_REQUIRED) => elevate(program, line, folder, show),
        result => result,
    }
}

fn launch_as_is(
    program: &[u16],
    line: &[u16],
    folder: &[u16],
    show: i32,
    own_console: bool,
) -> Result<u64> {
    const USE_SHOW: u32 = 1;
    const NEW_CONSOLE: u32 = 0x10;
    let flags = if own_console { NEW_CONSOLE } else { 0 };
    let program = (!program.is_empty()).then(|| terminated(program));
    let mut line = terminated(line);
    let folder = (!folder.is_empty()).then(|| terminated(folder));
    let startup = Startup {
        size: size_of::<Startup>() as u32,
        flags: USE_SHOW,
        show: show as u16,
        ..Startup::default()
    };
    let mut created = Created::default();
    // SAFETY: the texts end in a null and everything lasts until the end of the call.
    unsafe {
        let folder = folder.as_ref().map_or(null(), |folder| folder.as_ptr());
        let program = program.as_ref().map_or(null(), |program| program.as_ptr());
        let line = line.as_mut_ptr();
        if CreateProcessW(
            program,
            line,
            0,
            0,
            0,
            flags,
            0,
            folder,
            &startup,
            &mut created,
        ) == 0
        {
            return Err(GetLastError());
        }
        CloseHandle(created.thread);
    }
    Ok(created.process)
}

/// Releases a process opened here.
pub fn close(process: u64) {
    if process != 0 {
        // SAFETY: it belongs to whoever opened it.
        unsafe { CloseHandle(process) };
    }
}

/// What a command from a file's menu does.
pub fn open_file(window: u64, verb: &str, file: &[u16]) -> Result<()> {
    let folder = terminated(&file[..paths::name_start(file)]);
    let (verb, file) = (terminated(&wide(verb)), terminated(file));
    let information = Information {
        verb: verb.as_ptr(),
        file: file.as_ptr(),
        folder: folder.as_ptr(),
        ..Information::new(window, 1)
    };
    // SAFETY: the texts end in a null.
    unsafe { open(&information) }.map(close)
}

/// Opens it and returns the process, which has to be closed, or zero if none was needed.
unsafe fn open(information: &Information) -> Result<u64> {
    const BY_LIST: u32 = 4;
    const EXPAND: u32 = 0x200;
    const SILENT: u32 = 0x400;
    /// Console programs go in a new one, unless otherwise requested.
    const SAME_CONSOLE: u32 = 0x8000;
    const SHOW_NORMAL: i32 = 1;
    let verb = unsafe { units(information.verb) };
    let chooses = same(&wide("openas"), verb);
    // SAFETY: it has no requirements.
    let elevates = same(&wide("runas"), verb) && unsafe { MiosIsElevated() } == 0;
    let known = ["", "open", "explore", "runas"].map(wide);
    let properties = same(&wide("properties"), verb);
    if !chooses && !properties && !known.iter().any(|known| same(known, verb)) {
        return Err(NO_ASSOCIATION);
    }
    let text = |text: *const u16| {
        let text = unsafe { units(text) };
        match information.mask & EXPAND {
            0 => text.to_vec(),
            _ => expanded(text),
        }
    };
    let (mut name, mut folder) = (text(information.file), text(information.folder));
    if information.mask & BY_LIST != 0
        && let Some(place) = unsafe { resolve(information.list.cast()) }
    {
        name = match place {
            Place::Path(path) => path,
            _ if properties => return Err(NO_ASSOCIATION),
            // They open in the same window as a folder.
            Place::Desktop => crate::items::desktop(),
            Place::Computer => return open_folder(&wide(COMPUTER_NAME), information.show),
            Place::Bin => return open_folder(&wide(bin::PARSING_NAME), information.show),
        };
    }
    if let [QUOTE, inside @ .., QUOTE] = &name[..] {
        name = inside.to_vec();
    }
    if name.is_empty() {
        name = folder.clone();
    }
    let shell = name.starts_with(&[COLON, COLON]) || starts_with(&name, "shell:");
    if name.is_empty() || shell {
        return open_folder(&name, information.show);
    }
    let choose = |path: &[u16]| {
        let path = terminated(path);
        // SAFETY: the text ends in a null.
        match unsafe { choose_program(information.window, path.as_ptr(), 0) } {
            0 => Ok(0),
            status => Err(status as u32 & 0xFFFF),
        }
    };
    if chooses {
        return choose(&name);
    }
    if !properties
        && attributes(&name) == INVALID_ATTRIBUTES
        && let Some(line) = address_command(&name)
    {
        return launch(&[], &line, &folder, information.show, true);
    }
    let mut path = locate(&name, &folder)?;
    if properties {
        return match property_sheet::open(&[crate::operation::full(&path)?]) {
            true => Ok(0),
            false => Err(FILE_NOT_FOUND),
        };
    }
    let (mut arguments, mut show) = (text(information.arguments), information.show);
    if link::is_link(&path) {
        let link = link::load(&path).map_err(|status| status as u32 & 0xFFFF)?;
        let start = expanded(&link.folder);
        path = locate(&link::target(&link, &path), &start)?;
        let own = expanded(&link.arguments);
        let space = !own.is_empty() && !arguments.is_empty();
        let space = if space { &[b' ' as u16][..] } else { &[] };
        arguments = [&own[..], space, &arguments[..]].concat();
        if folder.is_empty() && attributes(&start) & DIRECTORY != 0 {
            folder = start;
        }
        if show == SHOW_NORMAL {
            show = link.show;
        }
    }
    let is_file = attributes(&path) & DIRECTORY == 0;
    if !is_file {
        let own = class_command(&wide("Directory"));
        // An explorer that has been installed goes first.
        return match own {
            Some(line) => {
                let line = filled(&line, &path, &[]);
                launch(&[], &line, &folder, show, false)
            }
            None => open_folder(&crate::operation::full(&path)?, show),
        };
    }
    let (program, line) = match command(&path, &arguments) {
        Err(NO_ASSOCIATION) if is_file && information.mask & SILENT == 0 => {
            // Whoever asks for it has already finished: the user not choosing any is not a failure.
            return choose(&path).or(Ok(0));
        }
        command => command?,
    };
    if elevates {
        return elevate(&program, &line, &folder, show);
    }
    let own_console = information.mask & SAME_CONSOLE == 0;
    launch(&program, &line, &folder, show, own_console)
}

/// If it is not known what to open a file with, the user is asked. The other failures are only
/// returned: no message is shown, even if silence is not requested.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteExW(information: *mut Information) -> i32 {
    const KEEP_PROCESS: u32 = 0x40;
    const DONE: u64 = 42;
    let valid = unsafe {
        information
            .as_mut()
            .filter(|information| information.size as usize == size_of::<Information>())
    };
    let Some(information) = valid else {
        // SAFETY: it has no requirements.
        unsafe { SetLastError(INVALID_PARAMETER) };
        return 0;
    };
    information.process = 0;
    match unsafe { open(information) } {
        Ok(process) => {
            information.instance = DONE;
            if information.mask & KEEP_PROCESS != 0 {
                information.process = process;
            } else {
                close(process);
            }
            1
        }
        Err(error) => {
            information.instance = match error {
                NO_ASSOCIATION => 31,
                1..=32 => error as u64,
                _ => 0,
            };
            // SAFETY: it has no requirements.
            unsafe { SetLastError(error) };
            0
        }
    }
}

/// Returns more than 32 if it went well.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellExecuteW(
    window: u64,
    verb: *const u16,
    file: *const u16,
    arguments: *const u16,
    folder: *const u16,
    show: i32,
) -> u64 {
    let mut information = Information {
        verb,
        file,
        arguments,
        folder,
        ..Information::new(window, show)
    };
    unsafe { ShellExecuteExW(&mut information) };
    information.instance
}
