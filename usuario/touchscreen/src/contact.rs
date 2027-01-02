//! The fingers for the programs that want them as they are: the messages of `WM_POINTERDOWN` and the
//! others. Those that do nothing with the first one get a mouse instead.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};
use touch::Finger;

const UPDATE: u32 = 0x245;
const DOWN: u32 = 0x246;
const UP: u32 = 0x247;
const ENTER: u32 = 0x249;
const LEAVE: u32 = 0x24A;
/// `WM_POINTERCAPTURECHANGED`: the program is not going to know more of that finger.
const LOST: u32 = 0x24C;

const NEW: u32 = 0x1;
const IN_RANGE: u32 = 0x2;
const IN_CONTACT: u32 = 0x4;
const FIRST_BUTTON: u32 = 0x10;
const PRIMARY: u32 = 0x2000;
const CONFIDENCE: u32 = 0x4000;

#[link(name = "user32")]
unsafe extern "system" {
    fn WindowFromPoint(point: u64) -> usize;
    fn PostMessageW(window: usize, message: u32, w: usize, l: isize) -> i32;
    fn SendMessageTimeoutW(
        window: usize,
        message: u32,
        w: usize,
        l: isize,
        flags: u32,
        milliseconds: u32,
        result: *mut usize,
    ) -> isize;
}

struct Contact {
    window: usize,
    number: u32,
    place: (i32, i32),
    is_first: bool,
}

/// Those that are on the glass and that some program follows, by their screen and the number that it
/// gives them.
static LIVE: Mutex<BTreeMap<(u32, u32), Contact>> = Mutex::new(BTreeMap::new());

/// The number of a new screen.
pub fn screen() -> u32 {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    COUNT.fetch_add(1, Relaxed)
}

/// Asks a window, if it answers soon.
fn ask(window: usize, message: u32, w: usize, l: isize, patience: u32) -> Option<usize> {
    /// `SMTO_ABORTIFHUNG`.
    const IF_ALIVE: u32 = 2;
    let mut answer = 0;
    // SAFETY: the answer is valid during the call, and a window that is not there only makes it fail.
    let is_answered =
        unsafe { SendMessageTimeoutW(window, message, w, l, IF_ALIVE, patience, &mut answer) };
    (is_answered != 0).then_some(answer)
}

fn packed((x, y): (i32, i32)) -> isize {
    (x & 0xFFFF) as isize | (y as isize) << 16
}

impl Contact {
    /// If there is a window there, and it is not its frame: that is for the mouse.
    fn new(finger: &Finger, is_first: bool) -> Option<Self> {
        const HIT_TEST: u32 = 0x84;
        const CLIENT: usize = 1;
        const PATIENCE: u32 = 100;
        /// The mouse has the first one.
        const START: u32 = 2;
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let place = (finger.x, finger.y);
        // SAFETY: it only has numbers.
        let window =
            unsafe { WindowFromPoint(u64::from(place.0 as u32) | u64::from(place.1 as u32) << 32) };
        if window == 0 || ask(window, HIT_TEST, 0, packed(place), PATIENCE) != Some(CLIENT) {
            return None;
        }
        Some(Self {
            window,
            number: START + COUNT.fetch_add(1, Relaxed) % 0xFF00,
            place,
            is_first,
        })
    }

    fn tell(&self, message: u32, flags: u32) -> bool {
        let first = if self.is_first { PRIMARY } else { 0 };
        let w = (self.number | (flags | CONFIDENCE | first) << 16) as usize;
        // SAFETY: it only has numbers.
        unsafe { PostMessageW(self.window, message, w, packed(self.place)) != 0 }
    }

    fn start(&self) -> bool {
        let flags = NEW | IN_RANGE | IN_CONTACT | FIRST_BUTTON;
        self.tell(ENTER, flags) && self.tell(DOWN, flags)
    }

    fn end(&self) {
        self.tell(UP, IN_RANGE);
        self.tell(LEAVE, 0);
    }

    /// Whether the program has done something with it, which takes as long as it takes.
    fn is_wanted(&self) -> bool {
        /// `notice::ABOUT_FINGER` in `user32`, and what it answers.
        const QUESTION: u32 = 0x0001_000A;
        const USED: usize = 1;
        const NOT_WANTED: usize = 2;
        const LONGEST: Duration = Duration::from_millis(500);
        const PATIENCE: u32 = 50;
        let start = Instant::now();
        while start.elapsed() < LONGEST {
            match ask(self.window, QUESTION, self.number as usize, 0, PATIENCE) {
                Some(USED) => return true,
                Some(NOT_WANTED) => return false,
                _ => sleep(Duration::from_millis(2)),
            }
        }
        false
    }
}

/// The first finger is on the glass. Returns whether the program there wants to know of it: from then on,
/// it and those that come with it are for `follow`.
pub fn begin(screen: u32, finger: &Finger) -> bool {
    let Some(contact) = Contact::new(finger, true) else {
        return false;
    };
    if !contact.start() {
        return false;
    }
    if !contact.is_wanted() {
        contact.tell(LOST, 0);
        return false;
    }
    if let Ok(mut live) = LIVE.lock() {
        live.insert((screen, finger.number), contact);
    }
    true
}

/// Lifts all of them.
pub fn let_go() {
    if let Ok(mut live) = LIVE.lock() {
        live.values().for_each(Contact::end);
        live.clear();
    }
}

/// Where all those of a screen are now.
pub fn follow(screen: u32, fingers: &[Finger]) {
    let Ok(mut live) = LIVE.lock() else {
        return;
    };
    live.retain(|(own, number), contact| {
        let is_there = *own != screen || fingers.iter().any(|finger| finger.number == *number);
        if !is_there {
            contact.end();
        }
        is_there
    });
    for finger in fingers {
        let place = (finger.x, finger.y);
        match live.get_mut(&(screen, finger.number)) {
            Some(contact) if contact.place != place => {
                contact.place = place;
                contact.tell(UPDATE, IN_RANGE | IN_CONTACT | FIRST_BUTTON);
            }
            Some(_) => {}
            None => {
                if let Some(contact) = Contact::new(finger, false)
                    && contact.start()
                {
                    live.insert((screen, finger.number), contact);
                }
            }
        }
    }
}
