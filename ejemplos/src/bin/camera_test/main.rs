//! Test of `usb_camera.sys`, the driver of the cameras, with one that only exists in
//! `.github/usb_devices.py` (`boot.py --camera`). It installs a driver, so it is only for windrost.

#[path = "../../driver_question.rs"]
mod driver_question;
mod programs;
#[path = "../../../../drivers/usb_camera/src/shared.rs"]
mod shared;
mod window;

use ordenes::devices::{self, Guid};
use ordenes::drivers;
use shared::{Format, Image};
use std::ffi::c_void;
use std::fs::{self, File, OpenOptions};
use std::os::windows::io::AsRawHandle;
use std::process::ExitCode;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

const ID: &str = r"USB\VID_1209&PID_0006";
const FOLDER: &str = r"C:\Pruebas\usb_camera";
const NO_DRIVER: u32 = 28;

/// `KSCATEGORY_VIDEO_CAMERA`.
static CAMERAS: Guid = Guid(
    0xE532_3777,
    0xF976,
    0x4F5B,
    [0x9B, 0x55, 0xB9, 0x46, 0x99, 0xC4, 0x6E, 0x44],
);

static WRONG: AtomicU32 = AtomicU32::new(0);

#[link(name = "kernel32")]
unsafe extern "system" {
    fn DeviceIoControl(
        handle: *mut c_void,
        code: u32,
        input: *const c_void,
        input_size: u32,
        output: *mut c_void,
        output_size: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> i32;
}

fn check<T: PartialEq + std::fmt::Debug>(what: &str, result: T, expected: T) {
    match result == expected {
        true => println!("{what}: ok"),
        false => {
            WRONG.fetch_add(1, Relaxed);
            println!("{what}: WRONG, {result:?} and not {expected:?}");
        }
    }
}

fn wait(mut condition: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(60) {
        if condition() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// The function of the device that has the images.
fn camera() -> Option<devices::Device> {
    let all: Vec<_> = devices::list(false).into_iter().collect();
    let own = |one: &&devices::Device| one.id.starts_with(ID);
    let part = all.iter().filter(own).find(|one| one.id.contains("&MI_"));
    part.or(all.iter().find(own)).cloned()
}

fn problem() -> Option<u32> {
    camera().map(|one| one.problem)
}

fn path() -> String {
    let camera = camera();
    let path = camera.and_then(|one| devices::interface(&one.id, &CAMERAS));
    path.unwrap_or_default()
}

/// How it ends, and how much it gives.
fn ask(file: &File, code: u32, input: &[u8], output: &mut [u8]) -> (i32, usize) {
    let mut count = 0;
    // SAFETY: the sizes are those of the buffers.
    let result = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            code,
            input.as_ptr().cast(),
            input.len() as u32,
            output.as_mut_ptr().cast(),
            output.len() as u32,
            &mut count,
            null_mut(),
        )
    };
    let error = std::io::Error::last_os_error().raw_os_error().unwrap_or(-1);
    (if result != 0 { 0 } else { error }, count as usize)
}

fn open() -> File {
    let mut options = OpenOptions::new();
    options.read(true).write(true);
    options.open(path()).expect("it can be opened")
}

const HEAD: usize = size_of::<Image>();

fn next(file: &File, room: &mut [u8]) -> Option<(Image, usize)> {
    let (error, size) = ask(file, shared::NEXT, &[], room);
    if error != 0 {
        println!("an image that does not arrive: {error}");
        return None;
    }
    // SAFETY: it starts with one.
    let about = unsafe { room.as_ptr().cast::<Image>().read_unaligned() };
    Some((about, size - HEAD))
}

fn formats(file: &File) -> Vec<Format> {
    let mut room = vec![0; 4096];
    let (error, size) = ask(file, shared::LIST, &[], &mut room);
    check("its formats", error, 0);
    let all = room[..size].chunks_exact(size_of::<Format>());
    // SAFETY: they are four numbers.
    all.map(|one| unsafe { one.as_ptr().cast::<Format>().read_unaligned() })
        .collect()
}

/// Each point says which image it is of.
fn is_well(data: &[u8]) -> bool {
    const WIDTH: usize = 160;
    let first = data[0];
    let mut all = data.as_chunks::<2>().0.iter().enumerate();
    all.all(|(at, two)| {
        let place = (at % WIDTH + at / WIDTH) as u8;
        *two == [place.wrapping_add(first), 0x80]
    })
}

fn use_it() {
    let file = open();
    let all = formats(&file);
    let format = |kind, width, height| Format {
        kind,
        width,
        height,
        interval: 333_333,
    };
    let expected = vec![format(shared::YUY2, 160, 120), format(shared::MJPG, 64, 48)];
    check("which ones", all, expected);
    let mut room = vec![0; HEAD + 160 * 120 * 2];
    let before = ask(&file, shared::NEXT, &[], &mut room).0;
    check("before starting it", before != 0, true);
    check(
        "one that it does not have",
        ask(&file, shared::START, &[9, 0, 0, 0], &mut []).0,
        87,
    );

    check(
        "starting it",
        ask(&file, shared::START, &[0; 4], &mut []).0,
        0,
    );
    let other = open();
    let busy = ask(&other, shared::START, &[0; 4], &mut []).0;
    check("only one has it", busy != 0, true);
    let start = Instant::now();
    let (mut count, mut last) = (0, 0);
    for _ in 0..60 {
        let Some((about, size)) = next(&file, &mut room) else {
            break;
        };
        let data = &room[HEAD..][..size];
        if size != 160 * 120 * 2 || !is_well(data) || about.number <= last {
            check("an image", (size, about.number, last), (0, 0, 0));
            break;
        }
        last = about.number;
        count += 1;
    }
    println!(
        "{last} images in {} ms, and {count} read",
        start.elapsed().as_millis()
    );
    check("the images", count, 60);
    drop(other);
    check(
        "the other one does not stop it",
        next(&file, &mut room).is_some(),
        true,
    );
    check("stopping it", ask(&file, shared::STOP, &[], &mut []).0, 0);
    check("again", ask(&file, shared::STOP, &[], &mut []).0 != 0, true);

    check(
        "as JPEG",
        ask(&file, shared::START, &[1, 0, 0, 0], &mut []).0,
        0,
    );
    for _ in 0..5 {
        let found = next(&file, &mut room).map(|(_, size)| size);
        let ends = found.map(|size| [room[HEAD + 1], room[HEAD + size - 1]]);
        check("a JPEG", ends, Some([0xD8, 0xD9]));
    }
    // Closing it is enough.
    drop(file);
    let file = open();
    check(
        "after closing it",
        ask(&file, shared::START, &[0; 4], &mut []).0,
        0,
    );
    check("it works", next(&file, &mut room).is_some(), true);
}

fn main() -> ExitCode {
    driver_question::answer();
    check("it is there", wait(|| problem() == Some(NO_DRIVER)), true);
    _ = fs::create_dir_all(FOLDER);
    let inf = format!(r"{FOLDER}\usb_camera.inf");
    fs::write(
        &inf,
        include_str!("../../../../drivers/usb_camera/usb_camera.inf"),
    )
    .unwrap();
    fs::copy(
        r"C:\Pruebas\usb_camera.dll",
        format!(r"{FOLDER}\usb_camera.sys"),
    )
    .unwrap();
    check("installing it", drivers::install(0, &inf), Ok(false));
    check("installed", problem(), Some(0));
    use_it();

    programs::check_all();
    window::check_all();

    // While it is being used.
    let file = open();
    check(
        "starting it",
        ask(&file, shared::START, &[0; 4], &mut []).0,
        0,
    );
    let mut room = vec![0; HEAD + 160 * 120 * 2];
    check("it works", next(&file, &mut room).is_some(), true);
    println!("Quita la cámara.");
    let start = Instant::now();
    while next(&file, &mut room).is_some() && start.elapsed() < Duration::from_secs(30) {}
    drop(file);
    check("it is gone", wait(|| problem().is_none()), true);
    println!("Pon la cámara.");
    wait(|| problem() == Some(0));
    check("it comes back", problem(), Some(0));
    use_it();
    programs::check_all();

    let wrong = WRONG.load(Relaxed);
    println!("camera: {wrong} wrong");
    ExitCode::from(u8::from(wrong != 0))
}
