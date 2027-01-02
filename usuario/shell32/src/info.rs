//! How a file is shown: its name, its type, its attributes and its icon.

use crate::icons::{self, Picture};
use crate::items::{Place, resolve};
use crate::system_images::{self, Source, side};
use crate::text::*;
use crate::{E_FAIL, E_INVALIDARG, S_OK, bin, execute, link, paths};
use alloc::vec::Vec;

#[path = "../../gestor/src/shortcut.rs"]
#[allow(dead_code)]
mod shortcut;

const DIRECTORY: u32 = 0x10;
const NORMAL: u32 = 0x80;
const INVALID_ATTRIBUTES: u32 = u32::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        creation: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn GetFileAttributesW(path: *const u16) -> u32;
    fn GetDriveTypeW(root: *const u16) -> u32;
    fn QueryDosDeviceW(name: *const u16, target: *mut u16, size: u32) -> u32;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        size: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: u64,
        system_size: u32,
    ) -> i32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn SetFilePointerEx(file: u64, distance: i64, new: *mut i64, from: u32) -> i32;
}

/// `SHFILEINFOW`.
#[repr(C)]
pub struct FileInfo {
    pub icon: u64,
    pub index: i32,
    pub attributes: u32,
    pub name: [u16; 260],
    pub kind: [u16; 80],
}

impl FileInfo {
    pub const fn new() -> Self {
        Self {
            icon: 0,
            index: 0,
            attributes: 0,
            name: [0; 260],
            kind: [0; 80],
        }
    }
}

fn copy_into(target: &mut [u16], text: &[u16]) {
    let length = text.len().min(target.len() - 1);
    target[..length].copy_from_slice(&text[..length]);
    target[length] = 0;
}

fn is_drive(path: &[u16]) -> bool {
    matches!(path, [_, COLON] | [_, COLON, BACKSLASH])
}

/// Of a path that is a whole drive, its letter.
pub fn drive_letter(path: &[u16]) -> Option<char> {
    let letter = is_drive(path).then(|| char::from_u32(path[0].into()))??;
    letter
        .is_ascii_alphabetic()
        .then_some(letter.to_ascii_uppercase())
}

/// What `GetDriveType` says of the drive of a path.
fn drive_type(path: &[u16]) -> u32 {
    let &[drive, COLON, ..] = path else {
        return 0;
    };
    // SAFETY: the text ends in a null.
    unsafe { GetDriveTypeW([drive, COLON, BACKSLASH, 0].as_ptr()) }
}

/// Whether it is in another computer, such as the folders that VirtualBox shares.
pub fn is_remote(path: &[u16]) -> bool {
    const REMOTE: u32 = 4;
    drive_type(path) == REMOTE
}

/// Whether it is in something that is plugged in and out, such as a USB stick.
pub fn is_removable(path: &[u16]) -> bool {
    const REMOVABLE: u32 = 2;
    drive_type(path) == REMOVABLE
}

fn extension(path: &[u16]) -> &[u16] {
    let path = &path[paths::extension_start(path)..];
    path.get(1..).unwrap_or(&[])
}

fn is_program(path: &[u16]) -> bool {
    same(extension(path), &wide("exe"))
}

fn has_own_icon(path: &[u16]) -> bool {
    is_program(path) || same(extension(path), &wide("ico"))
}

/// The attributes of a path.
pub fn attributes(path: &[u16]) -> u32 {
    // SAFETY: the text ends in a null.
    unsafe { GetFileAttributesW(terminated(path).as_ptr()) }
}

/// Explorer attributes (`SFGAO`) of something on disk.
fn attributes_of(path: &[u16], attributes: u32) -> u32 {
    const COPY_LINK: u32 = 0x1 | 0x4;
    const MOVE_RENAME_DELETE: u32 = 0x2 | 0x10 | 0x20;
    const PROPERTIES: u32 = 0x40;
    const STREAM: u32 = 0x40_0000;
    const FOLDER: u32 = 0x8 | 0x100 | 0x80_0000 | 0x1000_0000 | 0x2000_0000;
    /// It may be said even if it is not certain.
    const HAS_SUBFOLDERS: u32 = 0x8000_0000;
    const FILE_SYSTEM: u32 = 0x4000_0000;
    let mut result = FILE_SYSTEM | COPY_LINK | PROPERTIES;
    if !is_drive(path) {
        result |= MOVE_RENAME_DELETE;
    }
    result |= match attributes & DIRECTORY {
        0 => STREAM,
        _ => FOLDER | HAS_SUBFOLDERS,
    };
    // Read-only, hidden and system.
    for (own, shell) in [(1, 0x4_0000), (2, 0x8_0000), (4, 0x1000)] {
        if attributes & own != 0 {
            result |= shell;
        }
    }
    result
}

pub fn shell_attributes(place: &Place) -> u32 {
    /// Folder, with folders on disk inside.
    const VIRTUAL: u32 = 0x2000_0000 | 0x1000_0000 | 0x8000_0000;
    /// What is deleted cannot be renamed nor have a shortcut made to it.
    const NOT_WHEN_DELETED: u32 = 0x10 | 0x4;
    const FOLDER: u32 = 0x2000_0000;
    match place {
        Place::Path(path) if bin::holds(path) => {
            attributes_of(path, attributes(path)) & !NOT_WHEN_DELETED
        }
        Place::Path(path) => attributes_of(path, attributes(path)),
        Place::Desktop | Place::Computer => VIRTUAL,
        Place::Bin => FOLDER,
    }
}

/// The folder that a drive of another computer is, and which computer it is: `music (\\nas)`.
fn origin(letter: u16) -> Option<Vec<u16>> {
    let mut device = [0u16; 600];
    // SAFETY: the name ends in a null and how much fits is given.
    let length = unsafe {
        QueryDosDeviceW(
            [letter, COLON, 0].as_ptr(),
            device.as_mut_ptr(),
            device.len() as u32,
        )
    };
    let end = device.iter().position(|&c| c == 0)?;
    let mut parts = device[..end].rsplit(|&c| c == BACKSLASH);
    let (share, server) = (parts.next()?, parts.next()?);
    (length != 0).then(|| [share, &wide(r" (\\"), server, &wide(")")].concat())
}

pub fn shown_name(path: &[u16]) -> Vec<u16> {
    if !is_drive(path) {
        let name = path.strip_suffix(&[BACKSLASH]).unwrap_or(path);
        return name[paths::name_start(name)..].to_vec();
    }
    let root = [path[0], COLON, BACKSLASH, 0];
    let mut label = [0u16; 64];
    // SAFETY: how much fits is given, and the rest is not requested.
    unsafe {
        let (target, none) = (label.as_mut_ptr(), core::ptr::null_mut());
        GetVolumeInformationW(root.as_ptr(), target, 64, none, none, none, 0, 0);
    }
    let end = label.iter().position(|&c| c == 0).unwrap_or(0);
    let shared = wide("VBOX_");
    let label = match end {
        // As Windows: the folder, and the computer that has it.
        _ if is_remote(path) => origin(path[0]).unwrap_or_else(|| {
            let name = label[..end].strip_prefix(&shared[..]);
            name.unwrap_or(&label[..end]).to_vec()
        }),
        0 if is_removable(path) => wide("Unidad USB"),
        0 => wide("Disco local"),
        _ => label[..end].to_vec(),
    };
    [&label[..], &wide(" ("), &root[..2], &wide(")")].concat()
}

/// There are no programs associated with file types: it says what Windows does of one it does not
/// know.
pub fn kind_name(path: &[u16], attributes: u32) -> Vec<u16> {
    if is_drive(path) {
        return wide(match (is_remote(path), is_removable(path)) {
            (true, _) => "Unidad de red",
            (_, true) => "Unidad USB",
            _ => "Disco local",
        });
    }
    if attributes & DIRECTORY != 0 {
        return wide("Carpeta de archivos");
    }
    if is_program(path) {
        return wide("Aplicación");
    }
    if link::is_link(path) {
        return wide("Acceso directo");
    }
    let extension = extension(path);
    if extension.is_empty() {
        return wide("Archivo");
    }
    let upper = char::decode_utf16(extension.iter().copied())
        .map(|c| c.unwrap_or('\u{FFFD}'))
        .flat_map(char::to_uppercase);
    let mut units = [0; 2];
    let mut text = wide("Archivo ");
    for c in upper {
        text.extend_from_slice(c.encode_utf16(&mut units));
    }
    text
}

fn picture(path: &[u16], attributes: u32) -> Picture {
    if is_drive(path) {
        Picture::Drive
    } else if attributes & DIRECTORY != 0 {
        Picture::Folder
    } else if is_program(path) {
        Picture::Program
    } else {
        Picture::Document
    }
}

/// The number of the icon of something in the system lists.
pub fn image(path: &[u16], attributes: u32, exists: bool) -> i32 {
    let picture = picture(path, attributes);
    system_images::index(match exists && has_own_icon(path) {
        true => Source::Own(
            match icons::own(path, 0, true) {
                0 => launched(path).unwrap_or_else(|| path.to_vec()),
                _ => path.to_vec(),
            },
            picture,
        ),
        false => Source::Drawn(picture),
    })
}

/// The same, from any place.
pub fn image_of(place: &Place) -> i32 {
    match place {
        Place::Path(path) => image(path, attributes(path), true),
        Place::Bin => system_images::index(Source::Drawn(Picture::Bin)),
        _ => system_images::index(Source::Drawn(Picture::Folder)),
    }
}

/// The program opened by one of the launchers that `gestor` makes, which carries it at the end.
/// Those that also pass it a command are not another name of the program.
pub fn launched(path: &[u16]) -> Option<Vec<u16>> {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const FROM_END: u32 = 2;
    /// More than a path and a command take up.
    const TAIL: i64 = 4096;
    let path = terminated(path);
    let mut tail = [0; TAIL as usize];
    // SAFETY: the text ends in a null, and the read says how much fits.
    let read = unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let mut read = 0;
        if SetFilePointerEx(file, -TAIL, core::ptr::null_mut(), FROM_END) != 0 {
            ReadFile(file, tail.as_mut_ptr(), TAIL as u32, &mut read, 0);
        }
        CloseHandle(file);
        read as usize
    };
    let target = shortcut::target(tail.get(..read)?)?;
    target.argument.is_none().then(|| wide(&target.program))
}

/// Icon that a program brings, or zero. A launcher shows that of its program.
fn own_icon(path: &[u16], index: i32, small: bool) -> u64 {
    match icons::own(path, index, small) {
        0 => launched(path).map_or(0, |program| icons::own(&program, 0, small)),
        icon => icon,
    }
}

/// Whether it is a program with windows.
pub fn has_windows(path: &[u16]) -> bool {
    program_kind(path) >> 16 != 0
}

/// Type of an executable: `PE` if it is a console one, and with the Windows version it asks for in
/// the high half if it has windows. Zero if it is not a program.
fn program_kind(path: &[u16]) -> u64 {
    const READ: u32 = 0x8000_0000;
    const SHARE_ALL: u32 = 7;
    const OPEN_EXISTING: u32 = 3;
    const WINDOWS: u16 = 2;
    let path = terminated(path);
    // SAFETY: the text ends in a null, and each read says how much fits.
    unsafe {
        let file = CreateFileW(path.as_ptr(), READ, SHARE_ALL, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return 0;
        }
        let read = |at: u32, target: &mut [u8]| {
            let (mut done, size) = (0, target.len() as u32);
            SetFilePointerEx(file, at as i64, core::ptr::null_mut(), 0) != 0
                && ReadFile(file, target.as_mut_ptr(), size, &mut done, 0) != 0
                && done == size
        };
        let (mut dos, mut header) = ([0; 64], [0; 24 + 70]);
        let kind = if !read(0, &mut dos) || !dos.starts_with(b"MZ") {
            0
        } else {
            let start = u32::from_le_bytes([dos[60], dos[61], dos[62], dos[63]]);
            if read(start, &mut header) && header.starts_with(b"PE\0\0") {
                let half = |at: usize| u16::from_le_bytes([header[at], header[at + 1]]);
                let (major, minor) = (half(24 + 48), half(24 + 50));
                let version = match half(24 + 68) {
                    WINDOWS => (major as u64) << 8 | minor as u64 & 0xFF,
                    _ => 0,
                };
                version << 16 | u16::from_le_bytes(*b"PE") as u64
            } else {
                u16::from_le_bytes(*b"MZ") as u64
            }
        };
        CloseHandle(file);
        kind
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetFileInfoW(
    path: *const u16,
    attributes: u32,
    target: *mut FileInfo,
    _size: u32,
    flags: u32,
) -> u64 {
    const SMALL: u32 = 1;
    const BY_LIST: u32 = 8;
    const PRETEND: u32 = 0x10;
    const ICON: u32 = 0x100;
    const NAME: u32 = 0x200;
    const TYPE: u32 = 0x400;
    const ATTRIBUTES: u32 = 0x800;
    const ICON_LOCATION: u32 = 0x1000;
    const PROGRAM: u32 = 0x2000;
    const SYSTEM_INDEX: u32 = 0x4000;
    const ONLY_THOSE: u32 = 0x2_0000;
    if path.is_null() {
        return 0;
    }
    let place = if flags & BY_LIST != 0 {
        unsafe { resolve(path.cast()) }
    } else {
        Some(Place::Path(unsafe { units(path) }.to_vec()))
    };
    let Some(place) = place else {
        return 0;
    };
    let (path, name) = match &place {
        Place::Path(path) => (path.clone(), None),
        Place::Desktop => (Vec::new(), Some("Escritorio")),
        Place::Computer => (Vec::new(), Some("Este equipo")),
        Place::Bin => (Vec::new(), Some(bin::NAME)),
    };
    if flags & PROGRAM != 0 {
        return program_kind(&path);
    }
    if target.is_null() {
        return 0;
    }
    let found = match name {
        Some(_) => DIRECTORY,
        // It does not need to exist: what the program says is enough.
        None if flags & PRETEND != 0 => match attributes {
            0 => NORMAL,
            attributes => attributes,
        },
        None => self::attributes(&path),
    };
    if found == INVALID_ATTRIBUTES {
        return 0;
    }
    let target = unsafe { &mut *target };
    let (mut shown, mut index) = (path.clone(), 0);
    if flags & (ICON | PRETEND) == ICON
        && link::is_link(&path)
        && let Ok(link) = link::load(&path)
    {
        // That of a shortcut is the one it says or, otherwise, that of what it opens.
        shown = link::target(&link, &path);
        if !link.icon.is_empty() {
            shown = execute::expanded(&link.icon);
            index = link.icon_index;
        }
    }
    if flags & NAME != 0 {
        let name = name.map_or_else(|| shown_name(&path), wide);
        copy_into(&mut target.name, &name);
    }
    if flags & TYPE != 0 {
        let kind = match name {
            Some(_) => wide("Carpeta del sistema"),
            None => kind_name(&path, found),
        };
        copy_into(&mut target.kind, &kind);
    }
    if flags & ATTRIBUTES != 0 {
        let mask = match flags & ONLY_THOSE {
            0 => u32::MAX,
            _ => target.attributes,
        };
        target.attributes = mask
            & match name {
                Some(_) => shell_attributes(&place),
                None => attributes_of(&path, found),
            };
    }
    if flags & ICON != 0 {
        target.index = 0;
        let small = flags & SMALL != 0;
        // Its own, if the program brings one and exists.
        target.icon = match flags & PRETEND {
            0 if name.is_none() && (has_own_icon(&shown) || index != 0) => {
                own_icon(&shown, index, small)
            }
            _ => 0,
        };
        if target.icon == 0 {
            let picture = match place {
                Place::Bin => Picture::Bin,
                _ if shown == path => picture(&path, found),
                _ => picture(
                    &shown,
                    match self::attributes(&shown) {
                        INVALID_ATTRIBUTES => NORMAL,
                        found => found,
                    },
                ),
            };
            target.icon = icons::create(picture, small);
        }
        if target.icon == 0 {
            return 0;
        }
    }
    if flags & SYSTEM_INDEX != 0 {
        let exists = name.is_none() && flags & PRETEND == 0;
        target.index = match place {
            Place::Bin => image_of(&place),
            _ => image(&path, found, exists),
        };
        // Instead of a yes, the list.
        return system_images::list(match flags & SMALL {
            0 => side::LARGE,
            _ => side::SMALL,
        });
    }
    // The drawings are not in any file.
    (flags & ICON_LOCATION == 0) as u64
}

/// `SHSTOCKICONINFO`.
#[repr(C)]
pub struct StockIcon {
    size: u32,
    icon: u64,
    system_index: i32,
    index: i32,
    path: [u16; 260],
}

/// The system icons that can be drawn. For the rest it says that it cannot be done.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn SHGetStockIconInfo(
    id: u32,
    flags: u32,
    target: *mut StockIcon,
) -> i32 {
    const SMALL: u32 = 1;
    const ICON: u32 = 0x100;
    const SYSTEM_INDEX: u32 = 0x4000;
    /// `SIID_MAX_ICONS`.
    const COUNT: u32 = 181;
    if target.is_null() || id >= COUNT {
        return E_INVALIDARG;
    }
    let target = unsafe { &mut *target };
    if target.size as usize != size_of::<StockIcon>() {
        return E_INVALIDARG;
    }
    target.icon = 0;
    target.system_index = -1;
    target.index = 0;
    target.path[0] = 0;
    let picture = match id {
        0 | 1 => Picture::Document,
        2 => Picture::Program,
        3 | 4 => Picture::Folder,
        7 | 8 => Picture::Drive,
        31 => Picture::Bin,
        32 => Picture::FullBin,
        23 => Picture::Question,
        78 => Picture::Warning,
        79 => Picture::Information,
        80 => Picture::Error,
        _ => return E_FAIL,
    };
    if flags & SYSTEM_INDEX != 0 {
        target.system_index = system_images::index(Source::Drawn(picture));
    }
    if flags & ICON == 0 {
        // They are not in any file either, which is what is requested without options.
        return if flags & SYSTEM_INDEX != 0 {
            S_OK
        } else {
            E_FAIL
        };
    }
    target.icon = icons::create(picture, flags & SMALL != 0);
    if target.icon == 0 { E_FAIL } else { S_OK }
}

/// `DLLVERSIONINFO`.
#[repr(C)]
pub struct DllVersion {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform: u32,
}

/// That of Windows 10, also as `shlwapi.dll`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn DllGetVersion(version: *mut DllVersion) -> i32 {
    const E_INVALIDARG: i32 = 0x8007_0057_u32 as i32;
    const WINDOWS_NT: u32 = 2;
    // SAFETY: the program passes a whole one.
    let version = unsafe { &mut *version };
    if (version.size as usize) < size_of::<DllVersion>() {
        return E_INVALIDARG;
    }
    (version.major, version.minor) = (10, 0);
    (version.build, version.platform) = (19041, WINDOWS_NT);
    0
}
