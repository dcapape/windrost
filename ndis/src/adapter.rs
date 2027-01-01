//! A card: starting and pausing it, what it is asked, and the frames that it sends and receives, which
//! go to the network of windrost and come from it.

use crate::driver::Miniport;
use crate::guarded::Guarded;
use crate::hardware::{Bus, MessageTable};
use crate::kernel::*;
use crate::layout::*;
use crate::nt::{Adapter as Channel, *};
use crate::{dma, later};
use alloc::boxed::Box;
use alloc::vec::Vec;
use core::cell::{Cell, UnsafeCell};
use core::ffi::c_void;
use core::ptr::null_mut;
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::SeqCst};

/// `NDIS_HALT_ACTION`.
pub mod halt {
    pub const DISABLED: u32 = 0;
    pub const SURPRISE: u32 = 3;
    pub const FAILED: u32 = 4;
    pub const STOPPED: u32 = 6;
}

/// `NDIS_DEVICE_PNP_EVENT`.
pub mod event {
    pub const SURPRISE: u32 = 2;
}

mod oid {
    pub const LOOKAHEAD: u32 = 0x0001_010F;
    pub const FILTER: u32 = 0x0001_010E;
    pub const POWER: u32 = 0xFD01_0101;
    pub const OFFLOADS: u32 = 0xFC01_020C;
}

mod filter {
    pub const DIRECTED: u32 = 1;
    pub const MULTICAST: u32 = 2;
    pub const ALL_MULTICAST: u32 = 4;
    pub const BROADCAST: u32 = 8;
}

/// `NDIS_DEVICE_POWER_STATE`.
mod power {
    pub const ON: u32 = 1;
    pub const OFF: u32 = 4;
}

/// The levels from which the frames are sent and given back.
const AT_DISPATCH: u32 = 1;
const DISPATCH: u8 = 2;

/// What is waited for a driver to answer.
const PATIENCE: i64 = -10 * 10_000_000;
/// Frames that can be in the hands of the driver. The following ones are lost.
const SENDING: i32 = 512;
/// `NetMediaConnectStateDisconnected`.
const DISCONNECTED: u32 = 2;

/// `CmResourceTypeInterrupt`.
pub const INTERRUPT: u8 = 2;
/// `CM_RESOURCE_INTERRUPT_MESSAGE`, in its flags.
pub const RESOURCE_MESSAGE: u16 = 2;

/// `CM_PARTIAL_RESOURCE_DESCRIPTOR`.
#[repr(C, packed(4))]
#[derive(Clone, Copy)]
pub struct Resource {
    pub kind: u8,
    pub sharing: u8,
    pub flags: u16,
    pub first: u64,
    pub second: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum State {
    Off,
    Paused,
    Running,
}

/// Something that the driver can end later.
struct Answer {
    event: UnsafeCell<Event>,
    status: Cell<i32>,
}

impl Answer {
    const fn new() -> Self {
        Self {
            event: UnsafeCell::new(Event::NEW),
            status: Cell::new(SUCCESS),
        }
    }

    /// In its place, and before asking.
    unsafe fn prepare(&self) {
        Event::prepare(self.event.get());
    }

    unsafe fn give(&self, status: i32) {
        self.status.set(status);
        Event::set(self.event.get());
    }

    /// What it has answered, now or later.
    unsafe fn wait(&self, status: i32, limit: Option<i64>) -> i32 {
        if status != PENDING {
            return status;
        }
        match Event::wait(self.event.get(), limit) {
            SUCCESS => self.status.get(),
            _ => PENDING,
        }
    }
}

/// What the handle of a card is.
pub struct Adapter {
    pub driver: *mut Miniport,
    pub device: *mut Device,
    /// That of the bus, and the one that is just below.
    pub bus: *mut Device,
    pub below: *mut Device,
    pub add_context: Cell<Context>,
    pub interface: Cell<Bus>,
    /// How many it writes, and how their table is changed.
    pub messages: Cell<u32>,
    pub message_table: Cell<MessageTable>,
    /// For the shared memory.
    pub channel: Cell<*mut Channel>,
    /// The list, as the kernel gives it.
    resources: UnsafeCell<Vec<u32>>,
    registration: Cell<Option<Registration>>,
    general: Cell<Option<General>>,
    state: AtomicU32,
    is_up: AtomicBool,
    /// It is the card of the network, and not another one.
    is_joined: AtomicBool,
    sending: AtomicI32,
    answer: Answer,
    /// Only one thing is asked at a time.
    turn: UnsafeCell<Event>,
    watch: Watch,
}

static ADAPTERS: Guarded<Vec<u64>> = Guarded::new(Vec::new());

/// Whether a handle is one of these.
pub fn find(handle: *mut c_void) -> Option<*mut Adapter> {
    let is_known = ADAPTERS.lock().contains(&(handle as u64));
    is_known.then_some(handle.cast())
}

impl Adapter {
    pub unsafe fn create(
        driver: *mut Miniport,
        device: *mut Device,
        bus: *mut Device,
        below: *mut Device,
    ) -> Result<*mut Self> {
        let adapter = Box::into_raw(Box::new(Self {
            driver,
            device,
            bus,
            below,
            add_context: Cell::new(null_mut()),
            interface: Cell::new(Bus::NONE),
            messages: Cell::new(0),
            message_table: Cell::new(MessageTable::NONE),
            channel: Cell::new(null_mut()),
            resources: UnsafeCell::new(Vec::new()),
            registration: Cell::new(None),
            general: Cell::new(None),
            state: AtomicU32::new(State::Off as u32),
            is_up: AtomicBool::new(false),
            is_joined: AtomicBool::new(false),
            sending: AtomicI32::new(0),
            answer: Answer::new(),
            turn: UnsafeCell::new(Event::NEW),
            watch: Watch::new(),
        }));
        let own = &*adapter;
        // One at a time, and it is free.
        KeInitializeEvent(own.turn.get(), 1, 1);
        own.watch.prepare(adapter);
        ADAPTERS.lock().push(adapter as u64);
        if let Some(add) = (*driver).pnp.get().and_then(|one| one.add) {
            let status = add(adapter.cast(), (*driver).context);
            if status != SUCCESS {
                Self::destroy(adapter);
                return Err(as_error(status));
            }
        }
        Ok(adapter)
    }

    pub unsafe fn destroy(adapter: *mut Self) {
        ADAPTERS.lock().retain(|&one| one != adapter as u64);
        dma::close((*adapter).channel.get());
        drop(Box::from_raw(adapter));
    }

    fn handle(&self) -> *mut c_void {
        core::ptr::from_ref(self).cast_mut().cast()
    }

    /// Whose the frames are that the network sends. It is not the card: a driver takes those of its own
    /// handle as its own, and does not give them back.
    fn source(&self) -> *mut c_void {
        self.sending.as_ptr().cast()
    }

    unsafe fn calls(&self) -> &Characteristics {
        &(*self.driver).own
    }

    /// What the driver has given to be called with.
    pub fn context(&self) -> Context {
        self.registration
            .get()
            .map_or(null_mut(), |one| one.context)
    }

    fn is(&self, state: State) -> bool {
        self.state.load(SeqCst) == state as u32
    }

    fn set(&self, state: State) {
        self.state.store(state as u32, SeqCst);
    }

    /// The first resource of a kind.
    pub unsafe fn resource(&self, kind: u8) -> Option<Resource> {
        let list = &*self.resources.get();
        // How many lists, the kind of bus and its number, and version and revision.
        let count = list.get(4).copied().unwrap_or(0) as usize;
        let first = list.as_ptr().wrapping_add(5).cast::<Resource>();
        let mut all = (0..count).map(|at| first.add(at).read_unaligned());
        all.find(|one| one.kind == kind)
    }

    unsafe fn keep_resources(&self, list: *const u32) {
        let size = match list.is_null() || *list == 0 {
            true => 0,
            false => 5 + *list.add(4) as usize * size_of::<Resource>() / 4,
        };
        let all = &mut *self.resources.get();
        all.clear();
        all.extend((0..size).map(|at| *list.add(at)));
    }

    /// How many messages the device writes. Only the list as it has them says it.
    unsafe fn count_messages(list: *const u32) -> u32 {
        if list.is_null() || *list == 0 {
            return 0;
        }
        let first = list.add(5).cast::<Resource>();
        let all = (0..*list.add(4) as usize).map(|at| first.add(at).read_unaligned());
        let all = all.filter(|one| one.kind == INTERRUPT && one.flags & RESOURCE_MESSAGE != 0);
        all.map(|one| (one.first as u32 >> 16).max(1)).sum()
    }

    /// From nothing to being the card of the network.
    pub unsafe fn start(&self, raw: *const u32, resources: *const u32) -> i32 {
        if !self.is(State::Off) {
            return SUCCESS;
        }
        self.keep_resources(resources);
        self.messages.set(Self::count_messages(raw));
        self.interface.set(Bus::ask(self.below));
        self.message_table.set(MessageTable::ask(self.below));
        self.registration.set(None);
        self.general.set(None);
        let all = &*self.resources.get();
        let mut parameters = Init {
            header: Header::of::<Init>(kind::INIT, 1),
            flags: 0,
            resources: match all.is_empty() {
                true => core::ptr::null(),
                false => all.as_ptr().add(3),
            },
            instance: null_mut(),
            add_context: self.add_context.get(),
            index: 1,
            // The kind is that of Ethernet, in the highest bits.
            luid: u64::from(ETHERNET) << 48 | 1 << 24,
            ports: 0,
            pci: 0,
        };
        let Some(initialize) = self.calls().initialize else {
            return UNSUCCESSFUL;
        };
        let status = initialize(self.handle(), (*self.driver).context, &mut parameters);
        if status != SUCCESS {
            say(
                c"NDIS: el controlador no ha podido empezar: 0x%08X.\n",
                status,
            );
            return as_error(status);
        }
        self.set(State::Paused);
        let result = self.begin();
        if let Err(error) = result {
            self.stop(halt::FAILED);
            return as_error(error);
        }
        IoRegisterShutdownNotification(self.device);
        SUCCESS
    }

    /// Once the driver is ready.
    unsafe fn begin(&self) -> Result {
        const MAC: u16 = 6;
        let Some(general) = self.general.get().filter(|one| {
            self.registration.get().is_some() && one.medium == 0 && one.address_length == MAC
        }) else {
            say(
                c"NDIS: la tarjeta no es de Ethernet, o no ha dicho cómo es.\n",
                0,
            );
            return Err(NOT_SUPPORTED);
        };
        // Without having been told, it is taken as being connected.
        self.is_up.store(general.connected != DISCONNECTED, SeqCst);
        self.resume(&general)?;
        self.join(&general)?;
        let seconds = self.registration.get().map_or(0, |one| one.hang_seconds);
        self.watch.start(seconds);
        Ok(())
    }

    /// From paused to running.
    unsafe fn resume(&self, general: &General) -> Result {
        let mut parameters = Restart {
            header: Header::of::<Restart>(kind::DEFAULT, 1),
            attributes: 0,
            flags: 0,
        };
        let Some(restart) = self.calls().restart else {
            return Err(UNSUCCESSFUL);
        };
        self.set(State::Running);
        self.answer.prepare();
        let status = restart(self.context(), &mut parameters);
        let status = self.answer.wait(status, None);
        if status != SUCCESS {
            self.set(State::Paused);
            say(
                c"NDIS: la tarjeta no se ha puesto en marcha: 0x%08X.\n",
                status,
            );
            return Err(status);
        }
        self.choose_offloads();
        let lookahead = general.mtu.to_ne_bytes();
        self.request(oid::LOOKAHEAD, &lookahead).ok();
        self.choose_filter(general)
            .inspect_err(|&error| say(c"NDIS: la tarjeta no acepta el filtro: 0x%08X.\n", error))
    }

    /// What it has to receive: everything of this machine, and of any group.
    unsafe fn choose_filter(&self, general: &General) -> Result {
        let wanted =
            filter::DIRECTED | filter::MULTICAST | filter::ALL_MULTICAST | filter::BROADCAST;
        let wanted = match general.filters & wanted {
            0 => wanted,
            known => known,
        };
        self.request(oid::FILTER, &wanted.to_ne_bytes())
    }

    /// The network does the sums itself and does not know of larger frames. Those that do not have
    /// what to turn off say that they do not know it.
    unsafe fn choose_offloads(&self) {
        /// `NDIS_OFFLOAD_PARAMETERS`, of the third version: a byte for each work. In all of them, 1
        /// is off and 0 leaves it as it is.
        #[repr(C)]
        struct Offloads {
            header: Header,
            /// Those of IPv4, TCP and UDP, and those of IPv6.
            sums: [u8; 5],
            old_large: u8,
            old_security: u8,
            large: [u8; 2],
            connections: [u8; 2],
            flags: u32,
            security: [u8; 2],
            joined: [u8; 2],
            tunnels: [u8; 2],
        }
        const SIZE: usize = core::mem::offset_of!(Offloads, tunnels) + 2;
        let offloads = Offloads {
            header: Header {
                kind: kind::DEFAULT,
                revision: 3,
                size: SIZE as u16,
            },
            sums: [1; 5],
            old_large: 1,
            old_security: 0,
            large: [1; 2],
            connections: [0; 2],
            flags: 0,
            security: [0; 2],
            joined: [1; 2],
            tunnels: [0; 2],
        };
        let bytes = core::slice::from_raw_parts((&raw const offloads).cast::<u8>(), SIZE);
        self.request(oid::OFFLOADS, bytes).ok();
    }

    /// From here on, it is the card of the network.
    unsafe fn join(&self, general: &General) -> Result {
        let [a, b, c, d, e, f, ..] = general.current;
        let status = WindrostAttachNetwork(&Card {
            size: size_of::<Card>() as u32,
            mac: [a, b, c, d, e, f],
            is_up: self.is_up.load(SeqCst).into(),
            context: self.handle(),
            send,
        });
        if status != SUCCESS {
            say(c"NDIS: la red ya usa otra tarjeta, y solo usa una.\n", 0);
            return Err(NOT_SUPPORTED);
        }
        self.is_joined.store(true, SeqCst);
        // It may have changed meanwhile.
        WindrostChangeNetworkLink(self.is_up.load(SeqCst).into());
        Ok(())
    }

    /// Out of the network, and with nothing left to do.
    unsafe fn pause(&self, reason: u32) {
        if !self.is(State::Running) {
            return;
        }
        if self.is_joined.swap(false, SeqCst) {
            WindrostDetachNetwork();
        }
        self.set(State::Paused);
        let mut parameters = Pause {
            header: Header::of::<Pause>(kind::DEFAULT, 1),
            flags: 0,
            reason,
        };
        if let Some(pause) = self.calls().pause {
            self.answer.prepare();
            let status = pause(self.context(), &mut parameters);
            self.answer.wait(status, None);
        }
        let left = self.sending.load(SeqCst);
        if left != 0 {
            say(c"NDIS: la tarjeta se ha quedado con %d tramas.\n", left);
        }
    }

    pub unsafe fn stop(&self, action: u32) {
        const HALTING: u32 = 1;
        if self.is(State::Off) {
            return;
        }
        IoUnregisterShutdownNotification(self.device);
        self.watch.stop();
        self.pause(HALTING);
        if let Some(halt) = self.calls().halt {
            halt(self.context(), action);
        }
        self.set(State::Off);
    }

    /// The computer is about to turn off.
    pub unsafe fn shut_down(&self) {
        const POWER_OFF: u32 = 0;
        if self.is(State::Off) {
            return;
        }
        self.watch.stop();
        if let Some(shutdown) = self.calls().shutdown {
            shutdown(self.context(), POWER_OFF);
        }
    }

    pub unsafe fn sleep(&self) {
        const LOW_POWER: u32 = 2;
        if self.is(State::Running) {
            self.watch.stop();
            self.pause(LOW_POWER);
            self.request(oid::POWER, &power::OFF.to_ne_bytes()).ok();
        }
    }

    pub unsafe fn wake(&self) {
        if !self.is(State::Paused) {
            return;
        }
        let Some(general) = self.general.get() else {
            return;
        };
        self.request(oid::POWER, &power::ON.to_ne_bytes()).ok();
        let result = self.resume(&general).and_then(|()| self.join(&general));
        if result.is_err() {
            self.pause(LOW);
            return;
        }
        let seconds = self.registration.get().map_or(0, |one| one.hang_seconds);
        self.watch.start(seconds);
    }

    pub unsafe fn tell(&self, event: u32) {
        let Some(call) = self.calls().event.filter(|_| !self.is(State::Off)) else {
            return;
        };
        call(
            self.context(),
            &mut PnpEvent {
                header: Header::of::<PnpEvent>(kind::DEFAULT, 1),
                port: 0,
                event,
                data: null_mut(),
                size: 0,
                reserved: [0; 16],
            },
        );
    }

    /// Changes something of the card.
    unsafe fn request(&self, which: u32, data: &[u8]) -> Result {
        const SET: u32 = 1;
        let Some(request) = self.calls().request else {
            return Err(NOT_SUPPORTED);
        };
        let mut buffer = data.to_vec();
        let asked = Box::into_raw(Box::new(Asked {
            oid: Oid {
                header: Header {
                    kind: kind::OID,
                    revision: 1,
                    size: Oid::FIRST_SIZE,
                },
                kind: SET,
                port: 0,
                timeout: 0,
                id: 0,
                handle: null_mut(),
                oid: which,
                buffer: buffer.as_mut_ptr().cast(),
                length: buffer.len() as u32,
                done: 0,
                needed: 0,
                others: [0; 3],
                reserved: [0; 20],
                rest: [0; 24],
            },
            answer: Answer::new(),
            _buffer: buffer,
        }));
        (*asked).answer.prepare();
        Event::wait(self.turn.get(), None);
        let status = request(self.context(), asked.cast());
        let status = (*asked).answer.wait(status, Some(PATIENCE));
        Event::set(self.turn.get());
        if status == PENDING {
            // It still has it, so its memory stays.
            say(c"NDIS: la tarjeta no contesta a 0x%08X.\n", which as i32);
            return Err(TIMEOUT);
        }
        drop(Box::from_raw(asked));
        match status {
            SUCCESS => Ok(()),
            error => Err(error),
        }
    }

    fn change_link(&self, is_up: bool) {
        self.is_up.store(is_up, SeqCst);
        if self.is_joined.load(SeqCst) {
            // SAFETY: it can be called from anywhere.
            unsafe { WindrostChangeNetworkLink(is_up.into()) };
        }
    }
}

/// `NdisPauseLowPower`.
const LOW: u32 = 2;
/// `IF_TYPE_ETHERNET_CSMACD`.
const ETHERNET: u16 = 6;

impl Oid {
    /// That of the first version.
    const FIRST_SIZE: u16 = 236;
}

/// What a request is for us.
#[repr(C)]
struct Asked {
    oid: Oid,
    answer: Answer,
    _buffer: Vec<u8>,
}

/// So that whoever only looks at whether it is an error understands it.
fn as_error(status: i32) -> i32 {
    match status {
        error if error < 0 => error,
        _ => UNSUCCESSFUL,
    }
}

fn say(text: &core::ffi::CStr, value: i32) {
    // SAFETY: each text only asks for that number.
    unsafe { DbgPrint(text.as_ptr(), value) };
}

// What the driver says of its card.

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMSetMiniportAttributes(
    adapter: *mut Adapter,
    attributes: *const Header,
) -> i32 {
    let adapter = &*adapter;
    match (*attributes).kind {
        kind::REGISTRATION => adapter.registration.set(Some(read(attributes.cast()))),
        kind::GENERAL => adapter.general.set(Some(read(attributes.cast()))),
        kind::ADD_DEVICE => {
            let own = read(attributes.cast::<AddAttributes>());
            adapter.add_context.set(own.context);
        }
        // What the card could do for the network, which is not used.
        _ => {}
    }
    SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMGetDeviceProperty(
    adapter: *mut Adapter,
    bus: *mut *mut Device,
    device: *mut *mut Device,
    below: *mut *mut Device,
    raw: *mut *const u32,
    translated: *mut *const u32,
) {
    let adapter = &*adapter;
    for (target, one) in [
        (bus, adapter.bus),
        (device, adapter.device),
        (below, adapter.below),
    ] {
        if !target.is_null() {
            *target = one;
        }
    }
    let all = &*adapter.resources.get();
    let list = match all.is_empty() {
        true => core::ptr::null(),
        false => all.as_ptr(),
    };
    for target in [raw, translated] {
        if !target.is_null() {
            *target = list;
        }
    }
}

/// Only the changes of the cable matter here.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMIndicateStatusEx(
    adapter: *mut Adapter,
    indication: *const Indication,
) {
    /// The header of `NDIS_LINK_STATE`, and whether it is connected.
    const LINK: u32 = 8;
    let own = &*indication;
    match own.code {
        status::LINK_STATE if own.size >= LINK => {
            let state = own.buffer.cast::<u32>().add(1).read_unaligned();
            (*adapter).change_link(state != DISCONNECTED);
        }
        status::MEDIA_CONNECT => (*adapter).change_link(true),
        status::MEDIA_DISCONNECT => (*adapter).change_link(false),
        _ => {}
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMPauseComplete(adapter: *mut Adapter) {
    (*adapter).answer.give(SUCCESS);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMRestartComplete(adapter: *mut Adapter, status: i32) {
    (*adapter).answer.give(status);
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMOidRequestComplete(
    _: *mut Adapter,
    request: *mut Oid,
    status: i32,
) {
    // Only those of `request` are asked.
    (*request.cast::<Asked>()).answer.give(status);
}

#[unsafe(no_mangle)]
pub extern "win64" fn NdisMDirectOidRequestComplete(_: *mut Adapter, _: *mut Oid, _: i32) {}

/// The driver cannot go on with its card. It stays as it is until someone disables it.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMRemoveMiniport(adapter: *mut Adapter) -> i32 {
    say(c"NDIS: el controlador da su tarjeta por perdida.\n", 0);
    (*adapter).change_link(false);
    SUCCESS
}

// Frames.

fn level() -> u32 {
    // SAFETY: it only reads it.
    match unsafe { KeGetCurrentIrql() } {
        DISPATCH => AT_DISPATCH,
        _ => 0,
    }
}

/// The network calls it, one at a time.
unsafe extern "win64" fn send(adapter: *mut c_void, data: *const u8, size: u32) {
    let adapter = &*adapter.cast::<Adapter>();
    let Some(general) = adapter.general.get() else {
        return;
    };
    let Some(send) = adapter.calls().send else {
        return;
    };
    if !adapter.is(State::Running) || adapter.sending.load(SeqCst) >= SENDING {
        return;
    }
    let frame = core::slice::from_raw_parts(data, size as usize);
    let list = List::of_frame(adapter.source(), &general, frame);
    if !list.is_null() {
        adapter.sending.fetch_add(1, SeqCst);
        send(adapter.context(), list, 0, level());
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMSendNetBufferListsComplete(
    adapter: *mut Adapter,
    mut list: *mut List,
    _flags: u32,
) {
    while !list.is_null() {
        let next = (*list).next;
        // The others are not of anyone here.
        if (*list).source == (*adapter).source() {
            crate::buffers::NdisFreeNetBufferList(list);
            (*adapter).sending.fetch_sub(1, SeqCst);
        }
        list = next;
    }
}

/// They are copied, and go back to the driver at once.
#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMIndicateReceiveNetBufferLists(
    adapter: *mut Adapter,
    lists: *mut List,
    _port: u32,
    _count: u32,
    flags: u32,
) {
    /// The driver keeps them.
    const RESOURCES: u32 = 2;
    let adapter = &*adapter;
    if adapter.is_joined.load(SeqCst) {
        let mut pieces = Vec::new();
        let mut list = lists;
        while !list.is_null() {
            let mut buffer = (*list).first;
            while !buffer.is_null() {
                pieces.clear();
                if Buffer::pieces(buffer, &mut pieces).is_some() {
                    WindrostReceiveNetwork(pieces.as_ptr(), pieces.len() as u32);
                }
                buffer = (*buffer).next;
            }
            list = (*list).next;
        }
    }
    if flags & RESOURCES == 0
        && let Some(give_back) = adapter.calls().give_back
    {
        give_back(adapter.context(), lists, level());
    }
}

// The card may stop working, and the driver knows it: it is asked every so often.

struct Watch {
    timer: UnsafeCell<Timer>,
    dpc: UnsafeCell<Dpc>,
    is_on: AtomicBool,
    is_busy: AtomicBool,
}

impl Watch {
    const fn new() -> Self {
        Self {
            timer: UnsafeCell::new(Timer::NEW),
            dpc: UnsafeCell::new(Dpc::NEW),
            is_on: AtomicBool::new(false),
            is_busy: AtomicBool::new(false),
        }
    }

    unsafe fn prepare(&self, adapter: *mut Adapter) {
        unsafe extern "win64" fn fire(
            _: *mut Dpc,
            adapter: *mut c_void,
            _: *mut c_void,
            _: *mut c_void,
        ) {
            let adapter = adapter.cast::<Adapter>();
            let own = &(*adapter).watch;
            if own.is_on.load(SeqCst) && !own.is_busy.swap(true, SeqCst) {
                later::run(move || {
                    (*adapter).look();
                    (*adapter).watch.is_busy.store(false, SeqCst);
                });
            }
        }
        KeInitializeTimer(self.timer.get());
        KeInitializeDpc(self.dpc.get(), fire, adapter.cast());
    }

    /// Zero is for what Microsoft says.
    unsafe fn start(&self, seconds: u32) {
        const USUAL: u32 = 2;
        let seconds = if seconds == 0 { USUAL } else { seconds };
        self.is_on.store(true, SeqCst);
        let due = -10_000_000 * i64::from(seconds);
        let period = seconds.saturating_mul(1000) as i32;
        KeSetTimerEx(self.timer.get(), due, period, self.dpc.get());
    }

    /// When it returns, nobody is asking.
    unsafe fn stop(&self) {
        const MOMENT: i64 = -10 * 10_000;
        self.is_on.store(false, SeqCst);
        KeCancelTimer(self.timer.get());
        KeFlushQueuedDpcs();
        while self.is_busy.load(SeqCst) {
            KeDelayExecutionThread(0, 0, &MOMENT);
        }
    }
}

impl Adapter {
    unsafe fn look(&self) {
        let (Some(is_hung), Some(reset)) = (self.calls().is_hung, self.calls().reset) else {
            return;
        };
        if !self.is(State::Running) || is_hung(self.context()) == 0 {
            return;
        }
        say(c"NDIS: la tarjeta se ha quedado parada: se reinicia.\n", 0);
        let mut has_forgotten = 0;
        self.answer.prepare();
        let status = reset(self.context(), &mut has_forgotten);
        let status = self.answer.wait(status, Some(PATIENCE));
        if status != SUCCESS {
            say(c"NDIS: no ha podido: 0x%08X.\n", status);
        } else if let Some(general) = self.general.get() {
            self.choose_filter(&general).ok();
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "win64" fn NdisMResetComplete(adapter: *mut Adapter, status: i32, _: u8) {
    (*adapter).answer.give(status);
}
