//! The panel on the right, with what can be done in each moment. Everything in it is also in the
//! menus, which is where the keyboard reaches.

use crate::native::*;
use crate::paint::{self, Canvas};
use ordenes::either;
use ordenes::registry::wide;
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;

const CLASS: &str = "MiOsFirewallAcciones";
const ROW: i32 = 22;

#[derive(Clone, PartialEq)]
pub enum Line {
    Heading(String),
    Action(&'static str, u16),
}

#[derive(Default)]
struct State {
    window: Cell<Window>,
    owner: Cell<Window>,
    font: Cell<usize>,
    lines: RefCell<Rc<Vec<Line>>>,
    /// The one under the mouse.
    hot: Cell<Option<usize>>,
}

thread_local! {
    static STATE: OnceCell<&'static State> = const { OnceCell::new() };
}

#[derive(Clone, Copy)]
pub struct Pane(&'static State);

impl Pane {
    /// `owner` receives the chosen commands.
    pub fn create(owner: Window, font: usize) -> Self {
        let state: &'static State = Box::leak(Box::default());
        state.owner.set(owner);
        state.font.set(font);
        STATE.with(|cell| cell.set(state).ok());
        let name = wide(CLASS);
        let class = Class {
            style: 0,
            procedure,
            extra: [0; 2],
            instance: 0,
            icon: 0,
            // SAFETY: it is the number of one of the Windows ones.
            cursor: unsafe { LoadCursorW(0, cursor::ARROW) },
            background: 0,
            menu: std::ptr::null(),
            name: name.as_ptr(),
        };
        // SAFETY: the class and its name are valid during the call.
        unsafe { RegisterClassW(&class) };
        let style = ws::CHILD | ws::VISIBLE;
        let window = Window::create(
            CLASS,
            either!("Acciones", "Actions"),
            style,
            (0, 0),
            owner,
            0,
        );
        state.window.set(window);
        Self(state)
    }

    pub fn window(self) -> Window {
        self.0.window.get()
    }

    pub fn set(self, lines: Vec<Line>) {
        if **self.0.lines.borrow() != lines {
            *self.0.lines.borrow_mut() = Rc::new(lines);
            self.0.hot.set(None);
            self.window().repaint();
        }
    }
}

impl State {
    fn line_at(&self, y: i32) -> Option<usize> {
        // The first row is the title.
        let at = usize::try_from(y / ROW).ok()?.checked_sub(1)?;
        matches!(self.lines.borrow().get(at)?, Line::Action(..)).then_some(at)
    }

    fn draw(&self, canvas: &Canvas) {
        /// `COLOR_3DLIGHT`.
        const BAND: i32 = 22;
        let all = self.window.get().client();
        fill(canvas.0, all, WHITE);
        let row = |at: usize| Rect {
            left: 0,
            top: at as i32 * ROW,
            right: all.right,
            bottom: (at as i32 + 1) * ROW,
        };
        let text = |text: &str, area: Rect, indent, color| {
            let area = Rect {
                left: area.left + indent,
                right: area.right - 4,
                ..area
            };
            canvas.text(text, area, self.font.get(), color, paint::ONE_LINE);
        };
        fill(canvas.0, row(0), FACE);
        text(either!("Acciones", "Actions"), row(0), 8, paint::BLACK);
        for (at, line) in self.lines.borrow().iter().enumerate() {
            let area = row(at + 1);
            match line {
                Line::Heading(name) => {
                    fill(canvas.0, area, BAND);
                    text(name, area, 8, paint::BLUE);
                }
                Line::Action(name, _) => {
                    let is_hot = self.hot.get() == Some(at);
                    if is_hot {
                        fill(canvas.0, area, FACE);
                    }
                    let color = if is_hot { paint::BLUE } else { paint::BLACK };
                    text(name, area, 20, color);
                }
            }
        }
    }

    fn set_hot(&self, hot: Option<usize>) {
        if self.hot.replace(hot) != hot {
            self.window.get().repaint();
        }
    }
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    let state = STATE.with(|cell| cell.get().copied());
    let Some(state) = state.filter(|state| state.window.get() == Window(window)) else {
        // SAFETY: it is what Windows does with what is not handled.
        return unsafe { DefWindowProcW(window, message, w, l) };
    };
    let line = || state.line_at((l >> 16) as i16 as i32);
    match message {
        wm::ERASE => return 1,
        paint::WM_PAINT => paint::paint(Window(window), |canvas| state.draw(canvas)),
        wm::MOUSE_MOVE => {
            state.set_hot(line());
            paint::watch_leave(Window(window));
        }
        paint::WM_MOUSE_LEAVE => state.set_hot(None),
        wm::LEFT_UP => {
            let lines = state.lines.borrow().clone();
            if let Some(Line::Action(_, command)) = line().map(|at| &lines[at]) {
                // Later, as it can open a dialog.
                state.owner.get().post(wm::COMMAND, *command as usize, 0);
            }
        }
        // SAFETY: as above.
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    }
    0
}
