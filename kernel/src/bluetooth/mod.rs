//! Bluetooth: what the library of the same name does, with the radio that there is, the keyboard and
//! the mouse of this computer, its sound and its disk.

mod port;

use crate::input;
use crate::kept;
use crate::scheduler::{TICKS_PER_SECOND, ticks};
use crate::sound::Frame;
use crate::sync::Mutex;
use crate::time;
use ::bluetooth::hci::Packet;
use ::bluetooth::host::{Answer, Asked, Device, Host, Power};
use ::bluetooth::{Address, saved};
use alloc::vec::Vec;
use comun::nt::{BluetoothDevice, BluetoothInformation, Status, bluetooth};
use comun::random;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
pub use port::Port;

type Result<T = ()> = core::result::Result<T, Status>;

/// The file in which it is kept.
const NAME: &str = "bluetooth";

struct State {
    host: Host,
    /// There is a radio.
    is_present: bool,
    /// The user wants it to be on.
    is_wanted: bool,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
/// So that whoever makes the sound does not have to wait for anyone if there is none.
static HAS_SPEAKER: AtomicBool = AtomicBool::new(false);
/// Something has changed since it was written.
static IS_PENDING: AtomicBool = AtomicBool::new(false);

fn now() -> u64 {
    ticks() * 1000 / TICKS_PER_SECOND
}

/// Remembers the paired devices. The disk has to be there already.
pub fn init() {
    let mut host = Host::new(random::hardware);
    host.set_name(comun::COMPUTER);
    let kept = kept::read(NAME).and_then(|words| saved::read(&words));
    let (is_wanted, devices) = kept.unwrap_or((true, Vec::new()));
    host.restore(devices);
    *STATE.lock() = Some(State {
        host,
        is_present: false,
        is_wanted,
    });
}

/// Writes what has changed. It has the keys: whoever reads that file could pass for this computer.
pub fn save() {
    if !IS_PENDING.swap(false, Relaxed) {
        return;
    }
    let words = STATE
        .lock()
        .as_ref()
        .map(|state| state.host.save(state.is_wanted));
    // Without a disk, or with a full one, the devices have to be paired again.
    _ = words.map(|words| kept::write(NAME, &words));
}

fn changed() {
    IS_PENDING.store(true, Relaxed);
    kept::changed();
}

/// A radio has been found. False if there was already another one.
pub fn attach() -> bool {
    let mut state = STATE.lock();
    let Some(state) = state.as_mut().filter(|state| !state.is_present) else {
        return false;
    };
    state.is_present = true;
    if state.is_wanted {
        state.host.start();
    }
    true
}

/// It is no longer there.
pub fn detach() {
    let mut inputs = Vec::new();
    if let Some(state) = STATE.lock().as_mut() {
        state.is_present = false;
        state.host.stop();
        inputs = state.host.take_inputs();
    }
    HAS_SPEAKER.store(false, Relaxed);
    input::deliver(&inputs);
}

/// Gives what the radio has sent and takes what has to be sent to it.
pub fn exchange(received: &[Packet]) -> Vec<Packet> {
    let mut state = STATE.lock();
    let Some(State { host, .. }) = state.as_mut() else {
        return Vec::new();
    };
    let now = now();
    host.set_repetition(input::repetition());
    host.set_lights(input::lights());
    for packet in received {
        host.receive(packet, now);
    }
    host.tick(now);
    let out = core::iter::from_fn(|| host.send_next()).collect();
    HAS_SPEAKER.store(host.has_speaker(), Relaxed);
    let inputs = host.take_inputs();
    let is_changed = host.take_needs_saving();
    drop(state);
    if is_changed {
        changed();
    }
    input::deliver(&inputs);
    out
}

/// Whether the sound has to go to a loudspeaker or to headphones instead of the card.
pub fn has_speaker() -> bool {
    HAS_SPEAKER.load(Relaxed)
}

pub fn play(sound: &[Frame]) {
    if let Some(state) = STATE.lock().as_mut() {
        state.host.play(sound);
    }
}

pub fn information() -> BluetoothInformation {
    let state = STATE.lock();
    let Some(state) = state.as_ref().filter(|state| state.is_present) else {
        return BluetoothInformation::default();
    };
    let host = &state.host;
    let mut information = BluetoothInformation {
        is_present: 1,
        power: match host.power {
            Power::Off => bluetooth::OFF,
            Power::Starting => bluetooth::STARTING,
            Power::On => bluetooth::ON,
            Power::Broken => bluetooth::BROKEN,
        },
        is_discoverable: host.is_discoverable().into(),
        is_connectable: host.is_connectable().into(),
        is_searching: host.is_searching().into(),
        maker: host.radio.maker,
        subversion: host.radio.subversion,
        address: host.radio.address,
        ..BluetoothInformation::default()
    };
    if let Some(question) = host.question() {
        information.question = match question.asked {
            Asked::Compare(_) => bluetooth::COMPARE,
            Asked::Consent => bluetooth::CONSENT,
            Asked::TypePin => bluetooth::TYPE_PIN,
            Asked::TypeNumber => bluetooth::TYPE_NUMBER,
            Asked::Show(_) => bluetooth::SHOW,
        };
        if let Asked::Compare(number) | Asked::Show(number) = question.asked {
            information.number = number;
        }
        information.serial = question.serial;
        information.asker = question.address;
    }
    information
}

pub fn devices() -> Vec<BluetoothDevice> {
    let state = STATE.lock();
    let Some(state) = state.as_ref().filter(|state| state.is_present) else {
        return Vec::new();
    };
    state.host.devices().iter().map(describe).collect()
}

fn describe(device: &Device) -> BluetoothDevice {
    let flags = [
        (bluetooth::LOW, device.is_low),
        (bluetooth::PAIRED, device.is_paired()),
        (bluetooth::CONNECTED, device.is_connected),
        (bluetooth::WORKING, device.is_working),
        (bluetooth::BUSY, device.task.is_some()),
    ];
    let flags = flags.into_iter().filter(|(_, is_so)| *is_so);
    // In the units of the clock, of a tenth of a microsecond.
    let moment = |then: u64| match then {
        0 => 0,
        _ => time::now() - now().saturating_sub(then) as i64 * 10_000,
    };
    let mut described = BluetoothDevice {
        address: device.address,
        air: device.air.unwrap_or(0),
        class: device.class,
        flags: flags.fold(0, |all, (flag, _)| all | flag),
        trouble: device.trouble.into(),
        appearance: device.appearance,
        seen: moment(device.seen),
        used: moment(device.used),
        ..BluetoothDevice::default()
    };
    let count = device.services.len().min(described.services.len());
    described.services[..count].copy_from_slice(&device.services[..count]);
    described.service_count = count as u16;
    let mut size = device.name.len().min(described.name.len());
    while !device.name.is_char_boundary(size) {
        size -= 1;
    }
    described.name[..size].copy_from_slice(&device.name.as_bytes()[..size]);
    described.name_size = size as u32;
    described
}

/// Does something with the radio or with a device. The `text` is only that of a PIN.
pub fn control(action: u32, address: Address, value: u64, text: &[u8]) -> Result {
    /// What a search can last.
    const LONGEST: u64 = 120_000;
    let mut state = STATE.lock();
    let state = state.as_mut().filter(|state| state.is_present);
    let state = state.ok_or(Status::INVALID_DEVICE_REQUEST)?;
    let host = &mut state.host;
    if action == bluetooth::POWER {
        let is_wanted = value != 0;
        if core::mem::replace(&mut state.is_wanted, is_wanted) != is_wanted {
            match is_wanted {
                true => host.start(),
                false => host.stop(),
            }
            changed();
        }
        return Ok(());
    }
    if !host.is_on() {
        return Err(Status::INVALID_DEVICE_STATE);
    }
    let is_known = host.device(address).is_some();
    let is_done = match action {
        bluetooth::DISCOVERABLE => {
            host.set_discoverable(value != 0);
            true
        }
        bluetooth::CONNECTABLE => {
            host.set_connectable(value != 0);
            true
        }
        bluetooth::SEARCH => {
            match value {
                0 => host.stop_search(),
                _ => host.search(value.min(LONGEST)),
            }
            true
        }
        bluetooth::PAIR => host.pair(address),
        bluetooth::CONNECT => host.connect(address),
        bluetooth::DISCONNECT => {
            host.disconnect(address);
            is_known
        }
        bluetooth::REMOVE => {
            host.remove(address);
            is_known
        }
        bluetooth::ANSWER_NO => host.answer(address, Answer::No),
        bluetooth::ANSWER_YES => host.answer(address, Answer::Yes),
        bluetooth::ANSWER_NUMBER => host.answer(address, Answer::Number(value as u32)),
        bluetooth::ANSWER_PIN => host.answer(address, Answer::Pin(text.into())),
        _ => return Err(Status::INVALID_PARAMETER),
    };
    match is_done {
        true => Ok(()),
        false => Err(Status::NOT_FOUND),
    }
}
