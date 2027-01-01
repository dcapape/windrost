//! What the real cards have in common, whoever makes them and whichever way they are reached: they are
//! given their firmware each time, and again if it fails.

use super::{Card, is_there, look_around, now, plug};
use crate::{firmware, limine, println, scheduler, time};
use ::wifi::security::Skills;
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::random;
use core::fmt::Debug;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicUsize, Ordering};
use wifi_card::Failure;

/// The time between two questions to a card, when so many milliseconds have already been waited.
pub fn rest(waited: u64) {
    /// It is less than what the shortest sleep lasts.
    const TENTH_OF_A_MILLISECOND: i64 = 1_000;
    const WITHOUT_SLEEPING: u64 = 20;
    let start = time::uptime();
    while time::uptime() - start < TENTH_OF_A_MILLISECOND {
        spin_loop();
    }
    match waited {
        0..WITHOUT_SLEEPING => scheduler::yield_now(),
        _ => scheduler::sleep_ms(1),
    }
}

/// For a card that comes without its address.
pub fn random_mac() -> Mac {
    let mut mac = [0; 6];
    random::fill(&mut mac);
    mac
}

/// What the library of each maker knows how to do.
pub trait Driver {
    type Error: Debug + PartialEq;
    /// As it is called, and as the folder of its firmware is called.
    const MAKER: &'static str;
    const FOLDER: &'static str;
    /// For those that do not have them all in the same one.
    fn folder(&self) -> &'static str {
        Self::FOLDER
    }

    /// What it is called, and the files that it needs.
    fn identify(&mut self) -> Result<(&'static str, Vec<&'static str>), Failure<Self::Error>>;
    /// With those files, in the same order.
    fn start(&mut self, files: &[Vec<u8>]) -> Result<(), Failure<Self::Error>>;
    /// The last thing that was begun with it.
    fn step(&self) -> impl Debug;
    /// Why its program says that it has failed.
    fn faults(&self) -> Option<[u32; 2]> {
        None
    }
    /// It is not going to be used again.
    fn stop(&mut self) {}

    fn mac(&self) -> Mac;
    fn abilities(&self) -> Vec<(Band, Vec<u8>)>;
    /// What it can do about how a network is protected.
    fn skills(&self) -> Skills {
        Skills::ALL
    }
    /// It comes in by itself, and that takes it a while.
    const IS_SLOW: bool = false;
    fn receive(&mut self) -> Result<Vec<Report>, Failure<Self::Error>>;
    fn perform(&mut self, action: &Action) -> Result<(), Failure<Self::Error>>;
}

/// How many are being started.
static STARTING: AtomicUsize = AtomicUsize::new(0);

/// One of those that there were at power-on, while it is being started.
pub struct Starting(());

impl Starting {
    pub fn new() -> Self {
        STARTING.fetch_add(1, Ordering::Relaxed);
        Self(())
    }
}

impl Drop for Starting {
    fn drop(&mut self) {
        STARTING.fetch_sub(1, Ordering::Relaxed);
    }
}

/// All those that there were at power-on have started or failed and, with `C:` in memory, have looked
/// around.
pub fn has_looked() -> bool {
    STARTING.load(Ordering::Relaxed) == 0
}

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
    is_gone: bool,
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
                println!("Wifi: {name}, firmware cargado en {time} ms");
                Outcome::Works
            }
            Err(Failure::SwitchedOff) => {
                if !was_off {
                    let name = self.name;
                    println!("Wifi: {name} está apagada con el interruptor del ordenador");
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
                println!("Wifi: el modelo {model:#x} de {maker} no se admite");
            }
            trouble => {
                let step = self.driver.step();
                println!("Wifi: la tarjeta no arranca, falla en {step:?}: {trouble:?}");
                self.say_faults();
            }
        }
        Outcome::Useless
    }

    fn say_faults(&self) {
        if let Some([first, second]) = self.driver.faults() {
            println!("Wifi: su programa dice por qué: {first:#x} y {second:#x}");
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
            let file = firmware::read(folder, own);
            if file.is_none() {
                println!("Wifi: falta el firmware {name}, o está dañado");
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
            self.is_gone = true;
            return Vec::new();
        }
        // That is not a failure.
        if trouble != Failure::SwitchedOff {
            let is_again = now() - self.started < TOO_SOON;
            self.tries = if is_again { self.tries + 1 } else { 1 };
            if self.tries > MOST {
                println!("Wifi: la tarjeta ha vuelto a fallar ({trouble:?}): se deja de usar");
                self.say_faults();
                self.driver.stop();
                self.is_gone = true;
                return Vec::new();
            }
            println!("Wifi: la tarjeta ha fallado ({trouble:?}): se vuelve a arrancar");
            self.say_faults();
        }
        match self.start() {
            Outcome::Works => Vec::new(),
            Outcome::SwitchedOff => [Report::Scanned, Report::Lost].into(),
            Outcome::Useless => {
                self.is_gone = true;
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
            self.is_gone = self.start() == Outcome::Useless;
        }
        Vec::new()
    }
}

impl<D: Driver<Error: Send> + Send> Card for Known<D> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn mac(&self) -> Mac {
        self.driver.mac()
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.driver.abilities()
    }

    fn skills(&self) -> Skills {
        self.driver.skills()
    }

    fn is_slow(&self) -> bool {
        D::IS_SLOW
    }

    fn receive(&mut self) -> Vec<Report> {
        if self.is_gone {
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
        } else if !self.is_gone && self.trouble.is_none() {
            self.trouble = self.driver.perform(action).err();
        }
    }

    fn is_gone(&self) -> bool {
        self.is_gone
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
        is_gone: false,
    }))
}

/// Starts the one that `make` gives, and leaves it in use if there is not another one already. `unplugged` is what it fails
/// with when it has been unplugged, if it can be; and `starting` is let go of once it has started, or
/// when it is not known when it is going to. It says whether it is left in use.
pub fn attend<D>(
    make: impl FnOnce() -> Option<D>,
    unplugged: Option<D::Error>,
    mut starting: Option<Starting>,
) -> bool
where
    D: Driver<Error: Send> + Send + 'static,
{
    const ANOTHER: &str = "Wifi: ya hay otra tarjeta, y solo se usa una";
    if is_there() {
        println!("{ANOTHER}");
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
                starting = None;
                scheduler::sleep_ms(Known::<D>::PAUSE);
            }
        }
    }
    let (name, [a, b, c, ..]) = (card.name, card.driver.mac());
    if !plug(card) {
        println!("{ANOTHER}");
        return false;
    }
    // What is said may be shared: only who has made it.
    println!("Wifi: tarjeta {name}, {a:02x}:{b:02x}:{c:02x}…");
    // On a real computer, this is how it is known that it does hear.
    if limine::has(limine::IN_MEMORY) {
        match look_around() {
            Some([two, five]) => {
                println!("Wifi: puntos de acceso: {two} en 2,4 GHz y {five} en 5 GHz");
            }
            None => println!("Wifi: está apagada, o la búsqueda no termina"),
        }
    }
    drop(starting);
    true
}
