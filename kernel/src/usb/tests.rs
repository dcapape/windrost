//! With `prueba=usb`: talks to a USB disc drive, which goes through all kinds of transfers. What the
//! adapters say of themselves is tested without any.

use super::xhci::{CLASS, Controller, Failure, Pipe, Speed};
use super::{Endpoint, Kind, describe, parse};
use crate::arch::pci;
use crate::scheduler;
use alloc::vec::Vec;

pub const COMMAND: &str = "prueba=usb";
const DISC: [u8; 3] = [8, 6, 0x50];

pub fn disc() {
    let device = pci::devices().find(|device| device.class() == CLASS);
    let mut controller = Controller::start(device.expect("no hay xHCI"), 0, &mut "").unwrap();
    scheduler::sleep_ms(200);
    controller.poll();
    assert!(controller.has_changes);
    let mut found = 0;
    for port in 1..=controller.port_count {
        if !controller.look(port).0 {
            continue;
        }
        let speed = controller.reset(port).unwrap();
        // It is opened several times, as if it were unplugged and plugged in again.
        for turn in 0..3 {
            if turn > 0 {
                controller.reset(port).unwrap();
            }
            let slot = controller.open(port, speed).unwrap();
            // Its memory is not given back until the controller has let go of it.
            // The first time, enough to go around the rings more than once.
            let rounds = if turn == 0 { 150 } else { 3 };
            let pipes = talk(&mut controller, slot, speed, rounds);
            assert!(controller.close(slot));
            found += pipes.is_some() as u32;
        }
    }
    assert_eq!(found, 3, "no hay una unidad de discos");
}

/// An adapter with Bluetooth and wifi: each half with what it uses, and in its order.
pub fn adapters() {
    const BULK: u8 = 2;
    const INTERRUPT: u8 = 3;
    let interface = |number: u8, other: u8, class: [u8; 3], endpoints: &[(u8, u8)]| {
        let [a, b, c] = class;
        let mut all = Vec::from([9, 4, number, other, endpoints.len() as u8, a, b, c, 0]);
        for &(address, kind) in endpoints {
            all.extend([7, 5, address, kind, 0, 2, 1]);
            // What only the fastest ones add.
            all.extend([6, 0x30, 0, 0, 0, 0]);
        }
        all
    };
    let bluetooth = [(0x81, INTERRUPT), (0x82, BULK), (0x02, BULK)];
    let wifi = [
        (0x84, BULK),
        (0x85, BULK),
        (0x08, BULK),
        (0x86, INTERRUPT),
        (0x04, BULK),
        (0x05, BULK),
        (0x06, BULK),
        (0x07, BULK),
        (0x09, BULK),
    ];
    let mut all = Vec::from([9, 2, 0, 0, 3, 1, 0, 0xE0, 50]);
    all.extend(interface(0, 0, [0xE0, 1, 1], &bluetooth));
    all.extend(interface(1, 0, [0xE0, 1, 1], &[]));
    all.extend(interface(1, 1, [0xE0, 1, 1], &[(0x83, INTERRUPT)]));
    all.extend(interface(3, 0, [0xFF; 3], &wifi));
    let (number, interfaces) = parse(&all).unwrap();
    assert_eq!(number, 1);
    let kinds: Vec<_> = interfaces.iter().map(|one| one.kind()).collect();
    assert_eq!(kinds, [Some(Kind::Radio), None, Some(Kind::Wireless)]);
    let used = |at: usize| -> Vec<u8> {
        let address = |one: Endpoint| one.number | u8::from(one.is_in) << 7;
        interfaces[at].used().into_iter().map(address).collect()
    };
    assert_eq!(used(0), [0x81, 0x82, 0x02]);
    assert_eq!(used(2), [0x84, 0x85, 8, 4, 5, 6, 7, 9]);
    // Anything else of a manufacturer is not one of them.
    for wrong in [&wifi[..8], &wifi[1..], &bluetooth] {
        let mut all = Vec::from([9, 2, 0, 0, 1, 1, 0, 0xE0, 50]);
        all.extend(interface(0, 0, [0xFF; 3], wrong));
        assert_eq!(parse(&all).unwrap().1[0].kind(), None);
    }
}

fn talk(controller: &mut Controller, slot: u8, speed: Speed, rounds: usize) -> Option<[Pipe; 2]> {
    const IS_READY: u8 = 0;
    const REQUEST_SENSE: u8 = 3;
    const INQUIRY: u8 = 0x12;
    const READ: u8 = 0x28;
    const SECTOR: usize = 2048;
    let configuration = describe(controller, slot).unwrap();
    let (number, interfaces) = parse(&configuration).unwrap();
    let interface = interfaces.iter().find(|one| one.class == DISC)?;
    // It does not have one with that number.
    let mut data = [0; 8];
    let wrong = controller.control(slot, [0x80, 6, 9, 0x77, 0, 0, 8, 0], &mut data);
    assert!(matches!(wrong, Err(Failure::Transfer(6))), "{wrong:?}");
    controller
        .control(slot, [0, 9, number, 0, 0, 0, 0, 0], &mut [])
        .unwrap();
    let bulk: Vec<Endpoint> = interface
        .endpoints
        .iter()
        .copied()
        .filter(|one| one.is_bulk)
        .collect();
    let mut pipes = controller.configure(slot, speed, &bulk).unwrap();
    let input = bulk.iter().position(|one| one.is_in).unwrap();
    let mut input = pipes.remove(input);
    let mut output = pipes.remove(0);

    let mut ask = |controller: &mut Controller, round: usize, order: &[u8], size: usize| {
        let mut message = Vec::from(*b"USBC");
        message.extend(7u32.to_le_bytes());
        message.extend((size as u32).to_le_bytes());
        message.extend([0x80, 0, order.len() as u8]);
        message.extend(order);
        message.resize(31, 0);
        assert!(output.send(controller, &message).unwrap());
        // That of VirtualBox refuses to be asked before it knows what is wanted.
        for _ in 0..200 {
            controller.poll();
            if output.is_sent(controller).unwrap() {
                break;
            }
            scheduler::sleep_ms(1);
        }
        let mut all = Vec::new();
        input.ask(controller);
        for _ in 0..200 {
            controller.poll();
            let mut has_more = false;
            while let Some(data) = input.receive(controller).unwrap() {
                all.extend(data);
                has_more = true;
            }
            // What was asked for, and how it went.
            if let Some(end) = all.windows(4).rposition(|four| four == b"USBS")
                && all.len() >= end + 13
            {
                let is_done = all[end + 12] == 0;
                all.truncate(end);
                return is_done.then_some(all);
            }
            if has_more {
                input.ask(controller);
                continue;
            }
            scheduler::sleep_ms(1);
        }
        let states: Vec<_> = bulk
            .iter()
            .map(|&one| (one, controller.state(slot, one)))
            .collect();
        panic!(
            "no contesta a {order:x?} en la vuelta {round}: {} {states:x?} {:x?}",
            all.len(),
            controller.last_events()
        );
    };
    for round in 0..rounds {
        let answer = ask(controller, round, &[INQUIRY, 0, 0, 0, 36, 0], 36).unwrap();
        assert_eq!((answer.len(), answer[0]), (36, 5));
    }
    // Until it is asked about it, it only says that there is a new disc.
    for _ in 0..5 {
        if ask(controller, 0, &[IS_READY, 0, 0, 0, 0, 0], 0).is_some() {
            break;
        }
        ask(controller, 0, &[REQUEST_SENSE, 0, 0, 0, 18, 0], 18);
    }
    const COUNT: u8 = 8;
    let place = [0, 0, 0, 16];
    let [a, b, c, d] = place;
    let order = [READ, 0, a, b, c, d, 0, 0, COUNT, 0];
    let sectors = ask(controller, 0, &order, SECTOR * usize::from(COUNT)).unwrap();
    assert_eq!(sectors.len(), SECTOR * usize::from(COUNT));
    assert_eq!(&sectors[1..6], b"CD001");
    Some([input, output])
}
