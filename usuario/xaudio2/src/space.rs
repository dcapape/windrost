//! X3DAudio: from where the sound is and who hears it, how loud each speaker is, the filters and
//! the pitch. It only calculates: the program gives the results to its voices.

use crate::matrix;
use core::f32::consts::{PI, TAU};

type Vector = [f32; 3];

/// `X3DAUDIO_CONE`: the inner angle and the outer one, and for each one the volume, the filter and
/// the reverb.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Cone {
    angles: [f32; 2],
    volume: [f32; 2],
    filter: [f32; 2],
    reverb: [f32; 2],
}

/// `X3DAUDIO_DISTANCE_CURVE`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Curve {
    points: *const [f32; 2],
    count: u32,
}

/// `X3DAUDIO_LISTENER`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Listener {
    front: Vector,
    top: Vector,
    position: Vector,
    velocity: Vector,
    cone: *const Cone,
}

/// `X3DAUDIO_EMITTER`.
#[repr(C, packed)]
#[derive(Clone, Copy)]
pub struct Emitter {
    cone: *const Cone,
    front: Vector,
    top: Vector,
    position: Vector,
    velocity: Vector,
    /// From there inwards, it is heard more and more on all sides.
    inner_radius: f32,
    inner_angle: f32,
    channels: u32,
    channel_radius: f32,
    azimuths: *const f32,
    volume: *const Curve,
    low: *const Curve,
    direct_filter: *const Curve,
    reverb_filter: *const Curve,
    reverb: *const Curve,
    distance_scale: f32,
    doppler_scale: f32,
}

/// `X3DAUDIO_DSP_SETTINGS`.
#[repr(C, packed)]
pub struct Settings {
    matrix: *mut f32,
    delays: *mut f32,
    from: u32,
    to: u32,
    direct_filter: f32,
    reverb_filter: f32,
    reverb: f32,
    doppler: f32,
    angle: f32,
    distance: f32,
    emitter_speed: f32,
    listener_speed: f32,
}

const _: () = assert!(
    size_of::<Listener>() == 56 && size_of::<Emitter>() == 128 && size_of::<Settings>() == 56
);

/// What goes in the 20 bytes of `X3DAUDIO_HANDLE`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Handle {
    speakers: u32,
    speed: f32,
    rest: [u32; 3],
}

const _: () = assert!(size_of::<Handle>() == 20);

fn dot(a: Vector, b: Vector) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn minus(a: Vector, b: Vector) -> Vector {
    [0, 1, 2].map(|axis| a[axis] - b[axis])
}

fn times(a: Vector, by: f32) -> Vector {
    a.map(|axis| axis * by)
}

/// With the axes of the left hand, that of the right if `a` is upwards and `b` forwards.
fn cross(a: Vector, b: Vector) -> Vector {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn length(a: Vector) -> f32 {
    libm::sqrtf(dot(a, a))
}

unsafe fn curve(curve: *const Curve, usual: impl Fn(f32) -> f32, distance: f32) -> f32 {
    if curve.is_null() {
        return usual(distance);
    }
    // SAFETY: the caller guarantees that there are as many points as it says.
    unsafe {
        let Curve { points, count } = *curve;
        let point = |at: u32| points.add(at as usize).read_unaligned();
        if points.is_null() || count == 0 {
            return usual(distance);
        }
        let mut last = point(0);
        for at in 1..count {
            let next = point(at);
            if distance < next[0] {
                let part = (distance - last[0]) / (next[0] - last[0]).max(f32::MIN_POSITIVE);
                return last[1] + (next[1] - last[1]) * part.max(0.0);
            }
            last = next;
        }
        last[1]
    }
}

/// From a value at distance 0 to another at distance 1, and the same from there on.
fn line(from: f32, to: f32) -> impl Fn(f32) -> f32 {
    move |distance| from + (to - from) * distance.clamp(0.0, 1.0)
}

/// What a cone leaves of the volume, the filter and the reverb, when it is seen from that side.
unsafe fn through(cone: *const Cone, front: Vector, towards: Vector) -> [f32; 3] {
    if cone.is_null() {
        return [1.0; 3];
    }
    let cone = unsafe { cone.read() };
    let [inner, outer] = cone.angles.map(|angle| angle / 2.0);
    let angle = angle(front, towards);
    let part = match angle {
        _ if angle <= inner => 0.0,
        _ if angle >= outer => 1.0,
        _ => (angle - inner) / (outer - inner),
    };
    [cone.volume, cone.filter, cone.reverb].map(|[inner, outer]| inner + (outer - inner) * part)
}

fn angle(a: Vector, b: Vector) -> f32 {
    let size = length(a) * length(b);
    match size {
        0.0 => 0.0,
        size => libm::acosf((dot(a, b) / size).clamp(-1.0, 1.0)),
    }
}

/// Where each speaker is, clockwise from the front.
fn azimuth(speaker: u32, is_pair: bool) -> f32 {
    let degrees = match speaker {
        // With only two, they are at the sides.
        0x1 if is_pair => 270.0,
        0x2 if is_pair => 90.0,
        0x1 => 315.0,
        0x2 => 45.0,
        0x10 => 225.0,
        0x20 => 135.0,
        0x40 => 337.5,
        0x80 => 22.5,
        0x100 => 180.0,
        0x200 => 270.0,
        0x400 => 90.0,
        _ => 0.0,
    };
    degrees * PI / 180.0
}

/// The speakers of a mask, in the order of the channels.
fn each(speakers: u32) -> impl Iterator<Item = u32> {
    (0..32)
        .map(|bit| 1 << bit)
        .filter(move |bit| speakers & bit != 0)
}

/// Spreads a direction between the two nearest speakers, which together are always just as strong.
fn pan(speakers: u32, without_centre: bool, wanted: f32, target: &mut [f32]) {
    const CENTRE: u32 = 4;
    let is_pair = speakers & !matrix::LOW == 3;
    let used = |speaker: &u32| {
        *speaker != matrix::LOW && !(without_centre && *speaker == CENTRE && speakers != CENTRE)
    };
    // The nearest one on each side.
    let (mut before, mut after) = ((TAU, 0), (TAU, 0));
    for (index, speaker) in each(speakers).enumerate() {
        if !used(&speaker) || index >= target.len() {
            continue;
        }
        let ahead = libm::fmodf(azimuth(speaker, is_pair) - wanted + 2.0 * TAU, TAU);
        let behind = libm::fmodf(TAU - ahead, TAU);
        if ahead <= after.0 {
            after = (ahead, index);
        }
        if behind <= before.0 {
            before = (behind, index);
        }
    }
    let whole = before.0 + after.0;
    if before.1 == after.1 || whole == 0.0 {
        target[before.1] += 1.0;
        return;
    }
    let part = before.0 / whole * PI / 2.0;
    target[before.1] += libm::cosf(part);
    target[after.1] += libm::sinf(part);
}

pub unsafe extern "system" fn initialize(speakers: u32, speed: f32, handle: *mut Handle) -> i32 {
    if handle.is_null() || speakers == 0 || speed < f32::MIN_POSITIVE {
        return crate::E_INVALIDARG;
    }
    let new = Handle {
        speakers,
        speed,
        rest: [0; 3],
    };
    unsafe { handle.write_unaligned(new) };
    crate::S_OK
}

/// What there is to calculate: `X3DAUDIO_CALCULATE_…`.
const MATRIX: u32 = 1;
const DELAY: u32 = 2;
const DIRECT_FILTER: u32 = 4;
const REVERB_FILTER: u32 = 8;
const REVERB: u32 = 0x10;
const DOPPLER: u32 = 0x20;
const ANGLE: u32 = 0x40;
const ZERO_CENTRE: u32 = 0x1_0000;
const TO_LOW: u32 = 0x2_0000;

pub unsafe extern "system" fn calculate(
    handle: *const Handle,
    listener: *const Listener,
    emitter: *const Emitter,
    flags: u32,
    settings: *mut Settings,
) {
    if handle.is_null() || listener.is_null() || emitter.is_null() || settings.is_null() {
        return;
    }
    // SAFETY: the caller guarantees them, and they may not be aligned.
    unsafe {
        let handle = handle.read_unaligned();
        let (listener, emitter, settings) = (listener.read(), emitter.read(), &mut *settings);
        let to_emitter = minus(emitter.position, listener.position);
        let distance = length(to_emitter);
        settings.distance = distance;
        let scaled = distance / emitter.distance_scale.max(f32::MIN_POSITIVE);
        let own = through(emitter.cone, emitter.front, times(to_emitter, -1.0));
        let heard = through(listener.cone, listener.front, to_emitter);
        let cone = [0, 1, 2].map(|at| match distance {
            0.0 => 1.0,
            _ => own[at] * heard[at],
        });

        if flags & MATRIX != 0 && !settings.matrix.is_null() {
            let inverse = |distance: f32| 1.0 / distance.max(1.0);
            let volume = curve(emitter.volume, inverse, scaled) * cone[0];
            let low = curve(emitter.low, inverse, scaled) * cone[0];
            let (from, to) = (settings.from as usize, settings.to as usize);
            let matrix = core::slice::from_raw_parts_mut(settings.matrix, from * to);
            fill(&handle, &listener, &emitter, flags, matrix, [volume, low]);
        }
        if flags & DELAY != 0 && !settings.delays.is_null() && settings.to == 2 {
            /// The width of a head, in metres.
            const HEAD: f32 = 0.2;
            let right = cross(listener.top, listener.front);
            let side = match distance * length(right) {
                0.0 => 0.0,
                size => dot(to_emitter, right) / size,
            };
            let delay = HEAD / handle.speed * 1000.0 * side;
            settings.delays.write_unaligned(delay.max(0.0));
            settings.delays.add(1).write_unaligned((-delay).max(0.0));
        }
        if flags & DIRECT_FILTER != 0 {
            let value = curve(emitter.direct_filter, line(1.0, 0.75), scaled);
            settings.direct_filter = value * cone[1];
        }
        if flags & REVERB_FILTER != 0 {
            let value = curve(emitter.reverb_filter, line(0.75, 0.75), scaled);
            settings.reverb_filter = value * cone[1];
        }
        if flags & REVERB != 0 {
            settings.reverb = curve(emitter.reverb, line(1.0, 0.0), scaled) * cone[2];
        }
        if flags & DOPPLER != 0 {
            // Towards the listener it is positive in the emitter, and away from it in the listener.
            let speed = |velocity: Vector| match distance {
                0.0 => 0.0,
                _ => -dot(velocity, to_emitter) / distance,
            };
            settings.emitter_speed = speed(emitter.velocity);
            settings.listener_speed = speed(listener.velocity);
            let scale = |speed: f32| {
                let most = handle.speed * 0.999;
                (speed * emitter.doppler_scale).clamp(-most, most)
            };
            let (own, other) = (
                scale(settings.emitter_speed),
                scale(settings.listener_speed),
            );
            settings.doppler = match emitter.doppler_scale {
                0.0 => 1.0,
                _ => (handle.speed - other) / (handle.speed - own),
            };
        }
        if flags & ANGLE != 0 {
            settings.angle = angle(emitter.front, times(to_emitter, -1.0));
        }
    }
}

/// How loud each channel of the emitter is in each speaker.
unsafe fn fill(
    handle: &Handle,
    listener: &Listener,
    emitter: &Emitter,
    flags: u32,
    matrix: &mut [f32],
    [volume, low]: [f32; 2],
) {
    matrix.fill(0.0);
    let from = emitter.channels.max(1) as usize;
    let to = matrix.len() / from;
    let speakers = handle.speakers;
    let count = (speakers & !matrix::LOW).count_ones().max(1) as f32;
    let low_place = each(speakers).position(|speaker| speaker == matrix::LOW);
    let right = cross(listener.top, listener.front);
    let mut column = alloc::vec![0.0; to];
    for channel in 0..from {
        let mut position = emitter.position;
        if from > 1 && !emitter.azimuths.is_null() {
            let turn = unsafe { emitter.azimuths.add(channel).read_unaligned() };
            if turn >= TAU {
                // That one is only for the low notes.
                if let Some(place) = low_place.filter(|&place| place < to) {
                    matrix[place * from + channel] = low;
                }
                continue;
            }
            let side = cross(emitter.top, emitter.front);
            let (sin, cos) = (libm::sinf(turn), libm::cosf(turn));
            position = [0, 1, 2].map(|axis| {
                let towards = { emitter.front }[axis] * cos + side[axis] * sin;
                position[axis] + towards * emitter.channel_radius
            });
        }
        let direction = minus(position, listener.position);
        let (x, z) = (dot(direction, right), dot(direction, listener.front));
        let flat = libm::sqrtf(x * x + z * z);
        column.fill(0.0);
        // Above, below or very near, there is no side it comes from.
        let distance = length(direction);
        let near = match { emitter.inner_radius } {
            radius if radius > 0.0 => (distance / radius).min(1.0),
            _ => 1.0,
        };
        let aside = match distance {
            0.0 => 0.0,
            _ => flat / distance * near,
        };
        if aside > 0.0 {
            let wanted = libm::fmodf(libm::atan2f(x, z) + TAU, TAU);
            pan(speakers, flags & ZERO_CENTRE != 0, wanted, &mut column);
        }
        let around = (1.0 - aside * aside).max(0.0) / count;
        for (index, speaker) in each(speakers).enumerate().take(to) {
            let loud = match speaker {
                matrix::LOW if flags & TO_LOW != 0 => low / from as f32,
                matrix::LOW => 0.0,
                _ => {
                    let direct = column[index] * aside;
                    libm::sqrtf(direct * direct + around) * volume
                }
            };
            matrix[index * from + channel] = loud;
        }
    }
}
