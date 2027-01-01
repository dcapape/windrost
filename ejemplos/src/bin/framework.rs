//! Test of the drivers made with KMDF: `kmdf_driver` drives the `edu` of QEMU. It installs drivers and
//! loads code in the kernel, so it is only for windrost: it must never be among the ones that are
//! compared with Windows.

#[path = "../driver_question.rs"]
mod driver_question;
#[path = "../edu_device.rs"]
mod edu_device;

use edu_device::*;
use ordenes::drivers::{self, State};
use std::ffi::c_void;
use std::process::ExitCode;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};
use std::{fs, thread};

const WAIT: u32 = order(0x805, 0);
const LATER: u32 = order(0x806, 0);
const COUNTS: u32 = order(0x807, 0);
const COPY: u32 = order(0x802, 0);
const SEND: u32 = order(0x803, 1);

const FOLDER: &str = r"C:\Pruebas\framework";
const INF: &str = r"C:\Pruebas\framework\kmdf_driver.inf";

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CancelSynchronousIo(thread: *mut c_void) -> i32;
}

/// What the driver has counted.
fn counts(device: &Device) -> [u32; 6] {
    let mut data = [0; 24];
    check("the counts", device.ask(COUNTS, &[], &mut data), (0, 24));
    let (numbers, _) = data.as_chunks();
    std::array::from_fn(|at| u32::from_le_bytes(numbers[at]))
}

/// What does not end is cancelled.
fn cancel(id: &str) {
    use std::os::windows::io::AsRawHandle;
    const ABORTED: u32 = 995;
    let path = path_of(id);
    let waiting = thread::spawn(move || {
        let device = Device::open(&path).expect("it works");
        device.ask(WAIT, &[], &mut [])
    });
    thread::sleep(Duration::from_millis(300));
    check("it waits", waiting.is_finished(), false);
    // SAFETY: the thread is still there, because it has not been joined.
    let result = unsafe { CancelSynchronousIo(waiting.as_raw_handle().cast()) };
    check("cancelling it", result != 0, true);
    check("cancelled", waiting.join().unwrap(), (ABORTED, 0));
}

/// Several programs at once: the driver gives each one its turn.
fn together(id: &str) {
    let threads = (0..4u8).map(|number| {
        let path = path_of(id);
        thread::spawn(move || {
            let device = Device::open(&path).expect("it works");
            (0..50).all(|turn| {
                let data = vec![number * 50 + turn; 4000];
                let mut back = vec![0; 4000];
                let found = device.ask(COPY, &data, &mut back);
                found == (0, 4000) && back == data
            })
        })
    });
    let threads: Vec<_> = threads.collect();
    let all = threads.into_iter().all(|one| one.join().unwrap());
    check("several at once", all, true);
}

/// The other device that it drives has three interrupts, and the driver makes one more.
fn several_messages() {
    const RAISE: u32 = order(0x808, 0);
    const REPORT: u32 = order(0x809, 0);
    let id = find_card().id;
    println!("{id}");
    // The system may have found it in the store before.
    let result = drivers::update_with(0, &id, INF);
    let has_it = matches!(result, Ok(false) | Err(drivers::ALREADY_BEST));
    check("the card", has_it, true);
    for turn in 0..2 {
        let device = Device::open(&path_of(&id)).expect("it works");
        // What was not right, those that are on, how many of each one, and how many were left for later.
        let report = || {
            let mut data = [0; 40];
            assert_eq!(device.ask(REPORT, &[], &mut data), (0, 40));
            let (numbers, _) = data.as_chunks();
            std::array::from_fn(|at| u32::from_le_bytes(numbers[at]))
        };
        check("three are on", report(), [0, 3, 0, 0, 0, 0, 0, 0, 0, 0]);
        for message in [0u32, 1, 2, 2, 3] {
            let before = report().iter().sum::<u32>();
            let result = device.ask(RAISE, &message.to_le_bytes(), &mut []);
            check("raising it", result, (0, 0));
            if message != 3 {
                soon(|| report().iter().sum::<u32>() == before + 2);
            }
        }
        check("each one its own", report(), [0, 3, 1, 1, 2, 0, 1, 1, 2, 0]);
        drop(device);
        if turn == 0 {
            let result = drivers::change(&id, State::Restarted);
            check("restarting the card", result, Ok(()));
        }
    }
}

fn main() -> ExitCode {
    driver_question::answer();
    const INVALID_PARAMETER: u32 = 87;
    const INVALID_FUNCTION: u32 = 1;
    let id = find().id;
    println!("{id}");
    _ = fs::create_dir_all(FOLDER);
    fs::write(INF, include_str!("../../kmdf_driver/kmdf_driver.inf")).unwrap();
    let driver = format!(r"{FOLDER}\kmdf_driver.dll");
    fs::copy(r"C:\Pruebas\kmdf_driver.dll", driver).unwrap();
    // What is in the store is installed when the computer starts: that has to have ended.
    let start = Instant::now();
    let result = loop {
        let result = drivers::update_with(0, &id, INF);
        if result.is_ok() || start.elapsed() > Duration::from_secs(20) {
            break result;
        }
        thread::sleep(Duration::from_millis(200));
    };
    check("installing it", result, Ok(false));
    check_state("installed", 0);

    let device = Device::open(&path_of(&id)).expect("it works");
    use_it(&device, true);
    check(
        "prepared, on, and opened",
        counts(&device),
        [1, 1, 0, 1, 0, 0],
    );
    let mut back = [0; 5];
    check("later", device.ask(LATER, b"abcde", &mut back), (0, 5));
    check("turned around", &back, b"edcba");
    cancel(&id);
    together(&id);
    let result = device.ask(SEND, &[], &mut vec![0; 5000]);
    check("too much", result, (INVALID_PARAMETER, 0));
    let result = device.ask(order(0x8FF, 0), &[], &mut []);
    check("what there is not", result, (INVALID_FUNCTION, 0));
    check("five more opened", counts(&device), [1, 1, 0, 6, 5, 0]);
    let result = drivers::change(&id, State::Restarted);
    check("restarting it while it is open", result, Err(drivers::BUSY));
    drop(device);

    for _ in 0..3 {
        let result = drivers::change(&id, State::Disabled);
        check("disabling it", result, Ok(()));
        check_state("disabled", 22);
        let result = drivers::change(&id, State::Enabled);
        check("enabling it", result, Ok(()));
        check_state("enabled", 0);
    }
    let device = Device::open(&path_of(&id)).expect("it works");
    use_it(&device, true);
    check("it is another", counts(&device), [1, 1, 0, 1, 0, 0]);
    drop(device);
    use_line(&id);
    several_messages();
    check("removing it", drivers::remove("oem0.inf", true), Ok(()));
    check_state("removed", NO_DRIVER);
    println!("framework: {} wrong", WRONG.load(Relaxed));
    ExitCode::from((WRONG.load(Relaxed) != 0) as u8)
}
