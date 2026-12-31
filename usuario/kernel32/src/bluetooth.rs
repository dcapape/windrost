//! `bthprops.cpl` and `bluetoothapis`: Bluetooth. The kernel is the one that talks to the radio; here
//! is what programs ask of it. The devices of low energy, which Windows leaves out of these
//! functions, are listed as well: here there is nowhere else to find them.

use crate::sdp::Guid;
use crate::sync::{CreateEventW, WaitForSingleObject};
use crate::thread::{CreateThread, GetCurrentThreadId, Sleep};
use crate::time::GetTickCount64;
use crate::{Bool, FALSE, TRUE, error, fail};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{BluetoothDevice, BluetoothInformation, Status, bluetooth as nt};
use comun::user::Lock;
use comun::zone::SystemTime;
use core::ffi::c_void;
use core::ptr;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

const NOT_CONNECTED: u32 = 1167;
const NO_MORE_ITEMS: u32 = 259;
const NO_SUCH_SERVICE: u32 = 1060;
const NOT_AUTHENTICATED: u32 = 1244;
const CANCELLED: u32 = 1223;
const WRONG_SIZE: u32 = 1306;
const NOT_READY: u32 = 21;
const WAIT_TIMEOUT: u32 = 258;
/// `HRESULT` of `ERROR_INVALID_HANDLE`.
const E_HANDLE: i32 = 0x8007_0006_u32 as i32;
const E_INVALIDARG: u32 = 0x8007_0057;

/// How often it is seen how something is going, in milliseconds.
const PACE: u32 = 50;

const NAME: usize = 248;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtControlBluetooth(
        action: u32,
        address: u64,
        value: u64,
        text: *const u8,
        length: u32,
    ) -> Status;
    fn NtQueryBluetooth(information: *mut BluetoothInformation) -> Status;
    fn NtListBluetooth(devices: *mut BluetoothDevice, most: u32, count: *mut u32) -> Status;
}

fn control(action: u32, address: u64, value: u64) -> Result<(), Status> {
    // SAFETY: there is no text.
    let status = unsafe { NtControlBluetooth(action, address, value, ptr::null(), 0) };
    status.ok().map(drop)
}

fn information() -> BluetoothInformation {
    let mut information = BluetoothInformation::default();
    // SAFETY: it is written there. Without a radio, everything is zero.
    unsafe { NtQueryBluetooth(&mut information) };
    information
}

/// Only if it is on: on Windows one that is off is not there for the programs either.
fn radio() -> Option<BluetoothInformation> {
    Some(information()).filter(|radio| radio.is_present != 0 && radio.power == nt::ON)
}

fn devices() -> Vec<BluetoothDevice> {
    let mut all = Vec::new();
    loop {
        let mut count = 0;
        // SAFETY: that is how many fit.
        let status = unsafe { NtListBluetooth(all.as_mut_ptr(), all.len() as u32, &mut count) };
        if status.ok().is_err() {
            return Vec::new();
        }
        if count as usize <= all.len() {
            all.truncate(count as usize);
            return all;
        }
        // Some may appear in the meantime.
        all.resize(count as usize + 4, BluetoothDevice::default());
    }
}

fn device(address: u64) -> Option<BluetoothDevice> {
    // Pairing with one of low energy gives it its true address: whoever has just paired with it, or
    // has looked for it before, still knows it by the other one.
    let is_it = |one: &BluetoothDevice| one.address == address || one.air == address;
    devices().into_iter().find(|one| address != 0 && is_it(one))
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct RadioInfo {
    size: u32,
    address: u64,
    name: [u16; NAME],
    class: u32,
    subversion: u16,
    maker: u16,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DeviceInfo {
    size: u32,
    address: u64,
    class: u32,
    is_connected: Bool,
    is_remembered: Bool,
    is_authenticated: Bool,
    seen: SystemTime,
    used: SystemTime,
    name: [u16; NAME],
}

const _: () = assert!(size_of::<RadioInfo>() == 520 && size_of::<DeviceInfo>() == 560);

fn name(text: &str) -> [u16; NAME] {
    let mut name = [0; NAME];
    for (to, from) in name[..NAME - 1].iter_mut().zip(text.encode_utf16()) {
        *to = from;
    }
    name
}

/// What a device of low energy says it is, in the numbers of the others.
fn class(device: &BluetoothDevice) -> u32 {
    const PERIPHERAL: u32 = 5 << 8;
    const AUDIO: u32 = 4 << 8;
    match (device.class, device.appearance) {
        (0, 0x03C1) => PERIPHERAL | 0x40,
        (0, 0x03C2) => PERIPHERAL | 0x80,
        (0, 0x03C3 | 0x03C4) => PERIPHERAL | 0x08,
        (0, 0x03C0..=0x03FF) => PERIPHERAL,
        (0, 0x0840..=0x08BF | 0x0940..=0x097F) => AUDIO,
        (class, _) => class,
    }
}

impl DeviceInfo {
    fn new(device: &BluetoothDevice) -> Self {
        let moment = |units: i64| match units {
            0 => SystemTime::default(),
            units => SystemTime::from_units(units),
        };
        let has = |flag: u32| (device.flags & flag != 0).into();
        let size = (device.name_size as usize).min(device.name.len());
        Self {
            size: size_of::<Self>() as u32,
            address: device.address,
            class: class(device),
            is_connected: has(nt::CONNECTED),
            is_remembered: has(nt::PAIRED),
            is_authenticated: has(nt::PAIRED),
            seen: moment(device.seen),
            used: moment(device.used),
            name: name(&String::from_utf8_lossy(&device.name[..size])),
        }
    }
}

/// Whether the caller's structure is the one that is expected here.
unsafe fn is_sized<T>(target: *const T) -> Result<(), u32> {
    if target.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    match unsafe { target.cast::<u32>().read() } as usize == size_of::<T>() {
        true => Ok(()),
        false => Err(WRONG_SIZE),
    }
}

fn code(result: Result<(), u32>) -> u32 {
    result.err().unwrap_or(0)
}

fn answer(result: Result<(), u32>) -> Bool {
    match result {
        Ok(()) => TRUE,
        Err(error) => fail(error),
    }
}

// The radios. There is one at most.

/// What a search gives: what is left, from the end to the beginning.
struct Search<T: 'static>(Lock<Vec<(usize, Vec<T>)>>);

impl<T> Search<T> {
    const fn new() -> Self {
        Self(Lock::new(Vec::new()))
    }

    fn start(&self, left: Vec<T>) -> u64 {
        let mut all = self.0.lock();
        // Never zero, and not a number that a closed one had shortly before.
        let number = all.last().map_or(1, |(last, _)| last + 1);
        all.push((number, left));
        (number * 16) as u64
    }

    fn next(&self, search: u64) -> Result<T, u32> {
        let mut all = self.0.lock();
        let found = all
            .iter_mut()
            .find(|(number, _)| (number * 16) as u64 == search);
        let (_, left) = found.ok_or(error::INVALID_HANDLE)?;
        left.pop().ok_or(NO_MORE_ITEMS)
    }

    fn close(&self, search: u64) -> Bool {
        let mut all = self.0.lock();
        let at = all
            .iter()
            .position(|(number, _)| (number * 16) as u64 == search);
        match at {
            Some(at) => {
                all.remove(at);
                TRUE
            }
            None => fail(error::INVALID_HANDLE),
        }
    }
}

static RADIOS: Search<()> = Search::new();
static DEVICES: Search<BluetoothDevice> = Search::new();

/// The handle of the radio is closed with `CloseHandle`, so it has to be one of the kernel.
fn open_radio(target: *mut u64) -> Result<(), u32> {
    // SAFETY: it has no name and it is not inherited.
    let handle = unsafe { CreateEventW(ptr::null(), TRUE, FALSE, ptr::null()) };
    if handle == 0 {
        return Err(crate::GetLastError());
    }
    // SAFETY: whoever calls has checked it.
    unsafe { *target = handle };
    Ok(())
}

/// The radio of a handle. Zero is any.
fn check_radio(handle: u64) -> Result<BluetoothInformation, u32> {
    let mut flags = 0;
    // SAFETY: it is written there.
    if handle != 0 && unsafe { crate::process::GetHandleInformation(handle, &mut flags) } == FALSE {
        return Err(error::INVALID_HANDLE);
    }
    radio().ok_or(NOT_READY)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothFindFirstRadio(search: *const u32, target: *mut u64) -> u64 {
    if let Err(error) = unsafe { is_sized(search) } {
        fail(error);
        return 0;
    }
    if target.is_null() {
        fail(error::INVALID_PARAMETER);
        return 0;
    }
    if radio().is_none() {
        fail(NO_MORE_ITEMS);
        return 0;
    }
    match open_radio(target) {
        Ok(()) => RADIOS.start(Vec::new()),
        Err(error) => fail(error) as u64,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothFindNextRadio(search: u64, _target: *mut u64) -> Bool {
    answer(RADIOS.next(search))
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothFindRadioClose(search: u64) -> Bool {
    RADIOS.close(search)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothGetRadioInfo(handle: u64, target: *mut RadioInfo) -> u32 {
    /// A desktop computer.
    const CLASS: u32 = 0x0104;
    let result = unsafe { is_sized(target) }.and_then(|()| match handle {
        0 => Err(error::INVALID_HANDLE),
        _ => check_radio(handle),
    });
    code(result.map(|radio| {
        let information = RadioInfo {
            size: size_of::<RadioInfo>() as u32,
            address: radio.address,
            name: name(comun::COMPUTER),
            class: CLASS,
            subversion: radio.subversion,
            maker: radio.maker,
        };
        // SAFETY: it has the size that is expected.
        unsafe { target.write(information) };
    }))
}

fn asks(handle: u64, is_so: fn(&BluetoothInformation) -> bool) -> Bool {
    match check_radio(handle) {
        Ok(radio) => {
            crate::SetLastError(0);
            is_so(&radio).into()
        }
        Err(error) => fail(error),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothIsDiscoverable(handle: u64) -> Bool {
    asks(handle, |radio| radio.is_discoverable != 0)
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothIsConnectable(handle: u64) -> Bool {
    asks(handle, |radio| radio.is_connectable != 0)
}

/// Changes something of the radio, if the other thing is as it has to be.
fn change(
    handle: u64,
    action: u32,
    enabled: Bool,
    is_allowed: impl FnOnce(&BluetoothInformation) -> bool,
) -> Bool {
    answer(check_radio(handle).and_then(|radio| {
        if !is_allowed(&radio) {
            return Err(error::INVALID_PARAMETER);
        }
        control(action, 0, (enabled != FALSE).into()).map_err(|_| NOT_READY)
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothEnableDiscovery(handle: u64, enabled: Bool) -> Bool {
    change(handle, nt::DISCOVERABLE, enabled, |radio| {
        enabled == FALSE || radio.is_connectable != 0
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothEnableIncomingConnections(handle: u64, enabled: Bool) -> Bool {
    change(handle, nt::CONNECTABLE, enabled, |radio| {
        enabled != FALSE || radio.is_discoverable == 0
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothIsVersionAvailable(major: u8, minor: u8) -> Bool {
    ((major, minor) <= (4, 0)).into()
}

// The devices.

#[repr(C)]
pub struct SearchParameters {
    size: u32,
    with_authenticated: Bool,
    with_remembered: Bool,
    with_unknown: Bool,
    with_connected: Bool,
    is_new: Bool,
    timeout: u8,
    radio: u64,
}

impl SearchParameters {
    fn wants(&self, device: &BluetoothDevice) -> bool {
        let is_paired = device.flags & nt::PAIRED != 0;
        let is_connected = device.flags & nt::CONNECTED != 0;
        (self.with_authenticated != 0 || self.with_remembered != 0) && is_paired
            || self.with_unknown != 0 && !is_paired
            || self.with_connected != 0 && is_connected
    }
}

fn find(search: &SearchParameters) -> Result<Vec<BluetoothDevice>, u32> {
    /// What each unit of the timeout lasts, in milliseconds.
    const UNIT: u64 = 1280;
    const LONGEST: u8 = 48;
    if search.is_new != 0 && search.timeout > LONGEST {
        return Err(error::INVALID_PARAMETER);
    }
    check_radio(search.radio)?;
    let time = u64::from(search.timeout) * UNIT;
    if search.is_new != 0 && time > 0 {
        control(nt::SEARCH, 0, time).map_err(|_| NOT_READY)?;
        // Another program may be making it longer.
        let end = GetTickCount64() + time;
        while GetTickCount64() < end && radio().is_some_and(|radio| radio.is_searching != 0) {
            Sleep(PACE);
        }
    }
    let mut all = devices();
    all.retain(|device| search.wants(device));
    // They are taken from the end.
    all.reverse();
    Ok(all)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothFindFirstDevice(
    search: *const SearchParameters,
    target: *mut DeviceInfo,
) -> u64 {
    let result = unsafe { is_sized(search).and_then(|()| is_sized(target)) };
    let found = result.and_then(|()| find(unsafe { &*search }));
    let found = found.and_then(|mut all| Ok((all.pop().ok_or(NO_MORE_ITEMS)?, all)));
    match found {
        Ok((first, others)) => {
            unsafe { target.write(DeviceInfo::new(&first)) };
            DEVICES.start(others)
        }
        Err(error) => fail(error) as u64,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothFindNextDevice(
    search: u64,
    target: *mut DeviceInfo,
) -> Bool {
    let result = unsafe { is_sized(target) }.and_then(|()| DEVICES.next(search));
    // SAFETY: it has the size that is expected.
    answer(result.map(|device| unsafe { target.write(DeviceInfo::new(&device)) }))
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothFindDeviceClose(search: u64) -> Bool {
    DEVICES.close(search)
}

/// The device of a structure that the caller has filled in.
unsafe fn given(target: *const DeviceInfo) -> Result<BluetoothDevice, u32> {
    unsafe { is_sized(target) }?;
    device(unsafe { (*target).address }).ok_or(error::NOT_FOUND)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothGetDeviceInfo(radio: u64, target: *mut DeviceInfo) -> u32 {
    let result = check_radio(radio).and_then(|_| unsafe { given(target) });
    // SAFETY: it has the size that is expected.
    code(result.map(|device| unsafe { target.write(DeviceInfo::new(&device)) }))
}

/// The only thing it changes is the name, and here it is always that of the device.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothUpdateDeviceRecord(record: *const DeviceInfo) -> u32 {
    code(unsafe { given(record) }.and_then(|device| {
        match DeviceInfo::new(&device).name == unsafe { (*record).name } {
            true => Ok(()),
            false => Err(error::NOT_SUPPORTED),
        }
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothRemoveDevice(address: *const u64) -> u32 {
    if address.is_null() {
        return error::INVALID_PARAMETER;
    }
    let address = unsafe { *address };
    match device(address) {
        Some(device) if device.flags & nt::PAIRED != 0 => {
            code(control(nt::REMOVE, address, 0).map_err(|_| error::NOT_FOUND))
        }
        _ => error::NOT_FOUND,
    }
}

/// The services that something is done with here: the keyboards and mice, of both kinds, and the
/// loudspeakers.
const USED: [u16; 3] = [0x1124, 0x1812, 0x110B];

/// The whole number of a service that is known by a short one.
fn long(service: u16) -> Guid {
    Guid {
        data1: service.into(),
        data2: 0,
        data3: 0x1000,
        data4: [0x80, 0, 0, 0x80, 0x5F, 0x9B, 0x34, 0xFB],
    }
}

fn services(device: &BluetoothDevice) -> impl Iterator<Item = Guid> {
    let count = (device.service_count as usize).min(device.services.len());
    device.services[..count]
        .iter()
        .map(|&service| long(service))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothEnumerateInstalledServices(
    radio: u64,
    record: *const DeviceInfo,
    count: *mut u32,
    target: *mut Guid,
) -> u32 {
    if count.is_null() {
        return error::INVALID_PARAMETER;
    }
    let device = match check_radio(radio).and_then(|_| unsafe { given(record) }) {
        Ok(device) => device,
        Err(error) => return error,
    };
    let installed: Vec<Guid> = services(&device)
        .filter(|one| USED.iter().any(|&used| long(used) == *one))
        .collect();
    let room = match target.is_null() {
        true => 0,
        false => unsafe { *count as usize },
    };
    for (index, service) in installed.iter().take(room).enumerate() {
        unsafe { target.add(index).write(*service) };
    }
    unsafe { *count = installed.len() as u32 };
    match installed.len() > room {
        true => error::MORE_DATA,
        false => 0,
    }
}

/// A device is used with everything it has or not at all: turning on one of its services is
/// connecting to it.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSetServiceState(
    radio: u64,
    record: *const DeviceInfo,
    service: *const Guid,
    flags: u32,
) -> u32 {
    const ENABLE: u32 = 1;
    if service.is_null() || flags > ENABLE {
        return error::INVALID_PARAMETER;
    }
    let service = unsafe { *service };
    code(
        check_radio(radio)
            .and_then(|_| unsafe { given(record) })
            .and_then(|device| {
                let is_used = USED.iter().any(|&used| long(used) == service);
                if !is_used || !services(&device).any(|one| one == service) {
                    return Err(NO_SUCH_SERVICE);
                }
                match (flags == ENABLE, device.flags & nt::WORKING != 0) {
                    (true, false) => finish(nt::CONNECT, device.address, nt::WORKING, |_| ()),
                    (false, true) => {
                        control(nt::DISCONNECT, device.address, 0).map_err(|_| error::NOT_FOUND)
                    }
                    // It was already like that.
                    _ => Err(E_INVALIDARG),
                }
            }),
    )
}

// Pairing.

/// Starts something with a device and waits for it to finish, which is when it has the `flag`. In the
/// meantime, `during` sees to what is asked.
fn finish(
    action: u32,
    address: u64,
    flag: u32,
    mut during: impl FnMut(&BluetoothInformation),
) -> Result<(), u32> {
    control(action, address, 0).map_err(|status| match status {
        Status::NOT_FOUND => NOT_CONNECTED,
        _ => NOT_READY,
    })?;
    loop {
        let radio = radio().ok_or(NOT_READY)?;
        let device = device(address).ok_or(CANCELLED)?;
        if device.flags & nt::BUSY != 0 {
            if radio.question != 0 && radio.asker == address {
                during(&radio);
            }
            Sleep(PACE);
            continue;
        }
        if device.flags & flag != 0 {
            return Ok(());
        }
        return Err(match device.trouble {
            nt::NOT_THERE => NOT_CONNECTED,
            nt::NO_ANSWER => WAIT_TIMEOUT,
            nt::CANCELLED => CANCELLED,
            nt::NOTHING_TO_USE => error::NOT_SUPPORTED,
            nt::WRONG_KEY | nt::FORGOTTEN | nt::NOT_ALLOWED => NOT_AUTHENTICATED,
            _ => NOT_CONNECTED,
        });
    }
}

type Callback = unsafe extern "system" fn(*mut c_void, *mut DeviceInfo) -> Bool;
type CallbackEx = unsafe extern "system" fn(*mut c_void, *mut Question) -> Bool;

#[derive(Clone, Copy)]
enum Told {
    Simple(Callback),
    Complete(CallbackEx),
}

/// Someone who wants to know what is asked when pairing.
struct Registration {
    /// Zero, whichever device it is.
    address: u64,
    told: Told,
    context: *mut c_void,
    is_over: AtomicBool,
}

#[repr(C)]
pub struct Question {
    device: DeviceInfo,
    method: u32,
    abilities: u32,
    requirements: u32,
    number: u32,
}

const _: () = assert!(size_of::<Question>() == 576);

mod method {
    pub const LEGACY: u32 = 1;
    pub const COMPARISON: u32 = 3;
    pub const NOTIFICATION: u32 = 4;
    pub const PASSKEY: u32 = 5;
}

/// Each one with its thread.
static REGISTERED: Lock<Vec<(u64, u64, u32)>> = Lock::new(Vec::new());

impl Question {
    fn new(radio: &BluetoothInformation) -> Option<Self> {
        const YES_OR_NO: u32 = 1;
        const NOTHING: u32 = 3;
        // Whether there is protection against someone in the middle.
        const NOT_PROTECTED: u32 = 4;
        const PROTECTED: u32 = 5;
        let (method, abilities, requirements) = match radio.question {
            nt::COMPARE => (method::COMPARISON, YES_OR_NO, PROTECTED),
            nt::CONSENT => (method::COMPARISON, NOTHING, NOT_PROTECTED),
            nt::TYPE_PIN => (method::LEGACY, YES_OR_NO, PROTECTED),
            nt::TYPE_NUMBER => (method::PASSKEY, YES_OR_NO, PROTECTED),
            nt::SHOW => (method::NOTIFICATION, YES_OR_NO, PROTECTED),
            _ => return None,
        };
        Some(Self {
            device: DeviceInfo::new(&device(radio.asker)?),
            method,
            abilities,
            requirements,
            number: radio.number,
        })
    }
}

extern "system" fn watch(registration: *const Registration) -> u32 {
    // SAFETY: it is not freed until this has finished.
    let registration = unsafe { &*registration };
    let mut last = 0;
    while !registration.is_over.load(Relaxed) {
        let radio = information();
        let is_for_it = registration.address == 0 || registration.address == radio.asker;
        if radio.question != 0
            && radio.serial != last
            && is_for_it
            && let Some(mut question) = Question::new(&radio)
        {
            last = radio.serial;
            // SAFETY: whoever registered it answers for it.
            unsafe {
                match registration.told {
                    Told::Simple(call) => call(registration.context, &mut question.device),
                    Told::Complete(call) => call(registration.context, &mut question),
                };
            }
        }
        Sleep(PACE);
    }
    0
}

unsafe fn register(
    record: *const DeviceInfo,
    target: *mut u64,
    told: Option<Told>,
    context: *mut c_void,
) -> Result<(), u32> {
    let address = match record.is_null() {
        true => 0,
        false => {
            unsafe { is_sized(record) }?;
            unsafe { (*record).address }
        }
    };
    let told = told.ok_or(error::INVALID_PARAMETER)?;
    if target.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    let registration = Box::into_raw(Box::new(Registration {
        address,
        told,
        context,
        is_over: AtomicBool::new(false),
    })) as u64;
    let (start, mut id) = (watch as *const () as u64, 0);
    let mut registered = REGISTERED.lock();
    // SAFETY: the thread takes what it expects.
    let thread = unsafe { CreateThread(ptr::null(), 0, start, registration, 0, &mut id) };
    if thread == 0 {
        // SAFETY: nobody has it.
        drop(unsafe { Box::from_raw(registration as *mut Registration) });
        return Err(crate::GetLastError());
    }
    registered.push((registration, thread, id));
    unsafe { *target = registration };
    Ok(())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothRegisterForAuthentication(
    record: *const DeviceInfo,
    target: *mut u64,
    callback: Option<Callback>,
    context: *mut c_void,
) -> u32 {
    code(unsafe { register(record, target, callback.map(Told::Simple), context) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothRegisterForAuthenticationEx(
    record: *const DeviceInfo,
    target: *mut u64,
    callback: Option<CallbackEx>,
    context: *mut c_void,
) -> u32 {
    code(unsafe { register(record, target, callback.map(Told::Complete), context) })
}

#[unsafe(no_mangle)]
pub extern "system" fn BluetoothUnregisterAuthentication(registration: u64) -> Bool {
    let mut registered = REGISTERED.lock();
    let at = registered.iter().position(|one| one.0 == registration);
    let Some((_, thread, id)) = at.map(|at| registered.remove(at)) else {
        return fail(error::INVALID_HANDLE);
    };
    drop(registered);
    let registration = registration as *mut Registration;
    // SAFETY: it was in the list, so it is still there.
    unsafe { &*registration }.is_over.store(true, Relaxed);
    // From its own callback it cannot be waited for: that bit of memory is left there.
    if id != GetCurrentThreadId() {
        WaitForSingleObject(thread, u32::MAX);
        // SAFETY: nobody else has it.
        drop(unsafe { Box::from_raw(registration) });
    }
    crate::file::CloseHandle(thread)
}

/// Pairs. Whoever has registered in this program answers what is asked. If there is nobody, `alone`
/// does it.
fn pair(address: u64, alone: impl Fn(&BluetoothInformation) -> bool) -> Result<(), u32> {
    if device(address).is_some_and(|device| device.flags & nt::PAIRED != 0) {
        return Err(NO_MORE_ITEMS);
    }
    let mut last = 0;
    finish(nt::PAIR, address, nt::PAIRED, |radio| {
        if core::mem::replace(&mut last, radio.serial) == radio.serial
            || !REGISTERED.lock().is_empty()
        {
            return;
        }
        // The user already wants to: that is why it has been asked for.
        let is_answered = match radio.question {
            nt::CONSENT => control(nt::ANSWER_YES, address, 0).is_ok(),
            _ => alone(radio),
        };
        if !is_answered {
            _ = control(nt::ANSWER_NO, address, 0);
        }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothAuthenticateDeviceEx(
    _owner: u64,
    radio: u64,
    record: *mut DeviceInfo,
    outside: *const u8,
    _requirements: u32,
) -> u32 {
    if !outside.is_null() {
        // The keys that arrive by some other way, such as NFC.
        return error::NOT_SUPPORTED;
    }
    let result = check_radio(radio).and_then(|_| unsafe { is_sized(record) });
    code(result.and_then(|()| {
        let address = unsafe { (*record).address };
        pair(address, |_| false)?;
        if let Some(device) = device(address) {
            unsafe { record.write(DeviceInfo::new(&device)) };
        }
        Ok(())
    }))
}

/// The key that was given, in UTF-8, as the devices expect it.
unsafe fn key(text: *const u16, length: usize) -> Option<String> {
    const LONGEST: usize = 16;
    if text.is_null() || length == 0 || length > LONGEST {
        return None;
    }
    let text = unsafe { core::slice::from_raw_parts(text, length) };
    let end = text.iter().position(|&unit| unit == 0);
    let text = String::from_utf16(&text[..end.unwrap_or(length)]).ok()?;
    Some(text).filter(|text| (1..=LONGEST).contains(&text.len()))
}

/// Answers with a key whatever is being asked.
fn answer_with(address: u64, question: u32, key: &str) -> Result<(), u32> {
    let result = match question {
        nt::TYPE_PIN => send_pin(address, key.as_bytes()),
        nt::TYPE_NUMBER => {
            let number = key.parse().map_err(|_| error::INVALID_PARAMETER)?;
            control(nt::ANSWER_NUMBER, address, number)
        }
        _ => control(nt::ANSWER_YES, address, 0),
    };
    result.map_err(|_| NOT_CONNECTED)
}

fn send_pin(address: u64, pin: &[u8]) -> Result<(), Status> {
    let (text, size) = (pin.as_ptr(), pin.len() as u32);
    // SAFETY: that is its size.
    let status = unsafe { NtControlBluetooth(nt::ANSWER_PIN, address, 0, text, size) };
    status.ok().map(drop)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothAuthenticateDevice(
    _owner: u64,
    radio: u64,
    record: *const DeviceInfo,
    passkey: *const u16,
    length: u32,
) -> u32 {
    let result = check_radio(radio).and_then(|_| unsafe { is_sized(record) });
    code(result.and_then(|()| {
        let address = unsafe { (*record).address };
        let key = unsafe { key(passkey, length as usize) };
        if !passkey.is_null() && key.is_none() {
            return Err(error::INVALID_PARAMETER);
        }
        pair(address, |radio| match (radio.question, &key) {
            (nt::TYPE_PIN | nt::TYPE_NUMBER, Some(key)) => {
                answer_with(address, radio.question, key).is_ok()
            }
            _ => false,
        })
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothAuthenticateMultipleDevices(
    owner: u64,
    radio: u64,
    count: u32,
    records: *const DeviceInfo,
) -> u32 {
    for index in 0..count as usize {
        let error = unsafe {
            BluetoothAuthenticateDevice(owner, radio, records.add(index), ptr::null(), 0)
        };
        if ![0, NO_MORE_ITEMS].contains(&error) {
            return error;
        }
    }
    0
}

/// What is being asked of that device, if it is so.
fn asked(address: u64) -> Result<u32, u32> {
    let radio = radio().ok_or(NOT_READY)?;
    match radio.question != 0 && radio.asker == address {
        true => Ok(radio.question),
        false => Err(NOT_CONNECTED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSendAuthenticationResponse(
    radio: u64,
    record: *const DeviceInfo,
    passkey: *const u16,
) -> u32 {
    let result = check_radio(radio).and_then(|_| unsafe { is_sized(record) });
    code(result.and_then(|()| {
        let address = unsafe { (*record).address };
        let question = asked(address)?;
        let length = match passkey.is_null() {
            true => 0,
            false => (0..17)
                .find(|&at| unsafe { *passkey.add(at) } == 0)
                .ok_or(error::INVALID_PARAMETER)?,
        };
        match unsafe { key(passkey, length) } {
            Some(key) => answer_with(address, question, &key),
            None => control(nt::ANSWER_NO, address, 0).map_err(|_| NOT_CONNECTED),
        }
    }))
}

#[repr(C)]
pub struct Response {
    address: u64,
    method: u32,
    /// A PIN with its size at the end, or a number.
    value: [u32; 8],
    is_refused: u8,
}

const _: () = assert!(size_of::<Response>() == 48 && core::mem::offset_of!(Response, value) == 12);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn BluetoothSendAuthenticationResponseEx(
    radio: u64,
    response: *const Response,
) -> u32 {
    if response.is_null() {
        return error::INVALID_PARAMETER;
    }
    let response = unsafe { &*response };
    let address = response.address;
    let result = check_radio(radio).and_then(|_| asked(address));
    code(result.and_then(|question| {
        let is_same = match response.method {
            method::LEGACY => question == nt::TYPE_PIN,
            method::COMPARISON => [nt::COMPARE, nt::CONSENT].contains(&question),
            method::NOTIFICATION => question == nt::SHOW,
            method::PASSKEY => question == nt::TYPE_NUMBER,
            _ => false,
        };
        if !is_same {
            return Err(error::INVALID_PARAMETER);
        }
        let result = match (response.is_refused != 0, response.method) {
            (true, _) => control(nt::ANSWER_NO, address, 0),
            (_, method::LEGACY) => {
                let bytes: Vec<u8> = response
                    .value
                    .iter()
                    .flat_map(|v| v.to_le_bytes())
                    .collect();
                match bytes[16] as usize {
                    size @ 1..=16 => send_pin(address, &bytes[..size]),
                    _ => return Err(error::INVALID_PARAMETER),
                }
            }
            (_, method::PASSKEY) => control(nt::ANSWER_NUMBER, address, response.value[0].into()),
            (_, method::COMPARISON) => control(nt::ANSWER_YES, address, 0),
            // It is typed in the device.
            _ => Ok(()),
        };
        result.map_err(|_| NOT_CONNECTED)
    }))
}

// What only windrost has: on Windows, only its own settings can do these things.

/// Whether there is a radio: 0, and otherwise how it is, plus one (see `comun::nt::bluetooth`).
#[unsafe(no_mangle)]
pub extern "system" fn MiosGetBluetooth() -> u32 {
    let radio = information();
    match radio.is_present {
        0 => 0,
        _ => radio.power + 1,
    }
}

/// Turns the radio on or off.
#[unsafe(no_mangle)]
pub extern "system" fn MiosSetBluetooth(is_on: Bool) -> Bool {
    crate::finish(control(nt::POWER, 0, (is_on != FALSE).into()))
}

/// Connects a paired device or disconnects it, and waits for it. Returns a Win32 error.
#[unsafe(no_mangle)]
pub extern "system" fn MiosConnectBluetooth(address: u64, is_wanted: Bool) -> u32 {
    code(match is_wanted {
        FALSE => control(nt::DISCONNECT, address, 0).map_err(|_| error::NOT_FOUND),
        _ => finish(nt::CONNECT, address, nt::WORKING, |_| ()),
    })
}

// What cannot be done: the dialogs, giving services to others, and talking to a device of low energy
// by its handle, which Windows opens with a driver for each one.

macro_rules! refuses {
    ($($error:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            fail($error);
            0
        }
    )*)* };
}

refuses! {
    error::NOT_SUPPORTED => Bool {
        BluetoothSelectDevices BluetoothSelectDevicesFree BluetoothDisplayDeviceProperties
    }
}

macro_rules! answers {
    ($($answer:expr => $result:ty { $($name:ident)* })*) => { $($(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> $result {
            $answer
        }
    )*)* };
}

answers! {
    error::NOT_SUPPORTED => u32 { BluetoothSetLocalServiceInfo }
    E_HANDLE => i32 {
        BluetoothGATTGetServices BluetoothGATTGetIncludedServices
        BluetoothGATTGetCharacteristics BluetoothGATTGetCharacteristicValue
        BluetoothGATTSetCharacteristicValue BluetoothGATTGetDescriptors
        BluetoothGATTGetDescriptorValue BluetoothGATTSetDescriptorValue
        BluetoothGATTRegisterEvent BluetoothGATTUnregisterEvent
        BluetoothGATTBeginReliableWrite BluetoothGATTEndReliableWrite
        BluetoothGATTAbortReliableWrite
    }
}
