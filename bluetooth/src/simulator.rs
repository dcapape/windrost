//! A made-up radio with devices around, for the tests: a keyboard, a loudspeaker, a telephone, an old
//! mouse, and a mouse and a sensor of low energy. It is on the other side of what a real radio is
//! told, so everything goes through the same places.

use crate::hci::{self, Kind, Packet, happening, order};
use crate::l2cap::{self, Channels, Happening, purpose};
use crate::sdp::{self, Record};
use crate::wire::{self, Reader, Write};
use crate::{Address, avdtp, crypto, gatt, sbc, service};
use alloc::collections::VecDeque;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

pub const RADIO: Address = 0x0002_5B00_0001;
pub const KEYBOARD: Address = 0x0002_5B00_1001;
pub const SPEAKER: Address = 0x0002_5B00_1002;
pub const PHONE: Address = 0x0002_5B00_1003;
pub const OLD_MOUSE: Address = 0x0002_5B00_1004;
/// This one changes the address with which it is seen.
pub const LOW_MOUSE: Address = 0xC002_5B00_1005;
pub const LOW_MOUSE_SEEN: Address = 0x4A11_222C_BC9F;
pub const SENSOR: Address = 0xC002_5B00_1006;

const IDENTITY: u128 = 0x1234_5678_9ABC_DEF0_1122_3344_5566_7788;

/// Pieces that fit in it, and how big. Small, so that the messages have to be cut.
const ROOM: (u16, u16) = (339, 6);
const LOW_ROOM: (u16, u8) = (27, 4);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum What {
    Keyboard,
    Speaker,
    Phone,
    OldMouse,
    LowMouse,
    Sensor,
}

/// How far a connection has come.
struct Link {
    handle: u16,
    channels: Channels,
    received: Vec<u8>,
    is_encrypted: bool,
    audio: Option<(u16, avdtp::Session)>,
    decoder: sbc::Decoder,
    guard: Guard,
}

/// The security of low energy from the side of the device.
#[derive(Default)]
struct Guard {
    request: [u8; 7],
    response: [u8; 7],
    host_commitment: u128,
    host_random: u128,
    random: u128,
    round: u32,
    key: u128,
    check: u128,
}

pub struct Fake {
    pub what: What,
    pub address: Address,
    pub name: &'static str,
    class: u32,
    records: Vec<Record>,
    key: Option<u128>,
    link: Option<Link>,
    /// It is turned on and can be reached.
    pub is_on: bool,
}

pub struct Simulator {
    pub devices: Vec<Fake>,
    now: u64,
    /// What will happen, and when.
    later: Vec<(u64, Later)>,
    out: VecDeque<Packet>,
    handles: u16,
    visibility: u8,
    is_scanning: bool,
    inquiry: bool,
    low_target: Option<Address>,
    /// What the devices have noticed, to be checked.
    pub log: Vec<String>,
    /// What the loudspeaker has heard.
    pub sound: Vec<[i16; 2]>,
    /// The low energy mouse has a screen, and shows a number.
    pub has_low_screen: bool,
    pub is_low_old: bool,
    /// The one that the old mouse wants.
    pub pin: String,
}

enum Later {
    Send(Packet),
    InquiryEnds,
    Report(usize),
    /// A device starts a connection.
    Call(Address),
    Input(Address, Vec<u8>),
    /// Somebody has typed the number in the device, or has pressed its button.
    Agreed(Address),
}

impl Default for Simulator {
    fn default() -> Self {
        let record =
            |class, purpose, profile, name| Record::new(0x10001, class, purpose, profile, name);
        let input = |name| {
            [record(
                service::HUMAN_INTERFACE,
                purpose::HID_CONTROL,
                (0x1124, 0x0101),
                name,
            )]
            .into()
        };
        let fake = |what, address, name, class, records| Fake {
            what,
            address,
            name,
            class,
            records,
            key: None,
            link: None,
            is_on: true,
        };
        let speaker = record(
            service::AUDIO_SINK,
            purpose::AUDIO,
            (0x110D, 0x0103),
            "Altavoz",
        );
        let phone = [
            record(
                service::AUDIO_SOURCE,
                purpose::AUDIO,
                (0x110D, 0x0103),
                "Audio",
            ),
            record(service::NETWORK_ACCESS_POINT, 15, (0x1116, 0x0100), "Red"),
        ];
        Self {
            devices: Vec::from([
                fake(
                    What::Keyboard,
                    KEYBOARD,
                    "Teclado de prueba",
                    0x00_0540,
                    input("Teclas"),
                ),
                fake(
                    What::Speaker,
                    SPEAKER,
                    "Altavoz de prueba",
                    0x24_0414,
                    [speaker].into(),
                ),
                fake(
                    What::Phone,
                    PHONE,
                    "Móvil de prueba",
                    0x5A_020C,
                    phone.into(),
                ),
                fake(
                    What::OldMouse,
                    OLD_MOUSE,
                    "Ratón antiguo",
                    0x00_0580,
                    input("Ratón"),
                ),
                fake(
                    What::LowMouse,
                    LOW_MOUSE,
                    "Ratón de bajo consumo",
                    0,
                    Vec::new(),
                ),
                fake(What::Sensor, SENSOR, "Termómetro", 0, Vec::new()),
            ]),
            now: 0,
            later: Vec::new(),
            out: VecDeque::new(),
            handles: 0x40,
            visibility: 0,
            is_scanning: false,
            inquiry: false,
            low_target: None,
            log: Vec::new(),
            sound: Vec::new(),
            has_low_screen: false,
            is_low_old: false,
            pin: "0000".into(),
        }
    }
}

impl Fake {
    /// It no longer remembers with whom it was paired.
    pub fn forget(&mut self) {
        self.key = None;
    }
}

/// What two of the made-up public keys share. Nobody has to be protected from anybody here.
fn share(a: &[u8], b: &[u8]) -> [u8; 32] {
    core::array::from_fn(|at| a[at] ^ b[at])
}

fn half(key: &[u8]) -> crypto::Half {
    core::array::from_fn(|at| key[31 - at])
}

const RADIO_KEY: [u8; 64] = [0x35; 64];
const DEVICE_KEY: [u8; 64] = [0x9A; 64];

impl Simulator {
    pub fn device(&mut self, address: Address) -> &mut Fake {
        let found = self
            .devices
            .iter_mut()
            .find(|device| device.address == address);
        found.expect("no such device")
    }

    fn at_handle(&self, handle: u16) -> Option<usize> {
        let is_it = |device: &Fake| {
            device
                .link
                .as_ref()
                .is_some_and(|link| link.handle == handle & 0xFFF)
        };
        self.devices.iter().position(is_it)
    }

    fn send(&mut self, code: u8, parameters: &[u8]) {
        self.out.push_back(hci::event(code, parameters));
    }

    fn complete(&mut self, order: u16, parameters: impl AsRef<[u8]>) {
        let message = Vec::from([1]).put(order.to_le_bytes()).put(parameters);
        self.send(happening::COMMAND_COMPLETE, &message);
    }

    fn status(&mut self, order: u16, status: u8) {
        self.send(
            happening::COMMAND_STATUS,
            &Vec::from([status, 1]).put(order.to_le_bytes()),
        );
    }

    fn after(&mut self, milliseconds: u64, later: Later) {
        self.later.push((self.now + milliseconds, later));
    }

    fn send_after(&mut self, milliseconds: u64, code: u8, parameters: &[u8]) {
        self.after(milliseconds, Later::Send(hci::event(code, parameters)));
    }

    pub fn send_next(&mut self) -> Option<Packet> {
        self.out.pop_front()
    }

    /// A paired device looks for the computer, as when it is turned on.
    pub fn call(&mut self, address: Address) {
        self.after(0, Later::Call(address));
    }

    /// Goes out of reach.
    pub fn turn_off(&mut self, address: Address) {
        self.device(address).is_on = false;
        self.lose(address, 0x08);
    }

    fn lose(&mut self, address: Address, reason: u8) {
        if let Some(link) = self.device(address).link.take() {
            let message = Vec::from([0]).put(link.handle.to_le_bytes()).put([reason]);
            self.send(happening::DISCONNECTED, &message);
        }
    }

    /// A key that is pressed and released, by its number in the reports.
    pub fn press(&mut self, address: Address, modifiers: u8, key: u8, after: u64) {
        self.after(
            after,
            Later::Input(address, [1, modifiers, 0, key, 0, 0, 0, 0, 0].into()),
        );
        self.after(
            after + 40,
            Later::Input(address, [1, 0, 0, 0, 0, 0, 0, 0, 0].into()),
        );
    }

    pub fn move_mouse(&mut self, address: Address, report: [u8; 4], after: u64) {
        self.after(after, Later::Input(address, Vec::from([2]).put(report)));
    }

    pub fn tick(&mut self, now: u64) {
        self.now = now;
        loop {
            let due = |(when, _): &&(u64, Later)| *when <= now;
            let Some(first) = self.later.iter().filter(due).map(|(when, _)| *when).min() else {
                break;
            };
            let at = self.later.iter().position(|(when, _)| *when == first);
            let (_, later) = self.later.remove(at.expect("it was there"));
            self.happen(later);
        }
    }

    fn happen(&mut self, later: Later) {
        match later {
            Later::Send(packet) => self.out.push_back(packet),
            Later::InquiryEnds => {
                if core::mem::take(&mut self.inquiry) {
                    self.send(happening::INQUIRY_COMPLETE, &[0]);
                }
            }
            Later::Report(at) => self.report(at),
            Later::Call(address) => {
                let class = self.device(address).class;
                let message = Vec::from(wire::address(address))
                    .put(&class.to_le_bytes()[..3])
                    .put([1]);
                if self.visibility & 2 == 0 {
                    self.log.push("nobody answers".into());
                    return;
                }
                self.send(happening::CONNECTION_REQUEST, &message);
            }
            Later::Input(address, report) => self.input(address, &report),
            Later::Agreed(address) => self.agreed(address),
        }
    }

    fn input(&mut self, address: Address, report: &[u8]) {
        let device = self.device(address);
        let is_low = device.what == What::LowMouse;
        let Some(link) = device.link.as_mut().filter(|link| link.is_encrypted) else {
            return;
        };
        if is_low {
            if let Some(message) = mouse_attributes().notify(0x2A33, &report[1..]) {
                link.channels.send(l2cap::ATTRIBUTES, &message);
            }
        } else if let Some(channel) = link.channels.open_for(purpose::HID_INTERRUPT) {
            link.channels.send(channel, &Vec::from([0xA1]).put(report));
        }
        self.flush(address);
    }

    fn report(&mut self, at: usize) {
        if !self.is_scanning && self.low_target.is_none() {
            return;
        }
        self.after(200, Later::Report(at));
        let device = &self.devices[at];
        if !device.is_on || device.link.is_some() {
            return;
        }
        let (address, address_seen) = (device.address, seen(device.address));
        if self.low_target == Some(address_seen) {
            self.low_target = None;
            let handle = self.link(address, true);
            let message = Vec::from([happening::LOW_CONNECTED, 0])
                .put(handle.to_le_bytes())
                .put([0, 1])
                .put(wire::address(address_seen))
                .put([24, 0, 0, 0, 0x90, 1, 0]);
            self.send(happening::LOW, &message);
            return;
        }
        if !self.is_scanning {
            return;
        }
        // What it offers and what it looks like: a mouse, or a thermometer.
        let (services, appearance) = match device.what {
            What::LowMouse => ([0x12, 0x18], [0xC2, 3]),
            _ => ([0x0F, 0x18], [0, 3]),
        };
        let name = device.name.as_bytes();
        let parts = [
            (
                0,
                Vec::from([2, 1, 6, 3, 3])
                    .put(services)
                    .put([3, 0x19])
                    .put(appearance),
            ),
            (4, Vec::from([name.len() as u8 + 1, 9]).put(name)),
        ];
        for (kind, data) in parts {
            let message = Vec::from([happening::LOW_REPORT, 1, kind, 1])
                .put(wire::address(address_seen))
                .put([data.len() as u8])
                .put(data)
                .put([-60i8 as u8]);
            self.send(happening::LOW, &message);
        }
    }

    fn link(&mut self, address: Address, is_low: bool) -> u16 {
        self.handles += 1;
        let handle = self.handles;
        self.device(address).link = Some(Link {
            handle,
            channels: Channels::new(is_low),
            received: Vec::new(),
            is_encrypted: false,
            audio: None,
            decoder: sbc::Decoder::default(),
            guard: Guard::default(),
        });
        handle
    }

    pub fn receive(&mut self, packet: &Packet) {
        let mut reader = Reader(&packet.data);
        match packet.kind {
            Kind::Command => {
                let order = reader.u16().expect("an order");
                let size = reader.u8().expect("a size") as usize;
                assert_eq!(size, reader.0.len(), "order {order:#x}");
                if self.obey(order, reader).is_none() {
                    panic!("order {order:#x}: {:x?}", packet.data);
                }
            }
            Kind::Data => {
                self.data(reader);
            }
            _ => panic!("{packet:?}"),
        }
    }

    fn obey(&mut self, code: u16, mut reader: Reader) -> Option<()> {
        match code {
            order::RESET => {
                self.out.clear();
                self.later.clear();
                (self.is_scanning, self.inquiry, self.low_target) = (false, false, None);
                self.visibility = 0;
                for device in &mut self.devices {
                    device.link = None;
                }
                self.complete(code, [0]);
            }
            order::READ_VERSION => self.complete(code, [0, 12, 1, 0, 12, 0xFF, 0xFF, 2, 0]),
            order::READ_COMMANDS => {
                let mut commands = [0; 65];
                commands[35] = 0b110;
                self.complete(code, commands);
            }
            order::READ_FEATURES => {
                let features = 1u64 << 38 | 1 << 54;
                self.complete(code, Vec::from([0]).put(features.to_le_bytes()));
            }
            order::READ_ADDRESS => self.complete(code, Vec::from([0]).put(wire::address(RADIO))),
            order::READ_BUFFERS => {
                let message = Vec::from([0])
                    .put(ROOM.0.to_le_bytes())
                    .put([64])
                    .put(ROOM.1.to_le_bytes())
                    .put([0, 0]);
                self.complete(code, message);
            }
            order::LOW_READ_BUFFERS => {
                let message = Vec::from([0])
                    .put(LOW_ROOM.0.to_le_bytes())
                    .put([LOW_ROOM.1]);
                self.complete(code, message);
            }
            order::SCAN_ENABLE => {
                self.visibility = reader.u8()?;
                self.log.push(format!("visibility {}", self.visibility));
                self.complete(code, [0]);
            }
            order::WRITE_NAME => {
                let name = wire::name(reader.take(248)?);
                self.log.push(format!("name {name}"));
                self.complete(code, [0]);
            }
            order::INQUIRY => {
                self.status(code, 0);
                self.inquiry = true;
                let mut wait = 100;
                for device in &self.devices {
                    if !device.is_on || device.link.is_some() || device.class == 0 {
                        continue;
                    }
                    let mut message = Vec::from([1])
                        .put(wire::address(device.address))
                        .put([1, 0])
                        .put(&device.class.to_le_bytes()[..3])
                        .put([0x34, 0x12, -50i8 as u8]);
                    let mut code = happening::INQUIRY_RESULT_STRENGTH;
                    // The rest do not say their name: it has to be asked for.
                    if matches!(device.what, What::Keyboard | What::Phone) {
                        code = happening::INQUIRY_RESULT_EXTENDED;
                        let name = device.name.as_bytes();
                        message = message.put([name.len() as u8 + 1, 9]).put(name);
                        message.resize(255, 0);
                    }
                    self.later
                        .push((self.now + wait, Later::Send(hci::event(code, &message))));
                    wait += 100;
                }
                self.after(5120, Later::InquiryEnds);
            }
            order::INQUIRY_CANCEL => {
                let is_going = core::mem::take(&mut self.inquiry);
                self.later.retain(|(_, later)| {
                    !matches!(later, Later::InquiryEnds)
                        && !matches!(later, Later::Send(packet) if [0x22, 0x2F].contains(&packet.data[0]))
                });
                self.complete(code, [if is_going { 0 } else { 0x0C }]);
            }
            order::REMOTE_NAME => {
                let address = reader.address()?;
                self.status(code, 0);
                let mut message = Vec::from([0])
                    .put(wire::address(address))
                    .put(self.device(address).name);
                message.resize(255, 0);
                self.send_after(150, happening::REMOTE_NAME, &message);
            }
            order::CREATE_CONNECTION => {
                let address = reader.address()?;
                assert!(!self.inquiry, "connecting while looking");
                self.status(code, 0);
                let known = self.devices.iter().find(|device| device.address == address);
                let is_there = known.is_some_and(|device| device.is_on && device.link.is_none());
                let (status, handle) = match is_there {
                    true => (0, self.link(address, false)),
                    false => (0x04, 0),
                };
                let message = Vec::from([status])
                    .put(handle.to_le_bytes())
                    .put(wire::address(address))
                    .put([1, 0]);
                let wait = if is_there { 80 } else { 5120 };
                self.send_after(wait, happening::CONNECTION_COMPLETE, &message);
            }
            order::ACCEPT_CONNECTION => {
                let address = reader.address()?;
                self.status(code, 0);
                let handle = self.link(address, false);
                let message = Vec::from([0])
                    .put(handle.to_le_bytes())
                    .put(wire::address(address))
                    .put([1, 0]);
                self.send(happening::CONNECTION_COMPLETE, &message);
                let device = self.device(address);
                let (what, is_paired) = (device.what, device.key.is_some());
                match what {
                    // It wants to pair.
                    What::Phone if !is_paired => self.ask_key(address),
                    What::Speaker => {
                        let link = device.link.as_mut()?;
                        link.channels.open(purpose::AUDIO);
                    }
                    What::Keyboard | What::OldMouse => {
                        let link = device.link.as_mut()?;
                        link.channels.open(purpose::HID_CONTROL);
                    }
                    _ => {}
                }
                self.flush(address);
            }
            order::REJECT_CONNECTION => {
                self.status(code, 0);
                self.log.push("rejected".into());
            }
            order::DISCONNECT => {
                let handle = reader.u16()?;
                let reason = reader.u8()?;
                assert_eq!(reason, 0x13);
                match self.at_handle(handle) {
                    Some(at) => {
                        self.status(code, 0);
                        self.lose(self.devices[at].address, 0x16);
                    }
                    None => self.status(code, 0x02),
                }
            }
            order::AUTHENTICATE => {
                let at = self.at_handle(reader.u16()?);
                self.status(code, if at.is_some() { 0 } else { 2 });
                if let Some(at) = at {
                    self.ask_key(self.devices[at].address);
                }
            }
            order::LINK_KEY_REPLY => {
                let address = reader.address()?;
                let key = reader.u128()?;
                self.complete(code, Vec::from([0]).put(wire::address(address)));
                let device = self.device(address);
                let status = match device.key {
                    Some(own) if own == key => 0,
                    Some(_) => 0x05,
                    None => 0x06,
                };
                self.authenticated(address, status);
            }
            order::LINK_KEY_REFUSE => {
                let address = reader.address()?;
                self.complete(code, Vec::from([0]).put(wire::address(address)));
                match self.device(address).what {
                    What::OldMouse => self.send(happening::PIN_REQUEST, &wire::address(address)),
                    _ => self.send(happening::ABILITIES_REQUEST, &wire::address(address)),
                }
            }
            order::ABILITIES_REPLY => {
                let address = reader.address()?;
                self.complete(code, Vec::from([0]).put(wire::address(address)));
                assert_eq!(reader.u8()?, 1, "what can be done here");
                let ability = match self.device(address).what {
                    What::Keyboard => 2,
                    What::Phone => 1,
                    _ => 3,
                };
                let message = Vec::from(wire::address(address)).put([ability, 0, 3]);
                self.send(happening::ABILITIES_RESPONSE, &message);
                let number: u32 = 246_810;
                let message = Vec::from(wire::address(address)).put(number.to_le_bytes());
                if ability == 2 {
                    self.send(happening::PASSKEY_SHOWN, &message);
                    // Somebody types it.
                    self.after(1500, Later::Agreed(address));
                } else {
                    self.send(happening::CONFIRMATION_REQUEST, &message);
                }
            }
            order::ABILITIES_REFUSE | order::CONFIRMATION_REFUSE | order::PIN_REFUSE => {
                let address = reader.address()?;
                self.complete(code, Vec::from([0]).put(wire::address(address)));
                self.log.push("pairing refused".into());
                if code != order::PIN_REFUSE {
                    let message = Vec::from([0x05]).put(wire::address(address));
                    self.send(happening::PAIRING_COMPLETE, &message);
                }
                self.authenticated(address, 0x05);
            }
            order::CONFIRMATION_REPLY => {
                let address = reader.address()?;
                self.complete(code, Vec::from([0]).put(wire::address(address)));
                self.after(100, Later::Agreed(address));
            }
            order::PIN_REPLY => {
                let address = reader.address()?;
                let size = reader.u8()? as usize;
                let pin = &reader.take(16)?[..size];
                self.complete(code, Vec::from([0]).put(wire::address(address)));
                match pin == self.pin.as_bytes() {
                    true => self.agreed(address),
                    false => self.authenticated(address, 0x05),
                }
            }
            order::ENCRYPT => {
                let handle = reader.u16()?;
                self.status(code, 0);
                let at = self.at_handle(handle)?;
                self.encrypted(at, 0);
            }
            order::READ_KEY_SIZE => {
                let handle = reader.u16()?;
                self.complete(code, Vec::from([0]).put(handle.to_le_bytes()).put([16]));
            }
            order::LOW_SCAN_ENABLE => {
                let is_on = reader.u8()? != 0;
                self.complete(code, [0]);
                if is_on && !core::mem::replace(&mut self.is_scanning, true) {
                    self.start_reports();
                }
                self.is_scanning = is_on;
            }
            order::LOW_CREATE_CONNECTION => {
                assert!(!self.is_scanning, "connecting while listening");
                reader.take(6)?;
                self.low_target = Some(reader.address()?);
                assert_eq!(reader.0.len(), 13);
                self.status(code, 0);
                self.start_reports();
            }
            order::LOW_CREATE_CANCEL => {
                let is_going = self.low_target.take().is_some();
                self.complete(code, [if is_going { 0 } else { 0x0C }]);
                if is_going {
                    let mut message = Vec::from([happening::LOW_CONNECTED, 2]);
                    message.resize(19, 0);
                    self.send(happening::LOW, &message);
                }
            }
            order::LOW_PUBLIC_KEY => {
                self.status(code, 0);
                let message = Vec::from([happening::LOW_PUBLIC_KEY, 0]).put(RADIO_KEY);
                self.send_after(60, happening::LOW, &message);
            }
            order::LOW_SHARED_KEY => {
                self.status(code, 0);
                let shared = share(&RADIO_KEY, reader.take(64)?);
                let message = Vec::from([happening::LOW_SHARED_KEY, 0]).put(shared);
                self.send_after(60, happening::LOW, &message);
            }
            order::LOW_ENCRYPT => {
                let handle = reader.u16()?;
                let (random, name, key) = (reader.u64()?, reader.u16()?, reader.u128()?);
                self.status(code, 0);
                let at = self.at_handle(handle)?;
                let device = &self.devices[at];
                let own = match &device.link {
                    Some(link) if link.guard.key != 0 => Some(link.guard.key),
                    _ => device.key,
                };
                let is_named = (random, name) == (0, 0) || self.is_low_old;
                match own {
                    Some(own) if own == key && is_named => self.encrypted(at, 0),
                    _ => {
                        self.encrypted(at, 0x06);
                        self.lose(self.devices[at].address, 0x3D);
                    }
                }
            }
            // Of these, only that they have been said.
            order::EVENT_MASK
            | order::WRITE_CLASS
            | order::SIMPLE_PAIRING
            | order::INQUIRY_MODE
            | order::PAGE_TIMEOUT
            | order::DEFAULT_POLICY
            | order::LOW_EVENT_MASK
            | order::LOW_SUPPORTED
            | order::WRITE_EXTENDED
            | order::LOW_SCAN_PARAMETERS => self.complete(code, [0]),
            order::REMOTE_NAME_CANCEL | order::CREATE_CONNECTION_CANCEL => self.complete(code, [0]),
            _ => return None,
        }
        Some(())
    }

    fn start_reports(&mut self) {
        self.later
            .retain(|(_, later)| !matches!(later, Later::Report(_)));
        for at in 0..self.devices.len() {
            if self.devices[at].class == 0 {
                self.after(100, Later::Report(at));
            }
        }
    }

    fn ask_key(&mut self, address: Address) {
        self.send(happening::LINK_KEY_REQUEST, &wire::address(address));
    }

    /// Both sides have said yes.
    fn agreed(&mut self, address: Address) {
        let device = self.device(address);
        let Some(link) = &device.link else { return };
        let kind = if device.what == What::Speaker { 4 } else { 5 };
        let is_old = device.what == What::OldMouse;
        let key = u128::from(address) << 32 | u128::from(link.handle);
        device.key = Some(key);
        if !is_old {
            self.send(
                happening::PAIRING_COMPLETE,
                &Vec::from([0]).put(wire::address(address)),
            );
        }
        let message = Vec::from(wire::address(address))
            .put(key.to_le_bytes())
            .put([if is_old { 0 } else { kind }]);
        self.send(happening::LINK_KEY, &message);
        self.authenticated(address, 0);
    }

    fn authenticated(&mut self, address: Address, status: u8) {
        if let Some(link) = &self.device(address).link {
            let message = Vec::from([status]).put(link.handle.to_le_bytes());
            self.send(happening::AUTHENTICATED, &message);
        }
    }

    fn encrypted(&mut self, at: usize, status: u8) {
        let device = &mut self.devices[at];
        let address = device.address;
        let Some(link) = &mut device.link else { return };
        link.is_encrypted = status == 0;
        let message = Vec::from([status])
            .put(link.handle.to_le_bytes())
            .put([link.is_encrypted.into()]);
        self.send(happening::ENCRYPTION_CHANGE, &message);
        // The keys of low energy are given once nobody can listen.
        let is_old = self.is_low_old;
        let device = self.device(address);
        let Some(link) = device.link.as_mut().filter(|link| link.guard.key != 0) else {
            return;
        };
        link.guard.key = 0;
        let mut all = Vec::new();
        if is_old {
            let key = 0xABCD_u128 << 100 | 7;
            device.key = Some(key);
            all.push(Vec::from([6]).put(key.to_le_bytes()));
            all.push(Vec::from([7, 9, 0]).put(77u64.to_le_bytes()));
        }
        all.push(Vec::from([8]).put(IDENTITY.to_le_bytes()));
        all.push(Vec::from([9, 1]).put(wire::address(LOW_MOUSE)));
        for message in all {
            link.channels.send(l2cap::SECURITY, &message);
        }
        self.flush(address);
    }

    /// Sends to the computer what a device has written.
    fn flush(&mut self, address: Address) {
        let device = self.device(address);
        let Some(link) = &mut device.link else { return };
        let mut packets = Vec::new();
        while let Some(message) = link.channels.out.pop_front() {
            for (number, piece) in message.chunks(27).enumerate() {
                let place = if number == 0 {
                    hci::PIECE_FIRST_RECEIVED
                } else {
                    hci::PIECE_NEXT
                };
                packets.push(hci::data(link.handle, place, piece));
            }
        }
        self.out.extend(packets);
    }

    fn data(&mut self, mut reader: Reader) -> Option<()> {
        let (first, size) = (reader.u16()?, reader.u16()?);
        assert_eq!(size as usize, reader.0.len());
        // The room is given back later, as in the real ones.
        let done = Vec::from([1])
            .put((first & 0xFFF).to_le_bytes())
            .put([1, 0]);
        self.send_after(5, happening::PACKETS_DONE, &done);
        let at = self.at_handle(first)?;
        let is_low = self.devices[at].class == 0;
        assert!(size <= if is_low { LOW_ROOM.0 } else { ROOM.0 });
        let device = &mut self.devices[at];
        let address = device.address;
        let link = device.link.as_mut()?;
        if first >> 12 & 3 == hci::PIECE_NEXT {
            assert!(!link.received.is_empty());
        } else {
            link.received.clear();
        }
        link.received.extend(reader.0);
        if link.received.len() < 4 + Reader(&link.received).u16()? as usize {
            return None;
        }
        let message = core::mem::take(&mut link.received);
        for happening in link.channels.receive(&message) {
            self.told(address, happening);
        }
        self.flush(address);
        Some(())
    }

    fn told(&mut self, address: Address, happening: Happening) -> Option<()> {
        let is_old = self.is_low_old;
        let has_screen = self.has_low_screen;
        let at = self
            .devices
            .iter()
            .position(|device| device.address == address)?;
        let device = &mut self.devices[at];
        let link = device.link.as_mut()?;
        match happening {
            Happening::Asked { here, purpose } => {
                let is_good = match purpose {
                    purpose::DISCOVERY => true,
                    // Those who do not hide do not get in.
                    _ if !link.is_encrypted => false,
                    purpose::HID_CONTROL | purpose::HID_INTERRUPT => {
                        matches!(device.what, What::Keyboard | What::OldMouse)
                    }
                    purpose::AUDIO => device.what == What::Speaker,
                    _ => false,
                };
                match is_good {
                    true => link.channels.accept(here),
                    false => link.channels.refuse(here),
                }
            }
            Happening::Opened {
                here,
                purpose,
                is_ours,
            } => match purpose {
                purpose::HID_CONTROL if is_ours => {
                    link.channels.open(purpose::HID_INTERRUPT);
                }
                purpose::HID_INTERRUPT => self.log.push(format!("{} open", device.name)),
                purpose::AUDIO if link.audio.is_none() => {
                    let mut session = avdtp::Session::new(true);
                    if is_ours {
                        session.begin();
                        for message in core::mem::take(&mut session.out) {
                            link.channels.send(here, &message);
                        }
                    }
                    link.audio = Some((here, session));
                }
                purpose::AUDIO => self.log.push(format!("{} open", device.name)),
                _ => {}
            },
            Happening::Closed { .. } | Happening::Rhythm(_) => {}
            Happening::Data { here, data } => match (link.channels.purpose(here), here) {
                (_, l2cap::SECURITY) => {
                    let seen = seen(address);
                    let answers = guard(&mut link.guard, &data, seen, has_screen, is_old);
                    if link.guard.check != 0 && !is_old {
                        device.key = Some(link.guard.key);
                    }
                    for answer in answers {
                        link.channels.send(here, &answer);
                    }
                }
                (_, l2cap::ATTRIBUTES) => {
                    let is_mouse = device.what == What::LowMouse;
                    let mut server = match is_mouse {
                        true => mouse_attributes(),
                        false => gatt::Server::new(&[
                            (0x1800, &[(0x2A00, "Termómetro".as_bytes(), false)]),
                            (0x180F, &[(0x2A19, &[77], true)]),
                        ]),
                    };
                    if data[0] == 0x12 && data[3..] == [1, 0] {
                        self.log.push(format!("{} open", device.name));
                    }
                    if let Some(answer) = server.answer(&data) {
                        link.channels.send(here, &answer);
                    }
                }
                (Some(purpose::DISCOVERY), _) => {
                    let answer = sdp::answer(&device.records, &data, 64);
                    link.channels.send(here, &answer);
                }
                (Some(purpose::HID_CONTROL), _) => {
                    self.log.push(format!("{} control {data:x?}", device.name));
                    link.channels.send(here, &[0]);
                }
                (Some(purpose::HID_INTERRUPT), _) => {
                    self.log.push(format!("{} lights {data:x?}", device.name));
                }
                (Some(purpose::AUDIO), _) => {
                    let (signals, session) = link.audio.as_mut()?;
                    if here == *signals {
                        session.receive(&data);
                        for message in core::mem::take(&mut session.out) {
                            link.channels.send(here, &message);
                        }
                        if core::mem::take(&mut session.opens_media) {
                            link.channels.open(purpose::AUDIO);
                        }
                    } else {
                        assert_eq!(session.state, avdtp::State::Streaming);
                        for frame in avdtp::unpack(&data)? {
                            self.sound.extend(link.decoder.decode(frame)?);
                        }
                    }
                }
                _ => {}
            },
        }
        Some(())
    }
}

/// The address with which a device is seen.
fn seen(address: Address) -> Address {
    if address == LOW_MOUSE {
        LOW_MOUSE_SEEN
    } else {
        address
    }
}

/// What the low energy mouse has. It does not remember what is written: it always notifies.
fn mouse_attributes() -> gatt::Server {
    let mut server = gatt::Server::new(&[
        (
            0x1800,
            &[(0x2A00, "Ratón de bajo consumo".as_bytes(), false)],
        ),
        (0x1812, &[(0x2A4E, &[1], false), (0x2A33, &[], true)]),
    ]);
    let last = server.0.last_mut().expect("the switch");
    last.1 = [1, 0].into();
    server
}

/// Answers a pairing: with its public key or in the old way, and with a screen or without anything.
fn guard(
    guard: &mut Guard,
    data: &[u8],
    seen: Address,
    has_screen: bool,
    is_old: bool,
) -> Vec<Vec<u8>> {
    /// What the screen shows.
    const NUMBER: u32 = 135_790;
    const RANDOM: u128 = 0x0F0E_0D0C_0B0A_0908_0706_0504_0302_0100;
    let sides = ((false, RADIO), (true, seen));
    let mut reader = Reader(&data[1..]);
    let message = |code: u8, value: u128| Vec::from([code]).put(value.to_le_bytes());
    let number = if has_screen { NUMBER } else { 0 };
    let bit = |round: u32| {
        if has_screen {
            0x80 | (number >> round & 1) as u8
        } else {
            0
        }
    };
    let (ours, theirs) = (half(&DEVICE_KEY), half(&RADIO_KEY));
    match data[0] {
        1 => {
            let (ability, secure) = (if has_screen { 0 } else { 3 }, if is_old { 0 } else { 8 });
            *guard = Guard {
                request: data.try_into().expect("a request"),
                response: [2, ability, 0, 1 | 4 | secure, 16, 0, 3],
                random: RANDOM,
                ..Guard::default()
            };
            [guard.response.into()].into()
        }
        0x0C => {
            let mut answers = Vec::from([Vec::from([0x0C]).put(DEVICE_KEY)]);
            if !has_screen {
                answers.push(message(
                    3,
                    crypto::commit_key(&ours, &theirs, guard.random, 0),
                ));
            }
            answers
        }
        3 => {
            guard.host_commitment = reader.u128().expect("a commitment");
            let commitment = match is_old {
                true => {
                    let messages = (&guard.request, &guard.response);
                    crypto::commit(number.into(), guard.random, messages, sides)
                }
                false => crypto::commit_key(&ours, &theirs, guard.random, bit(guard.round)),
            };
            [message(3, commitment)].into()
        }
        4 => {
            guard.host_random = reader.u128().expect("a number");
            let random = guard.random;
            if is_old {
                let messages = (&guard.request, &guard.response);
                let expected = crypto::commit(number.into(), guard.host_random, messages, sides);
                assert_eq!(expected, guard.host_commitment);
                guard.key = crypto::short_term_key(number.into(), random, guard.host_random);
            } else if has_screen {
                let expected =
                    crypto::commit_key(&theirs, &ours, guard.host_random, bit(guard.round));
                if expected != guard.host_commitment {
                    return [[5, 4].into()].into();
                }
                guard.round += 1;
                if guard.round < 20 {
                    guard.random += 1;
                }
            }
            [message(4, random)].into()
        }
        0x0D => {
            let mut shared = share(&RADIO_KEY, &DEVICE_KEY);
            shared.reverse();
            let numbers = (guard.host_random, guard.random);
            let (check, key) = crypto::derive(&shared, numbers, sides);
            let abilities = |message: &[u8; 7]| [message[3], message[2], message[1]];
            let secret = u128::from(number);
            let theirs = (guard.host_random, guard.random, secret);
            let expected = crypto::check(check, theirs, abilities(&guard.request), sides);
            assert_eq!(expected, reader.u128().expect("a check"));
            let own = (guard.random, guard.host_random, secret);
            guard.check = crypto::check(check, own, abilities(&guard.response), (sides.1, sides.0));
            guard.key = key;
            [message(0x0D, guard.check)].into()
        }
        _ => Vec::new(),
    }
}
