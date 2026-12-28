//! Task dialogs with a progress bar, details that collapse and two pages.

use crate::*;

type Callback = unsafe extern "system" fn(Handle, u32, u64, u64, u64) -> i32;

/// `TASKDIALOGCONFIG`, which has no padding.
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
    buttons: u64,
    default_button: i32,
    radio_count: u32,
    radios: u64,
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

#[link(name = "comctl32")]
unsafe extern "system" {
    fn TaskDialogIndirect(
        config: *const Config,
        button: *mut i32,
        radio: *mut i32,
        checked: *mut i32,
    ) -> i32;
}

const NAVIGATE: u32 = 0x465;
const SET_STATE: u32 = 0x468;
const SET_RANGE: u32 = 0x469;
const SET_POSITION: u32 = 0x46A;
const SET_MARQUEE: u32 = 0x46B;
const SET_TEXT: u32 = 0x46C;

const RETRY: u32 = 0x10;
const CLOSE: u32 = 0x20;
const CANCEL: u32 = 0x8;
const MARQUEE: u32 = 0x400;
const PROGRESS: u32 = 0x200;
const INFORMATION: u64 = 0xFFFD;
const WARNING: u64 = 0xFFFF;

fn text(text: &str) -> *const u16 {
    wide(text).leak().as_ptr()
}

fn config(flags: u32, common: u32, icon: u64) -> Config {
    Config {
        size: size_of::<Config>() as u32,
        owner: 0,
        instance: 0,
        flags,
        common,
        title: text("Copia"),
        icon,
        instruction: null(),
        content: null(),
        button_count: 0,
        buttons: 0,
        default_button: 0,
        radio_count: 0,
        radios: 0,
        default_radio: 0,
        verification: null(),
        expanded: null(),
        collapse_label: null(),
        expand_label: null(),
        footer_icon: 0,
        footer: null(),
        callback: Some(told),
        data: 0,
        width: 0,
    }
}

unsafe extern "system" fn told(window: Handle, what: u32, w: u64, _: u64, page: u64) -> i32 {
    const CREATED: u32 = 0;
    const NAVIGATED: u32 = 1;
    const BUTTON: u32 = 2;
    const DETAILS: u32 = 10;
    const ID_RETRY: u64 = 4;
    let dialog = Control(window);
    match what {
        CREATED => {
            check(
                "límites de antes",
                dialog.send(SET_RANGE, 0, 200 << 16),
                100 << 16,
            );
            check("posición de antes", dialog.send(SET_POSITION, 90, 0), 0);
            check("y luego la nueva", dialog.send(SET_POSITION, 120, 0), 90);
            println!("cuadro abierto");
        }
        NAVIGATED => {
            dialog.send(SET_MARQUEE, 1, 30);
            println!("página {page}");
        }
        BUTTON if w == ID_RETRY && page == 0 => {
            // Instead of closing, an error and another page.
            dialog.send(SET_STATE, 2, 0);
            let content = wide("El disco se ha llenado a medias. Se vuelve a empezar.");
            dialog.send(SET_TEXT, 0, content.as_ptr() as u64);
            let mut next = config(MARQUEE | 8, CANCEL, WARNING);
            next.instruction = text("Buscando sitio en otro disco");
            next.content = text("Puede tardar unos minutos.");
            next.data = 1;
            let result = dialog.with(NAVIGATE, 0, &mut next);
            check("cambia de página", result, 0);
            return 1;
        }
        DETAILS => println!("detalles a la vista: {w}"),
        _ => {}
    }
    0
}

pub fn run() {
    let mut first = config(PROGRESS, RETRY | CLOSE, INFORMATION);
    first.instruction = text("Copiando 120 de 200 archivos");
    first.content = text("De Documentos a la memoria USB.");
    first.expanded = text("Último archivo: carta.txt, de 2 KB.\nFaltan unos 40 segundos.");
    first.footer = text("Puedes seguir trabajando mientras tanto.");
    first.footer_icon = INFORMATION;
    let mut button = 0;
    let none = std::ptr::null_mut();
    // SAFETY: everything the dialog carries lives until the end.
    let result = unsafe { TaskDialogIndirect(&first, &mut button, none, none) };
    println!("cuadro cerrado: {result:#x} {button}");
    finish("tareas");
}
