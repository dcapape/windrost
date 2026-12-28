//! Los cuadros que enseña el explorador: las propiedades de varios archivos, «Acerca de» y las
//! preguntas de reiniciar y de crear una carpeta.

use crate::columns;
use crate::info;
use crate::items::find;
use crate::lazy::lazy;
use crate::operation::*;
use crate::text::*;
use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use core::ptr;

/// `TASKDIALOGCONFIG`.
#[repr(C, packed)]
pub struct Config {
    size: u32,
    owner: u64,
    instance: u64,
    flags: u32,
    buttons: u32,
    title: *const u16,
    icon: u64,
    instruction: *const u16,
    content: *const u16,
    own_buttons: [u32; 4],
    radios: [u32; 4],
    verification: *const u16,
    rest: [u64; 7],
    width: u32,
}

lazy! { c"comctl32.dll":
    fn TaskDialogIndirect(config: *const Config, button: *mut i32, radio: *mut i32, checked: *mut i32) -> i32;
}

lazy! { c"user32.dll":
    fn ExitWindowsEx(how: u32, reason: u32) -> i32;
    fn MessageBoxW(window: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
}

const OK_BUTTON: u32 = 1;

/// Lo que se enseña en un cuadro.
struct Shown<'a> {
    title: &'a [u16],
    icon: u64,
    instruction: &'a [u16],
    content: &'a [u16],
}

/// Lo enseña. Devuelve el botón.
fn show(owner: u64, shown: &Shown) -> i32 {
    const ICON_HANDLE: u32 = 2;
    const CAN_CANCEL: u32 = 8;
    let (title, instruction) = (terminated(shown.title), terminated(shown.instruction));
    let content = terminated(shown.content);
    let config = Config {
        size: size_of::<Config>() as u32,
        owner,
        instance: 0,
        flags: CAN_CANCEL | ICON_HANDLE,
        buttons: OK_BUTTON,
        title: title.as_ptr(),
        icon: shown.icon,
        instruction: instruction.as_ptr(),
        content: content.as_ptr(),
        own_buttons: [0; 4],
        radios: [0; 4],
        verification: ptr::null(),
        rest: [0; 7],
        width: 0,
    };
    let mut button = 0;
    // SAFETY: los textos acaban en nulo y duran toda la llamada.
    unsafe { TaskDialogIndirect(&config, &mut button, ptr::null_mut(), ptr::null_mut()) };
    button
}

/// Lo que ocupa algo y cuántas cosas tiene dentro: archivos y carpetas.
fn measure(path: &[u16], found: u32, total: &mut (u64, u32, u32)) {
    if found & (DIRECTORY | REPARSE) != DIRECTORY {
        let size = find(path).map_or(0, |found| columns::Facts::new(&found).size);
        total.0 += size;
        total.1 += 1;
        return;
    }
    for (name, found) in children(path).unwrap_or_default() {
        if found & DIRECTORY != 0 {
            total.2 += 1;
        }
        measure(&within(path, &name), found, total);
    }
}

/// Las propiedades de varias cosas a la vez: cuántas son y lo que ocupan. Las de una sola van
/// en su ventana.
pub fn properties_of(owner: u64, files: &[Vec<u16>]) -> bool {
    if let [one] = files {
        return crate::property_sheet::open(one);
    }
    let mut total = (0, 0, 0);
    for path in files {
        let found = info::attributes(path);
        if found == u32::MAX {
            return false;
        }
        total.2 += (found & DIRECTORY != 0) as u32;
        measure(path, found, &mut total);
    }
    let (size, files, folders) = total;
    let count = wide(&format!("{files} archivos, {folders} carpetas"));
    let size = String::from_utf16_lossy(&columns::size(size));
    show(
        owner,
        &Shown {
            title: &wide("Propiedades"),
            icon: 0,
            instruction: &count,
            content: &wide(&format!("Tamaño: {size}")),
        },
    );
    true
}

// --- «Acerca de» ---

/// Con `#`, delante va el título y detrás la primera línea.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellAboutW(
    owner: u64,
    application: *const u16,
    other: *const u16,
    icon: u64,
) -> i32 {
    let application = unsafe { units(application) };
    let mut parts = application.splitn(2, |&c| c == b'#' as u16);
    let title = parts.next().unwrap_or_default();
    let (title, first) = match parts.next() {
        Some(first) => (title.to_vec(), first.to_vec()),
        None => ([&wide("Acerca de ")[..], title].concat(), title.to_vec()),
    };
    let other = String::from_utf16_lossy(unsafe { units(other) });
    let system = "mi-os, compatible con los programas de Windows 10";
    let content = match other.is_empty() {
        true => system.into(),
        false => format!("{other}\n\n{system}"),
    };
    let shown = Shown {
        title: &title,
        icon,
        instruction: &first,
        content: &wide(&content),
    };
    (show(owner, &shown) != 0) as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn ShellAboutA(
    owner: u64,
    application: *const u8,
    other: *const u8,
    icon: u64,
) -> i32 {
    let wide = |text| terminated(&unsafe { crate::words::from_narrow(text) });
    let (application, other) = (wide(application), wide(other));
    unsafe { ShellAboutW(owner, application.as_ptr(), other.as_ptr(), icon) }
}

// --- Preguntas ---

const YES: i32 = 6;

pub fn asks(owner: u64, title: &str, text: &[u16]) -> bool {
    const YES_NO_QUESTION: u32 = 0x24;
    let (title, text) = (terminated(&wide(title)), terminated(text));
    // SAFETY: los textos acaban en nulo.
    unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), YES_NO_QUESTION) == YES }
}

pub fn warns(owner: u64, title: &str, text: &str) {
    const WARNING: u32 = 0x30;
    let (title, text) = (terminated(&wide(title)), terminated(&wide(text)));
    // SAFETY: los textos acaban en nulo.
    unsafe { MessageBoxW(owner, text.as_ptr(), title.as_ptr(), WARNING) };
}

comun::numbered! {
    RestartDialog: RestartDialog = 59;
    RestartDialogEx: RestartDialogEx = 730;
}

/// Pregunta si se reinicia el equipo, o si se cierra la sesión, y lo hace.
unsafe extern "system" fn RestartDialogEx(
    owner: u64,
    reason: *const u16,
    how: u32,
    code: u32,
) -> i32 {
    const REBOOT: u32 = 2;
    const NO: i32 = 7;
    let question = match how & REBOOT {
        0 => "¿Quieres cerrar la sesión ahora?",
        _ => "¿Quieres reiniciar el equipo ahora?",
    };
    let reason = unsafe { units(reason) };
    // Con una almohadilla delante, sin el texto de siempre.
    let text = match reason.strip_prefix(&[b'#' as u16]) {
        Some(reason) => reason.to_vec(),
        None if reason.is_empty() => wide(question),
        None => [reason, &wide("\r\n\r\n"), &wide(question)].concat(),
    };
    if !asks(owner, "Configuración del sistema", &text) {
        return NO;
    }
    // SAFETY: no tiene requisitos.
    unsafe { ExitWindowsEx(how, code) };
    YES
}

unsafe extern "system" fn RestartDialog(owner: u64, reason: *const u16, how: u32) -> i32 {
    unsafe { RestartDialogEx(owner, reason, how, 0) }
}

/// El único disco es el del sistema, y ese no se puede formatear mientras se usa.
#[unsafe(no_mangle)]
pub extern "system" fn SHFormatDrive(owner: u64, drive: u32, _kind: u32, _how: u32) -> u32 {
    const SYSTEM: u32 = 2;
    const FAILED: u32 = u32::MAX;
    const CANNOT: u32 = -3i32 as u32;
    if drive != SYSTEM {
        return FAILED;
    }
    warns(
        owner,
        "Formatear Disco local (C:)",
        "Este disco no se puede formatear: contiene el sistema que se está usando.",
    );
    CANNOT
}
