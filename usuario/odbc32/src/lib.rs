//! `odbc32.dll`: the databases that Windows opens for programs. Each kind of database needs its own driver, and
//! windrost has none, so there is nothing to connect to. Programs are told so, in the same way as on a Windows
//! without that driver.

#![no_std]
#![allow(non_snake_case)]
// The caller guarantees the pointers, as in any function of Windows.
#![allow(clippy::missing_safety_doc)]

comun::runtime!();
comun::numbers_above!(300);

#[unsafe(no_mangle)]
pub extern "system" fn inicio_odbc32(_module: u64, _reason: u32, _reserved: u64) -> i32 {
    1
}

// Many programs look them up by number.
comun::numbered! {
    SQLAllocConnect: connection = 1;
    SQLAllocEnv: environment = 2;
    SQLAllocStmt: not_connected = 3;
    SQLBindCol: not_connected = 4;
    SQLCancel: not_connected = 5;
    SQLColAttributes: not_connected = 6;
    SQLConnect: no_driver = 7;
    SQLDescribeCol: not_connected = 8;
    SQLDisconnect: not_connected = 9;
    SQLError: not_connected = 10;
    SQLExecDirect: not_connected = 11;
    SQLExecute: not_connected = 12;
    SQLFetch: not_connected = 13;
    SQLFreeConnect: done = 14;
    SQLFreeEnv: done = 15;
    SQLFreeStmt: not_connected = 16;
    SQLGetCursorName: not_connected = 17;
    SQLNumResultCols: not_connected = 18;
    SQLPrepare: not_connected = 19;
    SQLRowCount: not_connected = 20;
    SQLSetCursorName: not_connected = 21;
    SQLSetParam: not_connected = 22;
    SQLTransact: not_connected = 23;
    SQLAllocHandle: handle = 24;
    SQLBindParam: not_connected = 25;
    SQLCloseCursor: not_connected = 26;
    SQLColAttribute: not_connected = 27;
    SQLCopyDesc: not_connected = 28;
    SQLEndTran: not_connected = 29;
    SQLFetchScroll: not_connected = 30;
    SQLFreeHandle: done = 31;
    SQLGetConnectAttr: not_connected = 32;
    SQLGetDescField: not_connected = 33;
    SQLGetDescRec: not_connected = 34;
    SQLGetDiagField: not_connected = 35;
    SQLGetDiagRec: reason = 36;
    SQLGetEnvAttr: not_connected = 37;
    SQLGetStmtAttr: not_connected = 38;
    SQLSetConnectAttr: done = 39;
    SQLColumns: not_connected = 40;
    SQLDriverConnect: no_driver = 41;
    SQLGetConnectOption: not_connected = 42;
    SQLGetData: not_connected = 43;
    SQLGetFunctions: not_connected = 44;
    SQLGetInfo: not_connected = 45;
    SQLGetStmtOption: not_connected = 46;
    SQLGetTypeInfo: not_connected = 47;
    SQLParamData: not_connected = 48;
    SQLPutData: not_connected = 49;
    SQLSetConnectOption: done = 50;
    SQLSetStmtOption: not_connected = 51;
    SQLSpecialColumns: not_connected = 52;
    SQLStatistics: not_connected = 53;
    SQLTables: not_connected = 54;
    SQLBrowseConnect: no_driver = 55;
    SQLColumnPrivileges: not_connected = 56;
    SQLDataSources: no_more = 57;
    SQLDescribeParam: not_connected = 58;
    SQLExtendedFetch: not_connected = 59;
    SQLForeignKeys: not_connected = 60;
    SQLMoreResults: not_connected = 61;
    SQLNativeSql: not_connected = 62;
    SQLNumParams: not_connected = 63;
    SQLParamOptions: not_connected = 64;
    SQLPrimaryKeys: not_connected = 65;
    SQLProcedureColumns: not_connected = 66;
    SQLProcedures: not_connected = 67;
    SQLSetPos: not_connected = 68;
    SQLSetScrollOptions: not_connected = 69;
    SQLTablePrivileges: not_connected = 70;
    SQLDrivers: no_more = 71;
    SQLBindParameter: not_connected = 72;
    SQLSetDescField: not_connected = 73;
    SQLSetDescRec: not_connected = 74;
    SQLSetEnvAttr: done = 75;
    SQLSetStmtAttr: not_connected = 76;
    SQLAllocHandleStd: handle = 77;
    SQLColAttributesW: not_connected = 106;
    SQLConnectW: no_driver = 107;
    SQLDescribeColW: not_connected = 108;
    SQLErrorW: not_connected = 110;
    SQLExecDirectW: not_connected = 111;
    SQLGetCursorNameW: not_connected = 117;
    SQLPrepareW: not_connected = 119;
    SQLSetCursorNameW: not_connected = 121;
    SQLColAttributeW: not_connected = 127;
    SQLGetConnectAttrW: not_connected = 132;
    SQLGetDescFieldW: not_connected = 133;
    SQLGetDescRecW: not_connected = 134;
    SQLGetDiagFieldW: not_connected = 135;
    SQLGetDiagRecW: reason_wide = 136;
    SQLGetStmtAttrW: not_connected = 138;
    SQLSetConnectAttrW: done = 139;
    SQLColumnsW: not_connected = 140;
    SQLDriverConnectW: no_driver = 141;
    SQLGetConnectOptionW: not_connected = 142;
    SQLGetInfoW: not_connected = 145;
    SQLGetTypeInfoW: not_connected = 147;
    SQLSetConnectOptionW: done = 150;
    SQLSpecialColumnsW: not_connected = 152;
    SQLStatisticsW: not_connected = 153;
    SQLTablesW: not_connected = 154;
    SQLBrowseConnectW: no_driver = 155;
    SQLColumnPrivilegesW: not_connected = 156;
    SQLDataSourcesW: no_more = 157;
    SQLForeignKeysW: not_connected = 160;
    SQLNativeSqlW: not_connected = 162;
    SQLPrimaryKeysW: not_connected = 165;
    SQLProcedureColumnsW: not_connected = 166;
    SQLProceduresW: not_connected = 167;
    SQLTablePrivilegesW: not_connected = 170;
    SQLDriversW: no_more = 171;
    SQLSetDescFieldW: not_connected = 173;
    SQLSetStmtAttrW: not_connected = 176;
}

const SUCCESS: i16 = 0;
const NO_DATA: i16 = 100;
const ERROR: i16 = -1;
const INVALID_HANDLE: i16 = -2;

/// What there is: what both kinds of handle point to. Nothing is kept in them.
static ENVIRONMENT: u8 = 1;
static CONNECTION: u8 = 2;

unsafe extern "system" fn environment(target: *mut *const u8) -> i16 {
    unsafe { give(&ENVIRONMENT, target) }
}

unsafe extern "system" fn connection(_environment: u64, target: *mut *const u8) -> i16 {
    unsafe { give(&CONNECTION, target) }
}

unsafe extern "system" fn handle(kind: i16, _from: u64, target: *mut *const u8) -> i16 {
    match kind {
        1 => unsafe { give(&ENVIRONMENT, target) },
        2 => unsafe { give(&CONNECTION, target) },
        // Those of the statements need a connection.
        _ => INVALID_HANDLE,
    }
}

unsafe fn give(what: &'static u8, target: *mut *const u8) -> i16 {
    if target.is_null() {
        return ERROR;
    }
    unsafe { target.write(what) };
    SUCCESS
}

extern "system" fn done() -> i16 {
    SUCCESS
}

/// There are neither drivers nor databases in the list.
extern "system" fn no_more() -> i16 {
    NO_DATA
}

/// `reason` says why.
extern "system" fn no_driver() -> i16 {
    ERROR
}

extern "system" fn not_connected() -> i16 {
    INVALID_HANDLE
}

const STATE: &str = "IM002";
const MESSAGE: &str =
    "[windrost][ODBC] No se encuentra el origen de datos ni hay un controlador predeterminado";

unsafe extern "system" fn reason(
    _kind: i16,
    _handle: u64,
    number: i16,
    state: *mut u8,
    native: *mut i32,
    message: *mut u8,
    size: i16,
    length: *mut i16,
) -> i16 {
    unsafe { explain(number, state, native, message, size, length, |byte| byte) }
}

unsafe extern "system" fn reason_wide(
    _kind: i16,
    _handle: u64,
    number: i16,
    state: *mut u16,
    native: *mut i32,
    message: *mut u16,
    size: i16,
    length: *mut i16,
) -> i16 {
    unsafe { explain(number, state, native, message, size, length, u16::from) }
}

/// The only error there can be: the one of `no_driver`.
unsafe fn explain<T: Default>(
    number: i16,
    state: *mut T,
    native: *mut i32,
    message: *mut T,
    size: i16,
    length: *mut i16,
    letter: impl Fn(u8) -> T,
) -> i16 {
    const WITH_INFORMATION: i16 = 1;
    if number != 1 {
        return NO_DATA;
    }
    let write = |text: &str, target: *mut T, room: usize| {
        if target.is_null() || room == 0 {
            return;
        }
        let count = text.len().min(room - 1);
        for (at, byte) in text.bytes().take(count).enumerate() {
            unsafe { target.add(at).write(letter(byte)) };
        }
        unsafe { target.add(count).write(T::default()) };
    };
    let room = usize::try_from(size).unwrap_or(0);
    write(STATE, state, STATE.len() + 1);
    write(MESSAGE, message, room);
    unsafe {
        if !native.is_null() {
            native.write(0);
        }
        if !length.is_null() {
            length.write(MESSAGE.len() as i16);
        }
    }
    if !message.is_null() && MESSAGE.len() >= room {
        return WITH_INFORMATION;
    }
    SUCCESS
}
