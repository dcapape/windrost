//! `TaskDialogIndirect`, which on Windows is only in version 6 of `comctl32.dll`: that is why it is
//! looked up when used.

use crate::{Handle, wide};
use std::cell::RefCell;
use std::ptr::null;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn LoadLibraryW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const u8) -> Option<unsafe extern "system" fn()>;
}

#[repr(C, packed)]
struct Choice {
    id: i32,
    text: *const u16,
}

type Callback = unsafe extern "system" fn(Handle, u32, u64, u64, u64) -> i32;

#[repr(C, packed)]
struct Config {
    size: u32,
    owner: Handle,
    instance: u64,
    flags: u32,
    common: u32,
    title: *const u16,
    icon: u64,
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
    footer_icon: u64,
    footer: *const u16,
    callback: Option<Callback>,
    data: u64,
    width: u32,
}

type TaskDialogIndirect =
    unsafe extern "system" fn(*const Config, *mut i32, *mut i32, *mut i32) -> i32;

thread_local! {
    /// The notifications that arrive, with their first piece of data.
    static TOLD: RefCell<Vec<(u32, u64)>> = const { RefCell::new(Vec::new()) };
}

/// The first time button 100 is pressed, it does not allow closing.
unsafe extern "system" fn told(_: Handle, what: u32, w: u64, _: u64, data: u64) -> i32 {
    const S_FALSE: i32 = 1;
    const BUTTON: u32 = 2;
    assert_eq!(data, 7);
    TOLD.with_borrow_mut(|all| {
        let is_first = !all.contains(&(what, w));
        all.push((what, w));
        (what == BUTTON && w == 100 && is_first) as i32 * S_FALSE
    })
}

pub fn interactive() {
    const WARNING: u64 = 0xFFFF;
    const CAN_CANCEL: u32 = 8;
    let texts = [
        "Cuadro de tareas",
        "¿Guardar los cambios de «notas.txt»?",
        "Si no los guardas, se pierde lo que has escrito desde la última vez, que fue hace un rato.",
        "&Guardar",
        "&Descartar",
        "En su &sitio",
        "En &otra carpeta",
        "No &volver a preguntar",
        "La copia anterior se conserva.",
        "Se puede cambiar en Ajustes.",
    ]
    .map(wide);
    let text = |at: usize| texts[at].as_ptr();
    let choice = |id, at| Choice { id, text: text(at) };
    let buttons = [choice(100, 3), choice(101, 4)];
    let radios = [choice(200, 5), choice(201, 6)];
    let config = Config {
        size: size_of::<Config>() as u32,
        owner: 0,
        instance: 0,
        flags: CAN_CANCEL,
        common: 0,
        title: text(0),
        icon: WARNING,
        instruction: text(1),
        content: text(2),
        button_count: 2,
        buttons: buttons.as_ptr(),
        default_button: 101,
        radio_count: 2,
        radios: radios.as_ptr(),
        default_radio: 200,
        verification: text(7),
        expanded: text(8),
        collapse_label: null(),
        expand_label: null(),
        footer_icon: 0,
        footer: text(9),
        callback: Some(told),
        data: 7,
        width: 0,
    };
    println!("cuadro de tareas");
    // SAFETY: the function is the one with that name, and everything the dialog box carries lives
    // until the end.
    unsafe {
        let library = LoadLibraryW(wide("comctl32.dll").as_ptr());
        let function = GetProcAddress(library, c"TaskDialogIndirect".as_ptr().cast());
        let Some(function) = function else {
            println!("no está");
            return;
        };
        let show = std::mem::transmute::<unsafe extern "system" fn(), TaskDialogIndirect>(function);
        let (mut button, mut radio, mut checked) = (0, 0, 0);
        let result = show(&config, &mut button, &mut radio, &mut checked);
        println!("tareas: {result:#x} {button} {radio} {checked}");
    }
    println!("avisos: {:?}", TOLD.take());
}
