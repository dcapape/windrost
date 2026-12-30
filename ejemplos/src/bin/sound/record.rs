//! Recording, with `waveIn` and with WASAPI. The machine of the tests has a microphone that is
//! always silent: what is looked at is that the silence arrives, whole and at its pace.

use crate::Result;
use crate::com::{Guid, Object, call, check, guid};
use crate::wasapi::{
    CLIENT, CoTaskMemFree, CreateEventW, WaitForSingleObject, endpoint, obtain, text,
};
use crate::wave::{DONE, Format, HEADER_SIZE, Header};
use std::ptr;
use std::thread::sleep;
use std::time::{Duration, Instant};

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveInAddBuffer(device: usize, header: *mut Header, size: u32) -> u32;
    fn waveInClose(device: usize) -> u32;
    fn waveInGetDevCapsW(device: usize, target: *mut u8, size: u32) -> u32;
    fn waveInGetNumDevs() -> u32;
    fn waveInGetPosition(device: usize, target: *mut [u32; 3], size: u32) -> u32;
    fn waveInOpen(
        device: *mut usize,
        number: u32,
        format: *const Format,
        callback: usize,
        instance: usize,
        flags: u32,
    ) -> u32;
    fn waveInPrepareHeader(device: usize, header: *mut Header, size: u32) -> u32;
    fn waveInReset(device: usize) -> u32;
    fn waveInStart(device: usize) -> u32;
    fn waveInStop(device: usize) -> u32;
    fn waveInUnprepareHeader(device: usize, header: *mut Header, size: u32) -> u32;
}

const CAPTURE: Guid = guid(0xC8ADBD64_E71E_48A0_A4DE_185C395CD317);
const VOLUME: Guid = guid(0x87CE5498_68D6_44E5_9215_6DA47EF883D8);

fn done(what: &str, result: u32) -> Result {
    match result {
        0 => Ok(()),
        result => Err(format!("{what} da el error {result}").into()),
    }
}

/// Is it about that many milliseconds? The card gives the sound in bites, and starting takes time.
fn is_about(found: u128, wanted: u128) -> bool {
    (wanted - wanted / 5..=wanted + 150).contains(&found)
}

/// With four blocks of a tenth of a second.
unsafe fn waves(rate: u32, channels: u16, bits: u16) -> Result {
    const BY_EVENT: u32 = 0x5_0000;
    const BLOCKS: usize = 4;
    let format = Format::new(rate, channels, bits);
    let silence = if bits == 8 { 128 } else { 0 };
    let size = (rate / 10) as usize * format.frame as usize;
    unsafe {
        let event = CreateEventW(0, 0, 0, 0);
        let mut device = 0;
        let opened = waveInOpen(&mut device, 0, &format, event, 0, BY_EVENT);
        done("waveInOpen", opened)?;
        // Not what there may be in them already.
        let mut data = vec![vec![0x55_u8; size]; BLOCKS];
        let mut headers: Vec<Header> = data.iter_mut().map(|one| Header::new(one)).collect();
        for header in &mut headers {
            done("preparar", waveInPrepareHeader(device, header, HEADER_SIZE))?;
            done("añadir", waveInAddBuffer(device, header, HEADER_SIZE))?;
        }
        let busy = waveInClose(device);
        let start = Instant::now();
        done("waveInStart", waveInStart(device))?;
        while !headers.iter().all(|header| header.has(DONE)) {
            if WaitForSingleObject(event, 5000) != 0 {
                return Err("no llega el sonido".into());
            }
        }
        let taken = start.elapsed().as_millis();
        let is_whole = headers.iter().all(|one| one.recorded as usize == size);
        let is_silent = data.iter().flatten().all(|&byte| byte == silence);
        let mut position = [2, 0, 0];
        waveInGetPosition(device, &mut position, 12);
        println!("{rate} Hz, {channels} canales, {bits} bits: cerrar mientras: {busy}");
        println!(
            "  enteros: {is_whole}, silencio: {is_silent}, a su ritmo: {}, posición: {}",
            is_about(taken, 400),
            position[1]
        );
        if !is_about(taken, 400) {
            println!("  ha tardado {taken} ms");
        }

        // One that is not filled up.
        let first = &mut headers[0];
        done("añadir", waveInAddBuffer(device, first, HEADER_SIZE))?;
        sleep(Duration::from_millis(60));
        done("waveInStop", waveInStop(device))?;
        let is_part = first.has(DONE) && (1..=size as u32).contains(&first.recorded);
        done("añadir", waveInAddBuffer(device, first, HEADER_SIZE))?;
        done("waveInReset", waveInReset(device))?;
        let is_empty = first.has(DONE) && first.recorded == 0;
        println!("  al parar: {is_part}, y al olvidarlo: {is_empty}");
        for header in &mut headers {
            done("soltar", waveInUnprepareHeader(device, header, HEADER_SIZE))?;
        }
        done("waveInClose", waveInClose(device))
    }
}

/// Half a second, with the format of the mix or another one.
unsafe fn shared(device: Object, own: Option<&Format>) -> Result {
    const BY_EVENT: u32 = 0x4_0000;
    const CONVERTS: u32 = 0x8000_0000;
    const IS_CUT: u32 = 1;
    unsafe {
        let client = obtain!("Activate", device, 3, CLIENT, 23 => u32, 0 => usize);
        let mut mix: *mut u8 = ptr::null_mut();
        check("GetMixFormat", call!(client, 8, &mut mix => *mut *mut u8))?;
        let format: *const Format = own.map_or(mix.cast_const().cast(), ptr::from_ref);
        let (rate, frame) = ((*format).rate, (*format).frame as usize);
        let flags = BY_EVENT | if own.is_some() { CONVERTS } else { 0 };
        let status = call!(client, 3, 0 => u32, flags => u32, 2_000_000 => i64, 0 => i64,
            format => *const Format, 0 => usize);
        CoTaskMemFree(mix.cast());
        check("Initialize", status)?;
        let event = CreateEventW(0, 0, 0, 0);
        check("SetEventHandle", call!(client, 13, event => usize))?;
        let capture = obtain!("GetService", client, 14, CAPTURE);
        let volume = obtain!("GetService", client, 14, VOLUME);
        let mut level = 0f32;
        check("GetMasterVolume", call!(volume, 4, &mut level => *mut f32))?;
        let start = Instant::now();
        check("Start", call!(client, 10))?;
        let (mut frames, mut is_silent, mut is_cut, mut follows) = (0u64, true, false, true);
        while frames < rate as u64 / 2 {
            if WaitForSingleObject(event, 5000) != 0 {
                return Err("no llega el sonido".into());
            }
            loop {
                let mut next = 0;
                check(
                    "GetNextPacketSize",
                    call!(capture, 5, &mut next => *mut u32),
                )?;
                if next == 0 {
                    break;
                }
                let mut data: *mut u8 = ptr::null_mut();
                let (mut count, mut flags) = (0, 0);
                let (mut position, mut time) = (0u64, 0u64);
                let status = call!(capture, 3, &mut data => *mut *mut u8, &mut count => *mut u32,
                    &mut flags => *mut u32, &mut position => *mut u64, &mut time => *mut u64);
                check("GetBuffer", status)?;
                let bytes = std::slice::from_raw_parts(data, count as usize * frame);
                is_silent &= bytes.iter().all(|&byte| byte == 0);
                is_cut |= flags & IS_CUT != 0;
                follows &= position == frames && count == next && time != 0;
                frames += count as u64;
                check("ReleaseBuffer", call!(capture, 4, count => u32))?;
            }
        }
        let taken = start.elapsed().as_millis();
        check("Stop", call!(client, 11))?;
        check("Reset", call!(client, 12))?;
        println!(
            "  volumen {level}, silencio: {is_silent}, con cortes: {is_cut}, seguido: {follows}"
        );
        println!("  a su ritmo: {}", is_about(taken, 500));
        if !is_about(taken, 500) {
            println!("  ha tardado {taken} ms");
        }
        for object in [volume, capture, client] {
            call!(object, 2);
        }
    }
    Ok(())
}

pub fn run() -> Result {
    unsafe {
        let mut capabilities = [0u8; 80];
        waveInGetDevCapsW(0, capabilities.as_mut_ptr(), 80);
        let name = capabilities[8..72].as_chunks().0.iter();
        let name: Vec<u16> = name.map(|&unit| u16::from_le_bytes(unit)).collect();
        let name = String::from_utf16_lossy(&name);
        println!(
            "{} para grabar: {}",
            waveInGetNumDevs(),
            name.trim_end_matches('\0')
        );
        waves(48_000, 2, 16)?;
        waves(16_000, 1, 16)?;
        waves(11_025, 1, 8)?;

        let device = endpoint(1)?;
        let mut name = ptr::null_mut();
        check("GetId", call!(device, 5, &mut name => *mut *mut u16))?;
        println!("entrada: {}", text(name));
        shared(device, None)?;
        shared(device, Some(&Format::new(16_000, 1, 16)))?;
        call!(device, 2);
    }
    println!("sonido grabado");
    Ok(())
}
