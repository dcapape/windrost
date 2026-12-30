//! What the cards of MediaTek have in common, whichever way they are reached: they are given their
//! firmware each time, and again if it fails.

use super::{Card, is_there, look_around, now, plug};
use crate::{firmware, limine, println, scheduler, time};
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::fmt::Debug;
use core::hint::spin_loop;
use wifi_mediatek::{Chip, Failure, Link};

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

struct Known<L: Link> {
    chip: Chip<L>,
    name: &'static str,
    /// What says that it has been unplugged. Nothing is said of that: whoever has done it knows.
    unplugged: Option<L::Error>,
    /// What has gone wrong with the last thing that it was told.
    trouble: Option<Failure<L::Error>>,
    /// When it was last started, and how many times in a row.
    started: u64,
    tries: u32,
    is_gone: bool,
}

impl<L: Link<Error: Debug + PartialEq>> Known<L> {
    fn is_unplugged(&self, trouble: &Failure<L::Error>) -> bool {
        matches!((trouble, &self.unplugged), (Failure::Bus(error), Some(one)) if error == one)
    }

    /// Gives it its firmware. False if it cannot be used.
    fn start(&mut self) -> bool {
        let start = now();
        match self.load() {
            Ok(true) => {
                self.started = now();
                let (name, time) = (self.name, self.started - start);
                println!("Wifi: {name}, firmware cargado en {time} ms");
                return true;
            }
            // It has already been said why.
            Ok(false) => {}
            Err(trouble) if self.is_unplugged(&trouble) => {}
            Err(Failure::Model(model)) => {
                println!("Wifi: el modelo {model:#x} de MediaTek no se admite");
            }
            Err(error) => {
                let step = self.chip.step();
                println!("Wifi: la tarjeta no arranca, falla en {step:?}: {error:?}");
            }
        }
        false
    }

    /// False if one of its files is missing.
    fn load(&mut self) -> Result<bool, Failure<L::Error>> {
        let model = self.chip.identify()?;
        self.name = model.name;
        let read = |name| {
            let file = firmware::read("mediatek", name);
            if file.is_none() {
                println!("Wifi: falta el firmware {name}, o está dañado");
            }
            file
        };
        let (Some(patch), Some(code)) = (read(model.patch), read(model.code)) else {
            return Ok(false);
        };
        self.chip.start(&patch, &code)?;
        Ok(true)
    }

    /// Its program may fail, and then it is given it again.
    fn recover(&mut self, trouble: Failure<L::Error>) {
        /// In milliseconds. If it fails so soon, it is going to do it again.
        const TOO_SOON: u64 = 60_000;
        const MOST: u32 = 3;
        if self.is_unplugged(&trouble) {
            self.is_gone = true;
            return;
        }
        let is_again = now() - self.started < TOO_SOON;
        self.tries = if is_again { self.tries + 1 } else { 1 };
        if self.tries > MOST {
            println!("Wifi: la tarjeta ha vuelto a fallar ({trouble:?}): se deja de usar");
            self.is_gone = true;
            return;
        }
        println!("Wifi: la tarjeta ha fallado ({trouble:?}): se vuelve a arrancar");
        self.is_gone = !self.start();
    }
}

impl<L: Link<Error: Debug + PartialEq + Send> + Send> Card for Known<L> {
    fn name(&self) -> &'static str {
        self.name
    }

    fn mac(&self) -> Mac {
        self.chip.mac()
    }

    fn abilities(&self) -> Vec<(Band, Vec<u8>)> {
        self.chip.abilities()
    }

    fn receive(&mut self) -> Vec<Report> {
        if self.is_gone {
            return Vec::new();
        }
        let result = match self.trouble.take() {
            Some(trouble) => Err(trouble),
            None => self.chip.receive(),
        };
        result.unwrap_or_else(|trouble| {
            self.recover(trouble);
            Vec::new()
        })
    }

    fn perform(&mut self, action: &Action) {
        if !self.is_gone && self.trouble.is_none() {
            self.trouble = self.chip.perform(action).err();
        }
    }

    fn is_gone(&self) -> bool {
        self.is_gone
    }
}

/// Starts one and leaves it in use, if there is not another one already. `unplugged` is what it fails
/// with when it has been unplugged, if it can be.
pub fn attend<L>(link: L, unplugged: Option<L::Error>)
where
    L: Link<Error: Debug + PartialEq + Send> + Send + 'static,
{
    const ANOTHER: &str = "Wifi: ya hay otra tarjeta, y solo se usa una";
    if is_there() {
        println!("{ANOTHER}");
        return;
    }
    let mut card = Known {
        chip: Chip::new(link),
        name: "MediaTek",
        unplugged,
        trouble: None,
        started: 0,
        tries: 0,
        is_gone: false,
    };
    if !card.start() {
        return;
    }
    let (name, [a, b, c, ..]) = (card.name, card.chip.mac());
    if !plug(Box::new(card)) {
        println!("{ANOTHER}");
        return;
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
}
