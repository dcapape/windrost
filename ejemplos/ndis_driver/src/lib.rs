//! A driver of a network card made with NDIS 6, for `miniport.rs`: that of the RTL8139, which QEMU has
//! and the kernel does not drive. It asks `ndis.sys` for as many different things as it can, and for
//! some of them it answers later, as many of the real ones do.

#![no_std]
#![allow(
    unsafe_op_in_unsafe_fn,
    reason = "all of it is between the kernel and a card"
)]

extern crate alloc;

mod checks;
#[allow(dead_code, reason = "`ndis.sys` uses the rest")]
#[path = "../../../ndis/src/layout.rs"]
mod layout;
mod ndis;
#[allow(dead_code, reason = "`ndis.sys` uses the rest")]
#[path = "../../../kmdf/src/nt.rs"]
mod nt;

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::alloc::{GlobalAlloc, Layout};
use core::arch::asm;
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering::SeqCst};
use layout::*;
use ndis::*;
use nt::*;

/// What the program can ask for.
mod order {
    const fn code(number: u32) -> u32 {
        0x17 << 16 | number << 2
    }
    /// `Counts`.
    pub const COUNTS: u32 = code(0x800);
    /// Bits: what has gone wrong in `checks`.
    pub const CHECKS: u32 = code(0x801);
    /// The card stops, and it says so when it is asked.
    pub const HANG: u32 = code(0x802);
}

mod register {
    pub const ADDRESS: u16 = 0x00;
    pub const SEND_STATUS: u16 = 0x10;
    pub const SEND_PLACE: u16 = 0x20;
    pub const RING: u16 = 0x30;
    pub const COMMAND: u16 = 0x37;
    pub const READ: u16 = 0x38;
    pub const MASK: u16 = 0x3C;
    pub const INTERRUPTS: u16 = 0x3E;
    pub const SEND_SETTINGS: u16 = 0x40;
    pub const RECEIVE_SETTINGS: u16 = 0x44;
    pub const MULTICAST: u16 = 0x08;
    pub const MEDIA: u16 = 0x58;
}

mod command {
    pub const IS_EMPTY: u8 = 1;
    pub const SEND: u8 = 4;
    pub const RECEIVE: u8 = 8;
    pub const RESET: u8 = 16;
}

/// What arrived, what is sent, and the cable.
const WANTED: u16 = 0x7F;
/// `MEDIA`: there is no cable.
const NO_CABLE: u8 = 4;
/// `SEND_STATUS`: the card no longer needs it, and it has been sent.
const SENT: u32 = 1 << 15;
const SLOTS: usize = 4;
const LARGEST: usize = 1514;
const SLOT_SIZE: usize = 2048;
const RING_SIZE: usize = 8192;
/// The ring, with room for a whole frame at the end, and a slot for each frame that is sent.
const SHARED: usize = RING_SIZE + 2048 + SLOTS * SLOT_SIZE;

const PORTS: u8 = 1;
const PCI: u32 = 5;

// Nothing unwinds here, but without `lto` the code of `alloc` mentions it, and what comes with the
// compiler for that asks `kernel32.dll` for functions that the kernel does not have.
core::arch::global_asm!(
    ".globl rust_eh_personality",
    "rust_eh_personality:",
    ".globl _Unwind_Resume",
    "_Unwind_Resume:",
    "ud2",
);

#[panic_handler]
fn panic(info: &core::panic::PanicInfo) -> ! {
    let line = info.location().map_or(0, |place| place.line());
    // SAFETY: it stops the system.
    unsafe { KeBugCheckEx(0xE2, line.into(), 0, 0, 0) };
    loop {
        core::hint::spin_loop();
    }
}

struct Pool;

#[global_allocator]
static POOL: Pool = Pool;

const TAG: u32 = u32::from_le_bytes(*b"8139");

// SAFETY: the memory of the kernel is aligned to 16 bytes, and nothing here asks for more.
unsafe impl GlobalAlloc for Pool {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ExAllocatePoolWithTag(NON_PAGED, layout.size(), TAG)
    }

    unsafe fn dealloc(&self, block: *mut u8, _: Layout) {
        ExFreePoolWithTag(block, TAG);
    }
}

/// What the program reads: how many times each thing has happened.
#[derive(Clone, Copy)]
#[repr(usize)]
enum Count {
    Added,
    Started,
    Initialized,
    Restarted,
    Paused,
    Halted,
    Removed,
    Sent,
    Received,
    /// What has been received and come back.
    Returned,
    Resets,
    /// The last filter.
    Filter,
    /// The settings of its key: the one that is written, and the one that only has a default.
    Written,
    Default,
    /// What has gone wrong in `initialize`, by bits.
    Wrong,
    /// Those that are copied to be sent.
    Copied,
    Number,
}

static COUNTS: [AtomicU32; Count::Number as usize] =
    [const { AtomicU32::new(0) }; Count::Number as usize];

fn count(what: Count) {
    COUNTS[what as usize].fetch_add(1, SeqCst);
}

fn note(what: Count, value: u32) {
    COUNTS[what as usize].store(value, SeqCst);
}

fn is_wrong(bit: u32, is_wrong: bool) {
    if is_wrong {
        COUNTS[Count::Wrong as usize].fetch_or(1 << bit, SeqCst);
    }
}

static DRIVER: AtomicPtr<c_void> = AtomicPtr::new(null_mut());

/// A frame that the card is sending.
#[derive(Clone, Copy)]
struct Sending {
    list: *mut List,
    buffer: *mut Buffer,
    pieces: *mut Pieces,
}

struct Card {
    adapter: Handle,
    base: u16,
    port_handle: u64,
    interrupt: Handle,
    dma: Handle,
    pool: Handle,
    device: Handle,
    /// Of what it answers later.
    item: Handle,
    shared: *mut u8,
    place: u64,
    /// For what follows.
    lock: u64,
    /// That of the ring of what is received.
    ring_lock: u64,
    /// The next byte of the ring.
    read: usize,
    waiting: Vec<(*mut List, *mut Buffer)>,
    slots: [Option<Sending>; SLOTS],
    next_free: usize,
    next_done: usize,
    /// The one that is being prepared.
    chosen: usize,
    is_running: AtomicBool,
    is_pausing: AtomicBool,
    is_hung: AtomicBool,
    is_up: bool,
}

impl Card {
    unsafe fn in8(&self, register: u16) -> u8 {
        let value;
        asm!("in al, dx", in("dx") self.base + register, out("al") value);
        value
    }

    unsafe fn out8(&self, register: u16, value: u8) {
        asm!("out dx, al", in("dx") self.base + register, in("al") value);
    }

    unsafe fn in16(&self, register: u16) -> u16 {
        let value;
        asm!("in ax, dx", in("dx") self.base + register, out("ax") value);
        value
    }

    unsafe fn out16(&self, register: u16, value: u16) {
        asm!("out dx, ax", in("dx") self.base + register, in("ax") value);
    }

    unsafe fn in32(&self, register: u16) -> u32 {
        let value;
        asm!("in eax, dx", in("dx") self.base + register, out("eax") value);
        value
    }

    unsafe fn out32(&self, register: u16, value: u32) {
        asm!("out dx, eax", in("dx") self.base + register, in("eax") value);
    }

    /// Without interrupts, nor anything being sent or received.
    unsafe fn reset(&mut self) {
        self.out8(register::COMMAND, command::RESET);
        for _ in 0..1000 {
            if self.in8(register::COMMAND) & command::RESET == 0 {
                break;
            }
            NdisMSleep(10);
        }
    }

    unsafe fn start(&mut self) {
        /// Bursts of any size, and the time between frames of the standard.
        const SEND: u32 = 0x0300_0700;
        /// Any size too, 8 KB, and frames that go on after the end.
        const RECEIVE: u32 = 0x0000_E780;
        self.out32(register::RING, self.place as u32);
        self.out8(register::COMMAND, command::SEND | command::RECEIVE);
        self.out32(register::SEND_SETTINGS, SEND);
        self.out32(register::MULTICAST, u32::MAX);
        self.out32(register::MULTICAST + 4, u32::MAX);
        let filter = COUNTS[Count::Filter as usize].load(SeqCst);
        // This takes the card back to the start of the ring, and the DPC may be reading it.
        let irql = KeAcquireSpinLockRaiseToDpc(&raw mut self.ring_lock);
        self.out32(register::RECEIVE_SETTINGS, RECEIVE | accepted(filter));
        self.read = 0;
        self.out16(register::READ, 0u16.wrapping_sub(16));
        KeReleaseSpinLock(&raw mut self.ring_lock, irql);
        self.out16(register::INTERRUPTS, u16::MAX);
        self.out16(register::MASK, WANTED);
    }

    unsafe fn lock(&mut self) -> u8 {
        KeAcquireSpinLockRaiseToDpc(&raw mut self.lock)
    }

    unsafe fn unlock(&mut self, irql: u8) {
        KeReleaseSpinLock(&raw mut self.lock, irql);
    }

    /// The driver sends as many as it can. It has the lock.
    unsafe fn send_waiting(&mut self) {
        const TO_DEVICE: u32 = 1;
        while self.slots[self.next_free].is_none() && !self.waiting.is_empty() {
            let (list, buffer) = self.waiting.remove(0);
            self.chosen = self.next_free;
            self.next_free = (self.next_free + 1) % SLOTS;
            self.slots[self.chosen] = Some(Sending {
                list,
                buffer,
                pieces: null_mut(),
            });
            let own = (&raw mut *self).cast();
            let status =
                NdisMAllocateNetBufferSGList(self.dma, buffer, own, TO_DEVICE, null_mut(), 0);
            is_wrong(10, status != SUCCESS);
        }
    }

    /// Those that the card has finished with. They are given back without the lock.
    unsafe fn take_sent(&mut self) -> Vec<Sending> {
        let mut all = Vec::new();
        while let Some(one) = self.slots[self.next_done] {
            let status = register::SEND_STATUS + self.next_done as u16 * 4;
            if self.in32(status) & SENT == 0 {
                break;
            }
            self.slots[self.next_done] = None;
            self.next_done = (self.next_done + 1) % SLOTS;
            all.push(one);
        }
        all
    }

    unsafe fn give_back(&mut self, all: Vec<Sending>) {
        for one in all {
            if !one.pieces.is_null() {
                NdisMFreeNetBufferSGList(self.dma, one.pieces, one.buffer);
            }
            count(Count::Sent);
            (*one.list).status = SUCCESS;
            NdisMSendNetBufferListsComplete(self.adapter, one.list, 1);
        }
        self.end_pause();
    }

    /// It is paused once it has nothing.
    unsafe fn end_pause(&mut self) {
        let irql = self.lock();
        let is_idle = self.waiting.is_empty() && self.slots.iter().all(Option::is_none);
        let is_over = is_idle && self.is_pausing.swap(false, SeqCst);
        self.unlock(irql);
        if is_over {
            NdisMPauseComplete(self.adapter);
        }
    }

    /// The next one of the ring, in a list. Only the DPC calls it.
    unsafe fn receive(&mut self) -> Option<*mut List> {
        let irql = KeAcquireSpinLockRaiseToDpc(&raw mut self.ring_lock);
        let found = self.take_received();
        KeReleaseSpinLock(&raw mut self.ring_lock, irql);
        found
    }

    unsafe fn take_received(&mut self) -> Option<*mut List> {
        const OK: u16 = 1;
        const HEADER: usize = 4;
        const SUM: usize = 4;
        if self.in8(register::COMMAND) & command::IS_EMPTY != 0 {
            return None;
        }
        let start = self.shared.add(self.read);
        let status = start.cast::<u16>().read_volatile();
        let whole = usize::from(start.add(2).cast::<u16>().read_volatile());
        let size = whole.saturating_sub(SUM);
        let is_good = status & OK != 0 && size != 0 && size <= LARGEST;
        let list = match is_good {
            true => NdisAllocateNetBufferList(self.pool, 0, 0),
            false => null_mut(),
        };
        if !list.is_null() {
            let buffer = (*list).first;
            let data = Mdl::address((*buffer).chain);
            data.copy_from_nonoverlapping(start.add(HEADER), size);
            (*buffer).length = size as u64;
            (*list).source = self.adapter;
        }
        self.read = (self.read + whole + HEADER).next_multiple_of(4) % RING_SIZE;
        self.out16(register::READ, (self.read as u16).wrapping_sub(16));
        Some(list)
    }

    unsafe fn tell_link(&mut self) {
        let is_up = self.in8(register::MEDIA) & NO_CABLE == 0;
        if is_up == self.is_up {
            return;
        }
        self.is_up = is_up;
        /// `NDIS_LINK_STATE`.
        #[repr(C)]
        struct Link {
            header: Header,
            connected: u32,
            duplex: u32,
            speeds: [u64; 2],
            pause: u32,
            negotiation: u32,
        }
        let link = Link {
            header: Header::of::<Link>(kind::DEFAULT, 1),
            connected: connected(is_up),
            duplex: 2,
            speeds: [SPEED; 2],
            pause: 1,
            negotiation: 0,
        };
        NdisMIndicateStatusEx(
            self.adapter,
            &Indication {
                header: Header::of::<Indication>(0x98, 1),
                source: self.adapter,
                port: 0,
                code: status::LINK_STATE,
                flags: 0,
                destination: null_mut(),
                id: 0,
                buffer: (&raw const link).cast(),
                size: size_of::<Link>() as u32,
                guid: [0; 4],
                reserved: [0; 4],
            },
        );
    }

    /// Everything that `initialize` may have got as far as.
    unsafe fn release(card: *mut Self) {
        let own = &mut *card;
        if !own.interrupt.is_null() {
            NdisMDeregisterInterruptEx(own.interrupt);
        }
        if !own.device.is_null() {
            NdisDeregisterDeviceEx(own.device);
        }
        if !own.item.is_null() {
            NdisFreeIoWorkItem(own.item);
        }
        if !own.pool.is_null() {
            NdisFreeNetBufferListPool(own.pool);
        }
        if !own.dma.is_null() {
            NdisMDeregisterScatterGatherDma(own.dma);
        }
        if !own.shared.is_null() {
            NdisMFreeSharedMemory(own.adapter, SHARED as u32, 1, own.shared, own.place);
        }
        if own.base != 0 {
            NdisMDeregisterIoPortRange(own.adapter, own.base.into(), 256, own.port_handle);
        }
        drop(Box::from_raw(card));
    }
}

const SPEED: u64 = 100_000_000;

fn connected(is_up: bool) -> u32 {
    if is_up { 1 } else { 2 }
}

/// What the card lets in, from what NDIS wants.
fn accepted(filter: u32) -> u32 {
    const OWN: u32 = 2;
    const MULTICAST: u32 = 4;
    const BROADCAST: u32 = 8;
    let mut all = 0;
    for (theirs, ours) in [(1, OWN), (2 | 4, MULTICAST), (8, BROADCAST)] {
        if filter & theirs != 0 {
            all |= ours;
        }
    }
    all
}

/// Where the frame is: if it is together, the card takes it from there. Half of them are copied anyway.
unsafe extern "win64" fn with_pieces(
    _: *mut Device,
    _: *mut Irp,
    pieces: *mut Pieces,
    card: *mut c_void,
) {
    let card = &mut *card.cast::<Card>();
    let slot = card.chosen;
    let Some(one) = &mut card.slots[slot] else {
        return;
    };
    one.pieces = pieces;
    let buffer = one.buffer;
    let size = (*buffer).length as u32;
    let first = pieces.add(1).cast::<u64>().read();
    let place = if slot % 2 == 0 && (*pieces).count == 1 && first + u64::from(size) <= 1 << 32 {
        first
    } else {
        count(Count::Copied);
        let offset = RING_SIZE + 2048 + slot * SLOT_SIZE;
        let target = card.shared.add(offset);
        let data = NdisGetDataBuffer(buffer, size, target, 1, 0);
        if data != target {
            target.copy_from_nonoverlapping(data, size as usize);
        }
        card.place + offset as u64
    };
    let number = slot as u16 * 4;
    card.out32(register::SEND_PLACE + number, place as u32);
    // The card does not fill them.
    card.out32(register::SEND_STATUS + number, size.max(60));
}

// What NDIS calls.

unsafe extern "win64" fn set_options(driver: Handle, _: Context) -> i32 {
    let own = PnpCharacteristics {
        header: Header::of::<PnpCharacteristics>(kind::PNP, 1),
        add: Some(add),
        remove: Some(remove),
        filter: Some(leave),
        start: Some(started),
        flags: 0,
    };
    NdisSetOptionalHandlers(driver, (&raw const own).cast())
}

static ADDED: u32 = 0x8139;

unsafe extern "win64" fn add(adapter: Handle, _: Context) -> i32 {
    count(Count::Added);
    let own = AddAttributes {
        header: Header::of::<AddAttributes>(kind::ADD_DEVICE, 1),
        context: (&raw const ADDED).cast_mut().cast(),
        flags: 0,
    };
    NdisMSetMiniportAttributes(adapter, (&raw const own).cast())
}

unsafe extern "win64" fn remove(context: Context) {
    count(Count::Removed);
    is_wrong(0, *context.cast::<u32>() != ADDED);
}

unsafe extern "win64" fn leave(_: Context, irp: *mut Irp) -> i32 {
    (*irp).io.status
}

unsafe extern "win64" fn started(context: Context, _: *mut Irp) -> i32 {
    count(Count::Started);
    is_wrong(0, *context.cast::<u32>() != ADDED);
    SUCCESS
}

/// The first port, among the resources.
unsafe fn ports(parameters: *const Init) -> Option<u32> {
    let list = (*parameters).resources;
    if list.is_null() {
        return None;
    }
    let (number, first) = (*list.add(1) as usize, list.add(2));
    let mut all = (0..number).map(|at| first.add(at * 5));
    let port = all.find(|&one| *one as u8 == PORTS)?;
    Some(*port.add(1))
}

fn wide<const N: usize>(text: &str) -> [u16; N] {
    let mut all = [0; N];
    for (target, unit) in all.iter_mut().zip(text.encode_utf16()) {
        *target = unit;
    }
    all
}

/// The settings, and the address that someone may have chosen.
unsafe fn read_settings(adapter: Handle, address: &mut [u8; 6]) {
    const INTEGER: u32 = 0;
    let object = ConfigurationObject {
        header: Header::of::<ConfigurationObject>(0xA9, 1),
        handle: adapter,
        flags: 0,
    };
    let (mut key, mut status, mut number) = (null_mut(), 0, null_mut());
    is_wrong(1, NdisOpenConfigurationEx(&object, &mut key) != SUCCESS);
    if key.is_null() {
        return;
    }
    let written = wide::<8>("Written");
    let default = wide::<12>("OnlyDefault");
    for (what, name) in [
        (Count::Written, UnicodeString::of(&written)),
        (Count::Default, UnicodeString::of(&default)),
    ] {
        NdisReadConfiguration(&mut status, &mut number, key, &name, INTEGER);
        note(
            what,
            if status == SUCCESS {
                (*number).value
            } else {
                0
            },
        );
    }
    let absent = wide::<7>("Absent");
    let name = UnicodeString::of(&absent);
    NdisReadConfiguration(&mut status, &mut number, key, &name, INTEGER);
    is_wrong(2, status != status::FAILURE);
    // It comes back as it was written.
    let counter = wide::<8>("Counter");
    let name = UnicodeString::of(&counter);
    let value = Number {
        kind: INTEGER,
        alignment: 0,
        value: 0x1234_5678,
        others: [0; 3],
    };
    NdisWriteConfiguration(&mut status, key, &name, &value);
    is_wrong(3, status != SUCCESS);
    NdisReadConfiguration(&mut status, &mut number, key, &name, INTEGER);
    is_wrong(3, status != SUCCESS || (*number).value != value.value);
    let (mut chosen, mut length) = (null_mut(), 0);
    NdisReadNetworkAddress(&mut status, &mut chosen, &mut length, key);
    if status == SUCCESS && length == 6 {
        address.copy_from_slice(core::slice::from_raw_parts(chosen, 6));
    }
    NdisCloseConfiguration(key);
}

unsafe extern "win64" fn initialize(
    adapter: Handle,
    context: Context,
    parameters: *mut Init,
) -> i32 {
    count(Count::Initialized);
    is_wrong(0, context.cast_const() != (&raw const COUNTS).cast());
    is_wrong(0, *(*parameters).add_context.cast::<u32>() != ADDED);
    let card = Box::into_raw(Box::new(Card {
        adapter,
        base: 0,
        port_handle: 0,
        interrupt: null_mut(),
        dma: null_mut(),
        pool: null_mut(),
        device: null_mut(),
        item: NdisAllocateIoWorkItem(adapter),
        shared: null_mut(),
        place: 0,
        lock: 0,
        ring_lock: 0,
        read: 0,
        waiting: Vec::new(),
        slots: [None; SLOTS],
        next_free: 0,
        next_done: 0,
        chosen: 0,
        is_running: AtomicBool::new(false),
        is_pausing: AtomicBool::new(false),
        is_hung: AtomicBool::new(false),
        is_up: false,
    }));
    match prepare(&mut *card, parameters) {
        Ok(()) => SUCCESS,
        Err(error) => {
            Card::release(card);
            error
        }
    }
}

unsafe fn prepare(card: &mut Card, parameters: *mut Init) -> Result {
    const BUS_MASTER: u32 = 8;
    let adapter = card.adapter;
    let own: *mut c_void = (&raw mut *card).cast();
    let registration = Registration {
        header: Header::of::<Registration>(kind::REGISTRATION, 1),
        context: own,
        flags: BUS_MASTER,
        hang_seconds: 1,
        bus: PCI,
    };
    check(NdisMSetMiniportAttributes(
        adapter,
        (&raw const registration).cast(),
    ))?;
    let mut identity = 0u32;
    let size = NdisMGetBusData(adapter, 0, 0, (&raw mut identity).cast(), 4);
    is_wrong(4, (size, identity) != (4, 0x8139_10EC));
    let first = ports(parameters).ok_or(NOT_FOUND)?;
    check(NdisMRegisterIoPortRange(
        &mut card.port_handle,
        adapter,
        first,
        256,
    ))?;
    card.base = card.port_handle as u16;
    let mut address = [0; 6];
    for (at, byte) in address.iter_mut().enumerate() {
        *byte = card.in8(register::ADDRESS + at as u16);
    }
    let permanent = address;
    read_settings(adapter, &mut address);

    let mut description = DmaDescription {
        header: Header::of::<DmaDescription>(0x83, 1),
        flags: 0,
        maximum: LARGEST as u32,
        process: Some(with_pieces),
        shared: None,
        list_size: 0,
    };
    check(NdisMRegisterScatterGatherDma(
        adapter,
        &mut description,
        &mut card.dma,
    ))?;
    is_wrong(5, description.list_size < 16 + 24);
    NdisMAllocateSharedMemory(adapter, SHARED as u32, 1, &mut card.shared, &mut card.place);
    if card.shared.is_null() {
        return Err(INSUFFICIENT_RESOURCES);
    }
    card.pool = NdisAllocateNetBufferListPool(
        adapter,
        &PoolParameters {
            header: Header::of::<PoolParameters>(kind::DEFAULT, 1),
            protocol: 0,
            has_buffer: 1,
            context_size: 0,
            tag: TAG,
            data_size: SLOT_SIZE as u32,
        },
    );
    if card.pool.is_null() {
        return Err(INSUFFICIENT_RESOURCES);
    }
    card.reset();
    for (at, &byte) in address.iter().enumerate() {
        card.out8(register::ADDRESS + at as u16, byte);
    }
    card.is_up = card.in8(register::MEDIA) & NO_CABLE == 0;
    let mut interrupt = InterruptCharacteristics {
        header: Header::of::<InterruptCharacteristics>(0x84, 1),
        service: Some(service),
        dpc: Some(deferred),
        disable: None,
        enable: None,
        wants_messages: 0,
        synchronizes_messages: 0,
        message_service: None,
        message_dpc: None,
        message_changes: [0; 2],
        given: 0,
        table: 0,
    };
    check(NdisMRegisterInterruptEx(
        adapter,
        own,
        &mut interrupt,
        &mut card.interrupt,
    ))?;
    is_wrong(6, interrupt.given != 1);
    card.device = make_device(own)?;
    let fill = |short: [u8; 6]| {
        let mut all = [0; 32];
        all[..6].copy_from_slice(&short);
        all
    };
    let general = General {
        header: Header::of::<General>(kind::GENERAL, 2),
        flags: 0,
        medium: 0,
        physical_medium: 14,
        mtu: 1500,
        speeds: [SPEED; 4],
        connected: connected(card.is_up),
        duplex: 2,
        lookahead: 1500,
        power: 0,
        options: 0,
        filters: 1 | 2 | 4 | 8,
        multicast: 32,
        address_length: 6,
        permanent: fill(permanent),
        current: fill(address),
        scale: 0,
        access: 2,
        direction: 0,
        connection: 1,
        kind: 6,
        has_connector: 1,
        statistics: 0,
        pause: 1,
        data_room: 20,
        context_room: 0,
    };
    check(NdisMSetMiniportAttributes(
        adapter,
        (&raw const general).cast(),
    ))
}

unsafe extern "win64" fn service(card: Context, wants_dpc: *mut u8, processors: *mut u32) -> u8 {
    let card = &*card.cast::<Card>();
    // A hung card says nothing.
    if card.in16(register::INTERRUPTS) & card.in16(register::MASK) == 0 {
        *wants_dpc = 0;
        return 0;
    }
    card.out16(register::MASK, 0);
    (*wants_dpc, *processors) = (1, 0);
    1
}

unsafe extern "win64" fn deferred(
    card: Context,
    _: Context,
    throttle: *mut Throttle,
    _: *mut c_void,
) {
    /// Few, so that there is more than one turn.
    const AT_ONCE: u32 = 4;
    unsafe extern "win64" fn listen(card: Context) -> u8 {
        (*card.cast::<Card>()).out16(register::MASK, WANTED);
        1
    }
    let context = card;
    let card = &mut *card.cast::<Card>();
    let happened = card.in16(register::INTERRUPTS);
    card.out16(register::INTERRUPTS, happened);

    let irql = card.lock();
    let sent = card.take_sent();
    card.send_waiting();
    card.unlock(irql);
    card.give_back(sent);

    let mut first: *mut List = null_mut();
    let mut last = &raw mut first;
    let (mut taken, mut good) = (0, 0);
    let limit = (*throttle).maximum.min(AT_ONCE);
    let is_running = card.is_running.load(SeqCst);
    while taken < limit
        && let Some(list) = card.receive()
    {
        taken += 1;
        if list.is_null() {
            continue;
        }
        if !is_running {
            NdisFreeNetBufferList(list);
            continue;
        }
        good += 1;
        *last = list;
        last = &raw mut (*list).next;
    }
    if !first.is_null() {
        const AT_DISPATCH: u32 = 1;
        COUNTS[Count::Received as usize].fetch_add(good, SeqCst);
        NdisMIndicateReceiveNetBufferLists(card.adapter, first, 0, good, AT_DISPATCH);
    }
    card.tell_link();
    (*throttle).is_more = (taken == limit).into();
    if taken != limit {
        NdisMSynchronizeWithInterruptEx(card.interrupt, 0, listen, context);
    }
}

unsafe extern "win64" fn restart(card: Context, _: *mut Restart) -> i32 {
    unsafe extern "win64" fn later(card: Context, _: Handle) {
        let card = &mut *card.cast::<Card>();
        NdisMSleep(20_000);
        card.is_running.store(true, SeqCst);
        card.start();
        NdisMRestartComplete(card.adapter, SUCCESS);
    }
    count(Count::Restarted);
    NdisQueueIoWorkItem((*card.cast::<Card>()).item, later, card);
    PENDING
}

unsafe extern "win64" fn pause(card: Context, _: *mut Pause) -> i32 {
    count(Count::Paused);
    let card = &mut *card.cast::<Card>();
    card.is_running.store(false, SeqCst);
    card.is_pausing.store(true, SeqCst);
    card.end_pause();
    PENDING
}

unsafe extern "win64" fn halt(card: Context, _: u32) {
    count(Count::Halted);
    let card = card.cast::<Card>();
    (*card).out16(register::MASK, 0);
    (*card).reset();
    Card::release(card);
}

unsafe extern "win64" fn request(card: Context, request: *mut Oid) -> i32 {
    const SET: u32 = 1;
    const FILTER: u32 = 0x0001_010E;
    const LOOKAHEAD: u32 = 0x0001_010F;
    /// The one of the filter takes its time. Its request is in `miniport`.
    unsafe extern "win64" fn later(request: Context, item: Handle) {
        NdisFreeIoWorkItem(item);
        let request = request.cast::<Oid>();
        let card = &mut *((*request).rest[0] as *mut Card);
        NdisMSleep(10_000);
        note(Count::Filter, *(*request).buffer.cast::<u32>());
        card.start();
        (*request).done = 4;
        NdisMOidRequestComplete(card.adapter, request, SUCCESS);
    }
    let own = &mut *request;
    match (own.kind, own.oid) {
        (SET, FILTER) if own.length == 4 => {
            own.rest[0] = card as u64;
            let item = NdisAllocateIoWorkItem((*card.cast::<Card>()).adapter);
            NdisQueueIoWorkItem(item, later, request.cast());
            PENDING
        }
        (SET, LOOKAHEAD) => {
            own.done = own.length;
            SUCCESS
        }
        _ => NOT_SUPPORTED,
    }
}

unsafe extern "win64" fn send(card: Context, mut list: *mut List, _: u32, _: u32) {
    let card = &mut *card.cast::<Card>();
    while !list.is_null() {
        let next = (*list).next;
        (*list).next = null_mut();
        // Those of windrost have a frame each.
        let buffer = (*list).first;
        let is_own = (*list).source == card.adapter;
        is_wrong(7, is_own || !(*buffer).next.is_null());
        let is_dropped = !card.is_running.load(SeqCst) || (*buffer).length as usize > LARGEST;
        if is_dropped {
            (*list).status = status::FAILURE;
            NdisMSendNetBufferListsComplete(card.adapter, list, 0);
        } else {
            let irql = card.lock();
            card.waiting.push((list, buffer));
            card.send_waiting();
            card.unlock(irql);
        }
        list = next;
    }
}

unsafe extern "win64" fn give_back(_: Context, mut list: *mut List, _: u32) {
    while !list.is_null() {
        let next = (*list).next;
        NdisFreeNetBufferList(list);
        count(Count::Returned);
        list = next;
    }
}

unsafe extern "win64" fn cancel(_: Context, _: *mut c_void) {}

unsafe extern "win64" fn is_hung(card: Context) -> u8 {
    (*card.cast::<Card>()).is_hung.load(SeqCst).into()
}

unsafe extern "win64" fn restore(card: Context, has_forgotten: *mut u8) -> i32 {
    unsafe extern "win64" fn later(card: Context, _: Handle) {
        let card = &mut *card.cast::<Card>();
        card.out16(register::MASK, 0);
        card.reset();
        let irql = card.lock();
        let slots = core::mem::replace(&mut card.slots, [None; SLOTS]);
        (card.next_free, card.next_done) = (0, 0);
        card.unlock(irql);
        card.give_back(slots.into_iter().flatten().collect());
        card.is_hung.store(false, SeqCst);
        card.start();
        let irql = card.lock();
        card.send_waiting();
        card.unlock(irql);
        NdisMResetComplete(card.adapter, SUCCESS, 1);
    }
    count(Count::Resets);
    *has_forgotten = 1;
    NdisQueueIoWorkItem((*card.cast::<Card>()).item, later, card);
    PENDING
}

unsafe extern "win64" fn on_event(_: Context, _: *mut PnpEvent) {}

unsafe extern "win64" fn shut_down(card: Context, _: u32) {
    (*card.cast::<Card>()).out8(register::COMMAND, command::RESET);
}

// The device of the program.

unsafe fn make_device(card: Context) -> Result<Handle> {
    let (name, link) = (
        wide::<24>(r"\Device\WindrostNdis"),
        wide::<28>(r"\DosDevices\WindrostNdis"),
    );
    let of = |text: &[u16]| {
        let size = text.iter().position(|&unit| unit == 0).unwrap_or(0);
        UnicodeString::of(&text[..=size])
    };
    let mut calls: [Option<Dispatch>; major::COUNT] = [None; major::COUNT];
    for major in [major::CREATE, major::CLOSE, major::CLEANUP] {
        calls[usize::from(major)] = Some(open);
    }
    calls[usize::from(major::CONTROL)] = Some(control);
    let (mut device, mut handle) = (null_mut(), null_mut());
    check(NdisRegisterDeviceEx(
        DRIVER.load(SeqCst),
        &DeviceAttributes {
            header: Header::of::<DeviceAttributes>(kind::DEVICE, 1),
            name: &of(&name),
            link: &of(&link),
            major: &calls,
            extension: 8,
        },
        &mut device,
        &mut handle,
    ))?;
    NdisGetDeviceReservedExtension(device)
        .cast::<Context>()
        .write(card);
    Ok(handle)
}

unsafe extern "win64" fn open(_: *mut Device, irp: *mut Irp) -> i32 {
    Irp::finish(irp, SUCCESS, 0)
}

unsafe extern "win64" fn control(device: *mut Device, irp: *mut Irp) -> i32 {
    let card = NdisGetDeviceReservedExtension(device)
        .cast::<*mut Card>()
        .read();
    let [room, _, code, _] = (*(*irp).stack).parameters;
    let target = (*irp).system_buffer.cast::<u32>();
    match code as u32 {
        order::COUNTS if room as usize >= size_of_val(&COUNTS) => {
            for (at, one) in COUNTS.iter().enumerate() {
                target.add(at).write(one.load(SeqCst));
            }
            Irp::finish(irp, SUCCESS, size_of_val(&COUNTS) as u64)
        }
        order::CHECKS if room >= 4 => {
            target.write(checks::all((*card).adapter));
            Irp::finish(irp, SUCCESS, 4)
        }
        order::HANG => {
            // As in `start`: the DPC may be reading the ring, and it would leave it halfway.
            let irql = KeAcquireSpinLockRaiseToDpc(&raw mut (*card).ring_lock);
            (*card).out16(register::MASK, 0);
            (*card).out8(register::COMMAND, command::RESET);
            (*card).is_hung.store(true, SeqCst);
            KeReleaseSpinLock(&raw mut (*card).ring_lock, irql);
            Irp::finish(irp, SUCCESS, 0)
        }
        _ => Irp::finish(irp, INVALID_DEVICE_REQUEST, 0),
    }
}

unsafe extern "win64" fn unload(_: *mut Driver) {
    NdisMDeregisterMiniportDriver(DRIVER.load(SeqCst));
}

/// # Safety
///
/// The kernel calls it, once.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn DriverEntry(object: *mut Driver, path: *const UnicodeString) -> i32 {
    // That of Windows 8, which most of them can use.
    const MAJOR: u8 = 6;
    const MINOR: u8 = 30;
    let own = Characteristics {
        header: Header::of::<Characteristics>(kind::DRIVER, 2),
        version: [MAJOR, MINOR],
        driver_version: [1, 0],
        flags: 0,
        set_options: Some(set_options),
        initialize: Some(initialize),
        halt: Some(halt),
        unload: Some(unload),
        pause: Some(pause),
        restart: Some(restart),
        request: Some(request),
        send: Some(send),
        give_back: Some(give_back),
        cancel_send: Some(cancel),
        is_hung: Some(is_hung),
        reset: Some(restore),
        event: Some(on_event),
        shutdown: Some(shut_down),
        cancel_request: Some(cancel),
    };
    let mut handle = null_mut();
    let wrong = Characteristics {
        version: [MAJOR, 255],
        ..own
    };
    let context = (&raw const COUNTS).cast_mut().cast();
    let status = NdisMRegisterMiniportDriver(object, path, null_mut(), &wrong, &mut handle);
    is_wrong(8, status != status::BAD_VERSION);
    // The handle is needed before `initialize`, which comes later.
    let status = NdisMRegisterMiniportDriver(object, path, context, &own, &mut handle);
    DRIVER.store(handle, SeqCst);
    status
}
