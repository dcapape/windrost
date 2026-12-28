//! Timers that can be waited on.

use crate::{CloseHandle, GetLastError, Handle, check, sleep, wide};
use std::ptr::null;
use std::time::{Instant, SystemTime};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CancelWaitableTimer(timer: Handle) -> i32;
    fn CreateWaitableTimerExW(
        security: *const u8,
        name: *const u16,
        flags: u32,
        access: u32,
    ) -> Handle;
    fn CreateWaitableTimerW(security: *const u8, manual: i32, name: *const u16) -> Handle;
    fn OpenWaitableTimerW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn SetWaitableTimer(
        timer: Handle,
        due: *const i64,
        period: i32,
        routine: usize,
        argument: usize,
        resume: i32,
    ) -> i32;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn WaitForMultipleObjects(count: u32, handles: *const Handle, all: i32, ms: u32) -> u32;
}

const ALL: u32 = 0x1F_0003;
const UNITS_PER_MS: i64 = 10_000;

fn set(timer: Handle, ms: i64, period: i32) -> i32 {
    let due = -ms * UNITS_PER_MS;
    // SAFETY: the pointer is valid during the call.
    unsafe { SetWaitableTimer(timer, &due, period, 0, 0, 0) }
}

fn wait(timer: Handle, ms: u32) -> u32 {
    // SAFETY: if it is not valid, it fails.
    unsafe { WaitForSingleObject(timer, ms) }
}

pub fn run() {
    let name = wide("Local\\vigilancia-temporizador");
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let timer = CreateWaitableTimerExW(null(), null(), 0, ALL);
        println!("sin poner: {:#x}", wait(timer, 50));
        let start = Instant::now();
        println!("puesto: {} {:#x}", set(timer, 200, 0), wait(timer, 3000));
        let elapsed = start.elapsed().as_millis();
        check("a su hora", (180..600).contains(&elapsed));
        println!("solo una vez: {:#x}", wait(timer, 50));

        let start = Instant::now();
        set(timer, 100, 100);
        let waits: Vec<u32> = (0..3).map(|_| wait(timer, 3000)).collect();
        check(
            "se repite",
            (280..900).contains(&start.elapsed().as_millis()),
        );
        println!("{waits:?}");
        println!(
            "quitado: {} {:#x}",
            CancelWaitableTimer(timer),
            wait(timer, 200)
        );

        // It is brought forward while another thread waits for it.
        set(timer, 60_000, 0);
        let start = Instant::now();
        let waiter = std::thread::spawn(move || wait(timer, 20_000));
        sleep(100);
        set(timer, 50, 0);
        println!("adelantado: {:#x}", waiter.join().unwrap());
        check("no espera la hora vieja", start.elapsed().as_secs() < 5);

        let manual = CreateWaitableTimerW(null(), 1, name.as_ptr());
        let other = OpenWaitableTimerW(ALL, 0, name.as_ptr());
        // A time that has already passed, counted from 1601.
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap();
        let past = (now.as_secs() as i64 + 11_644_473_600 - 5) * 1000 * UNITS_PER_MS;
        SetWaitableTimer(other, &past, 0, 0, 0, 0);
        println!("sigue activo: {} {}", wait(manual, 1000), wait(manual, 0));
        let both = [timer, manual];
        println!(
            "cuál de los dos: {}",
            WaitForMultipleObjects(2, both.as_ptr(), 0, 1000)
        );
        let missing = wide("Local\\vigilancia-no-existe");
        println!(
            "no existe: {} {}",
            OpenWaitableTimerW(ALL, 0, missing.as_ptr()),
            GetLastError()
        );
        for handle in [timer, manual, other] {
            CloseHandle(handle);
        }
    }
}
