//! Sound: one card, a mixer and what is recorded. Each program that sounds opens a stream, always with the same
//! format: whatever comes in another one is converted by the DLLs (`winmm` and `mmdevapi`).
//!
//! While something sounds, a thread keeps the card's buffer a little ahead of what is being heard.
//! When there is nothing it stops the card and sleeps.

mod ac97;
mod amplifiers;
mod card;
mod hda;
mod microphone;
mod recording;
mod saved;

use crate::bluetooth;
use crate::kept;
use crate::process;
use crate::scheduler::{self, WaitFor, ticks};
use crate::sync::Mutex;
use crate::time;
use crate::wait::Event;
use ac97::Ac97;
use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use card::{Card, FRAMES, Failure, Silence};
pub use card::{Frame, RATE};
use comun::nt::{SoundInformation, SoundSession, Status, sound};
use core::sync::atomic::{AtomicU64, Ordering};
use hda::Hda;
pub use microphone::Microphone;
pub use recording::Recording;
use saved::Saved;
pub use saved::save;

type Result<T = ()> = core::result::Result<T, Status>;

/// Above the network and the programs: a delay is heard.
const PRIORITY: u8 = 24;
/// How far ahead of what is being heard it is mixed: 50 ms. A tick lasts ten, and VirtualBox reads
/// the buffer in bites of a page, 21 ms, and two in a row when it is late. After one, `LEAST` has to
/// be left, so that a program has time to queue more.
const AHEAD: u64 = RATE as u64 / 20;
/// With less than this ahead, 20 ms, a program that has run out is no longer waited for.
const LEAST: u64 = RATE as u64 / 50;
/// Rounds with nothing to sound after which the card stops.
const REST: u32 = 2 * scheduler::TICKS_PER_SECOND as u32;
/// Largest buffer of a stream: two seconds.
const LARGEST: usize = 2 * RATE as usize;

static ENGINE: Mutex<Option<Engine>> = Mutex::new(None);
/// How many times something has started. Its address is also the wait key.
static STARTS: AtomicU64 = AtomicU64::new(0);

struct Engine {
    card: Box<dyn Card>,
    streams: Vec<Weak<Stream>>,
    recordings: Vec<Weak<Recording>>,
    /// The volume of each process that has touched it, and whether it is muted.
    sessions: BTreeMap<u64, (u32, bool)>,
    /// Frames heard since power-on, and those already mixed. The second is always ahead.
    played: u64,
    written: u64,
    /// What `played` was when the card started.
    base: u64,
    is_playing: bool,
    resting: u32,
    /// The frame of the buffer up to which what is recorded has been given, while it records.
    recorded: Option<usize>,
    /// The one of a driver, which is used instead of that of the card.
    microphone: Option<Arc<dyn Microphone>>,
    /// What is kept from one time to the next.
    chosen: Saved,
    /// It is reused in each round.
    mix: Vec<[i32; 2]>,
}

pub struct Stream {
    /// The process that has opened it.
    owner: u64,
    state: Mutex<State>,
}

struct State {
    /// It is set each time some of the sound is taken.
    event: Option<Arc<Event>>,
    queue: VecDeque<Frame>,
    capacity: usize,
    is_running: bool,
    volume: [u32; 2],
    /// Frames taken from the queue since the last reset.
    taken: u64,
    /// The value of `written` after the last one that was taken.
    end: u64,
}

fn find_card() -> core::result::Result<Option<Box<dyn Card>>, Failure> {
    let failure = match Hda::find() {
        Ok(Some(card)) => {
            amplifiers::init()?;
            return Ok(Some(Box::new(card)));
        }
        Ok(None) => None,
        Err(failure) => Some(failure),
    };
    match Ac97::find()? {
        Some(card) => Ok(Some(Box::new(card))),
        None => failure.map_or(Ok(None), Err),
    }
}

/// Starts the card, if there is one, with the volume it had, and returns its name. The disk has to
/// be there already. It can be called again if none is being used: one may have been enabled, or the one
/// that there was may have been disabled.
pub fn init() -> core::result::Result<Option<&'static str>, &'static str> {
    if ENGINE.lock().as_ref().is_some_and(Engine::has_card) {
        return Ok(None);
    }
    let card = match find_card() {
        Ok(Some(card)) => card,
        Ok(None) => return Ok(None),
        Err(Failure::NoMemory) => return Err("no hay memoria"),
        Err(Failure::Broken(what)) => return Err(what),
    };
    let name = card.name();
    if let Some(engine) = ENGINE.lock().as_mut() {
        engine.change(card);
        return Ok(Some(name));
    }
    let chosen = saved::read().unwrap_or(Saved {
        volume: [sound::FULL; 2],
        is_muted: false,
        is_mono: false,
    });
    // Taken before looking at whether there is a microphone: one could arrive in between.
    let mut engine = ENGINE.lock();
    *engine = Some(Engine {
        card,
        streams: Vec::new(),
        recordings: Vec::new(),
        sessions: BTreeMap::new(),
        played: 0,
        written: 0,
        base: 0,
        is_playing: false,
        resting: 0,
        recorded: None,
        microphone: microphone::offered(),
        chosen,
        mix: Vec::new(),
    });
    drop(engine);
    let thread = scheduler::spawn("sonido", PRIORITY, || {
        loop {
            let starts = STARTS.load(Ordering::Relaxed);
            if ENGINE.lock().as_mut().is_some_and(Engine::round) {
                let next = ticks() + 1;
                scheduler::block(WaitFor::Key(0), Some(next), || ticks() < next);
            } else {
                scheduler::block_while(STARTS.as_ptr() as usize, || {
                    STARTS.load(Ordering::Relaxed) == starts
                });
            }
        }
    });
    thread.map(|_| Some(name)).map_err(|_| "no hay memoria")
}

/// There is one of a driver. Returns whether it is the only one. It is used once there is a sound card.
pub fn add_microphone(new: Arc<dyn Microphone>) -> bool {
    let mut engine = ENGINE.lock();
    if !microphone::offer(new.clone()) {
        return false;
    }
    if let Some(engine) = engine.as_mut() {
        engine.change_microphone(Some(new));
    }
    true
}

/// It leaves. What was being recorded goes on with the card.
pub fn remove_microphone(id: u64) {
    let mut engine = ENGINE.lock();
    if microphone::take_away(id)
        && let Some(engine) = engine.as_mut()
    {
        engine.change_microphone(None);
    }
}

/// Lets go of that device, if it is the card in use. What was open goes on, in silence.
pub fn leave_card(device: u32) {
    let gone = {
        let mut engine = ENGINE.lock();
        let engine = engine.as_mut();
        let engine = engine.filter(|engine| engine.card.device() == Some(device));
        engine.map(|engine| engine.change(Box::new(Silence::default())))
    };
    drop(gone);
}

fn scale(sample: i32, volume: u32) -> i32 {
    (sample as i64 * volume as i64 / sound::FULL as i64) as i32
}

/// There is something to sound or to record.
fn wake_engine() {
    STARTS.fetch_add(1, Ordering::Relaxed);
    scheduler::wake(STARTS.as_ptr() as usize);
}

impl Engine {
    fn has_card(&self) -> bool {
        self.card.device().is_some()
    }

    /// What is sounding or being recorded goes on with the new one. Returns the one that there was, which
    /// is still.
    fn change(&mut self, new: Box<dyn Card>) -> Box<dyn Card> {
        if core::mem::take(&mut self.is_playing) {
            self.card.stop();
        }
        self.stop_recording();
        self.resting = 0;
        wake_engine();
        core::mem::replace(&mut self.card, new)
    }

    /// Does what there is to do. Returns whether there has to be another round.
    fn round(&mut self) -> bool {
        let records = self.listen();
        self.sound() || records
    }

    fn can_record(&self) -> bool {
        self.microphone.is_some() || self.card.can_record()
    }

    fn stop_recording(&mut self) {
        if self.recorded.take().is_none() {
            return;
        }
        match &self.microphone {
            Some(microphone) => microphone.stop(),
            None => self.card.stop_recording(),
        }
    }

    /// What is being recorded goes on with the new one.
    fn change_microphone(&mut self, new: Option<Arc<dyn Microphone>>) {
        self.stop_recording();
        self.microphone = new;
        wake_engine();
    }

    /// Gives what has been recorded since the last time to whoever wants it.
    fn listen(&mut self) -> bool {
        self.recordings
            .retain(|recording| recording.strong_count() > 0);
        let all = self.recordings.iter().filter_map(Weak::upgrade);
        let wanted: Vec<_> = all.filter(|recording| recording.is_running()).collect();
        if wanted.is_empty() {
            self.stop_recording();
            return false;
        }
        let Some(before) = self.recorded else {
            let has_started = match &self.microphone {
                Some(microphone) => microphone.start(),
                None => self.card.record().is_ok(),
            };
            self.recorded = has_started.then_some(0);
            return has_started;
        };
        let frames: Vec<Frame> = match &self.microphone {
            Some(microphone) => {
                let mut room = alloc::vec![[0; 2]; microphone::MOST];
                let count = microphone.read(&mut room);
                room.truncate(count);
                room
            }
            None => {
                let now = self.card.recorded();
                let count = (now + FRAMES - before) % FRAMES;
                self.recorded = Some(now);
                let all = before..before + count;
                all.map(|index| self.card.take(index)).collect()
            }
        };
        if !frames.is_empty() {
            wanted
                .iter()
                .for_each(|recording| recording.arrive(&frames));
        }
        true
    }

    /// Mixes what is missing. Returns whether there has to be another round.
    fn sound(&mut self) -> bool {
        self.streams.retain(|stream| stream.strong_count() > 0);
        let streams: Vec<_> = self.streams.iter().filter_map(Weak::upgrade).collect();
        if streams.iter().any(|stream| stream.state.lock().is_running) {
            self.resting = 0;
        } else {
            self.resting += 1;
            if !self.is_playing {
                return false;
            }
            if self.resting > REST {
                self.card.stop();
                self.is_playing = false;
                return false;
            }
        }
        if !self.is_playing && self.start().is_err() {
            return false;
        }
        self.advance();
        self.fill(&streams);
        true
    }

    /// Starts the card with silence for as far ahead as it is mixed. It takes several milliseconds
    /// to start, and by then it has already taken its first bite: if that were of a program's sound,
    /// one with a short buffer would have no time to queue more.
    fn start(&mut self) -> core::result::Result<(), Failure> {
        for index in 0..AHEAD as usize {
            self.card.put(index, [0; 2]);
        }
        self.card.play()?;
        self.base = self.written;
        self.played = self.written;
        self.written += AHEAD;
        self.is_playing = true;
        Ok(())
    }

    /// Looks at what has been heard since the last time.
    fn advance(&mut self) {
        let before = (self.played - self.base) % FRAMES as u64;
        let now = self.card.position() as u64;
        self.played += (now + FRAMES as u64 - before) % FRAMES as u64;
        // If it was late, what was not there is lost.
        self.written = self.written.max(self.played);
    }

    /// How much to mix now. When the card takes a big bite, more is missing than what a program with
    /// a short buffer can have queued. What it has is mixed, and the rest waits for the next round:
    /// filling it with silence would cut its sound, and there is still time.
    fn missing(&self, streams: &[Arc<Stream>]) -> u64 {
        let all = (self.played + AHEAD).saturating_sub(self.written);
        let needed = (self.played + LEAST).saturating_sub(self.written);
        let queued = streams.iter().filter_map(|stream| {
            let state = stream.state.lock();
            // One that was already silent has nothing to cut.
            let sounds = !state.queue.is_empty() || state.taken > 0 && state.end == self.written;
            (state.is_running && sounds).then_some(state.queue.len() as u64)
        });
        all.min(queued.min().unwrap_or(all).max(needed))
    }

    fn fill(&mut self, streams: &[Arc<Stream>]) {
        let missing = self.missing(streams);
        self.mix.clear();
        self.mix.resize(missing as usize, [0; 2]);
        for stream in streams {
            let mut state = stream.state.lock();
            if !state.is_running {
                continue;
            }
            let count = state.queue.len().min(self.mix.len());
            let volume = match self.sessions.get(&stream.owner) {
                Some((_, true)) => [0; 2],
                Some(&(volume, _)) => state.volume.map(|side| scale(side as i32, volume) as u32),
                None => state.volume,
            };
            for (total, frame) in self.mix.iter_mut().zip(state.queue.drain(..count)) {
                total[0] += scale(frame[0] as i32, volume[0]);
                total[1] += scale(frame[1] as i32, volume[1]);
            }
            if count > 0 {
                state.taken += count as u64;
                state.end = self.written + count as u64;
            }
            let event = state.event.clone();
            drop(state);
            if let Some(event) = event {
                event.set(true);
            }
        }
        let Saved {
            volume,
            is_muted,
            is_mono,
        } = self.chosen;
        let volume = if is_muted { [0; 2] } else { volume };
        // With a Bluetooth loudspeaker, the card only keeps the time.
        let is_elsewhere = bluetooth::has_speaker();
        let mut elsewhere = Vec::new();
        for (index, total) in self.mix.iter().enumerate() {
            let total = match is_mono {
                true => [(total[0] + total[1]) / 2; 2],
                false => *total,
            };
            let sample = |side: usize| {
                scale(total[side], volume[side]).clamp(i16::MIN as i32, i16::MAX as i32) as i16
            };
            let at = (self.written - self.base) as usize + index;
            let mut frame = [sample(0), sample(1)];
            if is_elsewhere {
                elsewhere.push(core::mem::take(&mut frame));
            }
            self.card.put(at, frame);
        }
        if is_elsewhere {
            bluetooth::play(&elsewhere);
        }
        self.written += missing;
    }
}

fn check_volume(value: u64) -> Result<[u32; 2]> {
    let volume = [value as u32, (value >> 32) as u32];
    match volume.iter().all(|&side| side <= sound::FULL) {
        true => Ok(volume),
        false => Err(Status::INVALID_PARAMETER),
    }
}

/// Whether there is a card, and its volume.
pub fn information() -> SoundInformation {
    match &*ENGINE.lock() {
        Some(engine) if engine.has_card() => SoundInformation {
            is_present: 1,
            is_running: engine.is_playing as u32,
            is_muted: engine.chosen.is_muted as u32,
            capacity: LARGEST as u32,
            volume: engine.chosen.volume,
            position: engine.played,
            time: time::uptime(),
            is_mono: engine.chosen.is_mono as u32,
            can_record: engine.can_record() as u32,
            ..SoundInformation::default()
        },
        _ => SoundInformation::default(),
    }
}

/// Changes something of the card itself.
pub fn control(action: u32, value: u64) -> Result {
    let mut engine = ENGINE.lock();
    let engine = engine.as_mut().filter(|engine| engine.has_card());
    let engine = engine.ok_or(Status::INVALID_DEVICE_REQUEST)?;
    match action {
        sound::VOLUME => {
            engine.chosen.volume = check_volume(value)?;
            kept::changed();
        }
        sound::MUTE => {
            engine.chosen.is_muted = value != 0;
            kept::changed();
        }
        sound::MONO => {
            engine.chosen.is_mono = value != 0;
            kept::changed();
        }
        sound::PROCESS_VOLUME | sound::PROCESS_MUTE => {
            let (process, value) = (value & 0xFFFF_FFFF, (value >> 32) as u32);
            // Those of processes that have already ended are of no use.
            engine
                .sessions
                .retain(|&process, _| process::find(process).is_some());
            if process::find(process).is_none() || value > sound::FULL {
                return Err(Status::INVALID_PARAMETER);
            }
            let session = engine.sessions.entry(process);
            let (volume, is_muted) = session.or_insert((sound::FULL, false));
            match action {
                sound::PROCESS_VOLUME => *volume = value,
                _ => *is_muted = value != 0,
            }
        }
        _ => return Err(Status::INVALID_PARAMETER),
    }
    Ok(())
}

/// The processes that have something open or that have changed their volume.
pub fn sessions() -> Vec<SoundSession> {
    let engine = ENGINE.lock();
    let Some(engine) = engine.as_ref() else {
        return Vec::new();
    };
    let mut found: BTreeMap<u64, bool> = BTreeMap::new();
    for stream in engine.streams.iter().filter_map(Weak::upgrade) {
        *found.entry(stream.owner).or_default() |= stream.state.lock().is_running;
    }
    for &process in engine.sessions.keys() {
        if process::find(process).is_some() {
            found.entry(process).or_default();
        }
    }
    let sessions = found.into_iter().map(|(process, is_active)| {
        let (volume, is_muted) = engine
            .sessions
            .get(&process)
            .copied()
            .unwrap_or((sound::FULL, false));
        SoundSession {
            process: process as u32,
            is_active: is_active as u32,
            is_muted: is_muted as u32,
            volume,
        }
    });
    sessions.collect()
}

/// A short tone. Whoever asks for it does not wait for it.
pub fn beep(frequency: u32) {
    const LENGTH: usize = RATE as usize / 10;
    const LOUD: i32 = 6000;
    static LAST: Mutex<Option<Arc<Stream>>> = Mutex::new(None);
    const NOBODY: u64 = 0;
    // Without a card there is nothing to hear.
    let Ok(stream) = Stream::open(NOBODY, LENGTH) else {
        return;
    };
    let period = (RATE / frequency) as i32;
    stream.write((0..LENGTH).map(|at| {
        // A triangle wave, which fades at both ends so as not to click.
        let phase = at as i32 % period;
        let wave = (4 * phase - 2 * period).abs() - period;
        let edge = at.min(LENGTH - 1 - at).min(256) as i32;
        [(wave * LOUD / period * edge / 256) as i16; 2]
    }));
    _ = stream.control(sound::START, 0);
    // It sounds for as long as someone has it.
    *LAST.lock() = Some(stream);
}

impl Stream {
    pub fn open(owner: u64, frames: usize) -> Result<Arc<Self>> {
        if !(1..=LARGEST).contains(&frames) {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut engine = ENGINE.lock();
        let engine = engine.as_mut().filter(|engine| engine.has_card());
        let engine = engine.ok_or(Status::INVALID_DEVICE_REQUEST)?;
        let stream = Arc::new(Self {
            owner,
            state: Mutex::new(State {
                event: None,
                queue: VecDeque::new(),
                capacity: frames,
                is_running: false,
                volume: [sound::FULL; 2],
                taken: 0,
                end: 0,
            }),
        });
        engine.streams.push(Arc::downgrade(&stream));
        Ok(stream)
    }

    /// How many more frames fit.
    pub fn room(&self) -> usize {
        let state = self.state.lock();
        state.capacity - state.queue.len()
    }

    /// Queues what fits and returns how much it was.
    pub fn write(&self, frames: impl ExactSizeIterator<Item = Frame>) -> usize {
        let mut state = self.state.lock();
        let count = frames.len().min(state.capacity - state.queue.len());
        state.queue.extend(frames.take(count));
        count
    }

    pub fn set_event(&self, event: Option<Arc<Event>>) {
        self.state.lock().event = event;
    }

    pub fn control(&self, action: u32, value: u64) -> Result {
        let mut state = self.state.lock();
        match action {
            sound::START => {
                state.is_running = true;
                drop(state);
                wake_engine();
            }
            sound::STOP => state.is_running = false,
            sound::RESET => {
                state.queue.clear();
                (state.taken, state.end) = (0, 0);
            }
            sound::VOLUME => state.volume = check_volume(value)?,
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(())
    }

    pub fn information(&self) -> SoundInformation {
        // In the same order as the mixer: first the card and then the stream.
        let mut engine = ENGINE.lock();
        let played = engine.as_mut().map_or(0, |engine| {
            if engine.is_playing {
                engine.advance();
            }
            engine.played
        });
        let state = self.state.lock();
        // Taken, but not heard yet.
        let coming = state.end.saturating_sub(played).min(state.taken);
        SoundInformation {
            is_present: 1,
            is_running: state.is_running as u32,
            is_muted: 0,
            capacity: state.capacity as u32,
            queued: state.queue.len() as u32,
            volume: state.volume,
            position: state.taken - coming,
            time: time::uptime(),
            is_mono: 0,
            can_record: 0,
        }
    }
}
