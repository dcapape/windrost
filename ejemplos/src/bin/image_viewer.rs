//! Test of `viewer.exe`. Only on windrost: it opens the pictures with what opens them there, and
//! changes the languages of the user.
//!
//! It makes a folder with a picture, two animations and a video, goes through them with the arrows, and
//! looks at the window to see which colors there are.

use std::io;
use std::mem::transmute;
use std::process::Command;
use std::sync::mpsc::channel;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{ClientToScreen, GetDC, GetPixel, ReleaseDC};
use windows::Win32::Media::MediaFoundation::{IMFPMediaPlayer, MFP_MEDIAPLAYER_STATE_STOPPED};
use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress, LoadLibraryW};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HRESULT, Interface, PCWSTR, s, w};

const VIEWER: &str = r"C:\Windows\System32\viewer.exe";
const FOLDER: &str = r"C:\Temp\Viewer";
const MOVING_GIF: &[u8] = include_bytes!("../../pictures/moving.gif");
const MOVING_PNG: &[u8] = include_bytes!("../../pictures/moving.png");
const VIDEO: &[u8] = include_bytes!("../../videos/h264.mp4");

const RED: [u8; 3] = [255, 0, 0];
const GREEN: [u8; 3] = [0, 255, 0];
const BLUE: [u8; 3] = [0, 0, 255];
const WHITE: [u8; 3] = [255; 3];

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: usize,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> isize;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// A photo of 2000 by 1500 in which each color says where it is.
fn photo() -> Vec<u8> {
    const WIDTH: u32 = 2000;
    const HEIGHT: u32 = 1500;
    let size = WIDTH * HEIGHT * 3;
    let mut file = b"BM".to_vec();
    file.extend(
        [54 + size, 0, 54, 40, WIDTH]
            .into_iter()
            .flat_map(u32::to_le_bytes),
    );
    // From top to bottom, and with 24 bits.
    file.extend((-(HEIGHT as i32)).to_le_bytes());
    file.extend([1, 0, 24, 0]);
    file.extend([0, size, 0, 0, 0, 0].into_iter().flat_map(u32::to_le_bytes));
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            file.extend([128, (y * 255 / HEIGHT) as u8, (x * 255 / WIDTH) as u8]);
        }
    }
    file
}

fn near(one: [u8; 3], other: [u8; 3], most: u8) -> bool {
    one.iter().zip(other).all(|(a, b)| a.abs_diff(b) <= most)
}

struct Viewer(HWND);

// SAFETY of this block: calls with texts and structures that are there while they last.
impl Viewer {
    fn find() -> io::Result<Self> {
        let window = wait("the window", || unsafe {
            FindWindowW(w!("WindrostViewer"), PCWSTR::null()).ok()
        })?;
        Ok(Self(window))
    }

    fn title(&self) -> String {
        let mut text = [0; 256];
        let size = unsafe { GetWindowTextW(self.0, &mut text) };
        String::from_utf16_lossy(&text[..size as usize])
    }

    fn wait_title(&self, start: &str) -> io::Result<String> {
        wait(start, || {
            Some(self.title()).filter(|title| title.starts_with(start))
        })
    }

    fn press(&self, key: Key) {
        let _ = unsafe { PostMessageW(Some(self.0), WM_KEYDOWN, WPARAM(key as usize), LPARAM(1)) };
    }

    /// The size of the inside.
    fn size(&self) -> (i32, i32) {
        let mut area = RECT::default();
        let _ = unsafe { GetClientRect(self.0, &mut area) };
        (area.right, area.bottom)
    }

    fn on_screen(&self, (x, y): (i32, i32)) -> POINT {
        let mut point = POINT { x, y };
        let _ = unsafe { ClientToScreen(self.0, &mut point) };
        point
    }

    /// The color that there is on the screen.
    fn color(&self, at: (i32, i32)) -> [u8; 3] {
        let point = self.on_screen(at);
        unsafe {
            let context = GetDC(None);
            let [red, green, blue, _] = GetPixel(context, point.x, point.y).0.to_le_bytes();
            ReleaseDC(None, context);
            [red, green, blue]
        }
    }

    fn wait_color(&self, what: &str, at: (i32, i32), color: [u8; 3]) -> io::Result<()> {
        wait(what, || near(self.color(at), color, 40).then_some(()))
    }

    /// Turns the wheel with the pointer there.
    fn wheel(&self, at: (i32, i32), steps: i32) {
        let point = self.on_screen(at);
        let place = LPARAM((point.y as isize) << 16 | point.x as isize);
        unsafe {
            let _ = SetCursorPos(point.x, point.y);
            for _ in 0..steps.abs() {
                let turn = WPARAM(((steps.signum() * 120) as i16 as u16 as usize) << 16);
                let _ = PostMessageW(Some(self.0), WM_MOUSEWHEEL, turn, place);
            }
        }
    }

    fn close(self) -> io::Result<()> {
        let _ = unsafe { PostMessageW(Some(self.0), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        wait("the end", || {
            (!unsafe { IsWindow(Some(self.0)) }.as_bool()).then_some(())
        })
    }
}

type Key = u16;
const LEFT: Key = 0x25;
const RIGHT: Key = 0x27;
const END: Key = 0x23;
const HOME: Key = 0x24;
const SPACE: Key = 0x20;
const ZERO: Key = 0x30;
const T: Key = 0x54;

fn wait<T>(what: &str, mut is_done: impl FnMut() -> Option<T>) -> io::Result<T> {
    const MOST: Duration = Duration::from_secs(15);
    let start = Instant::now();
    while start.elapsed() < MOST {
        if let Some(done) = is_done() {
            return Ok(done);
        }
        sleep(Duration::from_millis(10));
    }
    Err(io::Error::other(format!("it does not come: {what}")))
}

/// Without a file, with each language first.
fn languages() -> io::Result<()> {
    // SAFETY: that is how the function of windrost is, and the names end in two nulls.
    let choose: extern "system" fn(*const u16) -> i32 = unsafe {
        let library = GetModuleHandleW(w!("kernel32.dll"))?;
        let found = GetProcAddress(library, s!("MiosSetUserLanguages"));
        transmute(found.ok_or(io::Error::other("this is not windrost"))?)
    };
    // The last one is how it was.
    for (language, names) in [("English", "en-US\0es-ES\0"), ("Spanish", "es-ES\0en-US\0")] {
        assert!(choose(wide(names).as_ptr()) != 0);
        let mut program = Command::new(VIEWER).spawn()?;
        let viewer = Viewer::find()?;
        println!(
            "{language}: {}",
            wait("a title", || {
                Some(viewer.title()).filter(|title| !title.is_empty())
            })?
        );
        println!("empty in {language}");
        sleep(Duration::from_secs(2));
        viewer.close()?;
        program.wait()?;
    }
    Ok(())
}

fn middle(viewer: &Viewer) -> (i32, i32) {
    let (width, height) = viewer.size();
    (width / 2, height / 2)
}

/// Each color at its time, and again from the start.
fn animation(viewer: &Viewer, name: &str) -> io::Result<()> {
    viewer.wait_title(name)?;
    let middle = middle(viewer);
    for (what, color) in [
        ("red", RED),
        ("green", GREEN),
        ("blue", BLUE),
        ("red again", RED),
    ] {
        viewer.wait_color(what, middle, color)?;
    }
    // The last frame is only the part that changes: in it, the white square is at the right.
    let square = (middle.0 - 10, middle.1 - 50);
    wait("the square", || {
        (near(viewer.color(square), WHITE, 40) && near(viewer.color(middle), BLUE, 40))
            .then_some(())
    })?;
    println!("{name} moves");
    viewer.press(SPACE);
    sleep(Duration::from_millis(300));
    let before = viewer.color(middle);
    let is_still = (0..20).all(|_| {
        sleep(Duration::from_millis(100));
        viewer.color(middle) == before
    });
    println!("{name} stops: {is_still}");
    viewer.press(SPACE);
    Ok(())
}

fn zoom(viewer: &Viewer) -> io::Result<()> {
    let (width, height) = viewer.size();
    let at = (width * 2 / 5, height * 3 / 5);
    viewer.wait_title("1.bmp · 1/4 · ")?;
    sleep(Duration::from_millis(500));
    let (before, other_before) = (viewer.color(at), viewer.color((at.0 + 150, at.1)));
    let title = viewer.title();
    viewer.wheel(at, 8);
    wait("the zoom", || (viewer.title() != title).then_some(()))?;
    sleep(Duration::from_secs(1));
    let (after, other_after) = (viewer.color(at), viewer.color((at.0 + 150, at.1)));
    println!("under the pointer it stays: {}", near(before, after, 3));
    // The rest moves away: from the same place, less distance in the picture.
    let distance = |one: [u8; 3], other: [u8; 3]| i32::from(other[0]) - i32::from(one[0]);
    let (near_it, far) = (distance(after, other_after), distance(before, other_before));
    println!("it is larger: {}", near_it > 0 && near_it * 3 < far);
    println!("zoomed");
    sleep(Duration::from_secs(2));
    viewer.press(ZERO);
    wait("all of it again", || {
        (viewer.title() == title).then_some(())
    })?;
    println!("whole again");
    Ok(())
}

fn themes(viewer: &Viewer) -> io::Result<()> {
    let corner = (2, 2);
    let light = viewer.color(corner);
    viewer.press(T);
    wait("the other one", || {
        (!near(viewer.color(corner), light, 60)).then_some(())
    })?;
    let dark = viewer.color(corner);
    println!("light: {}, dark: {}", light[0] > 200, dark[0] < 60);
    println!("in the dark");
    sleep(Duration::from_secs(2));
    viewer.press(T);
    viewer.wait_color("the first one", corner, light)
}

fn video(viewer: &Viewer) -> io::Result<()> {
    viewer.wait_title("10.mp4 · 4/4")?;
    let (width, height) = viewer.size();
    let sides = [(width / 4, height / 2), (width * 3 / 4, height / 2)];
    viewer.wait_color("red on the left", sides[0], RED)?;
    println!(
        "blue on the right: {}",
        near(viewer.color(sides[1]), BLUE, 40)
    );
    viewer.wait_color("green on the left", sides[0], GREEN)?;
    println!("the video plays");
    // Stopped, the image is the same one and it can also be zoomed.
    viewer.press(SPACE);
    sleep(Duration::from_millis(1500));
    println!(
        "the video stops: {}",
        near(viewer.color(sides[0]), GREEN, 40)
    );
    println!("video stopped");
    sleep(Duration::from_secs(2));
    viewer.wheel(sides[1], 6);
    viewer.wait_color("only the right side", (width / 3, height / 2), WHITE)?;
    println!("the video zooms");
    Ok(())
}

/// Closes a video at the same time as it starts, before its threads have noticed. Many times,
/// because it depends on who gets there first.
fn close_at_once() -> io::Result<()> {
    const TIMES: usize = 40;
    type Create = unsafe extern "system" fn(
        *const u16,
        i32,
        i32,
        *const u8,
        HWND,
        *mut *mut std::ffi::c_void,
    ) -> HRESULT;
    let (done, closed) = channel();
    std::thread::spawn(move || {
        let own = || -> io::Result<()> {
            let path = wide(&format!(r"{FOLDER}\10.mp4"));
            // SAFETY: calls with what each one asks for, which lasts until they end.
            unsafe {
                let library = LoadLibraryW(w!("mfplay.dll"))?;
                let found = GetProcAddress(library, s!("MFPCreateMediaPlayer"));
                let create: Create = transmute(found.ok_or(io::Error::other("no player"))?);
                // It is never shown.
                let window = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("STATIC"),
                    None,
                    WS_POPUP,
                    0,
                    0,
                    320,
                    240,
                    None,
                    None,
                    None,
                    None,
                )?;
                for _ in 0..TIMES {
                    const ANY_THREAD: i32 = 1;
                    let mut player = std::ptr::null_mut();
                    let nobody = std::ptr::null();
                    create(path.as_ptr(), 0, ANY_THREAD, nobody, window, &mut player).ok()?;
                    let player = IMFPMediaPlayer::from_raw(player);
                    wait("the video to close", || {
                        (player.GetState().ok()? == MFP_MEDIAPLAYER_STATE_STOPPED).then_some(())
                    })?;
                    player.Play()?;
                    player.Shutdown()?;
                }
                DestroyWindow(window)?;
            }
            Ok(())
        };
        let _ = done.send(own());
    });
    closed
        .recv_timeout(Duration::from_secs(90))
        .map_err(|_| io::Error::other("a video that has just started does not close"))??;
    println!("closed when starting: {TIMES} times");
    Ok(())
}

/// From the video to another one and back, with a different wait each time.
fn hurry(viewer: &Viewer) -> io::Result<()> {
    const TIMES: u64 = 20;
    for time in 0..TIMES {
        viewer.press(END);
        sleep(Duration::from_millis(time * 15));
        viewer.press(HOME);
        // The title of the previous one may still be there: with the zoom it is already seen.
        viewer.wait_title("1.bmp · 1/4 · ")?;
    }
    println!("in a hurry: {TIMES} times");
    Ok(())
}

fn run() -> io::Result<()> {
    languages()?;
    std::fs::create_dir_all(FOLDER)?;
    let photo = photo();
    let files: [(&str, &[u8]); 6] = [
        ("1.bmp", &photo),
        ("2.gif", MOVING_GIF),
        ("3.png", MOVING_PNG),
        ("10.mp4", VIDEO),
        ("notes.txt", b"This is not seen"),
        ("bad.data", b"Nor this"),
    ];
    for (name, data) in files {
        std::fs::write(format!(r"{FOLDER}\{name}"), data)?;
    }
    close_at_once()?;
    // As the double click.
    let path = wide(&format!(r"{FOLDER}\1.bmp"));
    let nothing = std::ptr::null();
    // SAFETY: the path ends in a null.
    let opened = unsafe { ShellExecuteW(0, nothing, path.as_ptr(), nothing, nothing, 1) };
    println!("it is opened: {}", opened > 32);
    let viewer = Viewer::find()?;
    zoom(&viewer)?;
    themes(&viewer)?;
    viewer.press(RIGHT);
    animation(&viewer, "2.gif · 2/4")?;
    viewer.press(RIGHT);
    animation(&viewer, "3.png · 3/4")?;
    viewer.press(RIGHT);
    video(&viewer)?;
    viewer.press(RIGHT);
    viewer.wait_title("1.bmp · 1/4")?;
    println!("after the last one, the first one");
    viewer.press(LEFT);
    viewer.wait_title("10.mp4 · 4/4")?;
    viewer.press(HOME);
    viewer.wait_title("1.bmp · 1/4")?;
    hurry(&viewer)?;
    viewer.press(END);
    viewer.wait_title("10.mp4 · 4/4")?;
    std::fs::remove_file(format!(r"{FOLDER}\3.png"))?;
    viewer.press(LEFT);
    println!(
        "without the one deleted: {}",
        viewer.wait_title("2.gif · 2/3").is_ok()
    );
    std::fs::write(format!(r"{FOLDER}\2a.png"), b"This is not a picture")?;
    viewer.press(RIGHT);
    viewer.wait_title("2a.png · 3/4")?;
    println!("a broken one");
    sleep(Duration::from_secs(2));
    println!("it goes on: {}", !viewer.title().is_empty());
    viewer.close()?;
    println!("viewer closed");
    Ok(())
}

fn main() {
    if let Err(error) = run() {
        println!("failed: {error}");
        std::process::exit(1);
    }
}
