//! What is seen with Ctrl+Alt+Del: locking, signing out, changing the password, opening the task
//! manager or turning off. `winlogon.exe` shows it. As it is of the system, the kernel only lets the
//! keyboard and the mouse reach its window while it is seen, and not those that programs pretend.

use crate::either;
use crate::line::wide;
use crate::sign_in::{
    Message, Rect, WHITE, close, fill, open_window, paint_with, session_sid, show_window, write,
};
use std::cell::RefCell;

/// What someone has chosen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    Lock,
    SignOut,
    ChangePassword,
    TaskManager,
    Cancel,
    Restart,
    TurnOff,
}

/// From top to bottom, and then those of the corner, from right to left.
const ACTIONS: [Action; 7] = [
    Action::Lock,
    Action::SignOut,
    Action::ChangePassword,
    Action::TaskManager,
    Action::Cancel,
    Action::TurnOff,
    Action::Restart,
];
/// How many are in the column.
const LISTED: usize = 5;

impl Action {
    fn text(self) -> &'static str {
        match self {
            Self::Lock => either!("Bloquear", "Lock"),
            Self::SignOut => either!("Cerrar sesión", "Sign out"),
            Self::ChangePassword => either!("Cambiar la contraseña", "Change a password"),
            Self::TaskManager => either!("Administrador de tareas", "Task Manager"),
            Self::Cancel => either!("Cancelar", "Cancel"),
            Self::Restart => either!("Reiniciar", "Restart"),
            Self::TurnOff => either!("Apagar", "Shut down"),
        }
    }
}

struct State {
    size: [i32; 2],
    chosen: usize,
    /// Whose the desktop was when it was opened.
    session: Vec<u8>,
    answer: Option<Action>,
}

/// Where each one is, in a screen of that size.
fn place([width, height]: [i32; 2], at: usize) -> Rect {
    let part = |thousandths: i32| height * thousandths / 1000;
    if at < LISTED {
        let (half, wide, each) = (width / 2, part(210), part(75));
        let top = part(290) + at as i32 * each;
        return [half - wide, top, half + wide, top + part(60)];
    }
    let (wide, tall, gap) = (part(170), part(45), part(25));
    let right = width - gap - (at - LISTED) as i32 * (wide + gap);
    [right - wide, height - gap - tall, right, height - gap]
}

/// The one at a point.
fn under(size: [i32; 2], x: i32, y: i32) -> Option<usize> {
    (0..ACTIONS.len()).find(|&at| {
        let [left, top, right, bottom] = place(size, at);
        (left..right).contains(&x) && (top..bottom).contains(&y)
    })
}

/// Which one is chosen after a key, and whether it is done. `None` if the key does nothing.
fn press(chosen: usize, key: usize) -> Option<(usize, bool)> {
    const TAB: usize = 0x9;
    const ENTER: usize = 0xD;
    const ESCAPE: usize = 0x1B;
    const SPACE: usize = 0x20;
    const UP: usize = 0x26;
    const DOWN: usize = 0x28;
    let count = ACTIONS.len();
    Some(match key {
        ENTER | SPACE => (chosen, true),
        ESCAPE => (LISTED - 1, true),
        UP => ((chosen + count - 1) % count, false),
        DOWN | TAB => ((chosen + 1) % count, false),
        _ => return None,
    })
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<T>(act: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|state| state.try_borrow_mut().ok()?.as_mut().map(act))
}

fn paint(window: usize) {
    const BLUE: u32 = 0x50_2810;
    const DARKER: u32 = 0x62_3418;
    const LIGHTER: u32 = 0xA0_5C34;
    paint_with(window, |target| {
        with(|state| {
            let [width, height] = state.size;
            fill(target, &[0, 0, width, height], BLUE);
            let title = [0, height * 150 / 1000, width, height * 240 / 1000];
            let text = either!("Seguridad de windrost", "windrost security");
            write(target, height, text, 40, title, WHITE);
            for (at, action) in ACTIONS.iter().enumerate() {
                let area = place(state.size, at);
                let color = if at == state.chosen { LIGHTER } else { DARKER };
                fill(target, &area, color);
                let size = if at < LISTED { 28 } else { 23 };
                write(target, height, action.text(), size, area, WHITE);
            }
        });
    });
}

fn finish(window: usize, answer: Action) {
    with(|state| state.answer = Some(answer));
    close(window);
}

unsafe extern "system" fn procedure(
    window: usize,
    message: u32,
    first: usize,
    second: usize,
) -> isize {
    const PAINT: u32 = 0xF;
    const CLOSE: u32 = 0x10;
    const ERASE: u32 = 0x14;
    const KEY: u32 = 0x100;
    const SYSTEM_KEY: u32 = 0x104;
    const TIMER: u32 = 0x113;
    const MOVE: u32 = 0x200;
    const CLICK: u32 = 0x201;
    const IS_REPEATED: usize = 1 << 30;
    let point = || (second as i16 as i32, (second >> 16) as i16 as i32);
    let choose = |which: usize| {
        let changed = with(|state| std::mem::replace(&mut state.chosen, which) != which);
        if changed == Some(true) {
            crate::sign_in::repaint(window);
        }
    };
    match message {
        PAINT => paint(window),
        ERASE => return 1,
        // Whoever opened it may have left, if someone else ends its session.
        TIMER if with(|state| state.session != session_sid()) == Some(true) => {
            finish(window, Action::Cancel);
        }
        KEY => {
            let chosen = with(|state| state.chosen).unwrap_or(0);
            match press(chosen, first) {
                Some((which, true)) if second & IS_REPEATED == 0 => finish(window, ACTIONS[which]),
                Some((which, false)) => choose(which),
                _ => {}
            }
        }
        MOVE => {
            let (x, y) = point();
            if let Some(Some(which)) = with(|state| under(state.size, x, y)) {
                choose(which);
            }
        }
        CLICK => {
            let (x, y) = point();
            if let Some(Some(which)) = with(|state| under(state.size, x, y)) {
                finish(window, ACTIONS[which]);
            }
        }
        // Nor with Alt and F4.
        CLOSE | SYSTEM_KEY | TIMER => {}
        // SAFETY: they are those that it has received.
        _ => return unsafe { crate::sign_in::DefWindowProcW(window, message, first, second) },
    }
    0
}

/// Shows it until something is chosen. `None` without a screen.
pub fn ask() -> Option<Action> {
    let (window, size) = open_window(&wide("windrost security"), procedure)?;
    STATE.with(|own| {
        *own.borrow_mut() = Some(State {
            size,
            chosen: 0,
            session: session_sid(),
            answer: None,
        });
    });
    show_window(window);
    println!("winlogon: security screen");
    let mut message = Message::default();
    while message.take() {
        message.dispatch();
        if with(|state| state.answer.is_some()) != Some(false) {
            break;
        }
    }
    STATE.with(|own| own.borrow_mut().take())?.answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_fits_without_covering_anything() {
        for size in [[640, 480], [1024, 768], [1920, 1080], [480, 640]] {
            let places: Vec<Rect> = (0..ACTIONS.len()).map(|at| place(size, at)).collect();
            for (at, one) in places.iter().enumerate() {
                assert!(one[0] >= 0 && one[1] >= 0, "{size:?} {at}");
                assert!(one[2] <= size[0] && one[3] <= size[1], "{size:?} {at}");
                let middle = ((one[0] + one[2]) / 2, (one[1] + one[3]) / 2);
                assert_eq!(under(size, middle.0, middle.1), Some(at));
                for other in &places[at + 1..] {
                    let is_apart = one[2] <= other[0]
                        || other[2] <= one[0]
                        || one[3] <= other[1]
                        || other[3] <= one[1];
                    assert!(is_apart, "{size:?} {one:?} {other:?}");
                }
            }
        }
    }

    #[test]
    fn keys_choose() {
        assert_eq!(press(0, 0x28), Some((1, false)));
        assert_eq!(press(0, 0x26), Some((ACTIONS.len() - 1, false)));
        assert_eq!(press(2, 0xD), Some((2, true)));
        let (which, is_done) = press(0, 0x1B).expect("escape");
        assert!(is_done && ACTIONS[which] == Action::Cancel);
        assert_eq!(press(0, 0x41), None);
    }
}
