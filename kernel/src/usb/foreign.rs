//! The USB devices, or the functions of those that have several, that the drivers of Windows take
//! charge of. What they ask for arrives here already understood (`driver::usb`), and is done by the
//! thread of the ports, which is the only one that talks to the controllers.
//!
//! What goes through the control endpoint is done at once, and the rest waits in the queue of its
//! endpoint: one piece at a time, as with WinUSB. Those that move their data at fixed moments
//! (isochronous) always have several waiting: see `steady`.

use super::offered::{self, Block};
use super::steady::Steady;
use super::wireless::Pipes;
use super::xhci::{Controller, Ending, Endpoint, Failure, Pipe};
use crate::driver::usb::{Request, What, status};
use crate::memory::PAGE_SIZE;
use crate::sync::SpinLock;
use ::usb::Speed;
use ::usb::configuration::{Setting, Way, settings};
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::device::Device;
use comun::driver::Place;

type Result<T = ()> = super::Result<T>;

#[derive(Default)]
struct Waiting {
    /// It can no longer be used.
    is_over: bool,
    requests: VecDeque<Request>,
    /// Those that somebody no longer wants, by their number.
    cancelled: Vec<usize>,
}

/// What its driver sees of a device.
pub struct Port {
    pub place: Place,
    /// As it is in the inventory.
    pub device: Device,
    /// Only with its own interfaces.
    pub configuration: Vec<u8>,
    pub speed: Speed,
    /// With a lock that can be taken from anywhere: they ask with a high priority.
    waiting: SpinLock<Waiting>,
}

impl Port {
    pub fn is_whole(&self) -> bool {
        matches!(self.place, Place::Usb(_, _, None))
    }

    pub fn is_over(&self) -> bool {
        self.waiting.lock().is_over
    }

    pub fn ask(&self, request: Request) {
        // From here on, whoever cancels it only says so.
        if !request.hold() {
            return request.finish(status::CANCELED, 0);
        }
        let mut waiting = self.waiting.lock();
        if !waiting.is_over {
            waiting.requests.push_back(request);
            drop(waiting);
            return offered::call();
        }
        drop(waiting);
        // If it is being cancelled, it is done by whoever does it (`cancel`).
        match request.take() {
            true => request.finish(status::DEVICE_GONE, 0),
            false => self.leave_to_canceller(request),
        }
    }

    /// Somebody no longer wants a request.
    pub fn cancel(&self, id: usize) {
        let mut waiting = self.waiting.lock();
        if waiting.is_over {
            let at = waiting.requests.iter().position(|one| one.id() == id);
            match at.and_then(|at| waiting.requests.remove(at)) {
                Some(request) => {
                    drop(waiting);
                    request.finish(status::CANCELED, 0);
                }
                None => waiting.cancelled.push(id),
            }
            return;
        }
        waiting.cancelled.push(id);
        drop(waiting);
        offered::call();
    }

    /// There is no longer any thread that looks at them: the last one of the two to arrive ends it.
    fn leave_to_canceller(&self, request: Request) {
        let mut waiting = self.waiting.lock();
        let at = waiting.cancelled.iter().position(|&id| id == request.id());
        match at {
            Some(at) => {
                waiting.cancelled.remove(at);
                drop(waiting);
                request.finish(status::CANCELED, 0);
            }
            None => waiting.requests.push_back(request),
        }
    }
}

/// An endpoint of one of its interfaces.
struct Line {
    address: u8,
    interface: u8,
    pipe: Pipe,
    /// Only if it is isochronous.
    steady: Option<Steady>,
    memory: Option<Block>,
    queue: VecDeque<Request>,
    /// What the controller has now, and what has been done of the first one of the queue.
    moving: Option<usize>,
    done: usize,
    /// It has failed, and it does nothing until it is told to start again.
    is_halted: bool,
}

pub struct Foreign {
    pub port: Arc<Port>,
    slot: u8,
    lines: Vec<Line>,
    /// The way in which each of its interfaces works.
    chosen: Vec<(u8, u8)>,
    /// Those that have ended while somebody was cancelling them. They end when it says so.
    held: Vec<Request>,
    /// Those that its driver uses on its own.
    pub pipes: Option<Pipes>,
}

/// What the whole bus has to do.
pub enum Wish {
    Reset(Request),
    /// To take it out and plug it in again.
    Cycle(Request),
}

/// What the driver is told of an error of the controller.
pub fn status_of(code: u8) -> u32 {
    match code {
        3 => status::BUFFER_OVERRUN,
        4 => status::XACT_ERROR,
        6 => status::STALL_PID,
        // There is no room for it in the bus.
        7 | 8 => status::NO_BANDWIDTH,
        _ => status::INTERNAL_HC_ERROR,
    }
}

fn status_of_failure(error: Failure) -> u32 {
    match error {
        Failure::Transfer(code) => status_of(code),
        Failure::NoMemory => status::INSUFFICIENT_RESOURCES,
        Failure::Silent => status::TIMEOUT,
        Failure::Gone | Failure::Restarted => status::DEVICE_GONE,
        Failure::Nonsense => status::INVALID_PARAMETER,
    }
}

/// Those of an interface, for the controller.
pub fn endpoints(setting: &Setting) -> Vec<Endpoint> {
    let all = setting.points.iter();
    all.map(|one| Endpoint {
        number: one.address & 0xF,
        is_in: one.is_in(),
        is_bulk: one.way == Way::Bulk,
        packet: one.packet,
        interval: one.interval,
        steady: (one.way == Way::Isochronous).then_some((one.burst, one.times)),
    })
    .collect()
}

impl Foreign {
    pub fn new(
        slot: u8,
        place: Place,
        device: Device,
        configuration: Vec<u8>,
        speed: Speed,
    ) -> Self {
        Self {
            port: Arc::new(Port {
                place,
                device,
                configuration,
                speed,
                waiting: SpinLock::new(Waiting::default()),
            }),
            slot,
            lines: Vec::new(),
            chosen: Vec::new(),
            held: Vec::new(),
            pipes: None,
        }
    }

    pub fn finish(held: &mut Vec<Request>, mut request: Request, status: u32, moved: usize) {
        match request.take() {
            true => request.finish(status, moved),
            false => {
                // Its number has not arrived yet.
                request.note(moved);
                held.push(request);
            }
        }
    }

    /// It is no longer there, or its driver has left it: nothing is left halfway.
    pub fn stop(&mut self) {
        let all = self.lines.iter_mut();
        let queued: Vec<Request> = all.flat_map(|one| one.queue.drain(..)).collect();
        let held = core::mem::take(&mut self.held);
        let (waiting, cancelled) = {
            let mut waiting = self.port.waiting.lock();
            waiting.is_over = true;
            let cancelled = core::mem::take(&mut waiting.cancelled);
            (core::mem::take(&mut waiting.requests), cancelled)
        };
        for request in queued.into_iter().chain(held).chain(waiting) {
            if cancelled.contains(&request.id()) {
                request.finish(status::CANCELED, 0);
            } else if request.take() {
                request.finish(status::DEVICE_GONE, 0);
            } else {
                self.port.leave_to_canceller(request);
            }
        }
    }

    /// The same, and the controller also lets go of its endpoints: the device is still there.
    pub fn leave(&mut self, controller: &mut Controller) {
        self.stop();
        _ = self.let_go(controller, |_| true);
        if let Some(pipes) = self.pipes.take() {
            let all = pipes.addresses();
            let result = controller.reconfigure(self.slot, self.port.speed, &all, &[], None);
            if result.is_err() {
                // The controller may still be using their memory.
                core::mem::forget(pipes);
            }
        }
        if self.port.is_whole() && controller.is_configured(self.slot) {
            _ = controller.set_configuration(self.slot, 0);
        }
    }

    /// Does what has been asked for. Returns whether it has to be looked at often.
    pub fn serve(&mut self, controller: &mut Controller, wishes: &mut Vec<Wish>) -> Result<bool> {
        loop {
            let (next, cancelled) = {
                let mut waiting = self.port.waiting.lock();
                let next = waiting.requests.pop_front();
                let cancelled = core::mem::take(&mut waiting.cancelled);
                (next, cancelled)
            };
            let is_last = next.is_none();
            if let Some(request) = next {
                self.attend(controller, request, wishes)?;
            }
            // One that has not arrived yet stays for when it does.
            let unknown: Vec<usize> = {
                let mut all = Vec::new();
                for id in cancelled {
                    if !self.forget(controller, id)? {
                        all.push(id);
                    }
                }
                all
            };
            if !unknown.is_empty() {
                self.port.waiting.lock().cancelled.extend(unknown);
            }
            if is_last {
                break;
            }
        }
        let mut is_busy = false;
        for line in &mut self.lines {
            line.serve(controller, &mut self.held)?;
            is_busy |= line.moving.is_some() || line.steady.as_ref().is_some_and(Steady::is_flying);
        }
        Ok(is_busy || !self.held.is_empty())
    }

    /// Ends a request that is no longer wanted, if it is here.
    fn forget(&mut self, controller: &mut Controller, id: usize) -> Result<bool> {
        if let Some(at) = self.held.iter().position(|one| one.id() == id) {
            let request = self.held.swap_remove(at);
            let moved = request.noted();
            request.finish(status::CANCELED, moved);
            return Ok(true);
        }
        for line in &mut self.lines {
            let Some(at) = line.queue.iter().position(|one| one.id() == id) else {
                continue;
            };
            if let Some(steady) = &mut line.steady {
                // The others start again from where they were.
                steady.rewind(controller, &mut line.pipe)?;
            }
            let moved = match at {
                0 => line.interrupt(controller)?,
                _ => 0,
            };
            if let Some(request) = line.queue.remove(at) {
                request.finish(status::CANCELED, moved);
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn attend(
        &mut self,
        controller: &mut Controller,
        mut request: Request,
        wishes: &mut Vec<Wish>,
    ) -> Result {
        let what = request.what().clone();
        let result = match what {
            What::Transfer(address) | What::Stream(address) => {
                let is_stream = matches!(what, What::Stream(_));
                let line = self.lines.iter_mut().find(|one| one.address == address);
                let status = match line {
                    None => status::INVALID_PIPE_HANDLE,
                    Some(line) if line.steady.is_some() != is_stream => status::INVALID_PIPE_HANDLE,
                    Some(line) if line.is_halted => status::ENDPOINT_HALTED,
                    Some(line) => {
                        line.queue.push_back(request);
                        return Ok(());
                    }
                };
                Self::finish(&mut self.held, request, status, 0);
                return Ok(());
            }
            // Nobody cancels what is done at once.
            _ if !request.take() => {
                self.held.push(request);
                return Ok(());
            }
            What::Reset => {
                wishes.push(Wish::Reset(request));
                return Ok(());
            }
            What::Cycle => {
                wishes.push(Wish::Cycle(request));
                return Ok(());
            }
            What::Control(setup) => self.control(controller, setup, request.data()),
            What::Configure(chosen) => self.configure(controller, chosen).map(|()| 0),
            What::Unconfigure => self.unconfigure(controller).map(|()| 0),
            What::Choose(interface, number) => {
                self.choose(controller, interface, number).map(|()| 0)
            }
            What::Abort(address) => {
                self.abort(controller, |line| line.address == address)?;
                Ok(0)
            }
            What::Restart(address, which) => self.restart(controller, address, which).map(|()| 0),
            What::Frame => {
                request
                    .data()
                    .copy_from_slice(&controller.frame().to_le_bytes());
                Ok(4)
            }
        };
        match result {
            Ok(moved) => request.finish(status::SUCCESS, moved),
            Err(status) => request.finish(status, 0),
        }
        Ok(())
    }

    fn control(
        &mut self,
        controller: &mut Controller,
        mut setup: [u8; 8],
        data: &mut [u8],
    ) -> core::result::Result<usize, u32> {
        /// Of the standard ones, what the bus has to know.
        const SET_ADDRESS: u8 = 5;
        const SET_CONFIGURATION: u8 = 9;
        const SET_INTERFACE: u8 = 11;
        const CLEAR_HALT: [u8; 4] = [2, 1, 0, 0];
        if setup[0] & 0x60 == 0
            && [SET_ADDRESS, SET_CONFIGURATION, SET_INTERFACE].contains(&setup[1])
        {
            return Err(status::INVALID_PARAMETER);
        }
        if setup[..4] == CLEAR_HALT && self.lines.iter().any(|one| one.address == setup[4]) {
            self.restart(controller, setup[4], [true, true])?;
            return Ok(0);
        }
        if data.len() > PAGE_SIZE as usize {
            return Err(status::INVALID_PARAMETER);
        }
        [setup[6], setup[7]] = (data.len() as u16).to_le_bytes();
        let result = controller.control(self.slot, setup, data);
        if result == Err(Failure::Silent) {
            // The next ones may have better luck.
            controller.give_up(self.slot).map_err(status_of_failure)?;
        }
        result.map_err(status_of_failure)
    }

    /// Ends everything that some endpoints were doing.
    fn abort(&mut self, controller: &mut Controller, is_it: impl Fn(&Line) -> bool) -> Result {
        for line in self.lines.iter_mut().filter(|line| is_it(line)) {
            let mut moved = line.interrupt(controller)?;
            for request in core::mem::take(&mut line.queue) {
                Self::finish(&mut self.held, request, status::CANCELED, moved);
                moved = 0;
            }
        }
        Ok(())
    }

    /// The controller no longer has some endpoints.
    fn let_go(&mut self, controller: &mut Controller, is_it: impl Fn(&Line) -> bool) -> Result {
        let dropped: Vec<u8> = self
            .lines
            .iter()
            .filter(|one| is_it(one))
            .map(|one| one.address)
            .collect();
        if !dropped.is_empty() {
            controller.reconfigure(self.slot, self.port.speed, &dropped, &[], None)?;
        }
        self.lines.retain(|line| !is_it(line));
        Ok(())
    }

    fn setting(&self, interface: u8, number: u8) -> core::result::Result<Setting, u32> {
        let mut all = settings(&self.port.configuration).into_iter();
        all.find(|one| (one.interface, one.number) == (interface, number))
            .ok_or(status::INTERFACE_NOT_FOUND)
    }

    /// Tells the controller about the endpoints of an interface.
    fn get_ready(&mut self, controller: &mut Controller, setting: &Setting) -> Result {
        let points = endpoints(setting);
        let mut pipes = Vec::new();
        if !points.is_empty() {
            pipes = controller.reconfigure(self.slot, self.port.speed, &[], &points, None)?;
        }
        let mut pipes = pipes.into_iter();
        for point in &setting.points {
            let Some(pipe) = pipes.next() else { break };
            let is_steady = point.way == Way::Isochronous;
            let steady = is_steady.then(|| Steady::new(pipe.endpoint(), self.port.speed));
            self.lines.push(Line {
                address: point.address,
                interface: setting.interface,
                pipe,
                steady,
                memory: None,
                queue: VecDeque::new(),
                moving: None,
                done: 0,
                is_halted: false,
            });
        }
        Ok(())
    }

    fn configure(
        &mut self,
        controller: &mut Controller,
        chosen: Vec<(u8, u8)>,
    ) -> core::result::Result<(), u32> {
        let all: core::result::Result<Vec<Setting>, u32> = chosen
            .iter()
            .map(|&(interface, number)| self.setting(interface, number))
            .collect();
        let all = all?;
        self.abort(controller, |_| true)
            .map_err(status_of_failure)?;
        self.chosen.clear();
        self.let_go(controller, |_| true)
            .map_err(status_of_failure)?;
        self.set_up(controller, &all).map_err(|error| match error {
            Failure::Transfer(_) => status::SET_CONFIG_FAILED,
            error => status_of_failure(error),
        })?;
        self.chosen = chosen;
        Ok(())
    }

    fn set_up(&mut self, controller: &mut Controller, all: &[Setting]) -> Result {
        // The others of the same device may be working already.
        if self.port.is_whole() || !controller.is_configured(self.slot) {
            let number = self.port.configuration[5];
            controller.set_configuration(self.slot, number)?;
        }
        for one in all {
            if one.number != 0 {
                self.tell_setting(controller, one)?;
            }
            self.get_ready(controller, one)?;
        }
        Ok(())
    }

    fn tell_setting(&self, controller: &mut Controller, one: &Setting) -> Result {
        let request = [1, 11, one.number, 0, one.interface, 0, 0, 0];
        controller.control(self.slot, request, &mut []).map(drop)
    }

    fn unconfigure(&mut self, controller: &mut Controller) -> core::result::Result<(), u32> {
        let mut all = || {
            self.abort(controller, |_| true)?;
            self.chosen.clear();
            self.let_go(controller, |_| true)?;
            match self.port.is_whole() {
                true => controller.set_configuration(self.slot, 0),
                false => Ok(()),
            }
        };
        all().map_err(status_of_failure)
    }

    fn choose(
        &mut self,
        controller: &mut Controller,
        interface: u8,
        number: u8,
    ) -> core::result::Result<(), u32> {
        let setting = self.setting(interface, number)?;
        let is_it = |line: &Line| line.interface == interface;
        let mut all = || {
            self.abort(controller, is_it)?;
            self.let_go(controller, is_it)?;
            self.chosen.retain(|one| one.0 != interface);
            self.tell_setting(controller, &setting)?;
            self.get_ready(controller, &setting)
        };
        all().map_err(status_of_failure)?;
        self.chosen.push((interface, number));
        Ok(())
    }

    /// An endpoint starts again. `which`: whether for the controller, and for the device.
    fn restart(
        &mut self,
        controller: &mut Controller,
        address: u8,
        which: [bool; 2],
    ) -> core::result::Result<(), u32> {
        let speed = self.port.speed;
        let line = self.lines.iter_mut().find(|one| one.address == address);
        let line = line.ok_or(status::INVALID_PIPE_HANDLE)?;
        if !line.queue.is_empty() {
            return Err(status::ERROR_BUSY);
        }
        let pipe = &mut line.pipe;
        let [is_ours, is_theirs] = which;
        // One that is not checked never halts.
        if is_theirs && line.steady.is_none() {
            pipe.clear_halt(controller).map_err(status_of_failure)?;
        }
        if is_ours {
            pipe.renew(controller, speed).map_err(status_of_failure)?;
            line.is_halted = false;
        }
        Ok(())
    }

    /// The device has been reset, and the controller knows it by another number. It works as it did.
    pub fn restore(&mut self, controller: &mut Controller, slot: u8) -> Result {
        self.slot = slot;
        let chosen = core::mem::take(&mut self.chosen);
        if chosen.is_empty() {
            return Ok(());
        }
        let find = |&(interface, number): &(u8, u8)| self.setting(interface, number).ok();
        let all: Vec<Setting> = chosen.iter().filter_map(find).collect();
        self.set_up(controller, &all)?;
        self.chosen = chosen;
        Ok(())
    }

    /// Before it is reset: nothing is left halfway.
    pub fn prepare_for_reset(&mut self, controller: &mut Controller) -> Result {
        self.abort(controller, |_| true)
    }

    /// The controller has closed the device. If it has not let go of its memory, it is left as it is.
    pub fn forget_lines(&mut self, is_free: bool) {
        let lines = core::mem::take(&mut self.lines);
        if !is_free {
            core::mem::forget(lines);
        }
    }
}

impl Line {
    fn is_in(&self) -> bool {
        self.address & 0x80 != 0
    }

    /// Stops what it was moving. Returns how much there is of the first one of the queue.
    fn interrupt(&mut self, controller: &mut Controller) -> Result<usize> {
        if let Some(steady) = &mut self.steady {
            steady.rewind(controller, &mut self.pipe)?;
            return Ok(steady.leave_first());
        }
        let done = core::mem::take(&mut self.done);
        let Some(size) = self.moving.take() else {
            return Ok(done);
        };
        let rest = self.pipe.cancel(controller)?;
        let moved = size - rest.unwrap_or(size).min(size);
        Ok(done + self.keep(done, moved))
    }

    /// Gives what has arrived to the first one of the queue. Returns how much fits.
    fn keep(&mut self, done: usize, moved: usize) -> usize {
        let is_in = self.is_in();
        let (Some(request), Some(memory)) = (self.queue.front_mut(), &mut self.memory) else {
            return 0;
        };
        let fits = moved.min(request.size().saturating_sub(done));
        if is_in {
            request.write(done, &memory.data()[..fits]);
        }
        fits
    }

    fn end_first(&mut self, held: &mut Vec<Request>, status: u32, moved: usize) {
        self.done = 0;
        if let Some(request) = self.queue.pop_front() {
            Foreign::finish(held, request, status, moved);
        }
    }

    fn serve(&mut self, controller: &mut Controller, held: &mut Vec<Request>) -> Result {
        if let Some(steady) = &mut self.steady {
            return steady.serve(controller, &mut self.pipe, &mut self.queue, held);
        }
        let is_in = self.is_in();
        loop {
            if let Some(size) = self.moving {
                let Some(ending) = self.pipe.ending(controller) else {
                    return Ok(());
                };
                self.moving = None;
                match ending {
                    Ending::Failed(code) => {
                        // What was behind cannot go before it.
                        self.is_halted = true;
                        let done = self.done;
                        self.end_first(held, status_of(code), done);
                        while !self.queue.is_empty() {
                            self.end_first(held, status::ENDPOINT_HALTED, 0);
                        }
                    }
                    Ending::Done(rest) => {
                        let moved = size - rest.min(size);
                        let fits = self.keep(self.done, moved);
                        self.done += fits;
                        let done = self.done;
                        let (whole, is_short_right) = match self.queue.front() {
                            Some(one) => (one.size(), one.can_be_short()),
                            None => (0, true),
                        };
                        if fits < moved {
                            self.end_first(held, status::BUFFER_OVERRUN, done);
                        } else if done >= whole {
                            self.end_first(held, status::SUCCESS, done);
                        } else if is_in && moved < size {
                            let status = match is_short_right {
                                true => status::SUCCESS,
                                false => status::ERROR_SHORT_TRANSFER,
                            };
                            self.end_first(held, status, done);
                        }
                    }
                }
            }
            let Some(request) = self.queue.front_mut() else {
                return Ok(());
            };
            let pipe = &mut self.pipe;
            if self.memory.is_none() {
                self.memory = Some(Block::new()?);
            }
            let Some(memory) = &mut self.memory else {
                return Ok(());
            };
            let most = Block::SIZE / pipe.packet() * pipe.packet();
            let mut size = (request.size() - self.done).min(most);
            if is_in {
                // The device sends whole packets.
                size = size.next_multiple_of(pipe.packet()).max(pipe.packet());
            } else {
                request.read(self.done, &mut memory.data()[..size]);
            }
            pipe.transfer(controller, memory.place(), size);
            self.moving = Some(size);
            // Whatever is already there is not left for the next turn.
            controller.poll();
        }
    }
}
