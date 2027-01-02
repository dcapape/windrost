//! `SHFormatDrive`: the window that formats a drive. It asks again before erasing anything, naming the
//! drive, its size and what is lost.

use crate::drive::{Device, READ_AND_WRITE, choose};
use crate::info::drive_letter;
use crate::lazy::lazy;
use crate::property_sheet::{Control, OWN, dialog_template, set_text, short_size};
use crate::sheet::{says, warns};
use crate::text::*;
use alloc::boxed::Box;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::volume;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CloseHandle(handle: u64) -> i32;
    fn CreateThread(
        security: u64,
        stack: usize,
        start: unsafe extern "system" fn(u64) -> u32,
        parameter: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn GetVolumeInformationW(
        root: *const u16,
        name: *mut u16,
        size: u32,
        serial: *mut u32,
        longest: *mut u32,
        flags: *mut u32,
        system: u64,
        system_size: u32,
    ) -> i32;
}

lazy! { c"user32.dll":
    fn DialogBoxIndirectParamW(instance: u64, template: *const u32, owner: u64, procedure: Procedure, parameter: u64) -> i64;
    fn EnableWindow(window: u64, enable: i32) -> i32;
    fn EndDialog(dialog: u64, result: i64) -> i32;
    fn GetDlgItem(dialog: u64, id: i32) -> u64;
    fn GetDlgItemTextW(dialog: u64, id: i32, text: *mut u16, size: i32) -> u32;
    fn GetWindowLongPtrW(window: u64, index: i32) -> i64;
    fn MessageBoxW(window: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
    fn PostMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> i32;
    fn SendDlgItemMessageW(dialog: u64, id: i32, message: u32, wparam: u64, lparam: u64) -> i64;
    fn SetWindowLongPtrW(window: u64, index: i32, value: i64) -> i64;
}

type Procedure = unsafe extern "system" fn(u64, u32, u64, i64) -> i64;

/// Those of `SHFormatDrive`.
const FORMATTED: u32 = 0;
const FAILED: u32 = u32::MAX;
const CANCELLED: u32 = -2i32 as u32;
const CANNOT: u32 = -3i32 as u32;

mod id {
    pub const START: i32 = 1;
    pub const CLOSE: i32 = 2;
    pub const CAPACITY: i32 = 101;
    pub const SYSTEM: i32 = 102;
    pub const UNIT: i32 = 103;
    pub const LABEL: i32 = 104;
    pub const STATE: i32 = 105;
}

/// What the kernel calls each one, its name, the longest label and the sizes of cluster.
struct System(u32, &'static str, u64, &'static [u32]);

const SYSTEMS: [System; 3] = [
    System(
        volume::format::EXFAT,
        "exFAT",
        11,
        &[0, 4096, 8192, 16384, 32768, 65536, 131_072],
    ),
    System(
        volume::format::FAT32,
        "FAT32",
        11,
        &[0, 512, 1024, 2048, 4096, 8192, 16384, 32768],
    ),
    System(volume::format::NTFS, "NTFS", 32, &[0]),
];

/// What the drive says of itself.
pub struct About {
    /// What would be erased.
    pub bytes: u64,
    /// Why it cannot be formatted, as a status, or zero.
    pub error: u32,
    /// Why it can only be read, or zero.
    pub reason: u32,
}

impl About {
    pub fn of(letter: char) -> Result<Self, u32> {
        let mut answer = [0; volume::ASK_FORMAT_SIZE];
        Device::open(letter, 0)?.give(volume::ASK_FORMAT, &[], &mut answer)?;
        let [.., a, b, c, d, e, f, g, h] = answer;
        Ok(Self {
            bytes: answer
                .first_chunk()
                .map_or(0, |&bytes| u64::from_le_bytes(bytes)),
            error: u32::from_le_bytes([a, b, c, d]),
            reason: u32::from_le_bytes([e, f, g, h]),
        })
    }
}

/// The name and the format that it has now.
fn current(letter: char) -> (String, String) {
    let root = terminated(&wide(&format!(r"{letter}:\")));
    let (mut name, mut system) = ([0; 64], [0; 32]);
    let none = ptr::null_mut();
    // SAFETY: the text ends in a null, and the two others have those sizes.
    unsafe {
        let (to, size) = (name.as_mut_ptr(), name.len() as u32);
        let (kind, room) = (system.as_mut_ptr() as u64, system.len() as u32);
        GetVolumeInformationW(root.as_ptr(), to, size, none, none, none, kind, room);
    }
    let text = |text: &[u16]| {
        let end = text.iter().position(|&unit| unit == 0);
        String::from_utf16_lossy(&text[..end.unwrap_or(text.len())])
    };
    (text(&name), text(&system))
}

struct State {
    letter: char,
    bytes: u64,
    /// How it is called now, for the question: `E: «FOTOS»`.
    name: String,
    /// What the kernel is asked for, and what it has answered.
    input: Vec<u8>,
    dialog: u64,
    result: u32,
}

const DONE: u32 = 0x8000; // `WM_APP`, with the error.

/// Asks the kernel for it, in a thread of its own so that the window goes on answering.
unsafe extern "system" fn work(state: u64) -> u32 {
    // SAFETY: the window waits for the message before it goes away.
    let state = unsafe { &*(state as *const State) };
    let result = Device::open(state.letter, READ_AND_WRITE).and_then(|drive| {
        drive.give(volume::LOCK, &[], &mut [])?;
        drive.give(volume::FORMAT, &state.input, &mut [0; 4])
    });
    let error = result.err().unwrap_or(0);
    // SAFETY: it has no requirements.
    unsafe { PostMessageW(state.dialog, DONE, error as u64, 0) };
    0
}

fn system_of(dialog: u64) -> &'static System {
    const GET_SELECTED: u32 = 0x147;
    // SAFETY: it has no pointers.
    let at = unsafe { SendDlgItemMessageW(dialog, id::SYSTEM, GET_SELECTED, 0, 0) };
    SYSTEMS.get(at as usize).unwrap_or(&SYSTEMS[0])
}

/// The sizes of cluster and the longest name are those of the format.
fn show_units(dialog: u64) {
    const ADD: u32 = 0x143;
    const RESET: u32 = 0x14B;
    const SELECT: u32 = 0x14E;
    const LIMIT: u32 = 0xC5;
    let System(_, _, longest, units) = system_of(dialog);
    // SAFETY: the texts end in a null.
    unsafe {
        SendDlgItemMessageW(dialog, id::UNIT, RESET, 0, 0);
        for &unit in *units {
            let text = match unit {
                0 => choose("Tamaño predeterminado", "Default size").into(),
                1..1024 => format!("{unit} bytes"),
                _ => format!("{} KB", unit / 1024),
            };
            let text = terminated(&wide(&text));
            SendDlgItemMessageW(dialog, id::UNIT, ADD, 0, text.as_ptr() as u64);
        }
        SendDlgItemMessageW(dialog, id::UNIT, SELECT, 0, 0);
        SendDlgItemMessageW(dialog, id::LABEL, LIMIT, *longest, 0);
    }
}

fn enable(dialog: u64, is_enabled: bool) {
    let all = [id::START, id::CLOSE, id::SYSTEM, id::UNIT, id::LABEL];
    for control in all {
        // SAFETY: it has no requirements.
        unsafe { EnableWindow(GetDlgItem(dialog, control), is_enabled as i32) };
    }
}

/// Asks, and only if it is accepted starts.
fn begin(dialog: u64, state: &mut State) {
    const GET_SELECTED: u32 = 0x147;
    /// Yes and no, with a warning, and no is the one that Enter chooses.
    const QUESTION: u32 = 0x4 | 0x30 | 0x100;
    const YES: i32 = 6;
    let System(number, system, _, units) = system_of(dialog);
    let mut label = [0; 40];
    // SAFETY: the text has that size.
    let (unit, length) = unsafe {
        let unit = SendDlgItemMessageW(dialog, id::UNIT, GET_SELECTED, 0, 0);
        let size = label.len() as i32;
        let length = GetDlgItemTextW(dialog, id::LABEL, label.as_mut_ptr(), size);
        (unit, length as usize)
    };
    let question = choose(
        "Se va a borrar TODO lo que hay en la unidad {n}, de {s}: sus archivos y sus carpetas no se podrán recuperar.\r\n\r\n¿Quieres darle formato {f}?",
        "EVERYTHING in drive {n}, of {s}, is going to be erased: its files and folders cannot be recovered.\r\n\r\nDo you want to format it as {f}?",
    )
    .replace("{s}", &String::from_utf16_lossy(&short_size(state.bytes)))
    .replace("{f}", system)
    .replace("{n}", &state.name);
    let title = terminated(&wide(&title_of(state.letter)));
    let question = terminated(&wide(&question));
    // SAFETY: the texts end in a null.
    if unsafe { MessageBoxW(dialog, question.as_ptr(), title.as_ptr(), QUESTION) } != YES {
        return;
    }
    let unit = units.get(unit as usize).copied().unwrap_or(0);
    state.input = [number.to_le_bytes(), unit.to_le_bytes()].concat();
    let label = label[..length].iter();
    state
        .input
        .extend(label.flat_map(|unit| unit.to_le_bytes()));
    state.dialog = dialog;
    enable(dialog, false);
    let text = choose("Dando formato…", "Formatting…");
    set_text(dialog, id::STATE, &wide(text));
    // SAFETY: the state lasts until the message arrives.
    unsafe {
        match CreateThread(0, 0, work, state as *mut State as u64, 0, ptr::null_mut()) {
            0 => _ = PostMessageW(dialog, DONE, 8, 0),
            thread => _ = CloseHandle(thread),
        }
    }
}

fn title_of(letter: char) -> String {
    choose("Formatear {}", "Format {}").replace("{}", &format!("{letter}:"))
}

fn explain(error: u32) -> String {
    const ACCESS_DENIED: u32 = 5;
    const PROTECTED: u32 = 19;
    const NOT_SUPPORTED: u32 = 50;
    const BAD_PARAMETER: u32 = 87;
    const TOO_SMALL: u32 = 112;
    const BAD_LABEL: u32 = 154;
    const BUSY: u32 = 170;
    let (spanish, english) = match error {
        ACCESS_DENIED | BUSY => (
            "No se ha formateado, porque algún programa tiene algo abierto en la unidad.\r\n\r\nCiérralo y vuelve a intentarlo.",
            "It has not been formatted, because a program has something open in the drive.\r\n\r\nClose it and try again.",
        ),
        PROTECTED => (
            "No se ha formateado: está protegida contra escritura.",
            "It has not been formatted: it is write-protected.",
        ),
        NOT_SUPPORTED => (
            "No se puede formatear: tiene una tabla GPT o varias particiones, y no está claro cuál habría que borrar.",
            "It cannot be formatted: it has a GPT table or several partitions, and it is not clear which one should be erased.",
        ),
        BAD_PARAMETER | TOO_SMALL => (
            "No se ha formateado: la unidad es demasiado pequeña para ese formato y ese tamaño de unidad de asignación.",
            "It has not been formatted: the drive is too small for that format and that allocation unit size.",
        ),
        BAD_LABEL => (
            "No se ha formateado: ese nombre no vale para ese formato.",
            "It has not been formatted: that name is not valid for that format.",
        ),
        _ => (
            "No se ha podido terminar (error {}). Lo que había en la unidad puede haberse perdido.",
            "It could not be finished (error {}). What was in the drive may have been lost.",
        ),
    };
    choose(spanish, english).replace("{}", &format!("{error}"))
}

unsafe extern "system" fn procedure(dialog: u64, message: u32, wparam: u64, lparam: i64) -> i64 {
    const INITIALIZE: u32 = 0x110;
    const COMMAND: u32 = 0x111;
    const ADD: u32 = 0x143;
    const SELECT: u32 = 0x14E;
    const SELECTION_CHANGED: u64 = 1;
    // SAFETY: the state belongs to `ask`, which waits for the dialog to end.
    unsafe {
        if message == INITIALIZE {
            SetWindowLongPtrW(dialog, OWN, lparam);
            let state = &mut *(lparam as *mut State);
            let (label, system) = current(state.letter);
            set_text(dialog, id::CAPACITY, &short_size(state.bytes));
            for System(_, name, ..) in &SYSTEMS {
                let name = terminated(&wide(name));
                SendDlgItemMessageW(dialog, id::SYSTEM, ADD, 0, name.as_ptr() as u64);
            }
            let same = SYSTEMS.iter().position(|one| one.1 == system);
            let same = same.unwrap_or(0) as u64;
            SendDlgItemMessageW(dialog, id::SYSTEM, SELECT, same, 0);
            show_units(dialog);
            set_text(dialog, id::LABEL, &wide(&label));
            return 1;
        }
        let Some(state) = (GetWindowLongPtrW(dialog, OWN) as *mut State).as_mut() else {
            return 0;
        };
        match message {
            COMMAND => match (wparam as u16 as i32, wparam >> 16) {
                (id::START, _) => begin(dialog, state),
                (id::CLOSE, _) if state.dialog == 0 => _ = EndDialog(dialog, 0),
                (id::SYSTEM, SELECTION_CHANGED) => show_units(dialog),
                _ => return 0,
            },
            DONE => {
                state.dialog = 0;
                enable(dialog, true);
                set_text(dialog, id::STATE, &[]);
                let title = title_of(state.letter);
                if wparam != 0 {
                    state.result = FAILED;
                    warns(dialog, &title, &explain(wparam as u32));
                } else {
                    state.result = FORMATTED;
                    let text = choose("La unidad {} ya está lista.", "Drive {} is ready.");
                    let text = text.replace("{}", &format!("{}:", state.letter));
                    says(dialog, &title, &text);
                    EndDialog(dialog, 0);
                }
            }
            _ => return 0,
        }
        1
    }
}

fn template(title: &str) -> Vec<u32> {
    const BUTTON: u16 = 0x80;
    const EDIT: u16 = 0x81;
    const STATIC: u16 = 0x82;
    const COMBO: u16 = 0x85;
    const TAB_STOP: u32 = 0x1_0000;
    const BORDER: u32 = 0x80_0000;
    const LIST: u32 = 3 | TAB_STOP | 0x20_0000; // only to choose, with its scroll bar
    const DEFAULT: u32 = 1 | TAB_STOP;
    const SCROLLS: u32 = 0x80 | TAB_STOP | BORDER;
    const NONE: i32 = 0xFFFF;
    let label = |y, text| (STATIC, 0, [8, y, 170, 9], NONE, text);
    let controls: [Control; 11] = [
        label(8, choose("Capacidad:", "Capacity:")),
        (STATIC, 0, [8, 18, 170, 10], id::CAPACITY, ""),
        label(34, choose("Sistema de archivos:", "File system:")),
        (COMBO, LIST, [8, 44, 170, 80], id::SYSTEM, ""),
        label(
            64,
            choose(
                "Tamaño de la unidad de asignación:",
                "Allocation unit size:",
            ),
        ),
        (COMBO, LIST, [8, 74, 170, 100], id::UNIT, ""),
        label(94, choose("Nombre de la unidad:", "Volume label:")),
        (EDIT, SCROLLS, [8, 104, 170, 14], id::LABEL, ""),
        (STATIC, 0, [8, 126, 170, 10], id::STATE, ""),
        (
            BUTTON,
            DEFAULT,
            [72, 142, 50, 14],
            id::START,
            choose("&Iniciar", "&Start"),
        ),
        (
            BUTTON,
            TAB_STOP,
            [128, 142, 50, 14],
            id::CLOSE,
            choose("&Cerrar", "&Close"),
        ),
    ];
    dialog_template(title, [186, 164], &controls)
}

/// Shows the window for a drive and waits for it to close.
fn ask(owner: u64, letter: char) -> u32 {
    let title = title_of(letter);
    let about = match About::of(letter) {
        Ok(about) => about,
        Err(_) => {
            let text = choose(
                "La unidad {} no se puede formatear. Solo se formatean las que se conectan por USB.",
                "Drive {} cannot be formatted. Only those that are plugged in by USB are formatted.",
            );
            warns(owner, &title, &text.replace("{}", &format!("{letter}:")));
            return CANNOT;
        }
    };
    if about.error != 0 {
        const PROTECTED: u32 = comun::nt::Status::MEDIA_WRITE_PROTECTED.0;
        let error = if about.error == PROTECTED { 19 } else { 50 };
        warns(owner, &title, &explain(error));
        return CANNOT;
    }
    let (label, system) = current(letter);
    let name = match (&*label, &*system) {
        ("", "") => format!("{letter}:"),
        ("", system) => format!("{letter}: ({system})"),
        (label, system) => format!("{letter}: «{label}» ({system})"),
    };
    let mut state = Box::new(State {
        letter,
        bytes: about.bytes,
        name,
        input: Vec::new(),
        dialog: 0,
        result: CANCELLED,
    });
    let template = template(&title);
    let parameter = &raw mut *state as u64;
    // SAFETY: everything lives until it is closed.
    unsafe { DialogBoxIndirectParamW(0, template.as_ptr(), owner, procedure, parameter) };
    state.result
}

/// How the menu of a drive says it.
pub fn format_text() -> &'static str {
    choose("&Formatear…", "For&mat…")
}

/// From the menu of a drive.
pub fn format_path(owner: u64, path: &[u16]) {
    if let Some(letter) = drive_letter(path) {
        ask(owner, letter);
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SHFormatDrive(owner: u64, drive: u32, _kind: u32, _how: u32) -> u32 {
    const SYSTEM: u32 = 2;
    let Some(letter) = char::from_u32('A' as u32 + drive).filter(char::is_ascii_uppercase) else {
        return FAILED;
    };
    if drive != SYSTEM {
        return ask(owner, letter);
    }
    warns(
        owner,
        &title_of(letter),
        choose(
            "Este disco no se puede formatear: contiene el sistema que se está usando.",
            "This disk cannot be formatted: it has the system that is being used.",
        ),
    );
    CANNOT
}
