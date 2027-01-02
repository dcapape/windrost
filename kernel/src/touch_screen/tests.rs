//! With `prueba=pantalla-tactil`: a made-up touch screen through I2C, which its driver, the service of
//! every day, reads for a program that looks at where the fingers fall. There are none in the virtual
//! machines. What the controller does is tested in `i2c/tests`.

use super::serve;
use crate::{process, scheduler, session};
use ::i2c::Error;
use ::i2c::acpi::{Place, Seat};
use ::i2c::hid::Bus;
use comun::nt::{Status, boot, integrity};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const COMMAND: &str = "prueba=pantalla-tactil";
const PROGRAM: &str = r"C:\Pruebas\touch.exe";

/// With room for two fingers: whether each one touches, which one it is and where, up to 4095.
const FINGER: [u8; 44] = [
    0x05, 0x0D, 0x09, 0x22, 0xA1, 2, 0x25, 1, 0x75, 8, 0x95, 1, 0x09, 0x42, 0x81,
    2, // touches
    0x25, 10, 0x09, 0x51, 0x81, 2, // which one
    0x05, 1, 0x26, 0xFF, 0x0F, 0x75, 16, 0x09, 0x30, 0x81, 2, 0x09, 0x31, 0x81, 2, // where
    0xC0, 0x05, 0x0D, 0x75, 8, 0x15, 0,
];
const START: [u8; 8] = [0x05, 0x0D, 0x09, 0x04, 0xA1, 1, 0x85, 1];
const END: [u8; 9] = [0x25, 2, 0x95, 1, 0x09, 0x54, 0x81, 2, 0xC0];
const DESCRIPTOR: usize = START.len() + 2 * FINGER.len() + END.len();
const REPORT: usize = 14;

/// What the hand does, over and over: one touch in the middle and then, with two fingers, one at each
/// side, all of them halfway down.
fn report(turn: u32) -> [u8; 2 + REPORT] {
    const MIDDLE: u16 = 2048;
    let fingers = match turn % 200 {
        0..10 => [Some(MIDDLE), None],
        100..110 => [Some(MIDDLE / 2), Some(MIDDLE / 2 * 3)],
        _ => [None; 2],
    };
    let mut data = [0; 2 + REPORT];
    (data[0], data[2]) = (data.len() as u8, 1);
    for (at, place) in data[3..15].chunks_exact_mut(6).enumerate() {
        place[1] = at as u8;
        if let Some(x) = fingers[at] {
            place[0] = 1;
            place[2..4].copy_from_slice(&x.to_le_bytes());
            place[4..].copy_from_slice(&MIDDLE.to_le_bytes());
        }
    }
    data[15] = 2;
    data
}

/// How many things it has to say: the answer to being reset, and then reports.
static WAITING: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Simulated {
    is_ready: bool,
    turn: u32,
}

impl Bus for Simulated {
    fn exchange(&mut self, address: u8, sent: &[u8], received: &mut [u8]) -> Result<(), Error> {
        assert_eq!(address, 0x10);
        let mut description = [0; 30];
        let numbers = [
            30,
            0x100,
            DESCRIPTOR as u16,
            0x21,
            0x24,
            2 + REPORT as u16,
            0,
            0,
        ];
        let more = [0x22, 0x23, 0x1234, 0x0001, 0x0100];
        let all = numbers.into_iter().chain(more);
        for (place, number) in description.chunks_exact_mut(2).zip(all) {
            place.copy_from_slice(&number.to_le_bytes());
        }
        let mut descriptor = [0; DESCRIPTOR];
        let parts = [&START[..], &FINGER, &FINGER, &END];
        for (place, byte) in descriptor.iter_mut().zip(parts.into_iter().flatten()) {
            *place = *byte;
        }
        let report = report(self.turn);
        let answer: &[u8] = match *sent {
            [0x20, 0] => &description,
            [0x21, 0] => &descriptor,
            [0x22, 0, 0, 8] => &[],
            [0x22, 0, 0, 1] => {
                WAITING.store(1, Relaxed);
                &[]
            }
            [] if WAITING.load(Relaxed) == 0 => &[0, 0],
            [] => {
                WAITING.fetch_sub(1, Relaxed);
                match core::mem::replace(&mut self.is_ready, true) {
                    false => &[0, 0],
                    true => {
                        self.turn += 1;
                        &report
                    }
                }
            }
            _ => panic!("orden desconocida: {sent:x?}"),
        };
        received.fill(0);
        let count = answer.len().min(received.len());
        received[..count].copy_from_slice(&answer[..count]);
        Ok(())
    }

    fn pause(&mut self, ms: u64) {
        scheduler::sleep_ms(ms);
    }
}

pub fn fingers() {
    // The driver is a service, and it is opened as in any computer.
    session::start(false).unwrap();
    assert!(session::wait(boot::READY, Some(60_000)));
    let place = Place {
        controller: Seat::Pci(0x15, 0),
        addresses: [0x10].into(),
        descriptions: [0x20].into(),
        signal: None,
    };
    let signal = Some(|| WAITING.load(Relaxed) != 0);
    let thread = scheduler::spawn("pantalla táctil", super::PRIORITY, move || {
        serve(&mut Simulated::default(), &place, signal).unwrap();
    });
    thread.unwrap();
    let hand = scheduler::spawn("mano", scheduler::NORMAL, || {
        scheduler::sleep_ms(1000);
        loop {
            if WAITING.load(Relaxed) < 4 {
                WAITING.fetch_add(1, Relaxed);
            }
            scheduler::sleep_ms(10);
        }
    });
    hand.unwrap();
    assert_eq!(
        process::run(PROGRAM, "i2c", false, integrity::HIGH),
        Ok(Status::SUCCESS)
    );
}
