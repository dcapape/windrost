//! Opening programs and distributing the input and the outputs.

use crate::expand::unquoted;
use crate::parse::{Kind, Redirection};
use ordenes::pages;
use ordenes::words::variable;
use std::ffi::c_char;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::{env, mem, ptr};

type Handle = *mut core::ffi::c_void;

#[repr(C)]
struct Startup {
    size: u32,
    reserved: *const u16,
    desktop: *const u16,
    title: *const u16,
    place: [u32; 7],
    flags: u32,
    show: u16,
    extra_size: u16,
    extra: *const u8,
    standard: [Handle; 3],
}

#[repr(C)]
struct Created {
    process: Handle,
    thread: Handle,
    ids: [u32; 2],
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(which: u32) -> Handle;
    fn SetStdHandle(which: u32, handle: Handle) -> i32;
    fn GetCurrentProcess() -> Handle;
    fn DuplicateHandle(
        from: Handle,
        handle: Handle,
        to: Handle,
        result: *mut Handle,
        access: u32,
        inherit: i32,
        options: u32,
    ) -> i32;
    fn CreatePipe(reader: *mut Handle, writer: *mut Handle, security: usize, size: u32) -> i32;
    fn CreateProcessW(
        program: *const u16,
        line: *mut u16,
        process_security: usize,
        thread_security: usize,
        inherit: i32,
        flags: u32,
        environment: usize,
        folder: *const u16,
        startup: *const Startup,
        created: *mut Created,
    ) -> i32;
    fn WaitForSingleObject(handle: Handle, ms: u32) -> u32;
    fn GetExitCodeProcess(process: Handle, code: *mut u32) -> i32;
    fn LoadLibraryW(name: *const u16) -> Handle;
    fn GetProcAddress(module: Handle, name: *const c_char) -> Handle;
}

/// `SHELLEXECUTEINFOW`.
#[repr(C)]
struct Information {
    size: u32,
    mask: u32,
    window: usize,
    verb: *const u16,
    file: *const u16,
    arguments: *const u16,
    folder: *const u16,
    show: i32,
    instance: usize,
    unused: [usize; 3],
    hot_key: u32,
    icon: usize,
    process: Handle,
}

const _: () = assert!(size_of::<Information>() == 112);

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// The number of the input, the output and the errors for `GetStdHandle`.
fn slot(number: usize) -> u32 {
    (-10 - number as i32) as u32
}

/// The current input or an output.
pub fn standard(number: usize) -> Handle {
    // SAFETY: it has no requirements.
    unsafe { GetStdHandle(slot(number)) }
}

fn duplicate(handle: Handle, inherit: bool) -> Option<OwnedHandle> {
    const SAME_ACCESS: u32 = 2;
    let mut copy = ptr::null_mut();
    // SAFETY: `copy` is valid during the call, and if it succeeds it is ours alone.
    unsafe {
        let own = GetCurrentProcess();
        let done = DuplicateHandle(own, handle, own, &mut copy, 0, inherit as i32, SAME_ACCESS);
        (done != 0 && !copy.is_null()).then(|| OwnedHandle::from_raw_handle(copy))
    }
}

/// While it exists, the input or the outputs are different ones.
#[derive(Default)]
pub struct Redirected {
    before: Vec<(usize, Handle)>,
    /// What has been opened and has to be closed.
    opened: Vec<OwnedHandle>,
}

impl Redirected {
    pub fn set(&mut self, number: usize, handle: OwnedHandle) {
        let _ = io::stdout().flush();
        self.before.push((number, standard(number)));
        // SAFETY: the handle stays open until the previous one is set.
        unsafe { SetStdHandle(slot(number), handle.as_raw_handle()) };
        self.opened.push(handle);
    }
}

impl Drop for Redirected {
    fn drop(&mut self) {
        let _ = io::stdout().flush();
        for &(number, handle) in self.before.iter().rev() {
            // SAFETY: it is the one that was there.
            unsafe { SetStdHandle(slot(number), handle) };
        }
    }
}

/// Opens what the redirections ask for, from left to right.
pub fn redirect(list: &[Redirection]) -> Result<Redirected, String> {
    let mut redirected = Redirected::default();
    // 3 to 9 belong to nobody, but they serve to save another one: `3>&1 1>&2 2>&3`.
    let mut others: [Option<OwnedHandle>; 10] = Default::default();
    for Redirection { from, kind, target } in list {
        let handle = match kind {
            Kind::Same => {
                let number = target.parse::<usize>().unwrap_or(9);
                let handle = match number {
                    0..=2 => Some(standard(number)),
                    _ => others[number].as_ref().map(|handle| handle.as_raw_handle()),
                };
                let copy = handle.and_then(|handle| duplicate(handle, false));
                copy.ok_or_else(|| format!("No hay nada abierto con el número {number}."))?
            }
            _ => {
                let name = unquoted(target);
                let name = match (name.to_ascii_lowercase().as_str(), kind) {
                    ("con", Kind::Read) => "CONIN$",
                    ("con", _) => "CONOUT$",
                    _ => name,
                };
                let mut options = File::options();
                match kind {
                    Kind::Read => options.read(true),
                    Kind::Append => options.append(true).create(true),
                    _ => options.write(true).create(true).truncate(true),
                };
                let file = options.open(name);
                file.map_err(|error| explain(&error))?.into()
            }
        };
        match from {
            0..=2 => redirected.set(*from, handle),
            _ => others[*from] = Some(handle),
        }
    }
    Ok(redirected)
}

fn explain(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(2) => "El sistema no puede encontrar el archivo especificado.".to_owned(),
        Some(3) => "El sistema no puede encontrar la ruta especificada.".to_owned(),
        Some(5) => "Acceso denegado.".to_owned(),
        _ => error.to_string(),
    }
}

/// The two ends of a pipe: the one to read from and the one to write to.
pub fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut reader, mut writer) = (ptr::null_mut(), ptr::null_mut());
    // SAFETY: the pointers are valid, and what is opened is ours alone.
    unsafe {
        if CreatePipe(&mut reader, &mut writer, 0, 0) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            OwnedHandle::from_raw_handle(reader),
            OwnedHandle::from_raw_handle(writer),
        ))
    }
}

pub fn read_all(reader: OwnedHandle) -> String {
    let mut data = Vec::new();
    let _ = File::from(reader).read_to_end(&mut data);
    pages::decode(&data).into_owned()
}

/// A running program. When opening a shortcut to a document there may be no new one.
pub struct Child(Option<OwnedHandle>);

impl Child {
    pub fn wait(self) -> i32 {
        let Some(process) = self.0 else {
            return 0;
        };
        let mut code = 0;
        // SAFETY: the handle is valid as long as `process` exists.
        unsafe {
            WaitForSingleObject(process.as_raw_handle(), u32::MAX);
            GetExitCodeProcess(process.as_raw_handle(), &mut code);
        }
        code as i32
    }
}

/// Opens a program with that command line, as is, and the current input and outputs.
pub fn spawn(program: &Path, line: &str, folder: Option<&str>) -> Result<Child, String> {
    const USE_STANDARD: u32 = 0x100;
    let _ = io::stdout().flush();
    let program = wide(&program.display().to_string());
    let folder = folder.map(wide);
    let mut line = wide(line);
    // Only these copies are inherited, and only while it is being opened: if another program kept
    // one end of a pipe, there would be no way to know when it ends.
    let copies = [0, 1, 2].map(|number| duplicate(standard(number), true));
    let mut created = Created {
        process: ptr::null_mut(),
        thread: ptr::null_mut(),
        ids: [0; 2],
    };
    let startup = Startup {
        size: size_of::<Startup>() as u32,
        reserved: ptr::null(),
        desktop: ptr::null(),
        title: ptr::null(),
        place: [0; 7],
        flags: USE_STANDARD,
        show: 0,
        extra_size: 0,
        extra: ptr::null(),
        standard: [0, 1, 2].map(|number| {
            let copy: &Option<OwnedHandle> = &copies[number];
            copy.as_ref()
                .map_or(ptr::null_mut(), |copy| copy.as_raw_handle())
        }),
    };
    // SAFETY: the texts end in a null and all the pointers are valid in the call.
    unsafe {
        let done = CreateProcessW(
            program.as_ptr(),
            line.as_mut_ptr(),
            0,
            0,
            1,
            0,
            0,
            folder
                .as_ref()
                .map_or(ptr::null(), |folder| folder.as_ptr()),
            &startup,
            &mut created,
        );
        if done == 0 {
            return Err(explain(&io::Error::last_os_error()));
        }
        drop(OwnedHandle::from_raw_handle(created.thread));
        Ok(Child(Some(OwnedHandle::from_raw_handle(created.process))))
    }
}

/// Opens what is not a program, such as a shortcut or an address: `shell32.dll` knows how, and is
/// only loaded if needed.
pub fn follow(link: &Path, arguments: &str, folder: Option<&str>) -> Result<Child, String> {
    type Open = unsafe extern "system" fn(*mut Information) -> i32;
    const KEEP_PROCESS: u32 = 0x40;
    /// If it is a console one, it should use this one, like the other programs.
    const SAME_CONSOLE: u32 = 0x8000;
    const NORMAL: i32 = 1;
    let _ = io::stdout().flush();
    let link = wide(&link.display().to_string());
    let arguments = wide(arguments.trim_start());
    let folder = folder.map(wide);
    let folder = folder.as_ref();
    let mut information = Information {
        size: size_of::<Information>() as u32,
        mask: KEEP_PROCESS | SAME_CONSOLE,
        window: 0,
        verb: ptr::null(),
        file: link.as_ptr(),
        arguments: arguments.as_ptr(),
        folder: folder.map_or(ptr::null(), |folder| folder.as_ptr()),
        show: NORMAL,
        instance: 0,
        unused: [0; 3],
        hot_key: 0,
        icon: 0,
        process: ptr::null_mut(),
    };
    // SAFETY: the function is the one with that name, and the texts end in a null and outlive the
    // call.
    unsafe {
        let shell = LoadLibraryW(wide("shell32.dll").as_ptr());
        let open = GetProcAddress(shell, c"ShellExecuteExW".as_ptr());
        if open.is_null() || mem::transmute::<Handle, Open>(open)(&mut information) == 0 {
            return Err(explain(&io::Error::last_os_error()));
        }
        let process = information.process;
        let process = (!process.is_null()).then(|| OwnedHandle::from_raw_handle(process));
        Ok(Child(process))
    }
}

/// The programs that elsewhere have another meaning: outside `cmd`, `find` is the Unix one. Theirs
/// are in a folder that is not in the `PATH`.
const ONLY_HERE: [&str; 3] = ["find", "sort", "timeout"];
const ONLY_HERE_FOLDER: &str = "cmd-only";

/// One of those, also if it is written with its whole path in Windows.
fn only_here(name: &str) -> Option<PathBuf> {
    let lower = name.to_lowercase();
    let (folder, file) = lower.rsplit_once(['\\', '/']).unwrap_or(("", &lower));
    let file = file.strip_suffix(".exe").unwrap_or(file);
    let system = Path::new(&variable("SystemRoot")).join("System32");
    let is_there = folder.is_empty()
        || Path::new(folder) == Path::new(&system.to_string_lossy().to_lowercase());
    if !is_there || !ONLY_HERE.contains(&file) {
        return None;
    }
    let path = system.join(ONLY_HERE_FOLDER).join(format!("{file}.exe"));
    path.is_file().then_some(path)
}

/// Where a program is, if it is there: in the current folder or in those of `PATH`, with its
/// extension or without it.
pub fn find(name: &str) -> Option<PathBuf> {
    let name = name.replace('"', "");
    if name.trim_matches(['.', '\\', ' ']).is_empty() {
        return None;
    }
    let extensions = match variable("PATHEXT") {
        list if list.is_empty() => ".COM;.EXE;.BAT;.CMD".to_owned(),
        list => list,
    };
    let has_extension = Path::new(&name).extension().is_some();
    let look = |folder: &Path| {
        let exact = folder.join(&name);
        if has_extension && exact.is_file() {
            return Some(exact);
        }
        let mut endings = extensions.split(';').filter(|ending| !ending.is_empty());
        endings.find_map(|ending| {
            let path = folder.join(format!("{name}{}", ending.to_lowercase()));
            path.is_file().then_some(path)
        })
    };
    let current = env::current_dir().unwrap_or_default();
    if let Some(found) = look(&current) {
        return Some(found);
    }
    if let Some(found) = only_here(&name) {
        return Some(found);
    }
    if name.contains(['\\', ':']) {
        return None;
    }
    let path = variable("PATH");
    let mut folders = path.split(';').filter(|folder| !folder.is_empty());
    folders.find_map(|folder| look(Path::new(unquoted(folder))))
}

/// Sets a pipe as the output of `action` and returns what it has written.
pub fn capture(action: impl FnOnce() -> Result<Child, String>) -> Result<(String, i32), String> {
    let (reader, writer) = pipe().map_err(|error| error.to_string())?;
    let child = {
        let mut redirected = Redirected::default();
        redirected.set(1, writer);
        action()?
    };
    let text = read_all(reader);
    Ok((text, child.wait()))
}
