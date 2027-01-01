//! System time, in intervals of 100 ns since 1601, as in Windows. The machine's clock is read at
//! boot and ticks are counted from then on.

use crate::arch::apic;
use crate::arch::port::{inb, outb};
use crate::limine;
use crate::sync::SpinLock;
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

fn write_cmos(register: u8, value: u8) {
    // SAFETY: only the clock's registers are written, and only from `write_clock`.
    unsafe {
        outb(0x70, register);
        outb(0x71, value);
    }
}

/// The machine's clock, so that the time is still right at the next boot.
fn write_clock(date: Date) {
    const STOPPED: u8 = 0x80;
    let format = read_cmos(0x0B);
    // While it is stopped, it does not change halfway through.
    write_cmos(0x0B, format | STOPPED);
    let hour = match format & 2 {
        0 => (date.hour + 11) % 12 + 1,
        _ => date.hour,
    };
    let values = [
        (0, date.second),
        (2, date.minute),
        (4, hour),
        (7, date.day),
        (8, date.month),
        (9, date.year % 100),
    ];
    for (register, value) in values {
        let value = value as u8;
        let mut value = match format & 4 {
            0 => value / 10 << 4 | value % 10,
            _ => value,
        };
        if register == 4 && format & 2 == 0 && date.hour >= 12 {
            value |= 0x80;
        }
        write_cmos(register, value);
    }
    write_cmos(0x0B, format & !STOPPED);
}

fn read_clock() -> Date {
    // Seconds, minutes, hours, day, month and year.
    let read_all = || {
        /// It lasts two milliseconds at most, and each look takes about one microsecond: one that takes
        /// this much is not going to end.
        const LONGEST: u32 = 100_000;
        for _ in 0..LONGEST {
            if read_cmos(0x0A) & 0x80 == 0 {
                break;
            }
            core::hint::spin_loop();
        }
        [0, 2, 4, 7, 8, 9].map(read_cmos)
    };
    // Dos lecturas iguales: no ha cambiado a medias.
    let mut fields = read_all();
    for _ in 0..10 {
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

/// How much the time advances in each tick when it is right.
pub const TICK: u32 = 156_250;

/// How much it advances now, and since when. Zero while it is right.
static RATE: SpinLock<(u32, i64)> = SpinLock::new((0, 0));

fn gained((rate, since): (u32, i64)) -> i64 {
    match rate {
        0 => 0,
        rate => {
            let difference = i128::from(rate) - i128::from(TICK);
            (i128::from(uptime() - since) * difference / i128::from(TICK)) as i64
        }
    }
}

pub fn now() -> i64 {
    let rate = RATE.lock();
    boot_time() + uptime() + gained(*rate)
}

pub fn rate() -> Option<u32> {
    Some(RATE.lock().0).filter(|&rate| rate != 0)
}

/// Makes the time go faster or slower, to put it right little by little.
pub fn set_rate(new: Option<u32>) {
    let mut rate = RATE.lock();
    BOOT_TIME.fetch_add(gained(*rate), Ordering::Relaxed);
    *rate = (new.unwrap_or(0), uptime());
}

/// Sets the time and returns the one there was. `None` if the machine's clock cannot keep it.
pub fn set(new: i64) -> Option<i64> {
    change(|_| new)
}

/// Moves it that much, forwards or backwards.
pub fn shift(units: i64) {
    change(|before| before + units);
}

fn change(choose: impl FnOnce(i64) -> i64) -> Option<i64> {
    static SETTING: SpinLock<()> = SpinLock::new(());
    let _guard = SETTING.lock();
    let before = now();
    let new = choose(before);
    let date = Date::from_units(new);
    if !(2000..2100).contains(&date.year) {
        return None;
    }
    BOOT_TIME.fetch_add(new - before, Ordering::Relaxed);
    // The computer's own system may keep it in another way, as Windows does.
    if !limine::has(limine::IN_MEMORY) {
        write_clock(date);
    }
    Some(before)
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
