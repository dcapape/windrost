//! The wifi adapters. For now, those of MediaTek with an MT7921, and those of Realtek with an RTL8821C
//! or an RTL8822B. They go like the sticks: whoever uses one does it a step at a time, from its own
//! thread, so that meanwhile the rest of what is plugged in is still attended to.

use super::xhci::{Controller, Endpoint, Failure, Pipe, Result};
use super::{Bus, Use, now};
use crate::memory::OutOfMemory;
use crate::scheduler;
use crate::sync::Mutex;
use crate::wifi::real;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use wifi_card::Clock;
use wifi_mediatek::usb as mediatek;
use wifi_realtek::{Model, usb as realtek};

#[derive(Clone, Copy)]
enum Maker {
    MediaTek,
    Realtek(Model),
}

/// One that is known how to use, with what it has.
#[derive(Clone, Copy)]
pub struct Known {
    maker: Maker,
    inputs: usize,
    outputs: usize,
    /// How much fits in a packet of its outputs.
    packet: usize,
}

/// Whether one of the known ones could have those endpoints.
pub fn is_possible(endpoints: &[Endpoint]) -> bool {
    match count(endpoints) {
        (mediatek::INPUTS, mediatek::OUTPUTS) => true,
        (1, outputs) => realtek::OUTPUTS.contains(&outputs),
        _ => false,
    }
}

fn count(endpoints: &[Endpoint]) -> (usize, usize) {
    let inputs = endpoints.iter().filter(|one| one.is_in).count();
    (inputs, endpoints.len() - inputs)
}

/// Which one it is, if it is known.
pub fn find((vendor, product): (u16, u16), endpoints: &[Endpoint]) -> Option<Known> {
    let (inputs, outputs) = count(endpoints);
    let maker = if mediatek::is_one(vendor, product) {
        Maker::MediaTek
    } else {
        Maker::Realtek(realtek::find(vendor, product)?)
    };
    let is_right = match maker {
        Maker::MediaTek => (inputs, outputs) == (mediatek::INPUTS, mediatek::OUTPUTS),
        Maker::Realtek(_) => inputs == 1 && realtek::OUTPUTS.contains(&outputs),
    };
    let output = endpoints.iter().find(|one| !one.is_in)?;
    is_right.then_some(Known {
        maker,
        inputs,
        outputs,
        packet: usize::from(output.packet & 0x7FF),
    })
}

/// The transfers for what arrives from the air, which is only looked at on every tick.
const FRAMES: usize = 96;

pub struct Wireless {
    /// Different each time that something is plugged in.
    pub id: u64,
    known: Known,
    inputs: Vec<Pipe>,
    outputs: Vec<Pipe>,
    /// It has stopped working, and it has to be plugged in again.
    pub is_broken: bool,
}

impl Wireless {
    /// With its endpoints in the order in which it says them, first those of input.
    pub fn new(
        known: Known,
        mut pipes: impl FnMut() -> Pipe,
    ) -> core::result::Result<Self, OutOfMemory> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut all = |count| (0..count).map(|_| pipes()).collect();
        let (mut inputs, outputs): (Vec<Pipe>, _) = (all(known.inputs), all(known.outputs));
        inputs[0].enlarge(FRAMES)?;
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            known,
            inputs,
            outputs,
            is_broken: false,
        })
    }

    /// What whoever is going to use it has to know.
    pub fn about(&self) -> (u64, Known) {
        (self.id, self.known)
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
    known: Known,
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

    fn ask(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.with(|controller, slot, _| {
            // There are hundreds of them in a row.
            controller.is_hurried = true;
            let result = controller.control(slot, request, data);
            controller.is_hurried = false;
            result
        })
    }

    fn put(&mut self, output: usize, data: &[u8]) -> Result {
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

    fn take(&mut self) -> Result<Option<Vec<u8>>> {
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
}

impl mediatek::Bus for Wire {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.ask(request, data)
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        self.take()
    }
}

impl realtek::Bus for Wire {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.ask(request, data)
    }

    fn outputs(&self) -> usize {
        self.known.outputs
    }

    fn packet(&self) -> usize {
        self.known.packet
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        self.take()
    }
}

impl Clock for Wire {
    fn now(&self) -> u64 {
        now()
    }

    fn rest(&mut self, waited: u64) {
        real::rest(waited);
    }

    fn sleep(&mut self, milliseconds: u64) {
        scheduler::sleep_ms(milliseconds);
    }
}

/// Starts to take care of one that has just been plugged in.
pub(super) fn start(bus: &Arc<Mutex<Bus>>, (id, known): (u64, Known)) {
    let wire = Wire {
        bus: bus.clone(),
        id,
        known,
    };
    // Without memory for it, it is as if it were not there.
    _ = scheduler::spawn("wifi USB", scheduler::NORMAL, move || {
        let unplugged = Some(Failure::Gone);
        _ = match known.maker {
            Maker::MediaTek => {
                let chip = wifi_mediatek::Chip::new(mediatek::Usb::new(wire));
                real::attend(chip, unplugged, None)
            }
            Maker::Realtek(model) => {
                let chip = wifi_realtek::Chip::new(realtek::Usb::new(wire), model);
                real::attend(chip, unplugged, None)
            }
        };
    });
}
