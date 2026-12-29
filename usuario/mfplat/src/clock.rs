//! Where a playback is at each moment, and how it is seen from outside (`IMFPresentationClock`).

use crate::common::*;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Stopped,
    Paused,
    Playing,
}

struct State {
    phase: Phase,
    /// Where it was at a moment, which only counts if it is moving.
    place: i64,
    since: i64,
    rate: f64,
    /// The last thing said, so as not to go back.
    last: i64,
}

impl State {
    fn now(&self) -> i64 {
        match self.phase {
            Phase::Playing => self.place + ((system_time() - self.since) as f64 * self.rate) as i64,
            _ => self.place,
        }
    }
}

pub struct Clock {
    state: Mutex<State>,
    changed: Condvar,
    /// Those who want to know when it starts and stops.
    listeners: Mutex<Vec<Free<IMFClockStateSink>>>,
}

impl Clock {
    pub fn new() -> Arc<Self> {
        let phase = Phase::Stopped;
        let state = State {
            phase,
            place: 0,
            since: 0,
            rate: 1.0,
            last: i64::MIN,
        };
        Arc::new(Self {
            state: Mutex::new(state),
            changed: Condvar::new(),
            listeners: Mutex::default(),
        })
    }

    pub fn phase(&self) -> Phase {
        lock(&self.state).phase
    }

    pub fn rate(&self) -> f64 {
        lock(&self.state).rate
    }

    pub fn now(&self) -> i64 {
        let mut state = lock(&self.state);
        let now = state.now().max(state.last);
        if state.phase == Phase::Playing {
            state.last = now;
        }
        now
    }

    fn change(&self, work: impl FnOnce(&mut State)) {
        let mut state = lock(&self.state);
        work(&mut state);
        state.since = system_time();
        state.last = i64::MIN;
        drop(state);
        self.changed.notify_all();
    }

    fn tell(&self, work: impl Fn(&IMFClockStateSink, i64) -> Result<()>) {
        let listeners = lock(&self.listeners).clone();
        let now = system_time();
        for listener in listeners {
            let _ = work(&listener.0, now);
        }
    }

    /// Starts from a place, or goes on from where it was.
    pub fn start(&self, place: Option<i64>) {
        self.change(|state| {
            state.place = place.unwrap_or(state.now());
            state.phase = Phase::Playing;
        });
        // SAFETY: calls to objects of the program, here and in the others.
        self.tell(|sink, now| unsafe {
            match place {
                Some(place) => sink.OnClockStart(now, place),
                None => sink.OnClockRestart(now),
            }
        });
    }

    pub fn pause(&self) {
        self.change(|state| {
            state.place = state.now();
            state.phase = Phase::Paused;
        });
        self.tell(|sink, now| unsafe { sink.OnClockPause(now) });
    }

    pub fn stop(&self) {
        self.change(|state| {
            state.place = 0;
            state.phase = Phase::Stopped;
        });
        self.tell(|sink, now| unsafe { sink.OnClockStop(now) });
    }

    /// Changes the place without starting to move.
    pub fn hold(&self, place: i64) {
        self.change(|state| {
            state.place = place;
            state.phase = Phase::Paused;
        });
    }

    pub fn set_rate(&self, rate: f64) {
        self.change(|state| {
            state.place = state.now();
            state.rate = rate;
        });
        self.tell(|sink, now| unsafe { sink.OnClockSetRate(now, rate as f32) });
    }

    /// Gets closer to where the sound is, which is what sets the pace.
    pub fn approach(&self, heard: i64) {
        const FAR: i64 = SECOND / 5;
        let mut state = lock(&self.state);
        if state.phase != Phase::Playing {
            return;
        }
        let gap = heard - state.now();
        if gap.abs() > FAR {
            state.last = i64::MIN;
        }
        state.place += if gap.abs() > FAR { gap } else { gap / 10 };
    }

    pub fn wake(&self) {
        // With the lock, so that nobody is between looking and starting to wait.
        drop(lock(&self.state));
        self.changed.notify_all();
    }

    /// Waits a while, or until something changes.
    pub fn rest(&self, time: Duration) {
        let state = lock(&self.state);
        drop(self.changed.wait_timeout(state, time));
    }

    /// Waits for a moment to come. `false` if it is no longer worth waiting.
    pub fn wait_until(&self, time: i64, is_over: &dyn Fn() -> bool) -> bool {
        let mut state = lock(&self.state);
        loop {
            if is_over() {
                return false;
            }
            let wait = match state.phase {
                Phase::Playing if state.rate > 0.0 => {
                    let left = ((time - state.now()) as f64 / state.rate) as i64;
                    if left <= 0 {
                        return true;
                    }
                    // The sound may move it meanwhile.
                    left.min(SECOND / 20)
                }
                _ => SECOND,
            };
            let wait = Duration::from_nanos(wait as u64 * 100);
            let waited = self.changed.wait_timeout(state, wait);
            state = waited.unwrap_or_else(|broken| broken.into_inner()).0;
        }
    }

    pub fn add(&self, listener: &IMFClockStateSink) {
        let mut listeners = lock(&self.listeners);
        if !listeners.iter().any(|own| own.0 == *listener) {
            listeners.push(Free(listener.clone()));
        }
    }

    pub fn remove(&self, listener: &IMFClockStateSink) {
        let mut listeners = lock(&self.listeners);
        let place = listeners.iter().position(|own| own.0 == *listener);
        let old = place.map(|place| listeners.remove(place));
        drop(listeners);
        drop(old);
    }

    fn state(&self) -> MFCLOCK_STATE {
        match self.phase() {
            Phase::Stopped => MFCLOCK_STATE_STOPPED,
            Phase::Paused => MFCLOCK_STATE_PAUSED,
            Phase::Playing => MFCLOCK_STATE_RUNNING,
        }
    }
}

fn properties(target: *mut MFCLOCK_PROPERTIES) -> Result<()> {
    let own = MFCLOCK_PROPERTIES {
        qwClockFrequency: SECOND as u64,
        dwClockTolerance: MFCLOCK_TOLERANCE_UNKNOWN,
        dwClockJitter: 1,
        ..Default::default()
    };
    // SAFETY: the caller guarantees the pointer.
    unsafe { put(target, own) };
    Ok(())
}

const CHARACTERISTICS: u32 = (MFCLOCK_CHARACTERISTICS_FLAG_FREQUENCY_10MHZ.0
    | MFCLOCK_CHARACTERISTICS_FLAG_IS_SYSTEM_CLOCK.0) as u32;

// --- The time of the computer, as a source ---

/// Whoever sets the pace of another: the computer itself or a sound output.
#[implement(IMFPresentationTimeSource, IMFClockStateSink)]
pub struct TimeSource(pub Arc<Clock>);

impl IMFPresentationTimeSource_Impl for TimeSource_Impl {
    fn GetUnderlyingClock(&self) -> Result<IMFClock> {
        fail(MF_E_CLOCK_NO_TIME_SOURCE)
    }
}

impl IMFClock_Impl for TimeSource_Impl {
    fn GetClockCharacteristics(&self) -> Result<u32> {
        Ok(CHARACTERISTICS)
    }
    fn GetCorrelatedTime(&self, _: u32, time: *mut i64, now: *mut i64) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            put(time, self.0.now());
            put(now, system_time());
        }
        Ok(())
    }
    fn GetContinuityKey(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetState(&self, _: u32) -> Result<MFCLOCK_STATE> {
        Ok(self.0.state())
    }
    fn GetProperties(&self, target: *mut MFCLOCK_PROPERTIES) -> Result<()> {
        properties(target)
    }
}

/// `PRESENTATION_CURRENT_POSITION`.
const FROM_HERE: i64 = i64::MAX;

impl IMFClockStateSink_Impl for TimeSource_Impl {
    fn OnClockStart(&self, _now: i64, place: i64) -> Result<()> {
        self.0
            .start(Some(place).filter(|place| *place != FROM_HERE));
        Ok(())
    }
    fn OnClockStop(&self, _now: i64) -> Result<()> {
        self.0.stop();
        Ok(())
    }
    fn OnClockPause(&self, _now: i64) -> Result<()> {
        self.0.pause();
        Ok(())
    }
    fn OnClockRestart(&self, _now: i64) -> Result<()> {
        self.0.start(None);
        Ok(())
    }
    fn OnClockSetRate(&self, _now: i64, rate: f32) -> Result<()> {
        self.0.set_rate(rate as f64);
        Ok(())
    }
}

// --- The one that programs see ---

#[implement(IMFPresentationClock, IMFRateControl, IMFTimer, IMFShutdown)]
pub struct PresentationClock {
    own: Arc<Clock>,
    /// Another one that sets the pace.
    source: Mutex<Option<IMFPresentationTimeSource>>,
    /// Without one, a clock that the program makes does not work.
    needs_source: bool,
}

/// The clock of something that is already being played.
pub fn seen(clock: Arc<Clock>) -> IMFPresentationClock {
    let source = Mutex::new(None);
    PresentationClock {
        own: clock,
        source,
        needs_source: false,
    }
    .into()
}

impl PresentationClock {
    /// One of the program's, which is the one that has to be asked.
    fn foreign(&self) -> Result<Option<IMFPresentationTimeSource>> {
        let source = lock(&self.source).clone();
        match source {
            None if self.needs_source => fail(MF_E_CLOCK_NO_TIME_SOURCE),
            Some(source) if source.cast_object_ref::<TimeSource>().is_err() => Ok(Some(source)),
            _ => Ok(None),
        }
    }

    /// The one that really moves.
    fn clock(&self) -> Arc<Clock> {
        let source = lock(&self.source).clone();
        let own = source
            .as_ref()
            .and_then(|source| source.cast_object_ref::<TimeSource>().ok());
        own.map_or(self.own.clone(), |own| own.0.clone())
    }

    /// Changes this clock and the one that sets its pace.
    fn both(&self, work: impl Fn(&Clock)) -> Result<()> {
        self.foreign()?;
        let clock = self.clock();
        if !Arc::ptr_eq(&clock, &self.own) {
            work(&clock);
        }
        work(&self.own);
        Ok(())
    }
}

impl IMFPresentationClock_Impl for PresentationClock_Impl {
    fn SetTimeSource(&self, source: Ref<IMFPresentationTimeSource>) -> Result<()> {
        let source = source.ok()?.clone();
        let mut own = lock(&self.source);
        // One of the program's is told of everything, like the outputs.
        if source.cast_object_ref::<TimeSource>().is_err()
            && let Ok(listener) = source.cast()
        {
            self.own.add(&listener);
        }
        *own = Some(source);
        Ok(())
    }
    fn GetTimeSource(&self) -> Result<IMFPresentationTimeSource> {
        match lock(&self.source).clone() {
            Some(source) => Ok(source),
            None if self.needs_source => fail(MF_E_CLOCK_NO_TIME_SOURCE),
            None => Ok(TimeSource(self.own.clone()).into()),
        }
    }
    fn GetTime(&self) -> Result<i64> {
        let (mut time, mut now) = (0, 0);
        self.GetCorrelatedTime(0, &mut time, &mut now)?;
        Ok(time)
    }
    fn AddClockStateSink(&self, listener: Ref<IMFClockStateSink>) -> Result<()> {
        self.own.add(listener.ok()?);
        Ok(())
    }
    fn RemoveClockStateSink(&self, listener: Ref<IMFClockStateSink>) -> Result<()> {
        self.own.remove(listener.ok()?);
        Ok(())
    }
    fn Start(&self, place: i64) -> Result<()> {
        let place = Some(place).filter(|place| *place != FROM_HERE);
        self.both(|clock| clock.start(place))
    }
    fn Stop(&self) -> Result<()> {
        self.both(Clock::stop)
    }
    fn Pause(&self) -> Result<()> {
        self.foreign()?;
        if self.own.phase() != Phase::Playing {
            return fail(MF_E_INVALIDREQUEST);
        }
        self.both(Clock::pause)
    }
}

impl IMFClock_Impl for PresentationClock_Impl {
    fn GetClockCharacteristics(&self) -> Result<u32> {
        self.foreign()?;
        Ok(CHARACTERISTICS)
    }
    fn GetCorrelatedTime(&self, _: u32, time: *mut i64, now: *mut i64) -> Result<()> {
        // SAFETY: the caller guarantees the pointers.
        unsafe {
            if let Some(source) = self.foreign()? {
                let (mut own_time, mut own_now) = (0, 0);
                source.GetCorrelatedTime(0, &mut own_time, &mut own_now)?;
                put(time, own_time);
                put(now, own_now);
                return Ok(());
            }
            put(time, self.clock().now());
            put(now, system_time());
        }
        Ok(())
    }
    fn GetContinuityKey(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetState(&self, _: u32) -> Result<MFCLOCK_STATE> {
        self.foreign()?;
        Ok(self.own.state())
    }
    fn GetProperties(&self, target: *mut MFCLOCK_PROPERTIES) -> Result<()> {
        self.foreign()?;
        properties(target)
    }
}

impl IMFRateControl_Impl for PresentationClock_Impl {
    fn SetRate(&self, _thin: BOOL, rate: f32) -> Result<()> {
        self.both(|clock| clock.set_rate(rate as f64))
    }
    fn GetRate(&self, thin: *mut BOOL, rate: *mut f32) -> Result<()> {
        // SAFETY: the same.
        unsafe {
            put(thin, false.into());
            put(rate, self.own.rate() as f32);
        }
        Ok(())
    }
}

impl IMFTimer_Impl for PresentationClock_Impl {
    fn SetTimer(
        &self,
        flags: u32,
        time: i64,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Result<IUnknown> {
        let result = crate::work::result(None, callback.cloned(), state.cloned());
        let key = Cancel(false.into());
        let key: IUnknown = key.into();
        let time = if flags & 1 != 0 {
            self.clock().now() + time
        } else {
            time
        };
        let pack = Free((key.clone(), result, self.clock()));
        crate::work::thread("mf alarm", move || {
            let pack = pack;
            let Free((key, result, clock)) = pack;
            let is_over = || {
                key.cast_object_ref::<Cancel>()
                    .is_ok_and(|key| key.0.load(SeqCst))
            };
            if clock.wait_until(time, &is_over) {
                let _ = crate::work::invoke(&result);
            }
        });
        Ok(key)
    }
    fn CancelTimer(&self, key: Ref<IUnknown>) -> Result<()> {
        key.ok()?.cast_object_ref::<Cancel>()?.0.store(true, SeqCst);
        self.clock().wake();
        Ok(())
    }
}

use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// A warning that may no longer be wanted.
#[implement()]
struct Cancel(AtomicBool);

impl IMFShutdown_Impl for PresentationClock_Impl {
    fn Shutdown(&self) -> Result<()> {
        let listeners = std::mem::take(&mut *lock(&self.own.listeners));
        drop(listeners);
        Ok(())
    }
    fn GetShutdownStatus(&self) -> Result<MFSHUTDOWN_STATUS> {
        Ok(MFSHUTDOWN_COMPLETED)
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreatePresentationClock(target: *mut *mut c_void) -> HRESULT {
    let source = Mutex::new(None);
    let own = PresentationClock {
        own: Clock::new(),
        source,
        needs_source: true,
    };
    guard(|| unsafe { give(target, IMFPresentationClock::from(own)) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateSystemTimeSource(target: *mut *mut c_void) -> HRESULT {
    let own: IMFPresentationTimeSource = TimeSource(Clock::new()).into();
    guard(|| unsafe { give(target, own) })
}
