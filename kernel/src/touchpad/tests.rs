//! With `prueba=touchpad`: a made-up touchpad moves the pointer, scrolls and clicks in front of a program that
//! looks at it.
//! There are none in the virtual machines. What the controller does is tested in `touchpad/tests`.

use super::serve;
use crate::process;
use crate::scheduler;
use ::i2c::Error;
use ::i2c::acpi::{Place, Seat};
use ::i2c::panel::Bus;
use comun::nt::{Status, integrity};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const COMMAND: &str = "prueba=touchpad";
const PROGRAM: &str = r"C:\Pruebas\bluetooth.exe";

/// A precision one of 100 by 60 millimetres, with room for two fingers, and the mode that it is told. It
/// has no mouse: `i2c/tests` tests those that only have that.
const REPORTS: [u8; 104] = [
    0x05, 0x0D, 0x09, 0x05, 0xA1, 1, 0x85, 4, 0xA4, // touchpad, its report
    0x09, 0x22, 0xA1, 2, 0x25, 1, 0x09, 0x42, 0x75, 8, 0x95, 1, 0x81, 2, // whether it touches
    0x05, 1, 0x26, 0xB0, 0x04, 0x75, 16, 0x09, 0x30, 0x81, 2, // 1200
    0x26, 0xD0, 0x02, 0x09, 0x31, 0x81, 2, 0xC0, 0xB4, 0xA4, // 720
    0x09, 0x22, 0xA1, 2, 0x25, 1, 0x09, 0x42, 0x75, 8, 0x95, 1, 0x81, 2, // the other finger
    0x05, 1, 0x26, 0xB0, 0x04, 0x75, 16, 0x09, 0x30, 0x81, 2, //
    0x26, 0xD0, 0x02, 0x09, 0x31, 0x81, 2, 0xC0, 0xB4, //
    0x75, 8, 0x95, 1, 0x09, 0x54, 0x81, 2, 0xC0, // how many there are
    0x05, 0x0D, 0x09, 0x0E, 0xA1, 1, 0x85, 3, 0x09, 0x52, 0x75, 8, 0x95, 1, 0xB1, 2,
    0xC0, // mode
];
const REPORT: usize = 12;

/// What the hand does, over and over: a finger goes down and to the right, two go down, and two tap.
fn report(turn: u32) -> [u8; 2 + REPORT] {
    const MOVE: u32 = 10;
    const SCROLL: u32 = 20;
    const TAP: u32 = 2;
    const LIFT: u32 = 1;
    let turn = turn % (MOVE + SCROLL + TAP + 3 * LIFT);
    let two = |by: u32| [Some((300, 200 + by)), Some((600, 200 + by))];
    let fingers = match turn {
        0..MOVE => [Some((300 + turn * 12, 300 + turn * 12)), None],
        MOVE => [None; 2],
        turn if turn <= MOVE + SCROLL => two((turn - MOVE) * 12),
        turn if turn == MOVE + SCROLL + LIFT => [None; 2],
        turn if turn <= MOVE + SCROLL + LIFT + TAP => two(0),
        _ => [None; 2],
    };
    let mut data = [0; 2 + REPORT];
    data[0] = data.len() as u8;
    data[2] = 4;
    for (place, finger) in data[3..13].chunks_exact_mut(5).zip(fingers) {
        if let Some((x, y)) = finger {
            place[0] = 1;
            place[1..3].copy_from_slice(&(x as u16).to_le_bytes());
            place[3..].copy_from_slice(&(y as u16).to_le_bytes());
        }
    }
    data[13] = fingers.iter().flatten().count().max(1) as u8;
    data
}

/// How many things it has to say: the answer to being reset, and then movements.
static WAITING: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Simulated {
    is_ready: bool,
    turn: u32,
}

impl Bus for Simulated {
    fn exchange(&mut self, address: u8, sent: &[u8], received: &mut [u8]) -> Result<(), Error> {
        const DESCRIPTION: [u8; 30] = [
            30,
            0,
            0,
            1,
            REPORTS.len() as u8,
            0,
            0x21,
            0,
            0x24,
            0,
            2 + REPORT as u8,
            0,
            0,
            0,
            0,
            0,
            0x22,
            0,
            0x23,
            0,
            1,
            0,
            2,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        ];
        assert_eq!(address, 0x2C);
        let report = report(self.turn);
        let answer: &[u8] = match *sent {
            [0x20, 0] => &DESCRIPTION,
            [0x21, 0] => &REPORTS,
            [0x22, 0, 0, 8] => &[],
            [0x22, 0, 0, 1] => {
                WAITING.store(1, Relaxed);
                &[]
            }
            // The finger mode, in its report 3.
            [0x22, 0, 0x33, 3, 0x23, 0, 4, 0, 3, 3] => &[],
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

pub fn pointer() {
    let place = Place {
        controller: Seat::Memory(0),
        addresses: [0x2C].into(),
        descriptions: [0x20].into(),
        signal: None,
    };
    let signal = Some(|| WAITING.load(Relaxed) != 0);
    let thread = scheduler::spawn("panel táctil", super::PRIORITY, move || {
        serve(&mut Simulated::default(), &place, signal).unwrap();
    });
    thread.unwrap();
    let hand = scheduler::spawn("mano", scheduler::NORMAL, || {
        scheduler::sleep_ms(1000);
        loop {
            WAITING.fetch_add(1, Relaxed);
            scheduler::sleep_ms(10);
        }
    });
    hand.unwrap();
    assert_eq!(
        process::run(PROGRAM, "pointer", false, integrity::HIGH),
        Ok(Status::SUCCESS)
    );
}
