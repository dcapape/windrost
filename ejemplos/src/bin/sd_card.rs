//! Test of `sd_host.sys`, the driver of the SD card readers, with the reader of QEMU. It installs a driver,
//! so it is only for windrost. Whoever starts the machine puts the cards in and takes them out when it is
//! said here.

#[path = "../driver_question.rs"]
mod driver_question;

use ordenes::devices::{Device, Sheet, key, list};
use ordenes::drivers::{self, State};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread;
use std::time::{Duration, Instant};

const FOLDER: &str = r"C:\Pruebas\sd_host";
const NO_DRIVER: u32 = 28;
const DISABLED: u32 = 22;

static WRONG: AtomicU32 = AtomicU32::new(0);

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

fn reader() -> Option<Device> {
    let mut all = list(false).into_iter();
    all.find(|one| Sheet::open(&one.id).text(&key::SERVICE) == "windrost_sd_host" || is_reader(one))
}

fn is_reader(device: &Device) -> bool {
    use ordenes::devices::Value;
    let ids = Sheet::open(&device.id).get(&key::COMPATIBLE);
    matches!(ids, Some(Value::Texts(ids)) if ids.iter().any(|id| id == r"PCI\CC_080501"))
}

fn is_there() -> bool {
    fs::metadata(r"D:\").is_ok()
}

/// Different in each place, so that one that goes somewhere else is noticed.
fn pattern(size: usize, start: u32) -> Vec<u8> {
    let words = (0..size as u32 / 4).map(|at| (at ^ start).wrapping_mul(0x9E37_79B1));
    words.flat_map(u32::to_le_bytes).collect()
}

fn use_card(turn: u32) {
    const SIZE: usize = 6 << 20;
    let what = |text: &str| format!("card {turn}: {text}");
    let path = r"D:\big.bin";
    let data = pattern(SIZE, turn);
    let start = Instant::now();
    check(&what("writing"), fs::write(path, &data).is_ok(), true);
    let mut file = File::options().read(true).write(true).open(path).unwrap();
    // In the middle, and not in whole sectors.
    let piece = pattern(5000, !turn);
    file.seek(SeekFrom::Start(1_234_567)).unwrap();
    file.write_all(&piece).unwrap();
    check(&what("saving"), file.sync_all().is_ok(), true);
    drop(file);
    let mut expected = data;
    expected[1_234_567..][..piece.len()].copy_from_slice(&piece);
    let mut found = Vec::new();
    let read = File::open(path).and_then(|mut file| file.read_to_end(&mut found));
    check(&what("reading"), read.ok(), Some(SIZE));
    check(&what("it is the same"), found == expected, true);
    println!("in {} ms", start.elapsed().as_millis());
}

fn install() -> String {
    fs::create_dir_all(FOLDER).unwrap();
    let inf = format!(r"{FOLDER}\sd_host.inf");
    fs::write(&inf, include_str!("../../../drivers/sd_host/sd_host.inf")).unwrap();
    fs::copy(r"C:\Pruebas\sd_host.dll", format!(r"{FOLDER}\sd_host.sys")).unwrap();
    let device = reader().expect("there is a reader");
    check("it has no driver", device.problem, NO_DRIVER);
    let result = drivers::update_with(0, &device.id, &inf);
    check("installing it", result, Ok(false));
    device.id
}

fn main() -> ExitCode {
    driver_question::answer();
    // What is in the store is installed when the computer starts: that has to have ended.
    let known = |id: &str| {
        let path = format!(r"HKLM\SYSTEM\CurrentControlSet\Enum\{id}");
        let key = ordenes::registry::Path::parse(&path);
        key.is_some_and(|key| key.open(ordenes::registry::READ).is_ok())
    };
    _ = ordenes::services::Manager::open(1)
        .map(|manager| manager.service("windrost_sd_host", 1).is_ok());
    check(
        "it is seen",
        wait(|| reader().is_some_and(|one| known(&one.id))),
        true,
    );
    let id = install();
    let problem = || reader().map(|one| one.problem);
    check("it works", problem(), Some(0));

    check("the first card", wait(is_there), true);
    use_card(1);

    // With something open, it is not left.
    let open = File::open(r"D:\big.bin").unwrap();
    check(
        "with something open",
        drivers::change(&id, State::Disabled).is_err(),
        true,
    );
    check("it goes on", problem(), Some(0));
    check("and so does the card", wait(is_there), true);
    drop(open);
    check(
        "disabling it",
        drivers::change(&id, State::Disabled),
        Ok(()),
    );
    check("it says it", problem(), Some(DISABLED));
    check("its drive is gone", is_there(), false);
    check("enabling it", drivers::change(&id, State::Enabled), Ok(()));
    check("its drive comes back", wait(is_there), true);
    let data = fs::read(r"D:\big.bin").map(|data| data.len());
    check("with what it had", data.ok(), Some(6 << 20));

    println!("Saca la tarjeta.");
    check("without a card", wait(|| !is_there()), true);
    println!("Pon la otra tarjeta.");
    check("the second card", wait(is_there), true);
    check(
        "it is another one",
        fs::exists(r"D:\big.bin").ok(),
        Some(false),
    );
    use_card(2);

    // In the middle of writing it.
    let mut file = File::create(r"D:\cut.bin").unwrap();
    println!("Saca la otra tarjeta.");
    let piece = pattern(1 << 20, 3);
    let fails = wait(|| {
        file.write_all(&piece)
            .and_then(|()| file.sync_all())
            .is_err()
    });
    check("it fails", fails, true);
    drop(file);
    check("and it goes away", wait(|| !is_there()), true);

    check("removing it", drivers::remove("oem0.inf", true), Ok(()));
    check("without a driver", problem(), Some(NO_DRIVER));
    let wrong = WRONG.load(Relaxed);
    println!("sd: {wrong} wrong");
    ExitCode::from(u8::from(wrong != 0))
}
