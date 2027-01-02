//! What a program sees of the fingers on a touch screen, and the on-screen keyboard. Who puts the
//! fingers is `cargo xtask test touch-screen` and, with the argument `i2c`, the kernel itself
//! (`kernel/src/touch_screen/tests.rs`).

#[path = "../limited.rs"]
mod limited;
#[path = "../question.rs"]
mod question;

use std::error::Error;
use std::io::{Write, stdout};
use std::process::Command;
use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::thread::sleep;
use std::time::{Duration, Instant};
use std::{env, fs, io};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const KEYBOARD: &str = r"C:\Windows\System32\osk.exe";
const CORNER: (i32, i32) = (100, 40);

#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(usize, u32, usize, isize) -> isize,
    extra: [i32; 2],
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu: *const u16,
    name: *const u16,
}

#[repr(C)]
#[derive(Default)]
struct Message {
    window: usize,
    message: u32,
    w: usize,
    l: isize,
    time: u32,
    point: [i32; 2],
}

#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(class: *const Class) -> u16;
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: usize,
        menu: usize,
        module: usize,
        data: usize,
    ) -> usize;
    fn DefWindowProcW(window: usize, message: u32, w: usize, l: isize) -> isize;
    fn PeekMessageW(message: *mut Message, window: usize, first: u32, last: u32, how: u32) -> i32;
    fn TranslateMessage(message: *const Message) -> i32;
    fn DispatchMessageW(message: *const Message) -> isize;
    fn SetForegroundWindow(window: usize) -> i32;
    fn GetForegroundWindow() -> usize;
    fn SetFocus(window: usize) -> usize;
    fn GetFocus() -> usize;
    fn GetWindowTextW(window: usize, target: *mut u16, size: i32) -> i32;
    fn SetWindowTextW(window: usize, text: *const u16) -> i32;
    fn FindWindowW(class: *const u16, title: *const u16) -> usize;
    fn GetWindowRect(window: usize, area: *mut [i32; 4]) -> i32;
    fn GetSystemMetrics(which: i32) -> i32;
    fn GetPointerDevices(count: *mut u32, target: usize) -> i32;
    fn GetPointerInfo(number: u32, target: *mut PointerInformation) -> i32;
    fn GetPointerFrameInfo(number: u32, count: *mut u32, target: usize) -> i32;
    fn GetWindowThreadProcessId(window: usize, process: *mut u32) -> u32;
    fn PostMessageW(window: usize, message: u32, w: usize, l: isize) -> i32;
    fn SendInput(count: u32, inputs: *const [u64; 5], size: i32) -> u32;
    fn RegisterTouchWindow(window: usize, flags: u32) -> i32;
    fn UnregisterTouchWindow(window: usize) -> i32;
    fn GetTouchInputInfo(handle: isize, count: u32, target: *mut TouchInput, size: i32) -> i32;
    fn CloseTouchInputHandle(handle: isize) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FreeConsole() -> i32;
    fn OpenProcess(access: u32, inherit: i32, process: u32) -> usize;
}

#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        window: usize,
        verb: *const u16,
        file: *const u16,
        arguments: *const u16,
        folder: *const u16,
        show: i32,
    ) -> usize;
}

/// `POINTER_INFO`.
#[repr(C)]
#[derive(Default)]
struct PointerInformation {
    kind: u32,
    number: u32,
    frame: u32,
    flags: u32,
    handles: [usize; 2],
    place: [i32; 2],
    others: [i32; 6],
    time: u32,
    rest: [u32; 3],
    counter: u64,
    change: u64,
}

/// `TOUCHINPUT`.
#[repr(C)]
#[derive(Default)]
struct TouchInput {
    place: [i32; 2],
    source: usize,
    number: u32,
    flags: u32,
    mask: u32,
    time: u32,
    extra: usize,
    size: [u32; 2],
}

/// What the window does with the fingers: leave them as a mouse, or attend them as one of the two ways
/// that there are.
static WAY: AtomicU32 = AtomicU32::new(AS_A_MOUSE);
const AS_A_MOUSE: u32 = 0;
const AS_POINTERS: u32 = 1;
const AS_TOUCHES: u32 = 2;

/// What one of the messages of a finger says, with what the functions say about it.
fn pointer(message: u32, w: usize, l: isize) -> Option<String> {
    const TOUCH: u32 = 2;
    const PRIMARY: u32 = 0x2000;
    let what = match message {
        0x245 => "mueve",
        0x246 => "baja",
        0x247 => "sube",
        _ => return None,
    };
    let number = w as u32 & 0xFFFF;
    let (mut information, mut count) = (PointerInformation::default(), 0);
    unsafe {
        if GetPointerInfo(number, &mut information) == 0 {
            return Some(format!("{what} sin datos"));
        }
        GetPointerFrameInfo(number, &mut count, 0);
    }
    let [x, y] = information.place;
    let is_right = information.kind == TOUCH
        && information.number == number
        && (x, y) == (l as i16 as i32, (l >> 16) as i16 as i32);
    let first = match information.flags & PRIMARY {
        0 => "",
        _ => " primero",
    };
    Some(match is_right {
        true => format!("{what} {x},{y} de {count}{first}"),
        false => format!("{what} mal"),
    })
}

/// And what `WM_TOUCH` brings.
fn touches(w: usize, l: isize) -> String {
    let mut all: Vec<TouchInput> = (0..w & 0xFFFF).map(|_| TouchInput::default()).collect();
    let size = size_of::<TouchInput>() as i32;
    let done = unsafe { GetTouchInputInfo(l, all.len() as u32, all.as_mut_ptr(), size) };
    let closed = unsafe { CloseTouchInputHandle(l) };
    let all = all.iter().map(|one| {
        let what = match one.flags & 7 {
            1 => "sigue",
            2 => "toca",
            4 => "deja",
            _ => "otra cosa",
        };
        format!("{what} {},{}", one.place[0] / 100, one.place[1] / 100)
    });
    match (done, closed) {
        (0, _) | (_, 0) => "sin datos".into(),
        _ => all.collect::<Vec<_>>().join(" y "),
    }
}

static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

unsafe extern "system" fn procedure(window: usize, message: u32, w: usize, l: isize) -> isize {
    const CONTROL: usize = 8;
    let place = || {
        let (x, y) = (
            l as i16 as i32 + CORNER.0,
            (l >> 16) as i16 as i32 + CORNER.1,
        );
        format!("{x},{y}")
    };
    let wheel = (w >> 16) as i16;
    let way = WAY.load(Relaxed);
    if way == AS_POINTERS
        && let Some(text) = pointer(message, w, l)
    {
        SEEN.lock().unwrap().push(text);
        return 0;
    }
    let text = match message {
        0x240 if way == AS_TOUCHES => touches(w, l),
        0x201 => format!("pulsa {}", place()),
        0x202 => format!("suelta {}", place()),
        0x203 => format!("doble {}", place()),
        0x204 => format!("derecho {}", place()),
        0x20A if w & CONTROL != 0 => format!("amplía {wheel}"),
        0x20A => format!("rueda {wheel}"),
        _ => return unsafe { DefWindowProcW(window, message, w, l) },
    };
    SEEN.lock().unwrap().push(text);
    0
}

/// Attends the windows while that is not so. Returns whether it has come to be.
fn attend(longest: u64, mut is_done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(longest) {
        let mut message = Message::default();
        unsafe {
            while PeekMessageW(&mut message, 0, 0, 0, 1) != 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if is_done() {
            return true;
        }
        sleep(Duration::from_millis(5));
    }
    false
}

/// Asks for it and waits until nothing else arrives.
fn ask(what: &str) -> Vec<String> {
    SEEN.lock().unwrap().clear();
    println!("dedos: {what}.");
    let _ = stdout().flush();
    let (mut count, mut last) = (0, Instant::now());
    attend(60_000, || {
        let now = SEEN.lock().unwrap().len();
        if now != count {
            (count, last) = (now, Instant::now());
        }
        count != 0 && last.elapsed() > Duration::from_millis(1500)
    });
    std::mem::take(&mut SEEN.lock().unwrap())
}

/// All that the wheel has turned, which comes in several parts.
fn turned(seen: &[String], what: &str) -> i32 {
    let numbers = seen.iter().filter_map(|one| one.strip_prefix(what));
    numbers.filter_map(|by| by.trim().parse::<i32>().ok()).sum()
}

fn written(edit: usize) -> String {
    let mut text = [0; 256];
    let size = unsafe { GetWindowTextW(edit, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..size.max(0) as usize])
}

fn type_in(edit: usize, what: &str, wanted: &str) {
    unsafe { SetWindowTextW(edit, wide("").as_ptr()) };
    println!("teclas: {what}.");
    let _ = stdout().flush();
    attend(30_000, || written(edit) == wanted);
    // And nothing more.
    attend(700, || false);
    println!("{what}: {:?}", written(edit));
}

fn keyboard() -> usize {
    unsafe { FindWindowW(wide("OSKMainClass").as_ptr(), null()) }
}

/// As the desktop does it: on its own, `CreateProcess` refuses, as in Windows.
fn open_keyboard() -> Result {
    Command::new(r"C:\Windows\System32\cmd.exe")
        .args(["/c", "start", "", KEYBOARD])
        .status()?;
    Ok(())
}

/// The window, and its text box, which has the keyboard.
fn create((x, y): (i32, i32), (width, height): (i32, i32)) -> (usize, usize) {
    const POPUP_VISIBLE: u32 = 0x9000_0000;
    const DOUBLE_CLICKS: u32 = 8;
    const WHITE: usize = 6;
    const CHILD_VISIBLE_BORDER: u32 = 0x5080_0000;
    let class = wide("TouchTest");
    unsafe {
        RegisterClassW(&Class {
            style: DOUBLE_CLICKS,
            procedure,
            extra: [0; 2],
            instance: 0,
            icon: 0,
            cursor: 0,
            background: WHITE,
            menu: null(),
            name: class.as_ptr(),
        });
        let title = class.as_ptr();
        let window = CreateWindowExW(
            0,
            class.as_ptr(),
            title,
            POPUP_VISIBLE,
            x,
            y,
            width,
            height,
            0,
            0,
            0,
            0,
        );
        let edit = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            null(),
            CHILD_VISIBLE_BORDER,
            20,
            height - 40,
            700,
            26,
            window,
            0,
            0,
            0,
        );
        SetForegroundWindow(window);
        SetFocus(edit);
        (window, edit)
    }
}

fn main() -> Result {
    match env::args().nth(1).as_deref() {
        None => whole(),
        Some("user") => as_user(),
        Some("admin") => as_administrator(),
        Some(_) => inside_a_laptop(),
    }
}

/// Starts or stops the driver.
fn manage(what: &str) -> Result<bool> {
    let done = Command::new(r"C:\Windows\System32\sc.exe")
        .args([what, "TabletInputService"])
        .output()?;
    Ok(done.status.success())
}

fn whole() -> Result {
    // With only some programs, the services are not open until somebody asks them something. It is
    // already open if the system has had time.
    manage("start")?;
    let (window, edit) = create(CORNER, (800, 400));
    // The driver looks for the screen every two seconds.
    attend(6000, || false);

    println!("un toque: {:?}", ask("un toque"));
    println!("dos toques: {:?}", ask("dos toques"));
    println!("arrastrar: {:?}", ask("arrastrar"));
    println!("mantener: {:?}", ask("mantener"));
    println!("con dos: {:?}", ask("con dos"));
    println!("hacia arriba: {}", turned(&ask("hacia arriba"), "rueda"));
    println!("separar: {}", turned(&ask("separar"), "amplía"));

    let mut count = 0;
    let most = unsafe { GetSystemMetrics(95) };
    unsafe { GetPointerDevices(&mut count, 0) };
    println!("pantallas: {count}, de {most} dedos");
    WAY.store(AS_POINTERS, Relaxed);
    println!("punteros: {:?}", ask("punteros"));
    WAY.store(AS_TOUCHES, Relaxed);
    unsafe { RegisterTouchWindow(window, 0) };
    println!("táctil: {:?}", ask("táctil"));
    unsafe { UnregisterTouchWindow(window) };
    WAY.store(AS_A_MOUSE, Relaxed);

    // It is outside the kernel, but it has the level of the system: nobody can kill it, and an
    // administrator can stop it.
    let killed = Command::new(r"C:\Windows\System32\taskkill.exe")
        .args(["/f", "/im", "touchscreen.exe"])
        .output()?;
    println!("driver matado: {}", killed.status.success());
    println!("driver parado: {}", manage("stop")?);
    attend(3000, || false);
    println!("y abierto: {}", manage("start")?);
    attend(6000, || false);
    println!("tras abrirlo: {:?}", ask("tras abrirlo"));

    open_keyboard()?;
    println!("se abre: {}", attend(20_000, || keyboard() != 0));
    attend(1500, || false);
    let mut area = [0; 4];
    unsafe { GetWindowRect(keyboard(), &mut area) };
    println!("sitio: {area:?}");
    let is_ours = || unsafe { GetForegroundWindow() == window && GetFocus() == edit };
    println!("no quita el foco: {}", is_ours());
    type_in(edit, "hola", "hola");
    type_in(edit, "a la vez", "casa");
    type_in(edit, "mayúscula", "Ñu");
    type_in(edit, "tercera", "@a");
    type_in(edit, "acento", "é");
    println!("teclas: repetir.");
    attend(10_000, || written(edit).len() > 5);
    attend(1000, || false);
    println!("repetir: {}", written(edit).len() > 5);
    println!("sigue el foco: {}", is_ours());
    println!("teclas: cerrar.");
    println!("se cierra: {}", attend(20_000, || keyboard() == 0));
    open_keyboard()?;
    println!("se abre otra vez: {}", attend(20_000, || keyboard() != 0));
    open_keyboard()?;
    println!("y se cierra: {}", attend(20_000, || keyboard() == 0));
    println!("como usuario: {}", limited::run_as_user());
    Ok(())
}

fn report() -> Result<String> {
    Ok(format!(r"{}\touch-report.txt", env::var("USERPROFILE")?))
}

/// What a program without the rights of an administrator can do: nothing to the keyboard, and the
/// fingers can give others what it cannot.
fn as_user() -> Result {
    const ELEVATION_REQUIRED: i32 = 740;
    const LEFT_DOWN: u32 = 0x201;
    const WRITE_MEMORY: u32 = 0x20;
    let refused = Command::new(KEYBOARD).spawn();
    let refused = refused.err().and_then(|error| error.raw_os_error());
    println!("teclado a pelo: {}", refused == Some(ELEVATION_REQUIRED));
    open_keyboard()?;
    println!(
        "teclado del usuario: {}",
        attend(20_000, || keyboard() != 0)
    );
    let mut process = 0;
    let (is_told, opened) = unsafe {
        GetWindowThreadProcessId(keyboard(), &mut process);
        let is_told = PostMessageW(keyboard(), LEFT_DOWN, 1, 0) != 0;
        (is_told, OpenProcess(WRITE_MEMORY, 0, process))
    };
    println!("manda en el teclado: {}", is_told || opened != 0);

    question::watch();
    let report = report()?;
    _ = fs::remove_file(&report);
    let own = wide(&env::current_exe()?.display().to_string());
    let (verb, arguments) = (wide("runas"), wide("admin"));
    const HIDE: i32 = 0;
    const WORKS: usize = 32;
    let opened = unsafe {
        let (verb, arguments) = (verb.as_ptr(), arguments.as_ptr());
        ShellExecuteW(0, verb, own.as_ptr(), arguments, null(), HIDE)
    };
    println!("permitido con el dedo: {}", opened > WORKS);
    println!("nadie más ha contestado: {}", !question::is_broken());
    let says = |what: &str| fs::read_to_string(&report).is_ok_and(|text| text.starts_with(what));
    println!(
        "ventana de administrador: {}",
        attend(20_000, || says("lista"))
    );
    // That of a program that is like the others does not get there.
    const X_DOWN: [u64; 5] = [1, 0x58, 0, 0, 0];
    println!("escribe sin permiso: {}", unsafe {
        SendInput(1, &X_DOWN, 40)
    });
    println!("teclas: administrador.");
    stdout().flush()?;
    attend(40_000, || says("escrito"));
    println!("administrador: {}", fs::read_to_string(&report)?);
    _ = fs::remove_file(&report);
    println!("teclas: cerrar del todo.");
    stdout().flush()?;
    println!("cerrado: {}", attend(20_000, || keyboard() == 0));
    Ok(())
}

fn as_administrator() -> Result {
    // Its console has a window of its own, which would be in front.
    unsafe { FreeConsole() };
    let (window, edit) = create(CORNER, (800, 400));
    attend(2000, || false);
    unsafe {
        SetForegroundWindow(window);
        SetFocus(edit);
    }
    fs::write(report()?, "lista")?;
    attend(30_000, || written(edit) == "hola");
    attend(700, || false);
    let text = format!("escrito {:?}", written(edit));
    Ok(fs::write(report()?, text)?)
}

/// The fingers that the kernel makes up, over and over: one in the middle, and one at each side.
fn inside_a_laptop() -> Result {
    manage("start")?;
    let size = unsafe { [0, 1].map(|which| GetSystemMetrics(which)) };
    WAY.store(AS_POINTERS, Relaxed);
    create((0, 0), (size[0], size[1]));
    let is_at = |text: &str, quarters: i32| {
        let place = text.strip_prefix("baja ");
        let place = place.and_then(|text| text.split(' ').next()?.split_once(','));
        let place = place.and_then(|(x, y)| Some([x.parse().ok()?, y.parse().ok()?]));
        let wanted = [size[0] * quarters / 4, size[1] / 2];
        place.is_some_and(|place: [i32; 2]| (0..2).all(|at| (place[at] - wanted[at]).abs() <= 2))
    };
    let all = [2, 1, 3];
    let is_done = attend(20_000, || {
        let seen = SEEN.lock().unwrap();
        all.iter()
            .all(|&at| seen.iter().any(|text| is_at(text, at)))
    });
    let seen = SEEN.lock().unwrap();
    println!("dedos en el portátil: {:?}", &seen[..seen.len().min(8)]);
    match is_done {
        true => Ok(()),
        false => Err(io::Error::other("no llegan todos").into()),
    }
}
