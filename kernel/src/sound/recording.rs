//! What the programs record. All of them get the same: what comes in through the card.

use super::card::Frame;
use super::{ENGINE, LARGEST, wake_engine};
use crate::sync::Mutex;
use crate::time;
use crate::wait::Event;
use alloc::collections::VecDeque;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{SoundInformation, Status, sound};

type Result<T = ()> = core::result::Result<T, Status>;

pub struct Recording(Mutex<State>);

struct State {
    /// It is set each time that something arrives.
    event: Option<Arc<Event>>,
    queue: VecDeque<Frame>,
    capacity: usize,
    is_running: bool,
    /// Frames that have arrived since the last reset, with those that did not fit.
    arrived: u64,
}

impl Recording {
    pub fn open(frames: usize) -> Result<Arc<Self>> {
        if !(1..=LARGEST).contains(&frames) {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut engine = ENGINE.lock();
        let engine = engine.as_mut().filter(|engine| engine.card.can_record());
        let engine = engine.ok_or(Status::INVALID_DEVICE_REQUEST)?;
        let recording = Arc::new(Self(Mutex::new(State {
            event: None,
            queue: VecDeque::new(),
            capacity: frames,
            is_running: false,
            arrived: 0,
        })));
        engine.recordings.push(Arc::downgrade(&recording));
        Ok(recording)
    }

    pub fn is_running(&self) -> bool {
        self.0.lock().is_running
    }

    /// Keeps what the card has recorded. If the program is late, the oldest part is lost.
    pub fn arrive(&self, frames: &[Frame]) {
        let mut state = self.0.lock();
        if !state.is_running {
            return;
        }
        state.arrived += frames.len() as u64;
        let frames = &frames[frames.len().saturating_sub(state.capacity)..];
        let extra = (state.queue.len() + frames.len()).saturating_sub(state.capacity);
        state.queue.drain(..extra);
        state.queue.extend(frames);
        let event = state.event.clone();
        drop(state);
        if let Some(event) = event {
            event.set(true);
        }
    }

    /// Takes up to so many frames.
    pub fn read(&self, most: usize) -> Vec<Frame> {
        let mut state = self.0.lock();
        let count = most.min(state.queue.len());
        state.queue.drain(..count).collect()
    }

    pub fn set_event(&self, event: Option<Arc<Event>>) {
        self.0.lock().event = event;
    }

    pub fn control(&self, action: u32) -> Result {
        let mut state = self.0.lock();
        match action {
            sound::START => {
                state.is_running = true;
                drop(state);
                wake_engine();
            }
            sound::STOP => state.is_running = false,
            sound::RESET => {
                state.queue.clear();
                state.arrived = 0;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(())
    }

    /// The position is that of the end of what is waiting.
    pub fn information(&self) -> SoundInformation {
        let state = self.0.lock();
        SoundInformation {
            is_present: 1,
            is_running: state.is_running as u32,
            capacity: state.capacity as u32,
            queued: state.queue.len() as u32,
            volume: [sound::FULL; 2],
            position: state.arrived,
            time: time::uptime(),
            ..SoundInformation::default()
        }
    }
}
