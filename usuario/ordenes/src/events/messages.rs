//! What an event means, in words. The events of windrost have their texts here; those of the programs
//! are in the DLL or in the program that their source says in the registry.

use super::{AUDIT_FAILURE, AUDIT_SUCCESS, CLASSIC_KEY, DEVICES, Event, TASKS, level};
use crate::either;
use crate::registry::{Path, READ, until_null, wide};

pub const LOG: &str = "EventLog";
pub const CLEARED: &str = "Microsoft-Windows-Eventlog";
pub const SERVICES: &str = "Service Control Manager";
pub const AUDITING: &str = "Microsoft-Windows-Security-Auditing";
pub const SCHEDULER: &str = "Microsoft-Windows-TaskScheduler";
pub const PNP: &str = "Microsoft-Windows-Kernel-PnP";

/// Those of windrost: the source, the number, and the text in Spanish and in English. The numbers and
/// the order of the data are those of Windows.
const OWN: [(&str, u16, &str, &str); 63] = [
    (
        AUDITING,
        4656,
        "Se solicitó un identificador para un objeto.%n%nSujeto:%n\tId. de seguridad:\t%1%n\tNombre de cuenta:\t%2%n\tDominio de cuenta:\t%3%n\tId. de inicio de sesión:\t%4%n%nObjeto:%n\tServidor de objetos:\t%5%n\tTipo de objeto:\t%6%n\tNombre de objeto:\t%7%n\tId. de identificador:\t%8%n%nInformación de proceso:%n\tId. de proceso:\t%15%n\tNombre de proceso:\t%16%n%nInformación de solicitud de acceso:%n\tAccesos:\t%10%n\tMáscara de acceso:\t%12%n\tPrivilegios usados:\t%13",
        "A handle to an object was requested.%n%nSubject:%n\tSecurity ID:\t\t%1%n\tAccount Name:\t\t%2%n\tAccount Domain:\t\t%3%n\tLogon ID:\t\t%4%n%nObject:%n\tObject Server:\t\t%5%n\tObject Type:\t\t%6%n\tObject Name:\t\t%7%n\tHandle ID:\t\t%8%n%nProcess Information:%n\tProcess ID:\t\t%15%n\tProcess Name:\t\t%16%n%nAccess Request Information:%n\tAccesses:\t\t%10%n\tAccess Mask:\t\t%12%n\tPrivileges Used for Access Check:\t%13",
    ),
    (
        AUDITING,
        4657,
        "Se modificó un valor del Registro.%n%nSujeto:%n\tId. de seguridad:\t%1%n\tNombre de cuenta:\t%2%n\tDominio de cuenta:\t%3%n\tId. de inicio de sesión:\t%4%n%nObjeto:%n\tNombre de objeto:\t%5%n\tNombre de valor de objeto:\t%6%n\tId. de identificador:\t%7%n\tTipo de operación:\t%8%n%nInformación de proceso:%n\tId. de proceso:\t%13%n\tNombre de proceso:\t%14%n%nInformación de cambio:%n\tTipo de valor anterior:\t%9%n\tValor anterior:\t%10%n\tTipo de valor nuevo:\t%11%n\tValor nuevo:\t%12",
        "A registry value was modified.%n%nSubject:%n\tSecurity ID:\t\t%1%n\tAccount Name:\t\t%2%n\tAccount Domain:\t\t%3%n\tLogon ID:\t\t%4%n%nObject:%n\tObject Name:\t\t%5%n\tObject Value Name:\t%6%n\tHandle ID:\t\t%7%n\tOperation Type:\t\t%8%n%nProcess Information:%n\tProcess ID:\t\t%13%n\tProcess Name:\t\t%14%n%nChange Information:%n\tOld Value Type:\t\t%9%n\tOld Value:\t\t%10%n\tNew Value Type:\t\t%11%n\tNew Value:\t\t%12",
    ),
    (
        AUDITING,
        4658,
        "Se cerró un objeto de %1. Identificador: %2.",
        "The handle to an object was closed. Object Server: %1. Handle ID: %2.",
    ),
    (
        AUDITING,
        4660,
        "Se eliminó un objeto.%n%nSujeto:%n\tId. de seguridad:\t%1%n\tNombre de cuenta:\t%2%n\tDominio de cuenta:\t%3%n\tId. de inicio de sesión:\t%4%n%nObjeto:%n\tServidor de objetos:\t%5%n\tId. de identificador:\t%6%n%nInformación de proceso:%n\tId. de proceso:\t%7%n\tNombre de proceso:\t%8%n",
        "An object was deleted.%n%nSubject:%n\tSecurity ID:\t\t%1%n\tAccount Name:\t\t%2%n\tAccount Domain:\t\t%3%n\tLogon ID:\t\t%4%n%nObject:%n\tObject Server:\t\t%5%n\tHandle ID:\t\t%6%n%nProcess Information:%n\tProcess ID:\t\t%7%n\tProcess Name:\t\t%8%n",
    ),
    (
        AUDITING,
        4663,
        "Se intentó obtener acceso a un objeto.%n%nSujeto:%n\tId. de seguridad:\t%1%n\tNombre de cuenta:\t%2%n\tDominio de cuenta:\t%3%n\tId. de inicio de sesión:\t%4%n%nObjeto:%n\tServidor de objetos:\t%5%n\tTipo de objeto:\t%6%n\tNombre de objeto:\t%7%n\tId. de identificador:\t%8%n%nInformación de proceso:%n\tId. de proceso:\t%11%n\tNombre de proceso:\t%12%n%nInformación de solicitud de acceso:%n\tAccesos:\t%9%n\tMáscara de acceso:\t%10",
        "An attempt was made to access an object.%n%nSubject:%n\tSecurity ID:\t\t%1%n\tAccount Name:\t\t%2%n\tAccount Domain:\t\t%3%n\tLogon ID:\t\t%4%n%nObject:%n\tObject Server:\t\t%5%n\tObject Type:\t\t%6%n\tObject Name:\t\t%7%n\tHandle ID:\t\t%8%n%nProcess Information:%n\tProcess ID:\t\t%11%n\tProcess Name:\t\t%12%n%nAccess Request Information:%n\tAccesses:\t\t%9%n\tAccess Mask:\t\t%10",
    ),
    (
        AUDITING,
        4673,
        "Se llamó a un servicio con privilegios de %1. Servicio: %2. Privilegios: %3.",
        "A privileged service was called. Object Server: %1. Service: %2. Privileges: %3.",
    ),
    (
        AUDITING,
        4674,
        "Se usó un objeto de %1 con privilegios. Identificador: %2. Permisos: %3. Privilegios: %4.",
        "An operation was attempted on a privileged object. Object Server: %1. Handle ID: %2. Access Mask: %3. Privileges: %4.",
    ),
    (
        AUDITING,
        4719,
        "Se cambió la directiva de auditoría del sistema.%n%nSujeto:%n\tId. de seguridad:\t%1%n\tNombre de cuenta:\t%2%n\tDominio de cuenta:\t%3%n\tId. de inicio de sesión:\t%4%n%nDirectiva de auditoría:%n\tCategoría:\t%5%n\tSubcategoría:\t%6%n\tGUID de subcategoría:\t%7%n\tCambios:\t%8",
        "System audit policy was changed.%n%nSubject:%n\tSecurity ID:\t\t%1%n\tAccount Name:\t\t%2%n\tAccount Domain:\t\t%3%n\tLogon ID:\t\t%4%n%nAudit Policy Change:%n\tCategory:\t\t%5%n\tSubcategory:\t\t%6%n\tSubcategory GUID:\t%7%n\tChanges:\t\t%8",
    ),
    (
        AUDITING,
        4800,
        "Se bloqueó el equipo. Usuario: %1.",
        "The workstation was locked. Account Name: %1.",
    ),
    (
        AUDITING,
        4801,
        "Se desbloqueó el equipo. Usuario: %1.",
        "The workstation was unlocked. Account Name: %1.",
    ),
    (
        CLEARED,
        1101,
        "Se perdieron sucesos de auditoría antes de poder anotarlos.",
        "Audit events have been dropped by the transport.",
    ),
    (
        LOG,
        6005,
        "Se inició el servicio de registro de eventos.",
        "The Event log service was started.",
    ),
    (
        LOG,
        6006,
        "Se detuvo el servicio de registro de eventos.",
        "The Event log service was stopped.",
    ),
    (
        LOG,
        6008,
        "El equipo se apagó de forma inesperada la última vez.",
        "The previous system shutdown was unexpected.",
    ),
    (LOG, 6009, "windrost %1.", "windrost %1."),
    (
        CLEARED,
        104,
        "Se borró el registro %1.",
        "The %1 log file was cleared.",
    ),
    (
        CLEARED,
        1102,
        "Se borró el registro de seguridad.",
        "The audit log was cleared.",
    ),
    (
        SERVICES,
        7000,
        "El servicio %1 no pudo iniciarse. Error: %2",
        "The %1 service failed to start due to the following error: %n%2",
    ),
    (
        SERVICES,
        7001,
        "El servicio %1 depende de %2, que no pudo iniciarse. Error: %3",
        "The %1 service depends on the %2 service which failed to start because of the following error: %n%3",
    ),
    (
        SERVICES,
        7009,
        "Se agotó el tiempo (%1 milisegundos) para que el servicio %2 respondiera.",
        "A timeout was reached (%1 milliseconds) while waiting for the %2 service to connect.",
    ),
    (
        SERVICES,
        7023,
        "El servicio %1 terminó con el error: %2",
        "The %1 service terminated with the following error: %n%2",
    ),
    (
        SERVICES,
        7031,
        "El servicio %1 terminó de forma inesperada. Ha pasado %2 veces. En %3 milisegundos se hará esto: %5.",
        "The %1 service terminated unexpectedly.  It has done this %2 time(s).  The following corrective action will be taken in %3 milliseconds: %5.",
    ),
    (
        SERVICES,
        7034,
        "El servicio %1 terminó de forma inesperada. Ha pasado %2 veces.",
        "The %1 service terminated unexpectedly.  It has done this %2 time(s).",
    ),
    (
        SERVICES,
        7036,
        "El servicio %1 pasó al estado %2.",
        "The %1 service entered the %2 state.",
    ),
    (
        SERVICES,
        7040,
        "El tipo de inicio del servicio %1 pasó de %2 a %3.",
        "The start type of the %1 service was changed from %2 to %3.",
    ),
    (
        SERVICES,
        7045,
        "Se instaló un servicio.%n%nNombre: %1%nArchivo: %2%nTipo: %3%nInicio: %4%nCuenta: %5",
        "A service was installed in the system.%n%nService Name:  %1%nService File Name:  %2%nService Type:  %3%nService Start Type:  %4%nService Account:  %5",
    ),
    (
        SCHEDULER,
        100,
        "Se inició la instancia «%3» de la tarea «%1» para el usuario «%2».",
        "Task Scheduler started \"%3\" instance of the \"%1\" task for user \"%2\".",
    ),
    (
        SCHEDULER,
        101,
        "No se pudo iniciar la tarea «%1» para el usuario «%2». Error: %3.",
        "Task Scheduler failed to start \"%1\" task for user \"%2\". Additional Data: Error Value: %3.",
    ),
    (
        SCHEDULER,
        102,
        "Terminó la instancia «%3» de la tarea «%1» para el usuario «%2».",
        "Task Scheduler successfully finished \"%3\" instance of the \"%1\" task for user \"%2\".",
    ),
    (
        SCHEDULER,
        106,
        "El usuario «%2» registró la tarea «%1».",
        "User \"%2\"  registered Task Scheduler task \"%1\"",
    ),
    (
        SCHEDULER,
        107,
        "La instancia «%2» de la tarea «%1» empezó porque llegó su hora.",
        "Task Scheduler launched \"%2\" instance of task \"%1\" due to a time trigger condition.",
    ),
    (
        SCHEDULER,
        108,
        "La instancia «%2» de la tarea «%1» empezó por un evento.",
        "Task Scheduler launched \"%2\" instance of task \"%1\" according to an event trigger.",
    ),
    (
        SCHEDULER,
        109,
        "La instancia «%2» de la tarea «%1» empezó al registrarla.",
        "Task Scheduler launched \"%2\" instance of task \"%1\" according to a registration trigger.",
    ),
    (
        SCHEDULER,
        110,
        "El usuario «%3» ejecutó la instancia «%2» de la tarea «%1».",
        "Task Scheduler launched \"%2\" instance of task \"%1\"  for user \"%3\" .",
    ),
    (
        SCHEDULER,
        111,
        "Se detuvo la instancia «%2» de la tarea «%1».",
        "Task Scheduler terminated \"%2\"  instance of the \"%1\"  task.",
    ),
    (
        SCHEDULER,
        117,
        "La instancia «%2» de la tarea «%1» empezó porque nadie usaba el equipo.",
        "Task Scheduler launched \"%2\" instance of task \"%1\" due to an idle condition.",
    ),
    (
        SCHEDULER,
        118,
        "La instancia «%2» de la tarea «%1» empezó al arrancar el equipo.",
        "Task Scheduler launched \"%2\" instance of task \"%1\" due to system startup.",
    ),
    (
        SCHEDULER,
        119,
        "La instancia «%3» de la tarea «%1» empezó porque entró el usuario «%2».",
        "Task Scheduler launched \"%3\" instance of task \"%1\" due to user \"%2\" logon.",
    ),
    (
        SCHEDULER,
        120,
        "La instancia «%3» de la tarea «%1» empezó porque «%2» se conectó en este equipo.",
        "Task Scheduler launched \"%3\" instance of task \"%1\" due to user \"%2\" connecting to the local console.",
    ),
    (
        SCHEDULER,
        121,
        "La instancia «%3» de la tarea «%1» empezó porque «%2» se desconectó de este equipo.",
        "Task Scheduler launched \"%3\" instance of task \"%1\" due to user \"%2\" disconnecting from the local console.",
    ),
    (
        SCHEDULER,
        122,
        "La instancia «%3» de la tarea «%1» empezó porque «%2» se conectó desde otro equipo.",
        "Task Scheduler launched \"%3\" instance of task \"%1\" due to user \"%2\" remotely connecting.",
    ),
    (
        SCHEDULER,
        123,
        "La instancia «%3» de la tarea «%1» empezó porque «%2» se desconectó desde otro equipo.",
        "Task Scheduler launched \"%3\" instance of task \"%1\" due to user \"%2\" remotely disconnecting.",
    ),
    (
        SCHEDULER,
        124,
        "La instancia «%3» de la tarea «%1» empezó porque «%2» bloqueó el equipo.",
        "Task Scheduler launched \"%3\" instance of task \"%1\" due to user \"%2\" locking the computer.",
    ),
    (
        SCHEDULER,
        125,
        "La instancia «%3» de la tarea «%1» empezó porque «%2» desbloqueó el equipo.",
        "Task Scheduler launched \"%3\" instance of task \"%1\" due to user \"%2\" unlocking the computer.",
    ),
    (
        SCHEDULER,
        129,
        "La tarea «%1» abrió «%2», con el número de proceso %3.",
        "Task Scheduler launch task \"%1\" , instance \"%2\"  with process ID %3.",
    ),
    (
        SCHEDULER,
        140,
        "El usuario «%2» cambió la tarea «%1».",
        "User \"%2\"  updated Task Scheduler task \"%1\"",
    ),
    (
        SCHEDULER,
        141,
        "El usuario «%2» eliminó la tarea «%1».",
        "User \"%2\"  deleted Task Scheduler task \"%1\"",
    ),
    (
        SCHEDULER,
        142,
        "El usuario «%2» deshabilitó la tarea «%1».",
        "User \"%2\"  disabled Task Scheduler task \"%1\"",
    ),
    (
        SCHEDULER,
        153,
        "No se inició la tarea «%1» porque pasó su hora.",
        "Task Scheduler did not launch task \"%1\"  as it missed its schedule. Consider using the configuration option to start the task when available, if schedule is missed.",
    ),
    (
        SCHEDULER,
        200,
        "La instancia «%3» de la tarea «%1» abrió «%2».",
        "Task Scheduler launched action \"%2\" in instance \"%3\" of task \"%1\".",
    ),
    (
        SCHEDULER,
        201,
        "Terminó «%2» en la instancia «%3» de la tarea «%1», con el código %4.",
        "Task Scheduler successfully completed task \"%1\" , instance \"%3\" , action \"%2\" with return code %4.",
    ),
    (
        SCHEDULER,
        203,
        "No se pudo abrir «%3» en la instancia «%2» de la tarea «%1». Error: %4.",
        "Task Scheduler failed to launch action \"%3\" in instance \"%2\" of task \"%1\". Additional Data: Error Value: %4.",
    ),
    (
        SCHEDULER,
        322,
        "No se inició la tarea «%1» porque la instancia «%2» ya se está ejecutando.",
        "Task Scheduler did not launch task \"%1\" because instance \"%2\"  of the same task is already running.",
    ),
    (
        SCHEDULER,
        323,
        "Se detuvo la instancia «%2» de la tarea «%1» para iniciar la instancia «%3».",
        "Task Scheduler stopped instance \"%2\"  of task \"%1\"  in order to launch new instance \"%3\" .",
    ),
    (
        SCHEDULER,
        324,
        "La instancia «%2» de la tarea «%1» espera a que termine la instancia «%3».",
        "Task Scheduler queued instance \"%2\"  of task \"%1\"  and will launch it as soon as instance \"%3\"  completes.",
    ),
    (
        SCHEDULER,
        326,
        "No se inició la tarea «%1» porque el equipo usa la batería.",
        "Task Scheduler did not launch task \"%1\"  because computer is running on batteries.",
    ),
    (
        SCHEDULER,
        327,
        "Se detuvo la instancia «%2» de la tarea «%1» porque el equipo usa la batería.",
        "Task Scheduler stopped instance \"%2\"  of task \"%1\"  because the computer is switching to battery power.",
    ),
    (
        SCHEDULER,
        328,
        "Se detuvo la instancia «%2» de la tarea «%1» porque alguien usa el equipo.",
        "Task Scheduler stopped instance \"%2\"  of task \"%1\"  because computer is no longer idle.",
    ),
    (
        SCHEDULER,
        329,
        "Se detuvo la instancia «%2» de la tarea «%1» porque duró demasiado.",
        "Task Scheduler terminated \"%2\"  instance of the \"%1\"  task because it exceeded the time allocated for execution, as configured in the task definition.",
    ),
    (
        SCHEDULER,
        332,
        "No se inició la tarea «%1» porque no se cumplían sus condiciones.",
        "Task Scheduler did not launch task \"%1\"  because its conditions were not met.",
    ),
    (
        PNP,
        400,
        "Se configuró el dispositivo %1.%n%nNombre del controlador: %2%nGUID de clase: %3%nFecha del controlador: %4%nVersión del controlador: %5%nProveedor del controlador: %6%nSección del controlador: %8%nId. de dispositivo coincidente: %10%nEstado: %13%nDispositivo primario: %14",
        "Device %1 was configured.%n%nDriver Name: %2%nClass Guid: %3%nDriver Date: %4%nDriver Version: %5%nDriver Provider: %6%nDriver Section: %8%nMatching Device Id: %10%nStatus: %13%nParent Device: %14",
    ),
    (
        PNP,
        410,
        "Se inició el dispositivo %1.%n%nNombre del controlador: %2%nGUID de clase: %3%nServicio: %4%nFiltros inferiores: %5%nFiltros superiores: %6",
        "Device %1 was started.%n%nDriver Name: %2%nClass Guid: %3%nService: %4%nLower Filters: %5%nUpper Filters: %6",
    ),
    (
        PNP,
        411,
        "El dispositivo %1 tuvo un problema al iniciarse.%n%nNombre del controlador: %2%nGUID de clase: %3%nServicio: %4%nFiltros inferiores: %5%nFiltros superiores: %6%nProblema: %7%nEstado: %8",
        "Device %1 had a problem starting.%n%nDriver Name: %2%nClass Guid: %3%nService: %4%nLower Filters: %5%nUpper Filters: %6%nProblem: %7%nProblem Status: %8",
    ),
];

/// What the events of the audit say with the number of a text, as `%%4416`.
const NAMED: [(u32, &str, &str); 43] = [
    (1537, "DELETE", "DELETE"),
    (1538, "READ_CONTROL", "READ_CONTROL"),
    (1539, "WRITE_DAC", "WRITE_DAC"),
    (1540, "WRITE_OWNER", "WRITE_OWNER"),
    (1541, "SYNCHRONIZE", "SYNCHRONIZE"),
    (1542, "ACCESS_SYS_SEC", "ACCESS_SYS_SEC"),
    (1872, "REG_NONE", "REG_NONE"),
    (1873, "REG_SZ", "REG_SZ"),
    (1874, "REG_EXPAND_SZ", "REG_EXPAND_SZ"),
    (1875, "REG_BINARY", "REG_BINARY"),
    (1876, "REG_DWORD", "REG_DWORD"),
    (1877, "REG_DWORD_BIG_ENDIAN", "REG_DWORD_BIG_ENDIAN"),
    (1878, "REG_LINK", "REG_LINK"),
    (1879, "REG_MULTI_SZ", "REG_MULTI_SZ"),
    (1880, "REG_RESOURCE_LIST", "REG_RESOURCE_LIST"),
    (
        1881,
        "REG_FULL_RESOURCE_DESCRIPTOR",
        "REG_FULL_RESOURCE_DESCRIPTOR",
    ),
    (
        1882,
        "REG_RESOURCE_REQUIREMENTS_LIST",
        "REG_RESOURCE_REQUIREMENTS_LIST",
    ),
    (1883, "REG_QWORD", "REG_QWORD"),
    (
        1904,
        "Se creó un nuevo valor del Registro",
        "New registry value created",
    ),
    (
        1905,
        "Se modificó un valor existente del Registro",
        "Existing registry value modified",
    ),
    (
        1906,
        "Se eliminó un valor del Registro",
        "Registry value deleted",
    ),
    (
        4416,
        "ReadData (o ListDirectory)",
        "ReadData (or ListDirectory)",
    ),
    (4417, "WriteData (o AddFile)", "WriteData (or AddFile)"),
    (
        4418,
        "AppendData (o AddSubdirectory)",
        "AppendData (or AddSubdirectory or CreatePipeInstance)",
    ),
    (4419, "ReadEA", "ReadEA"),
    (4420, "WriteEA", "WriteEA"),
    (4421, "Ejecutar o atravesar", "Execute/Traverse"),
    (4422, "DeleteChild", "DeleteChild"),
    (4423, "ReadAttributes", "ReadAttributes"),
    (4424, "WriteAttributes", "WriteAttributes"),
    (4432, "Consultar valor de clave", "Query key value"),
    (4433, "Establecer valor de clave", "Set key value"),
    (4434, "Crear subclave", "Create sub-key"),
    (4435, "Enumerar subclaves", "Enumerate sub-keys"),
    (
        4436,
        "Notificar cambios en las claves",
        "Notify about changes to keys",
    ),
    (4437, "Crear vínculo", "Create Link"),
    (8274, "Acceso a objetos", "Object Access"),
    (8448, "Se quitó Aciertos", "Success removed"),
    (8449, "Se agregó Aciertos", "Success Added"),
    (8450, "Se quitó Errores", "Failure removed"),
    (8451, "Se agregó Errores", "Failure added"),
    (12800, "Sistema de archivos", "File System"),
    (12801, "Registro", "Registry"),
];

/// Puts their texts in place of the numbers.
fn with_names(text: &str) -> String {
    const DIGITS: &str = "0123456789";
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once("%%") {
        result += before;
        let end = after
            .find(|one| !DIGITS.contains(one))
            .unwrap_or(after.len());
        let number = after[..end].parse().ok();
        let found = NAMED.iter().find(|one| Some(one.0) == number);
        match found {
            Some((_, spanish, english)) => result += either!(spanish, english),
            None => result += &format!("%%{}", &after[..end]),
        }
        rest = &after[end..];
    }
    result + rest
}

/// The program whose events say whatever is wanted.
const FREE: &str = "eventcreate.exe";

/// Whether they are of windrost.
pub fn is_own(source: &str) -> bool {
    OWN.iter().any(|one| one.0.eq_ignore_ascii_case(source))
}

/// Puts the data in a text of a message table: `%1`, `%2!s!`, `%n`…
pub fn fill(text: &str, data: &[&str]) -> String {
    let mut result = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        result += before;
        let digits = after.bytes().take(2).take_while(u8::is_ascii_digit).count();
        if after.starts_with('0') {
            // The end of the text, without a line break.
            return result;
        }
        if digits > 0 {
            let at: usize = after[..digits].parse().unwrap_or(0);
            rest = &after[digits..];
            if let Some((_, after)) = rest.strip_prefix('!').and_then(|rest| rest.split_once('!')) {
                rest = after;
            }
            match data.get(at - 1) {
                Some(value) => result += value,
                None => result += &format!("%{at}"),
            }
            continue;
        }
        let Some(letter) = after.chars().next() else {
            result.push('%');
            rest = "";
            break;
        };
        match letter {
            'n' => result += "\r\n",
            'r' => result.push('\r'),
            't' => result.push('\t'),
            'b' => result.push(' '),
            // `%%5` is a text of another file, and stays as it is.
            '%' => result.push('%'),
            letter => result.push(letter),
        }
        rest = &after[letter.len_utf8()..];
    }
    result + rest
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn FormatMessageW(
        flags: u32,
        source: usize,
        id: u32,
        language: u32,
        target: *mut u16,
        size: u32,
        arguments: usize,
    ) -> u32;
    fn FreeLibrary(module: usize) -> i32;
    fn LoadLibraryExW(name: *const u16, file: usize, flags: u32) -> usize;
}

/// A text of the message table of a file, as it is there.
pub fn from_file(file: &str, id: u32) -> Option<String> {
    const AS_DATA: u32 = 0x22;
    const AS_IT_IS: u32 = 0x200;
    const OF_MODULE: u32 = 0x800;
    let mut text = vec![0; 0x8000];
    // SAFETY: the texts end in a null, and what fits is stated.
    let count = unsafe {
        let module = LoadLibraryExW(wide(file).as_ptr(), 0, AS_DATA);
        if module == 0 {
            return None;
        }
        let size = text.len() as u32;
        let flags = AS_IT_IS | OF_MODULE;
        let count = FormatMessageW(flags, module, id, 0, text.as_mut_ptr(), size, 0);
        FreeLibrary(module);
        count
    };
    (count > 0).then(|| until_null(&text))
}

/// The files that a source says in the registry that have its texts.
pub fn files_of(channel: &str, source: &str) -> Vec<String> {
    let key = Path::parse(CLASSIC_KEY).map(|key| key.child(channel).child(source));
    let value = key
        .and_then(|key| key.open(READ).ok())
        .and_then(|key| key.value("EventMessageFile").ok());
    let text = value.map_or(String::new(), |value| {
        until_null(&crate::registry::units(&value.data))
    });
    let files = text.split(';').map(str::trim);
    files.filter(|file| !file.is_empty()).map(expand).collect()
}

/// The sources that there are, each one with its channel: those of windrost and those of the registry.
pub fn publishers() -> Vec<(String, String)> {
    let channel = |source| match source {
        SCHEDULER => TASKS,
        PNP => DEVICES,
        AUDITING => super::SECURITY,
        _ => super::SYSTEM,
    };
    let own = [LOG, CLEARED, SERVICES, SCHEDULER, PNP, AUDITING];
    let mut all: Vec<_> = own
        .map(|one| (one.to_owned(), channel(one).to_owned()))
        .into();
    let Some(root) = Path::parse(CLASSIC_KEY) else {
        return all;
    };
    let children = |path: &Path| {
        let key = path.open(READ).ok();
        key.and_then(|key| key.children().ok()).unwrap_or_default()
    };
    for log in children(&root) {
        let sources = children(&root.child(&log)).into_iter();
        all.extend(sources.map(|source| (source, log.clone())));
    }
    all
}

/// `%SystemRoot%` and the like.
fn expand(text: &str) -> String {
    let mut parts = text.split('%');
    let mut result = parts.next().unwrap_or_default().to_owned();
    while let Some(name) = parts.next() {
        match (std::env::var(name), parts.next()) {
            (Ok(value), Some(after)) => result += &(value + after),
            (_, Some(after)) => result += &format!("%{name}%{after}"),
            (_, None) => result += &format!("%{name}"),
        }
    }
    result
}

/// The text of an event. `None` if its source does not say it.
pub fn text(event: &Event) -> Option<String> {
    let data: Vec<&str> = event.data.iter().map(|(_, value)| value.as_str()).collect();
    let own = OWN
        .iter()
        .find(|one| one.1 == event.id && one.0.eq_ignore_ascii_case(&event.provider));
    let found = match own {
        Some(&(_, _, spanish, english)) => either!(spanish, english).to_owned(),
        None => {
            let files = files_of(&event.channel, &event.provider);
            // All of those of `eventcreate` are what it is told.
            let is_free = |file: &String| file.to_lowercase().ends_with(FREE);
            if (1..=1000).contains(&event.id) && files.iter().any(is_free) {
                return event.data.first().map(|(_, value)| value.clone());
            }
            files
                .iter()
                .find_map(|file| from_file(file, event.full_id()))?
        }
    };
    let text = fill(&found, &data);
    let text = match own {
        // Only these have them: the others may say that because it is what they want to say.
        Some(_) if event.provider == AUDITING => with_names(&text),
        _ => text,
    };
    Some(text.trim_end().to_owned())
}

/// The text, or what Windows says when there is none.
pub fn text_or_data(event: &Event) -> String {
    text(event).unwrap_or_else(|| {
        let (id, source) = (event.id, &event.provider);
        let mut text = either!(
            format!(
                "No se encuentra la descripción del evento {id} del origen {source}. El evento \
                 tenía estos datos:"
            ),
            format!(
                "The description for Event ID {id} from source {source} cannot be found. The \
                 following information was included with the event:"
            )
        );
        text += "\r\n";
        for (name, value) in &event.data {
            text += "\r\n";
            if !name.is_empty() {
                text += &format!("{name}: ");
            }
            text += value;
        }
        text
    })
}

pub fn level_text(event: &Event) -> &'static str {
    match event.level {
        level::CRITICAL => either!("Crítico", "Critical"),
        level::ERROR => "Error",
        level::WARNING => either!("Advertencia", "Warning"),
        level::VERBOSE => either!("Detallado", "Verbose"),
        _ if event.keywords & AUDIT_FAILURE != 0 => {
            either!("Error de auditoría", "Audit Failure")
        }
        _ if event.keywords & AUDIT_SUCCESS != 0 => {
            either!("Auditoría correcta", "Audit Success")
        }
        _ => either!("Información", "Information"),
    }
}

/// What the task of an event is called, or nothing.
pub fn task_text(event: &Event) -> &'static str {
    if event.channel == DEVICES {
        return match event.id {
            400 => either!("Dispositivo configurado", "Device configured"),
            410 => either!("Dispositivo iniciado", "Device started"),
            411 => either!("Dispositivo no iniciado", "Device not started"),
            _ => "",
        };
    }
    if event.channel != TASKS {
        return "";
    }
    match event.id {
        100 => either!("Tarea iniciada", "Task Started"),
        101 => either!("No se pudo iniciar la tarea", "Task Start Failed"),
        102 => either!("Tarea completada", "Task completed"),
        106 => either!("Tarea registrada", "Task registered"),
        107 => either!("Iniciada por la hora", "Task triggered on scheduler"),
        108 => either!("Iniciada por un evento", "Task triggered on event"),
        109 => either!("Iniciada al registrarla", "Task triggered by registration"),
        110 => either!("Iniciada por un usuario", "Task triggered by user"),
        111 => either!("Tarea detenida", "Task terminated"),
        117 => either!("Iniciada por inactividad", "Task triggered on idle"),
        118 => either!("Iniciada al arrancar", "Task triggered by computer startup"),
        119 => either!("Iniciada al entrar", "Task triggered on logon"),
        120..=125 => either!(
            "Iniciada por un cambio de sesión",
            "Task triggered by session change"
        ),
        129 => either!("Proceso creado", "Created Task Process"),
        140 => either!("Tarea cambiada", "Task registration updated"),
        141 => either!("Tarea eliminada", "Task registration deleted"),
        142 => either!("Tarea deshabilitada", "Task disabled"),
        153 => either!("Pasó su hora", "Missed task start rejected"),
        200 => either!("Acción iniciada", "Action started"),
        201 => either!("Acción completada", "Action completed"),
        203 => either!("No se pudo iniciar la acción", "Action failed to start"),
        322 => either!(
            "Ya se estaba ejecutando",
            "Launch request ignored, instance already running"
        ),
        324 => either!("En cola", "Launch request queued, instance already running"),
        323 | 327..=329 => either!("Tarea detenida", "Task stopping"),
        326 | 332 => either!("No se cumplían las condiciones", "Launch condition not met"),
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_are_filled() {
        let fill = |text| fill(text, &["one", "two"]);
        assert_eq!(fill("%1 and %2!s!.%n%%5 100%"), "one and two.\r\n%5 100%");
        assert_eq!(fill("%3 %1%0 rest"), "%3 one");
        assert_eq!(fill("%"), "%");
    }

    #[test]
    fn those_of_mi_os() {
        let event = Event {
            provider: SERVICES.into(),
            id: 7036,
            data: [("param1", "Own"), ("param2", "running")]
                .map(|(name, value)| (name.into(), value.into()))
                .into(),
            ..Event::default()
        };
        let text = text(&event).unwrap();
        assert!(text.contains("Own") && text.contains("running"), "{text}");
        for (at, one) in OWN.iter().enumerate() {
            let other = OWN[..at]
                .iter()
                .find(|other| (other.0, other.1) == (one.0, one.1));
            assert!(other.is_none(), "{} {}", one.0, one.1);
        }
    }
}
