//! What our effects have in common: the two interfaces that XAudio2 expects of them.

use crate::effect::{
    CHANNELS_MUST_MATCH, IN_PLACE, Locked, PARAMETERS, Piece, Properties, XAPO, bytes, format,
};
use crate::object::{Table, UNKNOWN, guid};
use crate::{CoTaskMemAlloc, E_INVALIDARG, E_NOINTERFACE, E_OUTOFMEMORY, E_POINTER, S_OK, matrix};
use alloc::boxed::Box;
use alloc::vec::Vec;
use comun::user::Lock;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

const FORMAT_UNSUPPORTED: i32 = 0x8897_0001_u32 as i32;

/// What each effect does. The samples come with the channels interleaved.
pub trait Work: Send {
    /// Only if there are as many channels as before.
    const KEEPS_CHANNELS: bool = true;
    fn is_valid(_from: usize, _to: usize) -> bool {
        true
    }
    /// Something changes in how the sound comes. It is forgotten what there was.
    fn prepare(&mut self, rate: u32, from: usize, to: usize);
    fn work(&mut self, input: &[f32], output: &mut [f32]);
    /// Returns false if they are not its parameters.
    fn set(&mut self, values: &[u8]) -> bool;
    unsafe fn get(&self, target: *mut u8, size: usize);
}

struct State<T> {
    work: T,
    channels: [usize; 2],
    rate: u32,
    input: Vec<f32>,
}

/// With the two tables in front, which are its two interfaces.
#[repr(C)]
struct Effect<T> {
    tables: [*const (); 2],
    references: AtomicU32,
    class: u128,
    state: Lock<State<T>>,
}

struct Tables<T>(core::marker::PhantomData<T>);

impl<T: Work + 'static> Tables<T> {
    const MAIN: &Table<13> = &Table([
        ask::<T, 0> as *const (),
        add_reference::<T, 0> as *const (),
        release::<T, 0> as *const (),
        properties::<T> as *const (),
        is_input_supported::<T> as *const (),
        is_output_supported::<T> as *const (),
        initialize::<T> as *const (),
        reset::<T> as *const (),
        lock::<T> as *const (),
        unlock as *const (),
        process::<T> as *const (),
        same_frames as *const (),
        same_frames as *const (),
    ]);
    const PARAMETERS: &Table<5> = &Table([
        ask::<T, 1> as *const (),
        add_reference::<T, 1> as *const (),
        release::<T, 1> as *const (),
        set::<T> as *const (),
        get::<T> as *const (),
    ]);
}

pub fn create<T: Work + 'static>(class: u128, work: T) -> u64 {
    let effect = Effect {
        tables: [
            (&raw const *Tables::<T>::MAIN).cast(),
            (&raw const *Tables::<T>::PARAMETERS).cast(),
        ],
        references: AtomicU32::new(1),
        class,
        state: Lock::new(State {
            work,
            channels: [0; 2],
            rate: 0,
            input: Vec::new(),
        }),
    };
    Box::into_raw(Box::new(effect)) as u64
}

/// The effect, from its interface number `which`.
unsafe fn effect<'a, T>(this: u64, which: u64) -> &'a Effect<T> {
    unsafe { &*((this - which * 8) as *const Effect<T>) }
}

unsafe extern "system" fn ask<T, const WHICH: u64>(
    this: u64,
    id: *const u8,
    target: *mut u64,
) -> i32 {
    if target.is_null() || id.is_null() {
        return E_POINTER;
    }
    unsafe {
        let start = this - WHICH * 8;
        *target = match guid(id) {
            UNKNOWN | XAPO => start,
            PARAMETERS => start + 8,
            _ => {
                *target = 0;
                return E_NOINTERFACE;
            }
        };
        add_reference::<T, WHICH>(this);
    }
    S_OK
}

unsafe extern "system" fn add_reference<T, const WHICH: u64>(this: u64) -> u32 {
    unsafe { effect::<T>(this, WHICH) }
        .references
        .fetch_add(1, Relaxed)
        + 1
}

unsafe extern "system" fn release<T, const WHICH: u64>(this: u64) -> u32 {
    unsafe {
        let left = effect::<T>(this, WHICH).references.fetch_sub(1, Relaxed) - 1;
        if left == 0 {
            drop(Box::from_raw((this - WHICH * 8) as *mut Effect<T>));
        }
        left
    }
}

unsafe extern "system" fn properties<T: Work>(this: u64, target: *mut u64) -> i32 {
    const NAME: &str = "windrost";
    /// The rate and the size of the samples are the same on both sides, and it takes one of each.
    const ALWAYS: u32 = 2 | 4 | 8;
    if target.is_null() {
        return E_POINTER;
    }
    let mut properties = Properties {
        class: bytes(unsafe { effect::<T>(this, 0) }.class),
        name: [0; 256],
        copyright: [0; 256],
        version: [1, 0],
        flags: ALWAYS
            | match T::KEEPS_CHANNELS {
                true => CHANNELS_MUST_MATCH | IN_PLACE,
                false => 0,
            },
        buffers: [1; 4],
    };
    let mut name = [0; 256];
    name.iter_mut()
        .zip(NAME.encode_utf16())
        .for_each(|(to, unit)| *to = unit);
    properties.name = name;
    unsafe {
        let block = CoTaskMemAlloc(size_of::<Properties>()).cast::<Properties>();
        *target = block as u64;
        if block.is_null() {
            return E_OUTOFMEMORY;
        }
        block.write_unaligned(properties);
    }
    S_OK
}

/// The rate and the channels, if they are floating-point samples.
unsafe fn read(wanted: *const u8) -> Option<(u32, usize)> {
    let samples = unsafe { crate::convert::Format::read(wanted) }?;
    let channels = samples.channels as usize;
    (samples.frame == channels * 4 && unsafe { is_float(wanted) })
        .then_some((samples.rate, channels))
}

unsafe fn is_float(wanted: *const u8) -> bool {
    const FLOATS: u16 = 3;
    const EXTENSIBLE: u16 = 0xFFFE;
    unsafe {
        let kind = |at: usize| wanted.add(at).cast::<u16>().read_unaligned();
        kind(0) == FLOATS || kind(0) == EXTENSIBLE && kind(24) == FLOATS
    }
}

/// If it does not work, it proposes the closest one: floating point.
unsafe fn check(is_valid: bool, asked: *const u8, closest: *mut u64) -> i32 {
    if is_valid {
        return S_OK;
    }
    if !closest.is_null() {
        unsafe {
            let short = |at: usize| asked.add(at).cast::<u16>().read_unaligned();
            let rate = asked.add(4).cast::<u32>().read_unaligned();
            let new = format(rate, short(2) as usize);
            let block = CoTaskMemAlloc(new.len()).cast::<u8>();
            if !block.is_null() {
                block.copy_from_nonoverlapping(new.as_ptr(), new.len());
            }
            *closest = block as u64;
        }
    }
    FORMAT_UNSUPPORTED
}

fn goes_together<T: Work>(from: Option<(u32, usize)>, to: Option<(u32, usize)>) -> bool {
    let (Some((rate, from)), Some((same, to))) = (from, to) else {
        return false;
    };
    rate == same && (!T::KEEPS_CHANNELS || from == to) && T::is_valid(from, to)
}

unsafe extern "system" fn is_input_supported<T: Work>(
    _this: u64,
    output: *const u8,
    asked: *const u8,
    closest: *mut u64,
) -> i32 {
    if output.is_null() || asked.is_null() {
        return E_POINTER;
    }
    unsafe {
        check(
            goes_together::<T>(read(asked), read(output)),
            asked,
            closest,
        )
    }
}

unsafe extern "system" fn is_output_supported<T: Work>(
    _this: u64,
    input: *const u8,
    asked: *const u8,
    closest: *mut u64,
) -> i32 {
    if input.is_null() || asked.is_null() {
        return E_POINTER;
    }
    unsafe { check(goes_together::<T>(read(input), read(asked)), asked, closest) }
}

unsafe extern "system" fn initialize<T: Work>(this: u64, values: *const u8, size: u32) -> i32 {
    if !values.is_null() && size > 0 {
        unsafe { set_values::<T>(effect(this, 0), values, size) };
    }
    S_OK
}

unsafe extern "system" fn reset<T: Work>(this: u64) {
    let mut state = unsafe { effect::<T>(this, 0) }.state.lock();
    let (rate, [from, to]) = (state.rate, state.channels);
    if from > 0 {
        state.work.prepare(rate, from, to);
    }
}

unsafe extern "system" fn lock<T: Work>(
    this: u64,
    inputs: u32,
    input: *const Locked,
    outputs: u32,
    output: *const Locked,
) -> i32 {
    if inputs != 1 || outputs != 1 || input.is_null() || output.is_null() {
        return E_INVALIDARG;
    }
    unsafe {
        let (from, to) = (read((*input).format), read((*output).format));
        if !goes_together::<T>(from, to) {
            return FORMAT_UNSUPPORTED;
        }
        let (Some((rate, from)), Some((_, to))) = (from, to) else {
            return FORMAT_UNSUPPORTED;
        };
        let mut state = effect::<T>(this, 0).state.lock();
        state.rate = rate;
        state.channels = [from, to];
        state.work.prepare(rate, from, to);
    }
    S_OK
}

extern "system" fn unlock(_this: u64) {}

unsafe extern "system" fn process<T: Work>(
    this: u64,
    _inputs: u32,
    input: *const Piece,
    _outputs: u32,
    output: *mut Piece,
    is_enabled: i32,
) {
    const VALID: u32 = 1;
    unsafe {
        let mut state = effect::<T>(this, 0).state.lock();
        let state = &mut *state;
        let [from, to] = state.channels;
        let (input, output) = (input.read(), &mut *output);
        let frames = input.frames as usize;
        // They may be the same samples.
        state.input.clear();
        if input.flags == VALID {
            let samples = core::slice::from_raw_parts(input.samples, frames * from);
            state.input.extend_from_slice(samples);
        }
        state.input.resize(frames * from, 0.0);
        let target = core::slice::from_raw_parts_mut(output.samples, frames * to);
        output.frames = input.frames;
        output.flags = VALID;
        if is_enabled != 0 {
            state.work.work(&state.input, target);
        } else if from == to {
            target.copy_from_slice(&state.input);
        } else {
            let matrix = matrix::usual(from, to);
            let frames = state
                .input
                .chunks_exact(from)
                .zip(target.chunks_exact_mut(to));
            for (input, output) in frames {
                for (sample, row) in output.iter_mut().zip(matrix.chunks_exact(from)) {
                    *sample = row.iter().zip(input).map(|(loud, one)| loud * one).sum();
                }
            }
        }
    }
}

extern "system" fn same_frames(_this: u64, frames: u32) -> u32 {
    frames
}

unsafe fn set_values<T: Work>(effect: &Effect<T>, values: *const u8, size: u32) {
    let values = unsafe { core::slice::from_raw_parts(values, size as usize) };
    effect.state.lock().work.set(values);
}

unsafe extern "system" fn set<T: Work>(this: u64, values: *const u8, size: u32) {
    if !values.is_null() {
        unsafe { set_values::<T>(effect(this, 1), values, size) };
    }
}

unsafe extern "system" fn get<T: Work>(this: u64, target: *mut u8, size: u32) {
    if !target.is_null() {
        let state = unsafe { effect::<T>(this, 1) }.state.lock();
        unsafe { state.work.get(target, size as usize) };
    }
}

/// Copies parameters without pointers, as many bytes as fit.
pub unsafe fn give<P: Copy>(parameters: &P, target: *mut u8, size: usize) {
    let source = (&raw const *parameters).cast::<u8>();
    unsafe { target.copy_from_nonoverlapping(source, size.min(size_of::<P>())) };
}

/// Reads parameters that have exactly that size.
pub fn take<P: Copy>(values: &[u8]) -> Option<P> {
    // SAFETY: there are enough bytes, and they are only numbers.
    (values.len() == size_of::<P>())
        .then(|| unsafe { values.as_ptr().cast::<P>().read_unaligned() })
}
