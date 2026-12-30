//! `IAudioClient` and what is obtained from it: with what it is written, how far it has got and the
//! volume of each side. How it is recorded is in `capture`.

use crate::capture::{self, Input};
use crate::convert::{Converter, Format, Frame};
use crate::device::{Flow, INPUT};
use crate::object::{Object, Table, UNKNOWN, add_reference, guid, query};
use crate::stream::{self, Stream};
use crate::{
    E_INVALIDARG, E_NOINTERFACE, E_NOTIMPL, E_OUTOFMEMORY, E_POINTER, S_FALSE, S_OK, hand_over,
    session,
};
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::sound;
use comun::user::Lock;

const CLIENT: u128 = 0x1CB9AD4C_DBFA_4C32_B178_C2F568A703B2;
const CLIENT_2: u128 = 0x726778CD_F60A_4EDA_82DE_E47610CD78AA;
const CLIENT_3: u128 = 0x7ED4EE07_8E67_4CD4_8C1A_2B7A5987AD42;
pub const INTERFACES: [u128; 3] = [CLIENT, CLIENT_2, CLIENT_3];

const RENDER: u128 = 0xF294ACFC_3146_4483_A7BF_ADDCA7C260E2;
const CLOCK: u128 = 0xCD63314F_3FBA_4A1B_812C_EF96358728E7;
const CLOCK_2: u128 = 0x6F49FF73_6727_49AC_A008_D98CF5E70048;
const STREAM_VOLUME: u128 = 0x93014887_242D_4068_8A15_CF5E93B90FE3;

pub const fn failure(number: u32) -> i32 {
    (0x8889_0000 | number) as i32
}

const NOT_INITIALIZED: i32 = failure(0x01);
const ALREADY_INITIALIZED: i32 = failure(0x02);
const WRONG_ENDPOINT: i32 = failure(0x03);
const INVALIDATED: i32 = failure(0x04);
const NOT_STOPPED: i32 = failure(0x05);
const TOO_LARGE: i32 = failure(0x06);
pub const OUT_OF_ORDER: i32 = failure(0x07);
const UNSUPPORTED_FORMAT: i32 = failure(0x08);
pub const INVALID_SIZE: i32 = failure(0x09);
const OPERATION_PENDING: i32 = failure(0x0B);
const EXCLUSIVE_NOT_ALLOWED: i32 = failure(0x0E);
const EVENT_NOT_EXPECTED: i32 = failure(0x11);
const EVENT_NOT_SET: i32 = failure(0x14);
const INVALID_PERIOD: i32 = failure(0x20);

/// Times go in units of 100 ns.
const SECOND: i64 = 10_000_000;
/// Every how long the mixer takes some of the sound.
const PERIOD: i64 = SECOND / 100;
/// What the mixer is ahead of what is heard.
const LATENCY: i64 = SECOND / 20;
/// The smallest buffer that is given, in periods. The program fills it once in each one, and in one
/// the card can take 43 ms: when VirtualBox is late, it catches up with two pages at a time. With
/// less, the sound would run out.
const FEWEST_PERIODS: i64 = 5;
const LONGEST: i64 = 2 * SECOND;

const SHARED: u32 = 0;
const EXCLUSIVE: u32 = 1;

/// `WAVEFORMATEXTENSIBLE` of what is mixed: 48 kHz, two channels, 32-bit floating point.
const MIX_FORMAT: [u8; 40] = [
    0xFE, 0xFF, 2, 0, 0x80, 0xBB, 0, 0, 0, 0xDC, 5, 0, 8, 0, 32, 0, 22, 0, 32, 0, 3, 0, 0, 0, 3, 0,
    0, 0, 0, 0, 0x10, 0, 0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71,
];
const MIX_CHANNELS: u16 = 2;

pub struct Client {
    flow: Flow,
    /// The volume of each side, from zero to one.
    sides: Lock<[f32; 2]>,
    /// That of all that is recorded, and whether it is muted.
    pub level: Lock<(f32, bool)>,
    state: Lock<Option<State>>,
}

pub struct State {
    pub stream: Stream,
    converter: Converter,
    /// If it records, how it is going.
    pub input: Option<Input>,
    /// Frames of the program's that fit.
    pub capacity: u32,
    by_event: bool,
    has_event: bool,
    is_running: bool,
    /// What the program writes in, and how much it has asked for. It is of eight-byte numbers so
    /// that it is aligned for any sample.
    pub buffer: Vec<u64>,
    pub asked: Option<u32>,
    /// Converted and still not queued.
    ready: Vec<Frame>,
}

impl State {
    fn rate(&self) -> u64 {
        self.converter.format.rate as u64
    }

    /// Frames of the program's that have not been taken yet.
    fn waiting(&self) -> u32 {
        if let Some(input) = &self.input {
            return input.waiting();
        }
        let queued = self.stream.information().queued as u64 + self.ready.len() as u64;
        let frames = (queued * self.rate()).div_ceil(sound::RATE as u64);
        (frames as u32).min(self.capacity)
    }

    /// Takes to the kernel what fits, or brings from it what there is.
    fn send(&mut self) {
        if let Some(input) = &mut self.input {
            return input.collect(&self.stream, self.capacity, self.asked.is_some());
        }
        let written = self.stream.write(&self.ready);
        self.ready.drain(..written);
    }
}

pub type Shared = Arc<Client>;

impl Client {
    /// Applies the volume of its sides. That of the program is applied by the kernel.
    pub fn apply(&self) {
        let sides = *self.sides.lock();
        let (level, is_muted) = *self.level.lock();
        let Some(state) = &mut *self.state.lock() else {
            return;
        };
        match &mut state.input {
            Some(input) => {
                input.gain = sides.map(|side| if is_muted { 0.0 } else { side * level });
            }
            None => {
                let volume = sides.map(|side| (side * sound::FULL as f32) as u32);
                state.stream.set_volume(volume);
            }
        }
    }

    /// Does something with a client that already has a format.
    pub fn with(&self, action: impl FnOnce(&mut State) -> Result<(), i32>) -> i32 {
        match &mut *self.state.lock() {
            Some(state) => action(state).err().unwrap_or(S_OK),
            None => NOT_INITIALIZED,
        }
    }
}

pub unsafe fn client<'a>(this: u64) -> &'a Shared {
    unsafe { &Object::<Shared>::at(this).data }
}

static TABLE: Table<21> = Table([
    client_query as *const (),
    Object::<Shared>::add_reference as *const (),
    Object::<Shared>::release as *const (),
    initialize as *const (),
    buffer_size as *const (),
    latency as *const (),
    padding as *const (),
    is_supported as *const (),
    mix_format as *const (),
    device_period as *const (),
    start as *const (),
    stop as *const (),
    reset as *const (),
    set_event as *const (),
    service as *const (),
    // `IAudioClient2`
    can_offload as *const (),
    set_properties as *const (),
    size_limits as *const (),
    // `IAudioClient3`
    engine_periods as *const (),
    current_period as *const (),
    initialize_shared as *const (),
]);

pub fn create(flow: Flow) -> u64 {
    let client = Client {
        flow,
        level: Lock::new((1.0, false)),
        sides: Lock::new([1.0; 2]),
        state: Lock::new(None),
    };
    Object::create(&TABLE, Arc::new(client))
}

unsafe extern "system" fn client_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &INTERFACES) }
}

unsafe extern "system" fn initialize(
    this: u64,
    mode: u32,
    flags: u32,
    duration: i64,
    _period: i64,
    format: *const u8,
    _session: u64,
) -> i32 {
    const LOOPBACK: u32 = 0x2_0000;
    const BY_EVENT: u32 = 0x4_0000;
    const CONVERTS: u32 = 0x8000_0000;
    if format.is_null() {
        return E_POINTER;
    }
    let client = unsafe { client(this) };
    if client.state.lock().is_some() {
        return ALREADY_INITIALIZED;
    }
    match mode {
        SHARED => {}
        EXCLUSIVE => return EXCLUSIVE_NOT_ALLOWED,
        _ => return E_INVALIDARG,
    }
    if flags & LOOPBACK != 0 {
        return if client.flow == INPUT {
            WRONG_ENDPOINT
        } else {
            E_NOTIMPL
        };
    }
    let Some(format) = (unsafe { Format::read(format) }) else {
        return UNSUPPORTED_FORMAT;
    };
    if flags & CONVERTS == 0 && !is_like_mix(format) {
        return UNSUPPORTED_FORMAT;
    }
    let duration = duration.clamp(FEWEST_PERIODS * PERIOD, LONGEST);
    let capacity = (duration as u64 * format.rate as u64).div_ceil(SECOND as u64) as u32;
    let converter = Converter::new(format);
    let room = converter.most(capacity as u64).min(2 * sound::RATE as u64);
    let input = (client.flow == INPUT).then(|| Input::new(format));
    let stream = match input {
        Some(_) => Stream::record(room as u32),
        None => Stream::open(room as u32),
    };
    let Some(stream) = stream else {
        return match stream::card().is_present {
            0 => INVALIDATED,
            _ => E_OUTOFMEMORY,
        };
    };
    let bytes = capacity as usize * format.frame;
    *client.state.lock() = Some(State {
        stream,
        converter,
        input,
        capacity,
        by_event: flags & BY_EVENT != 0,
        has_event: false,
        is_running: false,
        buffer: alloc::vec![0; bytes.div_ceil(size_of::<u64>())],
        asked: None,
        ready: Vec::new(),
    });
    client.apply();
    S_OK
}

/// The kind of sample does not matter, but the rate and the channels have to be those of the mix.
fn is_like_mix(format: Format) -> bool {
    format.rate == sound::RATE && format.channels == MIX_CHANNELS
}

pub unsafe fn give<T>(target: *mut T, value: T) -> Result<(), i32> {
    if target.is_null() {
        return Err(E_POINTER);
    }
    unsafe { *target = value };
    Ok(())
}

pub unsafe fn put<T>(target: *mut T, value: T) -> i32 {
    unsafe { give(target, value) }.err().unwrap_or(S_OK)
}

unsafe extern "system" fn buffer_size(this: u64, target: *mut u32) -> i32 {
    unsafe { client(this).with(|state| give(target, state.capacity)) }
}

unsafe extern "system" fn latency(this: u64, target: *mut i64) -> i32 {
    unsafe { client(this).with(|_| give(target, LATENCY)) }
}

unsafe extern "system" fn padding(this: u64, target: *mut u32) -> i32 {
    unsafe {
        client(this).with(|state| {
            state.send();
            give(target, state.waiting())
        })
    }
}

fn give_mix_format() -> Result<u64, i32> {
    match crate::give_bytes(&MIX_FORMAT) {
        0 => Err(E_OUTOFMEMORY),
        format => Ok(format),
    }
}

unsafe extern "system" fn is_supported(
    _this: u64,
    mode: u32,
    format: *const u8,
    closest: *mut u64,
) -> i32 {
    if format.is_null() || mode == SHARED && closest.is_null() {
        return E_POINTER;
    }
    if mode > EXCLUSIVE {
        return E_INVALIDARG;
    }
    unsafe {
        if !closest.is_null() {
            *closest = 0;
        }
        if mode == EXCLUSIVE {
            return EXCLUSIVE_NOT_ALLOWED;
        }
        if Format::read(format).is_some_and(is_like_mix) {
            return S_OK;
        }
        match give_mix_format() {
            Ok(format) => {
                *closest = format;
                S_FALSE
            }
            Err(error) => error,
        }
    }
}

unsafe extern "system" fn mix_format(_this: u64, target: *mut u64) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    match give_mix_format() {
        Ok(format) => unsafe { put(target, format) },
        Err(error) => error,
    }
}

unsafe extern "system" fn device_period(_this: u64, usual: *mut i64, least: *mut i64) -> i32 {
    if usual.is_null() && least.is_null() {
        return E_POINTER;
    }
    for target in [usual, least] {
        if !target.is_null() {
            unsafe { *target = PERIOD };
        }
    }
    S_OK
}

unsafe extern "system" fn start(this: u64) -> i32 {
    unsafe {
        client(this).with(|state| {
            if state.is_running {
                return Err(NOT_STOPPED);
            }
            if state.by_event && !state.has_event {
                return Err(EVENT_NOT_SET);
            }
            state.is_running = true;
            state.stream.start();
            Ok(())
        })
    }
}

unsafe extern "system" fn stop(this: u64) -> i32 {
    unsafe {
        client(this).with(|state| {
            if !core::mem::take(&mut state.is_running) {
                return Err(S_FALSE);
            }
            state.stream.stop();
            Ok(())
        })
    }
}

unsafe extern "system" fn reset(this: u64) -> i32 {
    unsafe {
        client(this).with(|state| {
            if state.is_running {
                return Err(NOT_STOPPED);
            }
            if state.asked.is_some() {
                return Err(OPERATION_PENDING);
            }
            state.stream.reset();
            state.converter.reset();
            state.ready.clear();
            if let Some(input) = &mut state.input {
                input.reset();
            }
            Ok(())
        })
    }
}

unsafe extern "system" fn set_event(this: u64, event: u64) -> i32 {
    unsafe {
        client(this).with(|state| {
            if event == 0 {
                return Err(E_INVALIDARG);
            }
            if !state.by_event {
                return Err(EVENT_NOT_EXPECTED);
            }
            state.stream.set_event(event);
            state.has_event = true;
            Ok(())
        })
    }
}

unsafe extern "system" fn service(this: u64, id: *const u8, target: *mut u64) -> i32 {
    if id.is_null() || target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let client = client(this).clone();
        if client.state.lock().is_none() {
            return NOT_INITIALIZED;
        }
        let wanted = guid(id);
        let is_input = client.flow == INPUT;
        let object = match wanted {
            RENDER if is_input => return WRONG_ENDPOINT,
            capture::CAPTURE if is_input => capture::create(client),
            session::VOLUME if is_input => capture::volume(client),
            _ if is_input && session::SERVICES.contains(&wanted) => return E_NOINTERFACE,
            RENDER => Object::create(&RENDER_TABLE, client),
            CLOCK | CLOCK_2 => clock(client, wanted),
            STREAM_VOLUME => Object::create(&VOLUME_TABLE, client),
            capture::CAPTURE => return WRONG_ENDPOINT,
            _ if session::SERVICES.contains(&wanted) => session::own(),
            _ => return E_NOINTERFACE,
        };
        hand_over(object, id, target)
    }
}

// --- `IAudioClient2` and `IAudioClient3` ---

unsafe extern "system" fn can_offload(_this: u64, _category: u32, target: *mut i32) -> i32 {
    unsafe { put(target, 0) }
}

/// What kind of sound it is: it does not change anything here.
unsafe extern "system" fn set_properties(_this: u64, properties: *const u32) -> i32 {
    const SMALLEST: u32 = 12;
    if properties.is_null() {
        return E_POINTER;
    }
    if unsafe { *properties } < SMALLEST {
        return E_INVALIDARG;
    }
    S_OK
}

/// Only for cards that do part of the work.
extern "system" fn size_limits(_: u64, _: u64, _: i32, _: u64, _: u64) -> i32 {
    const OFFLOAD_ONLY: i32 = failure(0x24);
    OFFLOAD_ONLY
}

/// In frames: the usual one, what they are multiples of, the shortest one and the longest one.
unsafe extern "system" fn engine_periods(
    _this: u64,
    format: *const u8,
    usual: *mut u32,
    step: *mut u32,
    least: *mut u32,
    most: *mut u32,
) -> i32 {
    let targets = [usual, step, least, most];
    if format.is_null() || targets.iter().any(|target| target.is_null()) {
        return E_POINTER;
    }
    unsafe {
        if !Format::read(format).is_some_and(is_like_mix) {
            return UNSUPPORTED_FORMAT;
        }
        for target in targets {
            *target = PERIOD_FRAMES;
        }
    }
    S_OK
}

const PERIOD_FRAMES: u32 = (PERIOD * sound::RATE as i64 / SECOND) as u32;

unsafe extern "system" fn current_period(_this: u64, format: *mut u64, period: *mut u32) -> i32 {
    if format.is_null() || period.is_null() {
        return E_POINTER;
    }
    match give_mix_format() {
        Ok(mix) => unsafe {
            *format = mix;
            *period = PERIOD_FRAMES;
            S_OK
        },
        Err(error) => error,
    }
}

unsafe extern "system" fn initialize_shared(
    this: u64,
    flags: u32,
    period: u32,
    format: *const u8,
    session: u64,
) -> i32 {
    if period != PERIOD_FRAMES {
        return INVALID_PERIOD;
    }
    unsafe { initialize(this, SHARED, flags, 0, 0, format, session) }
}

// --- `IAudioRenderClient` ---

static RENDER_TABLE: Table<5> = Table([
    render_query as *const (),
    Object::<Shared>::add_reference as *const (),
    Object::<Shared>::release as *const (),
    get_buffer as *const (),
    release_buffer as *const (),
]);

unsafe extern "system" fn render_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RENDER]) }
}

unsafe extern "system" fn get_buffer(this: u64, count: u32, target: *mut u64) -> i32 {
    unsafe {
        client(this).with(|state| {
            give(target, 0)?;
            if state.asked.is_some() {
                return Err(OUT_OF_ORDER);
            }
            state.send();
            if count > state.capacity - state.waiting() {
                return Err(TOO_LARGE);
            }
            if count > 0 {
                state.asked = Some(count);
                *target = state.buffer.as_mut_ptr() as u64;
            }
            Ok(())
        })
    }
}

unsafe extern "system" fn release_buffer(this: u64, count: u32, flags: u32) -> i32 {
    const SILENT: u32 = 2;
    unsafe {
        client(this).with(|state| {
            let Some(asked) = state.asked else {
                return if count == 0 {
                    Ok(())
                } else {
                    Err(OUT_OF_ORDER)
                };
            };
            if count > asked {
                return Err(INVALID_SIZE);
            }
            state.asked = None;
            let format = state.converter.format;
            let size = count as usize * format.frame;
            // SAFETY: the buffer has room for `capacity` frames, and there are fewer.
            let bytes =
                core::slice::from_raw_parts_mut(state.buffer.as_mut_ptr().cast::<u8>(), size);
            if flags & SILENT != 0 {
                bytes.fill(format.silence());
            }
            state.converter.push(bytes, &mut state.ready);
            state.send();
            Ok(())
        })
    }
}

// --- `IAudioClock` ---

static CLOCK_TABLE: Table<6> = Table([
    clock_query as *const (),
    Object::<Shared>::add_reference as *const (),
    Object::<Shared>::release as *const (),
    clock_frequency as *const (),
    clock_position as *const (),
    clock_characteristics as *const (),
]);

static CLOCK_2_TABLE: Table<4> = Table([
    clock_query as *const (),
    Object::<Shared>::add_reference as *const (),
    Object::<Shared>::release as *const (),
    device_position as *const (),
]);

fn clock(client: Shared, wanted: u128) -> u64 {
    match wanted {
        CLOCK_2 => Object::create(&CLOCK_2_TABLE, client),
        _ => Object::create(&CLOCK_TABLE, client),
    }
}

unsafe extern "system" fn clock_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if target.is_null() {
            return E_POINTER;
        }
        let is_second = Object::<Shared>::is(this, &CLOCK_2_TABLE);
        match guid(id) {
            wanted @ (CLOCK | CLOCK_2) if (wanted == CLOCK_2) != is_second => {
                *target = clock(client(this).clone(), wanted);
            }
            CLOCK | CLOCK_2 | UNKNOWN => {
                add_reference(this);
                *target = this;
            }
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        }
    }
    S_OK
}

/// The position is counted in frames of the program's.
unsafe extern "system" fn clock_frequency(this: u64, target: *mut u64) -> i32 {
    unsafe { client(this).with(|state| give(target, state.rate())) }
}

unsafe extern "system" fn clock_position(this: u64, target: *mut u64, time: *mut u64) -> i32 {
    unsafe {
        client(this).with(|state| {
            let information = state.stream.information();
            let position = match state.input {
                Some(_) => information.position * state.rate() / sound::RATE as u64,
                None => state.converter.heard(information.position),
            };
            give(target, position)?;
            if !time.is_null() {
                *time = information.time as u64;
            }
            Ok(())
        })
    }
}

unsafe extern "system" fn clock_characteristics(_this: u64, target: *mut u32) -> i32 {
    unsafe { put(target, 0) }
}

unsafe extern "system" fn device_position(this: u64, target: *mut u64, time: *mut u64) -> i32 {
    unsafe { clock_position(this, target, time) }
}

// --- `IAudioStreamVolume` ---

static VOLUME_TABLE: Table<8> = Table([
    volume_query as *const (),
    Object::<Shared>::add_reference as *const (),
    Object::<Shared>::release as *const (),
    volume_channels as *const (),
    volume_set as *const (),
    volume_get as *const (),
    volume_set_all as *const (),
    volume_get_all as *const (),
]);

unsafe extern "system" fn volume_query(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[STREAM_VOLUME]) }
}

/// Those of the program's format. From the third on they have no volume of their own.
fn channels(client: &Client) -> u32 {
    let state = client.state.lock();
    let channels = state.as_ref().map(|state| state.converter.format.channels);
    channels.unwrap_or(MIX_CHANNELS) as u32
}

unsafe extern "system" fn volume_channels(this: u64, target: *mut u32) -> i32 {
    unsafe { put(target, channels(client(this))) }
}

pub fn is_level(level: f32) -> bool {
    (0.0..=1.0).contains(&level)
}

unsafe extern "system" fn volume_set(this: u64, channel: u32, level: f32) -> i32 {
    let client = unsafe { client(this) };
    if channel >= channels(client) || !is_level(level) {
        return E_INVALIDARG;
    }
    match channels(client) {
        1 => *client.sides.lock() = [level; 2],
        _ => match client.sides.lock().get_mut(channel as usize) {
            Some(side) => *side = level,
            None => return E_NOTIMPL,
        },
    }
    client.apply();
    S_OK
}

unsafe extern "system" fn volume_get(this: u64, channel: u32, target: *mut f32) -> i32 {
    let client = unsafe { client(this) };
    if channel >= channels(client) {
        return E_INVALIDARG;
    }
    let level = client.sides.lock().get(channel as usize).copied();
    unsafe { put(target, level.unwrap_or(1.0)) }
}

unsafe extern "system" fn volume_set_all(this: u64, count: u32, levels: *const f32) -> i32 {
    if levels.is_null() {
        return E_POINTER;
    }
    let client = unsafe { client(this) };
    if count != channels(client) {
        return E_INVALIDARG;
    }
    let levels = unsafe { core::slice::from_raw_parts(levels, count as usize) };
    if !levels.iter().copied().all(is_level) {
        return E_INVALIDARG;
    }
    // From the third on there is only one volume that can be given: that of leaving it as it is.
    if levels.iter().skip(2).any(|&level| level != 1.0) {
        return E_NOTIMPL;
    }
    *client.sides.lock() = [levels[0], *levels.get(1).unwrap_or(&levels[0])];
    client.apply();
    S_OK
}

unsafe extern "system" fn volume_get_all(this: u64, count: u32, levels: *mut f32) -> i32 {
    if levels.is_null() {
        return E_POINTER;
    }
    let client = unsafe { client(this) };
    if count != channels(client) {
        return E_INVALIDARG;
    }
    let sides = *client.sides.lock();
    for channel in 0..count as usize {
        unsafe { *levels.add(channel) = sides.get(channel).copied().unwrap_or(1.0) };
    }
    S_OK
}
