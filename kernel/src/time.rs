//! System time, in intervals of 100 ns since 1601, as in Windows. The machine's clock is read at
//! boot and ticks are counted from then on.

use crate::arch::apic;
use crate::arch::port::{inb, outb};
pub use comun::date::{Date, UNITS_PER_SECOND};
use core::sync::atomic::{AtomicI64, Ordering};

static BOOT_TIME: AtomicI64 = AtomicI64::new(0);

fn read_cmos(register: u8) -> u8 {
    // SAFETY: reading the clock's registers has no effects.
    unsafe {
        outb(0x70, register);
        inb(0x71)
    }
}

fn read_clock() -> Date {
    // Seconds, minutes, hours, day, month and year.
    let read_all = || {
        while read_cmos(0x0A) & 0x80 != 0 {
            core::hint::spin_loop();
        }
        [0, 2, 4, 7, 8, 9].map(read_cmos)
    };
    // Dos lecturas iguales: no ha cambiado a medias.
    let mut fields = read_all();
    loop {
        let again = read_all();
        if again == fields {
            break;
        }
        fields = again;
    }
    let format = read_cmos(0x0B);
    let afternoon = format & 2 == 0 && fields[2] & 0x80 != 0;
    fields[2] &= 0x7F;
    if format & 4 == 0 {
        fields = fields.map(|bcd| (bcd >> 4) * 10 + (bcd & 0xF));
    }
    let [second, minute, mut hour, day, month, year] = fields.map(i64::from);
    if format & 2 == 0 {
        hour = hour % 12 + if afternoon { 12 } else { 0 };
    }
    Date {
        year: 2000 + year,
        month,
        day,
        hour,
        minute,
        second,
    }
}

pub fn init() {
    BOOT_TIME.store(read_clock().to_units(), Ordering::Relaxed);
}

pub fn now() -> i64 {
    boot_time() + uptime()
}

pub fn boot_time() -> i64 {
    BOOT_TIME.load(Ordering::Relaxed)
}

/// Time since boot. It never goes backwards.
pub fn uptime() -> i64 {
    static LATEST: AtomicI64 = AtomicI64::new(0);
    // If the counter has just wrapped around and the tick has yet to be added, an earlier value
    // would come out.
    let now = apic::elapsed_units(UNITS_PER_SECOND as u64) as i64;
    now.max(LATEST.fetch_max(now, Ordering::Relaxed))
}
