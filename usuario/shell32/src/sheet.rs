//! Los cuadros que enseña el explorador: las propiedades de un archivo, «Acerca de» y las
//! preguntas de reiniciar y de crear una carpeta.

use crate::info;
use crate::items::{Place, find};
use crate::lazy::lazy;
use crate::operation::*;
use crate::text::*;
use crate::{bin, columns, paths, system_images};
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
    fn DestroyIcon(icon: u64) -> i32;
    fn ExitWindowsEx(how: u32, reason: u32) -> i32;
    fn MessageBoxW(window: u64, text: *const u16, title: *const u16, kind: u32) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn SetFileAttributesW(path: *const u16, attributes: u32) -> i32;
}

const OK: i32 = 1;
const OK_BUTTON: u32 = 1;
const CANCEL_BUTTON: u32 = 8;

/// Lo que se enseña en un cuadro.
struct Shown<'a> {
    title: &'a [u16],
    icon: u64,
    instruction: &'a [u16],
    content: &'a [u16],
    /// Una casilla, con su texto y cómo está.
    check: Option<(&'a str, bool)>,
}

/// Lo enseña. Devuelve el botón y cómo ha quedado la casilla.
fn show(owner: u64, shown: &Shown) -> (i32, bool) {
    const ICON_HANDLE: u32 = 2;
    const CAN_CANCEL: u32 = 8;
    const CHECKED: u32 = 0x100;
    let (title, instruction) = (terminated(shown.title), terminated(shown.instruction));
    let content = terminated(shown.content);
    let check = shown.check.map(|(text, _)| terminated(&wide(text)));
    let is_checked = shown.check.is_some_and(|(_, is_checked)| is_checked);
    let mut flags = CAN_CANCEL | ICON_HANDLE;
    if is_checked {
        flags |= CHECKED;
    }
    let config = Config {
        size: size_of::<Config>() as u32,
        owner,
        instance: 0,
        flags,
        buttons: match check {
            Some(_) => OK_BUTTON | CANCEL_BUTTON,
            None => OK_BUTTON,
        },
        title: title.as_ptr(),
        icon: shown.icon,
        instruction: instruction.as_ptr(),
        content: content.as_ptr(),
        own_buttons: [0; 4],
        radios: [0; 4],
        verification: check.as_ref().map_or(ptr::null(), |text| text.as_ptr()),
        rest: [0; 7],
        width: 0,
    };
    let (mut button, mut checked) = (0, is_checked as i32);
    // SAFETY: los textos acaban en nulo y duran toda la llamada.
    unsafe { TaskDialogIndirect(&config, &mut button, ptr::null_mut(), &mut checked) };
    (button, checked != 0)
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

/// El cuadro de propiedades de algo del disco.
pub fn properties(owner: u64, path: &[u16]) -> bool {
    const READ_ONLY: u32 = 1;
    const HIDDEN: u32 = 2;
    let found = info::attributes(path);
    if found == u32::MAX {
        return false;
    }
    let is_drive = path.len() == paths::root_length(path);
    let is_folder = found & DIRECTORY != 0;
    let text = |units: &[u16]| String::from_utf16_lossy(units);
    let name = match bin::about(path) {
        Some(deleted) => deleted.name().to_vec(),
        None => info::shown_name(path),
    };
    let mut lines = Vec::new();
    lines.push(format!("Tipo: {}", text(&info::kind_name(path, found))));
    let facts = columns::Facts::of(path);
    if is_drive {
        if let Some(facts) = &facts {
            let used = facts.size.saturating_sub(facts.time);
            lines.push(format!("Espacio usado: {}", text(&columns::size(used))));
            lines.push(format!(
                "Espacio libre: {}",
                text(&columns::size(facts.time))
            ));
            lines.push(format!("Capacidad: {}", text(&columns::size(facts.size))));
        }
    } else {
        let folder = match bin::about(path) {
            Some(deleted) => deleted.folder(),
            None => split(path).0.to_vec(),
        };
        lines.push(format!("Ubicación: {}", text(&folder)));
        let mut total = (0, 0, 0);
        measure(path, found, &mut total);
        let (size, files, folders) = total;
        lines.push(format!("Tamaño: {}", text(&columns::size(size))));
        if is_folder {
            lines.push(format!("Contiene: {files} archivos, {folders} carpetas"));
        }
        if let Some(found) = find(path) {
            for (at, title) in ["Creado", "Último acceso", "Modificado"].iter().enumerate() {
                let time = (found.times[at * 2 + 1] as u64) << 32 | found.times[at * 2] as u64;
                if time != 0 {
                    lines.push(format!("{title}: {}", text(&columns::date(time))));
                }
            }
        }
        if let Some(deleted) = bin::about(path) {
            lines.push(format!("Eliminado: {}", text(&columns::date(deleted.time))));
        }
        if found & HIDDEN != 0 {
            lines.push("Está oculto".into());
        }
    }
    let index = info::image_of(&Place::Path(path.to_vec()));
    let icon = system_images::icon(index, system_images::side::LARGE);
    let can_change = !is_drive && !is_folder && !bin::holds(path);
    let was_read_only = found & READ_ONLY != 0;
    let shown = Shown {
        title: &[&wide("Propiedades: ")[..], &name].concat(),
        icon,
        instruction: &name,
        content: &wide(&lines.join("\n")),
        check: can_change.then_some(("Solo lectura", was_read_only)),
    };
    let (button, is_read_only) = show(owner, &shown);
    // SAFETY: el icono es la copia de aquí, y el texto acaba en nulo.
    unsafe {
        DestroyIcon(icon);
        if button == OK && can_change && is_read_only != was_read_only {
            let wanted = (found ^ READ_ONLY) & !DIRECTORY;
            SetFileAttributesW(
                terminated(path).as_ptr(),
                wanted.max(0x80 * (wanted == 0) as u32),
            );
        }
    }
    true
}

/// Las de varias cosas a la vez: cuántas son y lo que ocupan.
pub fn properties_of(owner: u64, files: &[Vec<u16>]) -> bool {
    if let [one] = files {
        return properties(owner, one);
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
            check: None,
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
        check: None,
    };
    (show(owner, &shown).0 != 0) as i32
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
    SHObjectProperties: SHObjectProperties = 178;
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

/// Las propiedades de un archivo. No hay de impresoras ni de volúmenes por su nombre.
unsafe extern "system" fn SHObjectProperties(
    owner: u64,
    kind: u32,
    name: *const u16,
    _page: *const u16,
) -> i32 {
    const FILE: u32 = 2;
    let name = unsafe { units(name) };
    match full(name) {
        Ok(path) if kind == FILE => properties(owner, &path) as i32,
        _ => 0,
    }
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
