//! `WM_COPYDATA` between processes: the data travels in a section that both of them map.
//!
//! Icons only exist in the process that makes them, unlike in Windows. That matters for the
//! notification area, whose messages carry the handle of one: its picture goes along, and the
//! taskbar gets a handle of its own.

use crate::message::{deliver_sent, exchange};
use crate::{Bool, icon, notice};
use alloc::vec::Vec;
use comun::nt::Status;
use core::{ptr, slice};

pub const COPY_DATA: u32 = 0x004A;

const NO_FILE: u64 = u64::MAX;
const THIS_PROCESS: u64 = u64::MAX;
const READ_WRITE: u32 = 4;
const MAP_WRITE: u32 = 2;
const DUPLICATE_ACCESS: u32 = 0x40;
const CLOSE_SOURCE: u32 = 1;
const SAME_ACCESS: u32 = 2;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> Bool;
    fn CreateFileMappingW(
        file: u64,
        security: u64,
        protection: u32,
        size_high: u32,
        size_low: u32,
        name: *const u16,
    ) -> u64;
    fn DuplicateHandle(
        from: u64,
        handle: u64,
        to: u64,
        target: *mut u64,
        access: u32,
        inherit: Bool,
        options: u32,
    ) -> Bool;
    fn MapViewOfFile(mapping: u64, access: u32, high: u32, low: u32, size: usize) -> u64;
    fn OpenProcess(access: u32, inherit: Bool, id: u32) -> u64;
    fn UnmapViewOfFile(address: u64) -> Bool;
}

/// `COPYDATASTRUCT`.
#[repr(C)]
struct CopyData {
    kind: u64,
    size: u32,
    data: *const u8,
}

/// What the section starts with. The data goes next, and then the pictures.
#[repr(C)]
struct Header {
    kind: u64,
    size: u32,
    pictures: u32,
}

/// What goes before the pixels of a picture, in 32-bit words: where in the data its handle is,
/// and its width and height.
const PICTURE_HEADER: usize = 3;

/// Where the handles of icons are in a message for the notification area, if it is one.
fn icons_in(kind: u64, data: &[u8]) -> &'static [usize] {
    const NOTIFY: u64 = 1;
    const SIGNATURE: [u8; 4] = 0x3475_3423_u32.to_le_bytes();
    // After the signature and the message comes a `NOTIFYICONDATA` with handles of 32 bits.
    const ICON: usize = 28;
    const BALLOON_ICON: usize = 960;
    match kind == NOTIFY && data.starts_with(&SIGNATURE) {
        true => &[ICON, BALLOON_ICON],
        false => &[],
    }
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?))
}

/// Sends it to a window of another process.
pub unsafe fn send(
    window: u64,
    process: u32,
    sender: u64,
    copy: u64,
    ms: u32,
) -> Result<u64, Status> {
    // SAFETY: the caller answers for the structure and for the data it points to.
    let (kind, data) = unsafe {
        let Some(copy) = (copy as *const CopyData).as_ref() else {
            return Ok(0);
        };
        let data: &[u8] = match copy.data.is_null() {
            true => &[],
            false => slice::from_raw_parts(copy.data, copy.size as usize),
        };
        (copy.kind, data)
    };
    let mut pictures: Vec<u32> = Vec::new();
    for &at in icons_in(kind, data) {
        let picture = word(data, at).and_then(|handle| icon::picture(handle as u64));
        if let Some((width, height, pixels)) = picture {
            pictures.extend([at as u32, width as u32, height as u32]);
            pictures.extend(pixels);
        }
    }
    let header = size_of::<Header>();
    let first_picture = (header + data.len()).next_multiple_of(4);
    let whole = first_picture + pictures.len() * 4;
    // SAFETY: the section has room for everything that is written, and each handle is closed once.
    unsafe {
        let section = CreateFileMappingW(NO_FILE, 0, READ_WRITE, 0, whole as u32, ptr::null());
        if section == 0 {
            return Err(Status::NO_MEMORY);
        }
        let view = MapViewOfFile(section, MAP_WRITE, 0, 0, 0);
        if view == 0 {
            CloseHandle(section);
            return Err(Status::NO_MEMORY);
        }
        (view as *mut Header).write(Header {
            kind,
            size: data.len() as u32,
            pictures: pictures.len() as u32,
        });
        let target = view as *mut u8;
        ptr::copy_nonoverlapping(data.as_ptr(), target.add(header), data.len());
        let place = target.add(first_picture).cast();
        ptr::copy_nonoverlapping(pictures.as_ptr(), place, pictures.len());
        UnmapViewOfFile(view);
        let other = OpenProcess(DUPLICATE_ACCESS, 0, process);
        let mut given = 0;
        let passed = other != 0
            && DuplicateHandle(THIS_PROCESS, section, other, &mut given, 0, 0, SAME_ACCESS) != 0;
        CloseHandle(section);
        let result = match passed {
            true => exchange(window, notice::COPY_DATA, sender, given, ms),
            false => Err(Status::ACCESS_DENIED),
        };
        // If it is only late, it will still open the section.
        if passed && matches!(result, Err(error) if error != Status::TIMEOUT) {
            let nowhere = ptr::null_mut();
            DuplicateHandle(other, given, 0, nowhere, 0, 0, CLOSE_SOURCE);
        }
        if other != 0 {
            CloseHandle(other);
        }
        result
    }
}

/// Gives the window what another process has sent it.
pub fn receive(window: u64, sender: u64, section: u64) -> u64 {
    // SAFETY: `send` made the section, in the process of another program with this same library.
    unsafe {
        let view = MapViewOfFile(section, MAP_WRITE, 0, 0, 0);
        CloseHandle(section);
        if view == 0 {
            return 0;
        }
        let header = (view as *const Header).read();
        let start = size_of::<Header>();
        let data = (view as *mut u8).add(start);
        let first_picture = (start + header.size as usize).next_multiple_of(4);
        let place = (view as *const u8).add(first_picture).cast();
        let mut pictures: &[u32] = slice::from_raw_parts(place, header.pictures as usize);
        let mut made = Vec::new();
        while let Some((&[at, width, height], rest)) =
            pictures.split_first_chunk::<PICTURE_HEADER>()
            && let Some((pixels, rest)) = rest.split_at_checked(width as usize * height as usize)
        {
            let icon = icon::from_picture(width as i32, height as i32, pixels.to_vec());
            data.add(at as usize)
                .cast::<u32>()
                .write_unaligned(icon as u32);
            made.push(icon);
            pictures = rest;
        }
        let copy = CopyData {
            kind: header.kind,
            size: header.size,
            data,
        };
        let copy = &raw const copy as u64;
        let result = deliver_sent(window, COPY_DATA, sender, copy, true);
        // Whoever wants to keep one makes a copy, as in Windows.
        for icon in made {
            icon::DestroyIcon(icon);
        }
        UnmapViewOfFile(view);
        result
    }
}
