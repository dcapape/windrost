//! The wifi adapters, those of each maker with its own library. They go like the sticks: whoever uses
//! one does it a step at a time, from its own thread, so that meanwhile the rest of what is plugged in is
//! still attended to.

use super::xhci::{self, Controller, Endpoint, Failure, Pipe, Result};
use super::{Bus, Interface, OF_MAKER, Use, now};
use crate::memory::{OutOfMemory, PAGE_SIZE};
use crate::scheduler;
use crate::sync::Mutex;
use crate::wifi::real;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::sync::atomic::{AtomicU64, Ordering};
use wifi_atheros::usb as atheros;
use wifi_broadcom::usb as broadcom;
use wifi_card::Clock;
use wifi_marvell::usb as marvell;
use wifi_mediatek::usb as mediatek;
use wifi_mediatek_old::usb as mediatek_old;
use wifi_ralink::usb as ralink;
use wifi_realtek::{Model, usb as realtek};
use wifi_realtek_ax::usb as realtek_ax;

#[derive(Clone, Copy)]
enum Maker {
    MediaTek,
    MediaTekOld,
    MediaTek7601,
    Realtek(Model),
    RealtekAx(wifi_realtek_ax::Model),
    Broadcom,
    Atheros(wifi_atheros::Model),
    Ralink(wifi_ralink::Model),
    Marvell(marvell::Model),
}

/// One that is known how to use, with what it has.
#[derive(Clone, Copy)]
pub struct Known {
    maker: Maker,
    interface: u8,
    inputs: usize,
    outputs: usize,
    /// How much fits in a packet of its first output.
    packet: usize,
    /// And of the last one.
    last_packet: usize,
}

/// Those of an interface that are of bulk or of interrupts, and go in one direction.
fn those(one: &Interface, is_bulk: bool, is_in: bool) -> Vec<Endpoint> {
    let all = one.endpoints.iter().copied();
    all.filter(|one| (one.is_bulk, one.is_in) == (is_bulk, is_in))
        .collect()
}

/// Whether one of the known ones could have that interface, which only says that it is of its
/// manufacturer. If so, it is worth asking which one it is.
pub fn is_possible(one: &Interface) -> bool {
    let has = |is_in| one.endpoints.iter().any(|one| one.is_in == is_in);
    has(true) && has(false)
}

const BROADCOM: [u8; 3] = [OF_MAKER, 2, OF_MAKER];

/// Which one it is, if it is known, and the endpoints that matter of that interface: first those of input,
/// and each in the order in which it says them.
pub fn find((vendor, product): (u16, u16), one: &Interface) -> Option<(Known, Vec<Endpoint>)> {
    let maker = if mediatek::is_one(vendor, product) {
        Maker::MediaTek
    } else if mediatek_old::is_one(vendor, product) {
        Maker::MediaTekOld
    } else if wifi_mediatek_7601::is_one(vendor, product) {
        Maker::MediaTek7601
    } else if broadcom::is_one(vendor, product) {
        Maker::Broadcom
    } else if let Some(model) = atheros::find(vendor, product) {
        Maker::Atheros(model)
    } else if let Some(model) = marvell::find(vendor, product) {
        Maker::Marvell(model)
    } else if let Some(model) = ralink::find(vendor, product) {
        Maker::Ralink(model)
    } else if let Some(model) = realtek_ax::find(vendor, product) {
        Maker::RealtekAx(model)
    } else {
        Maker::Realtek(realtek::find(vendor, product)?)
    };
    let bulk = |is_in| those(one, true, is_in);
    let (mut inputs, mut outputs) = (bulk(true), bulk(false));
    // Those of MediaTek may have more than the ones that are used, which are the first ones.
    let mut has_first = |count_in, count_out| {
        inputs.truncate(count_in);
        outputs.truncate(count_out);
        (inputs.len(), outputs.len()) == (count_in, count_out)
    };
    let is_right = match maker {
        Maker::MediaTek => has_first(mediatek::INPUTS, mediatek::OUTPUTS),
        Maker::MediaTekOld => has_first(mediatek_old::INPUTS, mediatek_old::OUTPUTS),
        Maker::MediaTek7601 => has_first(wifi_mediatek_7601::INPUTS, wifi_mediatek_7601::OUTPUTS),
        Maker::Realtek(_) => inputs.len() == 1 && realtek::OUTPUTS.contains(&outputs.len()),
        Maker::RealtekAx(_) => {
            let is_right = realtek_ax::INPUTS.contains(&inputs.len());
            inputs.truncate(1);
            is_right && realtek_ax::OUTPUTS.contains(&outputs.len())
        }
        Maker::Ralink(_) => inputs.len() == 1 && ralink::OUTPUTS.contains(&outputs.len()),
        Maker::Marvell(model) => {
            /// That of the frames, and that of everything else, which is always the last one.
            const NUMBERS: [u8; 2] = [2, 1];
            let all = |is_in| -> Vec<Endpoint> {
                let is_it = |one: &Endpoint, number| (one.number, one.is_in) == (number, is_in);
                let find = |number| one.endpoints.iter().find(|one| is_it(one, number));
                NUMBERS.into_iter().filter_map(find).copied().collect()
            };
            (inputs, outputs) = (all(true), all(false));
            let counts = (inputs.len(), outputs.len());
            // Until it has its program, it may only have the last one.
            match model.is_running {
                true => one.class == marvell::CLASS && counts == (2, 2) && inputs[0].is_bulk,
                false => inputs.last().is_some_and(|one| one.number == 1) && counts.0 == counts.1,
            }
        }
        Maker::Broadcom => {
            inputs.truncate(1);
            outputs.truncate(1);
            one.class == BROADCOM && (inputs.len(), outputs.len()) == (1, 1)
        }
        Maker::Atheros(_) => {
            // The frames go through the first ones of bulk, and the orders through those of interrupts.
            inputs.truncate(1);
            outputs.truncate(1);
            inputs.extend(those(one, false, true));
            outputs.extend(those(one, false, false));
            (inputs.len(), outputs.len()) == (2, 2)
        }
    };
    let known = Known {
        maker,
        interface: one.number,
        inputs: inputs.len(),
        outputs: outputs.len(),
        packet: usize::from(outputs.first()?.packet & 0x7FF),
        last_packet: usize::from(outputs.last()?.packet & 0x7FF),
    };
    inputs.extend(outputs);
    is_right.then_some((known, inputs))
}

/// The transfers for what arrives from the air, which is only looked at on every tick.
const FRAMES: usize = 96;
/// And those for what a card of Marvell says itself.
const NEWS: usize = 8;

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
        if let (Maker::Marvell(_), [_, last]) = (known.maker, &mut inputs[..]) {
            // What it says through it may not fit in one of its packets.
            last.enlarge(NEWS)?;
        }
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
    /// The start of something that has not arrived whole yet.
    joined: Vec<u8>,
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
        /// Those of Broadcom take up to two seconds.
        const LONG: i64 = 2500;
        let patience = match self.known.maker {
            Maker::Broadcom => LONG,
            _ => xhci::PATIENCE,
        };
        self.with(|controller, slot, _| {
            // There are hundreds of them in a row.
            controller.is_hurried = true;
            controller.patience = patience;
            let result = controller.control(slot, request, data);
            controller.is_hurried = false;
            controller.patience = xhci::PATIENCE;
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

    /// The next thing that has arrived, and through which one of its inputs.
    fn take(&mut self) -> Result<Option<(usize, Vec<u8>)>> {
        self.with(|controller, _, one| {
            // First what it says itself.
            for (which, pipe) in one.inputs.iter_mut().enumerate().rev() {
                match pipe.receive(controller) {
                    Ok(None) => {}
                    Ok(Some(data)) => return Ok(Some((which, data))),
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
        Ok(self.take()?.map(|(_, data)| data))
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
        Ok(self.take()?.map(|(_, data)| data))
    }
}

impl realtek_ax::Bus for Wire {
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

    /// They send more at once than fits in a buffer, and then what is left goes to the next ones. If it
    /// fills the last one, what comes later is joined to it: everything there says how long it is.
    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        while let Some((_, data)) = self.take()? {
            let is_full = data.len() == PAGE_SIZE as usize;
            self.joined.extend(data);
            if !is_full || self.joined.len() >= realtek_ax::RECEIVED {
                return Ok(Some(core::mem::take(&mut self.joined)));
            }
        }
        Ok(None)
    }
}

impl ralink::Bus for Wire {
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
        Ok(self.take()?.map(|(_, data)| data))
    }
}

impl broadcom::Bus for Wire {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.ask(request, data)
    }

    fn interface(&self) -> u8 {
        self.known.interface
    }

    fn packet(&self) -> usize {
        self.known.packet
    }

    fn send(&mut self, data: &[u8]) -> Result {
        self.put(0, data)
    }

    fn receive(&mut self) -> Result<Option<Vec<u8>>> {
        Ok(self.take()?.map(|(_, data)| data))
    }
}

impl mediatek_old::Bus for Wire {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.ask(request, data)
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>> {
        self.take()
    }
}

impl wifi_mediatek_7601::Bus for Wire {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.ask(request, data)
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>> {
        self.take()
    }
}

impl marvell::Bus for Wire {
    type Error = Failure;

    fn packet(&self, way: marvell::Way) -> usize {
        match way {
            marvell::Way::Frames => self.known.packet,
            marvell::Way::Orders => self.known.last_packet,
        }
    }

    fn send(&mut self, way: marvell::Way, data: &[u8]) -> Result {
        let output = match way {
            marvell::Way::Frames => 0,
            marvell::Way::Orders => self.known.outputs - 1,
        };
        self.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<(marvell::Way, Vec<u8>)>> {
        let last = self.known.inputs - 1;
        let way = |which| match which == last {
            true => marvell::Way::Orders,
            false => marvell::Way::Frames,
        };
        Ok(self.take()?.map(|(which, data)| (way(which), data)))
    }
}

impl atheros::Bus for Wire {
    type Error = Failure;

    fn control(&mut self, request: [u8; 8], data: &mut [u8]) -> Result<usize> {
        self.ask(request, data)
    }

    fn send(&mut self, output: usize, data: &[u8]) -> Result {
        self.put(output, data)
    }

    fn receive(&mut self) -> Result<Option<(usize, Vec<u8>)>> {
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
        joined: Vec::new(),
    };
    // Without memory for it, it is as if it were not there.
    _ = scheduler::spawn("wifi USB", scheduler::NORMAL, move || {
        let unplugged = Some(Failure::Gone);
        match known.maker {
            Maker::MediaTek => {
                let make = || Some(wifi_mediatek::Chip::new(mediatek::Usb::new(wire)));
                real::attend(make, unplugged, None);
            }
            Maker::MediaTekOld => {
                let make = || Some(wifi_mediatek_old::Chip::new(mediatek_old::Usb::new(wire)));
                real::attend(make, unplugged, None);
            }
            Maker::MediaTek7601 => {
                let make = || Some(wifi_mediatek_7601::Chip::new(wire, real::random_mac()));
                real::attend(make, unplugged, None);
            }
            Maker::Marvell(model) => {
                let make = || Some(marvell::Stick::new(wire, model));
                real::attend(make, unplugged, None);
            }
            Maker::Broadcom => {
                let make = || Some(broadcom::Stick::new(wire, real::random_mac()));
                real::attend(make, unplugged, None);
            }
            Maker::Atheros(model) => {
                let link = atheros::Usb::new(wire);
                let make = || Some(wifi_atheros::Chip::new(link, model, real::random_mac()));
                real::attend(make, unplugged, None);
            }
            Maker::Ralink(model) => {
                let link = ralink::Usb::new(wire);
                let make = || Some(wifi_ralink::Chip::new(link, model, real::random_mac()));
                real::attend(make, unplugged, None);
            }
            Maker::RealtekAx(model) => {
                let link = realtek_ax::Usb::new(wire);
                let make = || Some(wifi_realtek_ax::Chip::new(link, model, real::random_mac()));
                real::attend(make, unplugged, None);
            }
            Maker::Realtek(model) => {
                let make = || {
                    Some(wifi_realtek::Chip::new(
                        realtek::Usb::new(wire),
                        model,
                        real::random_mac(),
                    ))
                };
                real::attend(make, unplugged, None);
            }
        }
    });
}
