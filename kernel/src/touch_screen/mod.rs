//! The touch screens of the laptops and tablets, which are connected through I2C. Here they are only
//! found, started and read: what they say is offered to the programs as that of a USB one, and the
//! driver, which is one of them, does not know the difference (`usuario/touchscreen`).

pub mod tests;

use crate::memory::OutOfMemory;
use crate::usb::offered::{Given, Order};
use crate::{i2c, inventory, power, println, scheduler};
use ::i2c::Error;
use ::i2c::acpi::{self, Place};
use ::i2c::hid::{Bus, Kind, Link};
use ::usb::hid;
use alloc::vec::Vec;
use comun::device::{Device, TOUCH_SCREEN};
use comun::nt::Status;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// Like that of the touchpad.
const PRIORITY: u8 = 20;

/// Starts each one in a thread of its own. It says nothing if the computer has none.
pub fn init() -> Result<(), OutOfMemory> {
    let tables: Vec<&[u8]> = power::tables_with_code().collect();
    let (places, unknown) = acpi::others(&tables);
    if unknown != 0 {
        println!("I2C: {unknown} dispositivos están en un controlador que no se conoce");
    }
    for place in places {
        scheduler::spawn("pantalla táctil", PRIORITY, move || {
            let result = i2c::open(place.controller)
                .and_then(|mut bus| serve(&mut bus, &place, i2c::watch(place.signal)));
            if let Err(error) = result {
                println!("Pantalla táctil: {}", i2c::explain(error));
            }
        })?;
    }
    Ok(())
}

fn is_touch_screen(one: &hid::Device) -> bool {
    let first = one.collections.first();
    first.is_some_and(|one| u32::from(one.page) << 16 | u32::from(one.usage) == TOUCH_SCREEN)
}

/// Only returns if it is not a touch screen, or if it cannot be used.
fn serve(
    bus: &mut impl Bus,
    place: &Place,
    mut signal: Option<impl FnMut() -> bool>,
) -> Result<(), Error> {
    const ATTEMPTS: usize = 3;
    /// In a row. After that, it is not coming back.
    const MOST_FAILURES: usize = 100;
    /// How often it is asked, in milliseconds, and how often it is looked at whether someone wants it.
    const OFTEN: u64 = 8;
    const SELDOM: u64 = 50;
    /// What it may have kept since before anyone listened.
    const MOST_OLD: usize = 64;

    let mut attempts = (1..=ATTEMPTS).map(|attempt| {
        if attempt > 1 {
            bus.pause(200);
        }
        Link::start(bus, place, signal.as_mut())
    });
    let first = attempts.next().expect("hay al menos un intento");
    let (mut link, descriptor) =
        first.or_else(|error| attempts.find_map(Result::ok).ok_or(error))?;
    let collections = hid::parse(&descriptor).unwrap_or_default();
    if !collections.iter().any(is_touch_screen) {
        return Ok(());
    }
    println!(
        "Pantalla táctil: {:04x}:{:04x}, {}",
        link.vendor,
        link.product,
        if link.has_signal {
            "avisa"
        } else {
            "se le pregunta"
        }
    );
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let device = Device {
        place: COUNT.fetch_add(1, Relaxed),
        vendor: link.vendor,
        product: link.product,
        revision: link.version.into(),
        ..Device::EMPTY
    };
    // This one looks at it often enough: nobody has to wake it up.
    let given = Given::new(&device, descriptor, collections, || {});
    inventory::add_parts(&given.parts);
    let mut signal = signal.filter(|_| link.has_signal);

    let mut failures = 0;
    while failures < MOST_FAILURES {
        given.serve(|order| obey(&link, bus, order));
        if !given.is_open() {
            bus.pause(SELDOM);
            continue;
        }
        if given.take_stale() {
            for _ in 0..MOST_OLD {
                if !matches!(link.read(bus), Ok(Some(_))) {
                    break;
                }
            }
        }
        if signal.as_mut().is_some_and(|signal| !signal()) {
            bus.pause(1);
            continue;
        }
        match link.read(bus) {
            Ok(Some(report)) => {
                failures = 0;
                given.deliver(report);
                if signal.is_some() {
                    continue; // there may be another one
                }
            }
            Ok(None) => failures = 0,
            Err(_) => failures += 1,
        }
        bus.pause(OFTEN);
    }
    inventory::remove_parts(&given.parts);
    Err(Error::NoAnswer)
}

/// Programs always give the number of a report, which is zero if the device does not number them.
fn obey(link: &Link, bus: &mut impl Bus, order: Order) -> Result<Vec<u8>, Status> {
    let kind_of = |kind| match kind {
        hid::Kind::Input => Kind::Input,
        hid::Kind::Output => Kind::Output,
        hid::Kind::Feature => Kind::Feature,
    };
    let result = match order {
        Order::Set(kind, data) => {
            let (number, value) = data.split_first().ok_or(Status::INVALID_PARAMETER)?;
            let number = Some(*number).filter(|&number| number != 0);
            link.set(bus, kind_of(kind), number, value)
                .map(|()| Vec::new())
        }
        Order::Get(kind, 0, size) => link.get(bus, kind_of(kind), None, size).map(|mut data| {
            data.insert(0, 0);
            data
        }),
        Order::Get(kind, number, size) => link.get(bus, kind_of(kind), Some(number), size),
    };
    result.map_err(|error| match error {
        Error::TimedOut => Status::IO_TIMEOUT,
        _ => Status::UNSUCCESSFUL,
    })
}
