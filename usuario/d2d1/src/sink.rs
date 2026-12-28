//! Where figures come in and go out: the one that fills in a path (`ID2D1GeometrySink`) and how a
//! figure is told to the program's one.

use crate::error::WRONG_STATE;
use crate::object::{Object, Table, method, query};
use crate::shape::{Figure, Segment, Shape, quadratic};
use crate::types::{Arc, Point, SIMPLE_SINK, SINK};
use crate::{E_INVALIDARG, S_OK};
use alloc::sync;
use alloc::vec::Vec;
use comun::user::Lock;

#[derive(Default)]
pub struct State {
    pub shape: Shape,
    /// The ones the program has stated: an arc is just one.
    pub segments: u32,
    flags: u32,
    in_figure: bool,
    failed: i32,
    pub is_closed: bool,
}

pub type Shared = sync::Arc<Lock<State>>;

type Sink = Object<Shared>;

static TABLE: Table<15> = Table([
    query_sink as *const (),
    Sink::add_reference as *const (),
    Sink::release as *const (),
    set_fill_mode as *const (),
    set_flags as *const (),
    begin as *const (),
    lines as *const (),
    curves as *const (),
    end as *const (),
    close as *const (),
    line as *const (),
    curve as *const (),
    quadratic_curve as *const (),
    quadratic_curves as *const (),
    arc as *const (),
]);

pub fn create(state: &Shared) -> u64 {
    Sink::create(&TABLE, state.clone())
}

unsafe extern "system" fn query_sink(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[SIMPLE_SINK, SINK]) }
}

/// Does something with what has been gathered, if it is still open.
unsafe fn change(this: u64, make: impl FnOnce(&mut State)) {
    // SAFETY: the caller guarantees it.
    let mut state = unsafe { Sink::at(this) }.data.lock();
    if state.is_closed {
        state.failed = WRONG_STATE;
    } else {
        make(&mut state);
    }
}

/// The same, with the figure being built.
unsafe fn add(this: u64, count: u32, make: impl FnOnce(&mut Figure, u32)) {
    let make = |state: &mut State| {
        let flags = state.flags;
        match state.shape.figures.last_mut() {
            Some(figure) if state.in_figure => {
                make(figure, flags);
                state.segments += count;
            }
            _ => state.failed = WRONG_STATE,
        }
    };
    unsafe { change(this, make) };
}

unsafe extern "system" fn set_fill_mode(this: u64, mode: u32) {
    let make = |state: &mut State| {
        // It goes before the first figure.
        if state.shape.figures.is_empty() {
            state.shape.winding = mode == 1;
        } else {
            state.failed = WRONG_STATE;
        }
    };
    unsafe { change(this, make) };
}

unsafe extern "system" fn set_flags(this: u64, flags: u32) {
    unsafe { change(this, |state| state.flags = flags) };
}

unsafe extern "system" fn begin(this: u64, start: Point, is_hollow: u32) {
    let make = |state: &mut State| {
        if state.in_figure {
            state.failed = WRONG_STATE;
            return;
        }
        let mut figure = Figure::new(start);
        (figure.closed, figure.filled) = (false, is_hollow == 0);
        state.shape.figures.push(figure);
        state.in_figure = true;
    };
    unsafe { change(this, make) };
}

unsafe extern "system" fn lines(this: u64, points: *const Point, count: u32) {
    unsafe {
        add(this, count, |figure, flags| {
            for at in 0..count as usize {
                figure
                    .segments
                    .push((Segment::Line(*points.add(at)), flags));
            }
        });
    }
}

unsafe extern "system" fn curves(this: u64, curves: *const [Point; 3], count: u32) {
    unsafe {
        add(this, count, |figure, flags| {
            for at in 0..count as usize {
                figure
                    .segments
                    .push((Segment::Curve(*curves.add(at)), flags));
            }
        });
    }
}

unsafe extern "system" fn end(this: u64, is_closed: u32) {
    let make = |state: &mut State| match state.shape.figures.last_mut() {
        Some(figure) if state.in_figure => {
            figure.closed = is_closed != 0;
            state.in_figure = false;
            // The straight line that closes it also counts.
            state.segments += (is_closed != 0) as u32;
        }
        _ => state.failed = WRONG_STATE,
    };
    unsafe { change(this, make) };
}

unsafe extern "system" fn close(this: u64) -> i32 {
    let mut state = unsafe { Sink::at(this) }.data.lock();
    if state.is_closed || state.in_figure {
        return WRONG_STATE;
    }
    state.is_closed = true;
    state.failed
}

unsafe extern "system" fn line(this: u64, to: Point) {
    unsafe { lines(this, &to, 1) };
}

unsafe extern "system" fn curve(this: u64, curve: *const [Point; 3]) {
    unsafe { curves(this, curve, 1) };
}

unsafe extern "system" fn quadratic_curve(this: u64, curve: *const [Point; 2]) {
    unsafe { quadratic_curves(this, curve, 1) };
}

unsafe extern "system" fn quadratic_curves(this: u64, curves: *const [Point; 2], count: u32) {
    unsafe {
        add(this, count, |figure, flags| {
            for at in 0..count as usize {
                let [middle, to] = *curves.add(at);
                let curve = quadratic(figure.end(), middle, to);
                figure.segments.push((Segment::Curve(curve), flags));
            }
        });
    }
}

unsafe extern "system" fn arc(this: u64, arc: *const Arc) {
    unsafe { add(this, 1, |figure, flags| figure.arc(&*arc, flags)) };
}

// --- Towards the program ---

/// Tells it a figure. Closing it is up to whoever gave it.
pub unsafe fn send(shape: &Shape, sink: u64) -> i32 {
    type Number = unsafe extern "system" fn(u64, u32);
    type Begin = unsafe extern "system" fn(u64, Point, u32);
    type Lines = unsafe extern "system" fn(u64, *const Point, u32);
    type Curves = unsafe extern "system" fn(u64, *const [Point; 3], u32);
    if sink == 0 {
        return E_INVALIDARG;
    }
    unsafe {
        method::<Number>(sink, 3)(sink, shape.winding as u32);
        let mut flags = 0;
        for figure in &shape.figures {
            method::<Begin>(sink, 5)(sink, figure.start, !figure.filled as u32);
            // Consecutive ones of the same type go together.
            let is_line = |segment: &Segment| matches!(segment, Segment::Line(_));
            let same = |a: &(Segment, u32), b: &(Segment, u32)| {
                is_line(&a.0) == is_line(&b.0) && a.1 == b.1
            };
            for group in figure.segments.chunk_by(same) {
                if group[0].1 != flags {
                    flags = group[0].1;
                    method::<Number>(sink, 4)(sink, flags);
                }
                let (mut points, mut curves) = (Vec::new(), Vec::new());
                for (segment, _) in group {
                    match segment {
                        Segment::Line(to) => points.push(*to),
                        Segment::Curve(ends) => curves.push(*ends),
                    }
                }
                if !points.is_empty() {
                    method::<Lines>(sink, 6)(sink, points.as_ptr(), points.len() as u32);
                }
                if !curves.is_empty() {
                    method::<Curves>(sink, 7)(sink, curves.as_ptr(), curves.len() as u32);
                }
            }
            method::<Number>(sink, 8)(sink, figure.closed as u32);
        }
    }
    S_OK
}
