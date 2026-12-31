//! What is said of each device: how it is, with the numbers of the problems that Microsoft documents,
//! and how the rest of its values are written.

use super::model::{Device, Guid, Resource, Value};
use ordenes::either;
use ordenes::registry::until_null;

pub fn kind(resource: &Resource) -> &'static str {
    match resource {
        Resource::Ports(..) => either!("Intervalo de E/S", "I/O Range"),
        Resource::Line(_) => "IRQ",
        Resource::Memory(..) => either!("Intervalo de memoria", "Memory Range"),
        Resource::Dma(_) => "DMA",
    }
}

pub fn resource(resource: &Resource) -> String {
    match resource {
        Resource::Ports(first, last) => format!("{first:04X} - {last:04X}"),
        Resource::Memory(first, last) => format!("{first:016X} - {last:016X}"),
        // Those that arrive by message have a negative number.
        Resource::Line(line) => format!("0x{line:08X} ({:02})", *line as i32),
        Resource::Dma(channel) => format!("{channel:02}"),
    }
}

/// How it is, for the properties.
pub fn state(device: &Device) -> String {
    if !device.is_present {
        return with_code(problem(45), 45);
    }
    match device.problem {
        0 => either!(
            "Este dispositivo funciona correctamente.",
            "This device is working properly."
        )
        .into(),
        code => with_code(problem(code), code),
    }
}

fn with_code(text: &str, code: u32) -> String {
    either!(
        format!("{text} (Código {code})"),
        format!("{text} (Code {code})")
    )
}

fn problem(code: u32) -> &'static str {
    match code {
        1 => either!(
            "Este dispositivo no está configurado correctamente.",
            "This device is not configured correctly."
        ),
        3 => either!(
            "Puede que el controlador de este dispositivo esté dañado, o que falte memoria u otros \
             recursos en el sistema.",
            "The driver for this device might be corrupted, or your system may be running low on \
             memory or other resources."
        ),
        9 => either!(
            "Windows no puede identificar este hardware porque no tiene un número de \
             identificación válido.",
            "Windows cannot identify this hardware because it does not have a valid hardware \
             identification number."
        ),
        10 => either!(
            "Este dispositivo no puede iniciarse.",
            "This device cannot start."
        ),
        12 => either!(
            "Este dispositivo no encuentra suficientes recursos libres para usar.",
            "This device cannot find enough free resources that it can use."
        ),
        14 => either!(
            "Este dispositivo no puede funcionar correctamente hasta que se reinicie el equipo.",
            "This device cannot work properly until you restart your computer."
        ),
        16 => either!(
            "No se pueden identificar todos los recursos que usa este dispositivo.",
            "All the resources this device uses cannot be identified."
        ),
        18 => either!(
            "Hay que volver a instalar los controladores de este dispositivo.",
            "The drivers for this device have to be reinstalled."
        ),
        19 => either!(
            "Este dispositivo no se puede iniciar porque su información de configuración en el \
             Registro está incompleta o dañada.",
            "This device cannot be started because its configuration information in the registry is \
             incomplete or damaged."
        ),
        21 => either!(
            "Se está quitando este dispositivo.",
            "This device is being removed."
        ),
        22 => either!(
            "Este dispositivo está deshabilitado.",
            "This device is disabled."
        ),
        24 => either!(
            "Este dispositivo no está presente, no funciona correctamente o no tiene todos los \
             controladores instalados.",
            "This device is not present, is not working properly, or does not have all its drivers \
             installed."
        ),
        28 => either!(
            "No están instalados los controladores para este dispositivo.",
            "The drivers for this device are not installed."
        ),
        29 => either!(
            "Este dispositivo está deshabilitado porque el firmware no le ha dado los recursos \
             necesarios.",
            "This device is disabled because the firmware of the device did not give it the \
             required resources."
        ),
        31 => either!(
            "Este dispositivo no funciona correctamente porque no se pueden cargar los \
             controladores que necesita.",
            "This device is not working properly because the drivers required for it cannot be \
             loaded."
        ),
        32 => either!(
            "Se ha deshabilitado un controlador (servicio) de este dispositivo.",
            "A driver (service) for this device has been disabled."
        ),
        33 => either!(
            "No se puede determinar qué recursos necesita este dispositivo.",
            "It cannot be determined which resources are required for this device."
        ),
        35 => either!(
            "El firmware del equipo no incluye suficiente información para configurar este \
             dispositivo.",
            "Your computer's system firmware does not include enough information to configure this \
             device."
        ),
        37 => either!(
            "El controlador de este dispositivo ha dado un error al iniciarse.",
            "The device driver for this hardware returned a failure when it started."
        ),
        38 => either!(
            "No se puede cargar el controlador porque una versión anterior sigue en memoria.",
            "The device driver cannot be loaded because a previous instance is still in memory."
        ),
        39 => either!(
            "No se puede cargar el controlador. Puede estar dañado o faltar.",
            "The device driver cannot be loaded. It may be corrupted or missing."
        ),
        41 => either!(
            "El controlador se ha cargado, pero no encuentra el dispositivo.",
            "The device driver was loaded, but the hardware device cannot be found."
        ),
        42 => either!(
            "Ya hay un dispositivo igual en el sistema.",
            "There is a duplicate device already running in the system."
        ),
        43 => either!(
            "Este dispositivo se ha detenido porque ha informado de problemas.",
            "This device has been stopped because it has reported problems."
        ),
        45 => either!(
            "Actualmente, este dispositivo de hardware no está conectado al equipo.",
            "Currently, this hardware device is not connected to the computer."
        ),
        47 => either!(
            "Este dispositivo está preparado para quitarse, pero todavía está conectado.",
            "This device has been prepared for safe removal, but it has not been removed from the \
             computer."
        ),
        48 => either!(
            "El controlador de este dispositivo no puede iniciarse porque se sabe que da problemas.",
            "The software for this device has been blocked from starting because it is known to have \
             problems."
        ),
        52 => either!(
            "No se puede comprobar la firma digital de los controladores de este dispositivo.",
            "The digital signature for the drivers required for this device cannot be verified."
        ),
        _ => either!(
            "Este dispositivo tiene un problema.",
            "This device has a problem."
        ),
    }
}

/// The bits of the state, with the names of `cfg.h`.
const STATUS: [(u32, &str); 20] = [
    (0x1, "DN_ROOT_ENUMERATED"),
    (0x2, "DN_DRIVER_LOADED"),
    (0x4, "DN_ENUM_LOADED"),
    (0x8, "DN_STARTED"),
    (0x100, "DN_NEED_RESTART"),
    (0x400, "DN_HAS_PROBLEM"),
    (0x800, "DN_FILTERED"),
    (0x2000, "DN_DISABLEABLE"),
    (0x4000, "DN_REMOVABLE"),
    (0x8000, "DN_PRIVATE_PROBLEM"),
    (0x4_0000, "DN_WILL_BE_REMOVED"),
    (0x20_0000, "DN_BOOT_LOG_PROB"),
    (0x100_0000, "DN_LIAR"),
    (0x80_0000, "DN_DRIVER_BLOCKED"),
    (0x200_0000, "DN_NT_ENUMERATOR"),
    (0x400_0000, "DN_NT_DRIVER"),
    (0x1000_0000, "DN_DEVICE_DISCONNECTED"),
    (0x2000_0000, "DN_QUERY_REMOVE_ACTIVE"),
    (0x4000_0000, "DN_NO_SHOW_IN_DM"),
    (0x8000_0000, "DN_SILENT_INSTALL"),
];

/// `CM_DEVCAP_…`.
const ABILITIES: [(u32, &str); 10] = [
    (0x1, "CM_DEVCAP_LOCKSUPPORTED"),
    (0x2, "CM_DEVCAP_EJECTSUPPORTED"),
    (0x4, "CM_DEVCAP_REMOVABLE"),
    (0x8, "CM_DEVCAP_DOCKDEVICE"),
    (0x10, "CM_DEVCAP_UNIQUEID"),
    (0x20, "CM_DEVCAP_SILENTINSTALL"),
    (0x40, "CM_DEVCAP_RAWDEVICEOK"),
    (0x80, "CM_DEVCAP_SURPRISEREMOVALOK"),
    (0x100, "CM_DEVCAP_HARDWAREDISABLED"),
    (0x200, "CM_DEVCAP_NONDYNAMIC"),
];

/// Which names the bits of a number have.
pub enum Bits {
    None,
    Status,
    Abilities,
}

pub fn id(Guid(a, b, c, [d, e, f, g, h, i, j, k]): &Guid) -> String {
    format!("{{{a:08x}-{b:04x}-{c:04x}-{d:02x}{e:02x}-{f:02x}{g:02x}{h:02x}{i:02x}{j:02x}{k:02x}}}")
}

/// A value, in lines.
pub fn value(value: &Value, bits: &Bits) -> Vec<String> {
    match value {
        Value::Text(text) => vec![text.clone()],
        Value::Texts(texts) => texts.clone(),
        Value::Id(guid) => vec![id(guid)],
        Value::Truth(true) => vec![either!("Sí", "Yes").into()],
        Value::Truth(false) => vec!["No".into()],
        Value::Time(time) => vec![date(*time, true)],
        Value::Number(number) => {
            let names: &[(u32, &str)] = match bits {
                Bits::None => &[],
                Bits::Status => &STATUS,
                Bits::Abilities => &ABILITIES,
            };
            let set = names.iter().filter(|(bit, _)| number & bit != 0);
            let mut lines = vec![format!("{number:08X}")];
            lines.extend(set.map(|(_, name)| (*name).to_owned()));
            lines
        }
    }
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FileTimeToSystemTime(time: *const u64, target: *mut [u16; 8]) -> i32;
    fn FileTimeToLocalFileTime(time: *const u64, local: *mut u64) -> i32;
    fn GetDateFormatEx(
        locale: *const u16,
        flags: u32,
        date: *const [u16; 8],
        format: *const u16,
        target: *mut u16,
        size: i32,
        calendar: *const u16,
    ) -> i32;
    fn GetTimeFormatEx(
        locale: *const u16,
        flags: u32,
        time: *const [u16; 8],
        format: *const u16,
        target: *mut u16,
        size: i32,
    ) -> i32;
}

/// As the user writes the dates: without a language, they are in theirs. Those of the drivers are only a day, the same one everywhere.
pub fn date(time: u64, has_hour: bool) -> String {
    const SHORT: u32 = 1;
    let none = std::ptr::null();
    let (mut local, mut parts) = (time, [0; 8]);
    let (mut day, mut hour) = ([0; 80], [0; 80]);
    // SAFETY: the pointers are valid, and the sizes are those of the buffers.
    unsafe {
        if has_hour {
            FileTimeToLocalFileTime(&time, &mut local);
        }
        FileTimeToSystemTime(&local, &mut parts);
        GetDateFormatEx(none, SHORT, &parts, none, day.as_mut_ptr(), 80, none);
        GetTimeFormatEx(none, 0, &parts, none, hour.as_mut_ptr(), 80);
    }
    match has_hour {
        true => format!("{} {}", until_null(&day), until_null(&hour)),
        false => until_null(&day),
    }
}
