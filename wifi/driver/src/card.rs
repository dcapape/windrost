//! What the cards have in common, whoever makes them and whichever way they are reached: they are
//! given their firmware each time, and again if it fails.

use crate::device::Found;
use crate::host::{self, now};
use crate::say;
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ffi::c_void;
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};
use wifi::apart::{self, Give, Offer};
use wifi::station::Action;
use wifi::wire::Report;
use wifi_card::{Driver, Failure};

#[derive(Clone, Copy, PartialEq)]
enum Outcome {
    Works,
    /// Somebody has switched off its radio, and may switch it on again.
    SwitchedOff,
    Useless,
}

/// While it is switched off.
struct Off {
    /// When it was last tried.
    tried: u64,
    /// So as not to read them each time.
    files: Vec<Vec<u8>>,
    /// Somebody waits for a search that is not going to be made.
    is_searching: bool,
}

struct Known<D: Driver> {
    driver: D,
    name: &'static str,
    /// What says that it has been unplugged. Nothing is said of that: whoever has done it knows.
    unplugged: Option<D::Error>,
    /// What has gone wrong with the last thing that it was told.
    trouble: Option<Failure<D::Error>>,
    /// When it was last started, and how many times in a row.
    started: u64,
    tries: u32,
    off: Option<Off>,
    /// The thread of the device also looks at it.
    is_gone: AtomicBool,
}

impl<D: Driver> Known<D> {
    /// In milliseconds, between two tries to start one that is switched off.
    const PAUSE: u64 = 2000;

    fn is_unplugged(&self, trouble: &Failure<D::Error>) -> bool {
        matches!((trouble, &self.unplugged), (Failure::Bus(error), Some(one)) if error == one)
    }

    /// Gives it its firmware.
    fn start(&mut self) -> Outcome {
        let start = now();
        let before = self.off.take();
        let was_off = before.is_some();
        let files = match before {
            Some(off) => off.files,
            None => match self.read_files() {
                Ok(Some(files)) => files,
                // It has already been said why.
                Ok(None) => return Outcome::Useless,
                Err(trouble) => return self.complain(trouble),
            },
        };
        match self.driver.start(&files) {
            Ok(()) => {
                self.started = now();
                let (name, time) = (self.name, self.started - start);
                say!("Wifi: {name}, firmware cargado en {time} ms");
                Outcome::Works
            }
            Err(Failure::SwitchedOff) => {
                if !was_off {
                    let name = self.name;
                    say!("Wifi: {name} está apagada con el interruptor del ordenador");
                }
                self.off = Some(Off {
                    tried: now(),
                    files,
                    is_searching: false,
                });
                Outcome::SwitchedOff
            }
            Err(trouble) => self.complain(trouble),
        }
    }

    fn complain(&self, trouble: Failure<D::Error>) -> Outcome {
        match trouble {
            trouble if self.is_unplugged(&trouble) => {}
            Failure::Model(model) => {
                let maker = D::MAKER;
                say!("Wifi: el modelo {model:#x} de {maker} no se admite");
            }
            trouble => {
                let step = self.driver.step();
                say!("Wifi: la tarjeta no arranca, falla en {step:?}: {trouble:?}");
                self.say_faults();
            }
        }
        Outcome::Useless
    }

    fn say_faults(&self) {
        if let Some([first, second]) = self.driver.faults() {
            say!("Wifi: su programa dice por qué: {first:#x} y {second:#x}");
        }
    }

    /// `None` if one of its files is missing.
    fn read_files(&mut self) -> Result<Option<Vec<Vec<u8>>>, Failure<D::Error>> {
        let (name, files) = self.driver.identify()?;
        self.name = name;
        let own_folder = self.driver.folder();
        let read = |name: &'static str| {
            // Those that have files in several folders say in which one each is.
            let (folder, own) = match name.split_once('/') {
                Some(both) if own_folder.is_empty() => both,
                _ => (own_folder, name),
            };
            let file = host::read(folder, own);
            if file.is_none() {
                say!("Wifi: falta el firmware {name}, o está dañado");
            }
            file
        };
        Ok(files.into_iter().map(read).collect())
    }

    /// Its program may fail, and then it is given it again. Returns what has been lost, if that is not
    /// going to be known soon.
    fn recover(&mut self, trouble: Failure<D::Error>) -> Vec<Report> {
        /// In milliseconds. If it fails so soon, it is going to do it again.
        const TOO_SOON: u64 = 60_000;
        const MOST: u32 = 3;
        if self.is_unplugged(&trouble) {
            self.is_gone.store(true, SeqCst);
            return Vec::new();
        }
        // That is not a failure.
        if trouble != Failure::SwitchedOff {
            let is_again = now() - self.started < TOO_SOON;
            self.tries = if is_again { self.tries + 1 } else { 1 };
            if self.tries > MOST {
                say!("Wifi: la tarjeta ha vuelto a fallar ({trouble:?}): se deja de usar");
                self.say_faults();
                self.driver.stop();
                self.is_gone.store(true, SeqCst);
                return Vec::new();
            }
            say!("Wifi: la tarjeta ha fallado ({trouble:?}): se vuelve a arrancar");
            self.say_faults();
        }
        match self.start() {
            Outcome::Works => Vec::new(),
            Outcome::SwitchedOff => [Report::Scanned, Report::Lost].into(),
            Outcome::Useless => {
                self.is_gone.store(true, SeqCst);
                Vec::new()
            }
        }
    }

    /// Whether somebody has switched it on.
    fn try_again(&mut self) -> Vec<Report> {
        let Some(off) = &mut self.off else {
            return Vec::new();
        };
        if core::mem::take(&mut off.is_searching) {
            return [Report::Scanned].into();
        }
        if now() - off.tried >= Self::PAUSE {
            let is_useless = self.start() == Outcome::Useless;
            self.is_gone.store(is_useless, SeqCst);
        }
        Vec::new()
    }
}

// What the kernel calls, always from the same thread.

impl<D: Driver> Known<D> {
    fn receive(&mut self) -> Vec<Report> {
        if self.is_gone.load(SeqCst) {
            return Vec::new();
        }
        if self.off.is_some() {
            return self.try_again();
        }
        let result = match self.trouble.take() {
            Some(trouble) => Err(trouble),
            None => self.driver.receive(),
        };
        result.unwrap_or_else(|trouble| self.recover(trouble))
    }

    fn perform(&mut self, action: &Action) {
        if let Some(off) = &mut self.off {
            off.is_searching |= matches!(action, Action::Scan(_));
        } else if !self.is_gone.load(SeqCst) && self.trouble.is_none() {
            self.trouble = self.driver.perform(action).err();
        }
    }

    unsafe extern "win64" fn on_receive(own: *mut c_void, target: *mut c_void, give: Give) {
        for report in (*own.cast::<Self>()).receive() {
            let data = apart::write_report(&report);
            give(target, data.as_ptr(), data.len());
        }
    }

    unsafe extern "win64" fn on_perform(own: *mut c_void, action: *const u8, size: usize) {
        let data = core::slice::from_raw_parts(action, size);
        if let Some(action) = apart::read_action(data) {
            (*own.cast::<Self>()).perform(&action);
        }
    }

    unsafe extern "win64" fn on_is_gone(own: *mut c_void) -> u8 {
        (*(&raw const (*own.cast::<Self>()).is_gone))
            .load(SeqCst)
            .into()
    }
}

/// It goes to the heap, and what making it takes on the stack, which is small, is over soon.
#[inline(never)]
fn hold<D: Driver>(
    make: impl FnOnce() -> Option<D>,
    unplugged: Option<D::Error>,
) -> Option<Box<Known<D>>> {
    Some(Box::new(Known {
        driver: make()?,
        name: D::MAKER,
        unplugged,
        trouble: None,
        started: 0,
        tries: 0,
        off: None,
        is_gone: AtomicBool::new(false),
    }))
}

/// Starts the one that `make` gives, and leaves it in use, if there is not another one already, until this
/// driver has to leave it. `unplugged` is what it fails with when it has been unplugged, if it can be.
/// False if it does not work, or no longer does.
pub fn attend<D: Driver>(
    found: &Found,
    make: impl FnOnce() -> Option<D>,
    unplugged: Option<D::Error>,
) -> bool {
    const ANOTHER: &str = "Wifi: ya hay otra tarjeta, y solo se usa una";
    // SAFETY: it needs nothing.
    if unsafe { (host::get().is_taken)() } != 0 {
        say!("{ANOTHER}");
        return false;
    }
    let Some(mut card) = hold(make, unplugged) else {
        return false;
    };
    loop {
        match card.start() {
            Outcome::Works => break,
            Outcome::Useless => return false,
            // Until it starts it does not say its address, and without it there is no card.
            Outcome::SwitchedOff => {
                if found.leaves_in(Known::<D>::PAUSE) {
                    return true;
                }
            }
        }
    }
    if found.leaves_in(0) {
        card.driver.stop();
        return true;
    }
    let (name, abilities) = (card.name, apart::write_abilities(&card.driver.abilities()));
    let mac = card.driver.mac();
    let skills = apart::write_skills(card.driver.skills());
    // From here on, it belongs to the thread of the kernel, until it is taken away from it.
    let card = Box::into_raw(card);
    let offer = Offer {
        size: size_of::<Offer>() as u32,
        mac,
        is_slow: D::IS_SLOW.into(),
        skills,
        name: name.as_ptr(),
        name_size: name.len(),
        abilities: abilities.as_ptr(),
        abilities_size: abilities.len(),
        context: card.cast(),
        receive: Known::<D>::on_receive,
        perform: Known::<D>::on_perform,
        is_gone: Known::<D>::on_is_gone,
    };
    // SAFETY: all of it lasts until `detach` returns.
    let handle = unsafe { (host::get().attach)(&offer) };
    let mut works = !handle.is_null();
    if works {
        const EVERY: u64 = 500;
        // SAFETY: only that is looked at, and it is atomic.
        let is_gone = || unsafe { (*(&raw const (*card).is_gone)).load(SeqCst) };
        while !found.leaves_in(EVERY) {
            if is_gone() {
                works = false;
                break;
            }
        }
        // SAFETY: it is not used again.
        unsafe { (host::get().detach)(handle) };
    } else {
        say!("{ANOTHER}");
    }
    // SAFETY: the kernel no longer has it.
    let mut card = unsafe { Box::from_raw(card) };
    if !card.is_gone.load(SeqCst) {
        card.driver.stop();
    }
    works
}
