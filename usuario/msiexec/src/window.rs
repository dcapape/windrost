//! Las ventanas: una pregunta antes, el progreso y cómo ha acabado. Son cuadros de Windows
//! (`TaskDialogIndirect`).

use ordenes::registry::wide;
use std::ptr::null;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::thread;

type Callback = unsafe extern "system" fn(usize, u32, usize, usize, usize) -> i32;

#[repr(C, packed)]
struct Choice {
    id: i32,
    text: *const u16,
}

/// `TASKDIALOGCONFIG`.
#[repr(C, packed)]
struct Config {
    size: u32,
    owner: usize,
    instance: usize,
    flags: u32,
    common: u32,
    title: *const u16,
    icon: usize,
    instruction: *const u16,
    content: *const u16,
    button_count: u32,
    buttons: *const Choice,
    default_button: i32,
    radio_count: u32,
    radios: *const Choice,
    default_radio: i32,
    verification: *const u16,
    expanded: *const u16,
    collapse_label: *const u16,
    expand_label: *const u16,
    footer_icon: usize,
    footer: *const u16,
    callback: Option<Callback>,
    data: usize,
    width: u32,
}

const _: () = assert!(size_of::<Config>() == 160);

#[link(name = "comctl32", kind = "raw-dylib")]
unsafe extern "system" {
    fn TaskDialogIndirect(config: *const Config, b: *mut i32, r: *mut i32, v: *mut i32) -> i32;
}

#[link(name = "user32")]
unsafe extern "system" {
    fn SendMessageW(window: usize, message: u32, wide: usize, long: isize) -> isize;
}

const CANCEL: i32 = 2;
/// El primero de los botones propios.
const FIRST: i32 = 100;

#[derive(Clone, Copy, PartialEq)]
pub enum Icon {
    None = 0,
    Error = 0xFFFE,
    Information = 0xFFFD,
}

const CAN_CANCEL: u32 = 0x8;
const LINKS: u32 = 0x10;
const PROGRESS: u32 = 0x200;
const TIMER: u32 = 0x800;
const SIZE_TO_CONTENT: u32 = 0x100_0000;

struct Texts<'a> {
    title: &'a str,
    instruction: &'a str,
    content: &'a str,
    footer: &'a str,
}

fn show(
    texts: Texts,
    icon: Icon,
    flags: u32,
    buttons: &[&str],
    call: Option<(Callback, usize)>,
) -> i32 {
    let [title, instruction, content, footer] =
        [texts.title, texts.instruction, texts.content, texts.footer].map(wide);
    let labels: Vec<_> = buttons.iter().map(|text| wide(text)).collect();
    let choices: Vec<_> = (FIRST..)
        .zip(&labels)
        .map(|(id, text)| Choice {
            // El último siempre es el de dejarlo.
            id: if id - FIRST + 1 == labels.len() as i32 {
                CANCEL
            } else {
                id
            },
            text: text.as_ptr(),
        })
        .collect();
    let config = Config {
        size: size_of::<Config>() as u32,
        owner: 0,
        instance: 0,
        flags: flags | CAN_CANCEL | SIZE_TO_CONTENT,
        common: 0,
        title: title.as_ptr(),
        icon: icon as usize,
        instruction: instruction.as_ptr(),
        content: content.as_ptr(),
        button_count: choices.len() as u32,
        buttons: choices.as_ptr(),
        default_button: if choices.len() > 1 { FIRST } else { CANCEL },
        radio_count: 0,
        radios: null(),
        default_radio: 0,
        verification: null(),
        expanded: null(),
        collapse_label: null(),
        expand_label: null(),
        footer_icon: if texts.footer.is_empty() {
            0
        } else {
            Icon::Information as usize
        },
        footer: if texts.footer.is_empty() {
            null()
        } else {
            footer.as_ptr()
        },
        callback: call.map(|(function, _)| function),
        data: call.map_or(0, |(_, data)| data),
        width: 0,
    };
    let mut button = CANCEL;
    let none = std::ptr::null_mut;
    // SAFETY: la estructura es la de Windows, y los textos y los botones duran hasta el final.
    unsafe { TaskDialogIndirect(&config, &mut button, none(), none()) };
    button
}

/// Pregunta, y devuelve la posición del botón, o `None` si se deja. El último es el de dejarlo.
pub fn ask(title: &str, instruction: &str, content: &str, buttons: &[&str]) -> Option<usize> {
    let texts = Texts {
        title,
        instruction,
        content,
        footer: "",
    };
    let button = show(texts, Icon::None, 0, buttons, None);
    (button != CANCEL).then(|| (button - FIRST) as usize)
}

/// Lo mismo, pero con una opción en cada línea.
pub fn choose(title: &str, instruction: &str, options: &[String]) -> Option<usize> {
    let texts = Texts {
        title,
        instruction,
        content: "",
        footer: "",
    };
    let mut buttons: Vec<_> = options.iter().map(String::as_str).collect();
    buttons.push("Cancelar");
    let button = show(texts, Icon::None, LINKS, &buttons, None);
    (button != CANCEL).then(|| (button - FIRST) as usize)
}

pub fn tell(title: &str, icon: Icon, instruction: &str, content: &str, footer: &str) {
    let texts = Texts {
        title,
        instruction,
        content,
        footer,
    };
    show(texts, icon, 0, &["Cerrar"], None);
}

/// Cómo va el trabajo. Lo escribe un hilo y lo enseña el de la ventana.
#[derive(Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
    text: Mutex<String>,
    changed: AtomicBool,
    cancelled: AtomicBool,
    finished: AtomicBool,
}

impl Progress {
    pub fn say(&self, text: &str) {
        *self.text.lock().unwrap() = text.into();
        self.changed.store(true, Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Relaxed)
    }
}

const LENGTH: u64 = 1000;

unsafe extern "system" fn follow(
    window: usize,
    what: u32,
    wide_: usize,
    _: usize,
    data: usize,
) -> i32 {
    const CREATED: u32 = 0;
    const BUTTON: u32 = 2;
    const TICK: u32 = 4;
    const CLICK: u32 = 0x466;
    const SET_RANGE: u32 = 0x469;
    const SET_POSITION: u32 = 0x46A;
    const SET_TEXT: u32 = 0x46C;
    const ENABLE: u32 = 0x46F;
    const STAY: i32 = 1;
    // SAFETY: es el `Progress` de `run`, que dura más que la ventana.
    let progress = unsafe { &*(data as *const Progress) };
    let send = |message, wide_: usize, long: isize| {
        // SAFETY: es la ventana que avisa, y los textos duran lo que la llamada.
        unsafe { SendMessageW(window, message, wide_, long) }
    };
    match what {
        CREATED => _ = send(SET_RANGE, 0, (LENGTH << 16) as isize),
        TICK => {
            let (done, total) = (progress.done.load(Relaxed), progress.total.load(Relaxed));
            let position = (done * LENGTH).checked_div(total).unwrap_or(0).min(LENGTH);
            send(SET_POSITION, position as usize, 0);
            if progress.changed.swap(false, Relaxed) {
                let text = wide(&progress.text.lock().unwrap());
                send(SET_TEXT, 0, text.as_ptr() as isize);
            }
            if progress.finished.load(Relaxed) {
                send(ENABLE, CANCEL as usize, 1);
                send(CLICK, CANCEL as usize, 0);
            }
        }
        // Se cierra sola cuando el trabajo ha terminado de verdad.
        BUTTON if wide_ == CANCEL as usize && !progress.finished.load(Relaxed) => {
            progress.cancelled.store(true, Relaxed);
            progress.say("Deshaciendo lo que se había hecho…");
            send(ENABLE, CANCEL as usize, 0);
            return STAY;
        }
        _ => {}
    }
    0
}

/// Avisa al salir, también si algo falla sin preverlo: si no, la ventana no se cerraría.
struct Finished<'a>(&'a Progress);

impl Drop for Finished<'_> {
    fn drop(&mut self) {
        self.0.finished.store(true, Relaxed);
    }
}

/// Hace el trabajo en otro hilo mientras enseña cómo va.
pub fn run<T: Send>(title: &str, instruction: &str, work: impl FnOnce(&Progress) -> T + Send) -> T {
    let progress = Progress::default();
    thread::scope(|scope| {
        let shared = &progress;
        let worker = scope.spawn(move || {
            let _finished = Finished(shared);
            work(shared)
        });
        let texts = Texts {
            title,
            instruction,
            content: "Preparando…",
            footer: "",
        };
        let data = &raw const progress as usize;
        show(
            texts,
            Icon::None,
            PROGRESS | TIMER,
            &["Cancelar"],
            Some((follow, data)),
        );
        worker
            .join()
            .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
    })
}
