//! `IXAudio2`, in its two forms: that of versions 2.8 and 2.9, and that of 2.7, which is created
//! through COM and also lists the devices.

use crate::effect::Descriptions;
use crate::engine::{Engine, counter};
use crate::graph::Kind;
use crate::object::{Object, Table, query};
use crate::source::{Samples, Source};
use crate::voice::{self, Sends};
use crate::{E_INVALIDARG, E_POINTER, FORMAT_UNSUPPORTED, S_OK, stream};
use alloc::sync::Arc;
use alloc::vec::Vec;

const VERSION_9: u128 = 0x2B02E3CF_2E0B_4EC3_BE45_1B2A3FE7210D;
const VERSION_8: u128 = 0x60D8DAC8_5AA1_4E8E_B597_2F5E2883D484;
const VERSION_7: u128 = 0x8BCF1F58_9FE7_4583_8AC6_E2ADC465C8BB;
const EXTENSION: u128 = 0x84AC29BB_D619_44D2_B197_E4ACF7DF3ED6;

struct Device {
    engine: Arc<Engine>,
    is_old: bool,
}

impl Drop for Device {
    fn drop(&mut self) {
        self.engine.end();
        // The voices have a reference to the engine: they end here if the program did not do it.
        let voices = {
            let mut graph = self.engine.graph.lock();
            graph.pending.clear();
            graph.master = None;
            core::mem::take(&mut graph.voices)
        };
        for voice in voices.into_values() {
            // SAFETY: the voice has just been taken away, and it had that object.
            unsafe { voice::free(voice.object) };
        }
    }
}

type This = Object<Device>;

static TABLE: Table<13> = Table([
    ask as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    add_callback as *const (),
    remove_callback as *const (),
    create_source as *const (),
    create_submix as *const (),
    create_master as *const (),
    start as *const (),
    stop as *const (),
    commit as *const (),
    performance as *const (),
    set_debug as *const (),
]);

static OLD_TABLE: Table<16> = Table([
    ask as *const (),
    This::add_reference as *const (),
    This::release as *const (),
    count_devices as *const (),
    device_details as *const (),
    initialize as *const (),
    add_callback as *const (),
    remove_callback as *const (),
    create_source as *const (),
    create_submix as *const (),
    create_old_master as *const (),
    start as *const (),
    stop as *const (),
    commit as *const (),
    performance as *const (),
    set_debug as *const (),
]);

pub fn create(is_old: bool) -> Option<u64> {
    let device = Device {
        engine: Engine::new()?,
        is_old,
    };
    Some(match is_old {
        true => Object::create(&OLD_TABLE, device),
        false => Object::create(&TABLE, device),
    })
}

unsafe fn device<'a>(this: u64) -> &'a Device {
    &unsafe { This::at(this) }.data
}

unsafe extern "system" fn ask(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        if !device(this).is_old && !target.is_null() && crate::object::guid(id) == EXTENSION {
            crate::object::add_reference(this);
            *target = Object::create(&EXTENSION_TABLE, Owner(this));
            return S_OK;
        }
        match device(this).is_old {
            true => query(this, id, target, &[VERSION_7]),
            false => query(this, id, target, &[VERSION_8, VERSION_9]),
        }
    }
}

unsafe extern "system" fn add_callback(this: u64, callback: u64) -> i32 {
    if callback == 0 {
        return E_INVALIDARG;
    }
    let engine = unsafe { &device(this).engine };
    engine.graph.lock().callbacks.push(callback);
    S_OK
}

unsafe extern "system" fn remove_callback(this: u64, callback: u64) {
    let engine = unsafe { &device(this).engine };
    engine.graph.lock().callbacks.retain(|&one| one != callback);
    engine.wait_for_engine();
}

unsafe fn hand_over(target: *mut u64, created: Result<u64, i32>) -> i32 {
    match created {
        Ok(voice) => {
            unsafe { *target = voice };
            S_OK
        }
        Err(error) => error,
    }
}

unsafe extern "system" fn create_source(
    this: u64,
    target: *mut u64,
    format: *const u8,
    flags: u32,
    most_ratio: f32,
    callback: u64,
    sends: *const Sends,
    effects: *const Descriptions,
) -> i32 {
    const MOST_RATIO: f32 = 1024.0;
    if target.is_null() || format.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        if !(1.0 / MOST_RATIO..=MOST_RATIO).contains(&most_ratio) {
            return E_INVALIDARG;
        }
        let Some(samples) = Samples::read(format) else {
            return FORMAT_UNSUPPORTED;
        };
        let device = device(this);
        let source = Source::new(samples, most_ratio, callback);
        let (engine, is_old) = (&device.engine, device.is_old);
        let created = voice::create_source(engine, source, flags, sends, effects, is_old);
        hand_over(target, created)
    }
}

unsafe extern "system" fn create_submix(
    this: u64,
    target: *mut u64,
    channels: u32,
    rate: u32,
    flags: u32,
    stage: u32,
    sends: *const Sends,
    effects: *const Descriptions,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let device = device(this);
        let numbers = [channels, rate, flags, stage];
        let created = voice::create_submix(&device.engine, numbers, sends, effects, device.is_old);
        hand_over(target, created)
    }
}

/// There is only one device, so its name does not matter.
unsafe extern "system" fn create_master(
    this: u64,
    target: *mut u64,
    channels: u32,
    rate: u32,
    _flags: u32,
    _name: u64,
    effects: *const Descriptions,
    _category: u32,
) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe {
        *target = 0;
        let device = device(this);
        let engine = &device.engine;
        let created = voice::create_master(engine, channels, rate, effects, device.is_old);
        hand_over(target, created)
    }
}

unsafe extern "system" fn create_old_master(
    this: u64,
    target: *mut u64,
    channels: u32,
    rate: u32,
    flags: u32,
    device: u32,
    effects: *const Descriptions,
) -> i32 {
    if device != 0 {
        return E_INVALIDARG;
    }
    unsafe { create_master(this, target, channels, rate, flags, 0, effects, 0) }
}

unsafe extern "system" fn start(this: u64) -> i32 {
    let engine = unsafe { &device(this).engine };
    engine.graph.lock().is_running = true;
    engine.wake();
    S_OK
}

unsafe extern "system" fn stop(this: u64) {
    let engine = unsafe { &device(this).engine };
    engine.graph.lock().is_running = false;
    engine.wake();
}

/// Makes the changes of a group, or with zero, all of them.
unsafe extern "system" fn commit(this: u64, group: u32) -> i32 {
    let engine = unsafe { &device(this).engine };
    let group = (group != 0).then_some(group);
    engine.graph.lock().commit(group);
    S_OK
}

/// `XAUDIO2_PERFORMANCE_DATA`.
#[repr(C, packed)]
#[derive(Default)]
struct Performance {
    spent: u64,
    total: u64,
    least: u32,
    most: u32,
    memory: u32,
    latency: u32,
    glitches: u32,
    active_sources: u32,
    sources: u32,
    submixes: u32,
    resamplers: u32,
    matrices: u32,
    xma: [u32; 2],
}

const _: () = assert!(size_of::<Performance>() == 64);

unsafe extern "system" fn performance(this: u64, target: *mut Performance) {
    if target.is_null() {
        return;
    }
    let engine = unsafe { &device(this).engine };
    let mut data = Performance {
        latency: engine.waiting(),
        ..Performance::default()
    };
    {
        let mut spent = engine.spent.lock();
        let now = counter();
        (data.spent, data.total) = (spent.total, (now - spent.since) as u64);
        (data.least, data.most) = (spent.least, spent.most);
        *spent = crate::engine::Spent {
            since: now,
            ..Default::default()
        };
    }
    for voice in engine.graph.lock().voices.values() {
        match &voice.kind {
            Kind::Source(source) => {
                data.sources += 1;
                data.active_sources += source.is_playing as u32;
                data.resamplers += (source.is_playing && source.rate != voice.rate) as u32;
            }
            Kind::Submix => data.submixes += 1,
            Kind::Master => continue,
        }
        data.matrices += voice.outputs.len() as u32;
    }
    unsafe { target.write(data) };
}

/// There are no messages to choose.
extern "system" fn set_debug(_this: u64, _configuration: u64, _reserved: u64) {}

// --- Those of version 2.7 ---

unsafe extern "system" fn count_devices(_this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_POINTER;
    }
    unsafe { *target = (stream::card().is_present != 0) as u32 };
    S_OK
}

/// `XAUDIO2_DEVICE_DETAILS`: its identifier, its name, what it is used for and its format.
unsafe extern "system" fn device_details(_this: u64, index: u32, target: *mut u8) -> i32 {
    const NAME: &str = "Altavoces (windrost)";
    const ID: &str = "{0.0.0.00000000}.{6d692d6f-7300-4c0a-9e1f-000000000001}";
    const UNITS: usize = 256;
    const FOR_EVERYTHING: u32 = 0xF;
    if target.is_null() {
        return E_POINTER;
    }
    if index != 0 || stream::card().is_present == 0 {
        return E_INVALIDARG;
    }
    let mut bytes = Vec::with_capacity(1068);
    for text in [ID, NAME] {
        let units = text.encode_utf16().chain(core::iter::repeat(0));
        bytes.extend(units.take(UNITS).flat_map(u16::to_le_bytes));
    }
    bytes.extend(FOR_EVERYTHING.to_le_bytes());
    bytes.extend(crate::effect::format(48_000, 2));
    unsafe { target.copy_from_nonoverlapping(bytes.as_ptr(), bytes.len()) };
    S_OK
}

/// It is already ready when it is created.
extern "system" fn initialize(_this: u64, _flags: u32, _processor: u32) -> i32 {
    S_OK
}

// --- `IXAudio2Extension` ---

struct Owner(u64);

impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: it is the reference that was added on creating it.
        unsafe { crate::object::release(self.0) };
    }
}

static EXTENSION_TABLE: Table<5> = Table([
    ask_extension as *const (),
    Object::<Owner>::add_reference as *const (),
    Object::<Owner>::release as *const (),
    quantum as *const (),
    processor as *const (),
]);

unsafe extern "system" fn ask_extension(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe {
        match crate::object::guid(id) {
            EXTENSION => query(this, id, target, &[EXTENSION]),
            _ => ask(Object::<Owner>::at(this).data.0, id, target),
        }
    }
}

/// Each pass is one hundredth of a second.
unsafe extern "system" fn quantum(_this: u64, above: *mut u32, below: *mut u32) {
    unsafe {
        if !above.is_null() {
            *above = 1;
        }
        if !below.is_null() {
            *below = crate::graph::PASSES;
        }
    }
}

unsafe extern "system" fn processor(_this: u64, target: *mut u32) {
    if !target.is_null() {
        unsafe { *target = 1 };
    }
}
