//! What can only be tested on windrost: the registry functions, and what does not exist here and has
//! to say so with the right error. If something does not go as expected, it says so and the program
//! ends with an error.

use crate::{done, read, wide};
use std::cell::Cell;
use std::fmt::Debug;
use std::ptr::{null, null_mut};

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn RegCreateKeyW(key: u64, path: *const u16, target: *mut u64) -> u32;
    fn RegCloseKey(key: u64) -> u32;
    fn RegDeleteTreeW(key: u64, path: *const u16) -> u32;
    fn RegDeleteKeyW(key: u64, path: *const u16) -> u32;
    fn RegSetValueA(key: u64, path: *const u8, kind: u32, data: *const u8, size: u32) -> u32;
    fn RegSetValueW(key: u64, path: *const u16, kind: u32, data: *const u16, size: u32) -> u32;
    fn RegQueryValueA(key: u64, path: *const u8, data: *mut u8, size: *mut i32) -> u32;
    fn RegQueryValueW(key: u64, path: *const u16, data: *mut u16, size: *mut i32) -> u32;
    fn RegEnumKeyA(key: u64, index: u32, name: *mut u8, size: u32) -> u32;
    fn RegEnumKeyW(key: u64, index: u32, name: *mut u16, size: u32) -> u32;
    fn RegQueryInfoKeyA(
        key: u64,
        class: *mut u8,
        class_size: *mut u32,
        reserved: *const u32,
        children: *mut u32,
        longest_child: *mut u32,
        longest_class: *mut u32,
        values: *mut u32,
        longest_name: *mut u32,
        longest_data: *mut u32,
        security: *mut u32,
        modified: *mut i64,
    ) -> u32;
    fn RegGetKeySecurity(key: u64, wanted: u32, target: *mut u8, size: *mut u32) -> u32;
    fn RegDisablePredefinedCache() -> u32;
    fn RegisterEventSourceW(machine: *const u16, source: *const u16) -> u64;
    fn DeregisterEventSource(log: u64) -> i32;
    fn CreateRestrictedToken(
        token: u64,
        flags: u32,
        disable_count: u32,
        disable: u64,
        delete_count: u32,
        delete: u64,
        restrict_count: u32,
        restrict: u64,
        target: *mut u64,
    ) -> i32;
    fn GetTokenInformation(
        token: u64,
        class: u32,
        target: *mut u32,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn SetTokenInformation(token: u64, class: u32, data: *const u64, size: u32) -> i32;
    fn LogonUserW(
        name: *const u16,
        domain: *const u16,
        password: *const u16,
        kind: u32,
        provider: u32,
        target: *mut u64,
    ) -> i32;
    fn OpenProcessToken(process: u64, access: u32, target: *mut u64) -> i32;
    fn SetThreadToken(thread: u64, token: u64) -> i32;
    fn ImpersonateLoggedOnUser(token: u64) -> i32;
    fn CreateProcessAsUserW(
        token: u64,
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        variables: u64,
        directory: *const u16,
        startup: *const [u64; 13],
        result: *mut [u64; 3],
    ) -> i32;
    fn CryptAcquireContextW(
        provider: *mut u64,
        container: *const u16,
        name: *const u16,
        kind: u32,
        flags: u32,
    ) -> i32;
    fn CryptGenKey(provider: u64, algorithm: u32, flags: u32, target: *mut u64) -> i32;
    fn CryptEnumProvidersW(
        index: u32,
        reserved: u64,
        flags: u32,
        kind: *mut u32,
        name: *mut u16,
        size: *mut u32,
    ) -> i32;
    fn LookupAccountNameA(
        system: u64,
        name: *const u8,
        sid: *mut u8,
        size: *mut u32,
        domain: *mut u8,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
    fn LookupAccountSidA(
        system: u64,
        sid: *const u8,
        name: *mut u8,
        size: *mut u32,
        domain: *mut u8,
        domain_size: *mut u32,
        kind: *mut u32,
    ) -> i32;
}

#[link(name = "ole32", kind = "raw-dylib")]
unsafe extern "system" {
    fn StgOpenStorage(
        name: *const u16,
        priority: u64,
        mode: u32,
        exclude: u64,
        reserved: u32,
        target: *mut u64,
    ) -> i32;
}

#[link(name = "oleaut32", kind = "raw-dylib")]
unsafe extern "system" {
    fn LoadTypeLib(name: *const u16, target: *mut u64) -> i32;
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSALookupServiceBeginW(query: u64, flags: u32, target: *mut u64) -> i32;
    fn WSAGetLastError() -> i32;
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WaitForSingleObject(object: u64, ms: u32) -> u32;
    fn GetExitCodeProcess(process: u64, code: *mut u32) -> i32;
    fn CloseHandle(handle: u64) -> i32;
}

const CURRENT_USER: u64 = 0x8000_0001;
const PATH: &str = r"Software\mi-os-completas";

thread_local! { static WRONG: Cell<u32> = const { Cell::new(0) } }

pub fn has_failed() -> bool {
    WRONG.get() != 0
}

pub fn check<T: PartialEq + Debug>(what: &str, found: T, expected: T) {
    if found == expected {
        println!("{what}: bien");
    } else {
        println!("{what}: MAL, da {found:?} y se esperaba {expected:?}");
        WRONG.set(WRONG.get() + 1);
    }
}

fn narrow(text: &[u8]) -> String {
    let end = text.iter().position(|&byte| byte == 0);
    String::from_utf8_lossy(&text[..end.unwrap_or(text.len())]).into()
}

unsafe fn registry() {
    unsafe {
        let mut key = 0;
        let path = wide(PATH);
        check(
            "clave",
            RegCreateKeyW(CURRENT_USER, path.as_ptr(), &mut key),
            0,
        );
        let status = RegSetValueA(key, c"hija".as_ptr().cast(), 1, c"año".as_ptr().cast(), 0);
        check("valor de una hija, que se crea", status, 0);
        let status = RegSetValueW(key, null(), 1, wide("propio").as_ptr(), 0);
        check("valor propio", status, 0);
        check(
            "solo textos",
            RegSetValueW(key, null(), 4, path.as_ptr(), 0),
            87,
        );

        let (mut data, mut size) = ([0; 20], 40);
        let child = wide("hija");
        let status = RegQueryValueW(key, child.as_ptr(), data.as_mut_ptr(), &mut size);
        check(
            "leído",
            (status, read(data.as_ptr()), size),
            (0, "año".into(), 8),
        );
        let (mut bytes, mut size) = ([0; 20], 20);
        let status = RegQueryValueA(key, null(), bytes.as_mut_ptr(), &mut size);
        check(
            "leído con A",
            (status, narrow(&bytes), size),
            (0, "propio".into(), 7),
        );
        size = 2;
        let status = RegQueryValueA(key, null(), bytes.as_mut_ptr(), &mut size);
        check("no cabe", (status, size), (234, 7));

        let mut other = 0;
        RegCreateKeyW(key, wide("vacía").as_ptr(), &mut other);
        RegCloseKey(other);
        size = 20;
        let status = RegQueryValueA(key, c"vacía".as_ptr().cast(), bytes.as_mut_ptr(), &mut size);
        check("sin valor, vacío", (status, bytes[0], size), (0, 0, 1));
        let status = RegQueryValueA(key, c"nada".as_ptr().cast(), bytes.as_mut_ptr(), &mut size);
        check("sin clave", status, 2);

        let mut names = Vec::new();
        for index in 0.. {
            match RegEnumKeyW(key, index, data.as_mut_ptr(), 20) {
                0 => names.push(read(data.as_ptr())),
                status => {
                    check("enumeradas", status, 259);
                    break;
                }
            }
        }
        check("cuáles", names, vec!["hija".into(), "vacía".into()]);
        let status = RegEnumKeyA(key, 1, bytes.as_mut_ptr(), 20);
        check("con A", (status, narrow(&bytes)), (0, "vacía".into()));
        check("sin sitio", RegEnumKeyA(key, 0, bytes.as_mut_ptr(), 4), 234);

        let [mut children, mut child, mut values, mut name, mut data] = [9; 5];
        let none = null_mut();
        let status = RegQueryInfoKeyA(
            key,
            null_mut(),
            none,
            null(),
            &mut children,
            &mut child,
            none,
            &mut values,
            &mut name,
            &mut data,
            none,
            null_mut(),
        );
        // "vacía" takes six bytes, and "propio" fourteen with its null.
        check(
            "información",
            [status, children, child, values, name, data],
            [0, 2, 6, 1, 0, 14],
        );
        let mut size = 0;
        check(
            "permisos",
            RegGetKeySecurity(key, 1, null_mut(), &mut size),
            122,
        );
        let mut security = vec![0; size as usize];
        let status = RegGetKeySecurity(key, 1, security.as_mut_ptr(), &mut size);
        check("leídos", (status, security[0]), (0, 1));
        check("caché", RegDisablePredefinedCache(), 0);
        check("vaciada", RegDeleteTreeW(key, null()), 0);
        RegCloseKey(key);
        check("borrada", RegDeleteKeyW(CURRENT_USER, path.as_ptr()), 0);
    }
}

unsafe fn accounts() {
    unsafe {
        let (mut sid, mut domain, mut kind) = ([0; 68], [0; 40], 0);
        let (mut size, mut domain_size) = (68, 40);
        let status = LookupAccountNameA(
            0,
            c"usuario".as_ptr().cast(),
            sid.as_mut_ptr(),
            &mut size,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        );
        let found = (done(status), size, narrow(&domain), kind);
        check("cuenta", found, (Ok(()), 28, "WINDROST".into(), 1));
        let (mut name, mut length) = ([0; 40], 40);
        domain_size = 40;
        let status = LookupAccountSidA(
            0,
            sid.as_ptr(),
            name.as_mut_ptr(),
            &mut length,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        );
        check(
            "al revés",
            (done(status), narrow(&name), length),
            (Ok(()), "usuario".into(), 7),
        );
        length = 3;
        let status = LookupAccountSidA(
            0,
            sid.as_ptr(),
            name.as_mut_ptr(),
            &mut length,
            domain.as_mut_ptr(),
            &mut domain_size,
            &mut kind,
        );
        check("no cabe el nombre", (done(status), length), (Err(122), 8));
    }
}

/// What a browser does with its credentials before confining a page.
unsafe fn weaker(token: u64) {
    const PRIVILEGES: u32 = 3;
    const DEFAULT_LIST: u32 = 6;
    const NO_PRIVILEGES: u32 = 1;
    unsafe {
        let mut less = 0;
        let status = CreateRestrictedToken(token, NO_PRIVILEGES, 0, 0, 0, 0, 0, 0, &mut less);
        check("sin privilegios", done(status), Ok(()));
        let (mut data, mut needed) = ([0_u32; 128], 0);
        let status = GetTokenInformation(less, PRIVILEGES, data.as_mut_ptr(), 512, &mut needed);
        check("solo queda uno", (done(status), data[0]), (Ok(()), 1));
        // A list with one rule about the user, `S-1-5-21-0-0-0-1000`: which kind, and what it says.
        let list = |kind: u32, rights: u32| {
            let user = [0x501, 0x500_0000, 21, 0, 0, 0, 1000];
            let mut list = vec![0x2C_0002, 1, 0x24_0000 | kind, rights];
            list.extend(user);
            list
        };
        let mut set = |list: &[u32]| {
            let pointer = list.as_ptr() as u64;
            done(SetTokenInformation(less, DEFAULT_LIST, &pointer, 8))
        };
        const ALL: u32 = 0x1000_0000;
        const READ: u32 = 0x8000_0000;
        check("permisos de siempre", set(&list(0, ALL)), Ok(()));
        check("más estrictos no", set(&list(0, READ)), Err(50));
        check("ni que prohíban", set(&list(1, ALL)), Err(50));
    }
}

unsafe fn tokens() {
    unsafe {
        let mut token = 0;
        check(
            "credenciales",
            done(OpenProcessToken(u64::MAX, 0xF_01FF, &mut token)),
            Ok(()),
        );
        check("para el hilo", done(SetThreadToken(0, token)), Ok(()));
        check("en su nombre", done(ImpersonateLoggedOnUser(token)), Ok(()));
        let mut less = 9;
        let status = CreateRestrictedToken(token, 0, 0, 0, 0, 0, 1, 1, &mut less);
        check("no finge que encierra", (done(status), less), (Err(50), 0));
        weaker(token);
        let name = wide("usuario");
        let status = LogonUserW(name.as_ptr(), null(), name.as_ptr(), 2, 0, &mut less);
        check("no hay contraseñas", done(status), Err(1326));

        let (startup, mut result) = ([104, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], [0; 3]);
        let mut line = wide(r"C:\Pruebas\completas.exe");
        let status = CreateProcessAsUserW(
            token,
            null(),
            line.as_mut_ptr(),
            0,
            0,
            0,
            0,
            0,
            null(),
            &startup,
            &mut result,
        );
        check("programa de otro usuario", done(status), Ok(()));
        let mut code = 99;
        WaitForSingleObject(result[0], 20_000);
        GetExitCodeProcess(result[0], &mut code);
        check("acaba", code, 0);
        for handle in [result[0], result[1], token] {
            CloseHandle(handle);
        }
    }
}

unsafe fn missing() {
    unsafe {
        let name = wide("completas");
        let log = RegisterEventSourceW(null(), name.as_ptr());
        check("registro de sucesos", log != 0, true);
        check("que se cierra", done(DeregisterEventSource(log)), Ok(()));
        check("una vez", done(DeregisterEventSource(log)), Err(6));
        let (mut provider, mut key, mut kind, mut size) = (0, 0, 0, 0);
        CryptAcquireContextW(&mut provider, null(), null(), 24, 0xF000_0000);
        check(
            "claves",
            done(CryptGenKey(provider, 0x6610, 0, &mut key)),
            Err(0x8009_0008),
        );
        let status = CryptEnumProvidersW(0, 0, 0, &mut kind, null_mut(), &mut size);
        check("proveedor", (done(status), kind, size), (Ok(()), 24, 108));
        let status = CryptEnumProvidersW(1, 0, 0, &mut kind, null_mut(), &mut size);
        check("solo uno", done(status), Err(259));

        let mut object = 0;
        let own = wide(r"C:\Pruebas\completas.exe");
        let status = StgOpenStorage(own.as_ptr(), 0, 0x10, 0, 0, &mut object);
        check("documentos compuestos", (status < 0, object), (true, 0));
        let status = LoadTypeLib(own.as_ptr(), &mut object) as u32;
        check("bibliotecas de tipos", (status, object), (0x8002_9C4A, 0));
        let mut lookup = 0;
        let status = WSALookupServiceBeginW(0, 0, &mut lookup);
        check(
            "servicios de la red",
            (status, WSAGetLastError()),
            (-1, 10108),
        );
    }
}

pub fn run() {
    unsafe {
        registry();
        accounts();
        tokens();
        missing();
    }
    crate::base::run();
    crate::drawing::run();
    crate::windows::run();
    crate::rest::run();
    crate::last::run();
    crate::added::run();
    crate::shared::run();
    match WRONG.get() {
        0 => println!("todo bien"),
        wrong => {
            println!("van mal {wrong}");
            std::process::exit(1);
        }
    }
}
