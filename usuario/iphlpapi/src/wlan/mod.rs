//! `wlanapi.dll`: the wifi networks. What there is around comes from the kernel. The profiles, and
//! coming in and out, are of the service (`wlansvc.exe`), which answers through a pipe.

pub mod networks;
mod notices;
mod profiles;
mod reasons;

use crate::interfaces::Guid;
use crate::{TYPE_WIRELESS, error};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{Status, WifiInformation, network, wifi as nt};
use comun::user::Lock;
use core::mem::offset_of;
use core::ptr;
use networks::{Attributes, Name};
use notices::Listener;
use wifi::service::{self, Request};

/// The kernel does not say the name of the card.
pub const DESCRIPTION: &str = "Adaptador wifi";

const INVALID_HANDLE: u32 = 6;
const INVALID_STATE: u32 = 5023;
/// `DOT11_BSS_TYPE`: with access points. The networks between computers are not understood.
const INFRASTRUCTURE: u32 = 1;

pub type Result<T> = core::result::Result<T, u32>;

#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtControlWifi(action: u32, value: u64, data: *const u8, length: u32) -> Status;
    fn NtQueryWifi(information: *mut WifiInformation) -> Status;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CallNamedPipeW(
        path: *const u16,
        input: *const u8,
        input_size: u32,
        output: *mut u8,
        output_size: u32,
        read: *mut u32,
        ms: u32,
    ) -> i32;
    fn GetLastError() -> u32;
    fn GetProcessHeap() -> u64;
    fn HeapAlloc(heap: u64, flags: u32, size: usize) -> *mut u8;
    fn HeapFree(heap: u64, flags: u32, block: *mut u8) -> i32;
    fn Sleep(ms: u32);
}

/// The number that Windows gives for an error, or zero.
fn code(result: Result<()>) -> u32 {
    result.err().unwrap_or(0)
}

fn information() -> WifiInformation {
    let mut information = WifiInformation::default();
    // SAFETY: the pointer is valid during the call. If it fails, there is no card.
    unsafe { NtQueryWifi(&mut information) };
    information
}

fn control(action: u32, value: u64, data: &[u8]) -> Result<()> {
    // SAFETY: that is how much there is.
    match unsafe { NtControlWifi(action, value, data.as_ptr(), data.len() as u32) } {
        Status::SUCCESS => Ok(()),
        Status::INVALID_PARAMETER => Err(error::INVALID_PARAMETER),
        _ => Err(INVALID_STATE),
    }
}

/// Asks the service, and waits for its answer.
fn ask(request: &Request) -> core::result::Result<Vec<u8>, service::Refusal> {
    const PIPE_BUSY: u32 = 231;
    const PIPE_NOT_CONNECTED: u32 = 233;
    const MORE_DATA: u32 = 234;
    const PATIENCE: u32 = 5000;
    /// It may be opening: in tries of 50 ms.
    const TRIES: u32 = 100;
    let refuse = |error| service::Refusal { error, reason: 0 };
    let path: Vec<u16> = service::PIPE.encode_utf16().chain([0]).collect();
    let message = request.write();
    let mut answer = alloc::vec![0; 16 * 1024];
    let mut tries = 0;
    loop {
        let mut count = 0;
        // SAFETY: the text ends in a null, and the sizes are those that there are.
        let error = unsafe {
            let is_done = CallNamedPipeW(
                path.as_ptr(),
                message.as_ptr(),
                message.len() as u32,
                answer.as_mut_ptr(),
                answer.len() as u32,
                &mut count,
                PATIENCE,
            );
            if is_done != 0 { 0 } else { GetLastError() }
        };
        match error {
            0 => {
                let answer = service::read_answer(&answer[..count as usize]);
                return answer.unwrap_or(Err(refuse(error::SERVICE_NOT_ACTIVE)));
            }
            // Only those that change nothing have long answers: it can be asked again.
            MORE_DATA if answer.len() < service::LONGEST => answer.resize(service::LONGEST, 0),
            error::FILE_NOT_FOUND | PIPE_BUSY | PIPE_NOT_CONNECTED if tries < TRIES => {
                tries += 1;
                // SAFETY: it has no requirements.
                unsafe { Sleep(50) };
            }
            _ => return Err(refuse(error::SERVICE_NOT_ACTIVE)),
        }
    }
}

fn order(request: &Request) -> Result<()> {
    ask(request).map(drop).map_err(|refusal| refusal.error)
}

// --- The handles ---

/// Each `WlanOpenHandle`. The handle is its number.
struct Client {
    number: u64,
    listener: Arc<Listener>,
}

struct Clients {
    all: Vec<Client>,
    last: u64,
}

static CLIENTS: Lock<Clients> = Lock::new(Clients {
    all: Vec::new(),
    last: 0,
});

fn listener(handle: u64) -> Result<Arc<Listener>> {
    let clients = CLIENTS.lock();
    let found = clients.all.iter().find(|one| one.number == handle);
    found.map(|one| one.listener.clone()).ok_or(INVALID_HANDLE)
}

/// The only card. If it is the one that the network uses, it has the same GUID in both places.
fn own_guid() -> Guid {
    /// While the network uses a cable.
    const APART: u32 = 99;
    let cards = crate::all_cards(crate::NO_WAIT);
    match cards.iter().find(|card| card.kind == TYPE_WIRELESS) {
        Some(card) => card.guid(),
        None => {
            const _: () = assert!(APART != network::CARD);
            let mut guid = [0; 16];
            guid[12..].copy_from_slice(&APART.to_be_bytes());
            guid
        }
    }
}

/// What almost all the functions check first.
unsafe fn check(handle: u64, card: *const Guid, reserved: *const u8) -> Result<()> {
    if card.is_null() || !reserved.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    listener(handle)?;
    // SAFETY: the caller guarantees it.
    match unsafe { card.read_unaligned() } == own_guid() && information().is_present != 0 {
        true => Ok(()),
        false => Err(error::NOT_FOUND),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanOpenHandle(
    version: u32,
    reserved: *const u8,
    negotiated: *mut u32,
    handle: *mut u64,
) -> u32 {
    const NEWEST: u32 = 2;
    if version == 0 || !reserved.is_null() || negotiated.is_null() || handle.is_null() {
        return error::INVALID_PARAMETER;
    }
    // As a Windows without wifi, where the service is off.
    if information().is_present == 0 {
        return error::SERVICE_NOT_ACTIVE;
    }
    let mut clients = CLIENTS.lock();
    clients.last += 1;
    let number = clients.last;
    clients.all.push(Client {
        number,
        listener: Arc::default(),
    });
    // SAFETY: the caller guarantees it.
    unsafe {
        negotiated.write_unaligned(version.min(NEWEST));
        handle.write_unaligned(number);
    }
    0
}

#[unsafe(no_mangle)]
pub extern "system" fn WlanCloseHandle(handle: u64, reserved: *const u8) -> u32 {
    if !reserved.is_null() {
        return error::INVALID_PARAMETER;
    }
    let mut clients = CLIENTS.lock();
    let Some(place) = clients.all.iter().position(|one| one.number == handle) else {
        return INVALID_HANDLE;
    };
    let client = clients.all.swap_remove(place);
    drop(clients);
    client.listener.set(None);
    0
}

// --- Memory ---

#[unsafe(no_mangle)]
pub extern "system" fn WlanAllocateMemory(size: u32) -> *mut u8 {
    // SAFETY: it has no requirements.
    unsafe { HeapAlloc(GetProcessHeap(), 0, size as usize) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanFreeMemory(block: *mut u8) {
    if !block.is_null() {
        // SAFETY: it comes from `WlanAllocateMemory`, as all that is given.
        unsafe { HeapFree(GetProcessHeap(), 0, block) };
    }
}

/// Gives a new block, which the program frees.
unsafe fn give<T>(bytes: &[u8], target: *mut *mut T) -> Result<()> {
    if target.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    let block = WlanAllocateMemory(bytes.len() as u32);
    if block.is_null() {
        return Err(error::NOT_ENOUGH_MEMORY);
    }
    // SAFETY: the block is of that size, and the caller gives a place to store the pointer.
    unsafe {
        block.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len());
        target.write_unaligned(block.cast());
    }
    Ok(())
}

/// The bytes of a structure of integers. In those that have gaps, they are written as fields.
fn bytes_of<T: Copy>(value: &T) -> &[u8] {
    // SAFETY: it is only used with structures of integers without gaps.
    unsafe { core::slice::from_raw_parts(ptr::from_ref(value).cast(), size_of::<T>()) }
}

/// The lists: how many there are, a place that the program uses, and the elements.
fn list_of<T: Copy>(all: &[T]) -> Vec<u8> {
    let mut bytes = Vec::from((all.len() as u32).to_le_bytes());
    bytes.extend([0; 4]);
    all.iter().for_each(|one| bytes.extend(bytes_of(one)));
    bytes
}

fn units<const SIZE: usize>(text: &str) -> [u16; SIZE] {
    let mut units = [0; SIZE];
    // The last one is always a null.
    for (unit, c) in units[..SIZE - 1].iter_mut().zip(text.encode_utf16()) {
        *unit = c;
    }
    units
}

unsafe fn text(from: *const u16) -> Result<String> {
    if from.is_null() {
        return Err(error::INVALID_PARAMETER);
    }
    // SAFETY: the caller guarantees that it ends in a null.
    let units = (0..).map(|at| unsafe { from.add(at).read_unaligned() });
    let units: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
    String::from_utf16(&units).map_err(|_| error::INVALID_PARAMETER)
}

// --- The card ---

/// `WLAN_INTERFACE_STATE`.
fn state() -> u32 {
    const CONNECTED: u32 = 1;
    const DISCONNECTED: u32 = 4;
    const ASSOCIATING: u32 = 5;
    const AUTHENTICATING: u32 = 7;
    match information().state {
        nt::CONNECTED => CONNECTED,
        nt::PROVING | nt::ASKING => ASSOCIATING,
        nt::WAITING => AUTHENTICATING,
        _ => DISCONNECTED,
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Interface {
    id: Guid,
    description: [u16; 256],
    state: u32,
}

const _: () = assert!(size_of::<Interface>() == 532 && offset_of!(Interface, state) == 528);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanEnumInterfaces(
    handle: u64,
    reserved: *const u8,
    target: *mut *mut u8,
) -> u32 {
    if !reserved.is_null() {
        return error::INVALID_PARAMETER;
    }
    let all = || {
        listener(handle)?;
        let interface = Interface {
            id: own_guid(),
            description: units(DESCRIPTION),
            state: state(),
        };
        let is_there = information().is_present != 0;
        // SAFETY: the caller guarantees it.
        unsafe { give(&list_of(&[interface][..is_there.into()]), target) }
    };
    code(all())
}

/// `WLAN_INTERFACE_CAPABILITY`.
#[repr(C)]
#[derive(Clone, Copy)]
struct Capability {
    kind: u32,
    has_regions: u32,
    most_names: u32,
    most_points: u32,
    ways: u32,
    all: [u32; 64],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanGetInterfaceCapability(
    handle: u64,
    card: *const Guid,
    reserved: *const u8,
    target: *mut *mut u8,
) -> u32 {
    const NATIVE: u32 = 1;
    let mut all = [0; 64];
    // What any card understands: the rest depends on each one, and is not known.
    let known = [networks::way::OFDM, networks::way::ERP];
    all[..known.len()].copy_from_slice(&known);
    let capability = Capability {
        kind: NATIVE,
        has_regions: 0,
        most_names: 1,
        most_points: 1,
        ways: known.len() as u32,
        all,
    };
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| give(bytes_of(&capability), target))
    })
}

mod question {
    pub const AUTOMATIC: u32 = 1;
    pub const SEARCHES: u32 = 2;
    pub const STREAMING: u32 = 3;
    pub const RADIO: u32 = 4;
    pub const KIND: u32 = 5;
    pub const STATE: u32 = 6;
    pub const CONNECTION: u32 = 7;
    pub const CHANNEL: u32 = 8;
    pub const PAIRS: u32 = 9;
    pub const MODE: u32 = 12;
    pub const PROTECTED_ORDERS: u32 = 16;
    pub const SIGNAL: u32 = 0x1000_0102;
}

const RADIO_ON: u32 = 1;
const RADIO_OFF: u32 = 2;

fn status() -> Result<service::Status> {
    let answer = ask(&Request::Status).map_err(|refusal| refusal.error)?;
    service::Status::read(&answer).ok_or(error::SERVICE_NOT_ACTIVE)
}

fn answer(what: u32) -> Result<Vec<u8>> {
    let number = |number: u32| Ok(number.to_le_bytes().to_vec());
    match what {
        question::AUTOMATIC => number(status()?.is_automatic.into()),
        question::SEARCHES => number(1),
        question::STREAMING => number(0),
        question::RADIO => {
            let state = match information().is_on {
                0 => RADIO_OFF,
                _ => RADIO_ON,
            };
            // `WLAN_RADIO_STATE`: how many there are, and 64 places. There is no switch.
            let mut all = [0u32; 1 + 3 * 64];
            all[..4].copy_from_slice(&[1, 0, state, RADIO_ON]);
            Ok(bytes_of(&all).into())
        }
        question::KIND => number(INFRASTRUCTURE),
        question::STATE => number(state()),
        question::CONNECTION => {
            let network = networks::current().ok_or(INVALID_STATE)?;
            let attributes = Attributes::new(state(), &status()?, &network);
            Ok(bytes_of(&attributes).into())
        }
        question::CHANNEL => {
            let network = networks::current().ok_or(INVALID_STATE)?;
            number(network.channel.into())
        }
        question::PAIRS => {
            let pairs = [[1, 0], [7, 4], [9, 4]];
            let mut bytes = Vec::from((pairs.len() as u32).to_le_bytes());
            pairs
                .iter()
                .for_each(|pair| bytes.extend(bytes_of::<[u32; 2]>(pair)));
            Ok(bytes)
        }
        question::MODE => number(1),
        question::PROTECTED_ORDERS => number(1),
        question::SIGNAL => {
            let network = networks::current().ok_or(INVALID_STATE)?;
            Ok(network.signal.to_le_bytes().into())
        }
        _ => Err(error::NOT_SUPPORTED),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanQueryInterface(
    handle: u64,
    card: *const Guid,
    what: u32,
    reserved: *const u8,
    size: *mut u32,
    target: *mut *mut u8,
    origin: *mut u32,
) -> u32 {
    const QUERY_ONLY: u32 = 0;
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            if size.is_null() {
                return Err(error::INVALID_PARAMETER);
            }
            let bytes = answer(what)?;
            give(&bytes, target)?;
            size.write_unaligned(bytes.len() as u32);
            if !origin.is_null() {
                origin.write_unaligned(QUERY_ONLY);
            }
            Ok(())
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanSetInterface(
    handle: u64,
    card: *const Guid,
    what: u32,
    size: u32,
    data: *const u32,
    reserved: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it, and says how much there is.
    let number = |at: usize| unsafe { data.add(at).read_unaligned() };
    let set = || {
        // SAFETY: the caller guarantees it.
        unsafe { check(handle, card, reserved)? };
        let is_there = |count: usize| !data.is_null() && size as usize >= 4 * count;
        match what {
            question::AUTOMATIC if is_there(1) => order(&Request::SetAutomatic(number(0) != 0)),
            question::RADIO if is_there(2) => match number(1) {
                RADIO_ON => control(nt::POWER, 1, &[]),
                RADIO_OFF => control(nt::POWER, 0, &[]),
                _ => Err(error::INVALID_PARAMETER),
            },
            question::AUTOMATIC | question::RADIO => Err(error::INVALID_PARAMETER),
            _ => Err(error::NOT_SUPPORTED),
        }
    };
    code(set())
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanScan(
    handle: u64,
    card: *const Guid,
    name: *const Name,
    _elements: *const u8,
    reserved: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            let name = Name::read(name)?;
            let name = name.as_ref().map_or(&[][..], Name::bytes);
            control(nt::SCAN, 0, name)
        })
    })
}

// --- Coming in and out ---

/// What both versions have in common of what they are given.
struct Wanted {
    mode: u32,
    profile: *const u16,
    name: *const Name,
    points: *const u8,
    kind: u32,
}

#[repr(C)]
pub struct Connection {
    mode: u32,
    profile: *const u16,
    name: *const Name,
    points: *const u8,
    kind: u32,
    flags: u32,
}

#[repr(C)]
pub struct Connection2 {
    mode: u32,
    profile: *const u16,
    name: *const Name,
    group: *const u8,
    points: *const u8,
    kind: u32,
    flags: u32,
    options: *const u8,
}

const _: () = assert!(size_of::<Connection>() == 40 && size_of::<Connection2>() == 56);

unsafe fn connect(handle: u64, card: *const Guid, wanted: Wanted, reserved: *const u8) -> u32 {
    const ADHOC: u32 = 2;
    const PROFILE: u32 = 0;
    const TEMPORARY: u32 = 1;
    const WITHOUT_SECURITY: u32 = 3;
    // SAFETY: the caller guarantees it.
    code(unsafe {
        check(handle, card, reserved).and_then(|()| {
            if wanted.kind == ADHOC {
                return Err(error::NOT_SUPPORTED);
            }
            let profile = match wanted.mode {
                PROFILE | TEMPORARY => text(wanted.profile)?,
                WITHOUT_SECURITY => {
                    let name = Name::read(wanted.name)?.ok_or(error::INVALID_PARAMETER)?;
                    profiles::open_one(name.bytes())
                }
                // To come into one with a password, it is needed.
                _ => return Err(error::INVALID_PARAMETER),
            };
            order(&Request::Connect {
                profile,
                is_temporary: wanted.mode != PROFILE,
                only: networks::first_point(wanted.points),
            })
        })
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanConnect(
    handle: u64,
    card: *const Guid,
    wanted: *const Connection,
    reserved: *const u8,
) -> u32 {
    if wanted.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let one = wanted.read_unaligned();
        let wanted = Wanted {
            mode: one.mode,
            profile: one.profile,
            name: one.name,
            points: one.points,
            kind: one.kind,
        };
        connect(handle, card, wanted, reserved)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanConnect2(
    handle: u64,
    card: *const Guid,
    wanted: *const Connection2,
    reserved: *const u8,
) -> u32 {
    if wanted.is_null() {
        return error::INVALID_PARAMETER;
    }
    // SAFETY: the caller guarantees it.
    unsafe {
        let one = wanted.read_unaligned();
        let wanted = Wanted {
            mode: one.mode,
            profile: one.profile,
            name: one.name,
            points: one.points,
            kind: one.kind,
        };
        connect(handle, card, wanted, reserved)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn WlanDisconnect(
    handle: u64,
    card: *const Guid,
    reserved: *const u8,
) -> u32 {
    // SAFETY: the caller guarantees it.
    code(unsafe { check(handle, card, reserved).and_then(|()| order(&Request::Disconnect)) })
}

// --- What there is not ---

/// The networks shared by this computer, those of companies and what is specific to each driver.
macro_rules! not_supported {
    ($($name:ident)*) => { $(
        #[unsafe(no_mangle)]
        pub extern "system" fn $name() -> u32 {
            error::NOT_SUPPORTED
        }
    )* };
}

not_supported! {
    WlanExtractPsdIEDataList WlanGetFilterList WlanGetProfileCustomUserData WlanGetSecuritySettings
    WlanHostedNetworkForceStart WlanHostedNetworkForceStop WlanHostedNetworkInitSettings
    WlanHostedNetworkQueryProperty WlanHostedNetworkQuerySecondaryKey WlanHostedNetworkQueryStatus
    WlanHostedNetworkRefreshSecuritySettings WlanHostedNetworkSetProperty
    WlanHostedNetworkSetSecondaryKey WlanHostedNetworkStartUsing WlanHostedNetworkStopUsing
    WlanIhvControl WlanQueryAutoConfigParameter WlanRegisterVirtualStationNotification
    WlanSaveTemporaryProfile WlanSetAutoConfigParameter WlanSetFilterList
    WlanSetProfileCustomUserData WlanSetProfileEapUserData WlanSetProfileEapXmlUserData
    WlanSetPsdIEDataList WlanSetSecuritySettings
}

/// For another thread.
fn spawn(work: impl FnOnce() + Send + 'static) -> bool {
    crate::changes::spawn(Box::new(work))
}
