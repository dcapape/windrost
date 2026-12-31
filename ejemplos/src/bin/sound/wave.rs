//! `waveOut` and `PlaySound`.

use crate::{Result, tone};
use std::ffi::{c_char, c_void};
use std::sync::Mutex;
use std::time::Instant;

/// `WAVEFORMATEX`.
#[repr(C, packed(2))]
#[derive(Clone, Copy)]
pub struct Format {
    kind: u16,
    channels: u16,
    pub rate: u32,
    bytes_per_second: u32,
    pub frame: u16,
    bits: u16,
    extra: u16,
}

impl Format {
    pub fn new(rate: u32, channels: u16, bits: u16) -> Self {
        let frame = channels * bits / 8;
        Self {
            kind: 1,
            channels,
            rate,
            bytes_per_second: rate * frame as u32,
            frame,
            bits,
            extra: 0,
        }
    }

    /// A tone of that many milliseconds.
    fn tone(&self, pitch: u32, milliseconds: u32) -> Vec<u8> {
        let frames = (self.rate * milliseconds / 1000) as usize;
        let mut data = Vec::new();
        for at in 0..frames {
            let sample = tone(pitch, self.rate, at);
            for _ in 0..self.channels {
                match self.bits {
                    8 => data.push((128.0 + sample * 127.0).round() as u8),
                    _ => data.extend(((sample * 32767.0).round() as i16).to_le_bytes()),
                }
            }
        }
        data
    }
}

/// `WAVEHDR`.
#[repr(C)]
pub struct Header {
    data: *const u8,
    length: u32,
    pub recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: usize,
    reserved: usize,
}

impl Header {
    /// A block that is filled when recording.
    pub fn new(data: &mut [u8]) -> Self {
        Self {
            data: data.as_mut_ptr(),
            length: data.len() as u32,
            recorded: 0,
            user: 0,
            flags: 0,
            loops: 0,
            next: 0,
            reserved: 0,
        }
    }

    pub fn has(&self, flag: u32) -> bool {
        // SAFETY: it is ours; it is another thread that changes it.
        unsafe { (&raw const self.flags).read_volatile() & flag != 0 }
    }
}

pub const HEADER_SIZE: u32 = size_of::<Header>() as u32;
pub const DONE: u32 = 1;
const LOOP_STARTS: u32 = 4;
const LOOP_ENDS: u32 = 8;

type Device = usize;

#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundA(sound: *const u8, module: usize, flags: u32) -> i32;
    fn waveOutClose(device: Device) -> u32;
    fn waveOutGetDevCapsW(device: usize, target: *mut u8, size: u32) -> u32;
    fn waveOutGetNumDevs() -> u32;
    fn waveOutGetPosition(device: Device, target: *mut [u32; 3], size: u32) -> u32;
    fn waveOutOpen(
        device: *mut Device,
        number: u32,
        format: *const Format,
        callback: usize,
        instance: usize,
        flags: u32,
    ) -> u32;
    fn waveOutPause(device: Device) -> u32;
    fn waveOutPrepareHeader(device: Device, header: *mut Header, size: u32) -> u32;
    fn waveOutReset(device: Device) -> u32;
    fn waveOutSetVolume(device: Device, both: u32) -> u32;
    fn waveOutRestart(device: Device) -> u32;
    fn waveOutUnprepareHeader(device: Device, header: *mut Header, size: u32) -> u32;
    fn waveOutWrite(device: Device, header: *mut Header, size: u32) -> u32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetProcAddress(module: usize, name: *const c_char) -> *const c_void;
    fn LoadLibraryA(name: *const c_char) -> usize;
    fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> usize;
    fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
}

const ANY: u32 = u32::MAX;
const BY_FUNCTION: u32 = 0x3_0000;
const BY_EVENT: u32 = 0x5_0000;

fn check(what: &str, error: u32) -> Result {
    match error {
        0 => Ok(()),
        error => Err(format!("{what} da el error {error}").into()),
    }
}

fn block(data: &[u8]) -> Header {
    Header {
        data: data.as_ptr(),
        length: data.len() as u32,
        recorded: 0,
        user: 0,
        flags: 0,
        loops: 0,
        next: 0,
        reserved: 0,
    }
}

fn is_done(header: &Header) -> bool {
    // SAFETY: it is a reference; the DLL changes it from another thread.
    unsafe { (&raw const header.flags).read_volatile() & DONE != 0 }
}

fn position(device: Device, unit: u32) -> Result<u32> {
    let mut time = [unit, 0, 0];
    check("waveOutGetPosition", unsafe {
        waveOutGetPosition(device, &mut time, 12)
    })?;
    assert_eq!(time[0], unit);
    Ok(time[1])
}

/// Several blocks one after another, waiting with an event.
fn blocks() -> Result {
    let format = Format::new(44_100, 2, 16);
    let data = format.tone(440, 500);
    unsafe {
        let event = CreateEventW(0, 0, 0, 0);
        let mut device = 0;
        let open = waveOutOpen(&mut device, ANY, &format, event, 0, BY_EVENT);
        check("waveOutOpen", open)?;
        let mut headers: Vec<_> = data.chunks(8_820).map(block).collect();
        let start = Instant::now();
        let unprepared = waveOutWrite(device, &mut headers[0], HEADER_SIZE);
        for header in &mut headers {
            check(
                "waveOutPrepareHeader",
                waveOutPrepareHeader(device, header, HEADER_SIZE),
            )?;
            check("waveOutWrite", waveOutWrite(device, header, HEADER_SIZE))?;
        }
        let closed = waveOutClose(device);
        let mut in_order = true;
        while !headers.iter().all(is_done) {
            if WaitForSingleObject(event, 5000) != 0 {
                return Err("los bloques no terminan de sonar".into());
            }
            in_order &= headers.is_sorted_by_key(|header| !is_done(header));
        }
        let took = start.elapsed().as_millis();
        println!(
            "bloques: {}, en orden: {in_order}, sin preparar: {unprepared}, cerrar antes: {closed}",
            headers.len()
        );
        println!("  tarda lo que dura: {}", (480..900).contains(&took));
        println!(
            "  posición: {} ms, {} muestras, {} bytes",
            position(device, 1)?,
            position(device, 2)?,
            position(device, 4)?
        );
        for header in &mut headers {
            check(
                "waveOutUnprepareHeader",
                waveOutUnprepareHeader(device, header, HEADER_SIZE),
            )?;
        }
        check("waveOutClose", waveOutClose(device))?;
    }
    Ok(())
}

static MESSAGES: Mutex<Vec<(u32, usize)>> = Mutex::new(Vec::new());

unsafe extern "system" fn notice(_: Device, message: u32, instance: usize, _: usize, _: usize) {
    MESSAGES.lock().unwrap().push((message, instance));
}

/// With one channel, eight bits, a loop and a function that is called.
fn turns() -> Result {
    let format = Format::new(22_050, 1, 8);
    // Whole cycles, so that the turns join without a jump.
    let data = format.tone(630, 100);
    let mut header = block(&data);
    header.flags = LOOP_STARTS | LOOP_ENDS;
    header.loops = 4;
    unsafe {
        let mut device = 0;
        let function = notice as *const () as usize;
        let open = waveOutOpen(&mut device, 0, &format, function, 77, BY_FUNCTION);
        check("waveOutOpen", open)?;
        waveOutPrepareHeader(device, &mut header, HEADER_SIZE);
        check(
            "waveOutWrite",
            waveOutWrite(device, &mut header, HEADER_SIZE),
        )?;
        while !is_done(&header) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        println!("vueltas: {} muestras", position(device, 2)?);
        check("waveOutClose", waveOutClose(device))?;
    }
    println!("  avisos: {:x?}", MESSAGES.lock().unwrap());
    Ok(())
}

/// Stopped halfway, what is left is given back without having sounded.
fn reset() -> Result {
    let format = Format::new(48_000, 2, 16);
    let data = vec![0; 48_000 * 4];
    let mut headers = [block(&data), block(&data)];
    unsafe {
        let mut device = 0;
        check(
            "waveOutOpen",
            waveOutOpen(&mut device, ANY, &format, 0, 0, 0),
        )?;
        check("waveOutPause", waveOutPause(device))?;
        for header in &mut headers {
            waveOutPrepareHeader(device, header, HEADER_SIZE);
            check("waveOutWrite", waveOutWrite(device, header, HEADER_SIZE))?;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        println!("en pausa: {}", position(device, 2)?);
        check("waveOutRestart", waveOutRestart(device))?;
        std::thread::sleep(std::time::Duration::from_millis(200));
        let moved = position(device, 2)?;
        println!("  después avanza: {}", (2_000..14_000).contains(&moved));
        check("waveOutReset", waveOutReset(device))?;
        println!(
            "  devueltos: {}, posición: {}",
            headers.iter().all(is_done),
            position(device, 2)?
        );
        check("waveOutClose", waveOutClose(device))?;
    }
    Ok(())
}

/// A WAV file in memory.
fn file() -> i32 {
    const MEMORY: u32 = 4;
    const NO_DEFAULT: u32 = 2;
    let format = Format::new(11_025, 1, 16);
    let data = format.tone(880, 400);
    let mut file = b"RIFF".to_vec();
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0");
    // SAFETY: the format has no gaps.
    file.extend(unsafe { core::slice::from_raw_parts((&raw const format).cast::<u8>(), 16) });
    file.extend(b"data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    unsafe { PlaySoundA(file.as_ptr(), 0, MEMORY | NO_DEFAULT) }
}

/// What only goes to the left is heard on both sides, if that is what has been chosen in windrost.
fn mono() -> Result {
    type Set = unsafe extern "system" fn(i32) -> i32;
    const ONLY_LEFT: u32 = 0xFFFF;
    let format = Format::new(48_000, 2, 16);
    let data = format.tone(800, 400);
    let mut header = block(&data);
    unsafe {
        let module = LoadLibraryA(c"mmdevapi.dll".as_ptr());
        let address = GetProcAddress(module, c"MiosSetMono".as_ptr());
        if address.is_null() {
            return Err("falta MiosSetMono".into());
        }
        let set = std::mem::transmute::<*const c_void, Set>(address);
        let event = CreateEventW(0, 0, 0, 0);
        let mut device = 0;
        let open = waveOutOpen(&mut device, ANY, &format, event, 0, BY_EVENT);
        check("waveOutOpen", open)?;
        check("waveOutSetVolume", waveOutSetVolume(device, ONLY_LEFT))?;
        set(1);
        waveOutPrepareHeader(device, &mut header, HEADER_SIZE);
        check(
            "waveOutWrite",
            waveOutWrite(device, &mut header, HEADER_SIZE),
        )?;
        while !is_done(&header) {
            if WaitForSingleObject(event, 5000) != 0 {
                return Err("el sonido mono no termina".into());
            }
        }
        // What the card still has.
        std::thread::sleep(std::time::Duration::from_millis(200));
        set(0);
        waveOutUnprepareHeader(device, &mut header, HEADER_SIZE);
        check("waveOutClose", waveOutClose(device))?;
    }
    Ok(())
}

pub fn run() -> Result {
    unsafe {
        let count = waveOutGetNumDevs();
        let mut capabilities = [0u8; 84];
        check(
            "waveOutGetDevCapsW",
            waveOutGetDevCapsW(0, capabilities.as_mut_ptr(), 84),
        )?;
        let name = capabilities[8..72].as_chunks::<2>().0;
        let name: Vec<u16> = name.iter().map(|&pair| u16::from_le_bytes(pair)).collect();
        let name = String::from_utf16_lossy(&name);
        println!("salidas: {count}, {}", name.trim_end_matches('\0'));
        let ask = |format| waveOutOpen(std::ptr::null_mut(), ANY, &format, 0, 0, 1);
        println!(
            "formatos: {} {} {}",
            ask(Format::new(96_000, 2, 24)),
            ask(Format::new(44_100, 2, 12)),
            ask(Format::new(500, 1, 8))
        );
    }
    blocks()?;
    turns()?;
    reset()?;
    println!("PlaySound: {}", file());
    mono()?;
    println!("ondas reproducidas");
    Ok(())
}
