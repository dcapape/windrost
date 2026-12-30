//! With `prueba=touchpad`: a made-up touchpad moves the pointer in front of a program that looks at it.
//! There are none in the virtual machines. What the controller does is tested in `touchpad/tests`.

use super::serve;
use crate::process;
use crate::scheduler;
use ::i2c::Error;
use ::i2c::acpi::Place;
use ::i2c::panel::Bus;
use comun::nt::{Status, integrity};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

pub const COMMAND: &str = "prueba=touchpad";
const PROGRAM: &str = r"C:\Pruebas\bluetooth.exe";

/// A mouse with two buttons, its movement and nothing else.
const REPORTS: [u8; 39] = [
    0x05, 1, 0x09, 2, 0xA1, 1, 0x05, 9, 0x19, 1, 0x29, 2, 0x75, 1, 0x95, 2, 0x81, 2, 0x95, 6, 0x81,
    1, 0x05, 1, 0x09, 0x30, 0x09, 0x31, 0x15, 0x81, 0x25, 0x7F, 0x75, 8, 0x95, 2, 0x81, 6, 0xC0,
];

/// How many things it has to say: the answer to being reset, and then movements.
static WAITING: AtomicU32 = AtomicU32::new(0);

#[derive(Default)]
struct Simulated {
    is_ready: bool,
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
            8,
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
        let answer: &[u8] = match *sent {
            [0x20, 0] => &DESCRIPTION,
            [0x21, 0] => &REPORTS,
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
                    true => &[5, 0, 0, 3, 2],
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
        controller: 0,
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
            scheduler::sleep_ms(50);
        }
    });
    hand.unwrap();
    assert_eq!(
        process::run(PROGRAM, "pointer", false, integrity::HIGH),
        Ok(Status::SUCCESS)
    );
}
