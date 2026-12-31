//! The privileges of the credentials: permission for things that do not depend on whom an object
//! belongs to. Their numbers, names and who has them are those that Microsoft documents.

use crate::nt::integrity;

/// The state of each one, in `LUID_AND_ATTRIBUTES`.
pub const ENABLED_BY_DEFAULT: u32 = 1;
pub const ENABLED: u32 = 2;
pub const REMOVED: u32 = 4;

pub const CREATE_TOKEN: u32 = 2;
pub const ASSIGN_PRIMARY_TOKEN: u32 = 3;
pub const LOCK_MEMORY: u32 = 4;
pub const INCREASE_QUOTA: u32 = 5;
pub const TCB: u32 = 7;
pub const SECURITY: u32 = 8;
pub const TAKE_OWNERSHIP: u32 = 9;
pub const LOAD_DRIVER: u32 = 10;
pub const SYSTEM_PROFILE: u32 = 11;
pub const SYSTEM_TIME: u32 = 12;
pub const PROFILE_SINGLE_PROCESS: u32 = 13;
pub const INCREASE_BASE_PRIORITY: u32 = 14;
pub const CREATE_PAGE_FILE: u32 = 15;
pub const CREATE_PERMANENT: u32 = 16;
pub const BACKUP: u32 = 17;
pub const RESTORE: u32 = 18;
pub const SHUTDOWN: u32 = 19;
pub const DEBUG: u32 = 20;
pub const AUDIT: u32 = 21;
pub const SYSTEM_ENVIRONMENT: u32 = 22;
pub const CHANGE_NOTIFY: u32 = 23;
pub const REMOTE_SHUTDOWN: u32 = 24;
pub const UNDOCK: u32 = 25;
pub const MANAGE_VOLUME: u32 = 28;
pub const IMPERSONATE: u32 = 29;
pub const CREATE_GLOBAL: u32 = 30;
pub const INCREASE_WORKING_SET: u32 = 33;
pub const TIME_ZONE: u32 = 34;
pub const CREATE_SYMBOLIC_LINK: u32 = 35;
pub const DELEGATE_SESSION: u32 = 36;

/// From the number 2 on, without `Se` and `Privilege`, and the text that is shown.
pub const NAMES: [(&str, &str); 35] = [
    ("CreateToken", "Crear un objeto token"),
    (
        "AssignPrimaryToken",
        "Reemplazar un token de nivel de proceso",
    ),
    ("LockMemory", "Bloquear páginas en la memoria"),
    (
        "IncreaseQuota",
        "Ajustar las cuotas de la memoria para un proceso",
    ),
    ("MachineAccount", "Agregar estaciones de trabajo al dominio"),
    ("Tcb", "Actuar como parte del sistema operativo"),
    ("Security", "Administrar registro de seguridad y auditoría"),
    (
        "TakeOwnership",
        "Tomar posesión de archivos y otros objetos",
    ),
    (
        "LoadDriver",
        "Cargar y descargar controladores de dispositivo",
    ),
    (
        "SystemProfile",
        "Generar perfiles del rendimiento del sistema",
    ),
    ("Systemtime", "Cambiar la hora del sistema"),
    (
        "ProfileSingleProcess",
        "Generar perfiles de un solo proceso",
    ),
    ("IncreaseBasePriority", "Aumentar prioridad de programación"),
    ("CreatePagefile", "Crear un archivo de paginación"),
    ("CreatePermanent", "Crear objetos compartidos permanentes"),
    (
        "Backup",
        "Hacer copias de seguridad de archivos y directorios",
    ),
    ("Restore", "Restaurar archivos y directorios"),
    ("Shutdown", "Apagar el sistema"),
    ("Debug", "Depurar programas"),
    ("Audit", "Generar auditorías de seguridad"),
    ("SystemEnvironment", "Modificar valores de entorno firmware"),
    ("ChangeNotify", "Omitir comprobación de recorrido"),
    ("RemoteShutdown", "Forzar cierre desde un sistema remoto"),
    ("Undock", "Quitar equipo de la estación de acoplamiento"),
    (
        "SyncAgent",
        "Sincronizar los datos del servicio de directorio",
    ),
    (
        "EnableDelegation",
        "Confiar en el equipo y las cuentas de usuario para delegación",
    ),
    (
        "ManageVolume",
        "Realizar tareas de mantenimiento del volumen",
    ),
    (
        "Impersonate",
        "Suplantar a un cliente tras la autenticación",
    ),
    ("CreateGlobal", "Crear objetos globales"),
    (
        "TrustedCredManAccess",
        "Obtener acceso al administrador de credenciales como un llamador de confianza",
    ),
    ("Relabel", "Modificar la etiqueta de un objeto"),
    (
        "IncreaseWorkingSet",
        "Aumentar el espacio de trabajo de un proceso",
    ),
    ("TimeZone", "Cambiar la zona horaria"),
    ("CreateSymbolicLink", "Crear vínculos simbólicos"),
    (
        "DelegateSessionUserImpersonate",
        "Obtener un token de suplantación para otro usuario en la misma sesión",
    ),
];

const fn all(list: &[u32]) -> u64 {
    let (mut bits, mut at) = (0, 0);
    while at < list.len() {
        bits |= 1 << list[at];
        at += 1;
    }
    bits
}

/// Those of anyone.
const USER: u64 = all(&[
    SHUTDOWN,
    CHANGE_NOTIFY,
    UNDOCK,
    INCREASE_WORKING_SET,
    TIME_ZONE,
]);

/// And those of an administrator.
const ADMINISTRATOR: u64 = USER
    | all(&[
        INCREASE_QUOTA,
        SECURITY,
        TAKE_OWNERSHIP,
        LOAD_DRIVER,
        SYSTEM_PROFILE,
        SYSTEM_TIME,
        PROFILE_SINGLE_PROCESS,
        INCREASE_BASE_PRIORITY,
        CREATE_PAGE_FILE,
        BACKUP,
        RESTORE,
        DEBUG,
        SYSTEM_ENVIRONMENT,
        REMOTE_SHUTDOWN,
        MANAGE_VOLUME,
        IMPERSONATE,
        CREATE_GLOBAL,
        CREATE_SYMBOLIC_LINK,
        DELEGATE_SESSION,
    ]);

/// The system has them all, except for those of a company's network.
const SYSTEM: u64 = ADMINISTRATOR
    | all(&[
        CREATE_TOKEN,
        ASSIGN_PRIMARY_TOKEN,
        LOCK_MEMORY,
        TCB,
        CREATE_PERMANENT,
        AUDIT,
    ]);

/// Which ones are had with that level, a bit for each number.
pub const fn of_level(level: u32) -> u64 {
    match level {
        integrity::SYSTEM.. => SYSTEM,
        integrity::HIGH.. => ADMINISTRATOR,
        _ => USER,
    }
}

/// Which of them are already on, without asking for them.
pub const fn enabled_at_start(level: u32) -> u64 {
    const USUAL: u64 = all(&[CHANGE_NOTIFY, IMPERSONATE, CREATE_GLOBAL]);
    const OF_SYSTEM: u64 = USUAL
        | all(&[
            TCB,
            LOCK_MEMORY,
            SYSTEM_PROFILE,
            PROFILE_SINGLE_PROCESS,
            INCREASE_BASE_PRIORITY,
            CREATE_PAGE_FILE,
            CREATE_PERMANENT,
            DEBUG,
            AUDIT,
            INCREASE_WORKING_SET,
            TIME_ZONE,
            CREATE_SYMBOLIC_LINK,
            DELEGATE_SESSION,
        ]);
    match level {
        integrity::SYSTEM.. => OF_SYSTEM,
        _ => USUAL & of_level(level),
    }
}

/// The name of one, without `Se` and `Privilege`, and its text.
pub fn name(number: u32) -> Option<(&'static str, &'static str)> {
    NAMES.get(number.checked_sub(2)? as usize).copied()
}

/// The number of `SeDebugPrivilege` and the like, without looking at upper case.
pub fn number(name: &str) -> Option<u32> {
    let inner = name.get(2..name.len().checked_sub(9)?)?;
    let is_whole = name[..2].eq_ignore_ascii_case("Se")
        && name[2 + inner.len()..].eq_ignore_ascii_case("Privilege");
    let at = NAMES
        .iter()
        .position(|one| one.0.eq_ignore_ascii_case(inner));
    at.filter(|_| is_whole).map(|at| at as u32 + 2)
}
