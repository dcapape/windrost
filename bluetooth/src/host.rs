//! What makes a radio useful: turning it on, looking for devices, pairing with them, using what they
//! have and remembering them. It does one thing at a time with the radio, as many of them demand.

use crate::hci::{self, Kind, Packet, failure, happening, order};
use crate::hid::{self, Input, Keyboard, Repetition};
use crate::l2cap::{self, Channels, purpose};
use crate::sdp::{self, Record};
use crate::smp::{self, Ask, Pairing, Step};
use crate::wire::{self, Reader, Write};
use crate::{Address, avdtp, gatt, saved, service};
use alloc::collections::VecDeque;
use alloc::string::String;
use alloc::vec::Vec;

/// How long things are given, in milliseconds.
const FOR_THE_RADIO: u64 = 5_000;
const FOR_A_LOW_CONNECTION: u64 = 15_000;
const FOR_AN_ANSWER: u64 = 30_000;
const FOR_A_TASK: u64 = 60_000;
/// One that does not answer is started again.
const UNTIL_TRYING_AGAIN: u64 = 10_000;
/// Until the sound stops being sent if there is only silence.
const OF_SILENCE: u64 = 5_000;
/// What headphones that connect are given to start on their own.
const OF_COURTESY: u64 = 2_000;
/// Those that are seen and are not paired are forgotten.
const UNTIL_FORGOTTEN: u64 = 180_000;
/// If something is lost it is better to lose sound than to hear it late.
const MOST_WAITING: usize = 24;
const LARGEST_MESSAGE: usize = 4096;

#[derive(Clone, PartialEq, Debug)]
pub enum Key {
    Classic { key: [u8; 16], kind: u8 },
    Low(smp::Keys),
}

/// What is wanted of a device.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Task {
    Pair,
    Connect,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    pub address: Address,
    pub is_low: bool,
    pub is_random: bool,
    pub class: u32,
    pub appearance: u16,
    pub name: String,
    pub services: Vec<u16>,
    pub key: Option<Key>,
    pub rssi: i8,
    /// When it was seen and used for the last time, or zero.
    pub seen: u64,
    pub used: u64,
    pub task: Option<Task>,
    /// Why the last thing that was asked for did not work.
    pub trouble: u8,
    /// There is a connection, and through it a keyboard, a mouse or a loudspeaker is being used.
    pub is_connected: bool,
    pub is_working: bool,
    /// The address with which it is seen now, if it is one of those that change.
    pub air: Option<Address>,
    pub(crate) pages: u8,
    pub(crate) clock: u16,
    pub(crate) is_name_asked: bool,
    pub(crate) task_end: u64,
    /// The user has disconnected it: it is not looked for.
    pub(crate) is_apart: bool,
    /// The number that they almost all have did not work: the user is asked.
    pub(crate) has_own_pin: bool,
}

impl Device {
    pub fn new(address: Address, is_low: bool) -> Self {
        Self {
            address,
            is_low,
            is_random: false,
            class: 0,
            appearance: 0,
            name: String::new(),
            services: Vec::new(),
            key: None,
            rssi: 0,
            seen: 0,
            used: 0,
            task: None,
            trouble: 0,
            is_connected: false,
            is_working: false,
            air: None,
            pages: 1,
            clock: 0,
            is_name_asked: false,
            task_end: 0,
            is_apart: false,
            has_own_pin: false,
        }
    }

    pub fn has(&self, service: u16) -> bool {
        self.services.contains(&service)
    }

    pub fn is_paired(&self) -> bool {
        self.key.is_some()
    }

    fn is_input(&self) -> bool {
        self.has(service::HUMAN_INTERFACE) || self.has(service::HUMAN_INTERFACE_LOW)
    }

    /// The major class, and inside it what each one uses.
    fn kind(&self) -> (u32, u32) {
        (self.class >> 8 & 0x1F, self.class >> 2 & 0x3F)
    }
}

const AUDIO_CLASS: u32 = 4;
const INPUT_CLASS: u32 = 5;
const KEYBOARD_BIT: u32 = 0x10;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Asked {
    /// The same number is seen in both.
    Compare(u32),
    /// A device wants to pair, and there is nothing to compare.
    Consent,
    /// The text that the device has in its papers.
    TypePin,
    /// The six digits that the device shows.
    TypeNumber,
    /// What has to be typed in the device. It is not answered.
    Show(u32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Question {
    pub address: Address,
    pub asked: Asked,
    /// To tell apart two that are the same.
    pub serial: u32,
    until: u64,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Answer {
    No,
    Yes,
    Pin(Vec<u8>),
    Number(u32),
}

/// Who is on the other side of a question.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Asker {
    Confirmation,
    Pin,
    Passkey,
    Low,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Power {
    Off,
    Starting,
    On,
    /// It does not answer.
    Broken,
}

/// What the radio says of itself.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Radio {
    pub address: Address,
    pub version: u8,
    pub subversion: u16,
    pub maker: u16,
    pub has_low: bool,
    /// It can make the public keys of low energy.
    has_keys: bool,
    can_not_flush: bool,
    /// Size of the pieces and how many fit in it, for each kind of connection.
    room: (usize, usize),
    low_room: (usize, usize),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Busy {
    Inquiring,
    Naming(Address),
    Connecting(Address),
    LowConnecting(Address, u64),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Scan {
    None,
    /// Only listens, for those that are already known.
    Quiet,
    Asking,
}

struct Link {
    handle: u16,
    address: Address,
    is_low: bool,
    channels: Channels,
    received: Vec<u8>,
    out: VecDeque<Packet>,
    in_flight: usize,
    is_authenticating: bool,
    is_encrypted: bool,
    /// Channels that wait for the connection to be secured.
    held: Vec<u16>,
    question: Option<(u16, sdp::Question)>,
    pairing: Option<Pairing>,
    attributes: Option<gatt::Client>,
    keyboard: Keyboard,
    audio: Option<(u16, avdtp::Session)>,
    packer: avdtp::Packer,
    heard: u64,
    begins: Option<u64>,
    /// The device cannot show anything nor be typed on.
    is_mute: bool,
    /// What it wants to be left in it.
    binding: u8,
    is_pairing: bool,
}

pub struct Host {
    random: fn() -> Option<u64>,
    now: u64,
    pub radio: Radio,
    pub power: Power,
    name: String,
    is_discoverable: bool,
    is_connectable: bool,
    /// The one that has been told to the radio.
    visibility: Option<u8>,
    commands: VecDeque<Packet>,
    credits: u8,
    sent: Option<u64>,
    rests_until: u64,
    free: usize,
    low_free: usize,
    turn: usize,
    links: Vec<Link>,
    devices: Vec<Device>,
    busy: Option<Busy>,
    is_cancelling: bool,
    scan: Scan,
    search_end: Option<u64>,
    question: Option<(Question, Asker)>,
    serial: u32,
    repetition: Repetition,
    lights: u8,
    inputs: Vec<Input>,
    needs_saving: bool,
    records: Vec<Record>,
}

/// The last order of those that start the radio.
const LAST_ORDER: u16 = order::LOW_SUPPORTED;

impl Host {
    /// `random` gives numbers that nobody can guess, or nothing if there is no way.
    pub fn new(random: fn() -> Option<u64>) -> Self {
        let source = Record::new(
            0x10000,
            service::AUDIO_SOURCE,
            purpose::AUDIO,
            (0x110D, 0x0103),
            "Audio",
        );
        Self {
            random,
            now: 0,
            radio: Radio::default(),
            power: Power::Off,
            name: "windrost".into(),
            is_discoverable: false,
            is_connectable: true,
            visibility: None,
            commands: VecDeque::new(),
            credits: 1,
            sent: None,
            rests_until: 0,
            free: 0,
            low_free: 0,
            turn: 0,
            links: Vec::new(),
            devices: Vec::new(),
            busy: None,
            is_cancelling: false,
            scan: Scan::None,
            search_end: None,
            question: None,
            serial: 0,
            repetition: (500, 33),
            lights: 0,
            inputs: Vec::new(),
            needs_saving: false,
            records: [source].into(),
        }
    }

    // What whoever uses it asks for.

    pub fn start(&mut self) {
        self.forget_all();
        self.power = Power::Starting;
        let class: u32 = 0x20_0104;
        let events = 0x3DBF_F807_FFFB_FFFFu64;
        for (code, parameters) in [
            (order::RESET, &[][..]),
            (order::READ_VERSION, &[]),
            (order::READ_COMMANDS, &[]),
            (order::READ_FEATURES, &[]),
            (order::READ_ADDRESS, &[]),
            (order::READ_BUFFERS, &[]),
            (order::EVENT_MASK, &events.to_le_bytes()),
            (order::WRITE_CLASS, &class.to_le_bytes()[..3]),
            (order::SIMPLE_PAIRING, &[1]),
            (order::INQUIRY_MODE, &[2]),
            (order::PAGE_TIMEOUT, &0x2000u16.to_le_bytes()),
            // It can change who leads, and rest.
            (order::DEFAULT_POLICY, &0x0005u16.to_le_bytes()),
            (order::LOW_EVENT_MASK, &0x019Fu64.to_le_bytes()),
            (order::LOW_READ_BUFFERS, &[]),
            (LAST_ORDER, &[1, 0]),
        ] {
            self.command(code, parameters);
        }
    }

    /// The radio is left at rest: neither does it look for anything nor can it be seen.
    pub fn stop(&mut self) {
        self.forget_all();
        self.command(order::RESET, &[]);
        self.power = Power::Off;
    }

    fn forget_all(&mut self) {
        for link in &mut self.links {
            link.keyboard.release(&mut self.inputs);
        }
        self.links.clear();
        self.commands.clear();
        (self.credits, self.sent) = (1, None);
        (self.busy, self.is_cancelling, self.scan) = (None, false, Scan::None);
        (self.visibility, self.search_end, self.question) = (None, None, None);
        self.devices.retain(Device::is_paired);
        for device in &mut self.devices {
            (device.is_connected, device.is_working, device.task) = (false, false, None);
            (device.air, device.trouble) = (None, 0);
        }
    }

    pub fn is_on(&self) -> bool {
        self.power == Power::On
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn set_name(&mut self, name: &str) {
        if self.name != name {
            self.name = name.into();
            self.tell_name();
        }
    }

    fn tell_name(&mut self) {
        if self.power != Power::On {
            return;
        }
        const WHOLE: u8 = 9;
        let mut size = self.name.len().min(238);
        while !self.name.is_char_boundary(size) {
            size -= 1;
        }
        let name = Vec::from(&self.name.as_bytes()[..size]);
        let mut own = name.clone();
        own.resize(248, 0);
        self.command(order::WRITE_NAME, &own);
        let mut extended = Vec::from([0, size as u8 + 1, WHOLE]).put(name);
        extended.resize(241, 0);
        self.command(order::WRITE_EXTENDED, &extended);
    }

    pub fn is_discoverable(&self) -> bool {
        self.is_discoverable
    }

    pub fn is_connectable(&self) -> bool {
        self.is_connectable
    }

    pub fn set_discoverable(&mut self, is_discoverable: bool) {
        self.is_discoverable = is_discoverable;
        self.is_connectable |= is_discoverable;
        self.plan();
    }

    pub fn set_connectable(&mut self, is_connectable: bool) {
        self.is_connectable = is_connectable;
        self.is_discoverable &= is_connectable;
        self.plan();
    }

    pub fn search(&mut self, milliseconds: u64) {
        if self.is_on() {
            self.search_end = Some(self.now + milliseconds);
            for device in &mut self.devices {
                device.is_name_asked = false;
            }
            self.plan();
        }
    }

    pub fn stop_search(&mut self) {
        self.search_end = None;
        self.plan();
    }

    pub fn is_searching(&self) -> bool {
        self.search_end.is_some()
    }

    pub fn devices(&self) -> &[Device] {
        &self.devices
    }

    pub fn device(&self, address: Address) -> Option<&Device> {
        self.devices.iter().find(|device| device.address == address)
    }

    /// Brings what was kept.
    pub fn restore(&mut self, devices: Vec<Device>) {
        self.devices = devices;
    }

    pub fn save(&self, is_on: bool) -> Vec<u32> {
        saved::write(is_on, &self.devices)
    }

    /// Whether something that has to be kept has changed since the last time.
    pub fn take_needs_saving(&mut self) -> bool {
        core::mem::take(&mut self.needs_saving)
    }

    pub fn take_inputs(&mut self) -> Vec<Input> {
        core::mem::take(&mut self.inputs)
    }

    pub fn question(&self) -> Option<&Question> {
        self.question.as_ref().map(|(question, _)| question)
    }

    /// Nothing happens yet if the radio is off: false.
    pub fn pair(&mut self, address: Address) -> bool {
        self.begin(address, Task::Pair)
    }

    pub fn connect(&mut self, address: Address) -> bool {
        self.begin(address, Task::Connect)
    }

    fn begin(&mut self, address: Address, task: Task) -> bool {
        if !self.is_on() {
            return false;
        }
        let end = self.now + FOR_A_TASK;
        if task == Task::Pair && self.device(address).is_none() {
            // Someone knows its address from somewhere else.
            self.see(address, false, 0);
        }
        let Some(device) = self
            .devices
            .iter_mut()
            .find(|device| device.address == address)
        else {
            return false;
        };
        if task == Task::Connect && !device.is_paired() || device.task.is_some() {
            return false;
        }
        (device.task, device.task_end) = (Some(task), end);
        (device.trouble, device.is_apart) = (0, false);
        if let Some(at) = self.links.iter().position(|link| link.address == address) {
            self.advance(at);
        }
        self.plan();
        true
    }

    pub fn disconnect(&mut self, address: Address) {
        if let Some(device) = self.device_mut(address) {
            device.is_apart = true;
        }
        self.finish(address, failure::CANCELLED);
        self.hang_up(address);
        self.plan();
    }

    pub fn remove(&mut self, address: Address) {
        self.disconnect(address);
        self.devices.retain(|device| device.address != address);
        self.needs_saving = true;
    }

    /// Says what the user thinks. False if nobody was asking that.
    pub fn answer(&mut self, address: Address, answer: Answer) -> bool {
        let Some((question, asker)) = self
            .question
            .take_if(|(question, _)| question.address == address)
        else {
            return false;
        };
        match question.asked {
            // The only thing that can be done with it is to give up.
            Asked::Show(_) => self.disconnect(address),
            _ => self.reply(address, asker, answer),
        }
        self.plan();
        true
    }

    fn reply(&mut self, address: Address, asker: Asker, answer: Answer) {
        let own = wire::address(address);
        match (asker, answer) {
            (Asker::Confirmation, Answer::Yes | Answer::Number(_)) => {
                self.command(order::CONFIRMATION_REPLY, &own);
            }
            (Asker::Confirmation, _) => self.command(order::CONFIRMATION_REFUSE, &own),
            (Asker::Pin, Answer::Pin(pin)) if (1..=16).contains(&pin.len()) => {
                self.reply_pin(address, &pin)
            }
            (Asker::Pin, _) => self.command(order::PIN_REFUSE, &own),
            (Asker::Passkey, Answer::Number(number)) => {
                let message = Vec::from(own).put(number.to_le_bytes());
                self.command(order::PASSKEY_REPLY, &message);
            }
            (Asker::Passkey, _) => self.command(order::PASSKEY_REFUSE, &own),
            (Asker::Low, answer) => {
                let answer = match answer {
                    Answer::Yes => Some(0),
                    Answer::Number(number) => Some(number),
                    _ => None,
                };
                if let Some(at) = self.links.iter().position(|link| link.address == address)
                    && let Some(pairing) = &mut self.links[at].pairing
                {
                    let steps = pairing.answer(answer);
                    self.follow(at, steps);
                }
            }
        }
    }

    fn reply_pin(&mut self, address: Address, pin: &[u8]) {
        let mut message = Vec::from(wire::address(address))
            .put([pin.len() as u8])
            .put(pin);
        message.resize(23, 0);
        self.command(order::PIN_REPLY, &message);
    }

    pub fn set_repetition(&mut self, repetition: Repetition) {
        self.repetition = repetition;
    }

    /// The lights of the keyboards: Num Lock, Caps Lock and Scroll Lock, from the lowest bit.
    pub fn set_lights(&mut self, lights: u8) {
        if self.lights != lights {
            self.lights = lights;
            for link in &mut self.links {
                Self::light(link, lights);
            }
        }
    }

    fn light(link: &mut Link, lights: u8) {
        const OUTPUT: u8 = 0xA2;
        const KEYBOARD: u8 = 1;
        if let Some(channel) = link.channels.open_for(purpose::HID_INTERRUPT) {
            link.channels.send(channel, &[OUTPUT, KEYBOARD, lights]);
        }
    }

    /// Whether there is a loudspeaker where the sound has to go.
    pub fn has_speaker(&self) -> bool {
        self.speaker().is_some()
    }

    fn speaker(&self) -> Option<usize> {
        self.links
            .iter()
            .position(|link| Self::media(link).is_some())
    }

    /// The channel of the sound, if it is open.
    fn media(link: &Link) -> Option<u16> {
        let (signals, session) = link.audio.as_ref()?;
        let is_agreed = !matches!(session.state, avdtp::State::Idle | avdtp::State::Failed);
        let is_media = |&channel: &u16| channel != *signals;
        is_agreed.then(|| link.channels.last_open_for(purpose::AUDIO).filter(is_media))?
    }

    /// Sound for the loudspeaker, at 48 kHz.
    pub fn play(&mut self, sound: &[[i16; 2]]) {
        let Some(at) = self.speaker() else { return };
        let link = &mut self.links[at];
        let Some(media) = Self::media(link) else {
            return;
        };
        let room = link.channels.room(media);
        let Some((_, session)) = &mut link.audio else {
            return;
        };
        if sound.iter().flatten().any(|&sample| sample != 0) {
            link.heard = self.now;
            session.start();
        }
        if session.state == avdtp::State::Streaming {
            for packet in link.packer.push(sound, session.pool(), room) {
                if link.out.len() < MOST_WAITING {
                    link.channels.send(media, &packet);
                    Self::cut(&self.radio, link);
                }
            }
        } else {
            link.packer.clear();
        }
        self.advance(at);
    }

    // What the radio is told.

    fn command(&mut self, code: u16, parameters: &[u8]) {
        self.commands.push_back(hci::command(code, parameters));
    }

    /// The next packet for the radio, if there is one and it can take it.
    pub fn send_next(&mut self) -> Option<Packet> {
        if self.credits > 0
            && let Some(command) = self.commands.pop_front()
        {
            self.credits -= 1;
            self.sent.get_or_insert(self.now);
            return Some(command);
        }
        let count = self.links.len();
        for step in 1..=count {
            let at = (self.turn + step) % count;
            let link = &mut self.links[at];
            let shares = self.radio.low_room.1 == 0;
            let free = match link.is_low && !shares {
                true => &mut self.low_free,
                false => &mut self.free,
            };
            if *free > 0
                && let Some(packet) = link.out.pop_front()
            {
                *free -= 1;
                link.in_flight += 1;
                self.turn = at;
                return Some(packet);
            }
        }
        None
    }

    /// Cuts the messages into the pieces that fit in the radio.
    fn cut(radio: &Radio, link: &mut Link) {
        let has_own = link.is_low && radio.low_room.1 != 0;
        let size = if has_own {
            radio.low_room.0
        } else {
            radio.room.0
        }
        .max(23);
        let first = match link.is_low || radio.can_not_flush {
            true => hci::PIECE_FIRST,
            false => hci::PIECE_FIRST_RECEIVED,
        };
        while let Some(message) = link.channels.out.pop_front() {
            for (number, piece) in message.chunks(size).enumerate() {
                let place = if number == 0 { first } else { hci::PIECE_NEXT };
                link.out.push_back(hci::data(link.handle, place, piece));
            }
        }
    }

    fn hang_up(&mut self, address: Address) {
        if let Some(link) = self.links.iter().find(|link| link.address == address) {
            let message = Vec::from(link.handle.to_le_bytes()).put([failure::ENDED_BY_USER]);
            self.command(order::DISCONNECT, &message);
        }
    }

    // What the time and the radio bring.

    pub fn tick(&mut self, now: u64) {
        self.now = now;
        if self.sent.is_some_and(|sent| now > sent + FOR_THE_RADIO) {
            // Neither is it known what it is doing nor will it listen.
            self.forget_all();
            if self.power != Power::Off {
                self.power = Power::Broken;
                self.rests_until = now + UNTIL_TRYING_AGAIN;
            }
        }
        if self.power == Power::Broken && now >= self.rests_until {
            self.start();
        }
        if self.power != Power::On {
            return;
        }
        if self.search_end.is_some_and(|end| now >= end) {
            self.search_end = None;
        }
        if let Some((question, _)) = &self.question
            && now >= question.until
        {
            let address = question.address;
            self.answer(address, Answer::No);
        }
        let late = |device: &&Device| device.task.is_some() && now >= device.task_end;
        if let Some(address) = self.devices.iter().find(late).map(|device| device.address) {
            self.finish(address, failure::CONNECTION_TIMEOUT);
            self.hang_up(address);
        }
        if let Some(Busy::LowConnecting(_, end)) = self.busy
            && now >= end
        {
            self.cancel();
        }
        if !self.is_searching() {
            self.devices.retain(|device| {
                device.is_paired()
                    || device.task.is_some()
                    || device.is_connected
                    || now < device.seen + UNTIL_FORGOTTEN
            });
        }
        for at in 0..self.links.len() {
            let link = &mut self.links[at];
            link.keyboard.tick(now, self.repetition, &mut self.inputs);
            if now > link.heard + OF_SILENCE
                && let Some((_, session)) = &mut link.audio
                && session.state == avdtp::State::Streaming
            {
                session.suspend();
                self.advance(at);
                continue;
            }
            if link.begins.take_if(|begins| now >= *begins).is_some() {
                if let Some((_, session)) = &mut link.audio {
                    session.begin();
                }
                self.advance(at);
            }
        }
        self.plan();
    }

    pub fn receive(&mut self, packet: &Packet, now: u64) {
        self.now = now;
        let mut reader = Reader(&packet.data);
        match packet.kind {
            Kind::Event => {
                if let (Some(code), Some(_)) = (reader.u8(), reader.u8()) {
                    self.happened(code, reader);
                }
            }
            Kind::Data => {
                self.received(reader);
            }
            _ => {}
        }
        self.plan();
    }

    fn device_mut(&mut self, address: Address) -> Option<&mut Device> {
        self.devices
            .iter_mut()
            .find(|device| device.address == address)
    }

    /// The one with that address, even if it is one of those that change.
    fn recognize(&self, address: Address) -> Address {
        let is_it = |device: &&Device| match &device.key {
            _ if device.address == address => true,
            Some(Key::Low(keys)) => keys
                .identity
                .is_some_and(|key| crate::crypto::resolves(key, address)),
            _ => false,
        };
        self.devices
            .iter()
            .find(is_it)
            .map_or(address, |device| device.address)
    }

    fn link_at(&self, handle: u16) -> Option<usize> {
        self.links
            .iter()
            .position(|link| link.handle == handle & 0xFFF)
    }

    fn link_to(&mut self, address: Address) -> Option<&mut Link> {
        self.links.iter_mut().find(|link| link.address == address)
    }

    /// The task of a device is over, well or badly.
    fn finish(&mut self, address: Address, trouble: u8) {
        self.question
            .take_if(|(question, _)| question.address == address);
        if let Some(device) = self.device_mut(address)
            && device.task.take().is_some()
        {
            device.trouble = trouble;
            // Trying it again on its own would end the same way.
            device.is_apart |= [
                failure::AUTHENTICATION,
                failure::KEY_MISSING,
                failure::PROFILE,
            ]
            .contains(&trouble);
        }
    }

    fn ask(&mut self, address: Address, asked: Asked, asker: Asker) {
        // Another device is not answered in the place of the first one.
        if self
            .question
            .as_ref()
            .is_some_and(|(question, _)| question.address != address)
        {
            if !matches!(asked, Asked::Show(_)) {
                self.reply(address, asker, Answer::No);
            }
            return;
        }
        self.serial += 1;
        let question = Question {
            address,
            asked,
            serial: self.serial,
            // What is shown stays until the end.
            until: match asked {
                Asked::Show(_) => self.now + FOR_A_TASK,
                _ => self.now + FOR_AN_ANSWER,
            },
        };
        self.question = Some((question, asker));
    }

    fn happened(&mut self, code: u8, mut reader: Reader) -> Option<()> {
        match code {
            happening::COMMAND_COMPLETE => {
                self.credits = reader.u8()?;
                let order = reader.u16()?;
                self.answered(order, reader);
            }
            happening::COMMAND_STATUS => {
                let status = reader.u8()?;
                self.credits = reader.u8()?;
                self.sent = None;
                let order = reader.u16()?;
                if status != 0 {
                    self.refused(order, status);
                }
            }
            happening::PACKETS_DONE => {
                for _ in 0..reader.u8()? {
                    let (handle, count) = (reader.u16()?, reader.u16()? as usize);
                    let Some(at) = self.link_at(handle) else {
                        continue;
                    };
                    let link = &mut self.links[at];
                    let count = count.min(link.in_flight);
                    link.in_flight -= count;
                    let is_low = link.is_low;
                    self.give_back(is_low, count);
                }
            }
            happening::HARDWARE_ERROR => self.start(),
            _ if self.power != Power::On => {}
            happening::INQUIRY_COMPLETE => self.end_busy(Busy::Inquiring),
            happening::INQUIRY_RESULT
            | happening::INQUIRY_RESULT_STRENGTH
            | happening::INQUIRY_RESULT_EXTENDED => self.found(code, reader)?,
            happening::REMOTE_NAME => {
                let (status, address) = (reader.u8()?, reader.address()?);
                if status == 0
                    && let Some(device) = self.device_mut(address)
                {
                    let name = wire::name(reader.0);
                    if device.name != name && !name.is_empty() {
                        device.name = name;
                        let is_paired = device.is_paired();
                        self.needs_saving |= is_paired;
                    }
                }
                self.end_busy(Busy::Naming(address));
            }
            happening::CONNECTION_REQUEST => {
                let address = reader.address()?;
                let [a, b, c] = reader.array()?;
                self.requested(address, u32::from_le_bytes([a, b, c, 0]), reader.u8()?);
            }
            happening::CONNECTION_COMPLETE => {
                let (status, handle) = (reader.u8()?, reader.u16()?);
                let (address, kind) = (reader.address()?, reader.u8()?);
                const DATA: u8 = 1;
                if kind != DATA {
                    return None;
                }
                self.end_busy(Busy::Connecting(address));
                match status {
                    0 => self.connected(handle, address, false),
                    _ => self.finish(address, status),
                }
            }
            happening::DISCONNECTED => {
                let (status, handle, reason) = (reader.u8()?, reader.u16()?, reader.u8()?);
                if status == 0 {
                    self.disconnected(handle, reason);
                }
            }
            happening::LOW => self.low_happened(reader)?,
            _ => self.secured(code, reader)?,
        }
        Some(())
    }

    fn give_back(&mut self, is_low: bool, count: usize) {
        let shares = self.radio.low_room.1 == 0;
        match is_low && !shares {
            true => self.low_free += count,
            false => self.free += count,
        }
    }

    fn end_busy(&mut self, busy: Busy) {
        if self.busy == Some(busy) {
            (self.busy, self.is_cancelling) = (None, false);
        }
    }

    /// The radio has not even started what it was told.
    fn refused(&mut self, order: u16, status: u8) {
        let busy = self.busy;
        match (order, busy) {
            (order::INQUIRY, Some(Busy::Inquiring)) => {
                self.busy = None;
                self.search_end = None;
            }
            (order::REMOTE_NAME, Some(Busy::Naming(_))) => self.busy = None,
            (order::CREATE_CONNECTION, Some(Busy::Connecting(address)))
            | (order::LOW_CREATE_CONNECTION, Some(Busy::LowConnecting(address, _))) => {
                (self.busy, self.is_cancelling) = (None, false);
                self.finish(address, status);
            }
            (order::LOW_PUBLIC_KEY | order::LOW_SHARED_KEY, _) => {
                self.low_key(order == order::LOW_PUBLIC_KEY, None);
            }
            _ => {}
        }
    }

    fn answered(&mut self, order: u16, mut reader: Reader) -> Option<()> {
        self.sent = None;
        let status = reader.u8()?;
        let is_good = status == 0;
        match order {
            order::READ_VERSION if is_good => {
                self.radio.version = reader.u8()?;
                reader.u16()?;
                reader.u8()?;
                (self.radio.maker, self.radio.subversion) = (reader.u16()?, reader.u16()?);
            }
            order::READ_COMMANDS if is_good => {
                // Both of the public keys.
                self.radio.has_keys = reader.0.get(34)? & 0b110 == 0b110;
            }
            order::READ_FEATURES if is_good => {
                let features = reader.u64()?;
                self.radio.has_low = features >> 38 & 1 != 0;
                self.radio.can_not_flush = features >> 54 & 1 != 0;
            }
            order::READ_ADDRESS if is_good => self.radio.address = reader.address()?,
            order::READ_BUFFERS if is_good => {
                let size = reader.u16()? as usize;
                reader.u8()?;
                self.radio.room = (size, reader.u16()? as usize);
                self.free = self.radio.room.1;
            }
            order::LOW_READ_BUFFERS => {
                let (size, count) = match is_good {
                    true => (reader.u16()?, reader.u8()?),
                    false => (0, 0),
                };
                self.radio.has_low &= is_good;
                let is_own = size != 0 && count != 0;
                self.radio.low_room = if is_own {
                    (size as usize, count as usize)
                } else {
                    (0, 0)
                };
                self.low_free = self.radio.low_room.1;
            }
            LAST_ORDER if self.power == Power::Starting => {
                self.power = Power::On;
                self.tell_name();
            }
            order::INQUIRY_CANCEL => self.end_busy(Busy::Inquiring),
            // The smallest key that somebody else could make the two sides use is a single byte.
            order::READ_KEY_SIZE => {
                const SMALLEST: u8 = 7;
                let at = self.link_at(reader.u16()?)?;
                if is_good && reader.u8()? < SMALLEST {
                    let address = self.links[at].address;
                    self.finish(address, failure::AUTHENTICATION);
                    self.hang_up(address);
                } else {
                    let link = &mut self.links[at];
                    (link.is_authenticating, link.is_encrypted) = (false, true);
                    self.advance(at);
                }
            }
            _ => {}
        }
        Some(())
    }

    /// Someone who answers a search.
    fn found(&mut self, code: u8, mut reader: Reader) -> Option<()> {
        for _ in 0..reader.u8()? {
            let address = reader.address()?;
            let pages = reader.u8()?;
            reader.take(if code == happening::INQUIRY_RESULT {
                2
            } else {
                1
            })?;
            let [a, b, c] = reader.array()?;
            let clock = reader.u16()?;
            let rssi = match code {
                happening::INQUIRY_RESULT => 0,
                _ => reader.u8()? as i8,
            };
            let device = self.see(address, false, rssi);
            (device.class, device.pages, device.clock) =
                (u32::from_le_bytes([a, b, c, 0]), pages, clock);
            if code == happening::INQUIRY_RESULT_EXTENDED {
                Self::describe(device, reader.0);
            }
        }
        Some(())
    }

    fn see(&mut self, address: Address, is_low: bool, rssi: i8) -> &mut Device {
        let at = self
            .devices
            .iter()
            .position(|device| device.address == address);
        let at = at.unwrap_or_else(|| {
            self.devices.push(Device::new(address, is_low));
            self.devices.len() - 1
        });
        let device = &mut self.devices[at];
        (device.rssi, device.seen) = (rssi, self.now.max(1));
        device
    }

    /// What it says of itself without being asked.
    fn describe(device: &mut Device, data: &[u8]) {
        let mut reader = Reader(data);
        while let Some(size @ 1..) = reader.u8()
            && let Some(&[kind, ref value @ ..]) = reader.take(size as usize)
        {
            match kind {
                0x02 | 0x03 if !device.is_paired() => {
                    for &class in value.as_chunks().0 {
                        let class = u16::from_le_bytes(class);
                        if !device.has(class) {
                            device.services.push(class);
                        }
                    }
                }
                0x08 if device.name.is_empty() => device.name = wire::name(value),
                0x09 if !value.is_empty() => device.name = wire::name(value),
                0x19 => device.appearance = Reader(value).u16().unwrap_or(0),
                _ => {}
            }
        }
    }

    fn requested(&mut self, address: Address, class: u32, kind: u8) {
        const DATA: u8 = 1;
        const LEAD: u8 = 0;
        let is_known = self.device(address).is_some_and(Device::is_paired);
        let own = Vec::from(wire::address(address));
        if kind != DATA || !(is_known || self.is_discoverable) {
            self.command(
                order::REJECT_CONNECTION,
                &own.put([failure::REJECTED_ADDRESS]),
            );
            return;
        }
        if !is_known {
            self.see(address, false, 0).class = class;
        }
        self.command(order::ACCEPT_CONNECTION, &own.put([LEAD]));
    }

    fn connected(&mut self, handle: u16, address: Address, is_low: bool) {
        self.links.retain(|link| link.handle != handle);
        self.links.push(Link {
            handle,
            address,
            is_low,
            channels: Channels::new(is_low),
            received: Vec::new(),
            out: VecDeque::new(),
            in_flight: 0,
            is_authenticating: false,
            is_encrypted: false,
            held: Vec::new(),
            question: None,
            pairing: None,
            attributes: None,
            keyboard: Keyboard::default(),
            audio: None,
            packer: avdtp::Packer::default(),
            heard: 0,
            begins: None,
            is_mute: false,
            binding: 0,
            is_pairing: false,
        });
        let now = self.now;
        if let Some(device) = self.device_mut(address) {
            (device.is_connected, device.used) = (true, now);
        }
        self.advance(self.links.len() - 1);
    }

    fn disconnected(&mut self, handle: u16, reason: u8) {
        let Some(at) = self.link_at(handle) else {
            return;
        };
        let mut link = self.links.remove(at);
        self.give_back(link.is_low, link.in_flight);
        link.keyboard.release(&mut self.inputs);
        let now = self.now;
        if let Some(device) = self.device_mut(link.address) {
            (device.is_connected, device.is_working, device.used) = (false, false, now);
        }
        self.finish(link.address, reason);
    }

    // Security.

    /// Whether that device can pair now: the user has asked for it, or lets others do it.
    fn can_pair(&self, address: Address) -> bool {
        let is_asked = self
            .device(address)
            .is_some_and(|device| device.task == Some(Task::Pair));
        is_asked || self.is_discoverable
    }

    fn secured(&mut self, code: u8, mut reader: Reader) -> Option<()> {
        const SCREEN_AND_BUTTONS: u8 = 1;
        const WITHOUT_ANYTHING: u8 = 3;
        const PROTECTED: u8 = 1;
        const ONLY_TO_PAIR: u8 = 2;
        const ENDED: [u8; 3] = [
            happening::AUTHENTICATED,
            happening::ENCRYPTION_CHANGE,
            happening::PAIRING_COMPLETE,
        ];
        if ENDED.contains(&code) {
            let status = reader.u8()?;
            if code == happening::PAIRING_COMPLETE {
                let address = reader.address()?;
                self.question
                    .take_if(|(question, _)| question.address == address);
                if status != 0 {
                    self.finish(address, status);
                    self.hang_up(address);
                }
                return Some(());
            }
            let at = self.link_at(reader.u16()?)?;
            let is_on = code == happening::AUTHENTICATED || reader.u8()? != 0;
            self.checked(at, code == happening::ENCRYPTION_CHANGE, status, is_on);
            return Some(());
        }
        let address = reader.address()?;
        let own = Vec::from(wire::address(address));
        match code {
            happening::LINK_KEY_REQUEST => {
                let device = self.device(address);
                match device.map(|device| (device.task, &device.key)) {
                    Some((task, Some(Key::Classic { key, .. }))) if task != Some(Task::Pair) => {
                        let message = own.put(key);
                        self.command(order::LINK_KEY_REPLY, &message);
                    }
                    _ => self.command(order::LINK_KEY_REFUSE, &own),
                }
            }
            happening::ABILITIES_REQUEST => {
                if !self.can_pair(address) {
                    let message = own.put([failure::PAIRING_NOT_ALLOWED]);
                    self.command(order::ABILITIES_REFUSE, &message);
                    return Some(());
                }
                let is_ours = self
                    .device(address)
                    .is_some_and(|device| device.task.is_some());
                let link = self.link_to(address)?;
                link.is_pairing = true;
                // To whoever asks, the same as it asks for.
                let binding = if is_ours {
                    ONLY_TO_PAIR
                } else {
                    link.binding & !PROTECTED
                };
                let message = own.put([SCREEN_AND_BUTTONS, 0, binding | PROTECTED]);
                self.command(order::ABILITIES_REPLY, &message);
            }
            happening::ABILITIES_RESPONSE => {
                let (ability, _, binding) = (reader.u8()?, reader.u8()?, reader.u8()?);
                let link = self.link_to(address)?;
                (link.is_mute, link.binding) = (ability == WITHOUT_ANYTHING, binding);
            }
            happening::CONFIRMATION_REQUEST => {
                let number = reader.u32()?;
                let is_mute = self.link_to(address)?.is_mute;
                let is_ours = self
                    .device(address)
                    .is_some_and(|device| device.task == Some(Task::Pair));
                match (is_mute, is_ours) {
                    // There is nothing to compare, and the user has just chosen it.
                    (true, true) => self.command(order::CONFIRMATION_REPLY, &own),
                    (true, false) => self.ask(address, Asked::Consent, Asker::Confirmation),
                    _ => self.ask(address, Asked::Compare(number), Asker::Confirmation),
                }
            }
            happening::PASSKEY_REQUEST => self.ask(address, Asked::TypeNumber, Asker::Passkey),
            happening::PASSKEY_SHOWN => {
                let number = reader.u32()?;
                self.ask(address, Asked::Show(number), Asker::Passkey);
            }
            happening::PIN_REQUEST => self.pin_requested(address),
            happening::LINK_KEY => {
                const CHANGED: u8 = 6;
                let (key, kind) = (reader.array()?, reader.u8()?);
                let now = self.now;
                let device = self.device_mut(address)?;
                let kind = match &device.key {
                    Some(Key::Classic { kind: before, .. }) if kind == CHANGED => *before,
                    _ => kind,
                };
                device.key = Some(Key::Classic { key, kind });
                (device.has_own_pin, device.seen) = (false, now.max(1));
                self.needs_saving = true;
            }
            _ => {}
        }
        Some(())
    }

    fn pin_requested(&mut self, address: Address) {
        const USUAL: &[u8] = b"0000";
        let own = wire::address(address);
        let Some(device) = self.device(address).filter(|_| self.can_pair(address)) else {
            self.command(order::PIN_REFUSE, &own);
            return;
        };
        let (kind, own_pin) = (device.kind(), device.has_own_pin);
        if let Some(link) = self.link_to(address) {
            link.is_pairing = true;
        }
        match kind {
            (INPUT_CLASS, what) if what & KEYBOARD_BIT != 0 => {
                let Some(number) = (self.random)() else {
                    self.command(order::PIN_REFUSE, &own);
                    return;
                };
                // Six digits, without zeros in front, which some do not send.
                let number = (100_000 + number % 900_000) as u32;
                self.reply_pin(address, alloc::format!("{number}").as_bytes());
                self.ask(address, Asked::Show(number), Asker::Pin);
            }
            (AUDIO_CLASS | INPUT_CLASS, _) if !own_pin => {
                if let Some(device) = self.device_mut(address) {
                    device.has_own_pin = true;
                }
                self.reply_pin(address, USUAL);
            }
            _ => self.ask(address, Asked::TypePin, Asker::Pin),
        }
    }

    /// An identification or an encryption is over.
    fn checked(&mut self, at: usize, is_encryption: bool, status: u8, is_on: bool) {
        let link = &mut self.links[at];
        let (address, handle) = (link.address, link.handle);
        if status != 0 || !is_on {
            (link.is_authenticating, link.is_encrypted) = (false, false);
            let status = if status == 0 {
                failure::AUTHENTICATION
            } else {
                status
            };
            self.finish(address, status);
            self.hang_up(address);
            return;
        }
        if !is_encryption {
            // The key is good: now, so that nobody listens.
            let message = Vec::from(handle.to_le_bytes()).put([1]);
            self.command(order::ENCRYPT, &message);
            return;
        }
        if !link.is_low {
            self.command(order::READ_KEY_SIZE, &handle.to_le_bytes());
            return;
        }
        (link.is_authenticating, link.is_encrypted) = (false, true);
        if let Some(pairing) = &mut link.pairing {
            let steps = pairing.encrypted();
            self.follow(at, steps);
        }
        self.advance(at);
    }

    /// What pairing with a low energy device asks for.
    fn follow(&mut self, at: usize, steps: Vec<Step>) {
        let link = &self.links[at];
        let (address, handle) = (link.address, link.handle);
        for step in steps {
            match step {
                Step::Send(message) => {
                    let link = &mut self.links[at];
                    link.channels.send(l2cap::SECURITY, &message);
                    Self::cut(&self.radio, link);
                }
                Step::MakeKey => self.command(order::LOW_PUBLIC_KEY, &[]),
                Step::ShareKey(key) => self.command(order::LOW_SHARED_KEY, &key),
                Step::Ask(Ask::Compare(number)) => {
                    self.ask(address, Asked::Compare(number), Asker::Low)
                }
                Step::Ask(Ask::Type) => self.ask(address, Asked::TypeNumber, Asker::Low),
                Step::Ask(Ask::Show(number)) => self.ask(address, Asked::Show(number), Asker::Low),
                Step::Encrypt(key) => self.encrypt_low(handle, key, (0, 0)),
                Step::Done(keys) => {
                    self.question
                        .take_if(|(question, _)| question.address == address);
                    self.links[at].pairing = None;
                    let address = self.keep(at, keys);
                    self.links[at].address = address;
                }
                Step::Failed(reason) => {
                    self.links[at].pairing = None;
                    let trouble = match reason {
                        smp::reason::NOT_SUPPORTED => failure::PAIRING_NOT_ALLOWED,
                        _ => failure::AUTHENTICATION,
                    };
                    self.finish(address, trouble);
                    self.hang_up(address);
                }
            }
        }
    }

    /// The device is already known; from now on, by its true address.
    fn keep(&mut self, at: usize, keys: smp::Keys) -> Address {
        let seen = self.links[at].address;
        let (is_random, address) = match keys.address {
            Some(side) if keys.identity.is_some_and(|key| key != 0) => side,
            _ => (
                self.device(seen).is_some_and(|device| device.is_random),
                seen,
            ),
        };
        if address != seen {
            // It was already here from another time.
            self.devices.retain(|device| device.address != address);
        }
        if let Some(device) = self.device_mut(seen) {
            device.air = (address != seen).then_some(seen);
            (device.address, device.is_random) = (address, is_random);
            device.key = Some(Key::Low(keys));
        }
        self.needs_saving = true;
        address
    }

    fn encrypt_low(&mut self, handle: u16, key: u128, (name, random): (u16, u64)) {
        let message = Vec::from(handle.to_le_bytes())
            .put(random.to_le_bytes())
            .put(name.to_le_bytes())
            .put(key.to_le_bytes());
        self.command(order::LOW_ENCRYPT, &message);
    }

    /// The radio has made a public key, or what two of them share.
    fn low_key(&mut self, is_public: bool, key: Option<&[u8]>) {
        let Some(at) = self.links.iter().position(|link| link.pairing.is_some()) else {
            return;
        };
        let Some(pairing) = &mut self.links[at].pairing else {
            return;
        };
        let steps = match is_public {
            true => pairing.made_key(key.and_then(|key| key.try_into().ok())),
            false => pairing.shared_key(key.and_then(|key| key.try_into().ok())),
        };
        self.follow(at, steps);
    }

    fn low_happened(&mut self, mut reader: Reader) -> Option<()> {
        match reader.u8()? {
            happening::LOW_CONNECTED => {
                let (status, handle, _role) = (reader.u8()?, reader.u16()?, reader.u8()?);
                let Some(Busy::LowConnecting(address, _)) = self.busy else {
                    return None;
                };
                (self.busy, self.is_cancelling) = (None, false);
                match status {
                    0 => self.connected(handle, address, true),
                    // That is how it says that it has been cancelled.
                    failure::UNKNOWN_CONNECTION => self.finish(address, failure::PAGE_TIMEOUT),
                    _ => self.finish(address, status),
                }
            }
            happening::LOW_REPORT => {
                for _ in 0..reader.u8()? {
                    let (kind, is_random) = (reader.u8()?, reader.u8()? & 1 != 0);
                    let address = reader.address()?;
                    let size = reader.u8()? as usize;
                    let data = reader.take(size)?;
                    let rssi = reader.u8()? as i8;
                    self.heard(kind, (is_random, address), data, rssi);
                }
            }
            // Nobody has to ask us for one: we always lead.
            happening::LOW_KEY_REQUEST => {
                let handle = reader.u16()?;
                self.command(order::LOW_KEY_REFUSE, &handle.to_le_bytes());
            }
            happening::LOW_PUBLIC_KEY => {
                let is_good = reader.u8()? == 0;
                self.low_key(true, is_good.then_some(reader.0));
            }
            happening::LOW_SHARED_KEY => {
                let is_good = reader.u8()? == 0;
                self.low_key(false, is_good.then_some(reader.0));
            }
            _ => {}
        }
        Some(())
    }

    fn heard(&mut self, kind: u8, (is_random, air): smp::Side, data: &[u8], rssi: i8) {
        const CONNECTABLE: u8 = 0;
        const TO_ONE: u8 = 1;
        let address = self.recognize(air);
        let is_known = self.device(address).is_some();
        // Those that cannot be connected are beacons, sensors that shout and the like.
        if !is_known && (kind != CONNECTABLE || !self.is_searching()) {
            return;
        }
        if self.device(address).is_some_and(|device| !device.is_low) {
            return;
        }
        let device = self.see(address, true, rssi);
        device.air = (air != address).then_some(air);
        if !device.is_paired() {
            device.is_random = is_random;
        }
        Self::describe(device, data);
        let wants = device.is_paired()
            && device.is_input()
            && !device.is_connected
            && !device.is_apart
            && device.task.is_none();
        if wants && matches!(kind, CONNECTABLE | TO_ONE) && self.busy.is_none() {
            self.connect(address);
        }
    }

    // What goes through a connection.

    fn received(&mut self, mut reader: Reader) -> Option<()> {
        let (first, size) = (reader.u16()?, reader.u16()?);
        let data = reader.take(size as usize)?;
        let at = self.link_at(first)?;
        let link = &mut self.links[at];
        if first >> 12 & 0b11 != hci::PIECE_NEXT {
            link.received.clear();
        } else if link.received.is_empty() {
            return None;
        }
        link.received.extend_from_slice(data);
        let whole = 4 + Reader(&link.received).u16()? as usize;
        if whole > LARGEST_MESSAGE {
            link.received.clear();
        }
        if link.received.len() < whole {
            return None;
        }
        let message = core::mem::take(&mut link.received);
        for one in link.channels.receive(&message) {
            // The connection may be over because of the previous one.
            let at = self.link_at(first)?;
            self.told(at, one);
        }
        let at = self.link_at(first)?;
        self.advance(at);
        Some(())
    }

    fn told(&mut self, at: usize, happening: l2cap::Happening) {
        use l2cap::Happening;
        let link = &mut self.links[at];
        let address = link.address;
        match happening {
            Happening::Asked { here, purpose } => match purpose {
                purpose::DISCOVERY => link.channels.accept(here),
                purpose::HID_CONTROL | purpose::HID_INTERRUPT | purpose::AUDIO => {
                    if link.is_encrypted {
                        link.channels.accept(here);
                    } else {
                        link.channels.hold(here);
                        link.held.push(here);
                    }
                }
                _ => link.channels.refuse(here),
            },
            Happening::Opened {
                here,
                purpose,
                is_ours,
            } => match purpose {
                purpose::DISCOVERY if is_ours => {
                    if let Some((_, question)) =
                        link.question.as_mut().filter(|(own, _)| *own == here)
                    {
                        let message = question.ask(&[]);
                        link.channels.send(here, &message);
                    }
                }
                purpose::HID_CONTROL if is_ours => {
                    link.channels.open(purpose::HID_INTERRUPT);
                }
                purpose::HID_INTERRUPT => {
                    // In the simple mode, which is the one that is understood here.
                    const SIMPLE_MODE: u8 = 0x70;
                    if let Some(control) = link.channels.open_for(purpose::HID_CONTROL) {
                        link.channels.send(control, &[SIMPLE_MODE]);
                    }
                    Self::light(link, self.lights);
                    self.works(address);
                }
                purpose::AUDIO if link.audio.is_none() => {
                    let mut session = avdtp::Session::new(false);
                    match is_ours {
                        true => session.begin(),
                        false => link.begins = Some(self.now + OF_COURTESY),
                    }
                    link.audio = Some((here, session));
                }
                purpose::AUDIO => {
                    link.heard = self.now;
                    self.works(address);
                }
                _ => {}
            },
            Happening::Closed {
                here,
                purpose,
                was_open,
            } => {
                if link.question.take_if(|(own, _)| *own == here).is_some() {
                    self.known(address, Vec::new());
                } else if link.audio.take_if(|(own, _)| *own == here).is_some()
                    || matches!(
                        purpose,
                        purpose::HID_CONTROL | purpose::HID_INTERRUPT | purpose::AUDIO
                    )
                {
                    link.keyboard.release(&mut self.inputs);
                    if let Some(device) = self.device_mut(address) {
                        device.is_working = false;
                    }
                    if !was_open {
                        self.finish(address, failure::PROFILE);
                    }
                }
            }
            Happening::Data { here, data } => self.message(at, here, &data),
            Happening::Rhythm([least, most, skips, patience]) => {
                if (6..=3200).contains(&least) && least <= most && most <= 3200 && skips < 500 {
                    let message = Vec::from(link.handle.to_le_bytes())
                        .put(least.to_le_bytes())
                        .put(most.to_le_bytes())
                        .put(skips.to_le_bytes())
                        .put(patience.clamp(10, 3200).to_le_bytes())
                        .put([0; 4]);
                    self.command(order::LOW_UPDATE_CONNECTION, &message);
                }
            }
        }
    }

    fn message(&mut self, at: usize, here: u16, data: &[u8]) {
        let link = &mut self.links[at];
        let address = link.address;
        match here {
            l2cap::SECURITY if link.is_low => {
                if data.first() == Some(&smp::PLEASE) {
                    // It is already done, or it will be when its turn comes.
                    return;
                }
                if let Some(pairing) = &mut link.pairing {
                    let steps = pairing.receive(data);
                    self.follow(at, steps);
                }
                return;
            }
            l2cap::ATTRIBUTES if link.is_low => {
                if let Some(client) = &mut link.attributes {
                    let (out, news) = client.receive(data);
                    for message in out {
                        link.channels.send(here, &message);
                    }
                    if let Some(news) = news {
                        self.learnt(at, news);
                    }
                }
                return;
            }
            _ => {}
        }
        if let Some((_, question)) = link.question.as_mut().filter(|(own, _)| *own == here) {
            match question.answered(data) {
                Err(again) => link.channels.send(here, &again),
                Ok(records) => {
                    link.question = None;
                    link.channels.close(here);
                    let classes = records.iter().flat_map(Record::classes);
                    self.known(address, classes.collect());
                }
            }
            return;
        }
        if let Some((_, session)) = link.audio.as_mut().filter(|(own, _)| *own == here) {
            session.receive(data);
            return;
        }
        match link.channels.purpose(here) {
            Some(purpose::DISCOVERY) => {
                let room = link.channels.room(here);
                let answer = sdp::answer(&self.records, data, room);
                link.channels.send(here, &answer);
            }
            Some(purpose::HID_INTERRUPT) => {
                const INPUT: u8 = 0xA1;
                const KEYBOARD: u8 = 1;
                const MOUSE: u8 = 2;
                match data {
                    [INPUT, KEYBOARD, report @ ..] => {
                        link.keyboard
                            .report(report, self.now, self.repetition, &mut self.inputs);
                    }
                    [INPUT, MOUSE, report @ ..] => self.inputs.extend(hid::mouse(report)),
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn learnt(&mut self, at: usize, news: gatt::News) {
        let address = self.links[at].address;
        match news {
            gatt::News::Known(services, name) => {
                if let Some(name) = name.map(|name| wire::name(&name))
                    && let Some(device) = self.device_mut(address)
                    // It does not always fit whole.
                    && !device.name.starts_with(&name)
                {
                    device.name = name;
                }
                self.known(address, services);
            }
            gatt::News::Ready(true) => self.works(address),
            gatt::News::Ready(false) => self.finish(address, failure::PROFILE),
            gatt::News::Keyboard(report) => {
                self.links[at].keyboard.report(
                    &report,
                    self.now,
                    self.repetition,
                    &mut self.inputs,
                );
            }
            gatt::News::Mouse(report) => self.inputs.extend(hid::mouse(&report)),
        }
    }

    /// Its services have been learnt.
    fn known(&mut self, address: Address, mut services: Vec<u16>) {
        services.sort_unstable();
        services.dedup();
        if let Some(device) = self.device_mut(address) {
            let is_paired = device.is_paired();
            // One that does not answer is left with what it said when it was found.
            if !services.is_empty() && device.services != services {
                device.services = services;
                self.needs_saving |= is_paired;
            }
        }
        if let Some(link) = self.link_to(address) {
            link.is_pairing = false;
        }
        // Without anything to use, being paired was all.
        let Some(device) = self.device(address) else {
            return;
        };
        if !device.is_input() && !device.has(service::AUDIO_SINK) {
            let (task, is_low) = (device.task, device.is_low);
            match task {
                Some(Task::Pair) => self.finish(address, failure::NONE),
                Some(Task::Connect) => self.finish(address, failure::NOTHING_TO_USE),
                None => return,
            }
            if is_low || task.is_some() {
                self.hang_up(address);
            }
        }
    }

    fn works(&mut self, address: Address) {
        self.finish(address, failure::NONE);
        if let Some(device) = self.device_mut(address) {
            (device.is_working, device.is_apart) = (true, false);
        }
    }

    /// Does with a connection the next thing that it is missing, and sends what has been left written.
    fn advance(&mut self, at: usize) {
        self.next_step(at);
        if let Some(link) = self.links.get_mut(at) {
            if let Some((signals, session)) = &mut link.audio {
                for message in core::mem::take(&mut session.out) {
                    link.channels.send(*signals, &message);
                }
                if core::mem::take(&mut session.opens_media) {
                    link.channels.open(purpose::AUDIO);
                }
                if session.state == avdtp::State::Failed
                    && link.channels.open_for(purpose::AUDIO).is_some()
                {
                    link.channels.close(*signals);
                    let address = link.address;
                    self.finish(address, failure::PROFILE);
                }
            }
            Self::cut(&self.radio, &mut self.links[at]);
        }
    }

    fn next_step(&mut self, at: usize) {
        let link = &self.links[at];
        let (address, handle) = (link.address, link.handle);
        let Some(device) = self.device(address) else {
            return;
        };
        let (task, key) = (device.task, device.key.clone());
        let is_new = device.services.is_empty() || link.is_pairing;
        let (is_input, is_speaker) = (device.is_input(), device.has(service::AUDIO_SINK));
        if link.is_low {
            let side = |device: &Device| match device.air {
                Some(air) => (true, air),
                None => (device.is_random, device.address),
            };
            let sides = ((false, self.radio.address), side(device));
            let has_keys = self.radio.has_keys;
            let link = &mut self.links[at];
            if link.pairing.is_some() || link.is_authenticating {
                return;
            }
            if !link.is_encrypted {
                match (task, key) {
                    (Some(Task::Pair), _) => {
                        let (pairing, first) = Pairing::start(sides, has_keys, self.random);
                        link.pairing = Some(pairing);
                        self.follow(at, [first].into());
                    }
                    (_, Some(Key::Low(keys))) => {
                        link.is_authenticating = true;
                        self.encrypt_low(handle, keys.key, keys.name);
                    }
                    _ => self.hang_up(address),
                }
            } else if link.attributes.is_none() {
                let (client, first) = gatt::Client::start();
                link.attributes = Some(client);
                link.channels.send(l2cap::ATTRIBUTES, &first);
            }
            return;
        }
        let link = &mut self.links[at];
        if !link.is_encrypted {
            if (task.is_some() || !link.held.is_empty()) && !link.is_authenticating {
                link.is_authenticating = true;
                self.command(order::AUTHENTICATE, &handle.to_le_bytes());
            }
            return;
        }
        for here in core::mem::take(&mut link.held) {
            link.channels.accept(here);
        }
        if link.question.is_some() {
            return;
        }
        if key.is_some() && is_new && (task.is_some() || link.is_pairing) {
            let here = link.channels.open(purpose::DISCOVERY);
            link.question = Some((here, sdp::Question::new(sdp::PUBLIC)));
            return;
        }
        if task.is_some() {
            if !is_input && !is_speaker {
                self.finish(address, failure::NOTHING_TO_USE);
                self.hang_up(address);
                return;
            }
            let wanted = if is_input {
                purpose::HID_CONTROL
            } else {
                purpose::AUDIO
            };
            // Neither is it open nor has it been asked for.
            if !link.channels.has(wanted) {
                link.channels.open(wanted);
            }
        }
    }

    // What the radio does when it has nothing else.

    fn cancel(&mut self) {
        if core::mem::replace(&mut self.is_cancelling, true) {
            return;
        }
        match self.busy {
            Some(Busy::Inquiring) => self.command(order::INQUIRY_CANCEL, &[]),
            Some(Busy::Naming(address)) => {
                self.command(order::REMOTE_NAME_CANCEL, &wire::address(address))
            }
            Some(Busy::Connecting(address)) => {
                self.command(order::CREATE_CONNECTION_CANCEL, &wire::address(address));
            }
            Some(Busy::LowConnecting(..)) => self.command(order::LOW_CREATE_CANCEL, &[]),
            None => self.is_cancelling = false,
        }
    }

    fn plan(&mut self) {
        if self.power != Power::On {
            return;
        }
        let has_paired = self
            .devices
            .iter()
            .any(|device| device.is_paired() && !device.is_low);
        let visibility = u8::from(self.is_discoverable)
            | u8::from(self.is_connectable && (has_paired || self.is_discoverable)) << 1;
        if self.visibility.replace(visibility) != Some(visibility) {
            self.command(order::SCAN_ENABLE, &[visibility]);
        }
        let waits = |device: &&Device| device.task.is_some() && !device.is_connected;
        let next = self.devices.iter().find(waits).map(|device| device.address);
        match self.busy {
            Some(Busy::Connecting(address) | Busy::LowConnecting(address, _)) => {
                // Nobody wants it any more.
                if self
                    .device(address)
                    .is_none_or(|device| device.task.is_none())
                {
                    self.cancel();
                }
            }
            Some(_) if next.is_some() || !self.is_searching() => self.cancel(),
            Some(_) => {}
            None => match next {
                Some(address) => self.reach(address),
                None if self.is_searching() => self.look(),
                None => {}
            },
        }
        self.listen();
    }

    fn reach(&mut self, address: Address) {
        let Some(device) = self.device(address) else {
            return;
        };
        if !device.is_low {
            // All the kinds of packets, and it may be the other one that leads.
            const PACKETS: u16 = 0xCC18;
            let clock = if device.clock != 0 {
                device.clock | 0x8000
            } else {
                0
            };
            let message = Vec::from(wire::address(address))
                .put(PACKETS.to_le_bytes())
                .put([device.pages, 0])
                .put(clock.to_le_bytes())
                .put([1]);
            self.busy = Some(Busy::Connecting(address));
            self.command(order::CREATE_CONNECTION, &message);
            return;
        }
        let (is_random, air) = match device.air {
            Some(air) => (true, air),
            None => (device.is_random, address),
        };
        self.set_scan(Scan::None);
        let message = Vec::from([0x60, 0, 0x30, 0, 0, is_random.into()])
            .put(wire::address(air))
            .put([0])
            // Every 15 to 30 ms, without skipping any, and four seconds until it is given up for lost.
            .put([12, 0, 24, 0, 0, 0, 0x90, 1])
            .put([0; 4]);
        self.busy = Some(Busy::LowConnecting(
            address,
            self.now + FOR_A_LOW_CONNECTION,
        ));
        self.command(order::LOW_CREATE_CONNECTION, &message);
    }

    /// Looks around, and between one time and the next asks for the names that are missing.
    fn look(&mut self) {
        const EVERYONE: [u8; 3] = [0x33, 0x8B, 0x9E];
        const ROUND: u8 = 4;
        let is_nameless = |device: &&mut Device| {
            !device.is_low && device.name.is_empty() && !device.is_name_asked && device.seen != 0
        };
        if let Some(device) = self.devices.iter_mut().find(is_nameless) {
            device.is_name_asked = true;
            let (address, clock) = (device.address, device.clock | 0x8000);
            let message = Vec::from(wire::address(address))
                .put([device.pages, 0])
                .put(clock.to_le_bytes());
            self.busy = Some(Busy::Naming(address));
            self.command(order::REMOTE_NAME, &message);
        } else {
            self.busy = Some(Busy::Inquiring);
            self.command(order::INQUIRY, &Vec::from(EVERYONE).put([ROUND, 0]));
        }
    }

    /// Listens to the low energy ones if they are being looked for or if one that is paired is missing.
    fn listen(&mut self) {
        let is_missing = |device: &Device| {
            device.is_low
                && device.is_paired()
                && device.is_input()
                && !device.is_connected
                && !device.is_apart
        };
        let wanted = match () {
            _ if !self.radio.has_low || matches!(self.busy, Some(Busy::LowConnecting(..))) => {
                Scan::None
            }
            _ if self.is_searching() => Scan::Asking,
            _ if self.devices.iter().any(is_missing) => Scan::Quiet,
            _ => Scan::None,
        };
        self.set_scan(wanted);
    }

    fn set_scan(&mut self, wanted: Scan) {
        let before = core::mem::replace(&mut self.scan, wanted);
        if before == wanted {
            return;
        }
        if before != Scan::None {
            self.command(order::LOW_SCAN_ENABLE, &[0, 0]);
        }
        // How often, and how much of that time.
        let (every, during, repeated) = match wanted {
            Scan::None => return,
            Scan::Quiet => (0x0800u16, 0x0012u16, 1),
            Scan::Asking => (0x0060, 0x0030, 1),
        };
        let message = Vec::from([u8::from(wanted == Scan::Asking)])
            .put(every.to_le_bytes())
            .put(during.to_le_bytes())
            .put([0, 0]);
        self.command(order::LOW_SCAN_PARAMETERS, &message);
        self.command(order::LOW_SCAN_ENABLE, &[1, repeated]);
    }
}
