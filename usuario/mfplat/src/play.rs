//! Playing: a thread for each stream, which decodes and gives what comes out to its output, and
//! another one that starts, stops and changes the place of all of them at once.

use crate::buffers;
use crate::chain::Chain;
use crate::clock::{Clock, Phase};
use crate::common::*;
use crate::source::{Feed, Item};
use crate::work;
use std::cell::Cell;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Duration;

/// Where what is played goes to: the speakers, a window or a function of the program.
pub trait Output: Send {
    /// What it can be given, from best to worst.
    fn wanted(&self) -> Vec<IMFMediaType>;
    /// What it is really going to be given.
    fn set_type(&mut self, kind: &IMFMediaType) -> Result<()>;
    /// Plays something at its time. It waits for as long as is needed.
    fn put(&mut self, sample: &IMFSample, turn: &Turn) -> Result<()>;
    /// Waits for everything to have been seen or heard.
    fn finish(&mut self, turn: &Turn) -> Result<()>;
    /// Forgets what was still to be played.
    fn forget(&mut self);
    /// Knows which clock it is going to be played with.
    fn attach(&mut self, _clock: &Arc<Clock>) -> Result<()> {
        Ok(())
    }
}

/// What there is from the time that it starts at a place until it changes to another one.
pub struct Turn<'a> {
    pub clock: &'a Clock,
    pub start: i64,
    is_over: &'a dyn Fn() -> bool,
    /// Tells that everything is prepared to start.
    ready: &'a dyn Fn(),
    has_told: Cell<bool>,
}

impl<'a> Turn<'a> {
    pub fn new(
        clock: &'a Clock,
        start: i64,
        is_over: &'a dyn Fn() -> bool,
        ready: &'a dyn Fn(),
    ) -> Self {
        Self {
            clock,
            start,
            is_over,
            ready,
            has_told: Cell::new(false),
        }
    }

    pub fn is_over(&self) -> bool {
        (self.is_over)()
    }

    /// Whether nothing has been given yet. It has to be called before waiting.
    pub fn ready(&self) -> bool {
        let is_first = !self.has_told.replace(true);
        if is_first {
            (self.ready)();
        }
        is_first
    }

    pub fn wait_until(&self, time: i64) -> bool {
        self.ready();
        self.clock.wait_until(time, self.is_over)
    }

    /// Waits a little while looking at something else.
    pub fn rest(&self) {
        self.ready();
        let time = if self.clock.phase() == Phase::Playing {
            5
        } else {
            50
        };
        self.clock.rest(Duration::from_millis(time));
    }
}

/// A stream with its output.
pub struct Lane {
    pub id: u32,
    pub chain: Chain,
    pub output: Box<dyn Output>,
}

impl Lane {
    /// Joins them with the first type that both can.
    pub fn new(
        id: u32,
        native: &IMFMediaType,
        between: Vec<IMFTransform>,
        mut output: Box<dyn Output>,
    ) -> Result<Self> {
        let mut last = Error::from_hresult(MF_E_INVALIDMEDIATYPE);
        for wanted in output.wanted() {
            match Chain::new(native, Some(&wanted), between.clone()) {
                Ok(chain) => match output.set_type(&chain.kind) {
                    Ok(()) => return Ok(Self { id, chain, output }),
                    Err(error) => last = error,
                },
                Err(error) => last = error,
            }
        }
        Err(last)
    }
}

/// What happens, for whoever has asked for it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Notice {
    /// It starts from a place, or goes on if there is none.
    Started(Option<i64>),
    Paused,
    /// It is still paused, in another place.
    Seeked(i64),
    Stopped,
    RateChanged(f32),
    Ended,
    Failed(HRESULT),
}

enum Command {
    /// The place, and whether it has to start moving.
    Go(Option<i64>, bool),
    Pause,
    Stop,
    Rate(f32),
    Close(Sender<()>),
    // From the threads.
    Ready(u64),
    Ended(u64),
    Failed(u64, HRESULT),
}

#[derive(Default)]
struct State {
    turn: u64,
    /// Whether the threads can work in this turn.
    is_open: bool,
    start: i64,
    /// How many are waiting for another turn, now. Each thread counts itself when it starts to wait
    /// and when it stops: one that has not yet seen its turn is still waiting, so it can be closed
    /// again without it.
    parked: usize,
    is_over: bool,
}

struct Shared {
    feed: Feed,
    clock: Arc<Clock>,
    state: Mutex<State>,
    changed: Condvar,
}

pub struct Player {
    commands: Mutex<Sender<Command>>,
}

impl Player {
    pub fn new(
        feed: Feed,
        lanes: Vec<Lane>,
        clock: Arc<Clock>,
        notify: impl Fn(Notice) + Send + 'static,
    ) -> Self {
        let state = Mutex::default();
        let shared = Arc::new(Shared {
            feed,
            clock: clock.clone(),
            state,
            changed: Condvar::new(),
        });
        let (commands, received) = channel();
        let count = lanes.len();
        for mut lane in lanes {
            let _ = lane.output.attach(&clock);
            let (shared, commands) = (shared.clone(), commands.clone());
            work::thread("mf lane", move || run_lane(lane, &shared, &commands));
        }
        let own = Control {
            shared,
            count,
            phase: Phase::Stopped,
            turns: Turns::default(),
        };
        work::thread("mf player", move || own.run(received, notify));
        Self {
            commands: Mutex::new(commands),
        }
    }

    fn send(&self, command: Command) {
        let _ = lock(&self.commands).send(command);
    }

    pub fn start(&self, place: Option<i64>) {
        self.send(Command::Go(place, true));
    }

    /// Changes the place without changing whether it is moving.
    pub fn seek(&self, place: i64) {
        self.send(Command::Go(Some(place), false));
    }

    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    pub fn set_rate(&self, rate: f32) {
        self.send(Command::Rate(rate));
    }

    /// Ends the threads. It does not come back until they no longer use anything.
    pub fn close(&self) {
        let (done, wait) = channel();
        self.send(Command::Close(done));
        let _ = wait.recv();
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        // Without waiting: it may be one of its own threads that lets go of it.
        let (done, _) = channel();
        self.send(Command::Close(done));
    }
}

/// How many threads have prepared something, and how many have finished.
#[derive(Default)]
struct Turns {
    ready: usize,
    ended: usize,
    has_started: bool,
    /// Whether it has to move when they are all ready.
    moves: bool,
    /// What to say then.
    notice: Option<Notice>,
}

struct Control {
    shared: Arc<Shared>,
    count: usize,
    phase: Phase,
    turns: Turns,
}

impl Control {
    fn run(mut self, commands: Receiver<Command>, notify: impl Fn(Notice)) {
        while let Ok(command) = commands.recv() {
            let turn = lock(&self.shared.state).turn;
            let result = match command {
                Command::Go(place, moves) => self.go(place, moves, &notify),
                Command::Pause => {
                    if self.phase == Phase::Playing {
                        self.phase = Phase::Paused;
                        self.turns.moves = false;
                        if self.turns.has_started {
                            self.shared.clock.pause();
                        }
                        notify(Notice::Paused);
                    }
                    Ok(())
                }
                Command::Stop => {
                    self.halt();
                    self.phase = Phase::Stopped;
                    self.shared.clock.stop();
                    // SAFETY: a call to an object.
                    let _ = unsafe { self.shared.feed.source.Stop() };
                    notify(Notice::Stopped);
                    Ok(())
                }
                Command::Rate(rate) => {
                    self.shared.clock.set_rate(rate as f64);
                    notify(Notice::RateChanged(rate));
                    Ok(())
                }
                Command::Close(done) => {
                    self.halt();
                    lock(&self.shared.state).is_over = true;
                    self.shared.changed.notify_all();
                    self.shared.clock.stop();
                    let _ = done.send(());
                    return;
                }
                Command::Ready(own) if own == turn => {
                    self.turns.ready += 1;
                    self.check(&notify);
                    Ok(())
                }
                Command::Ended(own) if own == turn => {
                    self.turns.ended += 1;
                    if self.turns.ended == self.count {
                        self.halt();
                        self.phase = Phase::Stopped;
                        self.shared.clock.pause();
                        notify(Notice::Ended);
                    }
                    Ok(())
                }
                Command::Failed(own, status) if own == turn => fail(status),
                _ => Ok(()),
            };
            if let Err(error) = result {
                self.halt();
                self.phase = Phase::Stopped;
                self.shared.clock.stop();
                notify(Notice::Failed(error.code()));
            }
        }
    }

    /// Waits for the threads to leave what they were doing.
    fn halt(&mut self) {
        let mut state = lock(&self.shared.state);
        state.turn += 1;
        state.is_open = false;
        drop(state);
        self.shared.clock.wake();
        let mut state = lock(&self.shared.state);
        while state.parked < self.count {
            let waited = self.shared.changed.wait(state);
            state = waited.unwrap_or_else(|broken| broken.into_inner());
        }
    }

    fn go(&mut self, place: Option<i64>, moves: bool, notify: &impl Fn(Notice)) -> Result<()> {
        let clock = self.shared.clock.clone();
        if place.is_none() && self.phase != Phase::Stopped {
            // Only going on.
            let was = std::mem::replace(&mut self.phase, Phase::Playing);
            if !self.turns.has_started {
                self.turns.moves = true;
                self.turns.notice = Some(Notice::Started(None));
                self.check(notify);
            } else {
                if was == Phase::Paused {
                    clock.start(None);
                }
                notify(Notice::Started(None));
            }
            return Ok(());
        }
        let place = place.unwrap_or(0).max(0);
        let moves = moves || self.phase == Phase::Playing;
        self.halt();
        self.shared.feed.start(Some(place))?;
        clock.hold(place);
        self.phase = if moves { Phase::Playing } else { Phase::Paused };
        let notice = if moves {
            Notice::Started(Some(place))
        } else {
            Notice::Seeked(place)
        };
        self.turns = Turns {
            moves,
            notice: Some(notice),
            ..Turns::default()
        };
        let mut state = lock(&self.shared.state);
        state.start = place;
        state.is_open = true;
        drop(state);
        self.shared.changed.notify_all();
        Ok(())
    }

    /// Starts to move when nobody is missing.
    fn check(&mut self, notify: &impl Fn(Notice)) {
        if self.turns.ready < self.count || self.turns.has_started {
            return;
        }
        if self.turns.moves {
            self.turns.has_started = true;
            let start = lock(&self.shared.state).start;
            self.shared.clock.start(Some(start));
        }
        if let Some(notice) = self.turns.notice.take() {
            notify(notice);
        }
    }
}

fn run_lane(mut lane: Lane, shared: &Shared, commands: &Sender<Command>) {
    let mut last = 0;
    loop {
        let mut state = lock(&shared.state);
        state.parked += 1;
        shared.changed.notify_all();
        while !state.is_over && (!state.is_open || state.turn == last) {
            state = shared
                .changed
                .wait(state)
                .unwrap_or_else(|broken| broken.into_inner());
        }
        if state.is_over {
            return;
        }
        state.parked -= 1;
        let (turn, start) = (state.turn, state.start);
        last = turn;
        drop(state);
        lane.chain.forget();
        lane.output.forget();
        let is_over = || lock(&shared.state).turn != turn;
        let ready = || {
            let _ = commands.send(Command::Ready(turn));
        };
        let own = Turn::new(&shared.clock, start, &is_over, &ready);
        let result = play(&mut lane, shared, &own);
        // One that ends without having given anything does not leave the others waiting.
        own.ready();
        let _ = commands.send(match result {
            Ok(()) => Command::Ended(turn),
            Err(error) => Command::Failed(turn, error.code()),
        });
    }
}

fn play(lane: &mut Lane, shared: &Shared, turn: &Turn) -> Result<()> {
    while !turn.is_over() {
        let id = lane.id;
        let item = lane.chain.next(&mut || shared.feed.read(id))?;
        if std::mem::take(&mut lane.chain.has_changed) {
            lane.output.set_type(&lane.chain.kind)?;
        }
        match item {
            Item::Sample(sample) => {
                // Those from before only served to decode the rest.
                let (time, length) = (buffers::time_of(&sample), buffers::duration_of(&sample));
                if time + length.max(1) > turn.start {
                    lane.output.put(&sample, turn)?;
                }
            }
            Item::Gap(_) => {}
            Item::End => return lane.output.finish(turn),
        }
    }
    Ok(())
}
