//! The device: `IDirectSound` and `IDirectSound8`, which are the same object.

use crate::buffer::{Buffer, Memory, flag};
use crate::convert::{FASTEST, Format, SLOWEST};
use crate::engine::{self, Engine};
use crate::object::{Object, Table, query};
use crate::{
    ALREADY_INITIALIZED, BAD_FORMAT, E_INVALIDARG, E_OUTOFMEMORY, INVALID_CALL, NO_DRIVER,
    NO_EFFECTS, NOT_INITIALIZED, S_OK, is_ours, put, sounds, stream,
};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::Ordering::Relaxed;

const SOUND: u128 = 0x279AFA83_4981_11CE_A521_0020AF0BE560;
const SOUND_8: u128 = 0xC50A7E93_F395_4834_9EF6_7FA99DE50966;

const SMALLEST: u32 = 4;
const LARGEST: u32 = 0x0FFF_FFFF;

struct Device {
    /// `None` until it is told which device it is for.
    engine: Lock<Option<Arc<Engine>>>,
    is_new: bool,
    speakers: Lock<u32>,
}

type This = Object<Device>;

static TABLE: Table<12> = Table([
    device_query as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    create_buffer as *const (),
    capabilities as *const (),
    duplicate as *const (),
    set_level as *const (),
    compact as *const (),
    speakers as *const (),
    set_speakers as *const (),
    initialize as *const (),
    is_certified as *const (),
]);

pub fn create(engine: Option<Arc<Engine>>, is_new: bool) -> u64 {
    /// `DSSPEAKER_STEREO`, with the angle it has if nothing is said.
    const STEREO: u32 = 4 | 20 << 16;
    Object::create(
        &TABLE,
        Device {
            engine: Lock::new(engine),
            is_new,
            speakers: Lock::new(STEREO),
        },
    )
}

unsafe fn own_engine(this: u64) -> Result<Arc<Engine>, i32> {
    let engine = unsafe { This::at(this) }.data.engine.lock().clone();
    engine.ok_or(NOT_INITIALIZED)
}

unsafe extern "system" fn device_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        match This::at(this).data.is_new {
            true => query(this, id, target, &[SOUND, SOUND_8]),
            false => query(this, id, target, &[SOUND]),
        }
    }
}

/// `DSBUFFERDESC`. The last field is missing in the old one.
#[repr(C)]
struct Description {
    size: u32,
    flags: u32,
    bytes: u32,
    reserved: u32,
    format: *const u8,
    algorithm: [u8; 16],
}

const OLD_SIZE: u32 = 24;
const _: () = assert!(size_of::<Description>() == 40);

/// The bytes of a `WAVEFORMATEX`, with what goes after it.
pub unsafe fn copy_format(format: *const u8) -> Vec<u8> {
    const PLAIN: u16 = 1;
    // SAFETY: the caller guarantees it. In the plain format the last field may not be there.
    unsafe {
        let mut bytes = core::slice::from_raw_parts(format, 16).to_vec();
        let extra = match format.cast::<u16>().read_unaligned() {
            PLAIN => 0,
            _ => format.add(16).cast::<u16>().read_unaligned(),
        };
        bytes.extend(extra.to_le_bytes());
        let after = core::slice::from_raw_parts(format.add(18), extra as usize);
        bytes.extend(after);
        bytes
    }
}

unsafe extern "system" fn create_buffer(
    this: u64,
    description: *const Description,
    target: *mut u64,
    outer: u64,
) -> i32 {
    if description.is_null() || target.is_null() || outer != 0 {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let engine = match own_engine(this) {
            Ok(engine) => engine,
            Err(error) => return error,
        };
        let description = &*description;
        let flags = description.flags;
        if ![OLD_SIZE, size_of::<Description>() as u32].contains(&description.size) {
            return E_INVALIDARG;
        }
        if flags & flag::PRIMARY != 0 {
            if description.bytes != 0 || !description.format.is_null() {
                return E_INVALIDARG;
            }
            *target = sounds::primary(engine, flags);
            return S_OK;
        }
        if description.format.is_null() || !(SMALLEST..=LARGEST).contains(&description.bytes) {
            return E_INVALIDARG;
        }
        if flags & flag::HAS_PLACE != 0 && flags & flag::HAS_PAN != 0
            || flags & flag::IN_HARDWARE != 0 && flags & flag::IN_SOFTWARE != 0
        {
            return E_INVALIDARG;
        }
        // There is no card that mixes by itself.
        if flags & flag::IN_HARDWARE != 0 {
            return INVALID_CALL;
        }
        if flags & flag::HAS_EFFECTS != 0 && !This::at(this).data.is_new {
            return E_INVALIDARG;
        }
        let Some(format) = Format::read(description.format) else {
            return BAD_FORMAT;
        };
        if flags & flag::HAS_PLACE != 0 && format.channels != 1 {
            return E_INVALIDARG;
        }
        let size = description.bytes as usize;
        if size < format.frame {
            return E_INVALIDARG;
        }
        // Up to a whole number of frames.
        let size = size.next_multiple_of(format.frame);
        let Some(memory) = Memory::new(size, format.silence()) else {
            return E_OUTOFMEMORY;
        };
        let bytes = copy_format(description.format);
        let flags = flags | flag::IN_SOFTWARE;
        let buffer = Buffer::new(format, bytes, flags, Arc::new(memory));
        *target = sounds::create(engine, Arc::new(buffer));
    }
    S_OK
}

/// `DSCAPS`.
unsafe extern "system" fn capabilities(this: u64, target: *mut [u32; 24]) -> i32 {
    /// Continuous rates, one and two channels, 8 and 16 bits, and the driver is not emulated.
    const ANY: u32 = 0x10 | 0xF | 0x100 | 0x200 | 0x400 | 0x800 | 0x40;
    const SIZE: u32 = 96;
    unsafe {
        if target.is_null() || (*target)[0] < SIZE {
            return E_INVALIDARG;
        }
        if let Err(error) = own_engine(this) {
            return error;
        }
        let mut all = [0; 24];
        (all[0], all[1], all[2], all[3], all[4]) = (SIZE, ANY & !0x20, SLOWEST, FASTEST, 1);
        // The card mixes one, which is this program's.
        all[5..11].fill(1);
        *target = all;
    }
    S_OK
}

unsafe extern "system" fn duplicate(this: u64, original: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        *target = 0;
        let engine = match own_engine(this) {
            Ok(engine) => engine,
            Err(error) => return error,
        };
        let Some(buffer) = sounds::buffer(original) else {
            return E_INVALIDARG;
        };
        if buffer.flags & flag::HAS_EFFECTS != 0 {
            return INVALID_CALL;
        }
        *target = sounds::create(engine, Arc::new(buffer.duplicate()));
    }
    S_OK
}

unsafe extern "system" fn set_level(this: u64, window: u64, level: u32) -> i32 {
    if !(1..=4).contains(&level) {
        return E_INVALIDARG;
    }
    match unsafe { own_engine(this) } {
        Ok(engine) => {
            engine.window.store(window, Relaxed);
            S_OK
        }
        Err(error) => error,
    }
}

/// There is no memory of the card to put in order.
unsafe extern "system" fn compact(this: u64) -> i32 {
    match unsafe { own_engine(this) } {
        Ok(_) => S_OK,
        Err(error) => error,
    }
}

unsafe extern "system" fn speakers(this: u64, target: *mut u32) -> i32 {
    unsafe { put(target, *This::at(this).data.speakers.lock()) }
}

/// It is kept, but it always sounds on two.
unsafe extern "system" fn set_speakers(this: u64, speakers: u32) -> i32 {
    *unsafe { This::at(this) }.data.speakers.lock() = speakers;
    S_OK
}

unsafe extern "system" fn initialize(this: u64, device: *const u8) -> i32 {
    let mut own = unsafe { This::at(this) }.data.engine.lock();
    if own.is_some() {
        return ALREADY_INITIALIZED;
    }
    if !unsafe { is_ours(device) } {
        return NO_DRIVER;
    }
    *own = engine::engine();
    match *own {
        Some(_) => S_OK,
        None => NO_DRIVER,
    }
}

/// `VerifyCertification`: whether Microsoft has signed the driver.
unsafe extern "system" fn is_certified(this: u64, target: *mut u32) -> i32 {
    const NOT_CERTIFIED: u32 = 1;
    match unsafe { own_engine(this) } {
        Ok(_) if stream::card().is_present != 0 => unsafe { put(target, NOT_CERTIFIED) },
        Ok(_) => NO_EFFECTS,
        Err(error) => error,
    }
}
