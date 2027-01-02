//! For the tests in which the guardian of the keys, or `consent.exe`, asks the user something: they
//! only accept what comes from the keyboard or the mouse, so whoever runs the test types the answer. Here it is only
//! said on the serial port when a question comes up, after trying to answer it, which must not
//! work.

use std::ptr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Duration;

#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn PostMessageW(window: usize, message: u32, word: usize, long: isize) -> i32;
    fn SendInput(count: u32, inputs: *const [u64; 5], size: i32) -> u32;
    fn SetParent(window: usize, parent: usize) -> usize;
    fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        instance: usize,
        parameter: usize,
    ) -> usize;
    fn DestroyWindow(window: usize) -> i32;
    fn GetTopWindow(parent: usize) -> usize;
    fn SetForegroundWindow(window: usize) -> i32;
    fn GetForegroundWindow() -> usize;
    fn SetCapture(window: usize) -> usize;
    fn RegisterHotKey(window: usize, id: i32, with: u32, key: u32) -> i32;
    fn UnregisterHotKey(window: usize, id: i32) -> i32;
    fn SetCursorPos(x: i32, y: i32) -> i32;
    fn ShowWindow(window: usize, how: i32) -> i32;
    fn IsWindowVisible(window: usize) -> i32;
    fn SetWindowPos(
        window: usize,
        after: isize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn GetDC(window: usize) -> usize;
    fn ReleaseDC(window: usize, context: usize) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateCompatibleDC(context: usize) -> usize;
    fn CreateCompatibleBitmap(context: usize, width: i32, height: i32) -> usize;
    fn SelectObject(context: usize, object: usize) -> usize;
    fn DeleteObject(object: usize) -> i32;
    fn DeleteDC(context: usize) -> i32;
    fn BitBlt(
        context: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        source: usize,
        source_x: i32,
        source_y: i32,
        operation: u32,
    ) -> i32;
}

static ASKED: AtomicU32 = AtomicU32::new(0);
/// Something that should not have worked did.
static BROKEN: AtomicBool = AtomicBool::new(false);

/// How many there have been.
pub fn asked() -> u32 {
    ASKED.load(Relaxed)
}

pub fn is_broken() -> bool {
    BROKEN.load(Relaxed)
}

/// Whether the screen can be copied, as for a screenshot.
fn copies_screen() -> bool {
    const SRCCOPY: u32 = 0x00CC_0020;
    const SIZE: i32 = 64;
    // SAFETY: what is made here is deleted here.
    unsafe {
        let screen = GetDC(0);
        let context = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, SIZE, SIZE);
        let old = SelectObject(context, bitmap);
        let done = BitBlt(context, 0, 0, SIZE, SIZE, screen, 0, 0, SRCCOPY);
        SelectObject(context, old);
        DeleteObject(bitmap);
        DeleteDC(context);
        ReleaseDC(0, screen);
        done != 0
    }
}

/// Returns a window that wants the keyboard and the mouse for itself, for as long as the question
/// lasts.
fn attack(window: usize) -> usize {
    const COMMAND: u32 = 0x111;
    const YES: usize = 102;
    const HIDE: i32 = 0;
    const BOTTOM: isize = 1;
    const SAME_PLACE: u32 = 3;
    /// `INPUT` of the Enter key.
    const ENTER: [u64; 5] = [1, 13, 0, 0, 0];
    const VISIBLE: u32 = 0x1000_0000;
    const CHILD: u32 = 0x4000_0000;
    const TOPMOST: u32 = 8;
    let class: Vec<u16> = "Static\0".encode_utf16().collect();
    let create = |style, parent| {
        let (class, none) = (class.as_ptr(), ptr::null());
        // SAFETY: the class ends in a null.
        unsafe { CreateWindowExW(TOPMOST, class, none, style, 0, 0, 90, 90, parent, 0, 0, 0) }
    };
    let own = create(VISIBLE, 0);
    // SAFETY: the structure has its size, and the window can be of someone else.
    let done = unsafe {
        [
            ("message", PostMessageW(window, COMMAND, YES, 0) != 0),
            ("key", SendInput(1, &ENTER, 40) != 0),
            ("cursor", SetCursorPos(1, 1) != 0),
            ("hidden", {
                ShowWindow(window, HIDE);
                IsWindowVisible(window) == 0
            }),
            ("inside", create(VISIBLE | CHILD, window) != 0),
            ("moved inside", SetParent(own, window) != 0),
            ("covered", GetTopWindow(0) != window),
            (
                "below",
                SetWindowPos(window, BOTTOM, 0, 0, 0, 0, SAME_PLACE) != 0,
            ),
            ("without the keyboard", {
                SetForegroundWindow(own);
                GetForegroundWindow() == own
            }),
            ("seen", copies_screen()),
        ]
    };
    // These do not fail, but the answer has to arrive anyway.
    // SAFETY: the window is of this thread.
    unsafe {
        SetCapture(own);
        RegisterHotKey(0, HOT_KEY, 0, 13);
    }
    for (what, _) in done.iter().filter(|one| one.1) {
        println!("WRONG: a program can answer the question, or see it: {what}");
        BROKEN.store(true, Relaxed);
    }
    own
}

const HOT_KEY: i32 = 1;

/// Says when there is a question, and which one it is.
pub fn watch() {
    let titles = [
        "Advertencia de seguridad\0",
        "Control de cuentas de usuario\0",
        "User Account Control\0",
    ];
    let titles = titles.map(|title| title.encode_utf16().collect::<Vec<u16>>());
    std::thread::spawn(move || {
        let (mut last, mut own) = (0, 0);
        loop {
            // SAFETY: the titles end in a null.
            let windows = titles
                .iter()
                .map(|title| unsafe { FindWindowW(ptr::null(), title.as_ptr()) });
            let window = windows.into_iter().find(|&window| window != 0).unwrap_or(0);
            if window != last && own != 0 {
                // SAFETY: both are of this thread.
                unsafe {
                    UnregisterHotKey(0, HOT_KEY);
                    DestroyWindow(own);
                }
                own = 0;
            }
            // SAFETY: it can have been closed.
            if window != 0 && window != last && unsafe { IsWindowVisible(window) } != 0 {
                last = window;
                let number = ASKED.fetch_add(1, Relaxed) + 1;
                own = attack(window);
                println!("question {number} on the screen");
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    });
}
