//! DirectSound: buffers that play once, that are filled while they play, that change their rate,
//! their volume and their side, and that are somewhere.

use crate::com::{Guid, Object, call, check, guid};
use crate::{Result, tone};
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

#[link(name = "dsound", kind = "raw-dylib")]
unsafe extern "system" {
    fn DirectSoundCreate8(device: *const Guid, target: *mut Object, outer: usize) -> i32;
    fn DirectSoundEnumerateW(callback: List, context: usize) -> i32;
}

type List = unsafe extern "system" fn(*const Guid, *const u16, *const u16, usize) -> i32;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateInstance(
        class: *const Guid,
        outer: usize,
        context: u32,
        id: *const Guid,
        object: *mut Object,
    ) -> i32;
    fn CoInitializeEx(reserved: usize, model: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> usize;
    fn WaitForMultipleObjects(count: u32, handles: *const usize, all: i32, time: u32) -> u32;
    fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
}

const CLASS: Guid = guid(0x3901CC3F_84B5_4FA4_BA35_AA8172B8A09B);
const SOUND: Guid = guid(0xC50A7E93_F395_4834_9EF6_7FA99DE50966);
const BUFFER: Guid = guid(0x6825A449_7524_4D82_920F_50E36AB3AB1E);
const NOTIFY: Guid = guid(0xB0210783_89CD_11D0_AF08_00A0C925CD16);
const PLACE: Guid = guid(0x279AFA86_4981_11CE_A521_0020AF0BE560);
const LISTENER: Guid = guid(0x279AFA84_4981_11CE_A521_0020AF0BE560);

const HAS_PLACE: u32 = 0x10;
const HAS_FREQUENCY: u32 = 0x20;
const HAS_PAN: u32 = 0x40;
const HAS_VOLUME: u32 = 0x80;
const HAS_NOTICES: u32 = 0x100;
const GLOBAL_FOCUS: u32 = 0x8000;
const LOOPING: u32 = 1;
const ON_STOP: u32 = u32::MAX;

#[repr(C)]
struct Description {
    size: u32,
    flags: u32,
    bytes: u32,
    reserved: u32,
    format: *const u16,
    algorithm: [u8; 16],
}

/// A `WAVEFORMATEX` of 16 bits.
fn format(rate: u32, channels: u16) -> [u16; 9] {
    let each = rate * channels as u32 * 2;
    let halves = |number: u32| [number as u16, (number >> 16) as u16];
    let ([a, b], [c, d]) = (halves(rate), halves(each));
    [1, channels, a, b, c, d, channels * 2, 16, 0]
}

unsafe fn create(sound: Object, flags: u32, bytes: u32, format: &[u16; 9]) -> Result<Object> {
    unsafe {
        let description = Description {
            size: size_of::<Description>() as u32,
            flags: flags | GLOBAL_FOCUS,
            bytes,
            reserved: 0,
            format: format.as_ptr(),
            algorithm: [0; 16],
        };
        let mut old: Object = null_mut();
        let status = call!(sound, 3, &description => *const Description,
            &mut old => *mut Object, 0 => usize);
        check("CreateSoundBuffer", status)?;
        obtain(old, &BUFFER)
    }
}

/// Another interface instead of that one.
unsafe fn obtain(object: Object, id: &Guid) -> Result<Object> {
    unsafe {
        let mut target: Object = null_mut();
        let status = call!(object, 0, id => *const Guid, &mut target => *mut Object);
        call!(object, 2);
        check("QueryInterface", status)?;
        Ok(target)
    }
}

/// Writes samples from the byte `offset` on, in the one or two pieces that it gives.
unsafe fn write(buffer: Object, offset: u32, samples: &[i16]) -> Result {
    unsafe {
        let (mut first, mut second): (*mut i16, *mut i16) = (null_mut(), null_mut());
        let mut sizes = [0u32; 2];
        let bytes = size_of_val(samples) as u32;
        let status = call!(buffer, 11, offset => u32, bytes => u32,
            &mut first => *mut *mut i16, &mut sizes[0] => *mut u32,
            &mut second => *mut *mut i16, &mut sizes[1] => *mut u32, 0 => u32);
        check("Lock", status)?;
        let (one, two) = samples.split_at(sizes[0] as usize / 2);
        first.copy_from(one.as_ptr(), one.len());
        if !two.is_empty() {
            second.copy_from(two.as_ptr(), two.len());
        }
        let status = call!(buffer, 19, first => *mut i16, sizes[0] => u32,
            second => *mut i16, sizes[1] => u32);
        check("Unlock", status)
    }
}

fn samples(pitch: u32, rate: u32, milliseconds: u32) -> Vec<i16> {
    let count = (rate * milliseconds / 1000) as usize;
    let sample = |at| (tone(pitch, rate, at) * 32767.0).round() as i16;
    (0..count).map(sample).collect()
}

/// A buffer of one channel with a tone.
unsafe fn tone_buffer(sound: Object, flags: u32, pitch: u32, milliseconds: u32) -> Result<Object> {
    const RATE: u32 = 22_050;
    let samples = samples(pitch, RATE, milliseconds);
    unsafe {
        let bytes = size_of_val(&samples[..]) as u32;
        let buffer = create(sound, flags, bytes, &format(RATE, 1))?;
        write(buffer, 0, &samples)?;
        Ok(buffer)
    }
}

unsafe fn status(buffer: Object) -> u32 {
    let mut status = 0;
    unsafe { call!(buffer, 9, &mut status => *mut u32) };
    status
}

/// Plays it to the end, and leaves a silence after it.
unsafe fn play(buffer: Object) -> Result<Duration> {
    unsafe {
        let start = Instant::now();
        let status_now = call!(buffer, 12, 0 => u32, 0 => u32, 0 => u32);
        check("Play", status_now)?;
        let (mut last, mut goes_forward) = (0, true);
        while status(buffer) != 0 {
            if start.elapsed() > Duration::from_secs(10) {
                return Err("no acaba nunca".into());
            }
            let (mut heard, mut writable) = (0u32, 0u32);
            call!(buffer, 4, &mut heard => *mut u32, &mut writable => *mut u32);
            // It may have ended in between.
            goes_forward &= heard >= last || status(buffer) == 0;
            last = heard;
            std::thread::sleep(Duration::from_millis(5));
        }
        let time = start.elapsed();
        if !goes_forward {
            println!("  la posición retrocede");
        }
        std::thread::sleep(Duration::from_millis(100));
        Ok(time)
    }
}

/// Fills a small buffer while it plays, when it notifies, as games do with their music.
unsafe fn stream(sound: Object) -> Result {
    const RATE: u32 = 44_100;
    const PARTS: usize = 4;
    /// Frames in each part: 50 ms.
    const PART: usize = RATE as usize / 20;
    unsafe {
        let bytes = (PARTS * PART * 4) as u32;
        let flags = HAS_NOTICES | HAS_VOLUME;
        let buffer = create(sound, flags, bytes, &format(RATE, 2))?;
        let events: Vec<usize> = (0..=PARTS).map(|_| CreateEventW(0, 0, 0, 0)).collect();
        call!(buffer, 1);
        let notify = obtain(buffer, &NOTIFY)?;
        #[repr(C)]
        struct Mark {
            offset: u32,
            event: usize,
        }
        let marks: Vec<Mark> = events
            .iter()
            .enumerate()
            .map(|(index, &event)| Mark {
                offset: match index {
                    PARTS => ON_STOP,
                    index => (index * PART * 4) as u32,
                },
                event,
            })
            .collect();
        let status_now = call!(notify, 3, marks.len() as u32 => u32, marks.as_ptr() => *const Mark);
        check("SetNotificationPositions", status_now)?;
        call!(notify, 2);
        // 700 ms, and silence after them.
        let mut all: Vec<i16> = samples(620, RATE, 700)
            .into_iter()
            .flat_map(|sample| [sample; 2])
            .collect();
        all.resize(all.len().next_multiple_of(PART * 2) + PARTS * PART * 2, 0);
        let mut parts = all.chunks(PART * 2);
        for (index, part) in parts.by_ref().take(PARTS).enumerate() {
            write(buffer, (index * PART * 4) as u32, part)?;
        }
        check(
            "Play",
            call!(buffer, 12, 0 => u32, 0 => u32, LOOPING => u32),
        )?;
        println!("  estado mientras suena: {}", status(buffer));
        for part in parts {
            // On starting a part, the one before it is free.
            let index = WaitForMultipleObjects(PARTS as u32, events.as_ptr(), 0, 5000) as usize;
            if index >= PARTS {
                return Err("nadie avisa de que siga".into());
            }
            let free = (index + PARTS - 1) % PARTS;
            write(buffer, (free * PART * 4) as u32, part)?;
        }
        check("Stop", call!(buffer, 18))?;
        println!(
            "  parado: {}, avisa: {}",
            status(buffer),
            WaitForSingleObject(events[PARTS], 1000) == 0
        );
        call!(buffer, 2);
        std::thread::sleep(Duration::from_millis(150));
    }
    Ok(())
}

unsafe extern "system" fn list(id: *const Guid, name: *const u16, _: *const u16, _: usize) -> i32 {
    unsafe {
        let length = (0..).take_while(|&at| *name.add(at) != 0).count();
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(name, length));
        println!("dispositivo: {name}, el de siempre: {}", id.is_null());
    }
    1
}

pub fn run() -> Result {
    unsafe {
        check("DirectSoundEnumerate", DirectSoundEnumerateW(list, 0))?;
        let mut sound: Object = null_mut();
        check(
            "DirectSoundCreate8",
            DirectSoundCreate8(null(), &mut sound, 0),
        )?;
        check("SetCooperativeLevel", call!(sound, 6, 0 => usize, 2 => u32))?;

        let once = tone_buffer(sound, HAS_VOLUME, 440, 500)?;
        println!(
            "sin poder cambiar de lado: {:#x}",
            call!(once, 16, 100 => i32)
        );
        let time = play(once)?.as_millis();
        println!(
            "suena una vez, y acaba a su hora: {}",
            (490..800).contains(&time)
        );

        println!("se llena mientras suena:");
        stream(sound)?;

        // At double the rate, half as long and an octave higher.
        let fast = tone_buffer(sound, HAS_FREQUENCY, 800, 600)?;
        check("SetFrequency", call!(fast, 17, 44_100 => u32))?;
        play(fast)?;
        call!(fast, 2);

        let quiet = tone_buffer(sound, HAS_VOLUME | HAS_PAN, 1000, 400)?;
        check("SetVolume", call!(quiet, 15, -600 => i32))?;
        check("SetPan", call!(quiet, 16, 600 => i32))?;
        play(quiet)?;
        call!(quiet, 2);

        // Five metres away, to the right and in front. The listener is on the primary buffer.
        let description = Description {
            size: size_of::<Description>() as u32,
            flags: 1 | HAS_PLACE,
            bytes: 0,
            reserved: 0,
            format: null(),
            algorithm: [0; 16],
        };
        let mut primary: Object = null_mut();
        let status = call!(sound, 3, &description => *const Description,
            &mut primary => *mut Object, 0 => usize);
        check("CreateSoundBuffer", status)?;
        let listener = obtain(primary, &LISTENER)?;
        let placed = tone_buffer(sound, HAS_PLACE, 1200, 400)?;
        call!(placed, 1);
        let place = obtain(placed, &PLACE)?;
        let status = call!(place, 19, 13.0 => f32, 0.0 => f32, 4.0 => f32, 1 => u32);
        check("SetPosition", status)?;
        let status = call!(listener, 14, 10.0 => f32, 0.0 => f32, 0.0 => f32, 1 => u32);
        check("SetPosition", status)?;
        check("CommitDeferredSettings", call!(listener, 17))?;
        play(placed)?;
        for object in [place, placed, listener] {
            call!(object, 2);
        }

        // A duplicate goes on after the original is released.
        let original = tone_buffer(sound, 0, 900, 300)?;
        let mut copy: Object = null_mut();
        let status = call!(sound, 5, original => Object, &mut copy => *mut Object);
        check("DuplicateSoundBuffer", status)?;
        call!(original, 2);
        play(copy)?;
        call!(copy, 2);
        call!(once, 2);
        call!(sound, 2);

        // Through COM, without saying the device until later.
        check("CoInitializeEx", CoInitializeEx(0, 0))?;
        let status = CoCreateInstance(&CLASS, 0, 1, &SOUND, &mut sound);
        check("CoCreateInstance", status)?;
        let mut capabilities = [96u32; 24];
        let mut ask = || call!(sound, 4, &mut capabilities => *mut [u32; 24]);
        println!("sin iniciar: {:#x}", ask());
        let status = call!(sound, 10, null() => *const c_void);
        check("Initialize", status)?;
        println!("iniciado: {:#x}", ask());
        call!(sound, 2);
    }
    println!("sonido de DirectSound");
    Ok(())
}
