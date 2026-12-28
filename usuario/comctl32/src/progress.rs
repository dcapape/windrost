//! Progress bar.

use crate::base::{Control, dispatch, redraw, shared, state, style_of};
use crate::draw::{DEFAULT_COLOR, NO_COLOR, fill, frame, paint};
use crate::native::*;

const VERTICAL: u32 = 4;
const MARQUEE: u32 = 8;

/// How often the one that does not say how much is left moves.
const TICK_MS: u32 = 30;

const TRACK: u32 = 0xE6_E6E6;
const BORDER: u32 = 0xBC_BCBC;
/// Green normally, red if there is an error and yellow when paused.
const COLORS: [u32; 3] = [0x25_B006, 0x26_26DA, 0x26_CBDA];

struct Progress {
    minimum: i32,
    maximum: i32,
    position: i32,
    step: i32,
    condition: u32,
    color: u32,
    back: u32,
    /// How far along the self-moving one is, out of a thousand.
    phase: Option<i32>,
    font: u64,
}

impl Progress {
    fn clamped(&self, position: i32) -> i32 {
        position.clamp(self.minimum, self.maximum.max(self.minimum))
    }
}

pub unsafe extern "system" fn procedure(window: u64, message: u32, w: u64, l: u64) -> u64 {
    unsafe { dispatch::<Progress>(window, message, w, l) }
}

mod pbm {
    pub const SET_RANGE: u32 = 0x401;
    pub const SET_POSITION: u32 = 0x402;
    pub const ADD: u32 = 0x403;
    pub const SET_STEP: u32 = 0x404;
    pub const STEP: u32 = 0x405;
    pub const SET_RANGE_32: u32 = 0x406;
    pub const GET_RANGE: u32 = 0x407;
    pub const GET_POSITION: u32 = 0x408;
    pub const SET_COLOR: u32 = 0x409;
    pub const SET_MARQUEE: u32 = 0x40A;
    pub const GET_STEP: u32 = 0x40D;
    pub const GET_BACK: u32 = 0x40E;
    pub const GET_COLOR: u32 = 0x40F;
    pub const SET_STATE: u32 = 0x410;
    pub const GET_STATE: u32 = 0x411;
}

impl Control for Progress {
    fn new(_: u64, _: &Creation) -> Self {
        Self {
            minimum: 0,
            maximum: 100,
            position: 0,
            step: 10,
            condition: 1,
            color: DEFAULT_COLOR,
            back: DEFAULT_COLOR,
            phase: None,
            font: 0,
        }
    }

    fn message(window: u64, message: u32, w: u64, l: u64) -> u64 {
        let Some(bar) = state::<Self>(window) else {
            return 0;
        };
        let old = bar.position;
        let result = match message {
            pbm::SET_RANGE | pbm::SET_RANGE_32 => {
                let old = pack(bar.minimum, bar.maximum);
                (bar.minimum, bar.maximum) = match message {
                    pbm::SET_RANGE => (l as u16 as i32, (l >> 16) as u16 as i32),
                    _ => (w as i32, l as i32),
                };
                bar.position = bar.clamped(bar.position);
                redraw(window);
                return old;
            }
            pbm::SET_POSITION => {
                bar.position = bar.clamped(w as i32);
                old as u64
            }
            pbm::ADD => {
                bar.position = bar.clamped(old.saturating_add(w as i32));
                old as u64
            }
            pbm::STEP => {
                let next = old.saturating_add(bar.step);
                // On going past the end, it starts again.
                bar.position = if next > bar.maximum {
                    bar.clamped(bar.minimum + next - bar.maximum)
                } else if next < bar.minimum {
                    bar.clamped(bar.maximum - (bar.minimum - next))
                } else {
                    next
                };
                old as u64
            }
            pbm::GET_POSITION => return old as u64,
            pbm::SET_STEP => return core::mem::replace(&mut bar.step, w as i32) as u64,
            pbm::GET_STEP => return bar.step as u64,
            pbm::GET_RANGE => {
                // SAFETY: it is a `PBRANGE`, or nothing.
                if let Some(range) = unsafe { (l as *mut [i32; 2]).as_mut() } {
                    *range = [bar.minimum, bar.maximum];
                }
                return if w != 0 { bar.minimum } else { bar.maximum } as u64;
            }
            pbm::SET_COLOR => {
                redraw(window);
                return core::mem::replace(&mut bar.color, l as u32) as u64;
            }
            wm::SET_BACK_COLOR => {
                redraw(window);
                return core::mem::replace(&mut bar.back, l as u32) as u64;
            }
            pbm::GET_COLOR => return bar.color as u64,
            pbm::GET_BACK => return bar.back as u64,
            pbm::GET_STATE => return bar.condition as u64,
            pbm::SET_STATE => {
                redraw(window);
                return core::mem::replace(&mut bar.condition, w as u32) as u64;
            }
            pbm::SET_MARQUEE => {
                bar.phase = (w != 0).then_some(0);
                let every = if l == 0 { TICK_MS } else { l as u32 };
                // SAFETY: the timer belongs to this window.
                unsafe {
                    match w {
                        0 => KillTimer(window, 1) as u64,
                        _ => SetTimer(window, 1, every, 0),
                    };
                }
                redraw(window);
                return 1;
            }
            wm::TIMER => {
                if let Some(phase) = &mut bar.phase {
                    *phase = (*phase + 15) % 1000;
                }
                redraw(window);
                return 0;
            }
            wm::SET_FONT => {
                bar.font = w;
                return 0;
            }
            wm::GET_FONT => return bar.font,
            wm::ERASE_BACKGROUND => return 1,
            wm::PAINT | wm::PRINT_CLIENT => {
                let style = style_of(window);
                paint(window, w, 0, |context, area, _| {
                    bar.draw(context, area, style)
                });
                return 0;
            }
            _ => return shared(window, message, w, l),
        };
        if bar.position != old {
            redraw(window);
        }
        result
    }
}

impl Progress {
    fn draw(&self, context: u64, area: &Rect, style: u32) {
        let back = match self.back {
            DEFAULT_COLOR | NO_COLOR => TRACK,
            back => back,
        };
        fill(context, area, back);
        frame(context, area, BORDER);
        let color = match self.color {
            DEFAULT_COLOR | NO_COLOR => COLORS[(self.condition as usize).clamp(1, 3) - 1],
            color => color,
        };
        let inside = Rect::new(area.left + 1, area.top + 1, area.right - 1, area.bottom - 1);
        let is_vertical = style & VERTICAL != 0;
        let length = if is_vertical {
            inside.height()
        } else {
            inside.width()
        };
        let (first, last) = if style & MARQUEE != 0 {
            // A piece that comes in on one side and goes out on the other.
            let block = (length / 4).max(8);
            let at = (length + block) * self.phase.unwrap_or(0) / 1000 - block;
            (at.max(0), (at + block).min(length))
        } else {
            let range = (self.maximum as i64 - self.minimum as i64).max(1);
            let done = self.position as i64 - self.minimum as i64;
            (0, (length as i64 * done / range) as i32)
        };
        let part = match is_vertical {
            true => Rect::new(
                inside.left,
                inside.bottom - last,
                inside.right,
                inside.bottom - first,
            ),
            false => Rect::new(
                inside.left + first,
                inside.top,
                inside.left + last,
                inside.bottom,
            ),
        };
        fill(context, &part, color);
    }
}
