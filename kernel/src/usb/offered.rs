//! What programs talk to on their own: HID devices that windrost does not use itself, such as the
//! game controllers, and those that say that they want WinUSB. Programs open them through
//! `driver::direct`, and the thread of the USB attends what they ask for.

use super::xhci::{Controller, Failure, Pipe, Result};
use crate::driver::direct::{Door, Pending, Target, What};
use crate::memory::{OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use crate::scheduler;
use crate::sync::Mutex;
use ::usb::Speed;
use ::usb::hid::{self, Kind};
use alloc::collections::{BTreeMap, VecDeque};
use alloc::format;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::device::{self, Device, HID_INTERFACE, Id, kind};
use comun::driver::Place as Seat;
use comun::nt::Status;
use comun::usb::{hid as hid_code, raw};
use core::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Someone has asked for something: the thread of the USB does not have to wait for its next turn.
static HAS_WORK: AtomicBool = AtomicBool::new(false);

pub fn work_key() -> usize {
    HAS_WORK.as_ptr() as usize
}

pub fn has_work() -> bool {
    HAS_WORK.load(SeqCst)
}

pub fn take_work() {
    HAS_WORK.store(false, SeqCst);
}

/// There is something for the thread of the USB.
pub fn call() {
    HAS_WORK.store(true, SeqCst);
    scheduler::wake(work_key());
}

/// The status that programs see.
pub fn status_of(error: Failure) -> Status {
    match error {
        // The device has refused it.
        Failure::Transfer(_) => Status::UNSUCCESSFUL,
        Failure::NoMemory => Status::INSUFFICIENT_RESOURCES,
        Failure::Silent => Status::IO_TIMEOUT,
        _ => Status::DEVICE_NOT_CONNECTED,
    }
}

enum Content {
    /// The descriptor of its reports, as it gave it and once read.
    Hid(Vec<u8>, Vec<hid::Device>),
    /// The configuration, and how fast it goes.
    Raw(Vec<u8>, u8),
}

/// Who has opened it.
struct File {
    collection: usize,
    access: [bool; 2],
    /// Those that have arrived and nobody has read. The oldest ones are lost.
    reports: VecDeque<Vec<u8>>,
    most: usize,
    readers: VecDeque<Pending>,
}

/// What the thread of the USB has to do. For the endpoints, by their address.
struct Job {
    pending: Pending,
    file: u64,
    /// The tick at which it is no longer waited for.
    limit: Option<u64>,
}

#[derive(Default)]
struct State {
    is_gone: bool,
    files: BTreeMap<u64, File>,
    last_file: u64,
    /// What arrived before anyone opened it is of no use.
    is_stale: bool,
    orders: VecDeque<Job>,
    lines: BTreeMap<u8, VecDeque<Job>>,
}

struct Shared {
    /// Tells whoever attends it that there is something to do.
    wake: fn(),
    device: Device,
    interface: u8,
    content: Content,
    state: Mutex<State>,
}

impl Shared {
    fn collections(&self) -> &[hid::Device] {
        match &self.content {
            Content::Hid(_, all) => all,
            Content::Raw(..) => &[],
        }
    }

    /// Gives a report to those that have the collection that it is of open.
    fn deliver(&self, data: &[u8]) {
        let collections = self.collections();
        let is_numbered = collections.iter().any(hid::Device::is_numbered);
        let number = match data.first() {
            None => return,
            Some(&number) if is_numbered => number,
            _ => 0,
        };
        let mut state = self.state.lock();
        for file in state.files.values_mut() {
            let own = collections.get(file.collection);
            let own = own.filter(|one| one.length_of(Kind::Input, number).is_some());
            let Some(own) = own.filter(|_| file.access[0]) else {
                continue;
            };
            // All of them start with their number, and are as long as the longest one.
            let mut report = Vec::new();
            if !is_numbered {
                report.push(0);
            }
            report.extend(data);
            report.resize(own.length(Kind::Input), 0);
            let waiting = file.readers.iter().position(Pending::take);
            if let Some(mut reader) = waiting.and_then(|at| file.readers.remove(at)) {
                reader.output()[..report.len()].copy_from_slice(&report);
                reader.finish(Ok(report.len()));
                continue;
            }
            file.reports.push_back(report);
            while file.reports.len() > file.most {
                file.reports.pop_front();
            }
        }
    }

    /// Only what that report takes up: programs may bring more.
    fn cut(&self, kind: Kind, data: &[u8]) -> Vec<u8> {
        let mut all = self.collections().iter();
        let size = all.find_map(|one| one.length_of(kind, data[0]));
        data[..size.unwrap_or(1).min(data.len())].to_vec()
    }

    /// It is no longer there.
    fn stop(&self) {
        let mut state = self.state.lock();
        state.is_gone = true;
        let state = &mut *state;
        let queues = state.lines.values_mut().chain([&mut state.orders]);
        let jobs = queues.flat_map(core::mem::take).map(|job| job.pending);
        let readers = state.files.values_mut();
        let readers = readers.flat_map(|file| core::mem::take(&mut file.readers));
        for pending in jobs.chain(readers) {
            // If it was being cancelled, whoever did it does not find it, and it ends here.
            _ = pending.take();
            pending.finish(Err(Status::DEVICE_NOT_CONNECTED));
        }
    }
}

/// Those without a number do not have it either when they go to the device.
fn without_number(data: &[u8]) -> Vec<u8> {
    match data.first() {
        Some(0) => data[1..].to_vec(),
        _ => data.to_vec(),
    }
}

/// What the programs see of an HID device: each of its collections.
fn hid_parts(all: &[hid::Device], part: impl Fn(u32) -> Device) -> Vec<Device> {
    let one = |(at, one): (usize, &hid::Device)| {
        let mut new = part(kind::HID);
        if let Some(first) = one.collections.first() {
            new.functions = u32::from(first.page) << 16 | u32::from(first.usage);
        }
        if all.len() > 1 {
            new.behind = at as u32 + 1;
        }
        new
    };
    all.iter().enumerate().map(one).collect()
}

/// Where programs open each part.
fn doors(shared: &Arc<Shared>, parts: &[Device], guid: &str) -> Vec<Door> {
    let is_raw = matches!(shared.content, Content::Raw(..));
    let door = |(collection, one): (usize, &Device)| {
        let name = format!("{}", Id(one)).replace('\\', "#");
        let way = Way {
            shared: shared.clone(),
            collection,
        };
        // If there is no memory for it, there is nothing to open.
        Door::new(&format!("{name}#{guid}"), is_raw, Arc::new(way)).ok()
    };
    parts.iter().enumerate().filter_map(door).collect()
}

/// What a program wants of a report of an HID device. What is written starts with its number.
pub enum Order {
    Set(Kind, Vec<u8>),
    /// Its number and, at most, how long it is.
    Get(Kind, u8, usize),
}

/// An HID device that is not a USB one. Whoever attends it gives here what it says.
pub struct Given {
    shared: Arc<Shared>,
    _doors: Vec<Door>,
    /// For the inventory.
    pub parts: Vec<Device>,
}

impl Given {
    pub fn new(
        device: &Device,
        descriptor: Vec<u8>,
        collections: Vec<hid::Device>,
        wake: fn(),
    ) -> Self {
        let parts = hid_parts(&collections, |kind| Device {
            kind,
            state: device::state::WORKS,
            line: 0,
            ..*device
        });
        let shared = Arc::new(Shared {
            wake,
            device: *device,
            interface: 0,
            content: Content::Hid(descriptor, collections),
            state: Mutex::new(State::default()),
        });
        Self {
            _doors: doors(&shared, &parts, HID_INTERFACE),
            shared,
            parts,
        }
    }

    /// Whether some program has it open.
    pub fn is_open(&self) -> bool {
        !self.shared.state.lock().files.is_empty()
    }

    /// Whether what it has said up to now is from before anyone was listening.
    pub fn take_stale(&self) -> bool {
        core::mem::take(&mut self.shared.state.lock().is_stale)
    }

    pub fn deliver(&self, data: &[u8]) {
        self.shared.deliver(data);
    }

    /// Does what has been asked for. What is read starts with its number.
    pub fn serve(&self, mut act: impl FnMut(Order) -> core::result::Result<Vec<u8>, Status>) {
        loop {
            let next = next_of(&mut self.shared.state.lock().orders);
            let Some(Job { mut pending, .. }) = next else {
                return;
            };
            let set = |kind, data: &[u8]| Order::Set(kind, self.shared.cut(kind, data));
            let order = match pending.what() {
                What::Write => set(Kind::Output, pending.data()),
                What::Control(hid_code::SET_OUTPUT) => set(Kind::Output, pending.input()),
                What::Control(hid_code::SET_FEATURE) => set(Kind::Feature, pending.input()),
                What::Control(code @ (hid_code::FEATURE | hid_code::INPUT)) => {
                    let kind = match code {
                        hid_code::INPUT => Kind::Input,
                        _ => Kind::Feature,
                    };
                    let size = pending.room().min(PAGE_SIZE as usize);
                    Order::Get(kind, pending.input()[0], size)
                }
                // They have no texts.
                _ => {
                    pending.finish(Err(Status::INVALID_PARAMETER));
                    continue;
                }
            };
            let is_written = pending.what() == What::Write;
            let result = act(order).map(|data| match is_written {
                true => pending.input().len(),
                false => {
                    let output = pending.output();
                    let size = data.len().min(output.len());
                    output[..size].copy_from_slice(&data[..size]);
                    size
                }
            });
            pending.finish(result);
        }
    }
}

impl Drop for Given {
    fn drop(&mut self) {
        self.shared.stop();
    }
}

/// One of its collections, or all of it.
struct Way {
    shared: Arc<Shared>,
    collection: usize,
}

/// The kinds of reports, as they are asked for.
fn report_type(kind: Kind) -> u8 {
    kind as u8 + 1
}

impl Way {
    fn collection(&self) -> Option<&hid::Device> {
        match &self.shared.content {
            Content::Hid(_, all) => all.get(self.collection),
            Content::Raw(..) => None,
        }
    }

    /// Whether only the system can use it: whoever read it would see all that is written.
    fn is_reserved(&self) -> bool {
        const DESKTOP: u16 = 1;
        const MOUSE: u16 = 2;
        const KEYBOARD: u16 = 6;
        const KEYPAD: u16 = 7;
        let first = self.collection().and_then(|one| one.collections.first());
        first.is_some_and(|one| {
            one.page == DESKTOP && [MOUSE, KEYBOARD, KEYPAD].contains(&one.usage)
        })
    }

    /// Leaves it for the thread of the USB.
    fn queue(&self, file: u64, pending: Pending, line: Option<u8>, wait_ms: u32) {
        let limit = (wait_ms != 0).then(|| scheduler::deadline(wait_ms.into()));
        let id = pending.id();
        let mut state = self.shared.state.lock();
        if state.is_gone {
            drop(state);
            return pending.finish(Err(Status::DEVICE_NOT_CONNECTED));
        }
        let queue = match line {
            Some(line) => state.lines.entry(line).or_default(),
            None => &mut state.orders,
        };
        queue.push_back(Job {
            pending,
            file,
            limit,
        });
        let is_held = queue.back().is_some_and(|job| job.pending.hold());
        let cancelled = if is_held { None } else { queue.pop_back() };
        drop(state);
        debug_assert!(cancelled.as_ref().is_none_or(|job| job.pending.id() == id));
        // Dropping it ends it.
        drop(cancelled);
        (self.shared.wake)();
    }

    fn read(&self, number: u64, mut pending: Pending) {
        let Some(size) = self.collection().map(|one| one.length(Kind::Input)) else {
            return pending.finish(Err(Status::INVALID_DEVICE_REQUEST));
        };
        if size == 0 {
            return pending.finish(Err(Status::INVALID_DEVICE_REQUEST));
        }
        if pending.room() < size {
            return pending.finish(Err(Status::INVALID_BUFFER_SIZE));
        }
        let mut state = self.shared.state.lock();
        let is_gone = state.is_gone;
        let result = match state.files.get_mut(&number) {
            _ if is_gone => Err(Status::DEVICE_NOT_CONNECTED),
            None => Err(Status::INVALID_HANDLE),
            Some(file) if !file.access[0] => Err(Status::ACCESS_DENIED),
            Some(file) => match file.reports.pop_front() {
                Some(report) => {
                    pending.output()[..report.len()].copy_from_slice(&report);
                    Ok(report.len())
                }
                None => {
                    file.readers.push_back(pending);
                    let is_held = file.readers.back().is_some_and(Pending::hold);
                    let cancelled = if is_held {
                        None
                    } else {
                        file.readers.pop_back()
                    };
                    drop(state);
                    drop(cancelled);
                    return;
                }
            },
        };
        drop(state);
        pending.finish(result);
    }

    /// The report that a program gives, if it is one of those that there are.
    fn check(&self, kind: Kind, data: &[u8]) -> core::result::Result<(), Status> {
        let own = self.collection().ok_or(Status::INVALID_DEVICE_REQUEST)?;
        let &number = data.first().ok_or(Status::INVALID_BUFFER_SIZE)?;
        let size = own.length_of(kind, number);
        let size = size.ok_or(Status::INVALID_PARAMETER)?;
        match data.len() >= size {
            true => Ok(()),
            false => Err(Status::INVALID_BUFFER_SIZE),
        }
    }

    fn control_hid(&self, number: u64, code: u32, pending: Pending) {
        let device = &self.shared.device;
        let Content::Hid(descriptor, _) = &self.shared.content else {
            return;
        };
        let long = |value: usize| (value as u32).to_le_bytes();
        let text = |units: &[u16]| -> Vec<u8> {
            let end = units.iter().position(|&unit| unit == 0);
            let units = &units[..end.map_or(units.len(), |end| end + 1)];
            units.iter().flat_map(|unit| unit.to_le_bytes()).collect()
        };
        let needs = |kind: Kind, data: &[u8]| match self.check(kind, data) {
            _ if self.is_reserved() && kind != Kind::Feature => Err(Status::ACCESS_DENIED),
            result => result,
        };
        match code {
            hid_code::INFORMATION => {
                let mut data = [0; 12];
                let size = descriptor.len() + hid_code::MARK.len() + 8;
                data[..4].copy_from_slice(&long(size));
                data[6..8].copy_from_slice(&device.vendor.to_le_bytes());
                data[8..10].copy_from_slice(&device.product.to_le_bytes());
                data[10..].copy_from_slice(&(device.revision as u16).to_le_bytes());
                pending.answer(&data);
            }
            hid_code::DESCRIPTOR => {
                let mut data = hid_code::MARK.to_vec();
                data.extend(long(self.collection));
                data.extend(long(descriptor.len()));
                data.extend(descriptor);
                pending.answer(&data);
            }
            hid_code::FLUSH => {
                if let Some(file) = self.shared.state.lock().files.get_mut(&number) {
                    file.reports.clear();
                }
                pending.finish(Ok(0));
            }
            hid_code::INPUT_BUFFERS => {
                let state = self.shared.state.lock();
                let most = state.files.get(&number).map_or(0, |file| file.most);
                drop(state);
                pending.answer(&long(most));
            }
            hid_code::SET_INPUT_BUFFERS => {
                let wanted = pending.input().first_chunk().copied();
                let wanted = wanted.map(|bytes| u32::from_le_bytes(bytes) as usize);
                let mut state = self.shared.state.lock();
                let result = match (wanted, state.files.get_mut(&number)) {
                    (Some(most @ 2..=512), Some(file)) => {
                        file.most = most;
                        Ok(0)
                    }
                    _ => Err(Status::INVALID_PARAMETER),
                };
                drop(state);
                pending.finish(result);
            }
            hid_code::MAKER | hid_code::PRODUCT | hid_code::SERIAL => {
                let units = match code {
                    hid_code::MAKER => &device.maker[..],
                    hid_code::PRODUCT => &device.name[..],
                    _ => &device.serial[..],
                };
                match units[0] {
                    // It has not said it.
                    0 => pending.finish(Err(Status::INVALID_PARAMETER)),
                    _ => pending.answer(&text(units)),
                }
            }
            hid_code::TEXT => self.queue(number, pending, None, 0),
            hid_code::FEATURE | hid_code::INPUT | hid_code::SET_FEATURE | hid_code::SET_OUTPUT => {
                let kind = match code {
                    hid_code::INPUT => Kind::Input,
                    hid_code::SET_OUTPUT => Kind::Output,
                    _ => Kind::Feature,
                };
                match needs(kind, pending.input()) {
                    Ok(()) => self.queue(number, pending, None, 0),
                    Err(error) => pending.finish(Err(error)),
                }
            }
            _ => pending.finish(Err(Status::INVALID_DEVICE_REQUEST)),
        }
    }

    fn control_raw(&self, number: u64, code: u32, pending: Pending) {
        let Content::Raw(configuration, speed) = &self.shared.content else {
            return;
        };
        let input = pending.input();
        let first = input.first().copied();
        let wait = input
            .get(8..raw::HEAD)
            .and_then(|bytes| bytes.first_chunk());
        let wait = wait.map(|&bytes| u32::from_le_bytes(bytes));
        let state = self.shared.state.lock();
        let has_line = first.is_some_and(|line| state.lines.contains_key(&line));
        drop(state);
        match (code, first, wait) {
            (raw::ABOUT, ..) => {
                let mut data = alloc::vec![*speed, self.shared.interface];
                data.extend(configuration);
                pending.answer(&data);
            }
            (raw::CONTROL_IN | raw::CONTROL_OUT, Some(kind), Some(wait)) => {
                match (kind & 0x80 != 0) == (code == raw::CONTROL_IN) {
                    true => self.queue(number, pending, None, wait),
                    false => pending.finish(Err(Status::INVALID_PARAMETER)),
                }
            }
            (raw::READ | raw::WRITE, Some(line), Some(wait)) if has_line => {
                match (line & 0x80 != 0) == (code == raw::READ) {
                    true => self.queue(number, pending, Some(line), wait),
                    false => pending.finish(Err(Status::INVALID_PARAMETER)),
                }
            }
            (raw::ABORT, Some(line), _) if has_line => {
                self.abandon(|at, _| at == Some(line));
                pending.finish(Ok(0));
            }
            (raw::RESET | raw::FLUSH, Some(_), _) if has_line => {
                self.queue(number, pending, None, 0);
            }
            _ => pending.finish(Err(Status::INVALID_PARAMETER)),
        }
    }

    /// Cancels those that are chosen, by their endpoint and by their file.
    fn abandon(&self, choose: impl Fn(Option<u8>, u64) -> bool) {
        let mut gone = Vec::new();
        let mut state = self.shared.state.lock();
        let state = &mut *state;
        let lines = state.lines.iter_mut().map(|(&at, queue)| (Some(at), queue));
        for (line, queue) in lines.chain([(None, &mut state.orders)]) {
            let mut at = 0;
            while at < queue.len() {
                match choose(line, queue[at].file) && queue[at].pending.take() {
                    true => gone.extend(queue.remove(at)),
                    false => at += 1,
                }
            }
        }
        // They are dropped after letting go of the lock: here they are all told to end.
        drop(gone);
    }
}

impl Target for Way {
    fn open(&self, access: [bool; 2]) -> core::result::Result<u64, Status> {
        const REPORTS: usize = 32;
        if access.contains(&true) && self.is_reserved() {
            return Err(Status::ACCESS_DENIED);
        }
        let mut state = self.shared.state.lock();
        if state.is_gone {
            return Err(Status::DEVICE_NOT_CONNECTED);
        }
        state.is_stale |= state.files.is_empty();
        state.last_file += 1;
        let number = state.last_file;
        let file = File {
            collection: self.collection,
            access,
            reports: VecDeque::new(),
            most: REPORTS,
            readers: VecDeque::new(),
        };
        state.files.insert(number, file);
        drop(state);
        (self.shared.wake)();
        Ok(number)
    }

    fn close(&self, file: u64) {
        self.abandon(|_, own| own == file);
        let gone = self.shared.state.lock().files.remove(&file);
        for pending in gone.into_iter().flat_map(|file| file.readers) {
            // The others already have who ends them, and no longer find them: it is done here too.
            _ = pending.take();
            drop(pending);
        }
    }

    fn ask(&self, file: u64, mut pending: Pending) {
        match (&self.shared.content, pending.what()) {
            (Content::Hid(..), What::Read) => self.read(file, pending),
            (Content::Hid(..), What::Write) => {
                let state = self.shared.state.lock();
                let can_write = state.files.get(&file).is_some_and(|file| file.access[1]);
                drop(state);
                let result = match can_write {
                    true => self.check(Kind::Output, pending.data()),
                    false => Err(Status::ACCESS_DENIED),
                };
                match result {
                    Ok(()) => self.queue(file, pending, None, 0),
                    Err(error) => pending.finish(Err(error)),
                }
            }
            (Content::Hid(..), What::Control(code)) => self.control_hid(file, code, pending),
            (Content::Raw(..), What::Control(code)) => self.control_raw(file, code, pending),
            (Content::Raw(..), _) => pending.finish(Err(Status::INVALID_DEVICE_REQUEST)),
        }
    }

    fn give_up(&self, id: usize) -> Option<Pending> {
        let mut state = self.shared.state.lock();
        let state = &mut *state;
        for file in state.files.values_mut() {
            if let Some(at) = file.readers.iter().position(|one| one.id() == id) {
                return file.readers.remove(at);
            }
        }
        for queue in state.lines.values_mut().chain([&mut state.orders]) {
            if let Some(at) = queue.iter().position(|one| one.pending.id() == id) {
                return queue.remove(at).map(|job| job.pending);
            }
        }
        None
    }
}

/// Memory in a row for the transfers of an endpoint, without crossing a multiple of 64 KB.
pub struct Block {
    start: u64,
    used: u64,
}

impl Block {
    pub const SIZE: usize = 0x8000;
    const PAGES: usize = 2 * Self::SIZE / PAGE_SIZE as usize;

    pub fn new() -> core::result::Result<Self, OutOfMemory> {
        let start = frames::allocate_together(Self::PAGES)?;
        Ok(Self {
            start,
            used: start.next_multiple_of(Self::SIZE as u64),
        })
    }

    /// Where it is for the controller.
    pub fn place(&self) -> u64 {
        self.used
    }

    pub fn data(&mut self) -> &mut [u8] {
        // SAFETY: it is within what is its own, and the controller does not have it now.
        unsafe { core::slice::from_raw_parts_mut(phys_to_virt(self.used), Self::SIZE) }
    }
}

impl Drop for Block {
    fn drop(&mut self) {
        // SAFETY: it was allocated in `new`, and whoever drops it has made the controller let go.
        unsafe { frames::free_together(self.start, Self::PAGES) };
    }
}

/// An endpoint of those of WinUSB.
struct Line {
    address: u8,
    packet: usize,
    pipe: Pipe,
    memory: Option<Block>,
    /// What the controller has now.
    moving: Option<usize>,
    /// Whose it is, and how much of it is already done. Whoever asked for it may have given up.
    current: Option<(usize, usize)>,
    /// What has arrived and nobody asked for, or did not fit.
    left: VecDeque<u8>,
}

pub struct Offered {
    slot: u8,
    shared: Arc<Shared>,
    /// Input and output, if it is an HID one.
    reports: Option<(Pipe, Option<Pipe>)>,
    is_listening: bool,
    lines: Vec<Line>,
    doors: Vec<Door>,
    /// For the inventory.
    pub parts: Vec<Device>,
    /// If it is because of what somebody has installed, where.
    pub seat: Option<Seat>,
}

/// What is known of it before it is given its endpoints.
pub enum About {
    Hid(Vec<u8>, Vec<hid::Device>),
    /// The GUID that it is found by, the configuration and how fast it goes.
    Raw(String, Vec<u8>, u8),
}

impl Offered {
    /// `is_part`: the device has more interfaces.
    pub fn new(
        slot: u8,
        device: &Device,
        (interface, is_part): (u8, bool),
        about: About,
        pipes: Vec<Pipe>,
    ) -> Self {
        let part = |kind: u32| Device {
            kind,
            state: device::state::WORKS,
            line: interface.into(),
            reserved: is_part.into(),
            functions: 0,
            behind: 0,
            ..*device
        };
        let mut parts = Vec::new();
        let (mut reports, mut lines) = (None, Vec::new());
        let mut pipes = pipes.into_iter();
        let mut guid = String::from(HID_INTERFACE);
        let mut state = State::default();
        let content = match about {
            About::Hid(descriptor, all) => {
                parts = hid_parts(&all, part);
                reports = pipes.next().map(|input| (input, pipes.next()));
                Content::Hid(descriptor, all)
            }
            About::Raw(own, configuration, speed) => {
                let mut new = part(kind::WINUSB);
                device::put_text(&mut new.name, &own);
                parts.push(new);
                guid = own;
                lines = pipes
                    .map(|pipe| Line {
                        address: pipe.address(),
                        packet: pipe.packet(),
                        pipe,
                        memory: None,
                        moving: None,
                        current: None,
                        left: VecDeque::new(),
                    })
                    .collect();
                for line in &lines {
                    state.lines.insert(line.address, VecDeque::new());
                }
                Content::Raw(configuration, speed)
            }
        };
        let shared = Arc::new(Shared {
            wake: call,
            device: *device,
            interface,
            content,
            state: Mutex::new(state),
        });
        Self {
            slot,
            doors: doors(&shared, &parts, &guid),
            shared,
            reports,
            is_listening: false,
            lines,
            parts,
            seat: None,
        }
    }

    pub fn is_given_whole(&self) -> bool {
        matches!(self.seat, Some(Seat::Usb(_, _, None)))
    }

    /// It is no longer for the programs, and the device is still there.
    pub fn leave(&mut self, controller: &mut Controller, speed: Speed) {
        self.stop();
        let used: Vec<u8> = self.lines.iter().map(|line| line.address).collect();
        if !used.is_empty() {
            _ = controller.reconfigure(self.slot, speed, &used, &[], None);
        }
        self.lines.clear();
        if self.is_given_whole() && controller.is_configured(self.slot) {
            _ = controller.set_configuration(self.slot, 0);
        }
    }

    /// Whether some program has it open.
    pub fn is_open(&self) -> bool {
        !self.shared.state.lock().files.is_empty()
    }

    /// It is no longer there.
    pub fn stop(&mut self) {
        self.doors.clear();
        self.shared.stop();
    }

    /// Does what has been asked for. Returns whether it has to be looked at often.
    pub fn serve(&mut self, controller: &mut Controller) -> Result<bool> {
        let shared = self.shared.clone();
        let is_open = !shared.state.lock().files.is_empty();
        if is_open {
            self.receive(controller)?;
        }
        loop {
            let (next, is_stale) = {
                let mut state = shared.state.lock();
                (next_of(&mut state.orders), state.is_stale)
            };
            let Some(mut job) = next else {
                break;
            };
            // If it has just been opened, what it answers to this must not be taken for something old,
            // and someone has to be listening.
            if is_stale {
                self.receive(controller)?;
            }
            let result = self.obey(controller, &mut job.pending);
            job.pending.finish(result.map_err(status_of));
            // It may have been unplugged meanwhile.
            if let Err(error @ (Failure::Gone | Failure::Silent)) = result {
                return Err(error);
            }
        }
        let mut is_busy = is_open;
        for line in &mut self.lines {
            line.serve(controller, &shared)?;
            is_busy |= line.moving.is_some();
        }
        Ok(is_busy)
    }

    /// Hands out the reports that have arrived.
    fn receive(&mut self, controller: &mut Controller) -> Result {
        let Some((input, _)) = &mut self.reports else {
            return Ok(());
        };
        if !core::mem::replace(&mut self.is_listening, true) {
            input.listen(controller);
        }
        let mut is_stale = core::mem::take(&mut self.shared.state.lock().is_stale);
        while let Some(data) = input.receive(controller)? {
            if is_stale || data.is_empty() {
                continue;
            }
            self.shared.deliver(&data);
            is_stale = false;
        }
        Ok(())
    }

    /// One of those that go through the control endpoint, or a report.
    fn obey(&mut self, controller: &mut Controller, pending: &mut Pending) -> Result<usize> {
        const FROM_INTERFACE: u8 = 0xA1;
        const TO_INTERFACE: u8 = 0x21;
        const GET_REPORT: u8 = 1;
        const SET_REPORT: u8 = 9;
        let (slot, interface) = (self.slot, self.shared.interface);
        let request = |[a, b]: [u8; 2], number: u8, kind: Kind, size: usize| {
            let [low, high] = (size as u16).to_le_bytes();
            [a, b, number, report_type(kind), interface, 0, low, high]
        };
        let set = |controller: &mut Controller, kind: Kind, whole: &[u8]| {
            let mut data = without_number(whole);
            let own = [TO_INTERFACE, SET_REPORT];
            let request = request(own, whole[0], kind, data.len());
            controller.control(slot, request, &mut data)
        };
        let code = match pending.what() {
            What::Write => {
                let whole = self.shared.cut(Kind::Output, pending.data());
                if let Some((_, Some(output))) = &mut self.reports {
                    const TURNS: usize = 100;
                    let data = without_number(&whole);
                    for _ in 0..TURNS {
                        if output.send(controller, &data)? {
                            return Ok(pending.input().len());
                        }
                        scheduler::sleep_ms(10);
                        controller.poll();
                    }
                    return Err(Failure::Transfer(0));
                }
                set(controller, Kind::Output, &whole)?;
                return Ok(pending.input().len());
            }
            What::Control(code) => code,
            What::Read => return Err(Failure::Nonsense),
        };
        match code {
            hid_code::SET_FEATURE | hid_code::SET_OUTPUT => {
                let kind = match code {
                    hid_code::SET_OUTPUT => Kind::Output,
                    _ => Kind::Feature,
                };
                let whole = self.shared.cut(kind, pending.input());
                set(controller, kind, &whole)?;
                Ok(0)
            }
            hid_code::FEATURE | hid_code::INPUT => {
                let kind = match code {
                    hid_code::INPUT => Kind::Input,
                    _ => Kind::Feature,
                };
                let number = pending.input()[0];
                let size = pending.room().min(PAGE_SIZE as usize);
                let skipped = usize::from(number == 0);
                let mut data = alloc::vec![0; size.saturating_sub(skipped)];
                let own = [FROM_INTERFACE, GET_REPORT];
                let request = request(own, number, kind, data.len());
                let count = controller.control(slot, request, &mut data)?;
                let output = pending.output();
                output[..skipped].fill(0);
                output[skipped..skipped + count].copy_from_slice(&data[..count]);
                Ok(count + skipped)
            }
            hid_code::TEXT => {
                let index = pending.input().first().copied().unwrap_or(0);
                let mut data = [0; 255];
                let request = [0x80, 6, index, 3, 9, 4, data.len() as u8, 0];
                let count = controller.control(slot, request, &mut data)?;
                let count = count.min(data[0].into());
                let text = data.get(2..count).unwrap_or_default();
                let output = pending.output();
                let size = text.len().min(output.len());
                output[..size].copy_from_slice(&text[..size]);
                let end = (size + 2).min(output.len());
                output[size..end].fill(0);
                Ok(end)
            }
            raw::CONTROL_IN | raw::CONTROL_OUT => {
                let mut request = [0; 8];
                request.copy_from_slice(&pending.input()[..8]);
                // The configuration and the address are not for programs to change.
                if request[0] & 0x7F == 0 && [5, 9].contains(&request[1]) {
                    return Err(Failure::Transfer(0));
                }
                let size = pending.room().min(PAGE_SIZE as usize);
                [request[6], request[7]] = (size as u16).to_le_bytes();
                controller.control(slot, request, pending.output())
            }
            raw::RESET | raw::FLUSH => {
                let address = pending.input()[0];
                if let Some(line) = self.lines.iter_mut().find(|one| one.address == address) {
                    line.left.clear();
                    if code == raw::RESET {
                        line.pipe.clear_halt(controller)?;
                    }
                }
                Ok(0)
            }
            _ => Err(Failure::Nonsense),
        }
    }
}

/// The first one that nobody is cancelling.
fn next_of(queue: &mut VecDeque<Job>) -> Option<Job> {
    let at = queue.iter().position(|job| job.pending.take())?;
    queue.remove(at)
}

impl Line {
    fn is_in(&self) -> bool {
        self.address & 0x80 != 0
    }

    fn serve(&mut self, controller: &mut Controller, shared: &Shared) -> Result {
        loop {
            if let Some(size) = self.moving {
                let ended = self.pipe.transferred(controller)?;
                let is_refused = self.pipe.take_refusal();
                let mut state = shared.state.lock();
                let queue = state.lines.entry(self.address).or_default();
                if ended.is_none() && !is_refused {
                    expire(queue);
                    return Ok(());
                }
                self.moving = None;
                let moved = size - ended.unwrap_or(size).min(size);
                self.moved(queue, size, moved, is_refused);
            }
            let mut state = shared.state.lock();
            let queue = state.lines.entry(self.address).or_default();
            expire(queue);
            self.start(controller, queue)?;
            drop(state);
            if self.moving.is_none() {
                return Ok(());
            }
            // Whatever is already there is not left for the next turn.
            controller.poll();
        }
    }

    /// The first one of the queue, if it is the one that it was moving for.
    fn own<'a>(&self, queue: &'a mut VecDeque<Job>) -> Option<&'a mut Job> {
        let (id, _) = self.current?;
        queue.front_mut().filter(|job| job.pending.id() == id)
    }

    /// The controller has finished with a piece.
    fn moved(&mut self, queue: &mut VecDeque<Job>, size: usize, moved: usize, is_refused: bool) {
        let is_in = self.is_in();
        let done = self.current.map_or(0, |(_, done)| done);
        let Some(job) = self.own(queue) else {
            self.current = None;
            if is_in && let Some(memory) = &mut self.memory {
                self.left.extend(&memory.data()[..moved]);
            }
            return;
        };
        if is_refused {
            self.current = None;
            finish_first(queue, Err(Status::UNSUCCESSFUL));
            return;
        }
        let whole = job.pending.room();
        let mut fits = moved;
        if is_in && let Some(memory) = &mut self.memory {
            let data = &memory.data()[..moved];
            fits = moved.min(whole - done);
            job.pending.output()[done..done + fits].copy_from_slice(&data[..fits]);
            self.left.extend(&data[fits..]);
        }
        let done = done + fits;
        let is_short = is_in && moved < size;
        match done >= whole || is_short {
            true => {
                self.current = None;
                finish_first(queue, Ok(done));
            }
            false => self.current = self.current.map(|(id, _)| (id, done)),
        }
    }

    /// Gives the controller the next piece.
    fn start(&mut self, controller: &Controller, queue: &mut VecDeque<Job>) -> Result {
        let is_in = self.is_in();
        // What had already arrived goes first.
        while is_in && !self.left.is_empty() {
            let is_free = queue.front().is_some_and(|job| job.pending.take());
            let Some(mut job) = queue.pop_front_if(|_| is_free) else {
                break;
            };
            let size = self.left.len().min(job.pending.room());
            let output = job.pending.output().iter_mut();
            output
                .zip(self.left.drain(..size))
                .for_each(|(to, byte)| *to = byte);
            self.current = None;
            job.pending.finish(Ok(size));
        }
        let Some(job) = queue.front_mut() else {
            self.current = None;
            return Ok(());
        };
        let id = job.pending.id();
        let done = match self.current {
            Some((own, done)) if own == id => done,
            _ => 0,
        };
        self.current = Some((id, done));
        let left = job.pending.room() - done;
        let mut size = left.min(Block::SIZE);
        if self.memory.is_none() {
            self.memory = Some(Block::new()?);
        }
        let Some(memory) = &mut self.memory else {
            return Ok(());
        };
        if is_in {
            // The device sends whole packets.
            size = size
                .next_multiple_of(self.packet)
                .clamp(self.packet, Block::SIZE);
        } else {
            memory.data()[..size].copy_from_slice(&job.pending.output()[done..done + size]);
        }
        self.pipe.transfer(controller, memory.used, size);
        self.moving = Some(size);
        Ok(())
    }
}

fn finish_first(queue: &mut VecDeque<Job>, result: core::result::Result<usize, Status>) {
    // If it is being cancelled, whoever does it ends it.
    if queue.front().is_some_and(|job| job.pending.take())
        && let Some(job) = queue.pop_front()
    {
        job.pending.finish(result);
    }
}

/// Ends those that have been waiting for too long.
fn expire(queue: &mut VecDeque<Job>) {
    let now = scheduler::ticks();
    let is_late = |job: &Job| job.limit.is_some_and(|limit| now >= limit);
    while let Some(at) = queue
        .iter()
        .position(|job| is_late(job) && job.pending.take())
    {
        if let Some(job) = queue.remove(at) {
            job.pending.finish(Err(Status::IO_TIMEOUT));
        }
    }
}
