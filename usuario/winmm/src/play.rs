//! `PlaySound`: a whole sound, from a file, from memory or from a resource. Only one sounds at a
//! time. There are no system sounds, so none is played in place of one that is not there.

use crate::wave;
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;

const ASYNCHRONOUS: u32 = 1;
const MEMORY: u32 = 4;
const LOOP: u32 = 8;
const NO_STOP: u32 = 0x10;
const PURGE: u32 = 0x40;
const ALIAS: u32 = 0x1_0000;
const FILE: u32 = 0x2_0000;
const RESOURCE: u32 = 0x4_0004;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        disposition: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn FindResourceW(module: u64, name: *const u16, kind: *const u16) -> u64;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn LoadResource(module: u64, resource: u64) -> u64;
    fn LockResource(resource: u64) -> *const u8;
    fn ReadFile(file: u64, target: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn SetEvent(event: u64) -> i32;
    fn SizeofResource(module: u64, resource: u64) -> u32;
    fn WaitForSingleObject(handle: u64, milliseconds: u32) -> u32;
}

/// What is sounding: the event that silences it and its thread.
static CURRENT: Lock<Option<[u64; 2]>> = Lock::new(None);

struct Sound {
    file: Vec<u8>,
    turns: u32,
    /// Closed by whoever silences the sound.
    stop: u64,
}

/// The format and the samples of a WAV file.
fn parts(file: &[u8]) -> Option<(&[u8], &[u8])> {
    if file.get(..4)? != b"RIFF" || file.get(8..12)? != b"WAVE" {
        return None;
    }
    let (mut rest, mut format) = (&file[12..], None);
    loop {
        let (header, after) = rest.split_at_checked(8)?;
        let size = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        // The data of a file cut short is what there is.
        let part = &after[..size.min(after.len())];
        match &header[..4] {
            b"fmt " if part.len() >= 16 => format = Some(part),
            b"data" => return Some((format?, part)),
            _ => {}
        }
        rest = after.get(size.next_multiple_of(2)..)?;
    }
}

unsafe fn read(name: *const u16) -> Option<Vec<u8>> {
    const READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    const LARGEST: i64 = 256 << 20;
    // SAFETY: the caller guarantees the name; the rest is ours.
    unsafe {
        let file = CreateFileW(name, READ, SHARE_READ, 0, OPEN_EXISTING, 0, 0);
        if file == u64::MAX {
            return None;
        }
        let mut size = 0;
        let mut read = 0;
        let mut data = Vec::new();
        let mut worked = GetFileSizeEx(file, &mut size) != 0 && size <= LARGEST;
        if worked {
            data.resize(size as usize, 0);
            worked = ReadFile(file, data.as_mut_ptr(), size as u32, &mut read, 0) != 0;
        }
        CloseHandle(file);
        data.truncate(read as usize);
        worked.then_some(data)
    }
}

unsafe fn find(sound: *const u16, module: u64, flags: u32) -> Option<Vec<u8>> {
    // SAFETY: the caller guarantees what the flags say.
    unsafe {
        if flags & RESOURCE == RESOURCE {
            let kind = [b'W', b'A', b'V', b'E', 0].map(u16::from);
            let resource = FindResourceW(module, sound, kind.as_ptr());
            if resource == 0 {
                return None;
            }
            let data = LockResource(LoadResource(module, resource));
            let size = SizeofResource(module, resource) as usize;
            return (!data.is_null()).then(|| core::slice::from_raw_parts(data, size).to_vec());
        }
        if flags & MEMORY != 0 {
            let start = sound.cast::<u8>();
            if start.cast::<[u8; 4]>().read_unaligned() != *b"RIFF" {
                return None;
            }
            let size = start.add(4).cast::<u32>().read_unaligned() as usize + 8;
            return Some(core::slice::from_raw_parts(start, size).to_vec());
        }
        if flags & ALIAS != 0 && flags & FILE == 0 {
            return None;
        }
        read(sound)
    }
}

unsafe extern "system" fn run(sound: u64) -> u32 {
    // SAFETY: whoever creates the thread gives it the sound.
    let sound = unsafe { Box::from_raw(sound as *mut Sound) };
    if let Some((format, data)) = parts(&sound.file)
        && !data.is_empty()
    {
        // SAFETY: the format has at least its sixteen bytes; `wave` only looks further if it says
        // that there is more, and what is missing at the end are zeros.
        unsafe {
            let mut whole = [0u8; 40];
            let size = format.len().min(whole.len());
            whole[..size].copy_from_slice(&format[..size]);
            wave::play(whole.as_ptr(), data, sound.turns, sound.stop);
        }
    }
    0
}

/// Silences what is sounding.
fn silence() {
    let current = CURRENT.lock().take();
    if let Some([stop, thread]) = current {
        // SAFETY: they were stored there, and nobody else has them any more.
        unsafe {
            SetEvent(stop);
            WaitForSingleObject(thread, u32::MAX);
            CloseHandle(thread);
            CloseHandle(stop);
        }
    }
}

fn is_sounding() -> bool {
    const TIMEOUT: u32 = 258;
    // SAFETY: while it is stored, nobody closes it.
    CURRENT
        .lock()
        .is_some_and(|[_, thread]| unsafe { WaitForSingleObject(thread, 0) == TIMEOUT })
}

unsafe fn play(sound: *const u16, module: u64, flags: u32) -> bool {
    if flags & NO_STOP != 0 && is_sounding() {
        return false;
    }
    if sound.is_null() || flags & PURGE != 0 {
        silence();
        return true;
    }
    // SAFETY: the caller guarantees it.
    let Some(file) = (unsafe { find(sound, module, flags) }) else {
        return false;
    };
    silence();
    if parts(&file).is_none() || wave::waveOutGetNumDevs() == 0 {
        return false;
    }
    let asynchronous = flags & ASYNCHRONOUS != 0;
    // SAFETY: the handles are ours, and the thread receives its sound.
    unsafe {
        let stop = CreateEventW(0, 1, 0, 0);
        if stop == 0 {
            return false;
        }
        let sound = Box::into_raw(Box::new(Sound {
            file,
            turns: if asynchronous && flags & LOOP != 0 {
                u32::MAX
            } else {
                1
            },
            stop,
        }));
        let thread = CreateThread(0, 0, run, sound as u64, 0, ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(sound));
            CloseHandle(stop);
            return false;
        }
        if asynchronous {
            *CURRENT.lock() = Some([stop, thread]);
        } else {
            WaitForSingleObject(thread, u32::MAX);
            CloseHandle(thread);
            CloseHandle(stop);
        }
    }
    true
}

/// With the name in one byte per letter, unless it is not a name.
unsafe fn play_narrow(sound: *const u8, module: u64, flags: u32) -> bool {
    let is_number = (sound as u64) < 0x1_0000;
    let is_memory = flags & MEMORY != 0 && flags & RESOURCE != RESOURCE;
    // SAFETY: the caller guarantees it.
    unsafe {
        if is_number || is_memory {
            return play(sound.cast(), module, flags);
        }
        play(crate::text::wide(sound).as_ptr(), module, flags)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlaySoundW(sound: *const u16, module: u64, flags: u32) -> i32 {
    unsafe { play(sound, module, flags) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn PlaySoundA(sound: *const u8, module: u64, flags: u32) -> i32 {
    unsafe { play_narrow(sound, module, flags) as i32 }
}

/// Flags that `sndPlaySound` pays attention to.
const OLD: u32 = 0x1F;

#[unsafe(no_mangle)]
pub unsafe extern "system" fn sndPlaySoundW(sound: *const u16, flags: u32) -> i32 {
    unsafe { play(sound, 0, flags & OLD) as i32 }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn sndPlaySoundA(sound: *const u8, flags: u32) -> i32 {
    unsafe { play_narrow(sound, 0, flags & OLD) as i32 }
}
