//! La hora y los avisos. Como en Windows, un solo hilo del programa atiende todos los
//! avisos y llama a sus funciones una tras otra.

use alloc::vec::Vec;
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicU32, Ordering};

const NO_ERROR: u32 = 0;
/// `TIMERR_NOCANDO`.
const CANNOT: u32 = 97;

/// Lo más fino que espera el núcleo, que cuenta el tiempo cien veces por segundo.
const FINEST_PERIOD: u32 = 10;
const LONGEST_PERIOD: u32 = 1_000_000;

const INFINITE: u32 = u32::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: u64) -> u64;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetCurrentThreadId() -> u32;
    fn GetTickCount64() -> u64;
    fn SetEvent(event: u64) -> i32;
    fn SetThreadPriority(thread: u64, priority: i32) -> i32;
    fn WaitForSingleObject(handle: u64, milliseconds: u32) -> u32;
    fn WaitOnAddress(address: *const AtomicU32, old: *const u32, size: usize, ms: u32) -> i32;
    fn WakeByAddressAll(address: *const AtomicU32);
}

fn now() -> u64 {
    // SAFETY: no tiene requisitos.
    unsafe { GetTickCount64() }
}

#[unsafe(no_mangle)]
pub extern "system" fn timeGetTime() -> u32 {
    now() as u32
}

// --- Precisión ---

/// Las que ha pedido el programa y no ha devuelto.
static PERIODS: Lock<Vec<u32>> = Lock::new(Vec::new());

/// No se puede esperar con más precisión de la que ya hay, y se dice.
#[unsafe(no_mangle)]
pub extern "system" fn timeBeginPeriod(period: u32) -> u32 {
    if period < FINEST_PERIOD {
        return CANNOT;
    }
    PERIODS.lock().push(period);
    NO_ERROR
}

#[unsafe(no_mangle)]
pub extern "system" fn timeEndPeriod(period: u32) -> u32 {
    let mut periods = PERIODS.lock();
    match periods.iter().position(|&begun| begun == period) {
        Some(index) => {
            periods.swap_remove(index);
            NO_ERROR
        }
        None => CANNOT,
    }
}

/// `TIMECAPS`: la precisión más fina y la más gruesa.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeGetDevCaps(target: *mut [u32; 2], size: u32) -> u32 {
    if target.is_null() || (size as usize) < size_of::<[u32; 2]>() {
        return CANNOT;
    }
    unsafe { *target = [FINEST_PERIOD, LONGEST_PERIOD] };
    NO_ERROR
}

// --- Avisos ---

/// `TIMECALLBACK`: el aviso, dos valores sin uso y, en medio, el del programa.
type Callback = unsafe extern "system" fn(u32, u32, u64, u64, u64);

#[derive(Clone, Copy)]
enum Action {
    Call(Callback, u64),
    SetEvent(u64),
}

#[derive(Clone, Copy)]
struct Timer {
    id: u32,
    /// Cuándo toca, en milisegundos desde el arranque.
    due: u64,
    /// Cero si es de una sola vez.
    period: u32,
    action: Action,
    /// `TIME_KILL_SYNCHRONOUS`: al quitarlo se espera a que acabe su función.
    synchronous: bool,
}

struct Timers {
    list: Vec<Timer>,
    last_id: u32,
    /// Despierta al hilo cuando hay un aviso nuevo. Cero si el hilo no existe.
    changed: u64,
}

static TIMERS: Lock<Timers> = Lock::new(Timers {
    list: Vec::new(),
    last_id: 0,
    changed: 0,
});

/// El aviso cuya función se está ejecutando, si hay que esperarla al quitarlo, o cero.
static RUNNING: AtomicU32 = AtomicU32::new(0);
/// El hilo de los avisos.
static THREAD: AtomicU32 = AtomicU32::new(0);

impl Timers {
    /// Crea el hilo la primera vez que hace falta.
    fn start(&mut self) -> bool {
        const TIME_CRITICAL: i32 = 15;
        if self.changed != 0 {
            return true;
        }
        // SAFETY: `run` recibe el evento, que ya no se cierra.
        unsafe {
            let changed = CreateEventW(0, 0, 0, 0);
            if changed == 0 {
                return false;
            }
            let mut id = 0;
            let thread = CreateThread(0, 0, run, changed, 0, &mut id);
            if thread == 0 {
                CloseHandle(changed);
                return false;
            }
            SetThreadPriority(thread, TIME_CRITICAL);
            CloseHandle(thread);
            THREAD.store(id, Ordering::Relaxed);
            self.changed = changed;
        }
        true
    }

    /// El siguiente al que le toca. Si es periódico, lo deja para la próxima vez.
    fn take_due(&mut self, now: u64) -> Option<Timer> {
        let index = self.next()?;
        let timer = self.list[index];
        if timer.due > now {
            return None;
        }
        if timer.period == 0 {
            self.list.remove(index);
        } else {
            // Desde cuando tocaba: los que se retrasan se recuperan, y salen todos.
            self.list[index].due += timer.period as u64;
        }
        Some(timer)
    }

    fn next(&self) -> Option<usize> {
        (0..self.list.len()).min_by_key(|&index| self.list[index].due)
    }
}

unsafe extern "system" fn run(changed: u64) -> u32 {
    loop {
        let mut timers = TIMERS.lock();
        let now = now();
        let Some(timer) = timers.take_due(now) else {
            let next = timers.next().map(|index| timers.list[index].due - now);
            drop(timers);
            // SAFETY: el evento no se cierra nunca.
            unsafe { WaitForSingleObject(changed, next.map_or(INFINITE, |ms| ms as u32)) };
            continue;
        };
        // Con el cerrojo: después de `timeKillEvent` ya no puede empezar.
        let running = if timer.synchronous { timer.id } else { 0 };
        RUNNING.store(running, Ordering::Release);
        drop(timers);
        // SAFETY: lo garantiza quien pidió el aviso.
        unsafe {
            match timer.action {
                Action::Call(callback, user) => callback(timer.id, 0, user, 0, 0),
                Action::SetEvent(event) => drop(SetEvent(event)),
            }
            RUNNING.store(0, Ordering::Release);
            WakeByAddressAll(&RUNNING);
        }
    }
}

/// Avisa pasado un tiempo, una vez o cada cierto tiempo. Devuelve el número del aviso, o
/// cero si no puede.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn timeSetEvent(
    delay: u32,
    _resolution: u32,
    target: u64,
    user: u64,
    flags: u32,
) -> u32 {
    const PERIODIC: u32 = 1;
    const SET_EVENT: u32 = 0x10;
    const PULSE_EVENT: u32 = 0x20;
    const KILL_SYNCHRONOUS: u32 = 0x100;
    // `PulseEvent` no está en mi-os.
    if target == 0 || !(1..=LONGEST_PERIOD).contains(&delay) || flags & PULSE_EVENT != 0 {
        return 0;
    }
    let action = if flags & SET_EVENT != 0 {
        Action::SetEvent(target)
    } else {
        // SAFETY: sin esa opción, es la dirección de una función.
        Action::Call(
            unsafe { core::mem::transmute::<u64, Callback>(target) },
            user,
        )
    };
    let mut timers = TIMERS.lock();
    if !timers.start() {
        return 0;
    }
    timers.last_id = timers.last_id.checked_add(1).unwrap_or(1);
    let id = timers.last_id;
    timers.list.push(Timer {
        id,
        due: now() + delay as u64,
        period: if flags & PERIODIC != 0 { delay } else { 0 },
        action,
        synchronous: flags & KILL_SYNCHRONOUS != 0,
    });
    // SAFETY: es el evento que ha creado `start`.
    unsafe { SetEvent(timers.changed) };
    id
}

/// Un aviso quitado no vuelve a empezar. Si su función se está ejecutando, solo se espera
/// cuando se pidió, y nunca si es ella la que llama.
#[unsafe(no_mangle)]
pub extern "system" fn timeKillEvent(id: u32) -> u32 {
    let found = {
        let mut timers = TIMERS.lock();
        let index = timers.list.iter().position(|timer| timer.id == id);
        index.map(|index| timers.list.remove(index)).is_some()
    };
    // SAFETY: no tiene requisitos.
    let own_thread = THREAD.load(Ordering::Relaxed) == unsafe { GetCurrentThreadId() };
    while !own_thread && id != 0 && RUNNING.load(Ordering::Acquire) == id {
        // SAFETY: `RUNNING` y `id` valen durante la llamada.
        unsafe { WaitOnAddress(&RUNNING, ptr::from_ref(&id), size_of::<u32>(), INFINITE) };
    }
    if found { NO_ERROR } else { CANNOT }
}
