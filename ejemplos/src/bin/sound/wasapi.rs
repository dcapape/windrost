//! WASAPI, with the volume of the program and that of everything.

use crate::{Result, tone};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

type Object = *mut c_void;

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
    fn CoTaskMemFree(block: *mut c_void);
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(security: usize, manual: i32, set: i32, name: usize) -> usize;
    fn WaitForSingleObject(handle: usize, milliseconds: u32) -> u32;
}

#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);

const fn guid(number: u128) -> Guid {
    Guid(
        (number >> 96) as u32,
        (number >> 80) as u16,
        (number >> 64) as u16,
        (number as u64).to_be_bytes(),
    )
}

const ENUMERATOR_CLASS: Guid = guid(0xBCDE0395_E52F_467C_8E3D_C4579291692E);
const ENUMERATOR: Guid = guid(0xA95664D2_9614_4F35_A746_DE8DB63617E6);
const CLIENT: Guid = guid(0x1CB9AD4C_DBFA_4C32_B178_C2F568A703B2);
const RENDER: Guid = guid(0xF294ACFC_3146_4483_A7BF_ADDCA7C260E2);
const CLOCK: Guid = guid(0xCD63314F_3FBA_4A1B_812C_EF96358728E7);
const PROGRAM_VOLUME: Guid = guid(0x87CE5498_68D6_44E5_9215_6DA47EF883D8);
const MANAGER: Guid = guid(0x77AA99A0_1BD6_484F_8BC7_2C654C9A9B6F);
const CONTROL: Guid = guid(0xBFB7FF88_7239_4FC9_8FA2_07C950BE9C6D);
const VOLUME: Guid = guid(0x5CDF2C82_841E_4546_9722_0CF74078229A);

/// Calls function number `$index` of an object, with those types.
macro_rules! call {
    ($object:expr, $index:literal $(, $argument:expr => $kind:ty)*) => {{
        let table = *$object.cast::<*const *const c_void>();
        let function: unsafe extern "system" fn(Object $(, $kind)*) -> i32 =
            std::mem::transmute(*table.add($index));
        function($object $(, $argument)*)
    }};
}

fn check(what: &str, status: i32) -> Result {
    match status {
        0.. => Ok(()),
        status => Err(format!("{what} da el error {status:#x}").into()),
    }
}

/// Another interface, or what a client or a device gives.
macro_rules! obtain {
    ($what:literal, $object:expr, $index:literal, $id:expr $(, $argument:expr => $kind:ty)*) => {{
        let mut target: Object = ptr::null_mut();
        let status = call!($object, $index, &$id => *const Guid $(, $argument => $kind)*,
            &mut target => *mut Object);
        check($what, status)?;
        target
    }};
}

unsafe fn text(units: *mut u16) -> String {
    unsafe {
        let length = (0..).take_while(|&at| *units.add(at) != 0).count();
        let text = String::from_utf16_lossy(std::slice::from_raw_parts(units, length));
        CoTaskMemFree(units.cast());
        text
    }
}

unsafe fn device() -> Result<Object> {
    unsafe {
        let mut enumerator = ptr::null_mut();
        let status = CoCreateInstance(&ENUMERATOR_CLASS, 0, 23, &ENUMERATOR, &mut enumerator);
        check("CoCreateInstance", status)?;
        let mut device: Object = ptr::null_mut();
        let recording = call!(enumerator, 4, 1 => u32, 0 => u32, &mut device => *mut Object);
        println!("para grabar: {recording:#x}");
        let status = call!(enumerator, 4, 0 => u32, 0 => u32, &mut device => *mut Object);
        check("GetDefaultAudioEndpoint", status)?;
        let mut name = ptr::null_mut();
        check("GetId", call!(device, 5, &mut name => *mut *mut u16))?;
        println!("salida: {}", text(name));
        let mut store: Object = ptr::null_mut();
        check(
            "OpenPropertyStore",
            call!(device, 4, 0 => u32, &mut store => *mut Object),
        )?;
        let key = (guid(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), 14u32);
        let mut value = [0u64; 3];
        let status = call!(store, 5, &key => *const (Guid, u32), &mut value => *mut [u64; 3]);
        check("GetValue", status)?;
        println!("  tipo {}: {}", value[0], text(value[1] as *mut u16));
        call!(store, 2);
        call!(enumerator, 2);
        Ok(device)
    }
}

/// The way the program fills the buffer, with a format or that of the mix.
unsafe fn play(device: Object, own: Option<&[u8]>, pitch: u32, milliseconds: u32) -> Result {
    const BY_EVENT: u32 = 0x4_0000;
    const CONVERTS: u32 = 0x8000_0000;
    unsafe {
        let client = obtain!("Activate", device, 3, CLIENT, 23 => u32, 0 => usize);
        let mut mix: *mut u8 = ptr::null_mut();
        check("GetMixFormat", call!(client, 8, &mut mix => *mut *mut u8))?;
        let mix_bytes = std::slice::from_raw_parts(mix, 40).to_vec();
        let format = own.unwrap_or(&mix_bytes);
        let mut closest: *mut c_void = ptr::null_mut();
        let supported = call!(client, 7, 0 => u32, format.as_ptr() => *const u8,
            &mut closest => *mut *mut c_void);
        println!(
            "formato admitido: {supported}, propone otro: {}",
            !closest.is_null()
        );
        CoTaskMemFree(closest);
        CoTaskMemFree(mix.cast());
        let flags = BY_EVENT | if own.is_some() { CONVERTS } else { 0 };
        let plain = call!(client, 3, 0 => u32, BY_EVENT => u32, 0 => i64, 0 => i64,
            format.as_ptr() => *const u8, 0 => usize);
        if own.is_some() {
            println!("  sin pedir que lo convierta: {plain:#x}");
            check(
                "Initialize",
                call!(client, 3, 0 => u32, flags => u32, 0 => i64, 0 => i64,
                    format.as_ptr() => *const u8, 0 => usize),
            )?;
        } else {
            check("Initialize", plain)?;
        }
        let early = call!(client, 10);
        let event = CreateEventW(0, 0, 0, 0);
        check("SetEventHandle", call!(client, 13, event => usize))?;
        println!("  empezar sin suceso: {early:#x}");
        let mut size = 0;
        check("GetBufferSize", call!(client, 4, &mut size => *mut u32))?;
        let render = obtain!("GetService", client, 14, RENDER);
        let clock = obtain!("GetService", client, 14, CLOCK);
        let short = |at: usize| u16::from_le_bytes([format[at], format[at + 1]]);
        let rate = u32::from_le_bytes([format[4], format[5], format[6], format[7]]);
        let (channels, bits) = (short(2) as usize, short(14));
        let total = (rate * milliseconds / 1000) as usize;
        let mut written = 0;
        let mut fill = || -> Result<bool> {
            let mut waiting = 0;
            check(
                "GetCurrentPadding",
                call!(client, 6, &mut waiting => *mut u32),
            )?;
            let count = ((size - waiting) as usize).min(total - written);
            if count == 0 {
                return Ok(waiting > 0 || written < total);
            }
            let mut data: *mut u8 = ptr::null_mut();
            let status = call!(render, 3, count as u32 => u32, &mut data => *mut *mut u8);
            check("GetBuffer", status)?;
            for index in 0..count * channels {
                let sample = tone(pitch, rate, written + index / channels);
                match bits {
                    24 => {
                        let whole = (sample * 8_388_607.0) as i32;
                        let bytes = whole.to_le_bytes();
                        data.add(index * 3).copy_from(bytes.as_ptr(), 3);
                    }
                    _ => data.cast::<f32>().add(index).write(sample as f32),
                }
            }
            written += count;
            let status = call!(render, 4, count as u32 => u32, 0 => u32);
            check("ReleaseBuffer", status)?;
            Ok(true)
        };
        fill()?;
        check("Start", call!(client, 10))?;
        println!("  empezar dos veces: {:#x}", call!(client, 10));
        let (mut frequency, mut last) = (0, (0, 0));
        check("GetFrequency", call!(clock, 3, &mut frequency => *mut u64))?;
        let mut goes_forward = true;
        while fill()? {
            if WaitForSingleObject(event, 5000) != 0 {
                return Err("nadie pide más sonido".into());
            }
            let mut now = (0u64, 0u64);
            let status = call!(clock, 4, &mut now.0 => *mut u64, &mut now.1 => *mut u64);
            check("GetPosition", status)?;
            goes_forward &= now.0 >= last.0 && now.1 > last.1;
            last = now;
        }
        // What was taken last still has to be heard.
        std::thread::sleep(std::time::Duration::from_millis(200));
        let mut end = 0u64;
        call!(clock, 4, &mut end => *mut u64, ptr::null_mut() => *mut u64);
        println!(
            "  la posición avanza: {goes_forward}, y acaba en {} ms",
            (end * 1000 + frequency / 2) / frequency
        );
        check("Stop", call!(client, 11))?;
        println!("  parar dos veces: {}", call!(client, 11));
        check("Reset", call!(client, 12))?;
        for object in [clock, render, client] {
            call!(object, 2);
        }
    }
    Ok(())
}

unsafe fn volumes(device: Object) -> Result {
    unsafe {
        let client = obtain!("Activate", device, 3, CLIENT, 23 => u32, 0 => usize);
        let mut mix: *mut u8 = ptr::null_mut();
        call!(client, 8, &mut mix => *mut *mut u8);
        check(
            "Initialize",
            call!(client, 3, 0 => u32, 0 => u32, 1_000_000 => i64, 0 => i64, mix => *mut u8,
                0 => usize),
        )?;
        CoTaskMemFree(mix.cast());
        let own = obtain!("GetService", client, 14, PROGRAM_VOLUME);
        check("SetMasterVolume", call!(own, 3, 0.25 => f32, 0 => usize))?;
        // Whoever makes the list of programs sees it.
        let manager = obtain!("Activate", device, 3, MANAGER, 23 => u32, 0 => usize);
        let mut list: Object = ptr::null_mut();
        check(
            "GetSessionEnumerator",
            call!(manager, 5, &mut list => *mut Object),
        )?;
        let mut count = 0;
        call!(list, 3, &mut count => *mut i32);
        for index in 0..count {
            let mut session: Object = ptr::null_mut();
            check(
                "GetSession",
                call!(list, 4, index => i32, &mut session => *mut Object),
            )?;
            let control = obtain!("QueryInterface", session, 0, CONTROL);
            let volume = obtain!("QueryInterface", session, 0, PROGRAM_VOLUME);
            let (mut process, mut level) = (0, 0.0);
            call!(control, 14, &mut process => *mut u32);
            call!(volume, 4, &mut level => *mut f32);
            if process == std::process::id() {
                println!("volumen de este programa: {level}");
            }
            for object in [volume, control, session] {
                call!(object, 2);
            }
        }
        check("SetMasterVolume", call!(own, 3, 1.0 => f32, 0 => usize))?;

        let all = obtain!("Activate", device, 3, VOLUME, 23 => u32, 0 => usize);
        let read = || {
            let (mut scalar, mut decibels, mut is_muted) = (0f32, 0f32, 0);
            call!(all, 9, &mut scalar => *mut f32);
            call!(all, 8, &mut decibels => *mut f32);
            call!(all, 15, &mut is_muted => *mut i32);
            println!("volumen: {scalar:.2}, {decibels:.1} dB, en silencio: {is_muted}");
        };
        read();
        let mut before = 0f32;
        call!(all, 9, &mut before => *mut f32);
        check(
            "SetMasterVolumeLevelScalar",
            call!(all, 7, 0.5 => f32, 0 => usize),
        )?;
        check("SetMute", call!(all, 14, 1 => i32, 0 => usize))?;
        read();
        println!("  otra vez: {}", call!(all, 14, 1 => i32, 0 => usize));
        call!(all, 14, 0 => i32, 0 => usize);
        // It sounds a quarter as loud, which is half of the control.
        play(device, None, 1200, 400)?;
        call!(all, 7, before => f32, 0 => usize);
        read();
        for object in [all, list, manager, own, client] {
            call!(object, 2);
        }
    }
    Ok(())
}

pub fn run() -> Result {
    unsafe {
        check("CoInitializeEx", CoInitializeEx(0, 0))?;
        let device = device()?;
        play(device, None, 1000, 500)?;
        // 96 kHz, two channels and 24 bits.
        let mut own = vec![1, 0, 2, 0];
        own.extend(96_000u32.to_le_bytes());
        own.extend(576_000u32.to_le_bytes());
        own.extend([6, 0, 24, 0, 0, 0]);
        play(device, Some(&own), 700, 500)?;
        volumes(device)?;
        // With all the processors busy it must not be cut either.
        let is_over = AtomicBool::new(false);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| while !is_over.load(Relaxed) {});
            }
            println!("con ocho hilos sin parar:");
            let result = play(device, None, 500, 1000);
            is_over.store(true, Relaxed);
            result
        })?;
        call!(device, 2);
    }
    println!("sonido compartido");
    Ok(())
}
