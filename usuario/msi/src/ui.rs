//! What is shown while installing, and the programs that want to show it themselves.

use crate::error;
use crate::handles::{close_handle, lock};
use crate::records::{format, keep_record};
use crate::text::{Letter, given, put};
use installer::view::Record;
use std::sync::Mutex;

pub type Handler<L> = unsafe extern "system" fn(usize, u32, *const L) -> i32;
pub type RecordHandler = unsafe extern "system" fn(usize, u32, u32) -> i32;

/// `INSTALLMESSAGE`, without the buttons and the icon, which go in the lower part.
pub mod message {
    pub const FATAL: u32 = 0;
    pub const ERROR: u32 = 0x0100_0000;
    pub const WARNING: u32 = 0x0200_0000;
    pub const USER: u32 = 0x0300_0000;
    pub const ACTION_START: u32 = 0x0800_0000;
    pub const PROGRESS: u32 = 0x0A00_0000;
    pub const INSTALL_START: u32 = 0x1A00_0000;
    pub const INSTALL_END: u32 = 0x1B00_0000;
    pub const KIND: u32 = 0xFF00_0000;
}

/// What the buttons answer.
pub const CANCEL: i32 = 2;

/// `INSTALLUILEVEL`.
pub mod level {
    pub const DEFAULT: i32 = 1;
    pub const NONE: i32 = 2;
    pub const FULL: i32 = 5;
    pub const MASK: i32 = 0x1F;
}

#[derive(Clone, Copy)]
enum Listener {
    Narrow(Handler<u8>),
    Wide(Handler<u16>),
}

/// Who listens, to which messages, and what they want to be given.
#[derive(Clone, Copy)]
struct Listening<T> {
    who: T,
    filter: u32,
    context: usize,
}

impl<T> Listening<T> {
    fn wants(&self, kind: u32) -> bool {
        self.filter & 1u32.checked_shl(kind >> 24).unwrap_or(0) != 0
    }
}

struct Ui {
    level: i32,
    window: usize,
    texts: Option<Listening<Listener>>,
    records: Option<Listening<RecordHandler>>,
    log: Option<(String, bool)>,
}

static UI: Mutex<Ui> = Mutex::new(Ui {
    level: level::DEFAULT,
    window: 0,
    texts: None,
    records: None,
    log: None,
});

pub unsafe fn set_internal_ui(new: i32, window: *mut usize) -> i32 {
    const NO_CHANGE: i32 = 0;
    /// The level, and what it hides or adds.
    const KNOWN: i32 = 0x3FF;
    if new & !KNOWN != 0 || new & level::MASK > level::FULL {
        return NO_CHANGE;
    }
    let mut ui = lock(&UI);
    let old = ui.level;
    if new & level::MASK != NO_CHANGE {
        ui.level = new;
    }
    // SAFETY: the caller guarantees it if it is not null.
    if let Some(window) = unsafe { window.as_mut() } {
        std::mem::swap(window, &mut ui.window);
    }
    old
}

pub fn current_level() -> i32 {
    lock(&UI).level & level::MASK
}

/// Where to note down what is done, and whether after what there was.
pub fn current_log() -> Option<(String, bool)> {
    lock(&UI).log.clone()
}

pub unsafe fn enable_log<L: Letter>(_: u32, path: *const L, attributes: u32) -> u32 {
    const APPEND: u32 = 1;
    // SAFETY: the caller guarantees the text.
    let path = unsafe { given(path) }.filter(|path| !path.is_empty());
    let appends = attributes & APPEND != 0;
    if let Some(path) = &path {
        let mut options = std::fs::File::options();
        options.create(true).write(true).truncate(!appends);
        if options.open(path).is_err() {
            return error::LOG_FAILURE;
        }
    }
    lock(&UI).log = path.map(|path| (path, true));
    error::SUCCESS
}

pub unsafe fn set_external_ui<L: Letter>(
    new: Option<Handler<L>>,
    filter: u32,
    context: usize,
) -> Option<Handler<L>> {
    let is_wide = size_of::<L>() == 2;
    let who = new.map(|new| match is_wide {
        // SAFETY: `L` is the letter that its size says.
        true => Listener::Wide(unsafe { std::mem::transmute::<Handler<L>, Handler<u16>>(new) }),
        // SAFETY: the same.
        false => Listener::Narrow(unsafe { std::mem::transmute::<Handler<L>, Handler<u8>>(new) }),
    });
    let new = who.map(|who| Listening {
        who,
        filter,
        context,
    });
    let old = std::mem::replace(&mut lock(&UI).texts, new)?;
    // SAFETY: it is only given back to whom asks for it with the same letters.
    unsafe {
        match old.who {
            Listener::Wide(old) if is_wide => {
                Some(std::mem::transmute::<Handler<u16>, Handler<L>>(old))
            }
            Listener::Narrow(old) if !is_wide => {
                Some(std::mem::transmute::<Handler<u8>, Handler<L>>(old))
            }
            _ => None,
        }
    }
}

pub unsafe fn set_external_ui_record(
    new: Option<RecordHandler>,
    filter: u32,
    context: usize,
    target: *mut Option<RecordHandler>,
) -> u32 {
    let new = new.map(|who| Listening {
        who,
        filter,
        context,
    });
    let old = std::mem::replace(&mut lock(&UI).records, new);
    // SAFETY: the caller guarantees it if it is not null.
    unsafe { put(target, old.map(|old| old.who)) };
    error::SUCCESS
}

/// Whether someone wants to know how it is going.
pub fn is_listened(kind: u32) -> bool {
    let ui = lock(&UI);
    ui.texts.as_ref().is_some_and(|one| one.wants(kind))
        || ui.records.as_ref().is_some_and(|one| one.wants(kind))
}

/// Says something to the program that listens. Zero if nobody does or if it does not care.
pub fn say(kind: u32, record: &Record) -> i32 {
    // Whoever listens may call the functions of this module.
    let (records, texts) = {
        let ui = lock(&UI);
        (ui.records, ui.texts)
    };
    let plain = kind & message::KIND;
    if let Some(one) = records.filter(|one| one.wants(plain)) {
        let handle = keep_record(record.clone());
        // SAFETY: whoever gave it guarantees it.
        let answer = unsafe { (one.who)(one.context, kind, handle) };
        // SAFETY: it is a number.
        unsafe { close_handle(handle) };
        if answer != 0 {
            return answer;
        }
    }
    if let Some(one) = texts.filter(|one| one.wants(plain)) {
        let text = format(record, None);
        // SAFETY: whoever gave them guarantees them, and the texts end in a null.
        return unsafe {
            match one.who {
                Listener::Wide(who) => {
                    let text = <u16 as Letter>::write(&(text + "\0"));
                    who(one.context, kind, text.as_ptr())
                }
                Listener::Narrow(who) => {
                    let text = <u8 as Letter>::write(&(text + "\0"));
                    who(one.context, kind, text.as_ptr())
                }
            }
        };
    }
    0
}

/// Shows a message of a package in a window, and gives what is answered.
pub fn show(kind: u32, text: &str, title: &str) -> i32 {
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: usize, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    const ICON: u32 = 0xF0;
    const ERROR_ICON: u32 = 0x10;
    const WARNING_ICON: u32 = 0x30;
    let mut style = kind & !message::KIND;
    if style & ICON == 0 {
        style |= match kind & message::KIND {
            message::ERROR => ERROR_ICON,
            message::WARNING => WARNING_ICON,
            _ => 0,
        };
    }
    let (text, title) = (
        ordenes::registry::wide(text),
        ordenes::registry::wide(title),
    );
    let window = lock(&UI).window;
    // SAFETY: the texts end in a null.
    unsafe { MessageBoxW(window, text.as_ptr(), title.as_ptr(), style) }
}
