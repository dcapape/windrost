//! The memory that the devices reach on their own: that which they share with the driver, and that of
//! the requests, piece by piece.

use crate::device::{self, Own as Device};
use crate::nt::{self, *};
use crate::object::{self, Body, Handle, Kind, Settings, body};
use crate::request::{self, Request};
use core::cell::Cell;
use core::ffi::c_void;
use core::ptr::null_mut;

/// `WDF_DMA_PROFILE`.
mod profile {
    pub const PACKET: u32 = 1;
    pub const SCATTERED: u32 = 2;
    pub const PACKET_64: u32 = 3;
    pub const SCATTERED_64: u32 = 4;
    pub const SCATTERED_DUPLEX: u32 = 5;
    pub const SCATTERED_64_DUPLEX: u32 = 6;
}

type Change = unsafe extern "win64" fn(Handle) -> i32;

/// `WDF_DMA_ENABLER_CONFIG`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Config {
    size: u32,
    profile: u32,
    maximum: usize,
    fill: Option<Change>,
    flush: Option<Change>,
    disable: Option<Change>,
    enable: Option<Change>,
    start: Option<Change>,
    stop: Option<Change>,
    width: u32,
    version: u32,
    flags: u32,
}

struct Enabler {
    config: Config,
    device: Handle,
    adapter: *mut Adapter,
    /// How many pieces the device admits. Zero, all of them.
    pieces: Cell<usize>,
    is_on: Cell<bool>,
}

impl Body for Enabler {
    const KIND: Kind = Kind::DmaEnabler;
}

impl Drop for Enabler {
    fn drop(&mut self) {
        // SAFETY: its buffers and its transactions are below it, and have already gone.
        unsafe { ((*(*self.adapter).operations).put)(self.adapter) };
    }
}

pub unsafe extern "win64" fn create(
    _: Handle,
    device: Handle,
    config: *const Config,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    /// `PCIBus`.
    const PCI: u32 = 5;
    let config = object::read(config);
    let is_64_bit = match config.profile {
        profile::PACKET | profile::SCATTERED | profile::SCATTERED_DUPLEX => false,
        profile::PACKET_64 | profile::SCATTERED_64 | profile::SCATTERED_64_DUPLEX => true,
        _ => return NOT_SUPPORTED,
    };
    if config.maximum == 0 {
        return INVALID_PARAMETER;
    }
    let description = Description {
        version: 1,
        is_master: 1,
        scatters: 1,
        is_32_bit: 1,
        is_64_bit: is_64_bit.into(),
        interface: PCI,
        maximum: u32::try_from(config.maximum).unwrap_or(u32::MAX),
        ..Description::default()
    };
    let owner = body::<Device>(device);
    let mut registers = 0;
    let adapter = IoGetDmaAdapter(owner.bus, &description, &mut registers);
    if adapter.is_null() {
        return INSUFFICIENT_RESOURCES;
    }
    let own = Enabler {
        config,
        device,
        adapter,
        pieces: Cell::new(0),
        is_on: Cell::new(false),
    };
    let enabler = match object::create_under(device, settings, own) {
        Ok(enabler) => enabler,
        Err(error) => return error,
    };
    *result = enabler;
    if owner.phase.is_on() {
        return turn(enabler, true).err().unwrap_or(SUCCESS);
    }
    SUCCESS
}

unsafe fn turn(enabler: Handle, is_on: bool) -> Result {
    let own = body::<Enabler>(enabler);
    if own.is_on.replace(is_on) == is_on {
        return Ok(());
    }
    let config = &own.config;
    let calls = if is_on {
        [config.fill, config.enable, config.start]
    } else {
        [config.stop, config.disable, config.flush]
    };
    for call in calls.into_iter().flatten() {
        check(call(enabler))?;
    }
    Ok(())
}

pub unsafe fn turn_all(device: Handle, is_on: bool) -> Result {
    for enabler in object::children(device, Kind::DmaEnabler) {
        turn(enabler, is_on)?;
    }
    Ok(())
}

pub unsafe extern "win64" fn get_maximum(_: Handle, enabler: Handle) -> usize {
    body::<Enabler>(enabler).config.maximum
}

/// `WDF_DMA_ENABLER_UNLIMITED_FRAGMENTS`.
const WITHOUT_LIMIT: usize = 0xFFFF_FFFF;

pub unsafe extern "win64" fn get_pieces(_: Handle, enabler: Handle) -> usize {
    match body::<Enabler>(enabler).pieces.get() {
        0 => WITHOUT_LIMIT,
        count => count,
    }
}

pub unsafe extern "win64" fn set_pieces(_: Handle, enabler: Handle, count: usize) {
    let count = if count == WITHOUT_LIMIT { 0 } else { count };
    body::<Enabler>(enabler).pieces.set(count);
}

pub unsafe extern "win64" fn get_adapter(_: Handle, enabler: Handle, _: u32) -> *mut Adapter {
    body::<Enabler>(enabler).adapter
}

// `WDFCOMMONBUFFER`.

struct Common {
    adapter: *mut Adapter,
    /// How it was asked for.
    whole: (*mut u8, u64, u32),
    /// Where it is aligned.
    address: *mut u8,
    place: u64,
    size: usize,
}

impl Body for Common {
    const KIND: Kind = Kind::CommonBuffer;
}

impl Drop for Common {
    fn drop(&mut self) {
        let (address, place, size) = self.whole;
        // SAFETY: nobody has it any more, and its enabler goes later.
        unsafe { ((*(*self.adapter).operations).free)(self.adapter, size, place, address, 1) };
    }
}

pub unsafe extern "win64" fn create_common(
    globals: Handle,
    enabler: Handle,
    size: usize,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let device = body::<Enabler>(enabler).device;
    let alignment = (*body::<Device>(device).object).alignment;
    create_common_with(globals, enabler, size, &[8, alignment], settings, result)
}

pub unsafe extern "win64" fn create_common_with(
    _: Handle,
    enabler: Handle,
    size: usize,
    config: *const [u32; 2],
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    /// The kernel gives whole pages.
    const PAGE: u64 = 0x1000;
    let own = body::<Enabler>(enabler);
    // As `FILE_BYTE_ALIGNMENT` and the others: one less.
    let mask = u64::from((*config)[1]);
    if size == 0 || !(mask + 1).is_power_of_two() {
        return INVALID_PARAMETER;
    }
    let extra = if mask >= PAGE { mask as usize } else { 0 };
    let Ok(whole) = u32::try_from(size + extra) else {
        return INSUFFICIENT_RESOURCES;
    };
    let mut place = 0;
    let allocate = (*(*own.adapter).operations).allocate;
    let address = allocate(own.adapter, whole, &mut place, 1);
    if address.is_null() {
        return INSUFFICIENT_RESOURCES;
    }
    let aligned = (place + mask) & !mask;
    let common = Common {
        adapter: own.adapter,
        whole: (address, place, whole),
        address: address.add((aligned - place) as usize),
        place: aligned,
        size,
    };
    match object::create_under(enabler, settings, common) {
        Ok(common) => {
            *result = common;
            SUCCESS
        }
        Err(error) => error,
    }
}

pub unsafe extern "win64" fn common_address(_: Handle, common: Handle) -> *mut u8 {
    body::<Common>(common).address
}

pub unsafe extern "win64" fn common_place(_: Handle, common: Handle) -> u64 {
    body::<Common>(common).place
}

pub unsafe extern "win64" fn common_size(_: Handle, common: Handle) -> usize {
    body::<Common>(common).size
}

// `WDFDMATRANSACTION`.

type Program = unsafe extern "win64" fn(Handle, Handle, *mut c_void, u32, *mut Pieces) -> u8;

struct Transaction {
    enabler: Handle,
    request: Cell<Handle>,
    program: Cell<Option<Program>>,
    context: Cell<*mut c_void>,
    is_to_device: Cell<bool>,
    mdl: Cell<*mut Mdl>,
    address: Cell<*mut u8>,
    length: Cell<usize>,
    /// What has already been moved.
    done: Cell<usize>,
    /// What is being moved now.
    current: Cell<usize>,
    maximum: Cell<usize>,
    only_once: Cell<bool>,
    pieces: Cell<*mut Pieces>,
}

impl Body for Transaction {
    const KIND: Kind = Kind::Transaction;

    unsafe fn dispose(&self, _: Handle) {
        self.gather();
        self.forget();
    }
}

pub unsafe extern "win64" fn create_transaction(
    _: Handle,
    enabler: Handle,
    settings: *const Settings,
    result: *mut Handle,
) -> i32 {
    let own = Transaction {
        enabler,
        request: Cell::new(null_mut()),
        program: Cell::new(None),
        context: Cell::new(null_mut()),
        is_to_device: Cell::new(false),
        mdl: Cell::new(null_mut()),
        address: Cell::new(null_mut()),
        length: Cell::new(0),
        done: Cell::new(0),
        current: Cell::new(0),
        maximum: Cell::new(body::<Enabler>(enabler).config.maximum),
        only_once: Cell::new(false),
        pieces: Cell::new(null_mut()),
    };
    match object::create_under(enabler, settings, own) {
        Ok(transaction) => {
            *result = transaction;
            SUCCESS
        }
        Err(error) => error,
    }
}

impl Transaction {
    unsafe fn gather(&self) {
        let pieces = self.pieces.replace(null_mut());
        if pieces.is_null() {
            return;
        }
        let adapter = body::<Enabler>(self.enabler).adapter;
        let irql = KfRaiseIrql(DISPATCH);
        ((*(*adapter).operations).gather)(adapter, pieces, self.is_to_device.get().into());
        KeLowerIrql(irql);
    }

    unsafe fn forget(&self) {
        self.program.set(None);
        self.mdl.set(null_mut());
        let request = self.request.replace(null_mut());
        if !request.is_null() {
            object::leave(request);
        }
    }

    unsafe fn begin(
        &self,
        program: Option<Program>,
        direction: u32,
        mdl: *mut Mdl,
        address: *mut u8,
        length: usize,
    ) -> i32 {
        if self.program.get().is_some() {
            return INVALID_DEVICE_REQUEST;
        }
        if program.is_none() || mdl.is_null() || length == 0 {
            return INVALID_PARAMETER;
        }
        if self.only_once.get() && length > self.step(address, usize::MAX) {
            return WDF_TOO_FRAGMENTED;
        }
        self.program.set(program);
        self.is_to_device.set(direction != 0);
        self.mdl.set(mdl);
        self.address.set(address);
        self.length.set(length);
        self.done.set(0);
        self.current.set(0);
        SUCCESS
    }

    /// How much goes at once from that place.
    unsafe fn step(&self, address: *mut u8, left: usize) -> usize {
        const PAGE: usize = 0x1000;
        let enabler = body::<Enabler>(self.enabler);
        let pieces = match enabler.config.profile {
            profile::PACKET | profile::PACKET_64 => 1,
            _ => enabler.pieces.get(),
        };
        let maximum = left.min(self.maximum.get()).min(enabler.config.maximum);
        if pieces == 0 {
            return maximum;
        }
        // At worst, each page is a piece.
        maximum.min(pieces.saturating_mul(PAGE) - address as usize % PAGE)
    }

    unsafe fn next(&self, own: Handle) -> i32 {
        unsafe extern "win64" fn scattered(
            _: *mut nt::Device,
            _: *mut Irp,
            pieces: *mut Pieces,
            transaction: *mut c_void,
        ) {
            let transaction: Handle = transaction.cast();
            let own = body::<Transaction>(transaction);
            own.pieces.set(pieces);
            if let Some(program) = own.program.get() {
                let device = body::<Enabler>(own.enabler).device;
                let direction = own.is_to_device.get().into();
                program(transaction, device, own.context.get(), direction, pieces);
            }
            object::leave(transaction);
        }
        let enabler = body::<Enabler>(self.enabler);
        let address = self.address.get().add(self.done.get());
        let length = self.step(address, self.length.get() - self.done.get());
        self.current.set(length);
        object::refer(own);
        let irql = KfRaiseIrql(DISPATCH);
        let status = ((*(*enabler.adapter).operations).scatter)(
            enabler.adapter,
            body::<Device>(enabler.device).object,
            self.mdl.get(),
            address,
            length as u32,
            scattered,
            own.cast(),
            self.is_to_device.get().into(),
        );
        KeLowerIrql(irql);
        if !is_good(status) {
            self.current.set(0);
            object::leave(own);
        }
        status
    }

    /// What was asked has been moved, or only that. Whether it has ended.
    unsafe fn moved(&self, own: Handle, count: usize, is_last: bool, status: *mut i32) -> bool {
        self.gather();
        self.done
            .set(self.done.get() + count.min(self.current.get()));
        self.current.set(0);
        let result = if is_last || self.done.get() >= self.length.get() {
            SUCCESS
        } else {
            match self.next(own) {
                error if !is_good(error) => error,
                _ => MORE_PROCESSING_REQUIRED,
            }
        };
        if !status.is_null() {
            *status = result;
        }
        result != MORE_PROCESSING_REQUIRED
    }
}

const DISPATCH: u8 = 2;
const WDF_TOO_FRAGMENTED: i32 = 0xC020_020A_u32 as i32;

pub unsafe extern "win64" fn begin(
    _: Handle,
    transaction: Handle,
    program: Option<Program>,
    direction: u32,
    mdl: *mut Mdl,
    address: *mut u8,
    length: usize,
) -> i32 {
    body::<Transaction>(transaction).begin(program, direction, mdl, address, length)
}

pub unsafe extern "win64" fn begin_at(
    globals: Handle,
    transaction: Handle,
    program: Option<Program>,
    direction: u32,
    mdl: *mut Mdl,
    offset: usize,
    length: usize,
) -> i32 {
    if mdl.is_null() {
        return INVALID_PARAMETER;
    }
    let address = Mdl::address(mdl).add(offset);
    begin(
        globals,
        transaction,
        program,
        direction,
        mdl,
        address,
        length,
    )
}

pub unsafe extern "win64" fn begin_request(
    globals: Handle,
    transaction: Handle,
    request: Handle,
    program: Option<Program>,
    direction: u32,
) -> i32 {
    let mut mdl = null_mut();
    // In the orders that are not copied, what goes to the device is also in the second buffer.
    let parameters = request::Parameters::of(body::<Request>(request).irp());
    let is_order = parameters.kind == major::CONTROL.into()
        || parameters.kind == major::INTERNAL_CONTROL.into();
    let is_direct = is_order && matches!(parameters.values[2] & 3, 1 | 2);
    let found = if direction != 0 && !is_direct {
        request::input_mdl(globals, request, &mut mdl)
    } else {
        request::output_mdl(globals, request, &mut mdl)
    };
    if !is_good(found) {
        return found;
    }
    if mdl.is_null() {
        return INVALID_DEVICE_REQUEST;
    }
    let (address, length) = (Mdl::address(mdl), (*mdl).byte_count as usize);
    let status = begin(
        globals,
        transaction,
        program,
        direction,
        mdl,
        address,
        length,
    );
    if is_good(status) {
        body::<Request>(request);
        object::refer(request);
        body::<Transaction>(transaction).request.set(request);
    }
    status
}

pub unsafe extern "win64" fn execute(_: Handle, transaction: Handle, context: *mut c_void) -> i32 {
    let own = body::<Transaction>(transaction);
    if own.program.get().is_none() || own.current.get() != 0 {
        return INVALID_DEVICE_REQUEST;
    }
    own.context.set(context);
    own.next(transaction)
}

pub unsafe extern "win64" fn release(_: Handle, transaction: Handle) -> i32 {
    let own = body::<Transaction>(transaction);
    own.gather();
    own.forget();
    own.current.set(0);
    SUCCESS
}

pub unsafe extern "win64" fn completed(_: Handle, transaction: Handle, status: *mut i32) -> u8 {
    let own = body::<Transaction>(transaction);
    own.moved(transaction, own.current.get(), false, status)
        .into()
}

pub unsafe extern "win64" fn completed_with(
    _: Handle,
    transaction: Handle,
    count: usize,
    status: *mut i32,
) -> u8 {
    body::<Transaction>(transaction)
        .moved(transaction, count, false, status)
        .into()
}

pub unsafe extern "win64" fn completed_last(
    _: Handle,
    transaction: Handle,
    count: usize,
    status: *mut i32,
) -> u8 {
    body::<Transaction>(transaction)
        .moved(transaction, count, true, status)
        .into()
}

pub unsafe extern "win64" fn get_done(_: Handle, transaction: Handle) -> usize {
    body::<Transaction>(transaction).done.get()
}

pub unsafe extern "win64" fn get_current(_: Handle, transaction: Handle) -> usize {
    body::<Transaction>(transaction).current.get()
}

pub unsafe extern "win64" fn set_maximum(_: Handle, transaction: Handle, maximum: usize) {
    body::<Transaction>(transaction).maximum.set(maximum);
}

pub unsafe extern "win64" fn set_only_once(_: Handle, transaction: Handle, is_once: u8) {
    body::<Transaction>(transaction).only_once.set(is_once != 0);
}

pub unsafe extern "win64" fn get_request(_: Handle, transaction: Handle) -> Handle {
    body::<Transaction>(transaction).request.get()
}

pub unsafe extern "win64" fn get_device(_: Handle, transaction: Handle) -> Handle {
    device::owner(transaction)
}
