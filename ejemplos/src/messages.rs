//! Test of the interrupts by message (MSI-X): `message_driver` drives the `igb` of QEMU, whose table
//! has ten.

use crate::edu_device::*;
use ordenes::devices;
use ordenes::drivers::{self, State};
use std::fs;
use std::thread;
use std::time::Duration;

const REPORT: u32 = order(0x800, 0);
const RAISE: u32 = order(0x801, 0);
const CHANGE: u32 = order(0x802, 0);

const SET: u32 = 0;
const MASK: u32 = 1;
const UNMASK: u32 = 2;

const FOLDER: &str = r"C:\Pruebas\messages";
const INF: &str = r"C:\Pruebas\messages\message_driver.inf";

/// That of the driver.
static INTERFACE: devices::Guid = devices::Guid(
    0x2B7E_4D19,
    0x93A5,
    0x4E0C,
    [0x8B, 0x61, 0xC4, 0xF0, 0x5A, 0x3D, 0x7E, 0x22],
);

struct Card(Device);

impl Card {
    fn open(id: &str) -> Self {
        let path = devices::interface(id, &INTERFACE).expect("it works");
        Self(Device::open(&path).expect("it can be opened"))
    }

    /// The version, how many messages, how many resources, and what was not right. Then, how many of
    /// each message have arrived, and in which processor the last one.
    fn report(&self) -> ([u32; 4], [u32; 10], [u32; 10]) {
        let mut data = [0; 96];
        assert_eq!(self.0.ask(REPORT, &[], &mut data), (0, 96));
        let (numbers, _) = data.as_chunks();
        let number = |at: usize| u32::from_le_bytes(numbers[at]);
        (
            std::array::from_fn(number),
            std::array::from_fn(|at| number(4 + at)),
            std::array::from_fn(|at| number(14 + at)),
        )
    }

    /// The card writes that of an entry, and only this message has to arrive, once.
    fn raise(&self, entry: u32, message: usize) {
        let (_, mut expected, _) = self.report();
        expected[message] += 1;
        assert_eq!(self.0.ask(RAISE, &entry.to_le_bytes(), &mut []), (0, 0));
        soon(|| self.report().1 == expected);
        check("what has arrived", self.report().1, expected);
    }

    fn change(&self, what: u32, entry: u32, message: u32) -> u32 {
        let data: Vec<u8> = [what, entry, message]
            .iter()
            .flat_map(|one| one.to_le_bytes())
            .collect();
        self.0.ask(CHANGE, &data, &mut []).0
    }
}

pub fn test() {
    const INVALID_PARAMETER: u32 = 87;
    const AFFINITY: &str = "Affinity Policy";
    const SPREAD: u32 = 5;
    let id = find_card().id;
    println!("{id}");
    _ = fs::create_dir_all(FOLDER);
    fs::write(INF, include_str!("../message_driver/message_driver.inf")).unwrap();
    let driver = format!(r"{FOLDER}\message_driver.dll");
    fs::copy(r"C:\Pruebas\message_driver.dll", driver).unwrap();
    let result = drivers::update_with(0, &id, INF);
    check("installing that of the card", result, Ok(false));
    let restart = || {
        let result = drivers::change(&id, State::Restarted);
        check("restarting the card", result, Ok(()));
        Card::open(&id)
    };

    let card = Card::open(&id);
    check("ten messages", card.report().0, [3, 10, 10, 0]);
    for entry in 0..10 {
        card.raise(entry, entry as usize);
    }
    check("another in an entry", card.change(SET, 3, 7), 0);
    card.raise(3, 7);
    card.raise(7, 7);
    check("its own again", card.change(SET, 3, 3), 0);
    card.raise(3, 3);
    let result = card.change(SET, 10, 0);
    check("an entry that there is not", result, INVALID_PARAMETER);
    let result = card.change(SET, 0, 10);
    check("a message that there is not", result, INVALID_PARAMETER);
    check("masking one", card.change(MASK, 4, 0), 0);
    let before = card.report().1;
    assert_eq!(card.0.ask(RAISE, &4u32.to_le_bytes(), &mut []), (0, 0));
    thread::sleep(Duration::from_millis(100));
    check("it does not arrive", card.report().1, before);
    check("unmasking it", card.change(UNMASK, 4, 0), 0);
    let mut after = before;
    after[4] += 1;
    soon(|| card.report().1 == after);
    check("it was waiting", card.report().1, after);
    check("all of them good", card.report().0, [3, 10, 10, 0]);
    drop(card);

    set_interrupts(&id, PROPERTIES, "MessageNumberLimit", 4);
    set_interrupts(&id, AFFINITY, "DevicePolicy", SPREAD);
    let card = restart();
    check("only four", card.report().0, [3, 4, 4, 0]);
    for entry in 0..4 {
        card.raise(entry, entry as usize);
    }
    // Those that are left over are the first message.
    card.raise(6, 0);
    let count = thread::available_parallelism().map_or(1, |count| count.get() as u32);
    let (_, _, processors) = card.report();
    let expected: Vec<u32> = (0..4).map(|message| message % count).collect();
    check("each one in its processor", &processors[..4], &expected[..]);
    drop(card);

    set_interrupts(&id, PROPERTIES, "MSISupported", 0);
    let card = restart();
    check("with its line", card.report().0, [2, 0, 0, 0]);
    drop(card);
    let name = find_card().id;
    check("it is still there", &name, &id);
    forget_interrupts(&id, PROPERTIES, "MessageNumberLimit");
    forget_interrupts(&id, AFFINITY, "DevicePolicy");
    check("removing it", drivers::remove("oem1.inf", true), Ok(()));
}
