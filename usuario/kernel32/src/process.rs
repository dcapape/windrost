use crate::environment;
use crate::native::*;
use crate::processes::ask_process;
use crate::system::processor_mask;
use crate::text::{copy_text, pointer, to_wide, units, wide};
use crate::thread::teb;
use crate::{Bool, FALSE, TRUE, check, elevation, error, fail, finish, security};
use alloc::string::String;
use alloc::vec::Vec;
use comun::nt::{
    self, CURRENT_PROCESS, NewProcess, ProcessBasicInformation, Status, UnicodeString, integrity,
};
use comun::user::Lock;
use core::ptr;
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering};

#[unsafe(no_mangle)]
pub extern "system" fn ExitProcess(code: u32) -> ! {
    // SAFETY: it has no requirements.
    unsafe { RtlExitUserProcess(code) }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcess() -> u64 {
    CURRENT_PROCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn TerminateProcess(process: u64, code: u32) -> Bool {
    if process == 0 {
        return fail(error::INVALID_HANDLE);
    }
    // SAFETY: if the handle is not valid, the kernel rejects it.
    check(unsafe { NtTerminateProcess(process, code) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCurrentProcessId() -> u32 {
    // SAFETY: the environment block is always valid.
    unsafe { (*teb()).process_id as u32 }
}

fn information(process: u64) -> Result<ProcessBasicInformation, Status> {
    let mut information = ProcessBasicInformation::default();
    let size = size_of::<ProcessBasicInformation>() as u32;
    let buffer = (&raw mut information).cast();
    // SAFETY: the pointers are valid during the call.
    unsafe { NtQueryInformationProcess(process, 0, buffer, size, ptr::null_mut()) }.ok()?;
    Ok(information)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetExitCodeProcess(process: u64, code: *mut u32) -> Bool {
    let information = information(process);
    finish(information.map(|found| unsafe { *code = found.exit_status as u32 }))
}

#[unsafe(no_mangle)]
pub extern "system" fn GetProcessId(process: u64) -> u32 {
    match information(process) {
        Ok(found) => found.process_id as u32,
        Err(status) => check(status) as u32,
    }
}

static ERROR_MODE: AtomicU32 = AtomicU32::new(0);

/// An error always ends the process without asking, so it is only remembered.
#[unsafe(no_mangle)]
pub extern "system" fn SetErrorMode(mode: u32) -> u32 {
    ERROR_MODE.swap(mode, Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetErrorMode() -> u32 {
    ERROR_MODE.load(Ordering::Relaxed)
}

#[unsafe(no_mangle)]
pub extern "system" fn GetThreadErrorMode() -> u32 {
    GetErrorMode()
}

/// The Win32 priority classes, which are also used for `CreateProcessW`, and those of the kernel.
pub const PRIORITY_CLASSES: [(u32, u8); 6] = [
    (0x20, nt::priority::NORMAL),
    (0x40, nt::priority::IDLE),
    (0x80, nt::priority::HIGH),
    (0x100, nt::priority::REAL_TIME),
    (0x4000, nt::priority::BELOW_NORMAL),
    (0x8000, nt::priority::ABOVE_NORMAL),
];

#[unsafe(no_mangle)]
pub extern "system" fn GetPriorityClass(process: u64) -> u32 {
    match ask_process::<[u8; 2]>(process, nt::process::PRIORITY_CLASS) {
        Ok([_, class]) => {
            let found = PRIORITY_CLASSES.iter().find(|(_, native)| *native == class);
            found.map_or(0, |&(own, _)| own)
        }
        Err(status) => check(status) as u32,
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn SetPriorityClass(process: u64, class: u32) -> Bool {
    /// `PROCESS_MODE_BACKGROUND_BEGIN` and `END`: they also change the order on the disk, which
    /// here is that of arrival.
    const BACKGROUND: [u32; 2] = [0x10_0000, 0x20_0000];
    if BACKGROUND.contains(&class) {
        return TRUE;
    }
    let Some(&(_, native)) = PRIORITY_CLASSES.iter().find(|(own, _)| *own == class) else {
        return fail(error::INVALID_PARAMETER);
    };
    let (class, asked) = (nt::process::PRIORITY_CLASS, [0, native]);
    // SAFETY: the pointer is valid during the call.
    check(unsafe { NtSetInformationProcess(process, class, asked.as_ptr(), 2) })
}

/// It is accepted, but there is no power-saving mode or anything else to change.
#[unsafe(no_mangle)]
pub extern "system" fn SetProcessInformation(_process: u64, _: u32, _: u64, _size: u32) -> Bool {
    TRUE
}

/// None takes the system down with it on ending.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn IsProcessCritical(_process: u64, critical: *mut Bool) -> Bool {
    unsafe { *critical = FALSE };
    TRUE
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetProcessAffinityMask(
    process: u64,
    process_mask: *mut u64,
    system_mask: *mut u64,
) -> Bool {
    let found = ask_process::<ProcessBasicInformation>(process, nt::process::BASIC);
    finish(found.map(|found| {
        // SAFETY: the caller guarantees it.
        unsafe { (*process_mask, *system_mask) = (found.affinity, processor_mask()) }
    }))
}

#[unsafe(no_mangle)]
pub extern "system" fn SetProcessAffinityMask(process: u64, mask: u64) -> Bool {
    let (class, size) = (nt::process::AFFINITY, size_of::<u64>() as u32);
    // SAFETY: the pointer is valid during the call.
    check(unsafe { NtSetInformationProcess(process, class, (&raw const mask).cast(), size) })
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineW() -> *const u16 {
    // SAFETY: the kernel ends it in a null.
    unsafe { (*parameters()).command_line.buffer }
}

#[unsafe(no_mangle)]
pub extern "system" fn GetCommandLineA() -> *const u8 {
    static CONVERTED: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());
    if CONVERTED.load(Ordering::Acquire).is_null() {
        // SAFETY: same as above.
        let text = units(unsafe { &(*parameters()).command_line });
        let mut text = String::from_utf16_lossy(text).into_bytes();
        text.push(0);
        // If two threads coincide, either one's is valid.
        CONVERTED.store(text.leak().as_mut_ptr(), Ordering::Release);
    }
    CONVERTED.load(Ordering::Acquire)
}

/// `STARTUPINFO`; the `A` and `W` versions only change the type of the pointers.
#[repr(C)]
pub struct StartupInfo {
    pub size: u32,
    texts: [u64; 3],
    window: [u32; 7],
    pub flags: u32,
    pub show: [u16; 2],
    reserved: u64,
    pub standard: [u64; 3],
}

const _: () = assert!(size_of::<StartupInfo>() == 104);

unsafe fn startup_info(target: *mut StartupInfo) {
    unsafe {
        *target = StartupInfo {
            size: size_of::<StartupInfo>() as u32,
            texts: [0; 3],
            window: [0; 7],
            flags: 0,
            show: [0; 2],
            reserved: 0,
            standard: [0; 3],
        };
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoW(target: *mut StartupInfo) {
    unsafe { startup_info(target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetStartupInfoA(target: *mut StartupInfo) {
    unsafe { startup_info(target) }
}

/// `PROCESS_INFORMATION`.
#[repr(C)]
pub struct ProcessInformation {
    pub process: u64,
    pub thread: u64,
    process_id: u32,
    thread_id: u32,
}

const SEPARATOR: u16 = b'\\' as u16;
const DOT: u16 = b'.' as u16;

fn is_file(path: &[u16]) -> bool {
    const DIRECTORY: u32 = 0x10;
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    // SAFETY: the path ends in a null.
    let attributes = unsafe { crate::file::GetFileAttributesW(path.as_ptr()) };
    attributes != u32::MAX && attributes & DIRECTORY == 0
}

fn full(path: &[u16]) -> Vec<u16> {
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut buffer = alloc::vec![0; path.len() + 600];
    // SAFETY: the size is that of the area.
    let length = unsafe {
        crate::file::GetFullPathNameW(
            path.as_ptr(),
            buffer.len() as u32,
            buffer.as_mut_ptr(),
            ptr::null_mut(),
        )
    };
    buffer.truncate(length as usize);
    buffer
}

fn has_folder(name: &[u16]) -> bool {
    name.iter()
        .any(|&c| c == SEPARATOR || c == b'/' as u16 || c == b':' as u16)
}

/// Looks for a file where Windows would: next to the program, in the current folder, in the system
/// ones and in those of `PATH`.
fn search(folders: Option<&[u16]>, name: &[u16], extension: &[u16]) -> Option<Vec<u16>> {
    let file_name = name
        .rsplit(|&c| c == SEPARATOR || c == b'/' as u16)
        .next()?;
    let mut name = name.to_vec();
    if !file_name.contains(&DOT) {
        name.extend(extension);
    }
    if has_folder(&name) {
        return is_file(&name).then(|| full(&name));
    }
    let mut candidates: Vec<Vec<u16>> = Vec::new();
    match folders {
        Some(folders) => {
            candidates.extend(folders.split(|&c| c == b';' as u16).map(<[u16]>::to_vec))
        }
        None => {
            // SAFETY: the kernel fills in the parameters.
            let program = units(unsafe { &(*parameters()).image_path });
            let end = program.iter().rposition(|&c| c == SEPARATOR).unwrap_or(0);
            candidates.push(program[..end].to_vec());
            candidates.push([DOT].to_vec());
            for folder in ["C:\\Windows\\System32", "C:\\Windows"] {
                candidates.push(folder.encode_utf16().collect());
            }
            if let Some(path) = environment::find(&"PATH".encode_utf16().collect::<Vec<_>>()) {
                candidates.extend(path.split(|&c| c == b';' as u16).map(<[u16]>::to_vec));
            }
        }
    }
    candidates
        .into_iter()
        .filter(|c| !c.is_empty())
        .find_map(|mut candidate| {
            if candidate.last() != Some(&SEPARATOR) {
                candidate.push(SEPARATOR);
            }
            candidate.extend(&name);
            is_file(&candidate).then(|| full(&candidate))
        })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SearchPathW(
    folders: *const u16,
    name: *const u16,
    extension: *const u16,
    size: u32,
    buffer: *mut u16,
    file_part: *mut *mut u16,
) -> u32 {
    let folders = (!folders.is_null()).then(|| unsafe { wide(folders) });
    let Some(found) = search(folders, unsafe { wide(name) }, unsafe { wide(extension) }) else {
        return fail(error::FILE_NOT_FOUND) as u32;
    };
    let length = unsafe { copy_text(&found, buffer, size) };
    if !file_part.is_null() && length < size {
        let name = found
            .iter()
            .rposition(|&c| c == SEPARATOR)
            .map_or(0, |i| i + 1);
        unsafe { *file_part = buffer.add(name) };
    }
    length
}

/// Finds the program of a command line.
pub fn program_of(line: &[u16]) -> Option<Vec<u16>> {
    split_program(line).map(|(path, _)| path)
}

/// The program of a command line, and the line as the program sees it: a name with spaces that was not in
/// quotes gets them, or the program would take part of its name as arguments.
fn split_program(line: &[u16]) -> Option<(Vec<u16>, Vec<u16>)> {
    const QUOTE: u16 = b'"' as u16;
    let extension: Vec<u16> = ".exe".encode_utf16().collect();
    let line = &line[line.iter().take_while(|&&c| c == 32 || c == 9).count()..];
    if let Some(rest) = line.strip_prefix(&[QUOTE]) {
        let end = rest.iter().position(|&c| c == QUOTE).unwrap_or(rest.len());
        return search(None, &rest[..end], &extension).map(|path| (path, line.to_vec()));
    }
    // Without quotes, the name may contain spaces: each split is tried.
    let is_space = |c: u16| c == 32 || c == 9;
    let mut cuts = (1..=line.len()).filter(|&i| i == line.len() || is_space(line[i]));
    cuts.find_map(|end| {
        let (name, rest) = line.split_at(end);
        let path = search(None, name, &extension)?;
        let line = match name.iter().any(|&c| is_space(c)) {
            true => [&[QUOTE], name, &[QUOTE], rest].concat(),
            false => line.to_vec(),
        };
        Some((path, line))
    })
}

fn string(text: &[u16]) -> UnicodeString {
    UnicodeString {
        length: text.len() as u16 * 2,
        maximum_length: text.len() as u16 * 2,
        buffer: text.as_ptr().cast_mut(),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessW(
    program: *const u16,
    line: *const u16,
    _process_security: u64,
    _thread_security: u64,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    unsafe {
        create_with(
            0, program, line, inherit, flags, variables, directory, startup, result,
        )
    }
}

/// With the credentials of `token`, or with those of this process if it is zero.
#[allow(clippy::too_many_arguments)]
pub unsafe fn create_with(
    token: u64,
    program: *const u16,
    line: *const u16,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u16,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    const SUSPENDED: u32 = 0x4;
    const UNICODE_ENVIRONMENT: u32 = 0x400;
    const USE_STANDARD: u32 = 0x100;
    const NEW_GROUP: u32 = 0x200;
    const DEBUG: u32 = 1;
    const DEBUG_ONLY_THIS: u32 = 2;
    /// `DETACHED_PROCESS` and `CREATE_NO_WINDOW`: the process is left without a console.
    const NO_CONSOLE: u32 = 0x8 | 0x0800_0000;
    const NEW_CONSOLE: u32 = 0x10;
    const EXTENDED_STARTUP: u32 = 0x8_0000;
    const LEAVES_JOBS: u32 = 0x0100_0000;
    let mut line = unsafe { wide(line) }.to_vec();
    let path = if program.is_null() {
        split_program(&line).map(|(path, quoted)| {
            line = quoted;
            path
        })
    } else {
        // Here nothing is searched for anywhere and the extension is not added.
        let program = unsafe { wide(program) };
        is_file(program).then(|| full(program))
    };
    let Some(path) = path else {
        return fail(error::FILE_NOT_FOUND);
    };
    let line = if line.is_empty() {
        [&[34], &path[..], &[34]].concat()
    } else {
        line
    };
    if line.len() > 32767 {
        return fail(error::INVALID_PARAMETER);
    }
    let level = security::level_with(token);
    if elevation::is_required(&path, level) {
        return elevation::refuse();
    }
    // `STARTUPINFOEX` has the list after it.
    let wanted = match flags & EXTENDED_STARTUP {
        0 => Default::default(),
        _ => unsafe { crate::pseudo::wanted(*startup.add(1).cast()) },
    };
    let confined = match &wanted.confinement {
        None => None,
        Some(to) => match unsafe { crate::container::confine(token, to, wanted.is_less) } {
            None => return FALSE,
            Some(token) => Some(crate::file::Handle(token)),
        },
    };
    let token = confined.as_ref().map_or(token, |confined| confined.0);
    let environment = if variables.is_null() {
        match &confined {
            None => environment::inherited(),
            Some(confined) => environment::confined(confined.0),
        }
    } else if flags & UNICODE_ENVIRONMENT != 0 {
        unsafe { environment::copy(variables) }
    } else {
        let mut next = variables.cast::<u8>();
        let mut block = Vec::new();
        loop {
            let variable = unsafe { to_wide(next) };
            block.extend(&variable);
            if variable.len() <= 1 {
                break block;
            }
            next = unsafe { next.add(crate::text::lstrlenA(next) as usize + 1) };
        }
    };
    let directory = if directory.is_null() {
        full(&[DOT])
    } else {
        full(unsafe { wide(directory) })
    };
    let attributes = {
        let path: Vec<u16> = directory.iter().copied().chain([0]).collect();
        unsafe { crate::file::GetFileAttributesW(path.as_ptr()) }
    };
    if attributes == u32::MAX || attributes & 0x10 == 0 {
        return fail(error::DIRECTORY);
    }
    let mut directory = directory;
    if directory.last() != Some(&SEPARATOR) {
        directory.push(SEPARATOR);
    }

    let own = unsafe { &*parameters() };
    let standard = match unsafe { startup.as_ref() } {
        Some(startup) if startup.flags & USE_STANDARD != 0 => startup.standard,
        // All three are those of the virtual console.
        _ if wanted.console != 0 => [0; 3],
        _ => [own.standard_input, own.standard_output, own.standard_error],
    };
    let mut request = NewProcess {
        image_path: string(&path),
        command_line: string(&line),
        current_directory: string(&directory),
        environment: environment.as_ptr(),
        environment_length: environment.len() as u64,
        standard,
        inherit: (inherit != FALSE) as u32,
        suspended: (flags & SUSPENDED != 0) as u32,
        flags: if flags & NEW_GROUP != 0 {
            NewProcess::NEW_GROUP
        } else {
            0
        } | if flags & NO_CONSOLE != 0 {
            NewProcess::NO_CONSOLE
        } else if flags & NEW_CONSOLE != 0 {
            NewProcess::NEW_CONSOLE
        } else {
            0
        } | {
            let class = PRIORITY_CLASSES.iter().find(|(own, _)| flags & own != 0);
            class.map_or(0, |&(_, native)| (native as u64) << NewProcess::PRIORITY)
        } | if flags & LEAVES_JOBS != 0 {
            NewProcess::LEAVES_JOBS
        } else {
            0
        },
        process: 0,
        thread: 0,
        process_id: 0,
        thread_id: 0,
        console: 0,
        pseudo_console: 0,
        parent: 0,
        handles: ptr::null(),
        handle_count: 0,
        jobs: ptr::null(),
        job_count: 0,
        token,
        debug: 0,
        section: 0,
    };
    if let Some((jobs, count)) = wanted.jobs {
        (request.jobs, request.job_count) = (jobs, count);
    }
    (request.pseudo_console, request.parent) = (wanted.console, wanted.parent);
    if let Some((handles, count)) = wanted.handles {
        (request.handles, request.handle_count) = (handles, count);
    }
    if flags & (DEBUG | DEBUG_ONLY_THIS) != 0 {
        if check(DbgUiConnectToDbg()) == FALSE {
            return FALSE;
        }
        request.debug = DbgUiGetThreadDebugObject();
        if flags & DEBUG_ONLY_THIS != 0 {
            request.flags |= NewProcess::DEBUG_ONLY_THIS;
        }
    }
    if check(unsafe { NtCreateProcessFromRequest(&mut request) }) == FALSE {
        return FALSE;
    }
    unsafe {
        *result = ProcessInformation {
            process: request.process,
            thread: request.thread,
            process_id: request.process_id as u32,
            thread_id: request.thread_id as u32,
        }
    };
    if request.console != 0 {
        // The window of the console of a program with more rights has the same ones: whoever could
        // change it could give the program orders.
        let is_given = security::level() >= integrity::SYSTEM;
        show_console(request.console as u32, if is_given { token } else { 0 });
    }
    TRUE
}

/// Opens the window of a new console. If it cannot, the program continues without being seen.
pub fn show_console(console: u32, token: u64) {
    let units = |text: &str| -> Vec<u16> { text.encode_utf16().collect() };
    let line = units(&alloc::format!("consola.exe {console}"));
    let path = units(r"C:\Windows\System32\consola.exe");
    let folder = units(r"C:\Windows\System32\");
    let environment = environment::block();
    let mut request = NewProcess {
        image_path: string(&path),
        command_line: string(&line),
        current_directory: string(&folder),
        environment: environment.as_ptr(),
        environment_length: environment.len() as u64,
        standard: [0; 3],
        inherit: 0,
        suspended: 0,
        flags: 0,
        process: 0,
        thread: 0,
        process_id: 0,
        thread_id: 0,
        console: 0,
        pseudo_console: 0,
        parent: 0,
        handles: ptr::null(),
        handle_count: 0,
        jobs: ptr::null(),
        job_count: 0,
        token,
        debug: 0,
        section: 0,
    };
    // SAFETY: the texts last as long as the call, and the handles belong to this process.
    unsafe {
        if NtCreateProcessFromRequest(&mut request) == Status::SUCCESS {
            crate::file::CloseHandle(request.process);
            crate::file::CloseHandle(request.thread);
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn CreateProcessA(
    program: *const u8,
    line: *const u8,
    process_security: u64,
    thread_security: u64,
    inherit: Bool,
    flags: u32,
    variables: *const u16,
    directory: *const u8,
    startup: *const StartupInfo,
    result: *mut ProcessInformation,
) -> Bool {
    let (program, line) = unsafe { (to_wide(program), to_wide(line)) };
    let directory = unsafe { to_wide(directory) };
    unsafe {
        CreateProcessW(
            pointer(&program),
            pointer(&line),
            process_security,
            thread_security,
            inherit,
            flags,
            variables,
            pointer(&directory),
            startup,
            result,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn DuplicateHandle(
    source_process: u64,
    source: u64,
    target_process: u64,
    target: *mut u64,
    access: u32,
    inherit: Bool,
    options: u32,
) -> Bool {
    let attributes = if inherit != FALSE {
        comun::nt::object::INHERIT
    } else {
        0
    };
    check(unsafe {
        NtDuplicateObject(
            source_process,
            source,
            target_process,
            target,
            access,
            attributes,
            options,
        )
    })
}

const HANDLE_FLAG_INHERIT: u32 = 1;

#[unsafe(no_mangle)]
pub extern "system" fn SetHandleInformation(handle: u64, mask: u32, flags: u32) -> Bool {
    let inherit = match mask & HANDLE_FLAG_INHERIT {
        0 => 2, // unchanged
        _ => flags & HANDLE_FLAG_INHERIT,
    };
    // SAFETY: if the handle is not valid, the kernel rejects it.
    check(unsafe { NtSetHandleInherit(handle, inherit, ptr::null_mut()) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn GetHandleInformation(handle: u64, flags: *mut u32) -> Bool {
    check(unsafe { NtSetHandleInherit(handle, 2, flags) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn SetThreadErrorMode(mode: u32, old: *mut u32) -> Bool {
    let before = SetErrorMode(mode);
    if !old.is_null() {
        unsafe { *old = before };
    }
    TRUE
}

/// What each thread needs, while it is not the usual.
static NEEDS: Lock<Vec<(u32, u32)>> = Lock::new(Vec::new());
const CONTINUOUS: u32 = 0x8000_0000;

/// Asks for the machine or the screen to stay on, which here they always do. Returns what the thread
/// had asked for before, or zero if it makes no sense.
#[unsafe(no_mangle)]
pub extern "system" fn SetThreadExecutionState(state: u32) -> u32 {
    const SYSTEM: u32 = 1;
    const DISPLAY: u32 = 2;
    const USER: u32 = 4;
    const AWAY: u32 = 0x40;
    let is_known = state & !(CONTINUOUS | SYSTEM | DISPLAY | USER | AWAY) == 0;
    // Being away is only for as long as it is said.
    if state == 0 || !is_known || state & AWAY != 0 && state & CONTINUOUS == 0 {
        return 0;
    }
    let thread = crate::thread::GetCurrentThreadId();
    let mut needs = NEEDS.lock();
    let at = needs.iter().position(|&(owner, _)| owner == thread);
    let before = at.map_or(CONTINUOUS, |at| needs[at].1);
    // Without that flag, it is only for a moment.
    if state & CONTINUOUS != 0 {
        if let Some(at) = at {
            needs.swap_remove(at);
        }
        if state != CONTINUOUS {
            needs.push((thread, state));
        }
    }
    before
}

/// What a thread had asked for ends with it.
pub fn forget_needs(thread: u32) {
    NEEDS.lock().retain(|&(owner, _)| owner != thread);
}

/// Everything that is being asked for.
pub fn needs() -> u32 {
    let all = NEEDS.lock();
    all.iter()
        .fold(0, |all, &(_, state)| all | state & !CONTINUOUS)
}

#[unsafe(no_mangle)]
pub extern "system" fn CompareObjectHandles(a: u64, b: u64) -> Bool {
    // SAFETY: the kernel checks the handles.
    check(unsafe { NtCompareObjects(a, b) })
}
