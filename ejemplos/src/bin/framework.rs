//! Test of the drivers made with KMDF: `kmdf_driver` drives the `edu` of QEMU. It installs drivers and
//! loads code in the kernel, so it is only for windrost: it must never be among the ones that are
//! compared with Windows.

#[path = "../driver_question.rs"]
mod driver_question;
#[path = "../edu_device.rs"]
mod edu_device;

use edu_device::*;
use ordenes::devices;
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

/// The driver is also that of a bus, with what the program says in it.
fn children(id: &str) {
    const ADD: u32 = order(0x80A, 0);
    const REMOVE: u32 = order(0x80B, 0);
    const CHILDREN: u32 = order(0x80C, 0);
    const EXISTS: u32 = 0x4000_0000;
    const NO_SUCH_DEVICE: u32 = 0xC000_000E;
    /// That of each one of them.
    static INTERFACE: devices::Guid = devices::Guid(
        0x8C2B_1E5B,
        0x6D0F,
        0x4C37,
        [0x9E, 0x42, 0x5A, 0x77, 0x10, 0xC3, 0xE0, 0xD1],
    );
    let all = || -> Vec<devices::Device> {
        let all = devices::list(false).into_iter();
        all.filter(|one| one.parent == id).collect()
    };
    let path = |number: u32| -> String {
        let end = format!("&{number}");
        let one = all().into_iter().find(|one| one.id.ends_with(&end));
        let path = one.and_then(|one| devices::interface(&one.id, &INTERFACE));
        path.unwrap_or_default()
    };
    let open = |path: &str| Device::open(path).expect("it works");
    let number = |device: &Device| {
        let mut data = [0; 4];
        let result = device.ask(0x0022_2000, &[], &mut data);
        (result, u32::from_le_bytes(data))
    };
    let device = open(&path_of(id));
    let order = |code: u32, number: u32| {
        let mut data = [0; 4];
        let result = device.ask(code, &number.to_le_bytes(), &mut data);
        check("the order", result, (0, 4));
        u32::from_le_bytes(data)
    };
    let count = || {
        let mut data = [0; 8];
        check("counting", device.ask(CHILDREN, &[], &mut data), (0, 8));
        let (numbers, _) = data.as_chunks();
        [0, 1].map(|at| u32::from_le_bytes(numbers[at]))
    };

    check("there is always one", all().len(), 1);
    check(
        "the number of that one",
        number(&open(&path(0))),
        ((0, 4), 0),
    );
    check("adding one", order(ADD, 1), 0);
    check("adding it again", order(ADD, 1), EXISTS);
    check("one that does not work", order(ADD, 9), 0);
    check("adding another", order(ADD, 2), 0);
    let is_there = |number: u32| !path(number).is_empty();
    check("they arrive", soon(|| is_there(1) && is_there(2)), true);
    check("how many", (all().len(), count()), (3, [3, 3]));
    for one in [1, 2] {
        check("its number", number(&open(&path(one))), ((0, 4), one));
        let link = format!(r"\\.\windrost_port_{one}");
        check("by its name", number(&open(&link)), ((0, 4), one));
    }
    let one = all().into_iter().find(|one| one.id.ends_with("&1"));
    let one = one.expect("it has been opened");
    println!("{}", one.id);
    check(
        "how it is",
        (&one.name[..], one.problem, one.is_disabled()),
        ("Test port", 0, false),
    );
    check("its name", one.id.starts_with(r"WINDROST\TestPort\"), true);

    check("removing one", order(REMOVE, 1), 0);
    check("it goes", soon(|| all().len() == 2), true);
    check("removing it again", order(REMOVE, 1), NO_SUCH_DEVICE);
    check(
        "its link",
        Device::open(r"\\.\windrost_port_1").err(),
        Some(2),
    );
    let opened = open(&path(2));
    check("removing one which is open", order(REMOVE, 2), 0);
    check("nobody else opens it", soon(|| !is_there(2)), true);
    check("it no longer answers", number(&opened).0.0 != 0, true);
    drop(opened);
    check(
        "one is left",
        (soon(|| all().len() == 1), count()),
        (true, [1, 0]),
    );
    check("it comes back", order(ADD, 2), 0);
    check("it can be opened", soon(|| is_there(2)), true);
    drop(device);

    let opened = open(&path(2));
    let result = drivers::change(id, State::Restarted);
    check("with one open", result, Err(drivers::BUSY));
    check("it still works", number(&opened), ((0, 4), 2));
    drop(opened);
    check(
        "disabling the bus",
        drivers::change(id, State::Disabled),
        Ok(()),
    );
    check("with all that it has", all().len(), 0);
    check(
        "enabling the bus",
        drivers::change(id, State::Enabled),
        Ok(()),
    );
    check("as at the start", all().len(), 1);
    check("the same as before", number(&open(&path(0))), ((0, 4), 0));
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
    children(&id);
    use_line(&id);
    several_messages();
    check("removing it", drivers::remove("oem0.inf", true), Ok(()));
    check_state("removed", NO_DRIVER);
    println!("framework: {} wrong", WRONG.load(Relaxed));
    ExitCode::from((WRONG.load(Relaxed) != 0) as u8)
}
