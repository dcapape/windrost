//! Locking the computer, and telling whoever wants to know what happens with the session. Whoever
//! has signed in unlocks it with its password or, if it has none, with a key or a click. There is
//! only one session at a time.

use crate::{events, manager, tasks};
use comun::nt::{SESSION, power};
use ordenes::events::{SECURITY, level, messages::AUDITING};
use ordenes::manager::Answer as Done;
use ordenes::sign_in::{self, Answer, Why};
use ordenes::tasks::definition::Change;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::Duration;

struct State {
    is_locked: bool,
    is_disconnected: bool,
    /// Those that want to be told.
    windows: Vec<usize>,
}

static STATE: Mutex<State> = Mutex::new(State {
    is_locked: false,
    is_disconnected: false,
    windows: Vec::new(),
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn is_locked() -> (bool, bool) {
    let state = state();
    (state.is_locked, state.is_disconnected)
}

pub fn listen(window: usize, is_added: bool) {
    let mut state = state();
    state.windows.retain(|other| *other != window);
    if is_added {
        state.windows.push(window);
    }
}

fn tell(change: Change) {
    const SESSION_CHANGE: u32 = 0x2B1;
    let windows = {
        let mut state = state();
        // SAFETY: if they are no longer there, it says so.
        state
            .windows
            .retain(|window| unsafe { IsWindow(*window) } != 0);
        state.windows.clone()
    };
    for window in windows {
        // SAFETY: the same.
        unsafe { PostMessageW(window, SESSION_CHANGE, change as usize, SESSION as isize) };
    }
    let user = user_name();
    let id = match change {
        Change::Lock => 4800,
        Change::Unlock => 4801,
        _ => 0,
    };
    if id != 0 {
        let data = [("TargetUserName", user.as_str()), ("SessionId", "1")];
        events::log(SECURITY, AUDITING, id, level::INFORMATION, &data);
    }
    manager::session_changed(change as u32);
    tasks::session_changed(change);
}

/// Returns before the window is there, as in Windows. While nobody has signed in there is nothing to
/// lock, and it would cover the window that asks who it is.
pub fn lock(is_disconnected: bool) -> Done {
    const NO_SUCH_LOGON_SESSION: u32 = 1312;
    if sign_in::is_nobody_in() {
        return Err(NO_SUCH_LOGON_SESSION);
    }
    {
        let mut state = state();
        if state.is_locked {
            return Ok(());
        }
        (state.is_locked, state.is_disconnected) = (true, is_disconnected);
    }
    thread::spawn(move || {
        if is_disconnected {
            tell(Change::Disconnect);
        }
        tell(Change::Lock);
        let is_back = show();
        {
            let mut state = state();
            (state.is_locked, state.is_disconnected) = (false, false);
        }
        if !is_back {
            return;
        }
        if is_disconnected {
            tell(Change::Connect);
        }
        tell(Change::Unlock);
    });
    Ok(())
}

/// Windows and L. It does not end.
pub fn watch() {
    const HOT_KEY: u32 = 0x312;
    const WITH_WINDOWS: u32 = 8;
    let mut message = Message::default();
    // SAFETY: the pointer is valid during the calls.
    unsafe {
        RegisterHotKey(0, 1, WITH_WINDOWS, b'L' as u32);
        while GetMessageW(&mut message, 0, 0, 0) > 0 {
            if message.kind == HOT_KEY {
                _ = lock(false);
            }
        }
    }
}

#[repr(C)]
#[derive(Default)]
struct Message {
    window: usize,
    kind: u32,
    rest: [usize; 5],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
    fn IsWindow(window: usize) -> i32;
    fn PostMessageW(window: usize, message: u32, first: usize, second: isize) -> i32;
    fn RegisterHotKey(window: usize, id: i32, with: u32, key: u32) -> i32;
}

/// The name of whoever has signed in.
fn user_name() -> String {
    sign_in::session_name().unwrap_or_else(|| "usuario".into())
}

/// Until it is unlocked. Returns whether it has been: whoever had signed in may leave instead. If the
/// window cannot be shown, an account without a password is let in at once. With one, it is tried
/// again for a while, and then its session ends: nobody else has to find it open.
fn show() -> bool {
    const TRIES: u32 = 50;
    const AGAIN: Duration = Duration::from_millis(100);
    ordenes::language::follow_user();
    let (name, owner) = (user_name(), sign_in::session_sid());
    let mut tries = 0;
    loop {
        if sign_in::session_sid() != owner {
            return false;
        }
        let mut people = sign_in::people();
        people.retain(|one| one.name == name);
        if people.is_empty() {
            // Its account has been disabled or deleted in the meantime: only who can go in does.
            people = sign_in::people();
            people.retain(|one| one.is_administrator);
        }
        let is_open = !people.is_empty() && people.iter().all(|one| !one.has_password);
        match sign_in::ask(Why::Unlock, people, &name) {
            Some(Answer::Signed(..)) => return true,
            Some(Answer::Left) => return false,
            None if is_open => return true,
            None if tries < TRIES => {
                tries += 1;
                thread::sleep(AGAIN);
            }
            None => {
                tries = 0;
                sign_in::sign_out();
            }
            Some(Answer::TurnOff) => sign_in::turn(power::OFF),
            Some(Answer::Restart) => sign_in::turn(power::REBOOT),
            Some(Answer::Cancelled) => {}
        }
    }
}
