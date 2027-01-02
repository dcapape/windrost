//! Test of the microphones that a driver offers, with `microphone_driver.sys`, which has a made-up one. It
//! loads code in the kernel, so it is only for windrost.

use ordenes::services::{Change, Manager, stop};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use std::{ptr, thread};

const NAME: &str = "WindrostMicrophone";
const FILE: &str = r"C:\Pruebas\microphone_driver.dll";
/// `SC_MANAGER_ALL_ACCESS` and `SERVICE_ALL_ACCESS`.
const ALL_MANAGER: u32 = 0xF_003F;
const EVERYTHING: u32 = 0xF_01FF;
const RATE: u32 = 48_000;
type Frame = [i16; 2];

/// `WAVEFORMATEX`.
#[repr(C, packed)]
struct Format {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes: u32,
    frame: u16,
    bits: u16,
    extra: u16,
}

/// `WAVEHDR`.
#[repr(C)]
struct Header {
    data: *mut Frame,
    size: u32,
    recorded: u32,
    user: usize,
    flags: u32,
    loops: u32,
    next: usize,
    reserved: usize,
}

#[link(name = "winmm")]
unsafe extern "system" {
    fn waveInGetNumDevs() -> u32;
    fn waveInOpen(
        device: *mut usize,
        number: u32,
        format: *const Format,
        callback: usize,
        instance: usize,
        flags: u32,
    ) -> u32;
    fn waveInPrepareHeader(device: usize, header: *mut Header, size: u32) -> u32;
    fn waveInUnprepareHeader(device: usize, header: *mut Header, size: u32) -> u32;
    fn waveInAddBuffer(device: usize, header: *mut Header, size: u32) -> u32;
    fn waveInStart(device: usize) -> u32;
    fn waveInReset(device: usize) -> u32;
    fn waveInClose(device: usize) -> u32;
}

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, Relaxed);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

/// So many milliseconds of sound, and how long it took. `meanwhile` is called once it has started.
fn record(milliseconds: u32, meanwhile: impl FnOnce()) -> Option<(Vec<Frame>, u128)> {
    const DONE: u32 = 1;
    const SIZE: u32 = size_of::<Header>() as u32;
    let format = Format {
        tag: 1,
        channels: 2,
        rate: RATE,
        bytes: RATE * 4,
        frame: 4,
        bits: 16,
        extra: 0,
    };
    let mut data = vec![[1; 2]; (RATE / 1000 * milliseconds) as usize];
    let mut header = Header {
        data: data.as_mut_ptr(),
        size: data.len() as u32 * 4,
        recorded: 0,
        user: 0,
        flags: 0,
        loops: 0,
        next: 0,
        reserved: 0,
    };
    // SAFETY: the header and its data are there until it is closed.
    unsafe {
        let mut device = 0;
        let opened = waveInOpen(&mut device, 0, &format, 0, 0, 0);
        if opened != 0 {
            println!("waveInOpen gives the error {opened}");
            return None;
        }
        waveInPrepareHeader(device, &mut header, SIZE);
        waveInAddBuffer(device, &mut header, SIZE);
        let start = Instant::now();
        waveInStart(device);
        meanwhile();
        let flags = &raw const header.flags;
        while ptr::read_volatile(flags) & DONE == 0 && start.elapsed() < Duration::from_secs(20) {
            thread::sleep(Duration::from_millis(5));
        }
        let took = start.elapsed().as_millis();
        waveInReset(device);
        waveInUnprepareHeader(device, &mut header, SIZE);
        waveInClose(device);
        data.truncate(header.recorded as usize / 4);
        Some((data, took))
    }
}

/// Each frame is the one after that before it, and its sides are opposites.
fn is_whole(frames: &[Frame]) -> bool {
    let follow = |two: &[Frame]| two[1][0] == two[0][0] % 30_000 + 1;
    let are_opposite = frames.iter().all(|&[left, right]| left == -right);
    frames.windows(2).all(follow) && are_opposite
}

fn load(manager: &Manager) {
    let service = manager.service(NAME, EVERYTHING).expect("the service");
    check("the driver starts", service.start(&[]).err(), None);
}

fn unload(manager: &Manager) {
    let result = stop(manager, NAME, Duration::from_secs(30));
    check("the driver stops", result.err(), None);
}

fn main() -> ExitCode {
    let manager = Manager::open(ALL_MANAGER).expect("the services");
    let new = Change {
        kind: Some(1),
        start: Some(3),
        path: Some(FILE.into()),
        ..Change::default()
    };
    let service = manager.create(NAME, &new).expect("the service");
    // SAFETY: it has no requirements.
    check("one to record", unsafe { waveInGetNumDevs() }, 1);
    let before = record(200, || {});
    let is_silent = before.is_some_and(|(all, _)| all.iter().all(|one| *one == [0; 2]));
    check("the card records silence", is_silent, true);

    load(&manager);
    for time in ["first", "second"] {
        let (frames, took) = record(1500, || {}).unwrap_or_default();
        println!(
            "{} frames in {took} ms, from {:?}",
            frames.len(),
            frames.first()
        );
        check(
            &format!("the {time} time, all"),
            frames.len(),
            RATE as usize * 3 / 2,
        );
        check("none is missing", is_whole(&frames), true);
        // The second one may go on with the first: there is hardly any time between them.
        if time == "first" {
            check("from the beginning", frames.first(), Some(&[1, -1]));
        }
        check("at its pace", (1450..1900).contains(&took), true);
    }

    // It leaves while it is being used.
    let (frames, _) = record(1000, || {
        thread::sleep(Duration::from_millis(300));
        unload(&manager);
    })
    .unwrap_or_default();
    check("it goes on without it", frames.len(), RATE as usize);
    let own = frames.iter().position(|one| *one == [0; 2]);
    let own = own.unwrap_or(frames.len());
    println!("{own} frames were of the driver");
    check("first its own", is_whole(&frames[..own]), true);
    check("some of them", (4800..43_200).contains(&own), true);
    let rest = frames[own..].iter().all(|one| *one == [0; 2]);
    check("and then silence", rest, true);

    load(&manager);
    let (frames, _) = record(300, || {}).unwrap_or_default();
    check(
        "it comes back",
        is_whole(&frames) && frames.len() == 14_400,
        true,
    );
    unload(&manager);
    check("it is deleted", service.delete().err(), None);

    let wrong = WRONG.load(Relaxed);
    println!("microphone: {wrong} wrong");
    ExitCode::from(u8::from(wrong != 0))
}
