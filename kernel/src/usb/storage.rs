//! USB sticks, and the disks and card readers that work like them: SCSI orders that go through the
//! bulk endpoints. Based on the public specification of the USB Implementers Forum (Mass Storage
//! Class, Bulk-Only Transport) and on the usual SCSI orders.
//!
//! The orders are given by whoever reads or writes, a step at a time, so that meanwhile the rest of
//! what is plugged in is still attended to.

use super::memory::Page;
use super::xhci::{Controller, Failure, Pipe, Result};
use super::{Bus, Use};
use crate::fs::{self, Local, SECTOR};
use crate::memory::{OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use crate::sync::Mutex;
use crate::{println, scheduler, time};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;
use core::hint::spin_loop;
use core::sync::atomic::{AtomicU32, AtomicU64, Ordering};

/// The most that is moved with an order.
const MOST: usize = fs::MAX_SECTORS * SECTOR;
const PAGES: usize = MOST / PAGE_SIZE as usize;
/// A transfer cannot cross a multiple of this.
const LIMIT: usize = 64 * 1024;
/// A slow stick may take seconds to write.
const PATIENCE_MS: i64 = 30_000;
/// How often what has changed is saved, and it is seen whether there is another card or whether it
/// has been unplugged.
const LOOK_EVERY_MS: u64 = 500;

const IS_READY: u8 = 0x00;
const REQUEST_SENSE: u8 = 0x03;
const INQUIRY: u8 = 0x12;
const MODE_SENSE: u8 = 0x1A;
const START: u8 = 0x1B;
const READ_CAPACITY: u8 = 0x25;
const READ: u8 = 0x28;
const WRITE: u8 = 0x2A;
const SYNCHRONIZE: u8 = 0x35;

/// The order that goes before the data, and where in its page the answer goes.
const ORDER: usize = 31;
const ANSWER_AT: usize = 512;
const ANSWER: usize = 13;

/// Memory for the data, all together.
struct Block(u64);

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: it was ours, and whoever drops it has made the controller let go of it.
        unsafe { frames::free_together(self.0, PAGES) };
    }
}

pub struct Storage {
    /// Different each time that something is plugged in.
    pub id: u64,
    input: Pipe,
    output: Pipe,
    message: Page,
    block: Block,
    pub interface: u8,
    /// How many there are in the same device, as in the readers with several slots.
    pub units: u8,
    /// It has stopped working, and it has to be plugged in again.
    pub is_broken: bool,
}

impl Storage {
    pub fn new(
        input: Pipe,
        output: Pipe,
        interface: u8,
    ) -> core::result::Result<Self, OutOfMemory> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Ok(Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            input,
            output,
            message: Page::new(true)?,
            block: Block(frames::allocate_together(PAGES)?),
            interface,
            units: 1,
            is_broken: false,
        })
    }

    fn data(&mut self, size: usize) -> &mut [u8] {
        // SAFETY: it is ours, and only touched when there is no transfer in progress.
        unsafe { core::slice::from_raw_parts_mut(phys_to_virt(self.block.0), size.min(MOST)) }
    }
}

/// How an order has ended.
#[derive(Debug, PartialEq)]
enum Outcome {
    /// With how many bytes it has moved.
    Done(usize),
    /// It does not want to, or cannot: the kind of reason and the reason.
    Refused(u8, u8),
}

#[derive(Clone, Copy, PartialEq)]
enum Way {
    In,
    Out,
}

/// One that is plugged in, for whoever uses it.
struct Stick {
    bus: Arc<Mutex<Bus>>,
    id: u64,
    /// The number of the last order: there is only one at a time.
    turn: Mutex<u32>,
    /// How many times the card of each one has been taken out or changed. It only changes with an
    /// order, and therefore with `turn` taken.
    cards: [AtomicU32; MOST_UNITS],
}

const MOST_UNITS: usize = 8;

impl Stick {
    /// Does something with it, if it is still there.
    fn with<T>(
        &self,
        action: impl FnOnce(&mut Controller, &mut Storage) -> Result<T>,
    ) -> Result<T> {
        let mut bus = self.bus.lock();
        let Bus {
            controller,
            plugged,
            ..
        } = &mut *bus;
        let mut uses = plugged.iter_mut().flat_map(|one| &mut one.uses);
        let storage = uses.find_map(|one| match one {
            Use::Storage(storage) if storage.id == self.id => Some(storage),
            _ => None,
        });
        let storage = storage.filter(|storage| !storage.is_broken);
        let storage = storage.ok_or(Failure::Gone)?;
        controller.poll();
        let result = action(controller, storage);
        storage.is_broken |= result.is_err();
        result
    }

    /// Repeats a step until it has something.
    fn wait<T>(
        &self,
        mut step: impl FnMut(&mut Controller, &mut Storage) -> Result<Option<T>>,
    ) -> Result<T> {
        const UNITS: i64 = 10_000;
        /// 200 µs, and 20 ms.
        const WITHOUT_YIELDING: i64 = 2_000;
        const WITHOUT_SLEEPING: i64 = 20 * UNITS;
        let start = time::uptime();
        loop {
            if let Some(value) = self.with(&mut step)? {
                return Ok(value);
            }
            match time::uptime() - start {
                passed if passed < WITHOUT_YIELDING => spin_loop(),
                passed if passed < WITHOUT_SLEEPING => scheduler::yield_now(),
                passed if passed < PATIENCE_MS * UNITS => scheduler::sleep_ms(1),
                // Whatever comes later would no longer be understood.
                _ => return self.with(|_, _| Err(Failure::Silent)),
            }
        }
    }

    /// Moves some memory. Returns how much, or nothing if the device has refused.
    fn transfer(&self, way: Way, phys: u64, size: usize) -> Result<Option<usize>> {
        fn pipe(storage: &mut Storage, way: Way) -> &mut Pipe {
            match way {
                Way::In => &mut storage.input,
                Way::Out => &mut storage.output,
            }
        }
        self.with(|controller, storage| {
            pipe(storage, way).transfer(controller, phys, size);
            Ok(())
        })?;
        self.wait(|controller, storage| {
            let pipe = pipe(storage, way);
            match pipe.transferred(controller)? {
                Some(rest) => Ok(Some(Some(size - rest.min(size)))),
                None if pipe.take_refusal() => Ok(Some(None)),
                None => Ok(None),
            }
        })
    }

    /// Gives an order. The data is in the block of the device, or stays there. `None` if it refuses.
    fn give(
        &self,
        turn: &mut u32,
        unit: u8,
        order: &[u8],
        way: Way,
        size: usize,
    ) -> Result<Option<usize>> {
        *turn = turn.wrapping_add(1);
        let number = turn.to_le_bytes();
        let mut whole = Vec::from(*b"USBC");
        whole.extend(number);
        whole.extend((size as u32).to_le_bytes());
        let flags = if way == Way::In { 0x80 } else { 0 };
        whole.extend([flags, unit, order.len() as u8]);
        whole.extend(order);
        whole.resize(ORDER, 0);
        let (message, block) = self.with(|_, storage| {
            storage.message.copy_from(0, &whole);
            storage.message.copy_from(ANSWER_AT, &[0; ANSWER]);
            Ok((storage.message.phys(), storage.block.0))
        })?;
        let broken = || self.with(|_, _| Err(Failure::Nonsense));
        if self.transfer(Way::Out, message, ORDER)? != Some(ORDER) {
            return broken();
        }
        let mut done = 0;
        while done < size {
            let phys = block + done as u64;
            let part = (LIMIT - phys as usize % LIMIT).min(size - done);
            let moved = self.transfer(way, phys, part)?.unwrap_or(0);
            done += moved;
            // There is no more, or it does not want it.
            if moved < part {
                break;
            }
        }
        let answer = message + ANSWER_AT as u64;
        let mut arrived = self.transfer(Way::In, answer, ANSWER)?;
        if arrived.is_none() {
            arrived = self.transfer(Way::In, answer, ANSWER)?;
        }
        let mut answer = [0; ANSWER];
        self.with(|_, storage| {
            storage.message.copy_to(ANSWER_AT, &mut answer);
            Ok(())
        })?;
        let is_right = arrived == Some(ANSWER) && answer.starts_with(b"USBS");
        match answer[12] {
            0 if is_right && answer[4..8] == number => Ok(Some(done)),
            1 if is_right && answer[4..8] == number => Ok(None),
            _ => broken(),
        }
    }

    /// Gives an order and, if it is refused, asks why.
    fn order(
        &self,
        turn: &mut u32,
        unit: u8,
        order: &[u8],
        way: Way,
        size: usize,
    ) -> Result<Outcome> {
        const SIZE: usize = 18;
        if let Some(done) = self.give(turn, unit, order, way, size)? {
            return Ok(Outcome::Done(done));
        }
        let why = [REQUEST_SENSE, 0, 0, 0, SIZE as u8, 0];
        let mut reason = [0_u8; SIZE];
        if self.give(turn, unit, &why, Way::In, SIZE)?.is_some() {
            self.with(|_, storage| {
                reason.copy_from_slice(storage.data(SIZE));
                Ok(())
            })?;
        }
        let (kind, detail) = (reason[2] & 0xF, reason[12]);
        let is_other = (kind, detail) == (reason::ATTENTION, reason::CHANGED)
            || (kind, detail) == (reason::NOT_READY, reason::EMPTY);
        if is_other {
            self.cards[unit as usize].fetch_add(1, Ordering::Relaxed);
        }
        Ok(Outcome::Refused(kind, detail))
    }

    /// Asks something. Nothing if it does not know, or if it says less.
    fn ask<const N: usize>(&self, unit: u8, order: &[u8]) -> Result<Option<[u8; N]>> {
        let mut turn = self.turn.lock();
        let mut answer = [0; N];
        if self.order(&mut turn, unit, order, Way::In, N)? != Outcome::Done(N) {
            return Ok(None);
        }
        self.with(|_, storage| {
            answer.copy_from_slice(storage.data(N));
            Ok(Some(answer))
        })
    }

    fn card(&self, unit: u8) -> u32 {
        self.cards[unit as usize].load(Ordering::Relaxed)
    }

    /// It is not going to be used any more: a disk stops turning, and a stick or a card is given back.
    fn stop(&self, unit: u8, is_removable: bool) -> Result<Outcome> {
        const GIVE_BACK: u8 = 2;
        let how = if is_removable { GIVE_BACK } else { 0 };
        let mut turn = self.turn.lock();
        self.order(&mut turn, unit, &[START, 0, 0, 0, how, 0], Way::Out, 0)
    }

    /// Whether there is something inside. If it is only stopped, it can be started.
    fn is_ready(&self, unit: u8, can_start: bool) -> Result<bool> {
        let mut turn = self.turn.lock();
        let mut simple = |order: [u8; 6]| self.order(&mut turn, unit, &order, Way::Out, 0);
        // It says once each thing that has happened to it, such as having been plugged in.
        for _ in 0..4 {
            match simple([IS_READY, 0, 0, 0, 0, 0])? {
                Outcome::Done(_) => return Ok(true),
                Outcome::Refused(reason::ATTENTION, reason::CHANGED) => return Ok(false),
                Outcome::Refused(reason::ATTENTION, _) => {}
                Outcome::Refused(reason::NOT_READY, reason::NOT_STARTED) if can_start => {
                    simple([START, 0, 0, 0, 1, 0])?;
                    return Ok(false);
                }
                Outcome::Refused(..) => return Ok(false),
            }
        }
        Ok(false)
    }
}

mod reason {
    pub const NOT_READY: u8 = 2;
    pub const ATTENTION: u8 = 6;
    pub const PROTECTED: u8 = 7;
    /// It does not know that order.
    pub const NOT_KNOWN: u8 = 5;
    /// Of the first one.
    pub const NOT_STARTED: u8 = 0x04;
    pub const EMPTY: u8 = 0x3A;
    /// Of the second one.
    pub const CHANGED: u8 = 0x28;
}

/// One of the units of a device, as a disk.
struct Disk {
    stick: Arc<Stick>,
    unit: u8,
    /// Which card it is: nothing is asked of any other one.
    card: u32,
    sectors: u64,
    /// It has a cache of its own that has to be emptied.
    has_cache: bool,
}

fn status(failure: Failure) -> Status {
    match failure {
        Failure::Gone => Status::NO_SUCH_DEVICE,
        _ => Status::IO_DEVICE_ERROR,
    }
}

impl Disk {
    /// Nothing if it is not something that can be used, such as a disc drive.
    fn open(stick: &Arc<Stick>, unit: u8, card: u32) -> Result<Option<Self>> {
        let ask = [READ_CAPACITY, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let Some(answer) = stick.ask::<8>(unit, &ask)? else {
            return Ok(None);
        };
        let [a, b, c, d, e, f, g, h] = answer;
        let last = u32::from_be_bytes([a, b, c, d]);
        let sector = u32::from_be_bytes([e, f, g, h]);
        Ok((sector as usize == SECTOR).then(|| Self {
            stick: stick.clone(),
            unit,
            card,
            sectors: u64::from(last) + 1,
            has_cache: true,
        }))
    }

    /// Gives an order with sectors. `before` and `after` move the data between the block of the device
    /// and whoever asks for it: nobody else can use it meanwhile.
    fn order(
        &self,
        (order, way): (u8, Way),
        sector: u32,
        size: usize,
        before: impl Fn(&mut [u8]),
        after: impl FnOnce(&[u8]),
    ) -> fs::Result {
        let [a, b, c, d] = sector.to_be_bytes();
        let [high, low] = ((size / SECTOR) as u16).to_be_bytes();
        let whole = [order, 0, a, b, c, d, 0, high, low, 0];
        let mut turn = self.stick.turn.lock();
        let mut is_first = true;
        loop {
            if self.stick.card(self.unit) != self.card {
                return Err(Status::NO_SUCH_DEVICE);
            }
            let ready = self.stick.with(|_, storage| {
                before(storage.data(size));
                Ok(())
            });
            ready.map_err(status)?;
            let outcome = self.stick.order(&mut turn, self.unit, &whole, way, size);
            return match outcome.map_err(status)? {
                Outcome::Done(done) if done == size => {
                    let taken = self.stick.with(|_, storage| {
                        after(storage.data(size));
                        Ok(())
                    });
                    taken.map_err(status)
                }
                // It says once what has happened to it, and does nothing else.
                Outcome::Refused(reason::ATTENTION, detail)
                    if is_first && detail != reason::CHANGED =>
                {
                    is_first = false;
                    continue;
                }
                Outcome::Refused(reason::PROTECTED, _) => Err(Status::MEDIA_WRITE_PROTECTED),
                Outcome::Refused(reason::NOT_KNOWN, _) => Err(Status::NOT_SUPPORTED),
                _ if self.stick.card(self.unit) != self.card => Err(Status::NO_SUCH_DEVICE),
                _ => Err(Status::IO_DEVICE_ERROR),
            };
        }
    }
}

impl fs::Drive for Disk {
    fn sectors(&self) -> u64 {
        self.sectors
    }

    fn read(&mut self, sector: u32, buffer: &mut [[u8; SECTOR]]) -> fs::Result {
        let target = buffer.as_flattened_mut();
        let size = target.len();
        let take = |data: &[u8]| target.copy_from_slice(data);
        self.order((READ, Way::In), sector, size, |_| {}, take)
    }

    fn write(&mut self, sector: u32, data: &[[u8; SECTOR]]) -> fs::Result {
        let source = data.as_flattened();
        let give = |target: &mut [u8]| target.copy_from_slice(source);
        self.order((WRITE, Way::Out), sector, source.len(), give, |_| {})
    }

    fn flush(&mut self) -> fs::Result {
        if !self.has_cache {
            return Ok(());
        }
        match self.order((SYNCHRONIZE, Way::Out), 0, 0, |_| {}, |_| {}) {
            Err(Status::NOT_SUPPORTED) => {
                self.has_cache = false;
                Ok(())
            }
            result => result,
        }
    }
}

/// Those that are a drive now, with the number of their device.
static DRIVES: Mutex<Vec<(u64, Arc<Local>)>> = Mutex::new(Vec::new());

/// Before taking them out: it leaves their drives as any other system expects them. Fails if something is
/// open in any of them.
pub fn let_go(sticks: &[u64]) -> fs::Result {
    let drives: Vec<Arc<Local>> = {
        let all = DRIVES.lock();
        let own = all.iter().filter(|one| sticks.contains(&one.0));
        own.map(|one| one.1.clone()).collect()
    };
    // Those that have been ejected no longer have anything open.
    let mut left = drives.iter().filter(|drive| !drive.is_gone());
    if left.clone().any(|drive| drive.is_used()) {
        return Err(Status::DEVICE_BUSY);
    }
    left.try_for_each(|drive| fs::eject(drive, 0))
}

fn forget(drive: &Arc<Local>) {
    DRIVES.lock().retain(|one| !Arc::ptr_eq(&one.1, drive));
}

fn unplug(drive: &Arc<Local>) {
    fs::unplug(drive);
    forget(drive);
}

/// Makes a drive of each of the units, and takes them away when they leave.
fn look_after(stick: Arc<Stick>, units: u8, place: [u32; 2]) {
    /// What there is in a unit.
    #[derive(Clone)]
    enum Place {
        Empty,
        /// It is not known how to use it.
        Strange,
        Drive(Arc<Local>),
        /// It is still plugged in, and it is not touched until it is taken out.
        Ejected,
    }
    // With the card that each one had then.
    let mut places = [const { (Place::Empty, 0) }; MOST_UNITS];
    let mut kinds = Vec::new();
    for unit in 0..units.min(MOST_UNITS as u8) {
        // Those that are neither disks nor say what they are, are left alone.
        let Ok(answer) = stick.ask::<36>(unit, &[INQUIRY, 0, 0, 0, 36, 0]) else {
            return;
        };
        if let Some([0, flags, ..]) = answer {
            kinds.push((unit, flags & 0x80 != 0));
        }
    }
    while !kinds.is_empty() {
        for &(unit, is_removable) in &kinds {
            let (own, card) = &mut places[unit as usize];
            if let Place::Drive(drive) = own
                && drive.is_gone()
            {
                forget(drive);
                if let Some(request) = drive.take_request() {
                    let old = drive.clone();
                    let result = reformat(&stick, unit, *card, &request);
                    // It is opened again even if it has failed: it may have something left.
                    let new = mount(&stick, unit, *card, is_removable, place, Some(old.letter));
                    let letter = new.as_ref().map(|drive| drive.letter);
                    *own = new.map_or(Place::Strange, Place::Drive);
                    old.answer(result.and(letter.ok_or(Status::NO_SUCH_DEVICE)));
                } else {
                    *own = Place::Ejected;
                    // It no longer matters whether it knows how to do it.
                    _ = stick.stop(unit, is_removable);
                }
            }
            let is_ready = match own {
                // It does not change without being unplugged.
                Place::Drive(_) | Place::Ejected if !is_removable => stick.with(|_, _| Ok(true)),
                Place::Ejected => stick.is_ready(unit, false),
                _ => stick.is_ready(unit, true),
            };
            let Ok(is_ready) = is_ready else {
                for (own, _) in &places {
                    if let Place::Drive(drive) = own {
                        unplug(drive);
                    }
                }
                return;
            };
            let now = stick.card(unit);
            let is_ejected = matches!(own, Place::Ejected);
            if !is_ready && !is_ejected || now != *card {
                if let Place::Drive(drive) = own {
                    unplug(drive);
                }
                (*own, *card) = (Place::Empty, now);
            }
            match own {
                Place::Empty if is_ready => {
                    *own = match mount(&stick, unit, now, is_removable, place, None) {
                        Some(drive) => Place::Drive(drive),
                        None => Place::Strange,
                    };
                }
                Place::Drive(drive) => fs::save(drive),
                _ => {}
            }
        }
        scheduler::sleep_ms(LOOK_EVERY_MS);
    }
}

/// Erases what there is in a unit and leaves it empty, as someone has asked.
fn reformat(stick: &Arc<Stick>, unit: u8, card: u32, request: &fs::Request) -> fs::Result {
    let disk = Disk::open(stick, unit, card).map_err(status)?;
    let disk = disk.ok_or(Status::NO_SUCH_DEVICE)?;
    println!("USB: se da formato a una unidad");
    request.attend(Box::new(disk))
}

fn mount(
    stick: &Arc<Stick>,
    unit: u8,
    card: u32,
    is_removable: bool,
    place: [u32; 2],
    wanted: Option<char>,
) -> Option<Arc<Local>> {
    const ALL_PAGES: u8 = 0x3F;
    const PROTECTED: u8 = 0x80;
    let disk = Disk::open(stick, unit, card).ok()??;
    // Those that do not know how to say it, can be written.
    let mode = stick.ask::<4>(unit, &[MODE_SENSE, 0, ALL_PAGES, 0, 4, 0]);
    let can_write = !matches!(mode, Ok(Some([_, _, flags, _])) if flags & PROTECTED != 0);
    match fs::plug(Box::new(disk), is_removable, can_write, Some(place), wanted) {
        Ok(drive) => {
            DRIVES.lock().push((stick.id, drive.clone()));
            Some(drive)
        }
        Err(Status::UNRECOGNIZED_VOLUME) => {
            println!("USB: una unidad que no es para los registros de windrost: no se toca");
            None
        }
        Err(error) => {
            println!("USB: una unidad que no se puede usar ({:#x})", error.0);
            None
        }
    }
}

/// Starts to take care of one that has just been plugged in.
pub(super) fn start(bus: &Arc<Mutex<Bus>>, id: u64, units: u8, place: [u32; 2]) {
    let stick = Arc::new(Stick {
        bus: bus.clone(),
        id,
        turn: Mutex::new(0),
        cards: [const { AtomicU32::new(0) }; MOST_UNITS],
    });
    // Without memory for it, it is as if it were not there.
    _ = scheduler::spawn("memoria USB", scheduler::NORMAL, move || {
        look_after(stick, units, place)
    });
}
