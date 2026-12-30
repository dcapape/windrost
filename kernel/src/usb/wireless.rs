//! The wifi adapters. For now, those of MediaTek with an MT7921. They go like the sticks: whoever uses
//! one does it a step at a time, from its own thread, so that meanwhile the rest of what is plugged in
//! is still attended to.

use super::xhci::{Controller, Failure, Pipe, Result};
use super::{Bus, Use, now};
use crate::memory::OutOfMemory;
use crate::sync::Mutex;
use crate::{firmware, println, scheduler, time, wifi};
use ::wifi::station::Action;
use ::wifi::wire::Report;
use ::wifi::{Band, Mac};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU64, Ordering};
use wifi_mediatek::{self as mediatek, Chip};

pub use wifi_mediatek::{INPUTS, OUTPUTS, is_one};

/// The transfers for what arrives from the air, which is only looked at on every tick.
const FRAMES: usize = 96;

const NAME: &str = "MediaTek MT7921";

pub struct Wireless {
    /// Different each time that something is plugged in.
    pub id: u64,
    inputs: Vec<Pipe>,
    outputs: Vec<Pipe>,
    /// It has stopped working, and it has to be plugged in again.
    pub is_broken: bool,
}

impl Wireless {
    /// With its endpoints in the order in which it says them, first those of input.
    pub fn new(mut pipes: impl FnMut() -> Pipe) -> core::result::Result<Self, OutOfMemory> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut all = |count| (0..count).map(|_| pipes()).collect();
        let (mut inputs, outputs): (Vec<Pipe>, _) = (all(INPUTS), all(OUTPUTS));
        inputs[0].enlarge(FRAMES)?;
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            inputs,
            outputs,
            is_broken: false,
        })
    }

    pub fn listen(&mut self, controller: &Controller) {
        self.inputs
            .iter_mut()
            .for_each(|one| one.listen(controller));
    }
}

/// The way to one that is plugged in.
struct Wire {
    bus: Arc<Mutex<Bus>>,
    id: u64,
}

impl Wire {
    /// Does something with it, if it is still there.
    fn with<T>(
        &self,
        action: impl FnOnce(&mut Controller, u8, &mut Wireless) -> Result<T>,
    ) -> Result<T> {
        let mut bus = self.bus.lock();
        let Bus {
            controller,
            plugged,
            ..
        } = &mut *bus;
        let mut uses = plugged.iter_mut().filter_map(|one| {
            let slot = one.slot?;
            Some(one.uses.iter_mut().map(move |one| (slot, one)))
        });
        let found = uses.by_ref().flatten().find_map(|(slot, one)| match one {
            Use::Wireless(one) if one.id == self.id && !one.is_broken => Some((slot, one)),
            _ => None,
        });
        let (slot, one) = found.ok_or(Failure::Gone)?;
        controller.poll();
        let result = action(controller, slot, one);
        // It may refuse a request, and be asked again.
        one.is_broken |= matches!(result, Err(error) if !matches!(error, Failure::Transfer(_)));
        result
    }
}

impl mediatek::Bus for Wire {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.with(|controller, slot, _| {
            // There are hundreds of them in a row.
            controller.is_hurried = true;
            let result = controller.control(slot, request, data);
            controller.is_hurried = false;
            result
        })
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        const PATIENCE: u64 = 1000;
        let start = now();
        loop {
            let is_late = now() - start >= PATIENCE;
            let is_sent = self.with(|controller, _, one| {
                let is_sent = one.outputs[output].send(controller, data);
                one.is_broken |= is_sent.is_err();
                match is_sent? {
                    false if is_late => Err(Failure::Silent),
                    is_sent => Ok(is_sent),
                }
            })?;
            if is_sent {
                return Ok(());
            }
            self.rest(now() - start);
        }
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        self.with(|controller, _, one| {
            // First what it says itself.
            for pipe in one.inputs.iter_mut().rev() {
                match pipe.receive(controller) {
                    Ok(None) => {}
                    Ok(data) => return Ok(data),
                    Err(error) => {
                        one.is_broken = true;
                        return Err(error);
                    }
                }
            }
            Ok(None)
        })
    }

    fn now(&self) -> u64 {
        now()
    }

    fn rest(&mut self, waited: u64) {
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

    fn sleep(&mut self, milliseconds: u64) {
        scheduler::sleep_ms(milliseconds);
    }
}

type Trouble = mediatek::Failure<Failure>;

struct Card {
    chip: Chip<Wire>,
    /// What has gone wrong with the last thing that it was told.
    trouble: Option<Trouble>,
    /// When it was last started, and how many times in a row.
    started: u64,
    tries: u32,
    is_gone: bool,
}

impl Card {
    /// Gives it its firmware. False if it cannot be used.
    fn start(&mut self) -> bool {
        let start = now();
        let read = |name| {
            let file = firmware::read("mediatek", name);
            if file.is_none() {
                println!("Wifi: falta el firmware {name}, o está dañado");
            }
            file
        };
        let (Some(patch), Some(code)) = (read(mediatek::PATCH), read(mediatek::CODE)) else {
            return false;
        };
        match self.chip.start(&patch, &code) {
            Ok(()) => {
                self.started = now();
                println!("Wifi: firmware cargado, en {} ms", self.started - start);
                return true;
            }
            Err(mediatek::Failure::Bus(Failure::Gone)) => {}
            Err(mediatek::Failure::Model(model)) => {
                println!("Wifi: el modelo {model:#x} de MediaTek no se admite");
            }
            Err(error) => println!("Wifi: el adaptador no arranca: {error:?}"),
        }
        false
    }

    /// Its program may fail, and then it is given it again.
    fn recover(&mut self, trouble: Trouble) {
        /// In milliseconds. If it fails so soon, it is going to do it again.
        const TOO_SOON: u64 = 60_000;
        const MOST: u32 = 3;
        if trouble == mediatek::Failure::Bus(Failure::Gone) {
            self.is_gone = true;
            return;
        }
        let is_again = now() - self.started < TOO_SOON;
        self.tries = if is_again { self.tries + 1 } else { 1 };
        if self.tries > MOST {
            println!("Wifi: el adaptador ha vuelto a fallar ({trouble:?}): se deja de usar");
            self.is_gone = true;
            return;
        }
        println!("Wifi: el adaptador ha fallado ({trouble:?}): se vuelve a arrancar");
        self.is_gone = !self.start();
    }
}

impl wifi::Card for Card {
    fn name(&self) -> &'static str {
        NAME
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

/// Starts to take care of one that has just been plugged in.
pub(super) fn start(bus: &Arc<Mutex<Bus>>, id: u64) {
    let wire = Wire {
        bus: bus.clone(),
        id,
    };
    // Without memory for it, it is as if it were not there.
    _ = scheduler::spawn("wifi USB", scheduler::NORMAL, move || {
        const ANOTHER: &str = "Wifi: ya hay otra tarjeta, y solo se usa una";
        if wifi::is_there() {
            println!("{ANOTHER}");
            return;
        }
        let mut card = Card {
            chip: Chip::new(wire),
            trouble: None,
            started: 0,
            tries: 0,
            is_gone: false,
        };
        if !card.start() {
            return;
        }
        let [a, b, c, d, e, f] = card.chip.mac();
        if wifi::plug(Box::new(card)) {
            println!("Wifi: tarjeta {NAME}, {a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}");
        } else {
            println!("{ANOTHER}");
        }
    });
}
