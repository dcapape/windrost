//! `consent.exe`: asks the user whether a program can have the rights of an administrator. The
//! kernel opens it above all the others the first time that one of them wants them, and only lets
//! the keyboard and the mouse reach its windows: no program can answer for the user.
//!
//! What it does before and after asking is in `kernel32.dll` (see `elevation.rs`).

#![windows_subsystem = "windows"]

mod signature;

use ordenes::either;
use ordenes::line::{function, wide};
use ordenes::sign_in::{self, Answer, Why};
use std::ffi::{OsString, c_void};
use std::mem::ManuallyDrop;
use std::os::windows::ffi::OsStringExt;
use std::sync::Mutex;
use uac::policy::Policy;
use uac::task::{NO, Question, SHIELD, WARNING, YES};

// Only the one of windrost has it.
#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn MiosUseDarkColors(uses: i32) -> i32;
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
    fn DefWindowProcW(window: usize, message: u32, first: usize, second: usize) -> isize;
    fn DestroyWindow(window: usize) -> i32;
    fn GetSystemMetrics(index: i32) -> i32;
    fn RegisterClassW(class: *const Class) -> u16;
    fn SendMessageW(window: usize, message: u32, first: usize, second: usize) -> isize;
    fn SetLayeredWindowAttributes(window: usize, key: u32, alpha: u8, flags: u32) -> i32;
    fn UpdateWindow(window: usize) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetStockObject(which: i32) -> usize;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetDriveTypeW(root: *const u16) -> u32;
}

/// `WNDCLASSW`.
#[repr(C)]
struct Class {
    style: u32,
    procedure: unsafe extern "system" fn(usize, u32, usize, usize) -> isize,
    extra: [i32; 2],
    instance: usize,
    icon: usize,
    cursor: usize,
    background: usize,
    menu: *const u16,
    name: *const u16,
}

/// What goes over everything else while it is asked.
struct Dim(usize);

impl Dim {
    fn new() -> Self {
        const TOPMOST: u32 = 8;
        const TOOL: u32 = 0x80;
        const LAYERED: u32 = 0x8_0000;
        const NEVER_ACTIVE: u32 = 0x800_0000;
        const POPUP: u32 = 0x8000_0000;
        const BLACK: i32 = 4;
        const VIRTUAL_SCREEN: [i32; 4] = [76, 77, 78, 79];
        const BY_ALPHA: u32 = 2;
        const DARKNESS: u8 = 150;
        let name = wide("$$$Secure UAP Background Window");
        // SAFETY: the texts last as long as the calls. Registering it again does nothing.
        unsafe {
            RegisterClassW(&Class {
                style: 0,
                procedure: DefWindowProcW,
                extra: [0; 2],
                instance: 0,
                icon: 0,
                cursor: 0,
                background: GetStockObject(BLACK),
                menu: std::ptr::null(),
                name: name.as_ptr(),
            });
            let [x, y, width, height] = VIRTUAL_SCREEN.map(|index| GetSystemMetrics(index));
            let extended = TOPMOST | TOOL | LAYERED | NEVER_ACTIVE;
            let (class, title) = (name.as_ptr(), name.as_ptr());
            let window = CreateWindowExW(
                extended, class, title, POPUP, x, y, width, height, 0, 0, 0, 0,
            );
            SetLayeredWindowAttributes(window, 0, DARKNESS, BY_ALPHA);
            show(window);
            Self(window)
        }
    }
}

/// Shows it without giving it the keyboard.
fn show(window: usize) {
    const SHOW_WITHOUT_ACTIVATING: i32 = 4;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn ShowWindow(window: usize, how: i32) -> i32;
    }
    // SAFETY: if it is not valid, it fails.
    unsafe {
        ShowWindow(window, SHOW_WITHOUT_ACTIVATING);
        UpdateWindow(window);
    }
}

impl Drop for Dim {
    fn drop(&mut self) {
        // SAFETY: it belongs to this thread.
        unsafe { DestroyWindow(self.0) };
    }
}

/// Whoever wrote it may want it to look like part of the question.
fn clean(text: &str) -> String {
    const LONGEST: usize = 1000;
    // Nor those that are not seen, or that turn the rest around.
    let is_hidden = |letter: &char| {
        letter.is_control()
            || matches!(letter, '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}')
            || matches!(letter, '\u{2060}'..='\u{206F}' | '\u{FEFF}')
    };
    let mut text = text.chars().filter(|letter| !is_hidden(letter));
    let mut start: String = text.by_ref().take(LONGEST).collect();
    if text.next().is_some() {
        start.push('…');
    }
    start
}

/// Saying yes waits a moment: whoever was typing or clicking on something else when the question
/// came up has not answered it.
unsafe extern "system" fn hold(
    window: usize,
    notice: u32,
    elapsed: usize,
    _: usize,
    _: usize,
) -> i32 {
    const CREATED: u32 = 0;
    const TIMER: u32 = 4;
    const ENABLE_BUTTON: u32 = 0x46F;
    const WAIT: usize = 1000;
    let is_enabled = match notice {
        CREATED => false,
        TIMER if elapsed >= WAIT => true,
        _ => return 0,
    };
    // SAFETY: it only has numbers.
    unsafe { SendMessageW(window, ENABLE_BUTTON, YES as usize, is_enabled as usize) };
    0
}

/// Where the program is, in the words of Windows.
fn origin(program: &str) -> &'static str {
    const REMOVABLE: u32 = 2;
    const NETWORK: u32 = 4;
    const DISC: u32 = 5;
    let root = wide(&program.chars().take(3).collect::<String>());
    // SAFETY: the text ends in a null.
    match unsafe { GetDriveTypeW(root.as_ptr()) } {
        _ if program.starts_with(r"\\") => either!("Ubicación de red", "Network location"),
        NETWORK => either!("Ubicación de red", "Network location"),
        REMOVABLE => either!(
            "Unidad extraíble en este equipo",
            "Removable drive on this computer"
        ),
        DISC => either!(
            "Unidad de CD o DVD en este equipo",
            "CD or DVD drive on this computer"
        ),
        _ => either!(
            "Unidad de disco duro en este equipo",
            "Hard drive on this computer"
        ),
    }
}

/// Whether someone agrees. With `signed`, whoever asks is not an administrator: one has to sign in,
/// and there go its credentials.
fn ask(program: &str, line: &str, asker: &str, dims: bool, signed: Option<&mut u64>) -> bool {
    // Only programs that already had the rights of an administrator have been able to put it there.
    let is_of_system = program.to_lowercase().starts_with(r"c:\windows\");
    let publisher = signature::publisher(program);
    let name = clean(program.rsplit('\\').next().unwrap_or(program));
    let question = match &publisher {
        None if !is_of_system => either!(
            "¿Quieres permitir que esta aplicación de un anunciante desconocido haga cambios en \
             el dispositivo?",
            "Do you want to allow this app from an unknown publisher to make changes to your \
             device?"
        ),
        _ => either!(
            "¿Quieres permitir que esta aplicación haga cambios en el dispositivo?",
            "Do you want to allow this app to make changes to your device?"
        ),
    };
    let publisher_line = match &publisher {
        Some(publisher) => {
            let publisher = clean(publisher);
            either!(
                format!("Editor comprobado: {publisher}"),
                format!("Verified publisher: {publisher}")
            )
        }
        None if is_of_system => either!(
            "Editor: está en la carpeta del sistema".into(),
            "Publisher: it is in the system folder".into()
        ),
        None => either!("Editor: Desconocido".into(), "Publisher: Unknown".into()),
    };
    let from = either!("Origen del archivo", "File origin");
    let content = format!("{name}\n\n{publisher_line}\n{from}: {}", origin(program));
    let (program, line, asker) = (clean(program), clean(line), clean(asker));
    let details = either!(
        format!("Ubicación del programa: {program}\nOrden: {line}\nLo pide: {asker}"),
        format!("Program location: {program}\nCommand line: {line}\nAsked by: {asker}")
    );
    if let Some(signed) = signed {
        let mut people = sign_in::people();
        people.retain(|one| one.is_administrator);
        if people.is_empty() {
            return false;
        }
        let why = Why::Consent {
            title: question.into(),
            details: format!("{}\n{details}", content.replace("\n\n", "\n")),
        };
        let Some(Answer::Signed(_, token)) = sign_in::ask(why, people, "") else {
            return false;
        };
        // Whoever has called closes them.
        *signed = ManuallyDrop::new(token).0 as u64;
        return true;
    }
    let dim = dims.then(Dim::new);
    let answer = Question {
        owner: dim.as_ref().map_or(0, |dim| dim.0),
        title: either!("Control de cuentas de usuario", "User Account Control"),
        icon: match publisher {
            None if !is_of_system => WARNING,
            _ => SHIELD,
        },
        question,
        content: &content,
        details: &details,
        labels: [
            either!("Mostrar más detalles", "Show more details"),
            either!("Ocultar detalles", "Hide details"),
        ],
        buttons: &[(YES, either!("Sí", "Yes")), (NO, "No")],
        default_button: NO,
        callback: Some(hold),
        ..Question::default()
    }
    .ask();
    // Whoever cannot answer, because there is no screen, has said no.
    answer.is_some_and(|(button, _)| button == YES)
}

/// # Safety
/// The texts end in a null.
unsafe fn text(text: *const u16) -> String {
    // SAFETY: the caller guarantees it.
    let units = unsafe {
        let length = (0..).take_while(|&at| *text.add(at) != 0).count();
        std::slice::from_raw_parts(text, length)
    };
    OsString::from_wide(units).to_string_lossy().into_owned()
}

unsafe extern "system" fn decide(
    program: *const u16,
    line: *const u16,
    asker: *const u16,
    signed: *mut u64,
) -> i32 {
    // One at a time.
    static ASKING: Mutex<()> = Mutex::new(());
    let _turn = ASKING.lock();
    ordenes::language::follow_user();
    let policy = Policy::load();
    // SAFETY: `kernel32` guarantees it.
    let (program, line, asker) = unsafe { (text(program), text(line), text(asker)) };
    // SAFETY: as before; it may be null.
    let signed = unsafe { signed.as_mut() };
    // Not asking is for administrators.
    let is_free = !policy.asks && signed.is_none();
    (is_free || ask(&program, &line, &asker, policy.dims, signed)) as i32
}

fn main() {
    // Dark, if that is what is chosen.
    // SAFETY: it carries no pointers.
    unsafe { MiosUseDarkColors(1) };
    type Decide = unsafe extern "system" fn(*const u16, *const u16, *const u16, *mut u64) -> i32;
    type Serve = unsafe extern "system" fn(Decide);
    // If someone else opens it, it cannot listen, and it ends.
    if let Some(serve) = function(c"kernel32.dll", c"MiosServeElevation") {
        // SAFETY: it is the signature of that function.
        unsafe { std::mem::transmute::<*const c_void, Serve>(serve)(decide) };
    }
}
