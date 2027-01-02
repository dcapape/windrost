//! User Account Control. The programs that the user opens do not have the rights of an
//! administrator. The ones that need them say so in their manifest, and then `CreateProcess` fails
//! with `ERROR_ELEVATION_REQUIRED`, as in Windows: it is `ShellExecute` that asks for them.
//!
//! Whoever gives them is `consent.exe`, which the kernel opens above all the others. This is both
//! sides of that conversation: the program that asks, and what `consent.exe` does before and after
//! asking the user.

use crate::environment;
use crate::file::{GetFullPathNameW, Handle, Request, open};
use crate::native::parameters;
use crate::overlapped::{Overlapped, ReadFile};
use crate::process::{ProcessInformation, StartupInfo, create_with};
use crate::pseudo::{
    Attributes, InitializeProcThreadAttributeList, PARENT_PROCESS, UpdateProcThreadAttribute,
};
use crate::service::{self, Client, Parts, Reader, Result};
use crate::text::wide;
use crate::volume::GetFinalPathNameByHandleW;
use crate::{FALSE, GetLastError, SetLastError, error, registry, security};
use alloc::string::String;
use alloc::vec::Vec;
use comun::keeper;
use comun::nt::{Status, file, integrity, rights};
use comun::user::Lock;
use core::ptr;

const ELEVATION_REQUIRED: u32 = 740;
const CANCELLED: u32 = 1223;

// --- What a program asks for ---

/// Reads whatever there is at a point of a file, which may be less than requested.
fn read(file: &Handle, offset: u64, count: usize) -> Option<Vec<u8>> {
    let (mut data, mut done) = (alloc::vec![0; count], 0);
    // SAFETY: the pointers are valid during the call.
    let read = unsafe {
        let at = &mut Overlapped::at(offset as i64);
        ReadFile(file.0, data.as_mut_ptr(), count as u32, &mut done, at)
    };
    data.truncate(done as usize);
    (read != FALSE).then_some(data)
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// The manifest of a program, without loading it: it is not known yet whether it can be opened.
/// Without a number, the first one, which is that of the program.
fn manifest(file: &Handle, wanted: Option<u32>) -> Option<Vec<u8>> {
    const HEADER: usize = 4096;
    const IS_FOLDER: u32 = 1 << 31;
    /// `RT_MANIFEST`.
    const MANIFEST: u32 = 24;
    const LARGEST: usize = 1 << 20;
    let start = read(file, 0, HEADER)?;
    let new = word(&start, 0x3C)? as u64;
    let header = read(file, new, HEADER)?;
    if !header.starts_with(b"PE\0\0") {
        return None;
    }
    let (count, optional) = (half(&header, 6)? as usize, half(&header, 20)? as usize);
    // The resources are the third thing of the list, which is after what differs between the two
    // sizes of program.
    let list = match half(&header, 24)? {
        0x20B => 24 + 112,
        _ => 24 + 96,
    };
    let resources = word(&header, list + 2 * 8).filter(|&at| at != 0)?;
    let read_at = |address: u32, size: usize| {
        let section = (0..count).find_map(|index| {
            let at = 24 + optional + index * 40;
            let (size, start) = (word(&header, at + 16)?, word(&header, at + 12)?);
            let inside = address.checked_sub(start).filter(|&inside| inside < size)?;
            Some(word(&header, at + 20)? as u64 + inside as u64)
        });
        read(file, section?, size)
    };
    // One level of the tree: the entry that is looked for, or the first one.
    let find = |at: u32, wanted: Option<u32>| {
        const MOST: usize = 4096;
        let address = resources.checked_add(at & !IS_FOLDER)?;
        let level = read_at(address, 16)?;
        let count = half(&level, 12)? as usize + half(&level, 14)? as usize;
        let entries = read_at(address.checked_add(16)?, count.min(MOST) * 8)?;
        let mut entries = entries.as_chunks::<8>().0.iter();
        let entry = entries.find(|entry| wanted.is_none_or(|id| word(&entry[..], 0) == Some(id)));
        word(entry?, 4)
    };
    let names = find(0, Some(MANIFEST)).filter(|at| at & IS_FOLDER != 0)?;
    let languages = find(names, wanted).filter(|at| at & IS_FOLDER != 0)?;
    let entry = find(languages, None).filter(|at| at & IS_FOLDER == 0)?;
    let entry = read_at(resources.checked_add(entry)?, 8)?;
    read_at(word(&entry, 0)?, (word(&entry, 4)? as usize).min(LARGEST))
}

fn text_of(manifest: &[u8]) -> String {
    match manifest {
        [0xFF, 0xFE, rest @ ..] => String::from_utf16_lossy(&registry::units(rest)),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(manifest).into_owned(),
    }
}

/// The text of the manifest of a program or of a DLL, or of a file that is a manifest. The path ends
/// in a null.
pub fn manifest_at(path: &[u16], wanted: Option<u32>) -> Option<String> {
    const LARGEST: usize = 1 << 20;
    let file = to_read(path)?;
    let found = match read(&file, 0, 2)?.starts_with(b"MZ") {
        true => manifest(&file, wanted),
        false => read(&file, 0, LARGEST),
    };
    found.map(|found| text_of(&found))
}

fn to_read(path: &[u16]) -> Option<Handle> {
    let request = Request {
        access: file::GENERIC_READ,
        attributes: 0,
        share: file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: the path ends in a null.
    let (file, _) = unsafe { open(path.as_ptr(), &request) }.ok()?;
    Some(file)
}

/// What a manifest asks for.
#[derive(Clone, Copy, Default, PartialEq)]
struct Wanted {
    /// All the rights that the user can have, who is an administrator.
    more: bool,
    /// `uiAccess`: that what it fakes reaches the windows of the administrators.
    any_window: bool,
}

fn wanted(manifest: &[u8]) -> Wanted {
    let text = text_of(manifest);
    let mut rest = &text[..];
    // What is commented out does not count.
    while let Some(at) = rest.find('<') {
        rest = &rest[at..];
        let end = match rest.starts_with("<!--") {
            true => "-->",
            false => ">",
        };
        let Some((tag, after)) = rest.split_once(end) else {
            return Wanted::default();
        };
        rest = after;
        let name = tag[1..].split([' ', '\t', '\r', '\n', '/']).next();
        let name = name.and_then(|name| name.rsplit(':').next());
        if name != Some("requestedExecutionLevel") {
            continue;
        }
        let value = |name: &str| {
            let rest = tag.split_once(name).map(|(_, value)| value);
            let value = rest.and_then(|value| value.trim_start().strip_prefix('='));
            let value = value.map_or("", str::trim_start);
            value.trim_start_matches(['"', '\''])
        };
        let level = value("level");
        return Wanted {
            more: ["requireAdministrator", "highestAvailable"]
                .iter()
                .any(|wanted| level.starts_with(wanted)),
            any_window: value("uiAccess").starts_with("true"),
        };
    }
    Wanted::default()
}

/// Whether that is where the programs of windrost are, which only an administrator can change. In Windows
/// the others need a signature besides; here, `uiAccess` is only for those.
fn is_of_system(path: &[u16]) -> bool {
    const FOLDER: &str = r"C:\Windows\System32\";
    let start = path.iter().map(|&unit| match u8::try_from(unit) {
        Ok(byte) => byte.to_ascii_lowercase(),
        Err(_) => 0,
    });
    let is_inside = path.len() > FOLDER.len();
    is_inside
        && start
            .zip(FOLDER.bytes())
            .all(|(a, b)| a == b.to_ascii_lowercase())
}

/// Whether a program needs more rights than those that it is going to have. `path` is not null
/// terminated.
pub fn is_required(path: &[u16], level: u32) -> bool {
    if level >= integrity::HIGH {
        return false;
    }
    let name: Vec<u16> = "__COMPAT_LAYER".encode_utf16().collect();
    let layer = environment::find(&name).unwrap_or_default();
    let has = |layers: &[u16], wanted: &str| {
        let layers = String::from_utf16_lossy(layers);
        layers
            .split_whitespace()
            .any(|layer| layer.eq_ignore_ascii_case(wanted))
    };
    if has(&layer, "RunAsInvoker") {
        return false;
    }
    // "Run this program as an administrator", in its properties.
    let chosen = registry::compatibility(path);
    if [&layer]
        .into_iter()
        .chain(&chosen)
        .any(|layers| has(layers, "RUNASADMIN") || has(layers, "RUNASHIGHEST"))
    {
        return true;
    }
    let can_have_windows = level < integrity::UI_ACCESS && is_of_system(path);
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let Some(file) = to_read(&path) else {
        return false;
    };
    let wanted = manifest(&file, None).map_or(Wanted::default(), |manifest| wanted(&manifest));
    wanted.more || wanted.any_window && can_have_windows
}

/// What `CreateProcess` returns then.
pub fn refuse() -> i32 {
    crate::fail(ELEVATION_REQUIRED)
}

// --- Asking for it ---

/// Opens a program with the rights of an administrator, if the user agrees. Without a program, it
/// is the first one in the line. `show` is that of its window. With `same_console` it writes where
/// the one that asks does, but nobody can write to it: any program can type in that console.
/// Returns the process, or zero.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosElevate(
    program: *const u16,
    line: *const u16,
    folder: *const u16,
    show: i32,
    same_console: i32,
) -> u64 {
    let (program, line, folder) = unsafe { (wide(program), wide(line), wide(folder)) };
    let asked = (|| {
        let program = match program {
            [] => crate::process::program_of(line).ok_or(error::FILE_NOT_FOUND)?,
            _ => full(program)?,
        };
        let line = match line {
            [] => [&[34], &program[..], &[34]].concat(),
            _ => line.to_vec(),
        };
        let folder = full(if folder.is_empty() { &[46] } else { folder })?;
        // SAFETY: those of the process are always there.
        let own = unsafe { &*parameters() };
        let standard = [own.standard_output, own.standard_error];
        let mut request = Parts::default()
            .text(&program)
            .text(&line)
            .text(&folder)
            .number(show as u16 as u64)
            .number((same_console != 0) as u64);
        for handle in standard {
            request = request.number(handle);
        }
        let answer = service::ask(keeper::CONSENT, request)?;
        Reader(&answer).number()
    })();
    asked.unwrap_or_else(|error| {
        SetLastError(error);
        0
    })
}

/// Whether this one already has them.
#[unsafe(no_mangle)]
pub extern "system" fn MiosIsElevated() -> i32 {
    (security::level() >= integrity::HIGH) as i32
}

fn full(path: &[u16]) -> Result<Vec<u16>> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut buffer = alloc::vec![0; 32768];
    // SAFETY: the path ends in a null, and what fits is stated.
    let size = unsafe {
        let room = buffer.len() as u32;
        GetFullPathNameW(path.as_ptr(), room, buffer.as_mut_ptr(), ptr::null_mut())
    };
    if size == 0 || size as usize >= buffer.len() {
        return Err(GetLastError());
    }
    buffer.truncate(size as usize);
    Ok(buffer)
}

// --- Giving it ---

/// Asks the user: about the program, its command line and the program that wants to open it.
/// Returns whether it can. If whoever asks is not an administrator there is a place for the
/// credentials of the one who has agreed.
type Decide = unsafe extern "system" fn(*const u16, *const u16, *const u16, *mut u64) -> i32;

static DECIDE: Lock<Option<Decide>> = Lock::new(None);

/// What `consent.exe` does. It only returns if it is not the one that the kernel has opened.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MiosServeElevation(decide: Decide) {
    *DECIDE.lock() = Some(decide);
    service::serve(keeper::CONSENT, serve);
}

fn terminated(text: &[u16]) -> Vec<u16> {
    text.iter().copied().chain([0]).collect()
}

fn serve(client: &Client, request: &mut Reader) -> Result<Parts> {
    let (program, line, folder) = (request.text()?, request.text()?, request.text()?);
    if [&program, &line, &folder]
        .iter()
        .any(|text| text.contains(&0))
    {
        return Err(error::INVALID_PARAMETER);
    }
    let show = request.number()? as u16;
    let same_console = request.number()? != 0;
    let output = [request.number()?, request.number()?];

    // While it is open like this nobody can change it, nor the folders where it is: what is opened
    // is what the user has seen.
    let held = Request {
        access: file::GENERIC_READ,
        attributes: 0,
        share: file::SHARE_READ,
        disposition: file::OPEN,
        options: file::NON_DIRECTORY_FILE,
    };
    // SAFETY: the path ends in a null.
    let opened = unsafe { open(terminated(&program).as_ptr(), &held) };
    let (file, _) = opened.map_err(to_error)?;
    let program = terminated(&real_path(&file)?);

    // Those of whoever asks, and not those of this program.
    let own = security::elevated(client.process.0).ok();
    // The on-screen keyboard: it does nothing that the keyboard does not, and the user is not asked. Whoever
    // is not an administrator has no credentials that are worth that, and is asked like with the others.
    let wanted = manifest(&file, None).map_or(Wanted::default(), |manifest| wanted(&manifest));
    let is_keyboard = wanted.any_window
        && !wanted.more
        && own.is_some()
        && is_of_system(&program)
        && security::level_of_process(client.process.0)? >= integrity::MEDIUM;

    let decide = (*DECIDE.lock()).ok_or(error::NOT_SUPPORTED)?;
    let line = terminated(&line);
    let asker = terminated(&client.path);
    let mut signed = 0;
    let place = match own {
        Some(_) => ptr::null_mut(),
        None => &raw mut signed,
    };
    // SAFETY: the texts end in a null, and the place is valid during the call.
    let agrees = is_keyboard
        || unsafe { decide(program.as_ptr(), line.as_ptr(), asker.as_ptr(), place) } != 0;
    let signed = (signed != 0).then(|| Handle(signed));
    if !agrees {
        return Err(CANCELLED);
    }
    let token = match own {
        Some(own) => own,
        // It fails if it is not an administrator either.
        None => security::elevated_of(&signed.ok_or(error::ACCESS_DENIED)?)?,
    };
    if is_keyboard {
        security::lower(&token, integrity::UI_ACCESS)?;
    }

    let process = create(
        client,
        &token,
        [&program, &line, &folder],
        show,
        same_console.then_some(output),
    )?;
    let access = rights::process::QUERY_LIMITED | rights::SYNCHRONIZE;
    Ok(Parts::default().number(client.give(&process, access)?))
}

fn to_error(status: Status) -> u32 {
    crate::finish(Err(status));
    GetLastError()
}

/// Where a file is, without the links that lead to it: they could be changed.
fn real_path(file: &Handle) -> Result<Vec<u16>> {
    let mut buffer = alloc::vec![0; 32768];
    // SAFETY: what fits is stated.
    let size = unsafe {
        let room = buffer.len() as u32;
        GetFinalPathNameByHandleW(file.0, buffer.as_mut_ptr(), room, 0)
    };
    if size == 0 || size as usize >= buffer.len() {
        return Err(GetLastError());
    }
    buffer.truncate(size as usize);
    // `\\?\`.
    let long: Vec<u16> = r"\\?\".encode_utf16().collect();
    Ok(match buffer.strip_prefix(&long[..]) {
        Some(rest) => rest.to_vec(),
        None => buffer,
    })
}

/// Opens it as if the one that has asked for it had. Its variables are not given: they would change
/// what the new one does without the user knowing.
fn create(
    client: &Client,
    token: &Handle,
    [program, line, folder]: [&[u16]; 3],
    show: u16,
    output: Option<[u64; 2]>,
) -> Result<Handle> {
    const USE_SHOW: u32 = 1;
    const NEW_CONSOLE: u32 = 0x10;
    const UNICODE_ENVIRONMENT: u32 = 0x400;
    const EXTENDED_STARTUP: u32 = 0x8_0000;
    const USE_STANDARD: u32 = 0x100;
    #[repr(C)]
    struct Extended {
        startup: StartupInfo,
        attributes: *mut Attributes,
    }
    let mut size = 0;
    // SAFETY: the first call only says how much room is needed, and everything lasts until the end.
    unsafe {
        InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size);
        let mut room = alloc::vec![0u64; size.div_ceil(8)];
        let attributes: *mut Attributes = room.as_mut_ptr().cast();
        let parent = client.process.0;
        let value = &raw const parent as u64;
        if InitializeProcThreadAttributeList(attributes, 1, 0, &mut size) == FALSE
            || UpdateProcThreadAttribute(
                attributes,
                0,
                PARENT_PROCESS,
                value,
                size_of::<u64>() as u64,
                0,
                0,
            ) == FALSE
        {
            return Err(GetLastError());
        }
        let mut startup: StartupInfo = core::mem::zeroed();
        startup.size = size_of::<Extended>() as u32;
        startup.flags = USE_STANDARD | USE_SHOW;
        startup.show[0] = show;
        // Handles of the one that has asked, which the new one gets from it. With its own console
        // it needs none.
        let [out, error] = output.unwrap_or_default();
        startup.standard = [0, out, error];
        let startup = Extended {
            startup,
            attributes,
        };
        let flags = match output {
            Some(_) => UNICODE_ENVIRONMENT | EXTENDED_STARTUP,
            None => UNICODE_ENVIRONMENT | EXTENDED_STARTUP | NEW_CONSOLE,
        };
        let variables = environment::of_token(token.0);
        let folder = terminated(folder);
        let mut created: ProcessInformation = core::mem::zeroed();
        let done = create_with(
            token.0,
            program.as_ptr(),
            line.as_ptr(),
            FALSE,
            flags,
            variables.as_ptr(),
            folder.as_ptr(),
            &startup.startup,
            &mut created,
        );
        if done == FALSE {
            return Err(GetLastError());
        }
        drop(Handle(created.thread));
        Ok(Handle(created.process))
    }
}
