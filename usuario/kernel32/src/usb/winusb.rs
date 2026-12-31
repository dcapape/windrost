//! `winusb`: the interfaces that say that programs use them on their own.

use super::ask;
use crate::link::DeviceIoControl;
use crate::overlapped::{GetOverlappedResult, Overlapped};
use crate::{Bool, GetLastError, SetLastError, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::collections::BTreeMap;
use alloc::vec::Vec;
use comun::usb::raw;
use comun::user::Lock;
use core::ptr::{null, null_mut};

/// Something that has been opened with `WinUsb_Initialize`.
struct Interface {
    device: u64,
    speed: u8,
    /// `USB_INTERFACE_DESCRIPTOR`.
    descriptor: [u8; 9],
    endpoints: Vec<Endpoint>,
}

#[derive(Clone)]
struct Endpoint {
    address: u8,
    /// `USBD_PIPE_TYPE`.
    kind: u8,
    packet: u16,
    interval: u8,
    /// What is waited for a transfer, in milliseconds.
    wait: u32,
    clears_stalls: bool,
    ends_with_short: bool,
    is_raw: bool,
}

const CONTROL_WAIT: u32 = 5000;

/// By their handle, with how much it is waited for those of control.
static OPEN: Lock<BTreeMap<u64, (Box<Interface>, u32)>> = Lock::new(BTreeMap::new());

fn with<T>(handle: u64, action: impl FnOnce(&mut Interface, &mut u32) -> T) -> Option<T> {
    let mut open = OPEN.lock();
    let found = open.get_mut(&handle);
    if found.is_none() {
        fail(error::INVALID_HANDLE);
    }
    found.map(|(one, wait)| action(one, wait))
}

fn endpoint(handle: u64, address: u8) -> Option<(u64, Endpoint)> {
    let found = with(handle, |one, _| {
        let own = one.endpoints.iter().find(|own| own.address == address);
        own.map(|own| (one.device, own.clone()))
    })?;
    if found.is_none() {
        fail(error::INVALID_PARAMETER);
    }
    found
}

/// The interface, with its first setting, from the whole configuration.
fn read(device: u64, speed: u8, number: u8, configuration: &[u8]) -> Option<Interface> {
    const INTERFACE: u8 = 4;
    const ENDPOINT: u8 = 5;
    let mut data = configuration;
    let mut found: Option<Interface> = None;
    let mut is_own = false;
    while let &[size, kind, ..] = data
        && size >= 2
    {
        let (one, rest) = data.split_at_checked(size.into())?;
        data = rest;
        if kind == INTERFACE
            && let Some(&descriptor) = one.first_chunk::<9>()
        {
            is_own = descriptor[2] == number && descriptor[3] == 0;
            if is_own {
                found = Some(Interface {
                    device,
                    speed,
                    descriptor,
                    endpoints: Vec::new(),
                });
            }
        }
        if kind == ENDPOINT
            && is_own
            && let &[_, _, address, attributes, low, high, interval, ..] = one
        {
            found.as_mut()?.endpoints.push(Endpoint {
                address,
                kind: attributes & 3,
                packet: u16::from_le_bytes([low, high]) & 0x7FF,
                interval,
                wait: 0,
                clears_stalls: false,
                ends_with_short: false,
                is_raw: false,
            });
        }
    }
    found
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_Initialize(device: u64, target: *mut u64) -> Bool {
    let mut data: Vec<u8> = alloc::vec![0; 2 + 0xFFFF];
    // SAFETY: the size is that of the data.
    let size = unsafe {
        let room = (data.as_mut_ptr(), data.len() as u32);
        ask(device, raw::ABOUT, (null(), 0), room)
    };
    let Some(size) = size else {
        return 0;
    };
    let found = match &data[..size as usize] {
        &[speed, number, ref configuration @ ..] => read(device, speed, number, configuration),
        _ => None,
    };
    let Some(found) = found else {
        return fail(error::INVALID_DATA);
    };
    let found = Box::new(found);
    let handle = &raw const *found as u64;
    OPEN.lock().insert(handle, (found, CONTROL_WAIT));
    // SAFETY: the caller guarantees it.
    unsafe { *target = handle };
    TRUE
}

#[unsafe(no_mangle)]
pub extern "system" fn WinUsb_Free(handle: u64) -> Bool {
    if with(handle, |_, _| ()).is_none() {
        return 0;
    }
    OPEN.lock().remove(&handle);
    TRUE
}

/// Each interface has its own device: there are none associated with it.
#[unsafe(no_mangle)]
pub extern "system" fn WinUsb_GetAssociatedInterface(
    handle: u64,
    _index: u8,
    _target: *mut u64,
) -> Bool {
    match with(handle, |_, _| ()) {
        Some(()) => fail(error::NO_MORE_ITEMS),
        None => 0,
    }
}

/// How fast it goes: `DEVICE_SPEED`.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_QueryDeviceInformation(
    handle: u64,
    what: u32,
    size: *mut u32,
    target: *mut u8,
) -> Bool {
    const SPEED: u32 = 1;
    let Some(speed) = with(handle, |one, _| one.speed) else {
        return 0;
    };
    if what != SPEED || unsafe { *size } == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        *size = 1;
        // Low, full and high: faster ones also say that they are high.
        *target = match speed {
            1 => 2,
            2 => 1,
            _ => 3,
        };
    }
    TRUE
}

// --- What it has ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_QueryInterfaceSettings(
    handle: u64,
    setting: u8,
    target: *mut [u8; 9],
) -> Bool {
    let Some(descriptor) = with(handle, |one, _| one.descriptor) else {
        return 0;
    };
    if setting != 0 {
        return fail(error::NO_MORE_ITEMS);
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = descriptor };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_GetCurrentAlternateSetting(
    handle: u64,
    target: *mut u8,
) -> Bool {
    if with(handle, |_, _| ()).is_none() {
        return 0;
    }
    // SAFETY: the caller guarantees it.
    unsafe { *target = 0 };
    TRUE
}

/// Only the first one is used.
#[unsafe(no_mangle)]
pub extern "system" fn WinUsb_SetCurrentAlternateSetting(handle: u64, setting: u8) -> Bool {
    match with(handle, |_, _| ()) {
        None => 0,
        Some(()) if setting != 0 => fail(error::NOT_SUPPORTED),
        Some(()) => TRUE,
    }
}

/// `WINUSB_PIPE_INFORMATION`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Pipe {
    kind: i32,
    address: u8,
    packet: u16,
    interval: u8,
}

#[repr(C)]
pub struct WidePipe {
    pipe: Pipe,
    each_interval: u32,
}

fn pipe(handle: u64, setting: u8, at: u8) -> Option<Pipe> {
    let found = with(handle, |one, _| one.endpoints.get(usize::from(at)).cloned())?;
    let Some(found) = found.filter(|_| setting == 0) else {
        fail(error::NO_MORE_ITEMS);
        return None;
    };
    Some(Pipe {
        kind: found.kind.into(),
        address: found.address,
        packet: found.packet,
        interval: found.interval,
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_QueryPipe(
    handle: u64,
    setting: u8,
    at: u8,
    target: *mut Pipe,
) -> Bool {
    let found = pipe(handle, setting, at);
    if let Some(found) = found {
        // SAFETY: the caller guarantees it.
        unsafe { *target = found };
    }
    found.is_some().into()
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_QueryPipeEx(
    handle: u64,
    setting: u8,
    at: u8,
    target: *mut WidePipe,
) -> Bool {
    const INTERRUPT: i32 = 3;
    let found = pipe(handle, setting, at);
    if let Some(pipe) = found {
        let each_interval = match pipe.kind {
            INTERRUPT => pipe.packet.into(),
            _ => 0,
        };
        // SAFETY: the caller guarantees it.
        unsafe {
            *target = WidePipe {
                pipe,
                each_interval,
            };
        }
    }
    found.is_some().into()
}

mod policy {
    pub const ENDS_WITH_SHORT: u32 = 1;
    pub const CLEARS_STALLS: u32 = 2;
    pub const WAIT: u32 = 3;
    pub const IGNORES_SHORT: u32 = 4;
    pub const ALLOWS_PARTIAL: u32 = 5;
    pub const FLUSHES: u32 = 6;
    pub const IS_RAW: u32 = 7;
    pub const LARGEST: u32 = 8;
    pub const RESETS_ON_RESUME: u32 = 9;
    /// Those of a yes or a no take up a byte.
    pub fn size(what: u32) -> u32 {
        if matches!(what, WAIT | LARGEST) { 4 } else { 1 }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_SetPipePolicy(
    handle: u64,
    address: u8,
    what: u32,
    size: u32,
    value: *const u8,
) -> Bool {
    if size < policy::size(what) || value.is_null() {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: it has that size.
    let value = match policy::size(what) {
        1 => unsafe { *value }.into(),
        _ => unsafe { value.cast::<u32>().read_unaligned() },
    };
    let set = with(handle, |one, control_wait| {
        if address == 0 {
            if what != policy::WAIT {
                return Err(error::INVALID_PARAMETER);
            }
            *control_wait = value;
            return Ok(());
        }
        let own = one.endpoints.iter_mut().find(|own| own.address == address);
        let own = own.ok_or(error::INVALID_PARAMETER)?;
        match what {
            policy::WAIT => own.wait = value,
            policy::CLEARS_STALLS => own.clears_stalls = value != 0,
            policy::ENDS_WITH_SHORT => own.ends_with_short = value != 0,
            policy::IS_RAW => own.is_raw = value != 0,
            // They are always as they start being in Windows.
            policy::ALLOWS_PARTIAL if value != 0 => {}
            policy::IGNORES_SHORT | policy::FLUSHES | policy::RESETS_ON_RESUME if value == 0 => {}
            policy::ALLOWS_PARTIAL
            | policy::IGNORES_SHORT
            | policy::FLUSHES
            | policy::RESETS_ON_RESUME => return Err(error::NOT_SUPPORTED),
            _ => return Err(error::INVALID_PARAMETER),
        }
        Ok(())
    });
    match set {
        None => 0,
        Some(Ok(())) => TRUE,
        Some(Err(error)) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_GetPipePolicy(
    handle: u64,
    address: u8,
    what: u32,
    size: *mut u32,
    target: *mut u8,
) -> Bool {
    const LARGEST: u32 = 0x20_0000;
    let value = if address == 0 {
        let wait = with(handle, |_, wait| *wait);
        let Some(wait) = wait else {
            return 0;
        };
        (what == policy::WAIT).then_some(wait)
    } else {
        let Some((_, own)) = endpoint(handle, address) else {
            return 0;
        };
        match what {
            policy::WAIT => Some(own.wait),
            policy::CLEARS_STALLS => Some(own.clears_stalls.into()),
            policy::ENDS_WITH_SHORT => Some(own.ends_with_short.into()),
            policy::IS_RAW => Some(own.is_raw.into()),
            policy::ALLOWS_PARTIAL => Some(1),
            policy::IGNORES_SHORT | policy::FLUSHES | policy::RESETS_ON_RESUME => Some(0),
            policy::LARGEST => Some(LARGEST),
            _ => None,
        }
    };
    let Some(value) = value else {
        return fail(error::INVALID_PARAMETER);
    };
    // SAFETY: the caller says how much fits.
    unsafe {
        let room = core::mem::replace(&mut *size, policy::size(what));
        if room < *size {
            return fail(error::INSUFFICIENT_BUFFER);
        }
        target.copy_from_nonoverlapping(value.to_le_bytes().as_ptr(), *size as usize);
    }
    TRUE
}

/// The computer does not turn off its ports.
#[unsafe(no_mangle)]
pub extern "system" fn WinUsb_SetPowerPolicy(
    handle: u64,
    _what: u32,
    _size: u32,
    _value: *const u8,
) -> Bool {
    with(handle, |_, _| ()).map_or(0, |()| fail(error::NOT_SUPPORTED))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_GetPowerPolicy(
    handle: u64,
    what: u32,
    size: *mut u32,
    target: *mut u8,
) -> Bool {
    const AUTO_SUSPEND: u32 = 0x81;
    if with(handle, |_, _| ()).is_none() {
        return 0;
    }
    if what != AUTO_SUSPEND || unsafe { *size } == 0 {
        return fail(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees it.
    unsafe { (*size, *target) = (1, 0) };
    TRUE
}

// --- Talking to it ---

/// What the kernel expects before the data.
fn head(start: [u8; 8], wait: u32) -> [u8; raw::HEAD] {
    let mut head = [0; raw::HEAD];
    head[..8].copy_from_slice(&start);
    head[8..].copy_from_slice(&wait.to_le_bytes());
    head
}

/// `overlapped`: that of the program, if it is not going to wait.
unsafe fn transfer(
    device: u64,
    code: u32,
    head: [u8; raw::HEAD],
    (data, size): (*mut u8, u32),
    transferred: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let input = (head.as_ptr(), head.len() as u32);
    // SAFETY: the kernel copies the head before returning, and checks the rest.
    unsafe {
        if !overlapped.is_null() {
            let (input, input_size) = input;
            return DeviceIoControl(
                device,
                code,
                input,
                input_size,
                data,
                size,
                transferred,
                overlapped,
            );
        }
        let done = ask(device, code, input, (data, size));
        if !transferred.is_null() {
            *transferred = done.unwrap_or(0);
        }
        done.is_some().into()
    }
}

/// `packet`: `WINUSB_SETUP_PACKET`, whose eight bytes come in a register.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_ControlTransfer(
    handle: u64,
    packet: u64,
    data: *mut u8,
    size: u32,
    transferred: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let Some((device, wait)) = with(handle, |one, wait| (one.device, *wait)) else {
        return 0;
    };
    const MOST: u32 = 4096;
    if size > MOST {
        return fail(error::INVALID_PARAMETER);
    }
    let packet = packet.to_le_bytes();
    let code = match packet[0] & 0x80 {
        0 => raw::CONTROL_OUT,
        _ => raw::CONTROL_IN,
    };
    let data = (data, size);
    unsafe {
        transfer(
            device,
            code,
            head(packet, wait),
            data,
            transferred,
            overlapped,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_GetDescriptor(
    handle: u64,
    kind: u8,
    index: u8,
    language: u16,
    data: *mut u8,
    size: u32,
    transferred: *mut u32,
) -> Bool {
    let [low, high] = language.to_le_bytes();
    let [size_low, size_high] = (size.min(0xFFFF) as u16).to_le_bytes();
    let packet = [0x80, 6, index, kind, low, high, size_low, size_high];
    unsafe {
        WinUsb_ControlTransfer(
            handle,
            u64::from_le_bytes(packet),
            data,
            size.min(4096),
            transferred,
            null_mut(),
        )
    }
}

unsafe fn move_data(
    handle: u64,
    address: u8,
    code: u32,
    data: (*mut u8, u32),
    transferred: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let Some((device, own)) = endpoint(handle, address) else {
        return 0;
    };
    if (address & 0x80 != 0) != (code == raw::READ) {
        return fail(error::INVALID_PARAMETER);
    }
    let start = [address, 0, 0, 0, 0, 0, 0, 0];
    let head = head(start, own.wait);
    let needs_end = own.ends_with_short
        && code == raw::WRITE
        && data.1 > 0
        && data.1.is_multiple_of(own.packet.into());
    // SAFETY: the caller gives the buffers.
    unsafe {
        let mut result = transfer(device, code, head, data, transferred, overlapped);
        if needs_end && (result != 0 || GetLastError() == error::IO_PENDING) {
            // It goes behind the other one, and is waited for.
            let before = GetLastError();
            let ended = ask(
                device,
                code,
                (head.as_ptr(), head.len() as u32),
                (null_mut(), 0),
            );
            if result != 0 && ended.is_none() {
                result = 0;
            } else {
                SetLastError(before);
            }
        }
        if result == 0 && own.clears_stalls && GetLastError() == error::GEN_FAILURE {
            WinUsb_ResetPipe(handle, address);
            SetLastError(error::GEN_FAILURE);
        }
        result
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_ReadPipe(
    handle: u64,
    address: u8,
    data: *mut u8,
    size: u32,
    transferred: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let data = (data, size);
    unsafe { move_data(handle, address, raw::READ, data, transferred, overlapped) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_WritePipe(
    handle: u64,
    address: u8,
    data: *mut u8,
    size: u32,
    transferred: *mut u32,
    overlapped: *mut Overlapped,
) -> Bool {
    let data = (data, size);
    unsafe { move_data(handle, address, raw::WRITE, data, transferred, overlapped) }
}

macro_rules! orders {
    ($($name:ident: $code:ident;)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name(handle: u64, address: u8) -> Bool {
            let Some((device, _)) = endpoint(handle, address) else {
                return 0;
            };
            // SAFETY: the size is that of the data.
            let done = unsafe { ask(device, raw::$code, (&address, 1), (null_mut(), 0)) };
            done.is_some().into()
        }
    )* };
}

orders! {
    WinUsb_ResetPipe: RESET;
    WinUsb_AbortPipe: ABORT;
    WinUsb_FlushPipe: FLUSH;
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WinUsb_GetOverlappedResult(
    handle: u64,
    overlapped: *const Overlapped,
    transferred: *mut u32,
    wait: Bool,
) -> Bool {
    match with(handle, |one, _| one.device) {
        Some(device) => unsafe { GetOverlappedResult(device, overlapped, transferred, wait) },
        None => 0,
    }
}

/// It is not one of those of Windows, but some programs look for it.
#[unsafe(no_mangle)]
pub extern "system" fn WinUsb_ResetDevice() -> Bool {
    fail(error::NOT_SUPPORTED)
}
