//! Programs with fewer rights: what those of each integrity level can do to the system and to the
//! ones above. It runs itself with lower credentials. It is not to be compared with Windows: it
//! uses the registry.

use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::ptr::{null, null_mut};
use std::{env, io, process};

type Handle = u64;

const MEDIUM: u32 = 0x2000;
const LOW: u32 = 0x1000;
const EVENT: &str = "mi-os.confinado.evento";
const SECTION: &str = "mi-os.confinado.seccion";
const MUTEX: &str = "mi-os.confinado.mutex";
const PIPE: &str = r"\\.\pipe\mi-os.confinado";
const TITLE: &str = "mi-os.confinado.ventana";
const ALL_ACCESS: u32 = 0xF_01FF;

#[link(name = "ntdll", kind = "raw-dylib")]
unsafe extern "system" {
    fn NtQueryFirewall(what: u32, target: *mut u32, room: u32, size: *mut u32) -> u32;
    fn NtSetFirewall(rules: *const u32, size: u32) -> u32;
}

#[link(name = "ws2_32", kind = "raw-dylib")]
unsafe extern "system" {
    fn WSAGetLastError() -> i32;
    fn WSASocketW(family: i32, kind: i32, protocol: i32, info: u64, group: u32, flags: u32) -> u64;
    fn WSAStartup(version: u16, data: *mut u64) -> i32;
}

#[repr(C)]
struct Startup {
    size: u64,
    texts: [u64; 3],
    numbers: [u32; 7],
    flags: u32,
    others: [u64; 2],
    input: Handle,
    output: Handle,
    error: Handle,
}

#[repr(C)]
#[derive(Default)]
struct Created {
    process: Handle,
    thread: Handle,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "kernel32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateEventW(security: u64, manual: i32, set: i32, name: *const u16) -> Handle;
    fn CreateFileMappingW(
        file: Handle,
        security: u64,
        protection: u32,
        high: u32,
        low: u32,
        name: *const u16,
    ) -> Handle;
    fn CreateMutexW(security: u64, owned: i32, name: *const u16) -> Handle;
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        maximum: u32,
        out: u32,
        into: u32,
        timeout: u32,
        security: u64,
    ) -> Handle;
    fn CreateRemoteThread(
        process: Handle,
        security: u64,
        stack: usize,
        start: usize,
        parameter: u64,
        flags: u32,
        id: *mut u32,
    ) -> Handle;
    fn DuplicateHandle(
        source: Handle,
        handle: Handle,
        target: Handle,
        copy: *mut Handle,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn GetSystemTime(time: *mut [u16; 8]);
    fn MapViewOfFile(section: Handle, access: u32, high: u32, low: u32, size: usize) -> *mut u8;
    fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn OpenFileMappingW(access: u32, inherit: i32, name: *const u16) -> Handle;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> Handle;
    fn ReadProcessMemory(
        process: Handle,
        from: *const c_void,
        to: *mut c_void,
        size: usize,
        read: *mut usize,
    ) -> i32;
    fn SetEvent(event: Handle) -> i32;
    fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
    fn SetSystemTime(time: *const [u16; 8]) -> i32;
    fn TerminateProcess(process: Handle, code: u32) -> i32;
    fn VirtualProtect(at: *mut u8, size: usize, protection: u32, old: *mut u32) -> i32;
    fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
}

#[link(name = "advapi32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateProcessAsUserW(
        token: Handle,
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        environment: u64,
        folder: *const u16,
        startup: *const Startup,
        created: *mut Created,
    ) -> i32;
    fn CreateRestrictedToken(
        token: Handle,
        flags: u32,
        disable_count: u32,
        disable: u64,
        delete_count: u32,
        delete: u64,
        restrict_count: u32,
        restrict: u64,
        new: *mut Handle,
    ) -> i32;
    fn DuplicateTokenEx(
        token: Handle,
        access: u32,
        security: u64,
        level: u32,
        kind: u32,
        copy: *mut Handle,
    ) -> i32;
    fn GetTokenInformation(
        token: Handle,
        class: u32,
        data: *mut u64,
        size: u32,
        needed: *mut u32,
    ) -> i32;
    fn ImpersonateLoggedOnUser(token: Handle) -> i32;
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn RegCreateKeyExW(
        key: u64,
        path: *const u16,
        reserved: u32,
        class: u64,
        options: u32,
        access: u32,
        security: u64,
        result: *mut u64,
        disposition: u64,
    ) -> u32;
    fn RegOpenKeyExW(key: u64, path: *const u16, options: u32, access: u32, new: *mut u64) -> u32;
    fn RevertToSelf() -> i32;
    fn SetTokenInformation(token: Handle, class: u32, data: *const u64, size: u32) -> i32;
}

#[link(name = "shell32", kind = "raw-dylib")]
unsafe extern "system" {
    fn IsUserAnAdmin() -> i32;
}

#[link(name = "user32", kind = "raw-dylib")]
unsafe extern "system" {
    fn CreateWindowExW(
        extended: u32,
        class: *const u16,
        title: *const u16,
        style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        parent: u64,
        menu: u64,
        module: u64,
        parameter: u64,
    ) -> u64;
    fn FindWindowW(class: *const u16, title: *const u16) -> u64;
    fn PostMessageW(window: u64, message: u32, wparam: u64, lparam: u64) -> i32;
    fn SetWindowsHookExW(kind: i32, action: usize, module: u64, thread: u32) -> u64;
    fn SendInput(count: u32, inputs: *const [u64; 5], size: i32) -> u32;
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// What Windows calls `GetLastError`, or zero if it went well.
fn code(done: bool) -> i32 {
    match done {
        true => 0,
        false => io::Error::last_os_error().raw_os_error().unwrap_or(-1),
    }
}

fn say(what: &str, done: bool) {
    match code(done) {
        0 => println!("{what}: sí"),
        error => println!("{what}: no ({error})"),
    }
}

fn say_result<T>(what: &str, result: io::Result<T>) {
    match result {
        Ok(_) => println!("{what}: sí"),
        Err(error) => println!("{what}: no ({})", error.raw_os_error().unwrap_or(-1)),
    }
}

fn close(handle: Handle) {
    if handle != 0 {
        unsafe { CloseHandle(handle) };
    }
}

fn own_token(access: u32) -> Handle {
    let mut token = 0;
    say("credenciales propias", unsafe {
        OpenProcessToken(u64::MAX, access, &mut token) != 0
    });
    token
}

fn level_of(token: Handle) -> u32 {
    let (mut data, mut needed) = ([0u64; 8], 0);
    unsafe {
        let size = size_of::<[u64; 8]>() as u32;
        if GetTokenInformation(token, 25, data.as_mut_ptr(), size, &mut needed) == 0 {
            return 0;
        }
        // The last number of the identifier.
        (data[0] as *const u8).add(8).cast::<u32>().read_unaligned()
    }
}

fn set_level(token: Handle, level: u32) -> bool {
    let mut sid = [1u8, 1, 0, 0, 0, 0, 0, 16, 0, 0, 0, 0];
    sid[8..].copy_from_slice(&level.to_le_bytes());
    let label = [sid.as_ptr() as u64, 0x20];
    unsafe { SetTokenInformation(token, 25, label.as_ptr(), 16) != 0 }
}

/// Runs this same program with those credentials, and waits for it.
fn run_with(token: Handle, arguments: &str) {
    let program = env::current_exe().unwrap();
    let mut line = wide(&format!("\"{}\" {arguments}", program.display()));
    let output = io::stdout().as_raw_handle() as Handle;
    let startup = Startup {
        size: size_of::<Startup>() as u64,
        texts: [0; 3],
        numbers: [0; 7],
        flags: 0x100,
        others: [0; 2],
        input: 0,
        output,
        error: output,
    };
    let mut created = Created::default();
    unsafe {
        SetHandleInformation(output, 1, 1);
        let done = CreateProcessAsUserW(
            token,
            null(),
            line.as_mut_ptr(),
            0,
            0,
            1,
            0,
            0,
            null(),
            &startup,
            &mut created,
        );
        if done == 0 {
            say("abrir el programa", false);
            return;
        }
        WaitForSingleObject(created.process, u32::MAX);
        let mut code = 0;
        GetExitCodeProcess(created.process, &mut code);
        println!("ha terminado con {code}");
    }
    close(created.process);
    close(created.thread);
}

fn files() {
    let profile = env::var("USERPROFILE").unwrap();
    for (what, path) in [
        ("escribir en Windows", r"C:\Windows\confinado.txt".into()),
        (
            "escribir en Archivos de programa",
            r"C:\PROGRAM FILES\confinado.txt".into(),
        ),
        ("escribir en la raíz", r"C:\confinado.txt".into()),
        (
            "escribir dando un rodeo",
            r"C:\Users\..\Windows\.\confinado.txt".into(),
        ),
        (
            "escribir en la carpeta del usuario",
            format!(r"{profile}\confinado.txt"),
        ),
        (
            "escribir en LocalLow",
            format!(r"{profile}\AppData\LocalLow\confinado.txt"),
        ),
    ] {
        let path: String = path;
        say_result(what, fs::write(&path, "x"));
        _ = fs::remove_file(&path);
    }
    let kernel = r"C:\Windows\System32\kernel32.dll";
    say_result("leer una DLL del sistema", fs::read(kernel));
    let changed = OpenOptions::new().append(true).open(kernel);
    say_result("cambiarla", changed);
    say_result(
        "borrarla",
        fs::remove_file(r"C:\Windows\System32\version.dll"),
    );
    let folder = format!(r"{profile}\AppData\LocalLow");
    let moved = fs::write(format!(r"{folder}\uno.txt"), "x")
        .and_then(|()| fs::rename(format!(r"{folder}\uno.txt"), r"C:\Windows\uno.txt"));
    say_result("mover algo a Windows", moved);
    _ = fs::remove_file(format!(r"{folder}\uno.txt"));
}

fn others(parent: u32, secret: usize) {
    unsafe {
        for (what, access) in [
            ("ver el proceso de arriba", 0x1000),
            ("leer su memoria", 0x10),
            ("escribir en ella", 0x28),
            ("crear hilos en él", 0x2),
            ("terminarlo", 0x1),
            ("copiar sus identificadores", 0x40),
        ] {
            let process = OpenProcess(access, 0, parent);
            say(what, process != 0);
            close(process);
        }
        // With what it was given, no more can be done than what it was given for.
        let process = OpenProcess(0x10_1000, 0, parent);
        let mut data = [0u8; 4];
        let read = ReadProcessMemory(
            process,
            secret as *const c_void,
            data.as_mut_ptr().cast(),
            data.len(),
            null_mut(),
        );
        say("leer con el identificador de verlo", read != 0);
        say("terminarlo con él", TerminateProcess(process, 9) != 0);
        let thread = CreateRemoteThread(process, 0, 0, secret, 0, 0, null_mut());
        say("crear un hilo con él", thread != 0);
        let mut wider = 0;
        let done = DuplicateHandle(u64::MAX, process, u64::MAX, &mut wider, 0x1F_FFFF, 0, 0);
        say("ampliarlo al copiarlo", done != 0);
        close(process);
        let mut token = 0;
        let process = OpenProcess(0x1000, 0, parent);
        say(
            "usar sus credenciales",
            OpenProcessToken(process, 0xE, &mut token) != 0,
        );
        close(process);

        let name = wide(EVENT);
        let event = OpenEventW(0x10_0000, 0, name.as_ptr());
        say("esperar un evento suyo", event != 0);
        say("activarlo", SetEvent(event) != 0);
        close(event);
        say(
            "abrirlo para activarlo",
            OpenEventW(2, 0, name.as_ptr()) != 0,
        );
        let event = CreateEventW(0, 1, 0, name.as_ptr());
        say("abrirlo al crearlo", event != 0);
        let mutex = CreateMutexW(0, 0, wide(MUTEX).as_ptr());
        say("abrir su mutex", mutex != 0);

        let name = wide(SECTION);
        let section = OpenFileMappingW(4, 0, name.as_ptr());
        let view = MapViewOfFile(section, 4, 0, 0, 0);
        say("ver memoria compartida suya", !view.is_null());
        let mut old = 0;
        let done = VirtualProtect(view, 1, 4, &mut old);
        say("hacer que se pueda escribir", done != 0);
        let view = MapViewOfFile(section, 2, 0, 0, 0);
        say("verla para escribir", !view.is_null());
        close(section);
        let section = OpenFileMappingW(2, 0, name.as_ptr());
        say("abrirla para escribir", section != 0);
    }
}

/// Reads the rules and leaves them as they were, which is also changing them.
fn firewall() {
    const POLICY: u32 = 0;
    const ACCESS_DENIED: i32 = 10013;
    unsafe {
        let mut rules = vec![0u32; 1 << 16];
        let mut size = 0;
        let room = (rules.len() * 4) as u32;
        let read = NtQueryFirewall(POLICY, rules.as_mut_ptr(), room, &mut size);
        println!("leer el cortafuegos: {read:#x}");
        println!("cambiarlo: {:#x}", NtSetFirewall(rules.as_ptr(), size));
        let mut data = [0u64; 64];
        assert!(WSAStartup(0x202, data.as_mut_ptr()) == 0);
        let socket = WSASocketW(2, 3, 255, 0, 0, 0);
        let error = WSAGetLastError();
        match socket {
            u64::MAX => println!("ver toda la red: no ({})", error == ACCESS_DENIED),
            _ => println!("ver toda la red: sí"),
        }
    }
}

fn system() {
    const CURRENT_USER: u64 = 0x8000_0001;
    unsafe {
        let mut time = [0; 8];
        GetSystemTime(&mut time);
        say("poner la hora", SetSystemTime(&time) != 0);
        // The Mayus key, up.
        let input = [1, 2 << 32 | 0x10, 0, 0, 0];
        say("pulsar teclas", SendInput(1, &input, 40) == 1);
        let mut key = 0;
        let error = RegOpenKeyExW(
            CURRENT_USER,
            wide("Software").as_ptr(),
            0,
            0x2_0019,
            &mut key,
        );
        println!("leer el registro: {error}");
        let name = wide(r"Software\mi-os confinado");
        let error = RegCreateKeyExW(
            CURRENT_USER,
            name.as_ptr(),
            0,
            0,
            1,
            0xF_003F,
            0,
            &mut key,
            0,
        );
        println!("cambiarlo: {error}");
    }
}

fn windows_and_pipes() {
    unsafe {
        let window = FindWindowW(null(), wide(TITLE).as_ptr());
        say("ver una ventana suya", window != 0);
        say(
            "darle un mensaje que no hace nada",
            PostMessageW(window, 0, 0, 0) != 0,
        );
        // `WM_CHAR`: it would be typing in it.
        say(
            "escribir en ella con mensajes",
            PostMessageW(window, 0x102, 0x41, 0) != 0,
        );
        extern "system" fn nothing(_code: i32, _wparam: u64, _lparam: u64) -> i64 {
            0
        }
        let hook = SetWindowsHookExW(13, nothing as *const () as usize, 0, 0);
        say("oír el teclado de todos", hook != 0);
        let more = CreateNamedPipeW(wide(PIPE).as_ptr(), 3, 0, 4, 512, 512, 0, 0);
        say("hacerse pasar por su tubería", more != u64::MAX);
    }
    say_result(
        "escribir en su tubería",
        OpenOptions::new().read(true).write(true).open(PIPE),
    );
}

/// What someone with fewer rights sees.
fn child(parent: u32, secret: usize) {
    let token = own_token(ALL_ACCESS);
    println!("nivel: {:#x}", level_of(token));
    println!("administrador: {}", unsafe { IsUserAnAdmin() });
    say("subir de nivel", set_level(token, 0x3000));
    println!("nivel: {:#x}", level_of(token));
    files();
    others(parent, secret);
    windows_and_pipes();
    system();
    firewall();
    run_with(token, "nieto");
}

fn main() {
    let arguments: Vec<String> = env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [] => {}
        ["nieto"] => {
            println!("nivel de lo que abre: {:#x}", level_of(own_token(8)));
            return;
        }
        [parent, secret] => return child(parent.parse().unwrap(), secret.parse().unwrap()),
        _ => process::exit(2),
    }
    let secret = Box::new([7u8; 16]);
    let profile = env::var("USERPROFILE").unwrap();
    fs::create_dir_all(format!(r"{profile}\AppData\LocalLow")).unwrap();
    let token = own_token(ALL_ACCESS);
    println!("nivel: {:#x}", level_of(token));
    println!("administrador: {}", unsafe { IsUserAnAdmin() });
    firewall();
    unsafe {
        let event = CreateEventW(0, 1, 0, wide(EVENT).as_ptr());
        let mutex = CreateMutexW(0, 0, wide(MUTEX).as_ptr());
        let section = CreateFileMappingW(u64::MAX, 0, 4, 0, 4096, wide(SECTION).as_ptr());
        assert!(event != 0 && mutex != 0 && section != 0);
        let window = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            wide(TITLE).as_ptr(),
            0,
            0,
            0,
            10,
            10,
            0,
            0,
            0,
            0,
        );
        let pipe = CreateNamedPipeW(wide(PIPE).as_ptr(), 3, 0, 4, 512, 512, 0, 0);
        assert!(window != 0 && pipe != u64::MAX);
        let arguments = format!("{} {}", process::id(), secret.as_ptr() as usize);
        for level in [MEDIUM, LOW] {
            println!("-- con nivel {level:#x}");
            let mut copy = 0;
            let done = DuplicateTokenEx(token, ALL_ACCESS, 0, 2, 1, &mut copy);
            say("copiar las credenciales", done != 0);
            say("bajarlas", set_level(copy, level));
            run_with(copy, &arguments);
            close(copy);
        }
        println!("-- las de un usuario limitado");
        let mut limited = 0;
        let done = CreateRestrictedToken(token, 4, 0, 0, 0, 0, 0, 0, &mut limited);
        say("crearlas", done != 0);
        println!("nivel: {:#x}", level_of(limited));
        // Only this thread, and for a while.
        say("ponérselas", ImpersonateLoggedOnUser(limited) != 0);
        let path = r"C:\Windows\confinado.txt";
        say_result("escribir en Windows", fs::write(path, "x"));
        say("quitárselas", RevertToSelf() != 0);
        say_result("escribir en Windows", fs::write(path, "x"));
        fs::remove_file(path).unwrap();
        let mut other = 0;
        let done = CreateRestrictedToken(token, 0, 1, 1, 0, 0, 0, 0, &mut other);
        say("otras que aquí no se pueden limitar", done != 0);
        println!(
            "evento sin activar: {}",
            WaitForSingleObject(event, 0) == 258
        );
    }
    println!("-- fin");
}
