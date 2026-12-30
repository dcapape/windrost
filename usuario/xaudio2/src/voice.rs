//! The voices as the program sees them: `IXAudio2SourceVoice`, `IXAudio2SubmixVoice` and
//! `IXAudio2MasteringVoice`. They have no `IUnknown`: they end with `DestroyVoice`.

use crate::effect::{Chain, Descriptions};
use crate::engine::Engine;
use crate::filter::{Filter, KINDS, Shape, WIDEST};
use crate::graph::{Graph, Kind, Output, PASSES, Voice};
use crate::matrix;
use crate::object::Table;
use crate::source::{Description, Source};
use crate::{E_INVALIDARG, INVALID_CALL, S_OK};
use alloc::boxed::Box;
use alloc::sync::Arc;
use alloc::vec::Vec;

const MOST_VOLUME: f32 = 16_777_216.0;
const SLOWEST: f32 = 1.0 / 1024.0;

/// `XAUDIO2_VOICE_…`.
pub const NO_PITCH: u32 = 2;
pub const NO_CONVERSION: u32 = 4;
pub const HAS_FILTER: u32 = 8;
/// In a send, that it has a filter.
const SEND_HAS_FILTER: u32 = 0x80;

/// What the program has. The table goes in front.
#[repr(C)]
pub struct Object {
    table: *const (),
    engine: Arc<Engine>,
    id: u64,
    is_old: bool,
}

unsafe fn object<'a>(this: u64) -> &'a Object {
    unsafe { &*(this as *const Object) }
}

macro_rules! table {
    ($name:ident, $size:literal, $($more:ident),*) => {
        static $name: Table<$size> = Table([
            details as *const (),
            set_outputs as *const (),
            set_effects as *const (),
            enable_effect as *const (),
            disable_effect as *const (),
            effect_state as *const (),
            set_effect as *const (),
            get_effect as *const (),
            set_filter as *const (),
            get_filter as *const (),
            set_output_filter as *const (),
            get_output_filter as *const (),
            set_volume as *const (),
            get_volume as *const (),
            set_channels as *const (),
            get_channels as *const (),
            set_matrix as *const (),
            get_matrix as *const (),
            destroy as *const (),
            $($more as *const (),)*
        ]);
    };
}

table!(
    SOURCE, 29, start, stop, submit, flush, end_stream, end_loop, state, set_ratio, get_ratio,
    set_rate
);
table!(SUBMIX, 19,);
table!(MASTER, 20, speakers);

/// `XAUDIO2_VOICE_SENDS` and `XAUDIO2_SEND_DESCRIPTOR`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Sends {
    count: u32,
    all: *const Send,
}

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Send {
    flags: u32,
    voice: u64,
}

/// Where the program wants a voice to go, already checked, and the rate it needs.
struct Route {
    outputs: Vec<(u64, usize, bool)>,
    rate: Option<u32>,
}

/// If it does not say, it goes to the last one.
unsafe fn route(graph: &Graph, sends: *const Sends, stage: Option<u32>) -> Result<Route, i32> {
    if sends.is_null() {
        let id = graph.master.ok_or(INVALID_CALL)?;
        let master = graph.voices.get(&id).ok_or(INVALID_CALL)?;
        return Ok(Route {
            outputs: alloc::vec![(id, master.channels, false)],
            rate: Some(master.rate),
        });
    }
    let sends = unsafe { sends.read() };
    let mut route = Route {
        outputs: Vec::new(),
        rate: None,
    };
    if sends.count > 0 && sends.all.is_null() {
        return Err(E_INVALIDARG);
    }
    for at in 0..sends.count as usize {
        let send = unsafe { sends.all.add(at).read() };
        if send.voice == 0 {
            return Err(E_INVALIDARG);
        }
        let id = unsafe { object(send.voice) }.id;
        let voice = graph.voices.get(&id).ok_or(INVALID_CALL)?;
        let is_later = match voice.kind {
            Kind::Source(_) => false,
            Kind::Submix => stage.is_none_or(|stage| voice.stage > stage),
            Kind::Master => true,
        };
        let is_repeated = route.outputs.iter().any(|(other, ..)| *other == id);
        // All of them have to go at the same rate.
        if !is_later || is_repeated || route.rate.is_some_and(|rate| rate != voice.rate) {
            return Err(INVALID_CALL);
        }
        route.rate = Some(voice.rate);
        let has_filter = send.flags & SEND_HAS_FILTER != 0;
        route.outputs.push((id, voice.channels, has_filter));
    }
    Ok(route)
}

impl Route {
    fn outputs(&self, from: usize) -> Vec<Output> {
        let outputs = self.outputs.iter();
        outputs
            .map(|&(to, channels, has_filter)| Output::new(to, from, channels, has_filter))
            .collect()
    }
}

/// Gives the program its object and leaves the voice in its place.
fn hand_over(engine: &Arc<Engine>, graph: &mut Graph, voice: Voice, is_old: bool) -> u64 {
    let table: *const () = match voice.kind {
        Kind::Source(_) => (&raw const SOURCE).cast(),
        Kind::Submix => (&raw const SUBMIX).cast(),
        Kind::Master => (&raw const MASTER).cast(),
    };
    let id = graph.add(voice);
    let object = Box::into_raw(Box::new(Object {
        table,
        engine: engine.clone(),
        id,
        is_old,
    })) as u64;
    if let Some(voice) = graph.voices.get_mut(&id) {
        voice.object = object;
    }
    object
}

pub unsafe fn create_source(
    engine: &Arc<Engine>,
    source: Source,
    flags: u32,
    sends: *const Sends,
    chain: *const Descriptions,
    is_old: bool,
) -> Result<u64, i32> {
    const USUAL_RATE: u32 = 48_000;
    unsafe {
        let own = source.samples.rate();
        let (rate, channels) = {
            let graph = engine.graph.lock();
            let route = route(&graph, sends, None)?;
            let master = graph.master.and_then(|id| graph.voices.get(&id));
            let usual = master.map_or(USUAL_RATE, |master| master.rate);
            (route.rate.unwrap_or(usual), source.samples.channels())
        };
        if flags & NO_CONVERSION != 0 && rate != own {
            return Err(INVALID_CALL);
        }
        // The effects belong to the program: the voices cannot be locked.
        let chain = Chain::new(chain, rate, channels)?;
        let mut graph = engine.graph.lock();
        let route = route(&graph, sends, None)?;
        let mut voice = Voice::new(Kind::Source(source), flags, channels, rate);
        finish(&mut voice, chain, &route);
        Ok(hand_over(engine, &mut graph, voice, is_old))
    }
}

fn finish(voice: &mut Voice, chain: Chain, route: &Route) {
    voice.filter = (voice.flags & HAS_FILTER != 0).then(Filter::new);
    voice.out_channels = chain.channels();
    voice.channel_volumes = alloc::vec![1.0; voice.out_channels];
    voice.outputs = route.outputs(voice.out_channels);
    voice.chain = chain;
}

fn is_rate(rate: u32) -> bool {
    (1000..=200_000).contains(&rate) && rate.is_multiple_of(PASSES)
}

pub unsafe fn create_submix(
    engine: &Arc<Engine>,
    [channels, rate, flags, stage]: [u32; 4],
    sends: *const Sends,
    chain: *const Descriptions,
    is_old: bool,
) -> Result<u64, i32> {
    if !(1..=64).contains(&channels) || !is_rate(rate) {
        return Err(E_INVALIDARG);
    }
    unsafe {
        let chain = Chain::new(chain, rate, channels as usize)?;
        let mut graph = engine.graph.lock();
        let route = route(&graph, sends, Some(stage))?;
        let mut voice = Voice::new(Kind::Submix, flags, channels as usize, rate);
        voice.stage = stage;
        finish(&mut voice, chain, &route);
        Ok(hand_over(engine, &mut graph, voice, is_old))
    }
}

/// With zeros, the channels and the rate are those of the card.
pub unsafe fn create_master(
    engine: &Arc<Engine>,
    channels: u32,
    rate: u32,
    chain: *const Descriptions,
    is_old: bool,
) -> Result<u64, i32> {
    const NOT_FOUND: i32 = 0x8007_0490_u32 as i32;
    let channels = if channels == 0 { 2 } else { channels as usize };
    let rate = if rate == 0 { 48_000 } else { rate };
    if channels > 64 || !is_rate(rate) {
        return Err(E_INVALIDARG);
    }
    if engine.graph.lock().master.is_some() {
        return Err(INVALID_CALL);
    }
    let chain = unsafe { Chain::new(chain, rate, channels) }?;
    if !engine.open() {
        return Err(NOT_FOUND);
    }
    let object = {
        let mut graph = engine.graph.lock();
        let mut voice = Voice::new(Kind::Master, 0, channels, rate);
        // The last step is to the two sides of the card.
        let route = Route {
            outputs: alloc::vec![(0, 2, false)],
            rate: None,
        };
        finish(&mut voice, chain, &route);
        let object = hand_over(engine, &mut graph, voice, is_old);
        graph.master = Some(unsafe { self::object(object) }.id);
        object
    };
    engine.wake();
    Ok(object)
}

/// Frees the object of a voice that has already been taken away.
pub unsafe fn free(object: u64) {
    drop(unsafe { Box::from_raw(object as *mut Object) });
}

/// Reads or changes the voice, which is locked meanwhile.
unsafe fn with<R>(this: u64, action: impl FnOnce(&mut Voice) -> R) -> Option<R> {
    let object = unsafe { object(this) };
    let mut graph = object.engine.graph.lock();
    graph.voices.get_mut(&object.id).map(action)
}

/// Makes a change now, or leaves it for `CommitChanges` if it has a group.
unsafe fn change(
    this: u64,
    group: u32,
    action: impl FnOnce(&mut Voice) + core::marker::Send + 'static,
) {
    let object = unsafe { object(this) };
    let id = object.id;
    let mut graph = object.engine.graph.lock();
    let change = move |graph: &mut Graph| {
        if let Some(voice) = graph.voices.get_mut(&id) {
            action(voice);
        }
    };
    match group {
        0 => change(&mut graph),
        _ => graph.pending.push((group, Box::new(change))),
    }
}

fn answer(is_right: Option<bool>) -> i32 {
    match is_right {
        Some(true) => S_OK,
        _ => INVALID_CALL,
    }
}

/// `XAUDIO2_VOICE_DETAILS`: in version 2.7 the flags in use are missing.
unsafe extern "system" fn details(this: u64, target: *mut u32) {
    if target.is_null() {
        return;
    }
    let details = unsafe {
        with(this, |voice| {
            let rate = match &voice.kind {
                Kind::Source(source) => source.samples.rate(),
                _ => voice.rate,
            };
            [voice.flags, voice.flags, voice.channels as u32, rate]
        })
    };
    let details = details.unwrap_or_default();
    let details = &details[unsafe { object(this) }.is_old as usize..];
    unsafe { target.copy_from_nonoverlapping(details.as_ptr(), details.len()) };
}

unsafe extern "system" fn set_outputs(this: u64, sends: *const Sends) -> i32 {
    unsafe {
        let object = object(this);
        let mut graph = object.engine.graph.lock();
        let Some(voice) = graph.voices.get(&object.id) else {
            return INVALID_CALL;
        };
        let stage = match voice.kind {
            Kind::Source(_) => None,
            Kind::Submix => Some(voice.stage),
            Kind::Master => return INVALID_CALL,
        };
        let route = match route(&graph, sends, stage) {
            Ok(route) => route,
            Err(error) => return error,
        };
        let Some(voice) = graph.voices.get_mut(&object.id) else {
            return INVALID_CALL;
        };
        if let (Kind::Source(source), Some(rate)) = (&voice.kind, route.rate) {
            // The effects are already prepared for a rate.
            if rate != voice.rate
                && (voice.chain.is_enabled(0).is_some()
                    || voice.flags & NO_CONVERSION != 0 && rate != source.rate)
            {
                return INVALID_CALL;
            }
            voice.rate = rate;
        }
        // Those that it already had stay as they were.
        let mut old = core::mem::take(&mut voice.outputs);
        voice.outputs = route.outputs(voice.out_channels);
        for output in &mut voice.outputs {
            if let Some(at) = old.iter().position(|old| old.to == output.to) {
                let old = old.swap_remove(at);
                if old.filter.is_some() == output.filter.is_some() {
                    *output = old;
                }
            }
        }
    }
    S_OK
}

unsafe extern "system" fn set_effects(this: u64, wanted: *const Descriptions) -> i32 {
    unsafe {
        let Some((rate, channels)) = with(this, |voice| (voice.rate, voice.channels)) else {
            return INVALID_CALL;
        };
        let chain = match Chain::new(wanted, rate, channels) {
            Ok(chain) => chain,
            Err(error) => return error,
        };
        let old = with(this, |voice| {
            // The matrices are for the channels that there were.
            if chain.channels() != voice.out_channels {
                return Err(chain);
            }
            Ok(core::mem::replace(&mut voice.chain, chain))
        });
        // They are released here, with the voices unlocked.
        match old {
            Some(Ok(_)) => S_OK,
            _ => INVALID_CALL,
        }
    }
}

unsafe fn switch_effect(this: u64, index: u32, group: u32, is_enabled: bool) -> i32 {
    unsafe {
        let exists = with(this, |voice| voice.chain.is_enabled(index).is_some());
        if exists == Some(true) {
            change(this, group, move |voice| {
                voice.chain.enable(index, is_enabled)
            });
        }
        answer(exists)
    }
}

unsafe extern "system" fn enable_effect(this: u64, index: u32, group: u32) -> i32 {
    unsafe { switch_effect(this, index, group, true) }
}

unsafe extern "system" fn disable_effect(this: u64, index: u32, group: u32) -> i32 {
    unsafe { switch_effect(this, index, group, false) }
}

unsafe extern "system" fn effect_state(this: u64, index: u32, target: *mut i32) {
    if !target.is_null() {
        let state = unsafe { with(this, |voice| voice.chain.is_enabled(index)) };
        unsafe { *target = (state.flatten() == Some(true)) as i32 };
    }
}

unsafe extern "system" fn set_effect(
    this: u64,
    index: u32,
    values: *const u8,
    size: u32,
    group: u32,
) -> i32 {
    if values.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let is_right = with(this, |voice| voice.chain.has_parameters(index));
        if is_right == Some(true) {
            let values = core::slice::from_raw_parts(values, size as usize).to_vec();
            change(this, group, move |voice| voice.chain.set(index, &values));
        }
        answer(is_right)
    }
}

unsafe extern "system" fn get_effect(this: u64, index: u32, target: *mut u8, size: u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        answer(with(this, |voice| {
            voice.chain.get(index, target, size);
            voice.chain.has_parameters(index)
        }))
    }
}

unsafe fn read_shape(shape: *const Shape) -> Option<Shape> {
    if shape.is_null() {
        return None;
    }
    let shape = unsafe { shape.read_unaligned() };
    let is_valid = shape.kind < KINDS
        && (0.0..=1.0).contains(&shape.frequency)
        && (shape.width > 0.0 && shape.width <= WIDEST || shape.kind >= 4);
    is_valid.then_some(shape)
}

unsafe extern "system" fn set_filter(this: u64, shape: *const Shape, group: u32) -> i32 {
    unsafe {
        let Some(shape) = read_shape(shape) else {
            return E_INVALIDARG;
        };
        let has_it = with(this, |voice| voice.filter.is_some());
        change(this, group, move |voice| {
            if let Some(filter) = &mut voice.filter {
                filter.shape = shape;
            }
        });
        answer(has_it)
    }
}

unsafe extern "system" fn get_filter(this: u64, target: *mut Shape) {
    unsafe {
        let shape = with(this, |voice| {
            voice.filter.as_ref().map(|filter| filter.shape)
        });
        if let Some(shape) = shape.flatten().filter(|_| !target.is_null()) {
            target.write_unaligned(shape);
        }
    }
}

/// The output that goes to that voice, or the only one there is.
fn output(voice: &mut Voice, to: Option<u64>) -> Option<&mut Output> {
    match to {
        Some(to) => voice.outputs.iter_mut().find(|output| output.to == to),
        None if voice.outputs.len() == 1 => voice.outputs.first_mut(),
        None => None,
    }
}

unsafe fn target_id(target: u64) -> Option<u64> {
    (target != 0).then(|| unsafe { object(target) }.id)
}

unsafe extern "system" fn set_output_filter(
    this: u64,
    target: u64,
    shape: *const Shape,
    group: u32,
) -> i32 {
    unsafe {
        let Some(shape) = read_shape(shape) else {
            return E_INVALIDARG;
        };
        let to = target_id(target);
        let has_it = with(this, |voice| {
            output(voice, to).is_some_and(|output| output.filter.is_some())
        });
        change(this, group, move |voice| {
            if let Some(filter) = output(voice, to).and_then(|output| output.filter.as_mut()) {
                filter.shape = shape;
            }
        });
        answer(has_it)
    }
}

unsafe extern "system" fn get_output_filter(this: u64, target: u64, shape: *mut Shape) {
    unsafe {
        let to = target_id(target);
        let own = with(this, |voice| {
            Some(output(voice, to)?.filter.as_ref()?.shape)
        });
        if let Some(own) = own.flatten().filter(|_| !shape.is_null()) {
            shape.write_unaligned(own);
        }
    }
}

fn is_volume(volume: f32) -> bool {
    volume.abs() <= MOST_VOLUME
}

unsafe extern "system" fn set_volume(this: u64, volume: f32, group: u32) -> i32 {
    if !is_volume(volume) {
        return E_INVALIDARG;
    }
    unsafe { change(this, group, move |voice| voice.volume = volume) };
    S_OK
}

unsafe extern "system" fn get_volume(this: u64, target: *mut f32) {
    if !target.is_null() {
        unsafe { *target = with(this, |voice| voice.volume).unwrap_or_default() };
    }
}

unsafe fn read_volumes(values: *const f32, count: usize) -> Option<Vec<f32>> {
    if values.is_null() {
        return None;
    }
    let values: Vec<f32> = (0..count)
        .map(|at| unsafe { values.add(at).read_unaligned() })
        .collect();
    values
        .iter()
        .all(|&value| is_volume(value))
        .then_some(values)
}

unsafe extern "system" fn set_channels(
    this: u64,
    count: u32,
    volumes: *const f32,
    group: u32,
) -> i32 {
    unsafe {
        let is_right = with(this, |voice| voice.out_channels == count as usize);
        if is_right != Some(true) {
            return INVALID_CALL;
        }
        let Some(volumes) = read_volumes(volumes, count as usize) else {
            return E_INVALIDARG;
        };
        change(this, group, move |voice| {
            if volumes.len() == voice.out_channels {
                voice.channel_volumes = volumes;
            }
        });
    }
    S_OK
}

unsafe extern "system" fn get_channels(this: u64, count: u32, target: *mut f32) {
    if target.is_null() {
        return;
    }
    unsafe {
        with(this, |voice| {
            let count = voice.channel_volumes.len().min(count as usize);
            target.copy_from_nonoverlapping(voice.channel_volumes.as_ptr(), count);
        });
    }
}

unsafe extern "system" fn set_matrix(
    this: u64,
    target: u64,
    from: u32,
    to: u32,
    levels: *const f32,
    group: u32,
) -> i32 {
    unsafe {
        let id = target_id(target);
        let size = from as usize * to as usize;
        let is_right = with(this, |voice| {
            let is_own = from as usize == voice.out_channels && !matches!(voice.kind, Kind::Master);
            is_own && output(voice, id).is_some_and(|output| output.matrix.len() == size)
        });
        if is_right != Some(true) {
            return INVALID_CALL;
        }
        let Some(levels) = read_volumes(levels, size) else {
            return E_INVALIDARG;
        };
        change(this, group, move |voice| {
            if let Some(output) = output(voice, id).filter(|output| output.matrix.len() == size) {
                output.matrix = levels;
            }
        });
    }
    S_OK
}

unsafe extern "system" fn get_matrix(this: u64, target: u64, from: u32, to: u32, levels: *mut f32) {
    if levels.is_null() {
        return;
    }
    unsafe {
        let id = target_id(target);
        with(this, |voice| {
            if let Some(output) = output(voice, id) {
                let count = output.matrix.len().min(from as usize * to as usize);
                levels.copy_from_nonoverlapping(output.matrix.as_ptr(), count);
            }
        });
    }
}

/// It fails if another one is still sending it its sound.
unsafe extern "system" fn destroy(this: u64) {
    unsafe {
        let (engine, id) = {
            let object = object(this);
            (object.engine.clone(), object.id)
        };
        let voice = {
            let mut graph = engine.graph.lock();
            let voices = graph.voices.values();
            if voices
                .flat_map(|voice| &voice.outputs)
                .any(|output| output.to == id)
            {
                return;
            }
            if graph.master == Some(id) {
                graph.master = None;
            }
            graph.voices.remove(&id)
        };
        engine.wait_for(id);
        // Its effects belong to the program, so they end with the voices unlocked.
        if let Some(voice) = voice {
            if matches!(voice.kind, Kind::Master) {
                engine.close();
            }
            drop(voice);
            free(this);
        }
    }
}

// --- Those of the sources ---

unsafe fn with_source<R>(this: u64, action: impl FnOnce(&mut Source) -> R) -> Option<R> {
    unsafe { with(this, |voice| voice.source().map(action)) }.flatten()
}

unsafe fn change_source(
    this: u64,
    group: u32,
    action: impl FnOnce(&mut Source) + core::marker::Send + 'static,
) {
    unsafe {
        change(this, group, move |voice| {
            if let Some(source) = voice.source() {
                action(source);
            }
        });
    }
}

unsafe extern "system" fn start(this: u64, _flags: u32, group: u32) -> i32 {
    unsafe {
        change_source(this, group, |source| {
            source.is_playing = true;
            source.has_tail = false;
        });
    }
    S_OK
}

unsafe extern "system" fn stop(this: u64, flags: u32, group: u32) -> i32 {
    const PLAY_TAILS: u32 = 0x20;
    unsafe {
        change_source(this, group, move |source| {
            source.is_playing = false;
            source.has_tail = flags & PLAY_TAILS != 0;
        });
    }
    S_OK
}

/// There is no compressed sound of the kind that needs the second one.
unsafe extern "system" fn submit(this: u64, buffer: *const Description, packets: u64) -> i32 {
    if buffer.is_null() || packets != 0 {
        return E_INVALIDARG;
    }
    let buffer = unsafe { buffer.read() };
    match unsafe { with_source(this, |source| source.submit(&buffer)) } {
        Some(Ok(())) => S_OK,
        Some(Err(error)) => error,
        None => INVALID_CALL,
    }
}

unsafe extern "system" fn flush(this: u64) -> i32 {
    unsafe { with_source(this, Source::flush) };
    S_OK
}

unsafe extern "system" fn end_stream(this: u64) -> i32 {
    unsafe { with_source(this, Source::end_stream) };
    S_OK
}

unsafe extern "system" fn end_loop(this: u64, group: u32) -> i32 {
    unsafe { change_source(this, group, Source::end_loop) };
    S_OK
}

/// `XAUDIO2_VOICE_STATE`.
#[repr(C, packed)]
struct State {
    context: u64,
    queued: u32,
    played: u64,
}

const _: () = assert!(size_of::<State>() == 20);

unsafe extern "system" fn state(this: u64, target: *mut State, flags: u32) {
    const WITHOUT_PLAYED: u32 = 0x100;
    if target.is_null() {
        return;
    }
    let is_old = unsafe { object(this) }.is_old;
    let state = unsafe {
        with_source(this, |source| State {
            context: source.context(),
            queued: source.queued() as u32,
            // In version 2.7 there are no flags, and whatever there was comes in their place.
            played: match !is_old && flags & WITHOUT_PLAYED != 0 {
                true => 0,
                false => source.played,
            },
        })
    };
    if let Some(state) = state {
        unsafe { target.write(state) };
    }
}

unsafe extern "system" fn set_ratio(this: u64, ratio: f32, group: u32) -> i32 {
    if ratio.is_nan() {
        return E_INVALIDARG;
    }
    if unsafe { with(this, |voice| voice.flags & (NO_PITCH | NO_CONVERSION) != 0) } != Some(false) {
        return INVALID_CALL;
    }
    unsafe {
        change_source(this, group, move |source| {
            source.ratio = ratio.clamp(SLOWEST, source.most_ratio);
        });
    }
    S_OK
}

unsafe extern "system" fn get_ratio(this: u64, target: *mut f32) {
    if !target.is_null() {
        unsafe { *target = with_source(this, |source| source.ratio).unwrap_or(1.0) };
    }
}

unsafe extern "system" fn set_rate(this: u64, rate: u32) -> i32 {
    if !(1000..=200_000).contains(&rate) {
        return E_INVALIDARG;
    }
    unsafe {
        answer(with_source(this, |source| {
            let is_empty = source.queued() == 0;
            if is_empty {
                source.rate = rate;
            }
            is_empty
        }))
    }
}

// --- That of the last one ---

unsafe extern "system" fn speakers(this: u64, target: *mut u32) -> i32 {
    if target.is_null() {
        return E_INVALIDARG;
    }
    let channels = unsafe { with(this, |voice| voice.channels) }.unwrap_or(2);
    unsafe { *target = matrix::speakers(channels) };
    S_OK
}
