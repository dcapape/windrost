//! Creation of programs with the functions of this DLL, and what a program is given at the start.

use crate::heap::{RtlAllocateHeap, RtlFreeHeap};
use crate::path::{from_pointer, units};
use crate::syscalls::{
    NtAllocateVirtualMemory, NtClose, NtCreateProcessFromRequest, NtFreeVirtualMemory,
    NtQueryInformationProcess, NtReadVirtualMemory, NtTerminateProcess,
};
use comun::nt::{
    ClientId, NewProcess, ObjectAttributes, Peb, ProcessBasicInformation, ProcessParameters,
    Status, UnicodeString,
};
use core::mem::offset_of;
use core::ptr;

const THIS_PROCESS: u64 = u64::MAX;
/// The addresses of the texts are addresses, and not distances from the start.
const NORMALIZED: u32 = 1;
/// An environment without variables.
static NOTHING: [u16; 2] = [0; 2];

/// The rest of `RTL_USER_PROCESS_PARAMETERS`, which nobody else in windrost looks at.
#[repr(C)]
pub struct Parameters {
    known: ProcessParameters,
    /// Place, size and state of the first window.
    window: [u32; 10],
    title: UnicodeString,
    desktop: UnicodeString,
    shell: UnicodeString,
    runtime: UnicodeString,
    /// The current folders of the other drives.
    folders: [[u64; 3]; 32],
    environment_size: u64,
    environment_version: u64,
    package: u64,
    /// Zero if it does not start a group.
    group: u32,
    loader_threads: u32,
    redirection: UnicodeString,
    partition: UnicodeString,
    processors: [u64; 2],
}

const _: () = {
    assert!(offset_of!(Parameters, title) == 0xB0);
    assert!(offset_of!(Parameters, environment_size) == 0x3F0);
    assert!(size_of::<Parameters>() == 0x440);
};

impl Parameters {
    fn texts(&mut self) -> [&mut UnicodeString; 8] {
        let known = &mut self.known;
        [
            &mut known.current_directory,
            &mut known.dll_path,
            &mut known.image_path,
            &mut known.command_line,
            &mut self.title,
            &mut self.desktop,
            &mut self.shell,
            &mut self.runtime,
        ]
    }

    fn is_normalized(&self) -> bool {
        self.known.flags & NORMALIZED != 0
    }

    /// With its address, however it is stored.
    fn text(&self, text: &UnicodeString) -> UnicodeString {
        let mut text = *text;
        if !self.is_normalized() && !text.buffer.is_null() {
            text.buffer = ((&raw const *self).addr() + text.buffer.addr()) as *mut u16;
        }
        text
    }
}

/// In units, with the two nulls at the end.
unsafe fn length(environment: *const u16) -> usize {
    let mut end = 0;
    unsafe {
        while *environment.add(end) != 0 {
            end += from_pointer(environment.add(end)).len() + 1;
        }
    }
    end.max(1) + 1
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateProcessParametersEx(
    target: *mut *mut Parameters,
    image: *const UnicodeString,
    dll_path: *const UnicodeString,
    folder: *const UnicodeString,
    line: *const UnicodeString,
    environment: *const u16,
    title: *const UnicodeString,
    desktop: *const UnicodeString,
    shell: *const UnicodeString,
    runtime: *const UnicodeString,
    flags: u32,
) -> Status {
    /// The current folder can change later.
    const FOLDER_ROOM: usize = 260 * 2;
    if target.is_null() || image.is_null() || flags & !NORMALIZED != 0 {
        return Status::INVALID_PARAMETER;
    }
    let empty = crate::path::unicode(&[0]);
    unsafe {
        let own = &*(*crate::peb()).parameters;
        let or = |given: *const UnicodeString, other: UnicodeString| {
            given.as_ref().copied().unwrap_or(other)
        };
        let sources = [
            or(folder, own.current_directory),
            or(dll_path, own.dll_path),
            *image,
            or(line, *image),
            or(title, empty),
            or(desktop, empty),
            or(shell, empty),
            or(runtime, empty),
        ];
        let environment = match environment.is_null() {
            true => own.environment.cast_const(),
            false => environment,
        };
        let variables: &[u16] = match environment.is_null() {
            true => &NOTHING,
            false => {
                // The second null of an empty list may not be there.
                let known = length(environment);
                match *environment {
                    0 => &NOTHING,
                    _ => core::slice::from_raw_parts(environment, known),
                }
            }
        };
        let rooms: [usize; 8] = core::array::from_fn(|at| {
            let needed = sources[at].length as usize + 2;
            if at == 0 {
                needed.max(FOLDER_ROOM)
            } else {
                needed
            }
        });
        let strings: usize = rooms.iter().map(|room| room.next_multiple_of(8)).sum();
        let size = size_of::<Parameters>() + strings;
        let total = size + size_of_val(variables);
        let block = RtlAllocateHeap(comun::user::process_heap(), 0, total);
        if block.is_null() {
            return Status::NO_MEMORY;
        }
        block.write_bytes(0, total);
        let new = &mut *block.cast::<Parameters>();
        new.known.maximum_length = total as u32;
        new.known.length = size as u32;
        new.known.flags = NORMALIZED;
        let mut at = block.add(size_of::<Parameters>());
        for ((text, source), room) in new.texts().into_iter().zip(&sources).zip(rooms) {
            let source = units(source);
            at.cast::<u16>()
                .copy_from_nonoverlapping(source.as_ptr(), source.len());
            *text = UnicodeString {
                length: size_of_val(source) as u16,
                maximum_length: room.min(u16::MAX as usize) as u16,
                buffer: at.cast(),
            };
            at = at.add(room.next_multiple_of(8));
        }
        at.cast::<u16>()
            .copy_from_nonoverlapping(variables.as_ptr(), variables.len());
        new.known.environment = at.cast();
        new.environment_size = size_of_val(variables) as u64;
        if flags & NORMALIZED == 0 {
            RtlDeNormalizeProcessParams(new);
        }
        *target = new;
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateProcessParameters(
    target: *mut *mut Parameters,
    image: *const UnicodeString,
    dll_path: *const UnicodeString,
    folder: *const UnicodeString,
    line: *const UnicodeString,
    environment: *const u16,
    title: *const UnicodeString,
    desktop: *const UnicodeString,
    shell: *const UnicodeString,
    runtime: *const UnicodeString,
) -> Status {
    unsafe {
        RtlCreateProcessParametersEx(
            target,
            image,
            dll_path,
            folder,
            line,
            environment,
            title,
            desktop,
            shell,
            runtime,
            0,
        )
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDestroyProcessParameters(parameters: *mut Parameters) -> Status {
    unsafe { RtlFreeHeap(comun::user::process_heap(), 0, parameters.cast()) };
    Status::SUCCESS
}

/// From distances to addresses, or the other way around.
unsafe fn shift(parameters: *mut Parameters, normalized: bool) -> *mut Parameters {
    if let Some(own) = unsafe { parameters.as_mut() }
        && own.is_normalized() != normalized
    {
        let base = parameters.addr();
        for text in own.texts() {
            if !text.buffer.is_null() {
                let at = text.buffer.addr();
                text.buffer = match normalized {
                    true => at.wrapping_add(base),
                    false => at.wrapping_sub(base),
                } as *mut u16;
            }
        }
        own.known.flags ^= NORMALIZED;
    }
    parameters
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlNormalizeProcessParams(
    parameters: *mut Parameters,
) -> *mut Parameters {
    unsafe { shift(parameters, true) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlDeNormalizeProcessParams(
    parameters: *mut Parameters,
) -> *mut Parameters {
    unsafe { shift(parameters, false) }
}

/// The request to the kernel, still without what depends on who asks.
unsafe fn request(parameters: &Parameters) -> NewProcess {
    let known = &parameters.known;
    let environment = known.environment.cast_const();
    let environment = match environment.is_null() {
        true => NOTHING.as_ptr(),
        false => environment,
    };
    NewProcess {
        image_path: parameters.text(&known.image_path),
        command_line: parameters.text(&known.command_line),
        current_directory: parameters.text(&known.current_directory),
        environment,
        environment_length: unsafe { length(environment) } as u64,
        standard: [
            known.standard_input,
            known.standard_output,
            known.standard_error,
        ],
        inherit: 0,
        suspended: 0,
        flags: if parameters.group != 0 {
            NewProcess::NEW_GROUP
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
        token: 0,
        debug: 0,
        section: 0,
    }
}

/// `SECTION_IMAGE_INFORMATION`: what its headers say about a program.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ImageInformation {
    entry: u64,
    zero_bits: u32,
    stack_reserve: u64,
    stack_commit: u64,
    subsystem: u32,
    subsystem_version: [u16; 2],
    system_version: [u16; 2],
    characteristics: u16,
    dll_characteristics: u16,
    machine: u16,
    has_code: u8,
    flags: u8,
    loader_flags: u32,
    file_size: u32,
    checksum: u32,
}

const _: () = assert!(size_of::<ImageInformation>() == 64);

unsafe fn read<T: Copy>(process: u64, address: u64) -> Result<T, Status> {
    unsafe {
        let mut value: T = core::mem::zeroed();
        let size = size_of::<T>() as u64;
        NtReadVirtualMemory(
            process,
            address,
            (&raw mut value).cast(),
            size,
            ptr::null_mut(),
        )
        .ok()?;
        Ok(value)
    }
}

unsafe fn headers(process: u64) -> Result<ImageInformation, Status> {
    unsafe {
        let mut basic: ProcessBasicInformation = core::mem::zeroed();
        let size = size_of::<ProcessBasicInformation>() as u32;
        let target = (&raw mut basic).cast();
        NtQueryInformationProcess(process, 0, target, size, ptr::null_mut()).ok()?;
        let peb: Peb = read(process, basic.peb)?;
        let base = peb.image_base;
        let start = base + read::<u32>(process, base + 0x3C)? as u64;
        let optional = start + 24;
        Ok(ImageInformation {
            entry: base + read::<u32>(process, optional + 16)? as u64,
            stack_reserve: read(process, optional + 72)?,
            stack_commit: read(process, optional + 80)?,
            subsystem: read::<u16>(process, optional + 68)? as u32,
            // The low part goes first.
            subsystem_version: [read(process, optional + 50)?, read(process, optional + 48)?],
            system_version: [read(process, optional + 40)?, read(process, optional + 42)?],
            characteristics: read(process, start + 22)?,
            dll_characteristics: read(process, optional + 70)?,
            machine: read(process, start + 4)?,
            has_code: (read::<u32>(process, optional + 4)? != 0) as u8,
            checksum: read(process, optional + 64)?,
            ..Default::default()
        })
    }
}

/// Creates it. If it is asked for what its headers say and they cannot be read, there is no program.
unsafe fn create(
    request: &mut NewProcess,
    information: *mut ImageInformation,
) -> Result<(), Status> {
    // The kernel wants the folder with its final bar.
    let mut folder = units(&request.current_directory).to_vec();
    if folder.last() != Some(&(b'\\' as u16)) {
        folder.push(b'\\' as u16);
    }
    folder.push(0);
    request.current_directory = crate::path::unicode(&folder);
    if request.parent == THIS_PROCESS {
        request.parent = 0;
    }
    unsafe {
        NtCreateProcessFromRequest(request).ok()?;
        if information.is_null() {
            return Ok(());
        }
        match headers(request.process) {
            Ok(found) => {
                information.write_unaligned(found);
                Ok(())
            }
            Err(status) => {
                NtTerminateProcess(request.process, status.0);
                NtClose(request.process);
                NtClose(request.thread);
                Err(status)
            }
        }
    }
}

/// `RTL_USER_PROCESS_INFORMATION`.
#[repr(C)]
pub struct Created {
    length: u32,
    process: u64,
    thread: u64,
    who: ClientId,
    image: ImageInformation,
}

/// It starts suspended. The descriptors would only be kept: here nobody looks at them.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUserProcess(
    path: *const UnicodeString,
    _attributes: u32,
    parameters: *mut Parameters,
    _process_descriptor: u64,
    _thread_descriptor: u64,
    parent: u64,
    inherit: u8,
    debugger: u64,
    token: u64,
    target: *mut Created,
) -> Status {
    if path.is_null() || parameters.is_null() || target.is_null() {
        return Status::INVALID_PARAMETER;
    }
    unsafe {
        let mut request = request(&*parameters);
        request.image_path = *path;
        request.inherit = (inherit != 0) as u32;
        request.suspended = 1;
        (request.parent, request.token) = (parent, token);
        request.debug = debugger;
        let mut image = ImageInformation::default();
        if let Err(status) = create(&mut request, &mut image) {
            return status;
        }
        *target = Created {
            length: size_of::<Created>() as u32,
            process: request.process,
            thread: request.thread,
            who: ClientId {
                process: request.process_id,
                thread: request.thread_id,
            },
            image,
        };
    }
    Status::SUCCESS
}

/// `PS_ATTRIBUTE`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Attribute {
    what: u64,
    size: u64,
    value: u64,
    written: *mut u64,
}

/// `PS_ATTRIBUTE_LIST`. The attributes go after it.
#[repr(C)]
pub struct Attributes {
    size: u64,
}

/// `PS_CREATE_INFO`. When it fails it would say where; here only the error does.
#[repr(C)]
pub struct Progress {
    size: u64,
    state: u32,
    data: [u64; 9],
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateUserProcess(
    process: *mut u64,
    thread: *mut u64,
    _process_access: u32,
    _thread_access: u32,
    _process_attributes: u64,
    _thread_attributes: u64,
    process_flags: u32,
    thread_flags: u32,
    parameters: *mut Parameters,
    progress: *mut Progress,
    attributes: *const Attributes,
) -> Status {
    const LEAVES_JOBS: u32 = 1;
    const WITHOUT_DEBUGGER: u32 = 2;
    const INHERITS: u32 = 4;
    const SUSPENDED: u32 = 1;
    const CREATED: u32 = 6;
    const KNOWN: u32 = LEAVES_JOBS | WITHOUT_DEBUGGER | INHERITS;
    const PARENT: u64 = 0x6_0000;
    const TOKEN: u64 = 0x6_0002;
    const WHO: u64 = 0x1_0003;
    const IMAGE_NAME: u64 = 0x2_0005;
    const IMAGE_INFORMATION: u64 = 6;
    const HANDLES: u64 = 0x2_000B;
    const JOBS: u64 = 0x2_0013;
    if process.is_null() || thread.is_null() || parameters.is_null() {
        return Status::INVALID_PARAMETER;
    }
    if process_flags & !KNOWN != 0 || thread_flags & !SUSPENDED != 0 {
        return Status::NOT_SUPPORTED;
    }
    let mut request = unsafe { request(&*parameters) };
    request.inherit = (process_flags & INHERITS != 0) as u32;
    request.suspended = (thread_flags & SUSPENDED != 0) as u32;
    if process_flags & LEAVES_JOBS != 0 {
        request.flags |= NewProcess::LEAVES_JOBS;
    }
    let (mut who, mut image) = (None, ptr::null_mut());
    let given: &[Attribute] = match unsafe { attributes.as_ref() } {
        None => &[],
        Some(list) => unsafe {
            let bytes = (list.size as usize).saturating_sub(size_of::<Attributes>());
            core::slice::from_raw_parts(attributes.add(1).cast(), bytes / size_of::<Attribute>())
        },
    };
    for &one in given {
        match one.what {
            PARENT => request.parent = one.value,
            TOKEN => request.token = one.value,
            IMAGE_NAME => {
                request.image_path = UnicodeString {
                    length: one.size as u16,
                    maximum_length: one.size as u16,
                    buffer: one.value as *mut u16,
                }
            }
            HANDLES => {
                (request.handles, request.handle_count) = (one.value as *const u64, one.size / 8)
            }
            JOBS => (request.jobs, request.job_count) = (one.value as *const u64, one.size / 8),
            WHO if one.size as usize == size_of::<ClientId>() => who = Some(one),
            IMAGE_INFORMATION if one.size as usize == size_of::<ImageInformation>() => {
                image = one.value as *mut ImageInformation;
                if !one.written.is_null() {
                    unsafe { *one.written = one.size };
                }
            }
            WHO | IMAGE_INFORMATION => return Status::INFO_LENGTH_MISMATCH,
            // What cannot be fulfilled is not kept quiet.
            _ => return Status::NOT_SUPPORTED,
        }
    }
    unsafe {
        if let Err(status) = create(&mut request, image) {
            return status;
        }
        (*process, *thread) = (request.process, request.thread);
        if let Some(who) = who {
            (who.value as *mut ClientId).write_unaligned(ClientId {
                process: request.process_id,
                thread: request.thread_id,
            });
            if !who.written.is_null() {
                *who.written = who.size;
            }
        }
        if let Some(progress) = progress.as_mut()
            && progress.size as usize >= size_of::<Progress>()
        {
            (progress.state, progress.data) = (CREATED, [0; 9]);
        }
    }
    Status::SUCCESS
}

// --- Stacks ---

/// `INITIAL_TEB`.
#[repr(C)]
pub struct Stack {
    old: [u64; 2],
    base: u64,
    limit: u64,
    allocation: u64,
}

/// All of it is given at once, except the first page: whoever goes past the end fails there.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlCreateUserStack(
    commit: u64,
    reserve: u64,
    zero_bits: u64,
    commit_alignment: u64,
    reserve_alignment: u64,
    target: *mut Stack,
) -> Status {
    const PAGE: u64 = 0x1000;
    const LEAST: u64 = 0x10_0000;
    const COMMIT: u32 = 0x1000;
    const RESERVE: u32 = 0x2000;
    const READ_WRITE: u32 = 4;
    let is_wrong = |alignment: u64| alignment != 0 && !alignment.is_power_of_two();
    if target.is_null() || is_wrong(commit_alignment) || is_wrong(reserve_alignment) {
        return Status::INVALID_PARAMETER;
    }
    let reserve = match reserve {
        0 => match unsafe { headers(THIS_PROCESS) } {
            Ok(own) => own.stack_reserve,
            Err(status) => return status,
        },
        reserve => reserve,
    };
    let wanted = reserve.max(commit).max(LEAST);
    let Some(mut size) = wanted.checked_next_multiple_of(reserve_alignment.max(0x1_0000)) else {
        return Status::INVALID_PARAMETER;
    };
    unsafe {
        let mut allocation = 0;
        let status = NtAllocateVirtualMemory(
            THIS_PROCESS,
            &mut allocation,
            zero_bits,
            &mut size,
            RESERVE,
            READ_WRITE,
        );
        if !status.is_success() {
            return status;
        }
        let (mut limit, mut used) = (allocation + PAGE, size - PAGE);
        let status =
            NtAllocateVirtualMemory(THIS_PROCESS, &mut limit, 0, &mut used, COMMIT, READ_WRITE);
        if !status.is_success() {
            RtlFreeUserStack(allocation);
            return status;
        }
        *target = Stack {
            old: [0; 2],
            base: allocation + size,
            limit,
            allocation,
        };
    }
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn RtlFreeUserStack(allocation: u64) {
    const RELEASE: u32 = 0x8000;
    let (mut base, mut size) = (allocation, 0);
    unsafe { NtFreeVirtualMemory(THIS_PROCESS, &mut base, &mut size, RELEASE) };
}

// --- Goodbyes ---

#[unsafe(no_mangle)]
pub extern "system" fn LdrShutdownProcess() -> Status {
    crate::loader::shut_down();
    Status::SUCCESS
}

#[unsafe(no_mangle)]
pub extern "system" fn LdrShutdownThread() -> Status {
    crate::loader::notify(crate::loader::THREAD_DETACH);
    Status::SUCCESS
}

/// A process with a program and no threads: whoever asks for it puts them, and what they need. It
/// cannot be a copy of this one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateProcessEx(
    process: *mut u64,
    _access: u32,
    _attributes: *const ObjectAttributes,
    parent: u64,
    flags: u32,
    section: u64,
    debugger: u64,
    token: u64,
    _reserved: u32,
) -> Status {
    const LEAVES_JOBS: u32 = 1;
    const DO_NOT_DEBUG_CHILDREN: u32 = 2;
    const INHERIT_HANDLES: u32 = 4;
    if flags & !(LEAVES_JOBS | DO_NOT_DEBUG_CHILDREN | INHERIT_HANDLES) != 0 {
        return Status::INVALID_PARAMETER;
    }
    // SAFETY: it is a structure of integers and pointers, which can be zero.
    let mut request: NewProcess = unsafe { core::mem::zeroed() };
    // Without a program, it is a copy of its parent.
    request.flags = match section {
        0 => NewProcess::COPY,
        _ => NewProcess::WITHOUT_THREAD,
    };
    if flags & LEAVES_JOBS != 0 {
        request.flags |= NewProcess::LEAVES_JOBS;
    }
    if flags & DO_NOT_DEBUG_CHILDREN != 0 {
        request.flags |= NewProcess::DEBUG_ONLY_THIS;
    }
    request.section = section;
    request.inherit = (flags & INHERIT_HANDLES != 0) as u32;
    (request.debug, request.token) = (debugger, token);
    request.parent = if parent == THIS_PROCESS { 0 } else { parent };
    unsafe {
        let status = NtCreateProcessFromRequest(&mut request);
        if status.is_success() {
            *process = request.process;
        }
        status
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn NtCreateProcess(
    process: *mut u64,
    access: u32,
    attributes: *const ObjectAttributes,
    parent: u64,
    inherit: u8,
    section: u64,
    debugger: u64,
    token: u64,
) -> Status {
    let flags = if inherit != 0 { 4 } else { 0 };
    let create = NtCreateProcessEx;
    unsafe {
        create(
            process, access, attributes, parent, flags, section, debugger, token, 0,
        )
    }
}
