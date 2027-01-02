//! The endpoints that move something at each fixed moment (isochronous), which are those of cameras and sound:
//! what does not arrive in time is lost, and it goes on. So that no moment goes by, the packets of several
//! requests are waiting in the controller.

use super::foreign::{Foreign, status_of};
use super::memory::Area;
use super::xhci::{Controller, Endpoint, Landing, Pipe, Result};
use crate::driver::usb::{Request, status};
use crate::time;
use ::usb::Speed;
use alloc::collections::VecDeque;
use alloc::vec::Vec;

/// A packet that the controller has.
struct Flight {
    /// How the controller calls it.
    at: u64,
    /// Where it is, and how much there is.
    place: usize,
    size: usize,
}

pub struct Steady {
    is_in: bool,
    /// What fits in a moment, and how long there is from one to the next.
    load: usize,
    moment: i64,
    /// The memory for the packets, which grows as it is needed.
    areas: Vec<Area>,
    free: Vec<usize>,
    /// Those of the requests, in their order.
    flights: VecDeque<Flight>,
    /// Of the first request: the packets that have ended, those that have failed, and what has been moved.
    landed: usize,
    failed: usize,
    moved: usize,
    /// When the controller last said something.
    heard: i64,
}

impl Steady {
    const MOST_FLIGHTS: usize = 1000;
    const MOST_AREAS: usize = 64;

    pub fn new(endpoint: Endpoint, speed: Speed) -> Self {
        Self {
            is_in: endpoint.is_in,
            load: endpoint.load().clamp(1, Area::MAXIMUM),
            moment: endpoint.time_of_moment(speed),
            areas: Vec::new(),
            free: Vec::new(),
            flights: VecDeque::new(),
            landed: 0,
            failed: 0,
            moved: 0,
            heard: 0,
        }
    }

    pub fn is_flying(&self) -> bool {
        !self.flights.is_empty()
    }

    fn in_each(&self) -> usize {
        Area::MAXIMUM / self.load
    }

    /// Room for a packet, if there is any left.
    fn take_place(&mut self) -> Result<Option<usize>> {
        if self.free.is_empty() && self.areas.len() < Self::MOST_AREAS {
            let first = self.areas.len() * self.in_each();
            self.areas.push(Area::new(Area::MAXIMUM, true)?);
            self.free.extend((first..first + self.in_each()).rev());
        }
        Ok(self.free.pop())
    }

    fn piece(&mut self, place: usize, size: usize) -> (u64, &mut [u8]) {
        let (area, at) = (place / self.in_each(), place % self.in_each() * self.load);
        let area = &mut self.areas[area];
        (area.phys() + at as u64, area.piece(at, size))
    }

    /// The controller leaves everything, and what had not ended has to be asked for again.
    pub fn rewind(&mut self, controller: &mut Controller, pipe: &mut Pipe) -> Result {
        if !self.flights.is_empty() {
            pipe.cancel(controller)?;
            self.forget();
        }
        Ok(())
    }

    fn forget(&mut self) {
        let all = self.flights.drain(..);
        self.free.extend(all.map(|one| one.place));
    }

    /// The first request goes away. Returns what had been moved of it.
    pub fn leave_first(&mut self) -> usize {
        self.landed = 0;
        self.failed = 0;
        core::mem::take(&mut self.moved)
    }

    pub fn serve(
        &mut self,
        controller: &mut Controller,
        pipe: &mut Pipe,
        queue: &mut VecDeque<Request>,
        held: &mut Vec<Request>,
    ) -> Result {
        /// In tenths of a microsecond, as the time.
        const SECOND: i64 = 10_000_000;
        while let Some((at, how, rest)) = pipe.landed(controller) {
            self.heard = time::uptime();
            let Some(which) = self.flights.iter().position(|one| one.at == at) else {
                continue;
            };
            // The moment of those before it went by without anyone saying so.
            for _ in 0..which {
                self.land(queue, held, status::NOT_ACCESSED, 0);
            }
            match how {
                Landing::Well => self.land(queue, held, status::SUCCESS, rest),
                Landing::Missed => self.land(queue, held, status::NOT_ACCESSED, 0),
                Landing::Failed(code) => self.land(queue, held, status_of(code), rest),
            }
        }
        // Even with nothing to say, each moment ends. If they do not, they are not going to.
        if self.is_flying() && time::uptime() - self.heard > SECOND + 2 * self.moment {
            pipe.cancel(controller)?;
            for _ in 0..self.flights.len() {
                self.land(queue, held, status::NOT_ACCESSED, 0);
            }
        }
        self.launch(controller, pipe, queue)
    }

    /// The first one of those that the controller had has ended.
    fn land(
        &mut self,
        queue: &mut VecDeque<Request>,
        held: &mut Vec<Request>,
        status: u32,
        rest: usize,
    ) {
        let Some(flight) = self.flights.pop_front() else {
            return;
        };
        self.free.push(flight.place);
        let Some(request) = queue.front_mut() else {
            return;
        };
        let is_lost = status == status::NOT_ACCESSED;
        let moved = if is_lost {
            0
        } else {
            flight.size - rest.min(flight.size)
        };
        if self.is_in && moved > 0 {
            let (at, _) = request.packet(self.landed);
            request.write(at, self.piece(flight.place, moved).1);
        }
        request.end_packet(self.landed, status, moved);
        self.landed += 1;
        self.moved += moved;
        self.failed += usize::from(status != status::SUCCESS);
        let count = request.packet_count();
        if self.landed < count {
            return;
        }
        request.note_errors(self.failed);
        let result = match self.failed == count {
            true => status::ALL_PACKETS_FAILED,
            false => status::SUCCESS,
        };
        let moved = self.leave_first();
        if let Some(request) = queue.pop_front() {
            Foreign::finish(held, request, result, moved);
        }
    }

    /// Gives the controller what fits of what it does not have yet.
    fn launch(
        &mut self,
        controller: &mut Controller,
        pipe: &mut Pipe,
        queue: &mut VecDeque<Request>,
    ) -> Result {
        const MILLISECOND: i64 = 10_000;
        let mut skipped = self.landed + self.flights.len();
        let mut has_new = false;
        'all: for request in queue.iter_mut() {
            let count = request.packet_count();
            if skipped >= count {
                skipped -= count;
                continue;
            }
            let first = core::mem::take(&mut skipped);
            if first == 0 {
                let wait = self.flights.len() as i64 * self.moment / MILLISECOND;
                request.note_start(controller.frame().wrapping_add(wait as u32 + 1));
            }
            for number in first..count {
                if self.flights.len() == Self::MOST_FLIGHTS {
                    break 'all;
                }
                let Some(place) = self.take_place()? else {
                    break 'all;
                };
                let (from, size) = request.packet(number);
                let size = size.min(self.load);
                let is_in = self.is_in;
                let (phys, data) = self.piece(place, size);
                if !is_in {
                    request.read(from, data);
                }
                let at = pipe.push_steady(phys, size);
                if self.flights.is_empty() {
                    self.heard = time::uptime();
                }
                self.flights.push_back(Flight { at, place, size });
                has_new = true;
            }
        }
        if has_new {
            pipe.go(controller);
        }
        Ok(())
    }
}
