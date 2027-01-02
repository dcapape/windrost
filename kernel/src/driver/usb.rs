//! What the drivers of USB devices ask for: the requests called URB, as `usb.h`, `usbioctl.h` and
//! `usbbusif.h` of Microsoft's public driver kit describe them. Here they are understood and answered;
//! who does them is the thread of the ports (`usb::foreign`).

use super::io;
use super::layout::{Irp, Mdl, StackLocation};
use super::pnp;
use crate::arch::cpu;
use crate::usb::Port;
use ::usb::Speed;
use ::usb::configuration::{Way, settings};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::Status;

/// `USBD_STATUS`.
pub mod status {
    pub const SUCCESS: u32 = 0;
    pub const STALL_PID: u32 = 0xC000_0004;
    pub const BUFFER_OVERRUN: u32 = 0xC000_000C;
    pub const XACT_ERROR: u32 = 0xC000_0011;
    /// Nobody got to that packet.
    pub const NOT_ACCESSED: u32 = 0xC000_000F;
    pub const ENDPOINT_HALTED: u32 = 0xC000_0030;
    pub const INVALID_URB_FUNCTION: u32 = 0x8000_0200;
    pub const INVALID_PARAMETER: u32 = 0x8000_0300;
    pub const ERROR_BUSY: u32 = 0x8000_0400;
    pub const INVALID_PIPE_HANDLE: u32 = 0x8000_0600;
    pub const NO_BANDWIDTH: u32 = 0x8000_0700;
    pub const INTERNAL_HC_ERROR: u32 = 0x8000_0800;
    pub const ERROR_SHORT_TRANSFER: u32 = 0x8000_0900;
    pub const ALL_PACKETS_FAILED: u32 = 0xC000_0B00;
    pub const NOT_SUPPORTED: u32 = 0xC000_0E00;
    pub const INSUFFICIENT_RESOURCES: u32 = 0xC000_1000;
    pub const SET_CONFIG_FAILED: u32 = 0xC000_2000;
    pub const INTERFACE_NOT_FOUND: u32 = 0xC000_4000;
    pub const TIMEOUT: u32 = 0xC000_6000;
    pub const DEVICE_GONE: u32 = 0xC000_7000;
    pub const CANCELED: u32 = 0xC001_0000;
}

/// How the request that brings it ends.
fn status_of(status: u32) -> Status {
    match status {
        status::SUCCESS => Status::SUCCESS,
        status::CANCELED => Status::CANCELLED,
        status::DEVICE_GONE => Status::NO_SUCH_DEVICE,
        status::NOT_SUPPORTED => Status::NOT_SUPPORTED,
        status::INSUFFICIENT_RESOURCES | status::NO_BANDWIDTH => Status::INSUFFICIENT_RESOURCES,
        status::TIMEOUT => Status::IO_TIMEOUT,
        status::ERROR_BUSY => Status::DEVICE_BUSY,
        status::INVALID_URB_FUNCTION
        | status::INVALID_PARAMETER
        | status::INVALID_PIPE_HANDLE
        | status::INTERFACE_NOT_FOUND => Status::INVALID_PARAMETER,
        status::XACT_ERROR | status::BUFFER_OVERRUN | status::ERROR_SHORT_TRANSFER => {
            Status::DEVICE_DATA_ERROR
        }
        _ => Status::UNSUCCESSFUL,
    }
}

/// What is asked for.
#[derive(Clone, PartialEq, Debug)]
pub enum What {
    /// Through the control endpoint. The size is that of the data.
    Control([u8; 8]),
    /// Through the endpoint of that address.
    Transfer(u8),
    /// The same, a packet at each moment.
    Stream(u8),
    /// Each interface with the way in which it has to work.
    Configure(Vec<(u8, u8)>),
    Unconfigure,
    Choose(u8, u8),
    Abort(u8),
    /// Whether for the controller, and for the device.
    Restart(u8, [bool; 2]),
    Frame,
    Reset,
    Cycle,
}

/// `URB_FUNCTION_…`.
mod function {
    pub const SELECT_CONFIGURATION: u16 = 0x00;
    pub const SELECT_INTERFACE: u16 = 0x01;
    pub const ABORT_PIPE: u16 = 0x02;
    pub const FRAME_NUMBER: u16 = 0x07;
    pub const CONTROL: u16 = 0x08;
    pub const BULK_OR_INTERRUPT: u16 = 0x09;
    pub const ISOCHRONOUS: u16 = 0x0A;
    pub const GET_FROM_DEVICE: u16 = 0x0B;
    pub const SET_TO_DEVICE: u16 = 0x0C;
    pub const RESET_AND_CLEAR: u16 = 0x1E;
    pub const GET_CONFIGURATION: u16 = 0x26;
    pub const GET_INTERFACE: u16 = 0x27;
    pub const OF_WINDOWS: u16 = 0x2A;
    pub const RESET_PIPE: u16 = 0x30;
    pub const CLEAR_STALL: u16 = 0x31;
    pub const CONTROL_EX: u16 = 0x32;
    pub const WITH_MDLS: u16 = 0x37;
    pub const ISOCHRONOUS_WITH_MDLS: u16 = 0x38;
}

// Where each thing is in them.
const FUNCTION: usize = 2;
const STATUS: usize = 4;
/// Of those that move data. The handle of the endpoint is also in those that are about one.
const PIPE: usize = 24;
const FLAGS: usize = 32;
const SIZE: usize = 36;
const BUFFER: usize = 40;
const BUFFER_MDL: usize = 48;
/// What is different in each one of those of control.
const OWN: usize = 128;
/// Of those that choose.
const CONFIGURATION: usize = 24;
const CONFIGURATION_HANDLE: usize = 32;
const FIRST_INTERFACE: usize = 40;
const ONLY_INTERFACE: usize = 32;
const FRAME: usize = 24;
// Of those of fixed moments. Of each packet: where it is, how much there is and how it has ended.
const START_FRAME: usize = 128;
const PACKET_COUNT: usize = 132;
const ERROR_COUNT: usize = 136;
const PACKETS: usize = 140;
const EACH_PACKET: usize = 12;

// The handles say what they are of.
const OF_PIPE: u64 = 1 << 24;
const OF_INTERFACE: u64 = 2 << 24;
const OF_CONFIGURATION: u64 = 3 << 24;
const OF_CONTROL: u64 = 0;

/// The data, which can be in several pieces.
type Pieces = Vec<(u64, usize)>;

/// One of those requests, until it ends.
pub struct Request {
    irp: *mut Irp,
    /// Without one, it is not about data: it is a request about the port.
    urb: *mut u8,
    what: What,
    pieces: Pieces,
    size: usize,
    noted: usize,
}

// SAFETY: whoever has it is the only one that touches it until it ends.
unsafe impl Send for Request {}

unsafe fn get<T: Copy>(urb: *const u8, at: usize) -> T {
    unsafe { urb.add(at).cast::<T>().read_unaligned() }
}

unsafe fn put<T>(urb: *mut u8, at: usize, value: T) {
    unsafe { urb.add(at).cast::<T>().write_unaligned(value) };
}

impl Request {
    pub fn id(&self) -> usize {
        self.irp as usize
    }

    pub fn what(&self) -> &What {
        &self.what
    }

    /// How much is asked for.
    pub fn size(&self) -> usize {
        self.size
    }

    /// The first piece, which is the only one in those of control.
    pub fn data(&mut self) -> &mut [u8] {
        match self.pieces.first() {
            // SAFETY: the driver says that it is of that size, and it is not touched until this ends.
            Some(&(at, size)) => unsafe {
                core::slice::from_raw_parts_mut(at as *mut u8, size.min(self.size))
            },
            None => &mut [],
        }
    }

    fn each_piece(&self, from: usize, size: usize, mut action: impl FnMut(u64, usize, usize)) {
        let (mut at, end) = (0, from + size);
        for &(start, count) in &self.pieces {
            let (first, last) = (from.max(at), end.min(at + count));
            if first < last {
                action(start + (first - at) as u64, first - from, last - first);
            }
            at += count;
        }
    }

    pub fn write(&mut self, from: usize, data: &[u8]) {
        self.each_piece(from, data.len(), |at, first, count| {
            // SAFETY: as in `data`.
            unsafe { (at as *mut u8).copy_from_nonoverlapping(data[first..].as_ptr(), count) };
        });
    }

    pub fn read(&self, from: usize, data: &mut [u8]) {
        let size = data.len();
        self.each_piece(from, size, |at, first, count| {
            // SAFETY: as in `data`.
            unsafe {
                data[first..]
                    .as_mut_ptr()
                    .copy_from_nonoverlapping(at as *const u8, count)
            };
        });
    }

    /// Whether the device may send less than what is asked for.
    pub fn can_be_short(&self) -> bool {
        const SHORT_TRANSFER_OK: u32 = 2;
        // SAFETY: those that move data have it.
        unsafe { get::<u32>(self.urb, FLAGS) & SHORT_TRANSFER_OK != 0 }
    }

    // Of those of fixed moments.

    pub fn packet_count(&self) -> usize {
        // SAFETY: they have it, and it has been looked at that they fit (`packets_fit`).
        unsafe { get::<u32>(self.urb, PACKET_COUNT) as usize }
    }

    /// Where a packet is in the data, and how much fits.
    pub fn packet(&self, number: usize) -> (usize, usize) {
        // SAFETY: as above.
        let start = |one: usize| match one < self.packet_count() {
            true => unsafe { get::<u32>(self.urb, PACKETS + one * EACH_PACKET) as usize },
            false => self.size,
        };
        let at = start(number).min(self.size);
        (at, start(number + 1).min(self.size).saturating_sub(at))
    }

    pub fn end_packet(&mut self, number: usize, status: u32, moved: usize) {
        let at = PACKETS + number * EACH_PACKET;
        // SAFETY: as above.
        unsafe {
            put(self.urb, at + 4, moved as u32);
            put(self.urb, at + 8, status);
        }
    }

    pub fn note_errors(&mut self, count: usize) {
        // SAFETY: as above.
        unsafe { put(self.urb, ERROR_COUNT, count as u32) };
    }

    /// At which moment of the bus it starts, if it was left to choose.
    pub fn note_start(&mut self, frame: u32) {
        const AS_SOON_AS_POSSIBLE: u32 = 4;
        // SAFETY: as above.
        unsafe {
            if get::<u32>(self.urb, FLAGS) & AS_SOON_AS_POSSIBLE != 0 {
                put(self.urb, START_FRAME, frame);
            }
        }
    }

    /// How much there was when it ended while it was being cancelled.
    pub fn note(&mut self, moved: usize) {
        self.noted = moved;
    }

    pub fn noted(&self) -> usize {
        self.noted
    }

    /// From now on it can be cancelled. `false` if it already has been.
    pub fn hold(&self) -> bool {
        // SAFETY: the request lasts until it ends.
        unsafe { io::allow_cancel(self.irp, cancel) }
    }

    /// It can no longer be. `false` if someone is already doing it, who will say so to the port.
    pub fn take(&self) -> bool {
        // SAFETY: as above.
        unsafe { io::forbid_cancel(self.irp) }
    }

    /// The driver is told with a high priority, as in Windows.
    pub fn finish(self, status: u32, moved: usize) {
        // SAFETY: they last until the request ends, which is here.
        unsafe {
            if !self.urb.is_null() {
                put(self.urb, STATUS, status);
                let has_data = matches!(
                    self.what,
                    What::Control(_) | What::Transfer(_) | What::Stream(_)
                );
                if has_data && !is_feature(get(self.urb, FUNCTION)) {
                    put(self.urb, SIZE, moved as u32);
                }
            }
            (*self.irp).io_status.status = status_of(status);
            (*self.irp).io_status.information = 0;
            super::enter(|| {
                let before = super::dispatcher::raise_irql(cpu::DISPATCH_LEVEL.max(cpu::irql()));
                io::complete_request(self.irp, 0);
                super::dispatcher::lower_irql(before);
            });
        }
    }
}

/// Those do not have room for the size.
fn is_feature(function: u16) -> bool {
    matches!(function, 0x0D..=0x12 | 0x22 | 0x23)
}

unsafe extern "win64" fn cancel(device: *mut super::layout::DeviceObject, irp: *mut Irp) {
    let port = pnp::port(device);
    let id = irp as usize;
    // SAFETY: whoever cancels it brings the lock. Afterwards, it may no longer exist.
    unsafe { io::release_cancel_lock((*irp).cancel_irql) };
    if let Some(port) = port {
        port.cancel(id);
    }
}

/// Where the data is. `None` if there should be some and there is none.
unsafe fn pieces_of(urb: *const u8, size: usize, is_chained: bool) -> Option<Pieces> {
    unsafe {
        let buffer: u64 = get(urb, BUFFER);
        let mut mdl: *const Mdl = get(urb, BUFFER_MDL);
        if size == 0 {
            return Some(Vec::new());
        }
        if buffer != 0 && !is_chained {
            return Some(alloc::vec![(buffer, size)]);
        }
        let mut all = Vec::new();
        let mut left = size;
        while left > 0 {
            let one = mdl.as_ref().filter(|one| one.mapped != 0)?;
            let count = left.min(one.byte_count as usize);
            all.push((one.mapped, count));
            left -= count;
            mdl = one.next;
        }
        Some(all)
    }
}

/// A request through the control endpoint that is not written as such.
unsafe fn setup_of(urb: *const u8, function: u16, is_in: bool) -> Option<[u8; 8]> {
    const STANDARD: u8 = 0;
    const CLASS: u8 = 1 << 5;
    const VENDOR: u8 = 2 << 5;
    const TO_DEVICE: u8 = 0;
    const TO_INTERFACE: u8 = 1;
    const TO_ENDPOINT: u8 = 2;
    const TO_OTHER: u8 = 3;
    const IN: u8 = 0x80;
    let byte = |at: usize| unsafe { get::<u8>(urb, OWN + at) };
    let word = |at: usize| unsafe { get::<u16>(urb, OWN + at).to_le_bytes() };
    let whole = |kind: u8, request: u8, [a, b]: [u8; 2], [c, d]: [u8; 2]| {
        Some([kind, request, a, b, c, d, 0, 0])
    };
    let own = |kind: u8, target: u8| {
        let way = if is_in { IN } else { 0 };
        let reserved = byte(0) & 0x1C;
        whole(way | kind | target | reserved, byte(1), word(2), word(4))
    };
    let descriptor = |is_get: bool, target: u8| {
        let (way, request) = if is_get { (IN, 6) } else { (0, 7) };
        whole(
            way | STANDARD | target,
            request,
            [byte(2), byte(3)],
            word(4),
        )
    };
    let feature = |is_set: bool, target: u8| {
        let request = if is_set { 3 } else { 1 };
        whole(STANDARD | target, request, word(2), word(4))
    };
    let state = |target: u8| whole(IN | STANDARD | target, 0, [0; 2], word(4));
    match function {
        function::GET_FROM_DEVICE => descriptor(true, TO_DEVICE),
        function::SET_TO_DEVICE => descriptor(false, TO_DEVICE),
        0x0D => feature(true, TO_DEVICE),
        0x0E => feature(true, TO_INTERFACE),
        0x0F => feature(true, TO_ENDPOINT),
        0x10 => feature(false, TO_DEVICE),
        0x11 => feature(false, TO_INTERFACE),
        0x12 => feature(false, TO_ENDPOINT),
        0x13 => state(TO_DEVICE),
        0x14 => state(TO_INTERFACE),
        0x15 => state(TO_ENDPOINT),
        0x17 => own(VENDOR, TO_DEVICE),
        0x18 => own(VENDOR, TO_INTERFACE),
        0x19 => own(VENDOR, TO_ENDPOINT),
        0x1A => own(CLASS, TO_DEVICE),
        0x1B => own(CLASS, TO_INTERFACE),
        0x1C => own(CLASS, TO_ENDPOINT),
        0x1F => own(CLASS, TO_OTHER),
        0x20 => own(VENDOR, TO_OTHER),
        0x21 => state(TO_OTHER),
        0x22 => feature(false, TO_OTHER),
        0x23 => feature(true, TO_OTHER),
        0x24 => descriptor(true, TO_ENDPOINT),
        0x25 => descriptor(false, TO_ENDPOINT),
        function::GET_CONFIGURATION => whole(IN, 8, [0; 2], [0; 2]),
        function::GET_INTERFACE => whole(IN | TO_INTERFACE, 10, [0; 2], word(4)),
        0x28 => descriptor(true, TO_INTERFACE),
        0x29 => descriptor(false, TO_INTERFACE),
        _ => None,
    }
}

/// Whether all the packets that it says are in it.
unsafe fn packets_fit(urb: *const u8) -> bool {
    const MOST: usize = 1024;
    let (size, count) = unsafe { (get::<u16>(urb, 0), get::<u32>(urb, PACKET_COUNT) as usize) };
    (1..=MOST).contains(&count) && PACKETS + count * EACH_PACKET <= usize::from(size)
}

fn address_of(handle: u64) -> Result<u8, u32> {
    match handle & 0xFF00_0000 {
        OF_PIPE => Ok(handle as u8),
        _ => Err(status::INVALID_PIPE_HANDLE),
    }
}

/// What a URB asks for, and with what data.
unsafe fn understand(urb: *mut u8) -> Result<(What, Pieces, usize), u32> {
    const IN: u32 = 1;
    unsafe {
        let function: u16 = get(urb, FUNCTION);
        let alone = |what: What| Ok((what, Vec::new(), 0));
        let about = || address_of(get(urb, PIPE));
        let restart = |which| alone(What::Restart(about()?, which));
        match function {
            function::SELECT_CONFIGURATION => {
                if get::<u64>(urb, CONFIGURATION) == 0 {
                    return alone(What::Unconfigure);
                }
                return alone(What::Configure(chosen_in(urb)?));
            }
            function::SELECT_INTERFACE => {
                let one = urb.add(ONLY_INTERFACE);
                return alone(What::Choose(get(one, 2), get(one, 3)));
            }
            function::ABORT_PIPE => return alone(What::Abort(about()?)),
            function::RESET_AND_CLEAR => return restart([true, true]),
            function::RESET_PIPE => return restart([true, false]),
            function::CLEAR_STALL => return restart([false, true]),
            function::FRAME_NUMBER => {
                return Ok((What::Frame, alloc::vec![(urb as u64 + FRAME as u64, 4)], 4));
            }
            _ => {}
        }
        let size = match is_feature(function) {
            true => 0,
            false => get::<u32>(urb, SIZE) as usize,
        };
        let is_in = get::<u32>(urb, FLAGS) & IN != 0;
        let is_chained = [function::WITH_MDLS, function::ISOCHRONOUS_WITH_MDLS].contains(&function);
        let what = match function {
            function::ISOCHRONOUS | function::ISOCHRONOUS_WITH_MDLS => {
                if !packets_fit(urb) {
                    return Err(status::INVALID_PARAMETER);
                }
                What::Stream(about()?)
            }
            function::BULK_OR_INTERRUPT | function::WITH_MDLS => What::Transfer(about()?),
            function::CONTROL | function::CONTROL_EX => {
                const OF_ALL: u32 = 8;
                let handle: u64 = get(urb, PIPE);
                // That of an endpoint of control that is not the first one: nobody has them.
                if handle != OF_CONTROL && get::<u32>(urb, FLAGS) & OF_ALL == 0 {
                    return Err(status::INVALID_PIPE_HANDLE);
                }
                let setup: [u8; 8] = get(urb, OWN);
                if size > 0 && is_in != (setup[0] & 0x80 != 0) {
                    return Err(status::INVALID_PARAMETER);
                }
                What::Control(setup)
            }
            function::OF_WINDOWS => return Err(status::NOT_SUPPORTED),
            _ => match setup_of(urb, function, is_in) {
                Some(setup) => What::Control(setup),
                None => return Err(status::INVALID_URB_FUNCTION),
            },
        };
        let pieces = pieces_of(urb, size, is_chained).ok_or(status::INVALID_PARAMETER)?;
        Ok((what, pieces, size))
    }
}

/// The interfaces that come in one that chooses a configuration, one after another.
unsafe fn chosen_in(urb: *const u8) -> Result<Vec<(u8, u8)>, u32> {
    unsafe {
        let end = usize::from(get::<u16>(urb, 0));
        let mut at = FIRST_INTERFACE;
        let mut all = Vec::new();
        while at + 4 <= end {
            let size = usize::from(get::<u16>(urb, at));
            if size < 4 {
                break;
            }
            all.push((get(urb, at + 2), get(urb, at + 3)));
            at += size;
        }
        match all.is_empty() {
            true => Err(status::INVALID_PARAMETER),
            false => Ok(all),
        }
    }
}

/// Fills in what the driver wants to know of an interface: `USBD_INTERFACE_INFORMATION`. Returns
/// whether it exists, and its endpoints fit.
unsafe fn describe(port: &Port, one: *mut u8) -> bool {
    const PIPES: usize = 24;
    const EACH: usize = 24;
    /// The driver brings its own.
    const CHANGE_MAX_PACKET: u32 = 1;
    unsafe {
        let (size, interface, number) = (get::<u16>(one, 0), get(one, 2), get(one, 3));
        let mut all = settings(&port.configuration).into_iter();
        let Some(setting) = all.find(|one| (one.interface, one.number) == (interface, number))
        else {
            return false;
        };
        if usize::from(size) < PIPES + EACH * setting.points.len() {
            return false;
        }
        put(one, 4, setting.class);
        put(
            one,
            8,
            OF_INTERFACE | u64::from(interface) << 8 | u64::from(number),
        );
        put(one, 16, setting.points.len() as u32);
        for (at, point) in setting.points.iter().enumerate() {
            let pipe = one.add(PIPES + EACH * at);
            let way = match point.way {
                Way::Control => 0u32,
                Way::Isochronous => 1,
                Way::Bulk => 2,
                Way::Interrupt => 3,
            };
            if get::<u32>(pipe, 20) & CHANGE_MAX_PACKET == 0 {
                // With those of each moment, which only the fast ones have.
                let load = match port.speed {
                    Speed::High | Speed::Super if point.way != Way::Bulk => point.load() as u16,
                    _ => point.size(),
                };
                put(pipe, 0, load);
            }
            put(pipe, 2, point.address);
            put(pipe, 3, point.interval);
            put(pipe, 4, way);
            put(
                pipe,
                8,
                OF_PIPE | u64::from(interface) << 8 | u64::from(point.address),
            );
        }
    }
    true
}

/// The same with all of those that a URB brings. It is done before asking for it: if the device
/// refuses, nobody looks at it.
unsafe fn fill_in(port: &Port, urb: *mut u8, what: &What) -> bool {
    unsafe {
        match what {
            What::Configure(chosen) => {
                let mut at = FIRST_INTERFACE;
                for _ in chosen {
                    if !describe(port, urb.add(at)) {
                        return false;
                    }
                    at += usize::from(get::<u16>(urb, at));
                }
                put(urb, CONFIGURATION_HANDLE, OF_CONFIGURATION | 1);
                true
            }
            What::Choose(..) => describe(port, urb.add(ONLY_INTERFACE)),
            _ => true,
        }
    }
}

/// `IRP_MJ_INTERNAL_DEVICE_CONTROL` of a USB device.
///
/// # Safety
/// The request must be valid, and for that port.
pub unsafe fn dispatch(port: &Arc<Port>, irp: *mut Irp) -> Status {
    const SUBMIT_URB: u32 = 0x22_0003;
    const RESET_PORT: u32 = 0x22_0007;
    const PORT_STATUS: u32 = 0x22_0013;
    const CYCLE_PORT: u32 = 0x22_001F;
    unsafe {
        let stack = (*irp).stack;
        let [first, _, code, _] = (*stack).parameters;
        let now = |status: Status| {
            (*irp).io_status.status = status;
            (*irp).io_status.information = 0;
            io::complete_request(irp, 0);
            status
        };
        let request = |urb: *mut u8, what: What, pieces: Pieces, size: usize| Request {
            irp,
            urb,
            what,
            pieces,
            size,
            noted: 0,
        };
        let request = match code as u32 {
            SUBMIT_URB => {
                let urb = first as *mut u8;
                if urb.is_null() {
                    return now(Status::INVALID_PARAMETER);
                }
                let understood = understand(urb).and_then(|(what, pieces, size)| {
                    match fill_in(port, urb, &what) {
                        true => Ok((what, pieces, size)),
                        false => Err(status::INTERFACE_NOT_FOUND),
                    }
                });
                match understood {
                    // Of a part of a device, the configuration is only its own.
                    Ok((what @ What::Control([0x80, 6, 0, 2, ..]), pieces, size))
                        if !port.is_whole() =>
                    {
                        let mut own = request(urb, what, pieces, size);
                        let count = size.min(port.configuration.len());
                        own.write(0, &port.configuration[..count]);
                        put(urb, SIZE, count as u32);
                        put(urb, STATUS, status::SUCCESS);
                        return now(Status::SUCCESS);
                    }
                    Ok((what, pieces, size)) => request(urb, what, pieces, size),
                    Err(status) => {
                        put(urb, STATUS, status);
                        return now(status_of(status));
                    }
                }
            }
            RESET_PORT => request(core::ptr::null_mut(), What::Reset, Vec::new(), 0),
            CYCLE_PORT => request(core::ptr::null_mut(), What::Cycle, Vec::new(), 0),
            PORT_STATUS => {
                /// Enabled and connected.
                const THERE: u32 = 3;
                if first == 0 {
                    return now(Status::INVALID_PARAMETER);
                }
                let state = if port.is_over() { 0 } else { THERE };
                (first as *mut u32).write(state);
                return now(Status::SUCCESS);
            }
            // Among others, to be told when it can sleep: they do not.
            _ => return now(Status::NOT_SUPPORTED),
        };
        (*stack).control |= StackLocation::PENDING;
        port.ask(request);
        Status::PENDING
    }
}

/// `USB_BUS_INTERFACE_USBDI_V1`. The first version lacks the last one.
#[repr(C)]
pub struct Functions {
    size: u16,
    version: u16,
    context: u64,
    refer: extern "win64" fn(u64),
    leave: extern "win64" fn(u64),
    version_of: unsafe extern "win64" fn(u64, *mut [u32; 2], *mut u32),
    time: unsafe extern "win64" fn(u64, *mut u32) -> Status,
    send: extern "win64" fn(u64, u64) -> Status,
    about: extern "win64" fn(u64, u32, u64, *mut u32, *mut u32) -> Status,
    is_fast: extern "win64" fn(u64) -> u8,
}

/// Gives it if it is what is asked for. `context`: the address of the object of the device.
///
/// # Safety
/// There has to be that room there.
pub unsafe fn give(
    port: &Port,
    context: u64,
    which: [u8; 16],
    [size, version]: [u16; 2],
    target: *mut Functions,
) -> bool {
    /// `USB_BUS_INTERFACE_USBDI_GUID`.
    const OF_BUS: [u8; 16] = [
        0x13, 0x6A, 0xA9, 0xB1, 0xE0, 0x3D, 0x74, 0x45, 0x9B, 0x01, 0xC0, 0x8F, 0xEA, 0xB3, 0x18,
        0xD6,
    ];
    let whole = size_of::<Functions>();
    let own = match version {
        0 => whole - 8,
        1 => whole,
        _ => return false,
    };
    if which != OF_BUS || usize::from(size) < own || port.is_over() {
        return false;
    }
    let all = Functions {
        size: own as u16,
        version,
        context,
        refer: pnp::nothing,
        leave: pnp::nothing,
        version_of,
        time,
        send,
        about,
        is_fast,
    };
    unsafe {
        target
            .cast::<u8>()
            .copy_from_nonoverlapping((&raw const all).cast(), own)
    };
    true
}

/// `USBD_VERSION_INFORMATION`: that of the interface, and the last one of USB that is known.
unsafe extern "win64" fn version_of(_context: u64, target: *mut [u32; 2], able: *mut u32) {
    unsafe {
        if !target.is_null() {
            *target = [0x600, 0x300];
        }
        if !able.is_null() {
            *able = 0;
        }
    }
}

/// The milliseconds, as the bus counts them.
unsafe extern "win64" fn time(_context: u64, target: *mut u32) -> Status {
    const UNITS: i64 = 10_000;
    if !target.is_null() {
        unsafe { *target = (crate::time::uptime() / UNITS) as u32 };
    }
    Status::SUCCESS
}

extern "win64" fn send(_context: u64, _urb: u64) -> Status {
    Status::NOT_SUPPORTED
}

extern "win64" fn about(
    _context: u64,
    _level: u32,
    _target: u64,
    _size: *mut u32,
    _needed: *mut u32,
) -> Status {
    Status::NOT_SUPPORTED
}

extern "win64" fn is_fast(context: u64) -> u8 {
    let port = pnp::port(context as *mut super::layout::DeviceObject);
    port.is_some_and(|port| matches!(port.speed, Speed::High | Speed::Super)) as u8
}
