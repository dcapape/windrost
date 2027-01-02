//! Ctrl+Alt+Del: the kernel tells only this program, which shows the security screen and does what is
//! chosen in it. What it opens is opened as whoever has signed in, never as the system.

use crate::{launch, who_is_in};
use comun::nt::power;
use comun::service::operation;
use comun::window::{message::ATTENTION, operation::WATCH_ATTENTION};
use ordenes::line::{function, wide};
use ordenes::manager::{self, Parts, Reader};
use ordenes::security_screen::{self, Action};
use ordenes::sign_in::{self, Answer, Why};

const TASK_MANAGER: &str = r"C:\Windows\Taskman\taskman.exe";

#[repr(C)]
#[derive(Default)]
struct Message {
    window: usize,
    kind: u32,
    rest: [usize; 5],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        owner: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn GetMessageW(message: *mut Message, window: usize, first: u32, last: u32) -> i32;
}

/// Asks the kernel to be told. The window is never seen.
fn listen() -> Option<usize> {
    type Control = unsafe extern "system" fn(u32, u64, u64, u64, u64, u64) -> u32;
    const POPUP: u32 = 0x8000_0000;
    let control = function(c"ntdll.dll", c"NtUserWindowControl")?;
    let (class, title) = (wide("STATIC"), wide("windrost attention"));
    // SAFETY: the texts end in a null, and the function is of that type and takes no pointers.
    unsafe {
        let (class, title) = (class.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(0, class, title, POPUP, 0, 0, 0, 0, 0, 0, 0, 0);
        let control: Control = std::mem::transmute(control);
        let is_done = window != 0 && control(WATCH_ATTENTION, window as u64, 0, 0, 0, 0) == 0;
        is_done.then_some(window)
    }
}

/// It does not end.
pub fn watch() {
    let Some(window) = listen() else {
        println!("winlogon: Ctrl+Alt+Del is not available");
        return;
    };
    let mut message = Message::default();
    // SAFETY: the pointer is valid during the calls.
    while unsafe { GetMessageW(&mut message, 0, 0, 0) } > 0 {
        if (message.window, message.kind) == (window, ATTENTION) {
            attend();
        } else {
            // SAFETY: the same.
            unsafe { DispatchMessageW(&message) };
        }
    }
}

/// While it is locked, or if it is not known, the window that asks who it is stays.
fn is_locked() -> bool {
    let answer = manager::ask(operation::SESSION_STATE, Parts::default());
    answer.and_then(|answer| Reader(&answer).number()) != Ok(0)
}

fn attend() {
    // While nobody is in there is already a window that asks for it.
    let Some((person, token)) = who_is_in() else {
        return;
    };
    if is_locked() {
        return;
    }
    ordenes::language::follow_user();
    let Some(action) = security_screen::ask() else {
        return;
    };
    println!("winlogon: {action:?}");
    match action {
        Action::Cancel => {}
        Action::Lock => {
            let parts = Parts::default().number(false);
            if let Err(error) = manager::ask(operation::LOCK_SESSION, parts) {
                println!("winlogon: locking: error {error}");
            }
        }
        Action::ChangePassword => {
            let title = person.name.clone();
            // It may have got one, or lost it, since it came in.
            let mut people = sign_in::people();
            people.retain(|one| one.name == title);
            if !people.is_empty()
                && let Some(Answer::Signed(..)) = sign_in::ask(Why::Change, people, &title)
            {
                println!("winlogon: password changed");
            }
        }
        Action::TaskManager => {
            if let Err(error) = launch(&token, TASK_MANAGER) {
                println!("winlogon: {TASK_MANAGER}: {error}");
            }
        }
        // The programs can ask to wait, as when it is done from Start.
        Action::SignOut => sign_in::turn(power::SIGN_OUT),
        Action::Restart => sign_in::turn(power::REBOOT),
        Action::TurnOff => sign_in::turn(power::OFF),
    }
}
