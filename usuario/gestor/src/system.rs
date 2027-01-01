//! What is used from `kernel32.dll`.

use crate::Result;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write};
use core::ptr;

const INVALID: u64 = u64::MAX;

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetLastError() -> u32;
    fn GetStdHandle(which: u32) -> u64;
    fn SetConsoleOutputCP(page: u32) -> i32;
    fn GetConsoleMode(console: u64, mode: *mut u32) -> i32;
    fn SetConsoleMode(console: u64, mode: u32) -> i32;
    fn MoveFileExW(from: *const u16, to: *const u16, flags: u32) -> i32;
    fn WriteFile(file: u64, data: *const u8, size: u32, written: *mut u32, overlapped: u64) -> i32;
    fn ReadFile(file: u64, data: *mut u8, size: u32, read: *mut u32, overlapped: u64) -> i32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: u64,
        disposition: u32,
        flags: u32,
        template: u64,
    ) -> u64;
    fn CloseHandle(handle: u64) -> i32;
    fn GetFileSizeEx(file: u64, size: *mut i64) -> i32;
    fn CreateDirectoryW(name: *const u16, security: u64) -> i32;
    fn RemoveDirectoryW(name: *const u16) -> i32;
    fn DeleteFileW(name: *const u16) -> i32;
    fn GetFileAttributesW(name: *const u16) -> u32;
    fn FindFirstFileW(pattern: *const u16, found: *mut Found) -> u64;
    fn FindNextFileW(search: u64, found: *mut Found) -> i32;
    fn FindClose(search: u64) -> i32;
    fn GetDiskFreeSpaceExW(
        folder: *const u16,
        available: *mut u64,
        total: *mut u64,
        free: *mut u64,
    ) -> i32;
    fn GetCommandLineW() -> *const u16;
    fn GetEnvironmentVariableW(name: *const u16, value: *mut u16, size: u32) -> u32;
    fn GetSystemTimeAsFileTime(time: *mut u64);
    fn GetLocalTime(time: *mut u16);
    fn LoadLibraryW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const u8) -> u64;
    fn CreateProcessW(
        name: *const u16,
        command: *mut u16,
        process: u64,
        thread: u64,
        inherit: i32,
        flags: u32,
        environment: u64,
        folder: *const u16,
        startup: *const Startup,
        information: *mut Started,
    ) -> i32;
    fn CreateMutexW(security: u64, owned: i32, name: *const u16) -> u64;
    fn ReleaseMutex(mutex: u64) -> i32;
    fn ResumeThread(thread: u64) -> u32;
    fn GetConsoleProcessList(processes: *mut u32, size: u32) -> u32;
    fn FreeConsole() -> i32;
    fn WaitForSingleObject(object: u64, timeout: u32) -> u32;
    fn GetExitCodeProcess(process: u64, code: *mut u32) -> i32;
    fn ExitProcess(code: u32) -> !;
    fn GetModuleFileNameW(module: u64, name: *mut u16, size: u32) -> u32;
}

/// `WIN32_FIND_DATAW`.
#[repr(C)]
struct Found {
    attributes: u32,
    times: [u32; 6],
    size_high: u32,
    size_low: u32,
    reserved: [u32; 2],
    name: [u16; 260],
    short_name: [u16; 14],
}

/// `STARTUPINFOW`.
#[repr(C)]
struct Startup {
    size: u32,
    unused: [u32; 14],
    flags: u32,
    more: [u64; 2],
    /// Input, output and errors.
    handles: [u64; 3],
}

/// `PROCESS_INFORMATION`.
#[repr(C)]
#[derive(Default)]
struct Started {
    process: u64,
    thread: u64,
    ids: [u32; 2],
}

struct Handle(u64);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle is ours.
        unsafe { CloseHandle(self.0) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn error(action: &str, name: &str) -> crate::Error {
    // SAFETY: it has no requirements.
    let code = unsafe { GetLastError() };
    alloc::format!("no se puede {action} {name} (error {code})").into()
}

pub struct Output;

impl Write for Output {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut written = 0;
        // SAFETY: the text is valid during the call.
        let done = unsafe {
            let output = GetStdHandle(-11_i32 as u32);
            WriteFile(output, text.as_ptr(), text.len() as u32, &mut written, 0)
        };
        if done != 0 { Ok(()) } else { Err(fmt::Error) }
    }
}

/// Writes without a line break.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {{
        use core::fmt::Write;
        // All at once: each write is a system call.
        let _ = $crate::system::Output.write_str(&alloc::format!($($arg)*));
    }};
}

#[macro_export]
macro_rules! say {
    ($($arg:tt)*) => { $crate::print!("{}\r\n", format_args!($($arg)*)) };
}

pub fn use_utf8() {
    const UTF8: u32 = 65001;
    // SAFETY: it has no requirements.
    unsafe { SetConsoleOutputCP(UTF8) };
}

pub fn exit(code: u32) -> ! {
    // SAFETY: it has no requirements.
    unsafe { ExitProcess(code) }
}

pub fn command_line() -> String {
    // SAFETY: the system returns a null-terminated text.
    unsafe {
        let text = GetCommandLineW();
        let length = (0..).take_while(|&index| *text.add(index) != 0).count();
        String::from_utf16_lossy(core::slice::from_raw_parts(text, length))
    }
}

/// Splits the first word, which may be quoted, from the rest.
pub fn split_word(line: &str) -> (&str, &str) {
    let line = line.trim_start();
    let (word, rest) = match line.strip_prefix('"') {
        Some(quoted) => quoted.split_once('"').unwrap_or((quoted, "")),
        None => line.split_once([' ', '\t']).unwrap_or((line, "")),
    };
    (word, rest.trim_start())
}

/// Path of this executable.
pub fn own_path() -> String {
    let mut path = [0; 1024];
    // SAFETY: the pointer is valid during the call.
    let length = unsafe { GetModuleFileNameW(0, path.as_mut_ptr(), 1024) } as usize;
    String::from_utf16_lossy(&path[..length])
}

/// A file that comes with this executable, in its folder or in the system one.
pub fn find_beside(name: &str) -> Option<String> {
    let own = own_path();
    let (folder, _) = own.rsplit_once('\\')?;
    let system = variable("SystemRoot").unwrap_or_default() + "\\System32";
    let paths = [folder, &system].map(|folder| alloc::format!("{folder}\\{name}"));
    paths.into_iter().find(|path| exists(path))
}

/// Whether the system ships that program or library, without installing them.
pub fn is_built_in(program: &str) -> bool {
    let system = variable("SystemRoot").unwrap_or_default();
    ["System32", "Unix", "Taskman"]
        .iter()
        .any(|folder| exists(&alloc::format!("{system}\\{folder}\\{program}")))
}

pub fn variable(name: &str) -> Option<String> {
    let mut value = [0; 260];
    // SAFETY: the pointers are valid during the call.
    let length =
        unsafe { GetEnvironmentVariableW(wide(name).as_ptr(), value.as_mut_ptr(), 260) } as usize;
    let value = value.get(..length).filter(|value| !value.is_empty())?;
    Some(String::from_utf16_lossy(value))
}

/// Seconds since 1970, in universal time.
pub fn unix_time() -> u64 {
    const BETWEEN_1601_AND_1970: u64 = 11_644_473_600;
    let mut time = 0;
    // SAFETY: the pointer is valid during the call.
    unsafe { GetSystemTimeAsFileTime(&mut time) };
    (time / 10_000_000).saturating_sub(BETWEEN_1601_AND_1970)
}

pub fn read(path: &str) -> Result<Vec<u8>> {
    const READ: u32 = 0x8000_0000;
    const SHARE_READ: u32 = 1;
    const OPEN_EXISTING: u32 = 3;
    let failed = || error("leer", path);
    let name = wide(path);
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let file = CreateFileW(name.as_ptr(), READ, SHARE_READ, 0, OPEN_EXISTING, 0, 0);
        if file == INVALID {
            return Err(failed());
        }
        let file = Handle(file);
        let mut size = 0;
        if GetFileSizeEx(file.0, &mut size) == 0 {
            return Err(failed());
        }
        let mut data = crate::reserve(size as usize)?;
        let mut read = 1;
        while read != 0 {
            let mut chunk = [0; 16 * 1024];
            if ReadFile(file.0, chunk.as_mut_ptr(), chunk.len() as u32, &mut read, 0) == 0 {
                return Err(failed());
            }
            data.extend(&chunk[..read as usize]);
        }
        Ok(data)
    }
}

/// A file being written.
pub struct NewFile {
    file: Handle,
    path: String,
}

impl NewFile {
    pub fn create(path: &str) -> Result<Self> {
        const WRITE: u32 = 0x4000_0000;
        const CREATE_ALWAYS: u32 = 2;
        let name = wide(path);
        // SAFETY: the pointer is valid during the call.
        match unsafe { CreateFileW(name.as_ptr(), WRITE, 0, 0, CREATE_ALWAYS, 0, 0) } {
            INVALID => Err(error("crear", path)),
            file => Ok(Self {
                file: Handle(file),
                path: path.into(),
            }),
        }
    }

    pub fn write(&mut self, data: &[u8]) -> Result {
        for chunk in data.chunks(1 << 20) {
            let (mut written, size) = (0, chunk.len() as u32);
            // SAFETY: the pointers are valid during the call.
            let done = unsafe { WriteFile(self.file.0, chunk.as_ptr(), size, &mut written, 0) };
            if done == 0 || written != size {
                return Err(error("escribir", &self.path));
            }
        }
        Ok(())
    }
}

pub fn write(path: &str, data: &[u8]) -> Result {
    NewFile::create(path)?.write(data)
}

pub fn rename(from: &str, to: &str) -> Result {
    // SAFETY: the pointers are valid during the call.
    match unsafe { MoveFileExW(wide(from).as_ptr(), wide(to).as_ptr(), 0) } {
        0 => Err(error("cambiar de nombre", from)),
        _ => Ok(()),
    }
}

pub fn delete_folder_if_exists(path: &str) -> Result {
    match exists(path) {
        true => delete_folder(path),
        false => Ok(()),
    }
}

/// Creates a folder and any missing ones above it.
pub fn create_folder(path: &str) -> Result {
    if exists(path) {
        return Ok(());
    }
    if let Some((parent, _)) = path.rsplit_once('\\')
        && !parent.ends_with(':')
    {
        create_folder(parent)?;
    }
    // SAFETY: the pointer is valid during the call.
    match unsafe { CreateDirectoryW(wide(path).as_ptr(), 0) } {
        0 => Err(error("crear", path)),
        _ => Ok(()),
    }
}

pub fn exists(path: &str) -> bool {
    // SAFETY: the pointer is valid during the call.
    unsafe { GetFileAttributesW(wide(path).as_ptr()) != u32::MAX }
}

pub fn delete_file(path: &str) -> Result {
    // SAFETY: the pointer is valid during the call.
    match unsafe { DeleteFileW(wide(path).as_ptr()) } {
        0 => Err(error("borrar", path)),
        _ => Ok(()),
    }
}

/// Name, whether it is a real folder (not a link to another), and its size if it is a file.
fn list(folder: &str) -> Vec<(String, bool, u64)> {
    const FOLDER: u32 = 0x10;
    const LINK: u32 = 0x400;
    let mut names = Vec::new();
    // SAFETY: it is a structure of integers, and the pointers are valid.
    unsafe {
        let mut found: Found = core::mem::zeroed();
        let pattern = wide(&alloc::format!("{folder}\\*"));
        let search = FindFirstFileW(pattern.as_ptr(), &mut found);
        if search == INVALID {
            return names;
        }
        loop {
            let end = found.name.iter().position(|&c| c == 0).unwrap_or(260);
            let name = String::from_utf16_lossy(&found.name[..end]);
            if name != "." && name != ".." {
                let size = ((found.size_high as u64) << 32) | found.size_low as u64;
                names.push((name, found.attributes & (FOLDER | LINK) == FOLDER, size));
            }
            if FindNextFileW(search, &mut found) == 0 {
                break;
            }
        }
        FindClose(search);
    }
    names
}

/// Names of the files in a folder.
pub fn files(folder: &str) -> Vec<String> {
    let files = list(folder)
        .into_iter()
        .filter(|(_, is_folder, _)| !is_folder);
    files.map(|(name, _, _)| name).collect()
}

/// Names of the folders in a folder.
pub fn folders(folder: &str) -> Vec<String> {
    let folders = list(folder)
        .into_iter()
        .filter(|(_, is_folder, _)| *is_folder);
    folders.map(|(name, _, _)| name).collect()
}

/// While it lasts, no other `gestor` changes what is installed.
pub struct Turn(Option<Handle>);

impl Turn {
    /// Waits for its turn, at most that long. Without a mutex it goes ahead: they rarely coincide.
    pub fn take(milliseconds: u32) -> Option<Self> {
        const TIMEOUT: u32 = 258;
        // SAFETY: the name ends in a null, and the handle is from here.
        unsafe {
            let mutex = CreateMutexW(0, 0, wide("Global\\windrost-gestor").as_ptr());
            if mutex == 0 {
                return Some(Self(None));
            }
            let mutex = Handle(mutex);
            (WaitForSingleObject(mutex.0, milliseconds) != TIMEOUT).then_some(Self(Some(mutex)))
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Some(mutex) = &self.0 {
            // SAFETY: it is from here, and this thread has it.
            unsafe { ReleaseMutex(mutex.0) };
        }
    }
}

/// Whether someone has a file open, or is running it. Nothing is written to it.
pub fn is_open(path: &str) -> bool {
    const WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const SHARING_VIOLATION: u32 = 32;
    // SAFETY: the pointers are valid during the call.
    unsafe {
        let file = CreateFileW(wide(path).as_ptr(), WRITE, 0, 0, OPEN_EXISTING, 0, 0);
        if file == INVALID {
            return GetLastError() == SHARING_VIOLATION;
        }
        CloseHandle(file);
    }
    false
}

/// Deletes a folder with everything in it.
pub fn delete_folder(path: &str) -> Result {
    for (name, is_folder, _) in list(path) {
        let inner = alloc::format!("{path}\\{name}");
        match is_folder {
            true => delete_folder(&inner)?,
            false => delete_file(&inner)?,
        }
    }
    // SAFETY: the pointer is valid during the call.
    match unsafe { RemoveDirectoryW(wide(path).as_ptr()) } {
        0 => Err(error("borrar", path)),
        _ => Ok(()),
    }
}

/// Free bytes on the disk of that folder, which must exist.
pub fn free_space(folder: &str) -> Result<u64> {
    let (mut available, mut total, mut free) = (0, 0, 0);
    // SAFETY: the pointers are valid during the call.
    let done = unsafe {
        GetDiskFreeSpaceExW(wide(folder).as_ptr(), &mut available, &mut total, &mut free)
    };
    match done {
        0 => Err(error("consultar el espacio de", folder)),
        _ => Ok(available),
    }
}

/// What a folder takes up, with everything inside it.
pub fn folder_size(folder: &str) -> u64 {
    list(folder)
        .into_iter()
        .map(|(name, is_folder, size)| match is_folder {
            true => folder_size(&alloc::format!("{folder}\\{name}")),
            false => size,
        })
        .sum()
}

/// Today, as `20270101`, which is how the registry writes the day an app was installed.
pub fn today() -> String {
    let mut time = [0; 8];
    // SAFETY: they are the eight numbers of `SYSTEMTIME`.
    unsafe { GetLocalTime(time.as_mut_ptr()) };
    let [year, month, _, day, ..] = time;
    alloc::format!("{year}{month:02}{day:02}")
}

/// System DLL. `None` if it does not exist.
pub fn library(name: &str) -> Option<u64> {
    // SAFETY: they are system DLLs, which can be loaded at any time.
    Some(unsafe { LoadLibraryW(wide(name).as_ptr()) }).filter(|&module| module != 0)
}

/// A function of a loaded DLL, by its name.
pub fn function(module: u64, name: &str) -> Option<u64> {
    let name = alloc::format!("{name}\0");
    // SAFETY: the module is loaded, and the text ends in a null.
    Some(unsafe { GetProcAddress(module, name.as_ptr()) }).filter(|&found| found != 0)
}

pub enum Symbol<'a> {
    Name(&'a str),
    Number(u16),
}

pub fn has_symbol(module: u64, symbol: &Symbol) -> bool {
    let name;
    let pointer = match symbol {
        Symbol::Name(text) => {
            name = alloc::format!("{text}\0");
            name.as_ptr()
        }
        Symbol::Number(number) => ptr::without_provenance(*number as usize),
    };
    // SAFETY: the module is loaded, and such a low pointer is taken as a number.
    unsafe { GetProcAddress(module, pointer) != 0 }
}

/// A function that only windrost has.
fn own_function(name: &str) -> Option<u64> {
    let kernel32 = library("kernel32.dll")?;
    let name = alloc::format!("{name}\0");
    // SAFETY: the text ends in a null.
    Some(unsafe { GetProcAddress(kernel32, name.as_ptr()) }).filter(|&found| found != 0)
}

/// Whether the rights of an administrator have to be asked for. On Windows, whoever opens it does.
pub fn needs_permission() -> bool {
    type IsElevated = unsafe extern "system" fn() -> i32;
    // SAFETY: it is the signature of that function.
    own_function("MiosIsElevated")
        .is_some_and(|found| unsafe { core::mem::transmute::<u64, IsElevated>(found)() == 0 })
}

/// Does an order of this program with the rights of an administrator, if the user agrees, and
/// returns its exit code.
pub fn run_as_administrator(order: &str) -> Result<u32> {
    elevate(&own_path(), order)
}

/// Opens a program with them, if the user agrees. It writes in this same console.
fn elevate(program: &str, arguments: &str) -> Result<u32> {
    type Elevate = unsafe extern "system" fn(*const u16, *const u16, *const u16, i32, i32) -> u64;
    const NORMAL: i32 = 1;
    const CANCELLED: u32 = 1223;
    let line = wide(alloc::format!("\"{program}\" {arguments}").trim_end());
    let (name, none) = (wide(program), [0]);
    let elevate = own_function("MiosElevate").ok_or("hacen falta permisos de administrador")?;
    // SAFETY: it is the signature of that function, and the texts end in a null.
    unsafe {
        let elevate = core::mem::transmute::<u64, Elevate>(elevate);
        let process = elevate(name.as_ptr(), line.as_ptr(), none.as_ptr(), NORMAL, 1);
        if process == 0 {
            return Err(match GetLastError() {
                CANCELLED => "hacía falta tu permiso, y no se ha dado".into(),
                _ => error("pedir permiso para", program),
            });
        }
        let process = Handle(process);
        let mut code = 1;
        WaitForSingleObject(process.0, u32::MAX);
        GetExitCodeProcess(process.0, &mut code);
        Ok(code)
    }
}

/// Runs a program in this same console and returns its exit code.
pub fn run(program: &str, arguments: &str) -> Result<u32> {
    const USE_HANDLES: u32 = 0x100;
    const SUSPENDED: u32 = 4;
    const NEEDS_ELEVATION: u32 = 740;
    const VIRTUAL_TERMINAL: u32 = 4;
    // SAFETY: it has no requirements.
    let handles = [-10_i32, -11, -12].map(|which| unsafe { GetStdHandle(which as u32) });
    // Like PowerShell: some apps, such as `viu`, assume that the console understands colors and
    // answers queries. If the output is not a console, nothing happens. SAFETY: the pointer is
    // valid during the call.
    unsafe {
        let mut mode = 0;
        if GetConsoleMode(handles[1], &mut mode) != 0 {
            SetConsoleMode(handles[1], mode | VIRTUAL_TERMINAL);
        }
    }
    let startup = Startup {
        size: size_of::<Startup>() as u32,
        unused: [0; 14],
        flags: USE_HANDLES,
        more: [0; 2],
        handles,
    };
    let mut command = wide(alloc::format!("\"{program}\" {arguments}").trim_end());
    let mut started = Started::default();
    // SAFETY: the pointers are valid during each call.
    unsafe {
        let name = wide(program);
        let done = CreateProcessW(
            name.as_ptr(),
            command.as_mut_ptr(),
            0,
            0,
            1,
            SUSPENDED,
            0,
            ptr::null(),
            &startup,
            &mut started,
        );
        if done == 0 {
            return match GetLastError() {
                NEEDS_ELEVATION => elevate(program, arguments),
                _ => Err(error("ejecutar", program)),
            };
        }
        let (process, thread) = (Handle(started.process), Handle(started.thread));
        // When opened from the desktop, only this program and the new one are in the console. It is
        // left to the new one: those with windows, like Rustyard, close it if there is nobody else.
        let mut others = [0; 3];
        if GetConsoleProcessList(others.as_mut_ptr(), others.len() as u32) == 2 {
            FreeConsole();
        }
        ResumeThread(thread.0);
        let mut code = 0;
        WaitForSingleObject(process.0, u32::MAX);
        match GetExitCodeProcess(process.0, &mut code) {
            0 => Err(error("ejecutar", program)),
            _ => Ok(code),
        }
    }
}
