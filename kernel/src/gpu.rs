//! The graphics card of a virtual machine (virtio-gpu, Virtual I/O Device specification 1.2, chapter 5.7),
//! for programs to draw with the one of the computer underneath.
//!
//! The kernel does not know what is drawn: the Vulkan driver, which is in a DLL, writes the orders in the
//! protocol of Venus, and here they are only taken to the card. Each program has a context of its own,
//! which cannot reach the memory of the others.
//!
//! The screen does not go through here: it is still that of the bootloader.

use crate::device::Bell;
use crate::memory::paging::{NO_CACHE, WRITE_COMBINING};
use crate::memory::user::Shown;
use crate::memory::{OutOfMemory, PAGE_SIZE, frames, phys_to_virt};
use crate::process::UserThread;
use crate::scheduler;
use crate::sync::Mutex;
use crate::virtio::{Queue, Virtio};
use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{GpuFence, GpuInformation, Status, gpu};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};

type Result<T = ()> = core::result::Result<T, Status>;

const MODELS: [u16; 1] = [0x1050];
const CONTROL_QUEUE: u16 = 0;

// What is needed of it.
const DRAWS: u64 = 1 << 0;
const HAS_BLOBS: u64 = 1 << 3;
const CHOOSES_PROTOCOL: u64 = 1 << 4;
const NEEDED: u64 = DRAWS | HAS_BLOBS | CHOOSES_PROTOCOL;

/// Of its registers: how many protocols it has.
const PROTOCOL_COUNT: u64 = 12;
const VENUS: u32 = 4;
/// The region of its memory where what is shown of its own goes.
const VISIBLE: u8 = 1;

mod order {
    pub const REMOVE_RESOURCE: u32 = 0x102;
    pub const PROTOCOL_INFORMATION: u32 = 0x108;
    pub const PROTOCOL: u32 = 0x109;
    pub const CREATE_BLOB: u32 = 0x10C;
    pub const CREATE_CONTEXT: u32 = 0x200;
    pub const DESTROY_CONTEXT: u32 = 0x201;
    pub const ATTACH: u32 = 0x202;
    pub const SUBMIT: u32 = 0x207;
    pub const MAP_BLOB: u32 = 0x208;
    pub const UNMAP_BLOB: u32 = 0x209;

    /// The first of the answers that are errors.
    pub const ERRORS: u32 = 0x1200;

    pub const WITH_FENCE: u32 = 1;
    pub const WITH_RING: u32 = 2;
}

/// The header of the orders and of the answers.
const HEADER: usize = 24;
/// More than it needs for any order that is not drawing.
const PATIENCE_MS: u64 = 5000;

static CARD: AtomicPtr<Card> = AtomicPtr::new(core::ptr::null_mut());

fn card() -> Option<&'static Card> {
    // SAFETY: `init` only sets it once, and it is never freed.
    unsafe { CARD.load(Ordering::Acquire).as_ref() }
}

struct Card {
    bell: Bell,
    /// Where the memory that programs see goes, and how much fits.
    visible: (u64, u64),
    /// What Venus says of itself, which the driver of the programs reads.
    protocol: Vec<u8>,
    state: Mutex<State>,
    next_context: AtomicU32,
    next_resource: AtomicU32,
}

struct State {
    queue: Queue,
    /// What the card has not finished with, by the number of the request.
    pending: BTreeMap<u16, Pending>,
    /// The parts of the visible memory in use: where they start and their size.
    places: BTreeMap<u64, u64>,
}

struct Pending {
    memory: Buffer,
    answer_at: usize,
    answer: Arc<Answer>,
}

/// Memory in a row of a request, which is given back when the card has finished with it.
struct Buffer {
    address: u64,
    pages: usize,
}

impl Buffer {
    fn new(size: usize) -> Result<Self> {
        let pages = size.div_ceil(PAGE_SIZE as usize);
        let address = frames::allocate_together(pages).map_err(|_| Status::NO_MEMORY)?;
        Ok(Self { address, pages })
    }

    fn bytes(&mut self) -> &mut [u8] {
        let size = self.pages * PAGE_SIZE as usize;
        // SAFETY: the frames belong to it, and are in the direct map.
        unsafe { core::slice::from_raw_parts_mut(phys_to_virt(self.address), size) }
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: they come from `allocate_together`, and the card does not have them any more.
        unsafe { frames::free_together(self.address, self.pages) };
    }
}

struct Answer {
    is_done: AtomicBool,
    data: Mutex<Vec<u8>>,
    /// If it is of something that is drawn: whose, in which ring and its number.
    fence: Option<(Arc<Progress>, usize, u64)>,
}

/// How far the card has got with what a context has sent it.
struct Progress {
    done: [AtomicU64; gpu::RINGS],
    /// It has rejected something: nothing else can be expected of it.
    is_lost: AtomicBool,
}

/// An order without what follows it: the kind, the context and the rest of the numbers.
fn write_order(kind: u32, context: u32, numbers: &[u32]) -> Vec<u8> {
    let header = [kind, 0, 0, 0, context, 0];
    let all = header.iter().chain(numbers);
    all.flat_map(|number| number.to_le_bytes()).collect()
}

fn halves(number: u64) -> [u32; 2] {
    [number as u32, (number >> 32) as u32]
}

fn number_at(data: &[u8], at: usize) -> u32 {
    let bytes = data.get(at..).and_then(|rest| rest.first_chunk());
    bytes.map_or(0, |&bytes| u32::from_le_bytes(bytes))
}

/// Looks for the card. Returns whether there is one that draws.
pub fn init() -> core::result::Result<bool, OutOfMemory> {
    let Some(mut device) = Virtio::find(&MODELS, NEEDED)? else {
        return Ok(false);
    };
    let Some(visible) = device.shared_region(VISIBLE) else {
        return Ok(false);
    };
    if device.features & NEEDED != NEEDED {
        return Ok(false);
    }
    let bell = match Bell::with_messages(device.device, || {})? {
        Some(bell) => {
            device.uses_messages = true;
            bell
        }
        None => {
            let cause = device.cause;
            Bell::new(device.device, move || {
                cause.is_some_and(|cause| cause.read::<u8>(0) & 1 != 0)
            })
        }
    };
    let Some(queue) = device.queue(CONTROL_QUEUE)? else {
        return Ok(false);
    };
    device.run();
    queue.set_notices(true);
    let mut card = Card {
        bell,
        visible,
        protocol: Vec::new(),
        state: Mutex::new(State {
            queue,
            pending: BTreeMap::new(),
            places: BTreeMap::new(),
        }),
        next_context: AtomicU32::new(1),
        next_resource: AtomicU32::new(1),
    };
    let count = device.own.read::<u32>(PROTOCOL_COUNT);
    match card.find_protocol(count) {
        Ok(Some(protocol)) => card.protocol = protocol,
        _ => return Ok(false),
    }
    CARD.store(
        alloc::boxed::Box::leak(alloc::boxed::Box::new(card)),
        Ordering::Release,
    );
    Ok(true)
}

impl Card {
    fn find_protocol(&self, count: u32) -> Result<Option<Vec<u8>>> {
        for index in 0..count {
            let information = self.ask(
                &[&write_order(order::PROTOCOL_INFORMATION, 0, &[index, 0])],
                40,
            )?;
            let [kind, version, size] = [24, 28, 32].map(|at| number_at(&information, at));
            if kind != VENUS || size as usize > PAGE_SIZE as usize {
                continue;
            }
            let wanted = write_order(order::PROTOCOL, 0, &[kind, version]);
            let mut answer = self.ask(&[&wanted], HEADER + size as usize)?;
            return Ok(Some(answer.split_off(HEADER)));
        }
        Ok(None)
    }

    /// Takes what the card has finished with.
    fn drain(&self) {
        let mut state = self.state.lock();
        while let Some((number, length)) = state.queue.take() {
            let Some(mut pending) = state.pending.remove(&number) else {
                continue;
            };
            let from = pending.answer_at;
            let bytes = pending.memory.bytes();
            let end = (from + length).min(bytes.len());
            let data = bytes[from..end].to_vec();
            let failed = number_at(&data, 0) >= order::ERRORS || data.len() < HEADER;
            let answer = pending.answer;
            if let Some((progress, ring, fence)) = &answer.fence {
                if failed {
                    progress.is_lost.store(true, Ordering::Release);
                }
                progress.done[*ring].fetch_max(*fence, Ordering::Release);
            }
            *answer.data.lock() = data;
            answer.is_done.store(true, Ordering::Release);
        }
    }

    /// Hands over an order, without waiting for its answer.
    fn send(
        &self,
        parts: &[&[u8]],
        room: usize,
        fence: Option<(Arc<Progress>, usize, u64)>,
    ) -> Result<Arc<Answer>> {
        let size: usize = parts.iter().map(|part| part.len()).sum();
        let answer_at = size.next_multiple_of(8);
        let mut memory = Buffer::new(answer_at + room)?;
        let mut at = 0;
        for part in parts {
            memory.bytes()[at..at + part.len()].copy_from_slice(part);
            at += part.len();
        }
        let answer = Arc::new(Answer {
            is_done: AtomicBool::new(false),
            data: Mutex::new(Vec::new()),
            fence,
        });
        let pieces = [
            (memory.address, size as u32, false),
            (memory.address + answer_at as u64, room as u32, true),
        ];
        let mut waiting = Some(Pending {
            memory,
            answer_at,
            answer: answer.clone(),
        });
        // If there is no room, what is being drawn has to end first.
        let has_gone = self.bell.wait(
            PATIENCE_MS,
            || {},
            || {
                self.drain();
                let mut state = self.state.lock();
                let Some(number) = state.queue.offer(&pieces) else {
                    return false;
                };
                if let Some(pending) = waiting.take() {
                    state.pending.insert(number, pending);
                }
                state.queue.ring();
                true
            },
        );
        match has_gone {
            true => Ok(answer),
            false => Err(Status::IO_DEVICE_ERROR),
        }
    }

    /// Hands over an order and waits for its answer.
    fn ask(&self, parts: &[&[u8]], room: usize) -> Result<Vec<u8>> {
        let answer = self.send(parts, room, None)?;
        let has_ended = self.bell.wait(
            PATIENCE_MS,
            || {},
            || {
                self.drain();
                answer.is_done.load(Ordering::Acquire)
            },
        );
        let data = core::mem::take(&mut *answer.data.lock());
        if !has_ended || data.len() < HEADER || number_at(&data, 0) >= order::ERRORS {
            return Err(Status::IO_DEVICE_ERROR);
        }
        Ok(data)
    }

    /// An order whose answer does not matter.
    fn tell(&self, kind: u32, context: u32, numbers: &[u32]) {
        let _ = self.send(&[&write_order(kind, context, numbers)], HEADER, None);
    }

    /// Sets aside a part of the visible memory.
    fn take_place(&self, size: u64) -> Result<u64> {
        let mut state = self.state.lock();
        let mut start = 0;
        for (&other, &length) in &state.places {
            if start + size <= other {
                break;
            }
            start = other + length;
        }
        if start + size > self.visible.1 {
            return Err(Status::NO_MEMORY);
        }
        state.places.insert(start, size);
        Ok(start)
    }
}

/// What a program has open to draw.
pub struct Context {
    card: &'static Card,
    number: u32,
    progress: Arc<Progress>,
    /// The number of the last thing sent in each ring. It is held while sending, so that they go in order.
    sent: Mutex<[u64; gpu::RINGS]>,
}

impl Context {
    pub fn open() -> Result<Self> {
        let card = card().ok_or(Status::NOT_SUPPORTED)?;
        let number = card.next_context.fetch_add(1, Ordering::Relaxed);
        const NAME: &[u8] = b"windrost";
        let mut name = [0; 64];
        name[..NAME.len()].copy_from_slice(NAME);
        let order = write_order(order::CREATE_CONTEXT, number, &[NAME.len() as u32, VENUS]);
        card.ask(&[&order, &name], HEADER)?;
        Ok(Self {
            card,
            number,
            progress: Arc::new(Progress {
                done: [const { AtomicU64::new(0) }; gpu::RINGS],
                is_lost: AtomicBool::new(false),
            }),
            sent: Mutex::new([0; gpu::RINGS]),
        })
    }

    pub fn information(&self) -> GpuInformation {
        GpuInformation {
            kind: gpu::VENUS,
            protocol_size: self.card.protocol.len() as u32,
            visible: self.card.visible.1,
        }
    }

    /// What the protocol says of itself.
    pub fn protocol(&self) -> &[u8] {
        &self.card.protocol
    }

    /// Sends orders of the protocol through a ring. Returns the number that says when they are done.
    pub fn submit(&self, ring: usize, data: &[u8]) -> Result<u64> {
        if ring >= gpu::RINGS || data.len() > gpu::LONGEST || !data.len().is_multiple_of(4) {
            return Err(Status::INVALID_PARAMETER);
        }
        if self.progress.is_lost.load(Ordering::Acquire) {
            return Err(Status::IO_DEVICE_ERROR);
        }
        /// Those of all the contexts go through the same queue.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let mut sent = self.sent.lock();
        let fence = sent[ring] + 1;
        let [low, high] = halves(NEXT.fetch_add(1, Ordering::Relaxed));
        let mut header = write_order(order::SUBMIT, self.number, &[data.len() as u32, 0]);
        header[4..8].copy_from_slice(&(order::WITH_FENCE | order::WITH_RING).to_le_bytes());
        header[8..12].copy_from_slice(&low.to_le_bytes());
        header[12..16].copy_from_slice(&high.to_le_bytes());
        header[20] = ring as u8;
        let progress = Some((self.progress.clone(), ring, fence));
        self.card.send(&[&header, data], HEADER, progress)?;
        sent[ring] = fence;
        Ok(fence)
    }

    /// Waits for one or for all of those to be done, until a tick.
    pub fn wait(
        &self,
        thread: &UserThread,
        fences: &[GpuFence],
        any: bool,
        until: Option<u64>,
    ) -> Result<Status> {
        /// It looks every so often at whether the thread has to end.
        const TURN_MS: u64 = 100;
        if fences.iter().any(|fence| fence.ring as usize >= gpu::RINGS) {
            return Err(Status::INVALID_PARAMETER);
        }
        let is_past = |fence: &GpuFence| {
            self.progress.done[fence.ring as usize].load(Ordering::Acquire) >= fence.value
        };
        let is_done = || {
            self.card.drain();
            match any {
                true => fences.iter().any(is_past),
                false => fences.iter().all(is_past),
            }
        };
        loop {
            if is_done() {
                return Ok(Status::SUCCESS);
            }
            if self.progress.is_lost.load(Ordering::Acquire) || thread.is_doomed() {
                return Err(Status::IO_DEVICE_ERROR);
            }
            let left = until.map(|until| until.saturating_sub(scheduler::ticks()));
            if left == Some(0) {
                return Ok(Status::TIMEOUT);
            }
            let turn = left.map_or(TURN_MS, |ticks| {
                (ticks * 1000).div_ceil(scheduler::TICKS_PER_SECOND)
            });
            self.card.bell.wait(turn.min(TURN_MS), || {}, is_done);
        }
    }

    /// Asks for memory of the card. `data` are orders that go before it, usually those that make it.
    pub fn allocate(
        self: &Arc<Self>,
        id: u64,
        size: u64,
        flags: u32,
        data: &[u8],
    ) -> Result<Memory> {
        const FROM_CARD: u32 = 2;
        let size = size.next_multiple_of(PAGE_SIZE);
        if size == 0
            || size > self.card.visible.1 && flags & gpu::VISIBLE != 0
            || flags & !gpu::FLAGS != 0
        {
            return Err(Status::INVALID_PARAMETER);
        }
        if !data.is_empty() {
            self.submit(0, data)?;
        }
        let number = self.card.next_resource.fetch_add(1, Ordering::Relaxed);
        let ([id_low, id_high], [low, high]) = (halves(id), halves(size));
        let numbers = [number, FROM_CARD, flags, 0, id_low, id_high, low, high];
        self.card.ask(
            &[&write_order(order::CREATE_BLOB, self.number, &numbers)],
            HEADER,
        )?;
        // From here on, dropping it removes it.
        let memory = Memory {
            context: self.clone(),
            number,
            size,
            flags,
            place: Mutex::new(None),
        };
        self.card.ask(
            &[&write_order(order::ATTACH, self.number, &[number, 0])],
            HEADER,
        )?;
        Ok(memory)
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        self.card.tell(order::DESTROY_CONTEXT, self.number, &[]);
    }
}

/// Memory of the card.
pub struct Memory {
    context: Arc<Context>,
    /// With which the orders of the protocol name it.
    pub number: u32,
    pub size: u64,
    flags: u32,
    /// Where in the visible memory it is, and with which page flags, once someone has wanted to see it.
    place: Mutex<Option<(u64, u64)>>,
}

impl Memory {
    /// Makes it visible, and returns its physical address and the flags of its pages.
    pub fn show(&self) -> Result<(u64, u64)> {
        if self.flags & gpu::VISIBLE == 0 {
            return Err(Status::ACCESS_DENIED);
        }
        let card = self.context.card;
        let mut place = self.place.lock();
        let (offset, flags) = match *place {
            Some(place) => place,
            None => {
                let offset = card.take_place(self.size)?;
                let [low, high] = halves(offset);
                let wanted = write_order(order::MAP_BLOB, 0, &[self.number, 0, low, high]);
                // If it fails because it takes too long, it may still do it: that place is lost.
                let answer = card.ask(&[&wanted], HEADER + 8)?;
                const CACHED: u32 = 1;
                const COMBINED: u32 = 3;
                let flags = match number_at(&answer, HEADER) & 0xF {
                    CACHED => 0,
                    COMBINED => WRITE_COMBINING,
                    _ => NO_CACHE,
                };
                *place.insert((offset, flags))
            }
        };
        Ok((card.visible.0 + offset, flags))
    }
}

impl Shown for Memory {}

impl Drop for Memory {
    fn drop(&mut self) {
        let card = self.context.card;
        if let Some((offset, _)) = self.place.lock().take() {
            card.tell(order::UNMAP_BLOB, 0, &[self.number, 0]);
            // The orders are followed one after another: whoever gets that place asks for it later.
            card.state.lock().places.remove(&offset);
        }
        card.tell(order::REMOVE_RESOURCE, 0, &[self.number, 0]);
    }
}
