//! What a driver of a wifi adapter needs so that it does not lose anything that arrives from the air:
//! many transfers waiting at once. The requests of Windows (`foreign`) move one each time.
//!
//! Whoever uses an adapter does it a step at a time, from its own thread, so that meanwhile the rest of
//! what is plugged in is still attended to.

use super::foreign::{self, Port};
use super::xhci::{Controller, Endpoint, PATIENCE, Pipe, Result};
use super::{Bus, Switch, Use};
use crate::sync::Mutex;
use ::usb::configuration::settings;
use ::wifi::apart::End;
use alloc::sync::Arc;
use alloc::vec::Vec;

pub use super::xhci::Failure;

/// The endpoints of one, in the order in which its driver wants them.
pub struct Pipes {
    inputs: Vec<Pipe>,
    outputs: Vec<Pipe>,
    /// It has stopped working, and it has to be plugged in again.
    pub is_broken: bool,
}

impl Pipes {
    pub fn addresses(&self) -> Vec<u8> {
        let all = self.inputs.iter().chain(&self.outputs);
        all.map(Pipe::address).collect()
    }
}

/// The way to one that is plugged in.
pub struct Wire {
    bus: Arc<Mutex<Bus>>,
    port: Arc<Port>,
}

impl Wire {
    /// Starts to listen to those endpoints of it, which must not be in use.
    pub fn open(port: Arc<Port>, ends: &[End]) -> Result<Self> {
        let found = Arc::new(Mutex::new(None));
        // Only the thread of the ports has the buses.
        super::switch(Switch::Reach(port.clone(), found.clone())).map_err(|_| Failure::Gone)?;
        let bus = found.lock().take().ok_or(Failure::Gone)?;
        let all = settings(&port.configuration);
        let all = all.iter().filter(|one| one.number == 0);
        let all: Vec<Endpoint> = all.flat_map(foreign::endpoints).collect();
        let find = |end: &End| all.iter().find(|one| one.address() == end.address).copied();
        let wanted: Option<Vec<Endpoint>> = ends.iter().map(find).collect();
        let wanted = wanted.ok_or(Failure::Nonsense)?;
        let wire = Self { bus, port };
        wire.with(|controller, slot, pipes| {
            if pipes.is_some() {
                return Err(Failure::Nonsense);
            }
            // The others of the same device may be working already.
            if wire.port.is_whole() || !controller.is_configured(slot) {
                controller.set_configuration(slot, wire.port.configuration[5])?;
            }
            let all = controller.reconfigure(slot, wire.port.speed, &[], &wanted, None)?;
            // First it gets an owner: the controller already knows where its memory is.
            let (inputs, outputs) = all.into_iter().partition(|one| one.address() & 0x80 != 0);
            let pipes = pipes.insert(Pipes {
                inputs,
                outputs,
                is_broken: false,
            });
            let waiting = ends.iter().filter(|end| end.address & 0x80 != 0);
            for (pipe, end) in pipes.inputs.iter_mut().zip(waiting) {
                if end.waiting > 0 {
                    pipe.enlarge(end.waiting as usize)?;
                }
                pipe.listen(controller);
            }
            Ok(())
        })?;
        Ok(wire)
    }

    /// Does something with it, if it is still there.
    fn with<T>(
        &self,
        action: impl FnOnce(&mut Controller, u8, &mut Option<Pipes>) -> Result<T>,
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
            Use::Foreign(one) if Arc::ptr_eq(&one.port, &self.port) => Some((slot, one)),
            _ => None,
        });
        let (slot, one) = found.ok_or(Failure::Gone)?;
        if one.pipes.as_ref().is_some_and(|pipes| pipes.is_broken) {
            return Err(Failure::Gone);
        }
        controller.poll();
        let result = action(controller, slot, &mut one.pipes);
        if let Some(pipes) = &mut one.pipes {
            // It may refuse a request, and be asked again.
            pipes.is_broken |=
                matches!(result, Err(error) if !matches!(error, Failure::Transfer(_)));
        }
        result
    }

    /// The controller lets go of its endpoints. If it has been unplugged, there is nothing left of them.
    pub fn close(self) {
        _ = self.with(|controller, slot, pipes| {
            if let Some(own) = pipes {
                let all = own.addresses();
                controller.reconfigure(slot, self.port.speed, &all, &[], None)?;
                *pipes = None;
            }
            Ok(())
        });
    }

    pub fn ask(&self, request: [u8; 8], data: &mut [u8], patience: u64) -> Result<usize> {
        /// Nothing takes longer, in milliseconds.
        const MOST: u64 = 10_000;
        self.with(|controller, slot, _| {
            // There are hundreds of them in a row.
            controller.is_hurried = true;
            controller.patience = patience.min(MOST) as i64;
            let result = controller.control(slot, request, data);
            controller.is_hurried = false;
            controller.patience = PATIENCE;
            result
        })
    }

    /// False if there is no room yet, which is a failure if it `is_late`.
    pub fn send(&self, output: usize, data: &[u8], is_late: bool) -> Result<bool> {
        self.with(|controller, _, pipes| {
            let pipes = pipes.as_mut().ok_or(Failure::Gone)?;
            let pipe = pipes.outputs.get_mut(output).ok_or(Failure::Nonsense)?;
            let is_sent = pipe.send(controller, data);
            pipes.is_broken |= is_sent.is_err();
            match is_sent? {
                false if is_late => Err(Failure::Silent),
                is_sent => Ok(is_sent),
            }
        })
    }

    /// The next thing that has arrived, and through which one of its inputs.
    pub fn take(&self) -> Result<Option<(usize, Vec<u8>)>> {
        self.with(|controller, _, pipes| {
            let pipes = pipes.as_mut().ok_or(Failure::Gone)?;
            // First what it says itself.
            for (which, pipe) in pipes.inputs.iter_mut().enumerate().rev() {
                match pipe.receive(controller) {
                    Ok(None) => {}
                    Ok(Some(data)) => return Ok(Some((which, data))),
                    Err(error) => {
                        pipes.is_broken = true;
                        return Err(error);
                    }
                }
            }
            Ok(None)
        })
    }
}
