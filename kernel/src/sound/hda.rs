//! Intel High Definition Audio cards, which is the one VirtualBox emulates and almost every PC has.
//!
//! Adapted from the `ihdad` driver of Redox OS, copyright (c) 2017 Redox OS, under the MIT license
//! that is in `LICENSE-redox`, with Intel's public specification (High Definition Audio, revision
//! 1.0a). What changes: it always talks to the codecs through the command rings, looks at all of
//! them, follows any connection and not only the usual one, sounds through every output, records and
//! does not use interrupts: whoever fills the buffer looks at how far the card has got.

use super::amplifiers;
use super::card::{Card, FRAMES, Failure, Frame, PAGES, Result, wait};
use crate::arch::pci;
use crate::device::map_in_place;
use crate::inventory;
use crate::memory::{OutOfMemory, PAGE_SIZE, SOUND_BASE, frames, phys_to_virt};
use crate::{limine, println, report, scheduler};
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicU64, Ordering, fence};

/// The same thing in the card's own terms: 48 kHz, 16 bits, two channels.
const FORMAT: u16 = 0x0011;

/// Multimedia, HD Audio.
const CLASS: u16 = 0x0403;
const REGISTERS_SIZE: u64 = 16 * 1024;

const CAPABILITIES: u64 = 0x00;
const GLOBAL_CONTROL: u64 = 0x08;
const CODECS_PRESENT: u64 = 0x0E;
const INTERRUPT_CONTROL: u64 = 0x20;
const COMMANDS: u64 = 0x40;
const COMMANDS_WRITTEN: u64 = 0x48;
const COMMANDS_READ: u64 = 0x4A;
const COMMANDS_CONTROL: u64 = 0x4C;
const COMMANDS_SIZE: u64 = 0x4E;
const ANSWERS: u64 = 0x50;
const ANSWERS_WRITTEN: u64 = 0x58;
const ANSWERS_BEFORE_NOTICE: u64 = 0x5A;
const ANSWERS_CONTROL: u64 = 0x5C;
const ANSWERS_STATUS: u64 = 0x5D;
const ANSWERS_SIZE: u64 = 0x5E;
const STREAMS: u64 = 0x80;
const STREAM_SIZE: u64 = 0x20;

// Within a stream.
const CONTROL: u64 = 0x00;
const STREAM_NUMBER: u64 = 0x02;
const STATUS: u64 = 0x03;
const POSITION: u64 = 0x04;
const LENGTH: u64 = 0x08;
const LAST_PIECE: u64 = 0x0C;
const STREAM_FORMAT: u64 = 0x12;
const PIECES: u64 = 0x18;

const OUT_OF_RESET: u32 = 1;
const RESET_POINTER: u16 = 1 << 15;
const RUN: u8 = 1 << 1;
/// Of the answers.
const NOTIFY: u8 = 1;
const STREAM_RESET: u16 = 1;
const STREAM_RUN: u16 = 1 << 1;
/// The status notifications, which are cleared by writing ones.
const NOTICES: u8 = 0b111 << 2;
/// A stream that can be of either direction goes outwards.
const OUTWARDS: u8 = 1 << 2;
/// The numbers the codec knows the streams by. Zero is for none.
const NUMBER: u8 = 1;
const INPUT_NUMBER: u8 = 2;

const FRAMES_PER_PAGE: usize = FRAMES / PAGES;

// What a codec is told: twelve bits, or four if the data takes up sixteen.
const GET_PARAMETER: u32 = 0xF00;
const GET_CONNECTIONS: u32 = 0xF02;
const GET_PIN_CONFIGURATION: u32 = 0xF1C;
const SET_CONNECTION: u32 = 0x701;
const SET_POWER: u32 = 0x705;
const SET_STREAM: u32 = 0x706;
const SET_PIN: u32 = 0x707;
const SET_AMPLIFIER_POWER: u32 = 0x70C;
const SET_FORMAT: u32 = 0x2;
const SET_GAIN: u32 = 0x3;

const NODES: u8 = 0x04;
const GROUP_KIND: u8 = 0x05;
const WIDGET: u8 = 0x09;
const PIN: u8 = 0x0C;
const INPUT_GAIN: u8 = 0x0D;
const CONNECTIONS: u8 = 0x0E;
const OUTPUT_GAIN: u8 = 0x12;

const AUDIO_GROUP: u32 = 1;

const HAS_INPUT_GAIN: u32 = 1 << 1;
const HAS_OUTPUT_GAIN: u32 = 1 << 2;
const OWN_GAIN: u32 = 1 << 3;
const IS_DIGITAL: u32 = 1 << 9;

const PIN_IS_OUTPUT: u32 = 1 << 4;
const PIN_HAS_AMPLIFIER_POWER: u32 = 1 << 16;
const PIN_IS_INPUT: u32 = 1 << 5;
/// It can power a microphone, at 80% of its own voltage.
const PIN_HAS_POWER: u32 = 1 << 12;
const PIN_OUTPUT: u8 = 1 << 6;
const PIN_INPUT: u8 = 1 << 5;
const PIN_POWER: u8 = 4;
const PIN_HEADPHONES: u8 = 1 << 7;

// Kinds of widget.
const CONVERTER: u32 = 0;
const INPUT_CONVERTER: u32 = 1;
const MIXER: u32 = 2;
const SELECTOR: u32 = 3;
const CONNECTOR: u32 = 4;

/// Size of the registers: 8, 16 and 32 bits.
trait Register: Copy {}
impl Register for u8 {}
impl Register for u16 {}
impl Register for u32 {}

/// Where the registers of the card in use are.
static BASE: AtomicU64 = AtomicU64::new(SOUND_BASE);

fn read<T: Register>(register: u64) -> T {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: `open_card` has mapped the registers before any use.
    unsafe { ptr::read_volatile((base + register) as *const T) }
}

fn write<T: Register>(register: u64, value: T) {
    let base = BASE.load(Ordering::Relaxed);
    // SAFETY: same as `read`.
    unsafe { ptr::write_volatile((base + register) as *mut T, value) };
}

fn write_address(register: u64, phys: u64) {
    write(register, phys as u32);
    write(register + 4, (phys >> 32) as u32);
}

/// The rings through which the codecs are talked to.
struct Codecs {
    /// The page where both are.
    page: u64,
    commands: *mut u32,
    answers: *mut [u32; 2],
    command_count: u16,
    answer_count: u16,
    read: u16,
}

/// Largest size that the ring allows, in its register and in entries.
fn ring_size(register: u64) -> (u8, u16) {
    let sizes = read::<u8>(register) >> 4;
    match sizes {
        _ if sizes & 4 != 0 => (2, 256),
        _ if sizes & 2 != 0 => (1, 16),
        _ => (0, 2),
    }
}

impl Codecs {
    fn start() -> Result<Self> {
        // The commands go at the beginning of the page and the answers in its second half.
        let page = frames::allocate()?;
        let half = PAGE_SIZE / 2;
        write(COMMANDS_CONTROL, 0u8);
        write(ANSWERS_CONTROL, 0u8);
        wait("los anillos no paran", || {
            (read::<u8>(COMMANDS_CONTROL) | read::<u8>(ANSWERS_CONTROL)) & RUN == 0
        })?;
        let (size, command_count) = ring_size(COMMANDS_SIZE);
        write(COMMANDS_SIZE, size);
        let (size, answer_count) = ring_size(ANSWERS_SIZE);
        write(ANSWERS_SIZE, size);
        write_address(COMMANDS, page);
        write_address(ANSWERS, page + half);

        write(COMMANDS_READ, RESET_POINTER);
        // Some never show the bit: whether it has worked is seen on clearing it.
        let _ = wait("", || read::<u16>(COMMANDS_READ) & RESET_POINTER != 0);
        write(COMMANDS_READ, 0u16);
        wait("el anillo de órdenes no se reinicia", || {
            read::<u16>(COMMANDS_READ) & RESET_POINTER == 0
        })?;
        write(COMMANDS_WRITTEN, 0u16);
        write(ANSWERS_WRITTEN, RESET_POINTER);
        write(ANSWERS_BEFORE_NOTICE, 1u16);
        write(COMMANDS_CONTROL, RUN);
        // The card only marks the answers as seen, and some do not go on without that, if it may notify of
        // them. It does not interrupt: nobody has allowed it in the register of all the interrupts.
        write(ANSWERS_CONTROL, RUN | NOTIFY);
        Ok(Self {
            page,
            commands: phys_to_virt(page),
            answers: phys_to_virt(page + half),
            command_count,
            answer_count,
            read: 0,
        })
    }

    fn send(&mut self, command: u32) -> Result<u32> {
        let next = (read::<u16>(COMMANDS_WRITTEN) + 1) % self.command_count;
        // SAFETY: the page is ours and the index does not go past the ring.
        unsafe { self.commands.add(next as usize).write_volatile(command) };
        fence(Ordering::SeqCst);
        write(COMMANDS_WRITTEN, next);
        loop {
            wait("un códec no contesta", || {
                read::<u16>(ANSWERS_WRITTEN) & 0xFF != self.read
            })?;
            self.read = (self.read + 1) % self.answer_count;
            fence(Ordering::SeqCst);
            // SAFETY: as above, and the card has already written it.
            let [answer, from] = unsafe { self.answers.add(self.read as usize).read_volatile() };
            // Without this, some cards do not go on to the next one.
            write(ANSWERS_STATUS, 0b101u8);
            const UNREQUESTED: u32 = 1 << 4;
            if from & UNREQUESTED == 0 {
                return Ok(answer);
            }
        }
    }

    /// `node` has the codec in its upper byte.
    fn ask(&mut self, node: u16, verb: u32, data: u8) -> Result<u32> {
        self.send(address(node) | verb << 8 | data as u32)
    }

    fn set(&mut self, node: u16, verb: u32, data: u16) -> Result {
        self.send(address(node) | verb << 16 | data as u32)
            .map(drop)
    }

    fn parameter(&mut self, node: u16, parameter: u8) -> Result<u32> {
        self.ask(node, GET_PARAMETER, parameter)
    }

    /// The nodes hanging from another one.
    fn nodes(&mut self, node: u16) -> Result<impl Iterator<Item = u16> + use<>> {
        let nodes = self.parameter(node, NODES)?;
        let (first, count) = (nodes >> 16 & 0xFF, nodes & 0xFF);
        Ok((first..first + count).map(move |index| node & 0xFF00 | index as u16))
    }

    /// Where the sound of a widget can come from.
    fn connections(&mut self, node: u16) -> Result<Vec<u16>> {
        let length = self.parameter(node, CONNECTIONS)?;
        let (count, long) = (length & 0x7F, length & 0x80 != 0);
        // A long entry takes up sixteen bits; the highest one says that it is the end of a range.
        let (per_answer, bits) = if long { (2, 16) } else { (4, 8) };
        let mut list: Vec<u16> = Vec::new();
        for index in 0..count {
            let first = index - index % per_answer;
            let answer = self.ask(node, GET_CONNECTIONS, first as u8)?;
            let entry = answer >> (index % per_answer * bits) & ((1 << bits) - 1);
            let range = 1 << (bits - 1);
            let target = node & 0xFF00 | (entry & (range - 1)) as u16;
            match list.last() {
                Some(&last) if entry & range != 0 => list.extend(last + 1..=target),
                _ => list.push(target),
            }
        }
        Ok(list)
    }
}

fn address(node: u16) -> u32 {
    (node as u32 >> 8) << 28 | (node as u32 & 0xFF) << 20
}

fn kind(widget: u32) -> u32 {
    widget >> 20 & 0xF
}

/// A step of a path: the widget and which of its connections is used.
type Step = (u16, u8);

/// Looks for the way from a widget back to a converter of numbers into sound.
fn path(codecs: &mut Codecs, node: u16, depth: usize) -> Result<Option<Vec<Step>>> {
    /// Real ones have three or four; it also cuts the circles.
    const DEEPEST: usize = 8;
    let widget = codecs.parameter(node, WIDGET)?;
    if kind(widget) == CONVERTER {
        return Ok((widget & IS_DIGITAL == 0).then(|| [(node, 0)].into()));
    }
    let passes = matches!(kind(widget), MIXER | SELECTOR) || depth == 0;
    if !passes || depth == DEEPEST {
        return Ok(None);
    }
    for (index, from) in codecs.connections(node)?.into_iter().enumerate() {
        if let Some(mut rest) = path(codecs, from, depth + 1)? {
            rest.insert(0, (node, index as u8));
            return Ok(Some(rest));
        }
    }
    Ok(None)
}

/// Opens the way of the sound to an output.
fn open(codecs: &mut Codecs, group: u16, steps: &[Step], headphones: bool) -> Result {
    for &(node, connection) in steps {
        codecs.ask(node, SET_POWER, 0)?;
        let widget = codecs.parameter(node, WIDGET)?;
        // Mixers take everything in: there is nothing to choose in them.
        if matches!(kind(widget), SELECTOR | CONNECTOR) {
            codecs.ask(node, SET_CONNECTION, connection)?;
        }
        let gains = if widget & OWN_GAIN != 0 { node } else { group };
        // The gain that leaves the sound as it is comes in the lowest bits.
        if widget & HAS_INPUT_GAIN != 0 && kind(widget) != CONNECTOR {
            let gain = codecs.parameter(gains, INPUT_GAIN)? as u16 & 0x7F;
            codecs.set(node, SET_GAIN, 0x7000 | (connection as u16) << 8 | gain)?;
        }
        if widget & HAS_OUTPUT_GAIN != 0 {
            let gain = codecs.parameter(gains, OUTPUT_GAIN)? as u16 & 0x7F;
            codecs.set(node, SET_GAIN, 0xB000 | gain)?;
        }
        if kind(widget) == CONVERTER {
            codecs.ask(node, SET_STREAM, NUMBER << 4)?;
            codecs.set(node, SET_FORMAT, FORMAT)?;
        }
    }
    let pin = steps[0].0;
    let extra = if headphones { PIN_HEADPHONES } else { 0 };
    codecs.ask(pin, SET_PIN, PIN_OUTPUT | extra)?;
    if codecs.parameter(pin, PIN)? & PIN_HAS_AMPLIFIER_POWER != 0 {
        codecs.ask(pin, SET_AMPLIFIER_POWER, 2)?;
    }
    Ok(())
}

/// Opens all the outputs of a codec and returns how many there are.
fn open_outputs(codecs: &mut Codecs, codec: u16) -> Result<usize> {
    let mut opened = 0;
    for group in codecs.nodes(codec << 8)? {
        if codecs.parameter(group, GROUP_KIND)? & 0xFF != AUDIO_GROUP {
            continue;
        }
        codecs.ask(group, SET_POWER, 0)?;
        for node in codecs.nodes(group)? {
            if kind(codecs.parameter(node, WIDGET)?) != CONNECTOR
                || codecs.parameter(node, PIN)? & PIN_IS_OUTPUT == 0
            {
                continue;
            }
            let configuration = codecs.ask(node, GET_PIN_CONFIGURATION, 0)?;
            const NOTHING_CONNECTED: u32 = 1;
            const HEADPHONES: u32 = 2;
            // Line output, loudspeaker or headphones.
            let device = configuration >> 20 & 0xF;
            if configuration >> 30 == NOTHING_CONNECTED || device > HEADPHONES {
                continue;
            }
            if let Some(steps) = path(codecs, node, 0)? {
                open(codecs, group, &steps, device == HEADPHONES)?;
                if report::is_on() {
                    println!("Sonido: salida {node:04x}, {configuration:08x}, por {steps:02x?}");
                }
                opened += 1;
            }
        }
    }
    Ok(opened)
}

/// The ways from a converter of sound into numbers to where something can be plugged in, and how good
/// each one is.
fn inputs(
    codecs: &mut Codecs,
    node: u16,
    steps: &mut Vec<Step>,
    found: &mut Vec<(u32, Vec<Step>)>,
) -> Result {
    const DEEPEST: usize = 6;
    const NOTHING_CONNECTED: u32 = 1;
    const LINE: u32 = 0x8;
    const MICROPHONE: u32 = 0xA;
    const BUILT_IN: u32 = 2;
    let widget = kind(codecs.parameter(node, WIDGET)?);
    if widget == CONNECTOR {
        let configuration = codecs.ask(node, GET_PIN_CONFIGURATION, 0)?;
        let is_input = codecs.parameter(node, PIN)? & PIN_IS_INPUT != 0;
        let connection = configuration >> 30;
        let quality = match configuration >> 20 & 0xF {
            MICROPHONE if connection == BUILT_IN => 3,
            MICROPHONE => 2,
            LINE => 1,
            _ => return Ok(()),
        };
        if is_input && connection != NOTHING_CONNECTED {
            steps.push((node, 0));
            found.push((quality, steps.clone()));
            steps.pop();
        }
        return Ok(());
    }
    let passes = matches!(widget, MIXER | SELECTOR) || steps.is_empty();
    if !passes || steps.len() == DEEPEST {
        return Ok(());
    }
    for (index, from) in codecs.connections(node)?.into_iter().enumerate() {
        steps.push((node, index as u8));
        inputs(codecs, from, steps, found)?;
        steps.pop();
    }
    Ok(())
}

/// Opens the way of the sound from an input.
fn open_input(codecs: &mut Codecs, group: u16, steps: &[Step]) -> Result {
    for &(node, connection) in steps {
        codecs.ask(node, SET_POWER, 0)?;
        let widget = codecs.parameter(node, WIDGET)?;
        let kind = kind(widget);
        if kind == SELECTOR || kind == INPUT_CONVERTER && codecs.connections(node)?.len() > 1 {
            codecs.ask(node, SET_CONNECTION, connection)?;
        }
        let gains = if widget & OWN_GAIN != 0 { node } else { group };
        if widget & HAS_INPUT_GAIN != 0 {
            let gain = codecs.parameter(gains, INPUT_GAIN)? as u16 & 0x7F;
            codecs.set(node, SET_GAIN, 0x7000 | (connection as u16) << 8 | gain)?;
        }
        if widget & HAS_OUTPUT_GAIN != 0 && kind != CONNECTOR {
            let gain = codecs.parameter(gains, OUTPUT_GAIN)? as u16 & 0x7F;
            codecs.set(node, SET_GAIN, 0xB000 | gain)?;
        }
        if kind == INPUT_CONVERTER {
            codecs.ask(node, SET_STREAM, INPUT_NUMBER << 4)?;
            codecs.set(node, SET_FORMAT, FORMAT)?;
        }
        if kind == CONNECTOR {
            let has_power = codecs.parameter(node, PIN)? & PIN_HAS_POWER != 0;
            let power = if has_power { PIN_POWER } else { 0 };
            codecs.ask(node, SET_PIN, PIN_INPUT | power)?;
        }
    }
    Ok(())
}

/// Opens the best input of a codec. Returns whether it has any.
fn open_best_input(codecs: &mut Codecs, codec: u16) -> Result<bool> {
    let mut found = Vec::new();
    let mut groups = Vec::new();
    for group in codecs.nodes(codec << 8)? {
        if codecs.parameter(group, GROUP_KIND)? & 0xFF != AUDIO_GROUP {
            continue;
        }
        for node in codecs.nodes(group)? {
            let widget = codecs.parameter(node, WIDGET)?;
            if kind(widget) == INPUT_CONVERTER && widget & IS_DIGITAL == 0 {
                inputs(codecs, node, &mut Vec::new(), &mut found)?;
                groups.resize(found.len(), group);
            }
        }
    }
    let best = found
        .iter()
        .zip(&groups)
        .max_by_key(|((quality, _), _)| *quality);
    let Some(((_, steps), &group)) = best else {
        return Ok(false);
    };
    codecs.ask(group, SET_POWER, 0)?;
    open_input(codecs, group, steps)?;
    Ok(true)
}

/// One of the ways of the sound, with its buffer.
struct Line {
    /// Where its registers are.
    stream: u64,
    /// The number of the codec and the direction.
    number: u8,
    pages: Vec<u64>,
    /// The list of pieces of the buffer.
    list: u64,
}

impl Line {
    fn new(stream: u16, number: u8, reaches_all: bool) -> Result<Self> {
        let mut pages = Vec::new();
        for _ in 0..=PAGES {
            pages.push(frames::allocate()?);
        }
        if !reaches_all && pages.iter().any(|page| page >> 32 != 0) {
            return Err(Failure::NoMemory);
        }
        let list = pages.pop().ok_or(OutOfMemory)?;
        for (index, &page) in pages.iter().enumerate() {
            // Address, size and whether it notifies on finishing: VirtualBox moves the sound from
            // one notification to the next, although nobody listens to them.
            let piece = [page as u32, (page >> 32) as u32, PAGE_SIZE as u32, 1];
            // SAFETY: the page is ours and they fit with room to spare.
            unsafe { phys_to_virt::<[u32; 4]>(list).add(index).write(piece) };
        }
        Ok(Self {
            stream: STREAMS + stream as u64 * STREAM_SIZE,
            number,
            pages,
            list,
        })
    }

    fn start(&self) -> Result {
        let at = self.stream;
        self.stop();
        write(at + CONTROL, STREAM_RESET);
        wait("el sonido no se reinicia", || {
            read::<u16>(at + CONTROL) & STREAM_RESET != 0
        })?;
        write(at + CONTROL, 0u16);
        wait("el sonido no vuelve", || {
            read::<u16>(at + CONTROL) & STREAM_RESET == 0
        })?;
        write(at + STATUS, NOTICES);
        write(at + STREAM_NUMBER, self.number);
        write(at + LENGTH, PAGES as u32 * PAGE_SIZE as u32);
        write(at + LAST_PIECE, PAGES as u16 - 1);
        write(at + STREAM_FORMAT, FORMAT);
        write_address(at + PIECES, self.list);
        fence(Ordering::SeqCst);
        write(at + CONTROL, STREAM_RUN);
        Ok(())
    }

    fn stop(&self) {
        write(self.stream + CONTROL, 0u16);
        let _ = wait("", || read::<u16>(self.stream + CONTROL) & STREAM_RUN == 0);
    }

    fn position(&self) -> usize {
        let position = read::<u32>(self.stream + POSITION) as usize / size_of::<Frame>() % FRAMES;
        // What there is up to there is read afterwards.
        fence(Ordering::SeqCst);
        position
    }

    fn place(&self, index: usize) -> *mut Frame {
        let index = index % FRAMES;
        let page = phys_to_virt::<Frame>(self.pages[index / FRAMES_PER_PAGE]);
        // SAFETY: the index does not go past the page.
        unsafe { page.add(index % FRAMES_PER_PAGE) }
    }
}

pub struct Hda {
    device: pci::Device,
    /// The page of the rings of the codecs.
    rings: u64,
    output: Line,
    input: Option<Line>,
}

impl Hda {
    /// Finds a card with somewhere to sound and starts it. Many computers have one just for the sound of
    /// the screen, and it often goes first. There can only be one at a time.
    pub fn find() -> Result<Option<Self>> {
        let cards = pci::devices().filter(|device| device.class().0 == CLASS);
        let mut cards: Vec<_> = cards
            .filter_map(|one| Some((one, one.memory(0)?)))
            .collect();
        let has_two = limine::has(limine::TWO_CARDS);
        if has_two && let Some(&first) = cards.first() {
            cards.insert(0, first);
        }
        let mut failure = None;
        for (index, (device, phys)) in cards.into_iter().enumerate() {
            if !inventory::is_usable(&device) {
                continue;
            }
            let is_discarded = has_two && index == 0;
            let opened = Self::open_card(device, phys, index as u64).and_then(|card| {
                let kept = (!is_discarded).then_some(card);
                kept.ok_or(Failure::Broken("no tiene salidas"))
            });
            match opened {
                Ok(card) => {
                    inventory::attach(device, "hda");
                    return Ok(Some(card));
                }
                Err(Failure::NoMemory) => return Err(Failure::NoMemory),
                Err(Failure::Broken(what)) => {
                    println!("Sonido: la tarjeta {} no se usa, {what}", device.place());
                    inventory::fail(device, "hda");
                    // That way it no longer touches the memory it has been given.
                    _ = Self::turn_off();
                    failure = Some(Failure::Broken(what));
                }
            }
        }
        failure.map_or(Ok(None), Err)
    }

    fn open_card(device: pci::Device, phys: u64, index: u64) -> Result<Self> {
        device.enable();
        device.share_sound_memory();
        let base = SOUND_BASE + index * REGISTERS_SIZE;
        map_in_place(base, phys, REGISTERS_SIZE)?;
        BASE.store(base, Ordering::Relaxed);
        Self::start(device)
    }

    fn turn_off() -> Result {
        write(GLOBAL_CONTROL, 0u32);
        wait("no se apaga", || {
            read::<u32>(GLOBAL_CONTROL) & OUT_OF_RESET == 0
        })
    }

    fn start(device: pci::Device) -> Result<Self> {
        Self::turn_off()?;
        scheduler::sleep_ms(1);
        write(GLOBAL_CONTROL, OUT_OF_RESET);
        wait("no se enciende", || {
            read::<u32>(GLOBAL_CONTROL) & OUT_OF_RESET != 0
        })?;
        // The codecs have half a millisecond to say that they are there.
        scheduler::sleep_ms(1);
        write(INTERRUPT_CONTROL, 0u32);

        let present: u16 = read(CODECS_PRESENT);
        let mut codecs = Codecs::start()?;
        let (mut outputs, mut has_input) = (0, false);
        for codec in (0..15).filter(|codec| present >> codec & 1 != 0) {
            outputs += open_outputs(&mut codecs, codec)?;
            // Without being able to record, it can still sound.
            has_input = has_input || open_best_input(&mut codecs, codec).unwrap_or(false);
        }
        if outputs == 0 {
            return Err(Failure::Broken("no tiene salidas"));
        }

        let capabilities: u16 = read(CAPABILITIES);
        let (inputs, outputs) = (capabilities >> 8 & 0xF, capabilities >> 12);
        let both = capabilities >> 3 & 0x1F;
        if outputs == 0 && both == 0 {
            return Err(Failure::Broken("no tiene por dónde enviar el sonido"));
        }
        const WIDE_ADDRESSES: u16 = 1;
        let reaches_all = capabilities & WIDE_ADDRESSES != 0;
        let input = match has_input && inputs > 0 {
            true => Some(Line::new(0, INPUT_NUMBER << 4, reaches_all)?),
            false => None,
        };
        Ok(Self {
            device,
            rings: codecs.page,
            output: Line::new(inputs, NUMBER << 4 | OUTWARDS, reaches_all)?,
            input,
        })
    }
}

impl Drop for Hda {
    fn drop(&mut self) {
        // One that does not want to stops reaching the memory all the same.
        _ = Self::turn_off();
        self.device.disable();
        let lines = self.input.iter().chain([&self.output]);
        let pages = lines.flat_map(|line| line.pages.iter().chain([&line.list]));
        for &page in pages.chain([&self.rings]) {
            // SAFETY: it was ours, and the card can no longer reach it.
            unsafe { frames::free(page) };
        }
    }
}

impl Card for Hda {
    fn name(&self) -> &'static str {
        "Intel HD Audio"
    }

    fn device(&self) -> Option<u32> {
        Some(self.device.number())
    }

    fn play(&self) -> Result {
        self.output.start()?;
        amplifiers::set_playing(true);
        Ok(())
    }

    fn stop(&self) {
        amplifiers::set_playing(false);
        self.output.stop();
    }

    fn position(&self) -> usize {
        self.output.position()
    }

    fn put(&self, index: usize, frame: Frame) {
        // SAFETY: the page is ours.
        unsafe { self.output.place(index).write_volatile(frame) };
    }

    fn can_record(&self) -> bool {
        self.input.is_some()
    }

    fn record(&self) -> Result {
        match &self.input {
            Some(input) => input.start(),
            None => Err(Failure::Broken("no tiene entradas")),
        }
    }

    fn stop_recording(&self) {
        if let Some(input) = &self.input {
            input.stop();
        }
    }

    fn recorded(&self) -> usize {
        self.input.as_ref().map_or(0, Line::position)
    }

    fn take(&self, index: usize) -> Frame {
        // SAFETY: the page is ours.
        let read = |input: &Line| unsafe { input.place(index).read_volatile() };
        self.input.as_ref().map_or([0; 2], read)
    }
}
