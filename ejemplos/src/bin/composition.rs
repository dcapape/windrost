//! What `dwmapi` does: the pace of the composition, the frame behind the client area, the opacity of
//! each pixel, the windows that are cloaked and the thumbnails. What is seen cannot be read by a
//! program: with `show`, the test takes a picture of the screen.
//!
//! With `attention`, that nobody sees Ctrl+Alt+Del except for the system.

use std::env;
use std::process::ExitCode;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

static WRONG: AtomicU32 = AtomicU32::new(0);

fn check<T: PartialEq + std::fmt::Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: ok");
    } else {
        WRONG.fetch_add(1, SeqCst);
        println!("{what}: WRONG, {found:?} and not {expected:?}");
    }
}

type Procedure = unsafe extern "system" fn(usize, u32, usize, usize) -> isize;

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: Procedure,
    extra: [i32; 2],
    handles: [usize; 4],
    menu: usize,
    name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct Message {
    window: usize,
    kind: u32,
    rest: [usize; 5],
}

/// `DWM_BLURBEHIND`.
#[repr(C, packed)]
struct Blur {
    flags: u32,
    is_enabled: i32,
    region: usize,
    is_maximized: i32,
}

/// `DWM_THUMBNAIL_PROPERTIES`.
#[repr(C, packed)]
struct Thumbnail {
    which: u32,
    place: [i32; 4],
    part: [i32; 4],
    opacity: u8,
    is_visible: i32,
    only_client: i32,
}

/// `INPUT`, for the keyboard.
#[repr(C)]
struct Key {
    kind: u32,
    /// What the computer aligns the rest with, which is a union.
    gap: u32,
    code: u16,
    scan: u16,
    flags: u32,
    time: u32,
    extra: usize,
    rest: [u32; 2],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn CallNextHookEx(hook: usize, code: i32, first: usize, second: usize) -> isize;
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
    fn DefWindowProcW(window: usize, message: u32, first: usize, second: usize) -> isize;
    fn DestroyWindow(window: usize) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn GetDC(window: usize) -> usize;
    fn GetWindowRect(window: usize, area: *mut [i32; 4]) -> i32;
    fn IsWindowVisible(window: usize) -> i32;
    fn PeekMessageW(message: *mut Message, window: usize, from: u32, to: u32, how: u32) -> i32;
    fn RegisterClassW(class: *const Class) -> u16;
    fn RegisterHotKey(window: usize, id: i32, with: u32, key: u32) -> i32;
    fn ReleaseDC(window: usize, context: usize) -> i32;
    fn SendInput(count: u32, keys: *const Key, size: i32) -> u32;
    fn SetWindowPos(
        window: usize,
        after: usize,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        flags: u32,
    ) -> i32;
    fn SetWindowsHookExW(
        kind: i32,
        function: unsafe extern "system" fn(i32, usize, usize) -> isize,
        module: usize,
        thread: u32,
    ) -> usize;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn SetDIBitsToDevice(
        context: usize,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
        source_x: i32,
        source_y: i32,
        start: u32,
        lines: u32,
        bits: *const u32,
        info: *const [u32; 11],
        usage: u32,
    ) -> i32;
}

#[link(name = "dwmapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DwmDefWindowProc(
        window: usize,
        message: u32,
        first: usize,
        second: usize,
        result: *mut isize,
    ) -> i32;
    fn DwmEnableBlurBehindWindow(window: usize, blur: *const Blur) -> i32;
    fn DwmExtendFrameIntoClientArea(window: usize, margins: *const [i32; 4]) -> i32;
    fn DwmFlush() -> i32;
    fn DwmGetCompositionTimingInfo(window: usize, info: *mut [u32; 73]) -> i32;
    fn DwmGetWindowAttribute(window: usize, which: u32, value: *mut i32, size: u32) -> i32;
    fn DwmIsCompositionEnabled(enabled: *mut i32) -> i32;
    fn DwmQueryThumbnailSourceSize(thumbnail: usize, size: *mut [i32; 2]) -> i32;
    fn DwmRegisterThumbnail(target: usize, source: usize, thumbnail: *mut usize) -> i32;
    fn DwmSetWindowAttribute(window: usize, which: u32, value: *const u32, size: u32) -> i32;
    fn DwmUnregisterThumbnail(thumbnail: usize) -> i32;
    fn DwmUpdateThumbnailProperties(thumbnail: usize, properties: *const Thumbnail) -> i32;
}

const INVALID: i32 = 0x8007_0057_u32 as i32;
const NO_WINDOW: i32 = 0x8007_0006_u32 as i32;
const CLOAK: u32 = 13;
const CLOAKED: u32 = 14;
const TITLE_COLOR: u32 = 35;

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn procedure(
    window: usize,
    message: u32,
    first: usize,
    second: usize,
) -> isize {
    const CALCULATE: u32 = 0x83;
    const ERASE: u32 = 0x14;
    // SAFETY: they are those that it has received.
    unsafe {
        let mut result = 0;
        if DwmDefWindowProc(window, message, first, second, &mut result) != 0 {
            return result;
        }
        match message {
            // Everything is client area, as in the programs that draw their own title.
            CALCULATE if first != 0 => 0,
            ERASE => 1,
            _ => DefWindowProcW(window, message, first, second),
        }
    }
}

const POPUP: u32 = 0x8000_0000;
const OVERLAPPED: u32 = 0x00CF_0000;
const VISIBLE: u32 = 0x1000_0000;
/// In front of the others, and without taking the keyboard.
const TOPMOST: u32 = 8 | 0x0800_0000;

fn open(style: u32, [x, y, width, height]: [i32; 4]) -> usize {
    let (class, title) = (wide("composition"), wide("Composition"));
    // SAFETY: the texts last as long as the calls. Registering it again does nothing.
    unsafe {
        RegisterClassW(&Class {
            style: 0,
            procedure,
            extra: [0; 2],
            handles: [0; 4],
            menu: 0,
            name: class.as_ptr(),
        });
        let (class, title) = (class.as_ptr(), title.as_ptr());
        let window = CreateWindowExW(
            TOPMOST,
            class,
            title,
            style | VISIBLE,
            x,
            y,
            width,
            height,
            0,
            0,
            0,
            0,
        );
        // When it is created it is asked for its client area without saying that it can change it: it
        // has to ask for its frame to be measured again, as in Windows.
        const ONLY_FRAME: u32 = 0x37;
        SetWindowPos(window, 0, 0, 0, 0, 0, ONLY_FRAME);
        window
    }
}

/// Fills a part of the client area with a color that carries its opacity.
fn fill(window: usize, [x, y, width, height]: [i32; 4], color: u32) {
    let pixels = vec![color; (width * height) as usize];
    let header = [
        40,
        width as u32,
        -height as u32,
        1 | 32 << 16,
        0,
        0,
        0,
        0,
        0,
        0,
        0,
    ];
    // SAFETY: there are as many pixels as it says.
    unsafe {
        let context = GetDC(window);
        let (width, height) = (width as u32, height as u32);
        let bits = pixels.as_ptr();
        SetDIBitsToDevice(
            context, x, y, width, height, 0, 0, 0, height, bits, &header, 0,
        );
        ReleaseDC(window, context);
    }
}

fn attend(time: Duration) -> Vec<(u32, usize)> {
    let (start, mut message, mut all) = (Instant::now(), Message::default(), Vec::new());
    while start.elapsed() < time {
        // SAFETY: the pointer is valid during the calls.
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
                all.push((message.kind, message.rest[0]));
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    all
}

fn attribute<const N: usize>(window: usize, which: u32) -> (i32, [i32; N]) {
    let mut value = [0; N];
    // SAFETY: the size is that of the value.
    let done = unsafe { DwmGetWindowAttribute(window, which, value.as_mut_ptr(), 4 * N as u32) };
    (done, value)
}

fn set(window: usize, which: u32, value: u32) -> i32 {
    // SAFETY: the pointer is valid during the call.
    unsafe { DwmSetWindowAttribute(window, which, &value, 4) }
}

/// A 64-bit number of `DWM_TIMING_INFO`, by its offset.
fn long(info: &[u32; 73], at: usize) -> u64 {
    info[at / 4] as u64 | (info[at / 4 + 1] as u64) << 32
}

fn pace() {
    let mut enabled = 0;
    let mut info = [0; 73];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        check(
            "there is composition",
            (DwmIsCompositionEnabled(&mut enabled), enabled),
            (0, 1),
        );
        check(
            "a wrong size",
            DwmGetCompositionTimingInfo(0, &mut info),
            INVALID,
        );
        info[0] = 292;
        check(
            "the pace of a window",
            DwmGetCompositionTimingInfo(1, &mut info),
            INVALID,
        );
        check("the pace", DwmGetCompositionTimingInfo(0, &mut info), 0);
        check("renewals per second", [info[1], info[2]], [60, 1]);
        let period = long(&info, 12);
        check("the period", (166_000..167_000).contains(&period), true);
        let (renewal, before) = (long(&info, 28), long(&info, 36));
        check("they agree", renewal, before * period);
        const TIMES: u32 = 60;
        let start = Instant::now();
        let all = (0..TIMES).all(|_| DwmFlush() == 0);
        let took = start.elapsed().as_millis();
        check("waiting for it", all, true);
        println!("{TIMES} renewals in {took} ms");
        // It cannot be faster than the clock. A busy computer can be slower.
        check("a second", (950..2500).contains(&took), true);
        info[0] = 292;
        DwmGetCompositionTimingInfo(0, &mut info);
        check("they are counted", long(&info, 36) - before >= 58, true);
    }
}

fn answers() {
    let window = open(OVERLAPPED, [100, 100, 400, 300]);
    let mut whole = [0; 4];
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        GetWindowRect(window, &mut whole);
        let [left, top, right, bottom] = whole;
        let seen = [left + 7, top, right - 7, bottom - 7];
        check("the frame that is seen", attribute(window, 9), (0, seen));
        check("it has a frame", attribute(window, 1), (0, [1]));
        let (done, [left, top, right, bottom]) = attribute(window, 5);
        check(
            "the buttons",
            (done, right > left && bottom > top && right <= 400),
            (0, true),
        );
        check(
            "without margins",
            DwmExtendFrameIntoClientArea(window, null_mut()),
            INVALID,
        );
        check(
            "no window",
            DwmExtendFrameIntoClientArea(1, &[0; 4]),
            NO_WINDOW,
        );

        // The button is only there while the frame reaches it.
        let middle = (whole[0] + right - 20, whole[1] + (top + bottom) / 2);
        let place = (middle.1 as usize) << 16 | middle.0 as usize;
        let mut zone = 0;
        let mut hit = || {
            zone = 0;
            (DwmDefWindowProc(window, 0x84, 0, place, &mut zone), zone)
        };
        check("without the frame behind", hit(), (0, 0));
        check(
            "extending it",
            DwmExtendFrameIntoClientArea(window, &[0, 0, 40, 0]),
            0,
        );
        check("the close button", hit(), (1, 20));
        check(
            "taking it away",
            DwmExtendFrameIntoClientArea(window, &[0; 4]),
            0,
        );
        check("without it again", hit(), (0, 0));

        check("not cloaked", attribute(window, CLOAKED), (0, [0]));
        check("cloaking it", set(window, CLOAK, 1), 0);
        check("cloaked", attribute(window, CLOAKED), (0, [1]));
        check("it does not know it", IsWindowVisible(window), 1);
        check("uncloaking it", set(window, CLOAK, 0), 0);
        check("not any more", attribute(window, CLOAKED), (0, [0]));
        check("without animations", set(window, 3, 1), 0);
        check("without mica", set(window, 38, 2), INVALID);
        check("what does not exist", set(window, 99, 1), INVALID);

        let other = open(POPUP, [600, 100, 320, 200]);
        let (mut id, mut size) = (7, [0; 2]);
        check(
            "of itself",
            DwmRegisterThumbnail(window, window, &mut id),
            INVALID,
        );
        check(
            "of nothing",
            DwmRegisterThumbnail(window, 1, &mut id),
            INVALID,
        );
        check(
            "a thumbnail",
            DwmRegisterThumbnail(window, other, &mut id),
            0,
        );
        check(
            "its size",
            (DwmQueryThumbnailSourceSize(id, &mut size), size),
            (0, [320, 200]),
        );
        check("it goes away", DwmUnregisterThumbnail(id), 0);
        check("only once", DwmUnregisterThumbnail(id), INVALID);
        check("another", DwmRegisterThumbnail(window, other, &mut id), 0);
        DestroyWindow(other);
        check(
            "with its window",
            DwmQueryThumbnailSourceSize(id, &mut size),
            INVALID,
        );
        DestroyWindow(window);
    }
}

const GREEN: u32 = 0xFF00_C000;
const RED: u32 = 0xFFC0_0000;
const BLUE: u32 = 0xFF00_00C0;
/// Half opaque, with its color already multiplied.
const HALF_WHITE: u32 = 0x8080_8080;

/// What the picture `composition` of the test shows. Everything is flat colors: a wrong one is seen
/// at once.
fn show() {
    // Green below, and on top of it one that lets it be seen: with nothing, half white and red.
    let below = open(POPUP, [0, 0, 400, 300]);
    fill(below, [0, 0, 400, 300], GREEN);
    let clear = open(POPUP, [50, 50, 300, 200]);
    let blur = Blur {
        flags: 1,
        is_enabled: 1,
        region: 0,
        is_maximized: 0,
    };
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        check("a clear window", DwmEnableBlurBehindWindow(clear, &blur), 0);
        fill(clear, [0, 0, 100, 200], 0);
        fill(clear, [100, 0, 100, 200], HALF_WHITE);
        fill(clear, [200, 0, 100, 200], RED);

        // The frame behind the top 40 points, of a color that is not the usual one.
        let framed = open(OVERLAPPED, [420, 0, 300, 300]);
        check("a color", set(framed, TITLE_COLOR, 0x00C0_00C0), 0);
        check(
            "its frame",
            DwmExtendFrameIntoClientArea(framed, &[0, 0, 40, 0]),
            0,
        );
        fill(framed, [0, 0, 300, 40], 0);
        fill(framed, [0, 40, 300, 260], BLUE);

        // One that is not seen, over the green.
        let cloaked = open(POPUP, [0, 250, 400, 50]);
        fill(cloaked, [0, 0, 400, 50], RED);
        check("a cloaked window", set(cloaked, CLOAK, 1), 0);

        // And one that shows another: half red and half blue, which changes afterwards.
        let source = open(POPUP, [0, 320, 400, 200]);
        fill(source, [0, 0, 200, 200], RED);
        fill(source, [200, 0, 200, 200], BLUE);
        let target = open(POPUP, [420, 320, 300, 200]);
        fill(target, [0, 0, 300, 200], BLUE);
        let mut id = 0;
        check(
            "a thumbnail",
            DwmRegisterThumbnail(target, source, &mut id),
            0,
        );
        let look = Thumbnail {
            which: 1 | 8,
            place: [50, 50, 250, 150],
            part: [0; 4],
            opacity: 0,
            is_visible: 1,
            only_client: 0,
        };
        check("where it goes", DwmUpdateThumbnailProperties(id, &look), 0);
        fill(source, [200, 0, 200, 200], GREEN);
        // Behind everything, its thumbnail is still there.
        SetWindowPos(source, 1, 0, 0, 0, 0, 0x13);
        attend(Duration::from_millis(500));
        DwmFlush();
        println!("composition: {} wrong, shown", WRONG.load(SeqCst));
        attend(Duration::from_secs(20));
    }
}

static SEEN: AtomicU32 = AtomicU32::new(0);

unsafe extern "system" fn watch(code: i32, first: usize, second: usize) -> isize {
    const DELETE: u32 = 0x2E;
    // SAFETY: with a code that is not negative there is a `KBDLLHOOKSTRUCT`.
    unsafe {
        if code >= 0 && *(second as *const u32) == DELETE {
            SEEN.fetch_add(1, SeqCst);
        }
        CallNextHookEx(0, code, first, second)
    }
}

/// The test presses Ctrl+Alt+Del when it is told to, and closes what comes up.
fn attention() {
    const LOW_KEYBOARD: i32 = 13;
    const HOT_KEY: u32 = 0x312;
    const CONTROL_ALT: u32 = 3;
    const DELETE: u16 = 0x2E;
    let count = |all: Vec<(u32, usize)>| all.iter().filter(|one| one.0 == HOT_KEY).count();
    // SAFETY: the function lasts as long as the program.
    unsafe {
        check(
            "a hook",
            SetWindowsHookExW(LOW_KEYBOARD, watch, 0, 0) != 0,
            true,
        );
        check(
            "a hot key",
            RegisterHotKey(0, 1, CONTROL_ALT, DELETE as u32),
            1,
        );
        // A pretended one is a key like the others: it does not open anything of the system.
        let keys = [0x11, 0x12, DELETE];
        let press = |code: u16, flags: u32| Key {
            kind: 1,
            gap: 0,
            code,
            scan: 0,
            flags,
            time: 0,
            extra: 0,
            rest: [0; 2],
        };
        let down = keys.iter().map(|&code| press(code, 0));
        let all: Vec<Key> = down
            .chain(keys.iter().rev().map(|&code| press(code, 2)))
            .collect();
        // From another thread: the hook of whoever pretends it is not asked, because it is waiting.
        let sent = std::thread::spawn(move || SendInput(6, all.as_ptr(), size_of::<Key>() as i32));
        check("it is a hot key", count(attend(Duration::from_secs(2))), 1);
        check("pretending it", sent.join().unwrap_or(0), 6);
        check("the hook sees it", SEEN.swap(0, SeqCst), 2);
        println!("attention: press it");
        check(
            "nobody gets the real one",
            count(attend(Duration::from_secs(25))),
            0,
        );
        check("nor the hook", SEEN.load(SeqCst), 0);
    }
    println!("attention: {} wrong", WRONG.load(SeqCst));
}

fn main() -> ExitCode {
    match env::args().nth(1).as_deref() {
        Some("show") => show(),
        Some("attention") => attention(),
        _ => {
            pace();
            answers();
            println!("composition: {} wrong", WRONG.load(SeqCst));
        }
    }
    ExitCode::from((WRONG.load(SeqCst) != 0) as u8)
}
