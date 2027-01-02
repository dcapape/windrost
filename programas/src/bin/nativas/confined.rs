//! Confined programs: what they reach and what they do not.

use super::*;
use core::ptr;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn GetEnvironmentVariableW(name: *const u16, to: *mut u16, room: u32) -> u32;
    fn Sleep(time: u32);
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        disposition: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CreateMutexW(security: u64, owned: i32, name: *const u16) -> u64;
    fn OpenMutexW(access: u32, inherit: i32, name: *const u16) -> u64;
    fn OpenProcess(access: u32, inherit: i32, id: u32) -> u64;
    fn GetCurrentProcessId() -> u32;
    fn CreateNamedPipeW(
        name: *const u16,
        mode: u32,
        kind: u32,
        most: u32,
        outgoing: u32,
        incoming: u32,
        ms: u32,
        security: u64,
    ) -> u64;
    fn InitializeProcThreadAttributeList(
        list: *mut u64,
        count: u32,
        flags: u32,
        size: *mut usize,
    ) -> i32;
    fn UpdateProcThreadAttribute(
        list: *mut u64,
        flags: u32,
        kind: u64,
        value: *const u64,
        size: u64,
        previous: u64,
        returned: u64,
    ) -> i32;
    fn GetModuleFileNameW(module: u64, name: *mut u16, room: u32) -> u32;
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process_security: u64,
        thread_security: u64,
        inherit: i32,
        flags: u32,
        variables: u64,
        directory: *const u16,
        startup: *const u64,
        started: *mut debugger::Started,
    ) -> i32;
    fn GetTempPathW(size: u32, to: *mut u16) -> u32;
    fn DeleteFileW(name: *const u16) -> i32;
    fn CreatePipe(read: *mut u64, write: *mut u64, security: *const [u64; 3], size: u32) -> i32;
    fn ReadFile(file: u64, to: *mut u32, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn WriteFile(file: u64, data: *const u32, size: u32, done: *mut u32, overlapped: u64) -> i32;
}

#[link(name = "advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: u64, access: u32, token: *mut u64) -> i32;
    fn ImpersonateLoggedOnUser(token: u64) -> i32;
    fn RevertToSelf() -> i32;
    fn ConvertStringSidToSidW(text: *const u16, sid: *mut *const u8) -> i32;
    fn GetTokenInformation(
        token: u64,
        class: u32,
        to: *mut u64,
        size: u32,
        needed: *mut u32,
    ) -> i32;
}

#[link(name = "userenv")]
unsafe extern "system" {
    fn CreateAppContainerProfile(
        name: *const u16,
        shown: *const u16,
        about: *const u16,
        capabilities: u64,
        count: u32,
        sid: *mut *const u8,
    ) -> u32;
    fn DeleteAppContainerProfile(name: *const u16) -> u32;
    fn DeriveAppContainerSidFromAppContainerName(name: *const u16, sid: *mut *const u8) -> u32;
    fn GetAppContainerFolderPath(sid: *const u16, path: *mut *const u16) -> u32;
}

#[link(name = "ws2_32")]
unsafe extern "system" {
    fn WSAStartup(version: u16, data: *mut [u64; 64]) -> i32;
    fn socket(family: i32, kind: i32, protocol: i32) -> u64;
    fn sendto(s: u64, data: *const u8, size: i32, flags: i32, to: *const u8, length: i32) -> i32;
    fn WSAGetLastError() -> i32;
    fn bind(s: u64, to: *const u8, length: i32) -> i32;
    fn listen(s: u64, most: i32) -> i32;
    fn connect(s: u64, to: *const u8, length: i32) -> i32;
    fn accept(s: u64, from: u64, length: u64) -> u64;
    fn recv(s: u64, data: *mut u8, size: i32, flags: i32) -> i32;
    fn ioctlsocket(s: u64, what: i32, value: *mut u32) -> i32;
    fn closesocket(s: u64) -> i32;
    fn send(s: u64, data: *const u8, size: i32, flags: i32) -> i32;
    fn WSADuplicateSocketW(s: u64, process: u32, information: *mut [u32; 157]) -> i32;
    fn WSASocketW(
        family: i32,
        kind: i32,
        protocol: i32,
        information: *const [u32; 157],
        group: u32,
        flags: u32,
    ) -> u64;
}

const NONE: u64 = u64::MAX;
const ACCESS_DENIED: u32 = 5;
const NAME: &str = "Windrost.Nativas";
/// Its folder is called this way.
const FOLDER: &str = "windrost.nativas";
/// `S-1-15-3-1`, for going out to the Internet. In numbers of 32 bits, because Windows wants them aligned.
const INTERNET: [u32; 4] = [0x201, 0xF00_0000, 3, 1];
const PRIVATE_NETWORK: [u32; 4] = [0x201, 0xF00_0000, 3, 3];

/// The error of opening a file, or of creating it.
fn open(path: &str, access: u32, disposition: u32) -> u32 {
    // SAFETY: the text ends in a null.
    unsafe {
        match CreateFileW(w(path).ptr(), access, 7, 0, disposition, 0, 0) {
            NONE => GetLastError(),
            file => {
                CloseHandle(file);
                0
            }
        }
    }
}

const READ: u32 = 0x8000_0000;
const WRITE: u32 = 0x4000_0000;
const EXISTING: u32 = 3;
const ALWAYS: u32 = 2;

/// What nobody confined can do, whether it is a thread or a whole program.
fn limits() {
    check!(open(r"C:\Windows\System32\ntdll.dll", READ, EXISTING), 0);
    let mut home = [0; 260];
    // SAFETY: there is room.
    let length = unsafe { GetEnvironmentVariableW(w("USERPROFILE").ptr(), home.as_mut_ptr(), 260) };
    let home = String::from_utf16_lossy(&home[..length as usize]);
    check!(home.starts_with(r"C:\Users\"), true);
    check!(
        open(&format!(r"{home}\confinado.txt"), WRITE, ALWAYS),
        ACCESS_DENIED
    );
    check!(
        open(r"C:\Pruebas\nativas.exe", READ, EXISTING),
        ACCESS_DENIED
    );
    check!(
        open(r"C:\Windows\confinado.txt", WRITE, ALWAYS),
        ACCESS_DENIED
    );
    // SAFETY: the texts end in a null, and there is room for the answers.
    unsafe {
        let outside = w("nativas de fuera");
        check!(
            (OpenMutexW(0x10_0000, 0, outside.ptr()), GetLastError()),
            (0, 2)
        );
        let pipe = |name: &str| match CreateNamedPipeW(w(name).ptr(), 3, 0, 1, 512, 512, 0, 0) {
            NONE => GetLastError(),
            pipe => {
                CloseHandle(pipe);
                0
            }
        };
        check!(pipe(r"\\.\pipe\nativas"), ACCESS_DENIED);
        check!(pipe(r"\\.\pipe\LOCAL\nativas"), 0);
        // Nor does it reach the service manager, or stand in for whoever asks for names.
        if traces::kernel::is_windrost() {
            let prefix = r"\\.\pipe\protectedprefix\mi-os";
            let manager = format!(r"{prefix}\services");
            check!(open(&manager, READ | WRITE, EXISTING), ACCESS_DENIED);
            check!(pipe(&format!(r"{prefix}\names")), ACCESS_DENIED);
        }

        let mut data = [0; 64];
        check!(WSAStartup(0x202, &mut data), 0);
        let socket = socket(2, 2, 0);
        let send = |ip: [u8; 4], port: u8| {
            let mut to = [0_u8; 16];
            (to[0], to[3]) = (2, port);
            to[4..8].copy_from_slice(&ip);
            match sendto(socket, b"hola".as_ptr(), 4, 0, to.as_ptr(), 16) {
                4 => 0,
                _ => WSAGetLastError(),
            }
        };
        const WSAEACCES: i32 = 10013;
        // In this computer it is not told that it does not arrive.
        check!(send([127, 0, 0, 1], 9), 0);
        // Nor outside: what it may not reach depends on the network, and there may be none.
        check!(send([10, 0, 2, 2], 9) != WSAEACCES, true);
        check!(send([192, 0, 2, 1], 9) != WSAEACCES, true);
    }
}

/// An address of this computer.
fn here(port: u16) -> [u8; 16] {
    let mut to = [0_u8; 16];
    to[0] = 2;
    to[2..4].copy_from_slice(&port.to_be_bytes());
    to[4..8].copy_from_slice(&[127, 0, 0, 1]);
    to
}

const DATAGRAMS: u16 = 47001;
const CONNECTIONS: u16 = 47002;
const OF_CHILD: u16 = 47003;

/// Sends something to the one that waits outside, and calls it without waiting for an answer.
fn call_outside() {
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let mut data = [0; 64];
        check!(WSAStartup(0x202, &mut data), 0);
        let one = socket(2, 2, 17);
        let to = here(DATAGRAMS);
        check!(sendto(one, b"hola".as_ptr(), 4, 0, to.as_ptr(), 16), 4);
        closesocket(one);
        let one = without_waiting(socket(2, 1, 6));
        check!(connect(one, here(CONNECTIONS).as_ptr(), 16), -1);
        check!(WSAGetLastError(), 10035);
        Sleep(300);
        closesocket(one);
    }
}

fn without_waiting(socket: u64) -> u64 {
    // SAFETY: the value is valid during the call.
    check!(
        unsafe { ioctlsocket(socket, 0x8004_667E_u32 as i32, &mut 1) },
        0
    );
    socket
}

/// What has arrived at those two: how many datagrams, and whether someone has called.
fn arrived(datagrams: u64, connections: u64) -> (u32, bool) {
    let (mut count, mut data) = (0, [0_u8; 16]);
    // SAFETY: there is room.
    unsafe {
        while recv(datagrams, data.as_mut_ptr(), 16, 0) > 0 {
            count += 1;
        }
        let called = accept(connections, 0, 0);
        if called != NONE {
            closesocket(called);
        }
        (count, called != NONE)
    }
}

/// What the program that `inside` opens does.
pub fn child() -> u32 {
    limits();
    call_outside();
    // It does reach itself.
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let (one, to) = (socket(2, 2, 17), here(OF_CHILD));
        check!(bind(one, to.as_ptr(), 16), 0);
        check!(sendto(one, b"hola".as_ptr(), 4, 0, to.as_ptr(), 16), 4);
        let mut data = [0_u8; 16];
        check!(recv(one, data.as_mut_ptr(), 16, 0), 4);
        closesocket(one);
    }
    let class = |class: u32| {
        let (mut token, mut value, mut needed) = (0, 0_u64, 0);
        // SAFETY: there is room for everything.
        unsafe {
            check!(OpenProcessToken(u64::MAX, 8, &mut token), 1);
            check!(
                GetTokenInformation(token, class, &mut value, 8, &mut needed),
                1
            );
            CloseHandle(token);
        }
        value
    };
    check!((class(29), class(32) != 0), (1, true));
    // If it has a profile, it can write in its folder.
    if asks("con perfil confinado") {
        let mut path = [0; 260];
        // SAFETY: there is room.
        let length = unsafe { GetTempPathW(260, path.as_mut_ptr()) } as usize;
        let mut path = String::from_utf16_lossy(&path[..length]);
        check!(path.contains(FOLDER), true);
        path += "dentro.txt";
        check!(open(&path, WRITE, ALWAYS), 0);
        check!(open(&path, READ, EXISTING), 0);
        // SAFETY: the text ends in a null.
        check!(unsafe { DeleteFileW(w(&path).ptr()) }, 1);
    }
    WRONG.load(Relaxed)
}

const GIVEN: u16 = 47004;
/// What `WSAPROTOCOL_INFOW` takes up.
const INFORMATION: u32 = 628;

/// What the program that `give` opens does: it uses a connection that it could not have opened.
pub fn given() -> u32 {
    // SAFETY: the command line ends in a null.
    let line = unsafe {
        let line = GetCommandLineW();
        let length = (0..).find(|&at| *line.add(at) == 0).unwrap_or(0);
        String::from_utf16_lossy(core::slice::from_raw_parts(line, length))
    };
    let pipe = line.split(' ').nth(1).and_then(|pipe| pipe.parse().ok());
    let (mut information, mut read, mut data) = ([0; 157], 0, [0; 64]);
    // SAFETY: there is room for everything.
    unsafe {
        let to = information.as_mut_ptr();
        check!(
            ReadFile(pipe.unwrap_or(0), to, INFORMATION, &mut read, 0),
            1
        );
        check!(read, INFORMATION);
        check!(WSAStartup(0x202, &mut data), 0);
        let take = || WSASocketW(-1, -1, -1, &information, 0, 0x81);
        let one = take();
        check!(one != NONE, true);
        if traces::kernel::is_windrost() {
            check!(take(), NONE);
        }
        check!(send(one, b"dado".as_ptr(), 4, 0), 4);
        let mut answer = [0_u8; 4];
        check!(recv(one, answer.as_mut_ptr(), 4, 0), 4);
        check!(&answer, b"bien");
        closesocket(one);
    }
    WRONG.load(Relaxed)
}

/// Gives a connection to a confined program that may not use the network, as browsers do.
fn give(package: *const u8) {
    const EXTENDED: u32 = 0x8_0000;
    let capabilities = [package as u64, 0, 0];
    let mut list = [0_u64; 16];
    let mut size = size_of_val(&list);
    let mut path = [0_u16; 260];
    let mut startup = [0_u64; 14];
    startup[0] = 112;
    let mut started = debugger::Started::default();
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let mut data = [0; 64];
        check!(WSAStartup(0x202, &mut data), 0);
        let (waiting, one) = (socket(2, 1, 6), socket(2, 1, 6));
        check!(bind(waiting, here(GIVEN).as_ptr(), 16), 0);
        check!(listen(waiting, 5), 0);
        check!(connect(one, here(GIVEN).as_ptr(), 16), 0);
        let other = accept(waiting, 0, 0);

        // The program inherits the end that reads.
        let (mut read, mut write) = (0, 0);
        check!(CreatePipe(&mut read, &mut write, &[24, 0, 1], 0), 1);
        let line = format!("nativas.exe {read} recibe\0");
        let mut line: Vec<u16> = line.encode_utf16().collect();
        let list = list.as_mut_ptr();
        check!(InitializeProcThreadAttributeList(list, 1, 0, &mut size), 1);
        let to = capabilities.as_ptr();
        check!(
            UpdateProcThreadAttribute(list, 0, 0x2_0009, to, 24, 0, 0),
            1
        );
        startup[13] = list as u64;
        GetModuleFileNameW(0, path.as_mut_ptr(), 260);
        let is_started = CreateProcessW(
            path.as_ptr(),
            line.as_mut_ptr(),
            0,
            0,
            1,
            EXTENDED,
            0,
            w(r"C:\Windows\System32").ptr(),
            startup.as_ptr(),
            &mut started,
        );
        check!(is_started, 1);
        CloseHandle(read);
        if is_started != 0 {
            let mut information = [0; 157];
            check!(
                WSADuplicateSocketW(one, started.process_id, &mut information),
                0
            );
            closesocket(one);
            let (data, mut done) = (information.as_ptr(), 0);
            check!(WriteFile(write, data, INFORMATION, &mut done, 0), 1);
            let mut said = [0_u8; 4];
            check!(recv(other, said.as_mut_ptr(), 4, 0), 4);
            check!(&said, b"dado");
            check!(send(other, b"bien".as_ptr(), 4, 0), 4);
            check!(debugger::end_of(&started), 0);
        }
        CloseHandle(write);
        closesocket(other);
        closesocket(waiting);
    }
}

/// Opens this program confined, and waits for what it says.
fn inside(package: *const u8, argument: &str) {
    const EXTENDED: u32 = 0x8_0000;
    let capability = [INTERNET.as_ptr() as u64, 4];
    let capabilities = [package as u64, capability.as_ptr() as u64, 1];
    let mut list = [0_u64; 16];
    let mut size = size_of_val(&list);
    let mut path = [0_u16; 260];
    let line = format!("nativas.exe {argument}\0");
    let mut line: Vec<u16> = line.encode_utf16().collect();
    let mut startup = [0_u64; 14];
    startup[0] = 112;
    let mut started = debugger::Started::default();
    // SAFETY: the pointers are valid during the calls.
    unsafe {
        let mut data = [0; 64];
        check!(WSAStartup(0x202, &mut data), 0);
        let datagrams = without_waiting(socket(2, 2, 17));
        let connections = without_waiting(socket(2, 1, 6));
        check!(bind(datagrams, here(DATAGRAMS).as_ptr(), 16), 0);
        check!(bind(connections, here(CONNECTIONS).as_ptr(), 16), 0);
        check!(listen(connections, 5), 0);
        // From here it does arrive.
        call_outside();
        check!(arrived(datagrams, connections), (1, true));
        let list = list.as_mut_ptr();
        check!(InitializeProcThreadAttributeList(list, 1, 0, &mut size), 1);
        let to = capabilities.as_ptr();
        check!(
            UpdateProcThreadAttribute(list, 0, 0x2_0009, to, 24, 0, 0),
            1
        );
        startup[13] = list as u64;
        GetModuleFileNameW(0, path.as_mut_ptr(), 260);
        let is_started = CreateProcessW(
            path.as_ptr(),
            line.as_mut_ptr(),
            0,
            0,
            0,
            EXTENDED,
            0,
            w(r"C:\Windows\System32").ptr(),
            startup.as_ptr(),
            &mut started,
        );
        let error = if is_started == 0 { GetLastError() } else { 0 };
        check!((is_started, error), (1, 0));
        if is_started != 0 {
            check!(debugger::end_of(&started), 0);
        }
        check!(arrived(datagrams, connections), (0, false));
        closesocket(datagrams);
        closesocket(connections);
    }
}

pub fn tokens() {
    const NOT_SUCH: u32 = 0xC000_000D;
    let (mut own, mut token) = (0_u64, 0_u64);
    let mut package = ptr::null();
    // SAFETY: there is room for everything.
    unsafe {
        check!(OpenProcessToken(u64::MAX, 0xF_01FF, &mut own), 1);
        check!(
            DeriveAppContainerSidFromAppContainerName(w(NAME).ptr(), &mut package),
            0
        );
        check!(
            *package.cast::<[u8; 12]>(),
            [1, 8, 0, 0, 0, 0, 0, 15, 2, 0, 0, 0]
        );
    }
    let capabilities = [
        INTERNET.as_ptr() as u64,
        4,
        PRIVATE_NETWORK.as_ptr() as u64,
        0,
    ];
    let list = capabilities.as_ptr() as u64;
    let mut create = |package: u64, count: u32, list: u64| {
        let target = at(&mut token);
        let status = number!(
            NtCreateLowBoxToken,
            target,
            own,
            0,
            0,
            package,
            count,
            list,
            0,
            0
        );
        (status, token)
    };
    // It has to be a package, and capabilities.
    check!(create(INTERNET.as_ptr() as u64, 0, 0).0, NOT_SUCH);
    let of_package = [package as u64, 4];
    check!(
        create(package as u64, 1, of_package.as_ptr() as u64).0,
        NOT_SUCH
    );
    let (status, token) = create(package as u64, 2, list);
    check!(status, 0);
    // SAFETY: there is room for everything, and what is given is valid.
    unsafe {
        let (mut data, mut needed) = ([0_u64; 32], 0);
        let mut ask = |token: u64, class: u32| {
            data = [0; 32];
            check!(
                GetTokenInformation(token, class, data.as_mut_ptr(), 256, &mut needed),
                1
            );
            data
        };
        check!(ask(token, 29)[0], 1);
        check!(ask(own, 29)[0], 0);
        let list = ask(token, 30);
        check!((list[0], list[2], list[4]), (2, 4, 0));
        let found = ask(token, 31)[1];
        check!(found, *package.cast::<u64>());
        check!(ask(own, 31)[0], 0);

        let mutex = CreateMutexW(0, 0, w("nativas de fuera").ptr());
        let process = GetCurrentProcessId();
        check!(ImpersonateLoggedOnUser(token), 1);
        limits();
        check!(
            (OpenProcess(0x1000, 0, process), GetLastError()),
            (0, ACCESS_DENIED)
        );
        let inner = CreateMutexW(0, 0, w("nativas de dentro").ptr());
        check!(inner != 0, true);
        check!(RevertToSelf(), 1);
        // And what is inside is not seen from outside.
        let name = w("nativas de dentro");
        check!(
            (OpenMutexW(0x10_0000, 0, name.ptr()), GetLastError()),
            (0, 2)
        );
        CloseHandle(inner);
        CloseHandle(mutex);
        CloseHandle(token);
        CloseHandle(own);
    }
    inside(package, "confinado");
    give(package);
}

/// It is written down in the registry.
pub fn profiles() {
    const ALREADY_EXISTS: u32 = 0x8007_00B7;
    let name = w(NAME);
    let mut package = ptr::null();
    // SAFETY: the texts end in a null, and there is room for the answers.
    unsafe {
        check!(DeleteAppContainerProfile(name.ptr()), 0);
        let mut create =
            || CreateAppContainerProfile(name.ptr(), name.ptr(), name.ptr(), 0, 0, &mut package);
        check!(create(), 0);
        check!(create(), ALREADY_EXISTS);
        let mut text = Str {
            length: 0,
            room: 0,
            buffer: 0,
        };
        check!(
            number!(
                RtlConvertSidToUnicodeString,
                at(&mut text),
                package as u64,
                1
            ),
            0
        );
        // All of its digits are there.
        let mut back = ptr::null();
        check!(
            ConvertStringSidToSidW(text.buffer as *const u16, &mut back),
            1
        );
        check!(*back.cast::<[u8; 40]>(), *package.cast::<[u8; 40]>());
        let mut path = ptr::null();
        check!(
            GetAppContainerFolderPath(text.buffer as *const u16, &mut path),
            0
        );
        if !path.is_null() {
            let length = (0..).find(|&at| *path.add(at) == 0).unwrap_or(0);
            let path = String::from_utf16_lossy(core::slice::from_raw_parts(path, length));
            let end = format!(r"\Packages\{FOLDER}\AC");
            check!(path.ends_with(&end), true);
        }
        inside(package, "con perfil confinado");
        check!(DeleteAppContainerProfile(name.ptr()), 0);
        check!(
            GetAppContainerFolderPath(text.buffer as *const u16, &mut path) != 0,
            true
        );
        call!(RtlFreeUnicodeString, at(&mut text));
    }
}
