//! Does with the mouse of windrost what the fingers ask for.

use std::ptr::null;
use std::sync::Mutex;
use touch::gestures::{Action, Button, Style};
use touch::{Finger, Turn};

const MOVE: u32 = 0x0001;
const LEFT: [u32; 2] = [0x0002, 0x0004];
const RIGHT: [u32; 2] = [0x0008, 0x0010];
const WHEEL: u32 = 0x0800;
const ABSOLUTE: u32 = 0x8000;

/// `INPUT`, with what the mouse uses, or the keyboard.
#[repr(C)]
#[derive(Default)]
struct Input {
    kind: u32,
    unused: u32,
    values: [i32; 3],
    flags: u32,
    time: u32,
    extra: u64,
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendInput(count: u32, inputs: *const Input, size: i32) -> u32;
    fn WindowFromPoint(point: u64) -> usize;
    fn SendMessageTimeoutW(
        window: usize,
        message: u32,
        w: usize,
        l: isize,
        flags: u32,
        milliseconds: u32,
        result: *mut usize,
    ) -> isize;
    fn EnumDisplaySettingsW(device: *const u16, which: u32, mode: *mut [u32; 55]) -> i32;
}

/// Where the fingers fall: the size of the picture, and how it is turned.
pub struct Glass {
    size: (i32, i32),
    turn: Turn,
}

impl Default for Glass {
    fn default() -> Self {
        Self {
            size: (1, 1),
            turn: 0,
        }
    }
}

/// What is pressed, to let go of it if the service is stopped.
static PRESSED: Mutex<[bool; 2]> = Mutex::new([false; 2]);

fn send(all: &[Input]) {
    // SAFETY: the count and the size are those of the list.
    unsafe { SendInput(all.len() as u32, all.as_ptr(), size_of::<Input>() as i32) };
}

fn mouse(flags: u32, values: [i32; 3]) -> Input {
    Input {
        flags,
        values,
        ..Input::default()
    }
}

fn press(button: Button, is_down: bool) {
    let flags = match button {
        Button::Left => LEFT,
        Button::Right => RIGHT,
    };
    if let Ok(mut pressed) = PRESSED.lock() {
        pressed[button as usize] = is_down;
    }
    send(&[mouse(flags[usize::from(!is_down)], [0; 3])]);
}

/// Releases what is pressed.
pub fn let_go() {
    let pressed = PRESSED.lock().map_or([false; 2], |pressed| *pressed);
    for (button, is_down) in [Button::Left, Button::Right].into_iter().zip(pressed) {
        if is_down {
            press(button, false);
        }
    }
}

impl Glass {
    /// As it is now.
    pub fn now() -> Self {
        const CURRENT: u32 = u32::MAX;
        /// Where each one is in `DEVMODEW`, in numbers of 32 bits. After the size goes, in the same
        /// one, that of what the driver adds, which is nothing.
        const SIZE: usize = 17;
        const TURN: usize = 21;
        const WIDTH: usize = 43;
        const HEIGHT: usize = 44;
        let mut mode = [0; 55];
        mode[SIZE] = size_of_val(&mode) as u32;
        // SAFETY: it is as large as it says.
        match unsafe { EnumDisplaySettingsW(null(), CURRENT, &mut mode) } {
            0 => Self::default(),
            _ => Self {
                size: (mode[WIDTH] as i32, mode[HEIGHT] as i32),
                turn: mode[TURN],
            },
        }
    }

    pub fn place(&self, finger: Finger) -> Finger {
        finger.on(self.size, self.turn)
    }

    pub fn perform(&self, actions: &[Action]) {
        // The screen measures 65536 on each side, and it has to fall again on the same pixel.
        let whole = |at: i32, size: i32| {
            ((i64::from(at) * 65_536 + i64::from(size) - 1) / i64::from(size.max(1))) as i32
        };
        for action in actions {
            match *action {
                Action::Move(x, y) => {
                    let place = [whole(x, self.size.0), whole(y, self.size.1), 0];
                    send(&[mouse(MOVE | ABSOLUTE, place)]);
                }
                Action::Press(button) => press(button, true),
                Action::Release(button) => press(button, false),
                Action::Wheel(by) => send(&[mouse(WHEEL, [0, 0, by])]),
                Action::Zoom(by) => {
                    send(&[control(true), mouse(WHEEL, [0, 0, by]), control(false)])
                }
            }
        }
    }
}

fn control(is_down: bool) -> Input {
    const KEYBOARD: u32 = 1;
    const CONTROL: i32 = 0x11;
    const UP: i32 = 2;
    Input {
        kind: KEYBOARD,
        values: [CONTROL, if is_down { 0 } else { UP }, 0],
        ..Input::default()
    }
}

/// Asks the window that is there, with the message with which Windows does it.
pub fn style_at(finger: &Finger) -> Style {
    /// `WM_TABLET_QUERYSYSTEMGESTURESTATUS`.
    const QUESTION: u32 = 0x02CC;
    /// `TABLET_DISABLE_PRESSANDHOLD` and `TABLET_DISABLE_PENTAPFEEDBACK`.
    const NO_HOLD: usize = 0x01;
    const NO_FEEDBACK: usize = 0x08;
    /// `SMTO_ABORTIFHUNG`. A finger cannot wait for a program that is busy.
    const IF_ALIVE: u32 = 2;
    const PATIENCE: u32 = 60;
    let mut answer = 0;
    let place = u64::from(finger.x as u32) | u64::from(finger.y as u32) << 32;
    let both = (finger.x & 0xFFFF) as isize | (finger.y as isize) << 16;
    // SAFETY: the answer is valid during the call, and a window that is not there only makes it fail.
    let is_answered = unsafe {
        let window = WindowFromPoint(place);
        window != 0
            && SendMessageTimeoutW(window, QUESTION, 0, both, IF_ALIVE, PATIENCE, &mut answer) != 0
    };
    match is_answered {
        true if answer & NO_HOLD != 0 && answer & NO_FEEDBACK != 0 => Style::Direct,
        true if answer & NO_HOLD != 0 => Style::NoHold,
        _ => Style::Usual,
    }
}
