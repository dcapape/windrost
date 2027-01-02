//! System calls. They follow the NT convention: the number in RAX, the first four arguments in R10,
//! RDX, R8 and R9, and the rest on the stack.

use crate::arch::cpu::FpuState;
use crate::arch::interrupts::TrapFrame;
use crate::arch::processor;
use crate::bluetooth;
use crate::console::{self, Pseudo, Shared, pages::Page};
use crate::driver::{self, io::DeviceFile};
use crate::fs::extended::Which;
use crate::fs::{self, OpenFile, OpenOptions};
use crate::gpu;
use crate::job;
use crate::mailslot::{self, Mailslot};
use crate::memory::swap;
use crate::memory::user;
use crate::memory::user::bytes_of;
use crate::names;
use crate::net::{self, Afd, Socket};
use crate::object::{self, Object};
use crate::pe::Image;
use crate::pipe::{self, Access, Completion, Operation, PipeEnd};
use crate::port::{Link, Port, WaitPacket};
use crate::process::{self, Apc, Creation, Process, UserThread};
use crate::section::{self, Section};
use crate::sound::{self, Recording, Stream};
use crate::trace::system;
use crate::wait::{self, Event, Mutant, Semaphore, Timer};
use crate::{
    debug, desktop, direct, drm, exception, information, power, redirector, scheduler, security,
    time, wifi,
};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::access;
use comun::nt::{
    self, AfdPollInfo, AllInformation, Arrival, CURRENT_PROCESS, CURRENT_THREAD, ClientId,
    CompletionPacket, Context, DeviceInformation, Endpoint, ExceptionRecord, FileBasicInformation,
    FileDirectoryInformation, FileRenameInformation, FileStandardInformation, IoStatus, NewProcess,
    ObjectAttributes, PipePeek, PipeWait, SocketRequest, Status, ThreadBasicInformation,
    UnicodeString, VolumeAttributes, VolumeFullSizeInformation, VolumeInformation, file, integrity,
    memory, network, rights, syscall,
};
use core::net::SocketAddr;

/// Largest chunk copied at once between the process and the kernel.
const CHUNK: usize = 64 * 1024;

mod debugging;
mod efi;
mod events;
mod lpc;
mod mailslots;
mod notifications;
mod objects;
mod physical;
mod pipes;
mod profiles;
mod state;
mod token;
mod traces;
mod transactions;
mod window;

type Result<T = ()> = core::result::Result<T, Status>;

struct Call<'a> {
    thread: &'a Arc<UserThread>,
    process: &'a Arc<Process>,
    frame: &'a TrapFrame,
}

fn not_negative(value: i64) -> Result<u64> {
    u64::try_from(value).map_err(|_| Status::INVALID_PARAMETER)
}

pub fn dispatch(frame: &mut TrapFrame) {
    {
        let thread = scheduler::current_thread().expect("un hilo de usuario");
        let call = Call {
            thread: &thread,
            process: &thread.process,
            frame,
        };
        if frame.rax as u32 == syscall::CONTINUE {
            // Replaces all the registers, including the one for the result.
            let address = frame.r10;
            // If it does not bring the general ones, it is what it gets.
            frame.rax = 0;
            if let Err(error) = exception::resume(&thread.process, frame, address) {
                frame.rax = error.0 as u64;
            }
        } else if frame.rax as u32 == syscall::RAISE_EXCEPTION {
            // `ntdll` only uses it when nobody has handled the exception.
            let record = call.read(frame.r10).unwrap_or(ExceptionRecord {
                code: Status::ACCESS_VIOLATION.0,
                ..ExceptionRecord::default()
            });
            // It is the first time if the program itself raises it and has a debugger, which has to
            // see it before anyone else.
            let (context, is_first) = (frame.rdx, frame.r8 as u8 != 0);
            if is_first || debug::exception(&thread, &record, false) {
                let frame = core::hint::black_box(&mut *frame);
                match exception::resume(&thread.process, frame, context) {
                    Ok(()) if is_first => {
                        drop(thread);
                        return exception::raise_with(frame, &record, 0);
                    }
                    Ok(()) => {
                        drop(thread);
                        return before_leaving(frame);
                    }
                    Err(_) => {}
                }
            }
            let call = Call {
                thread: &thread,
                process: &thread.process,
                frame,
            };
            // A call to nowhere does not say who made it: that is still on the stack.
            if record.address == 0
                && let Ok(context) = call.read::<Context>(call.frame.rdx)
                && let Ok(caller) = call.read::<u64>(context.registers[Context::RSP])
            {
                crate::println!("  llamado desde {caller:#x}");
            }
            drop(thread);
            exception::crash(&record);
        } else {
            let status = match events::is_on() {
                true => call.run_traced(),
                false => call.run().unwrap_or_else(|error| error),
            };
            frame.rax = status.0 as u64;
        }
        drop(thread);
    }
    before_leaving(frame);
}

/// What is left to do before a thread returns to its program.
pub fn before_leaving(frame: &mut TrapFrame) {
    let doomed = {
        let thread = scheduler::current_thread().expect("un hilo de usuario");
        thread.park();
        if !thread.is_doomed()
            && let Some(apc) = thread.take_special_apc()
        {
            // Without room on its stack, there is no way to call it.
            _ = exception::call(&thread, frame, &apc);
        }
        thread.is_doomed()
    };
    // At this point there is nothing left to free on this thread's stack.
    if doomed {
        process::exit_thread();
    }
}

/// What the name of an object is looked at for.
enum Purpose {
    /// One that may already exist.
    Any,
    /// One of `names.rs`, which is put exactly there.
    New,
    Existing,
    /// A link itself, and not where it leads.
    Link,
}

/// The pages in which the data of a read or a write is, if it is not all together.
struct Pages(Option<Vec<u64>>);

impl Pages {
    /// Where the next piece goes, and how much it takes.
    fn at(&self, buffer: u64, done: u64, length: u64) -> (u64, usize) {
        use crate::memory::PAGE_SIZE;
        match &self.0 {
            Some(pages) => (pages[(done / PAGE_SIZE) as usize], PAGE_SIZE as usize),
            None => (buffer + done, CHUNK.min((length - done) as usize)),
        }
    }
}

impl Call<'_> {
    fn run(&self) -> Result<Status> {
        match self.frame.rax as u32 {
            syscall::TERMINATE_PROCESS => self.terminate_process(),
            syscall::DISPLAY_STRING => self.display_string(),
            syscall::WRITE_FILE => self.write_file(),
            syscall::READ_FILE => self.read_file(),
            syscall::CREATE_FILE => self.create_file(),
            syscall::QUERY_INFORMATION_FILE => self.query_file(),
            syscall::SET_INFORMATION_FILE => self.set_file(),
            syscall::QUERY_DIRECTORY_FILE => self.query_directory(),
            syscall::NOTIFY_CHANGE_DIRECTORY_FILE => self.watch_directory(),
            syscall::QUERY_VOLUME_INFORMATION_FILE => self.query_volume(),
            syscall::CREATE_SECTION => self.create_section(),
            syscall::MAP_VIEW_OF_SECTION => self.map_view(),
            syscall::UNMAP_VIEW_OF_SECTION => self.unmap_view(),
            syscall::FLUSH_VIRTUAL_MEMORY => self.flush_memory(),
            syscall::DELAY_EXECUTION => self.delay(),
            syscall::YIELD_EXECUTION => {
                scheduler::yield_now();
                Ok(Status::SUCCESS)
            }
            syscall::QUERY_SYSTEM_TIME => self.system_time(),
            syscall::SET_SYSTEM_TIME => self.set_system_time(),
            syscall::CREATE_PAGING_FILE => self.create_paging_file(),
            syscall::QUERY_PERFORMANCE_COUNTER => self.performance_counter(),
            syscall::CLOSE => self.close(),
            syscall::ALLOCATE_VIRTUAL_MEMORY => self.allocate_memory(),
            syscall::FREE_VIRTUAL_MEMORY => self.free_memory(),
            syscall::PROTECT_VIRTUAL_MEMORY => self.protect_memory(),
            syscall::QUERY_VIRTUAL_MEMORY => self.query_memory(),
            syscall::CREATE_THREAD => self.create_thread(),
            syscall::TERMINATE_THREAD => self.terminate_thread(),
            syscall::RESUME_THREAD => self.resume_thread(),
            syscall::RESUME_PROCESS => self.resume_process(),
            syscall::QUERY_INFORMATION_THREAD => self.query_thread(),
            syscall::QUERY_INFORMATION_PROCESS => self.query_process(),
            syscall::WAIT_FOR_SINGLE_OBJECT => self.wait_for_one(),
            syscall::WAIT_FOR_MULTIPLE_OBJECTS => self.wait_for_many(),
            syscall::CREATE_EVENT => self.create_event(),
            syscall::SET_EVENT => self.change_event(true),
            syscall::RESET_EVENT => self.change_event(false),
            syscall::CREATE_MUTANT => self.create_mutant(),
            syscall::RELEASE_MUTANT => self.release_mutant(),
            syscall::CREATE_SEMAPHORE => self.create_semaphore(),
            syscall::RELEASE_SEMAPHORE => self.release_semaphore(),
            syscall::OPEN_OBJECT => self.open_object(),
            syscall::DUPLICATE_OBJECT => self.duplicate(),
            syscall::SET_INFORMATION_OBJECT => self.set_object(),
            syscall::COMPARE_OBJECTS => self.compare_objects(),
            syscall::WAIT_ON_ADDRESS => self.wait_on_address(),
            syscall::WAKE_BY_ADDRESS => self.wake_by_address(),
            syscall::CREATE_USER_PROCESS => self.create_process(),
            syscall::NETWORK_INFORMATION => self.network_information(),
            syscall::SET_NETWORK => self.set_network(),
            syscall::NETWORK_COUNTERS => self.network_counters(),
            syscall::QUERY_FIREWALL => self.query_firewall(),
            syscall::SET_FIREWALL => self.set_firewall(),
            syscall::CREATE_SOUND => self.create_sound(),
            syscall::WRITE_SOUND => self.write_sound(),
            syscall::CONTROL_SOUND => self.control_sound(),
            syscall::QUERY_SOUND => self.query_sound(),
            syscall::LIST_SOUND => self.list_sound(),
            syscall::CREATE_RECORDING => self.create_recording(),
            syscall::READ_SOUND => self.read_sound(),
            syscall::CONTROL_BLUETOOTH => self.control_bluetooth(),
            syscall::QUERY_BLUETOOTH => self.query_bluetooth(),
            syscall::LIST_BLUETOOTH => self.list_bluetooth(),
            syscall::CONTROL_WIFI => self.control_wifi(),
            syscall::QUERY_WIFI => self.query_wifi(),
            syscall::LIST_WIFI => self.list_wifi(),
            syscall::WAIT_WIFI => self.wait_wifi(),
            syscall::OPEN_GPU => self.open_gpu(),
            syscall::SUBMIT_GPU => self.submit_gpu(),
            syscall::WAIT_GPU => self.wait_gpu(),
            syscall::CREATE_GPU_MEMORY => self.create_gpu_memory(),
            syscall::MAP_GPU_MEMORY => self.map_gpu_memory(),
            syscall::OPEN_DRM => self.open_drm(),
            syscall::CONTROL_DRM => self.control_drm(),
            syscall::MAP_DRM => self.map_drm(),
            syscall::SHOW_PICTURE => self.show_picture(),
            syscall::CREATE_SOCKET => self.create_socket(),
            syscall::BIND_SOCKET => self.bind_socket(),
            syscall::CONNECT_SOCKET => self.connect_socket(),
            syscall::SEND_SOCKET => self.send_socket(),
            syscall::RECEIVE_SOCKET => self.receive_socket(),
            syscall::FINISH_SOCKET => self.finish_socket(),
            syscall::QUERY_SOCKET => self.query_socket(),
            syscall::SET_SOCKET => self.set_socket(),
            syscall::LISTEN_SOCKET => self.listen_socket(),
            syscall::ACCEPT_SOCKET => self.accept_socket(),
            syscall::START_SOCKET => self.start_socket(),
            syscall::CANCEL_THREAD_IO => self.cancel_thread_io(),
            syscall::CONSOLE_CONTROL => self.console_control(),
            syscall::CREATE_PIPE => self.create_pipe(),
            syscall::FS_CONTROL_FILE => self.control_file(),
            syscall::CREATE_NAMED_PIPE => self.create_named_pipe(),
            syscall::LOCK_FILE => self.lock_file(),
            syscall::UNLOCK_FILE => self.unlock_file(),
            syscall::QUERY_STATE => self.query_state(),
            syscall::NEXT_PROCESS => self.next_process(),
            syscall::NEXT_THREAD => self.next_thread(),
            syscall::READ_FILE_SCATTER => self.read_file(),
            syscall::WRITE_FILE_GATHER => self.write_file(),
            syscall::LOCK_VIRTUAL_MEMORY => self.lock_memory(true),
            syscall::UNLOCK_VIRTUAL_MEMORY => self.lock_memory(false),
            syscall::GET_WRITE_WATCH => self.written_memory(),
            syscall::RESET_WRITE_WATCH => self.forget_written(),
            syscall::CANCEL_IO => self.cancel_io(),
            syscall::DEVICE_IO_CONTROL => self.control_device(),
            syscall::QUEUE_APC => self.queue_apc(false),
            syscall::QUEUE_SPECIAL_APC => self.queue_apc(true),
            syscall::TAKE_APC => self.take_apc(),
            syscall::CREATE_IO_COMPLETION => self.create_port(),
            syscall::QUERY_IO_COMPLETION => self.query_port(),
            syscall::SET_IO_COMPLETION => self.post_to_port(),
            syscall::REMOVE_IO_COMPLETION => self.take_from_port(),
            syscall::WINDOW_CONTROL => self.window_control(),
            syscall::CREATE_JOB_OBJECT => {
                let job = job::Handle(Arc::new(job::Job::new()));
                self.create_object(Object::Job(Arc::new(job)))
            }
            syscall::ASSIGN_PROCESS_TO_JOB_OBJECT => {
                const NEEDED: u32 = rights::process::SET_QUOTA | rights::process::TERMINATE;
                let job = self.job(0, rights::job::ASSIGN)?;
                job::assign(&job, &self.process_arg(1, NEEDED)?).map(|()| Status::SUCCESS)
            }
            syscall::SET_INFORMATION_JOB_OBJECT => self.set_job(),
            syscall::QUERY_INFORMATION_JOB_OBJECT => self.query_job(),
            syscall::TERMINATE_JOB_OBJECT => {
                self.job(0, rights::job::TERMINATE)?
                    .terminate(Status(self.arg(1)? as u32));
                Ok(Status::SUCCESS)
            }
            syscall::IS_PROCESS_IN_JOB => self.is_in_job(),
            syscall::SHUTDOWN_SYSTEM => {
                self.check_job(nt::job::NO_EXIT_WINDOWS)?;
                security::require(integrity::MEDIUM)?;
                power::shut_down(self.arg(0)? as u32)
            }
            syscall::QUERY_SYSTEM_INFORMATION => self.query_system(),
            syscall::OPEN_PROCESS => self.open_process(),
            syscall::READ_VIRTUAL_MEMORY => self.read_memory(),
            syscall::WRITE_VIRTUAL_MEMORY => self.write_memory(),
            syscall::FLUSH_BUFFERS_FILE => self.flush_file(),
            syscall::SET_INFORMATION_THREAD => self.set_thread(),
            syscall::SET_INFORMATION_PROCESS => self.set_process(),
            syscall::OPEN_THREAD => self.open_thread(),
            syscall::SUSPEND_THREAD => self.suspend_thread(),
            syscall::SUSPEND_PROCESS => self.suspend_process(),
            syscall::GET_CONTEXT_THREAD => self.thread_context(),
            syscall::CREATE_WAIT_PACKET => self.create_wait_packet(),
            syscall::ASSOCIATE_WAIT_PACKET => self.associate_wait_packet(),
            syscall::CANCEL_WAIT_PACKET => self.cancel_wait_packet(),
            syscall::CREATE_TIMER => self.create_timer(),
            syscall::SET_TIMER => self.set_timer(),
            syscall::CANCEL_TIMER => self.cancel_timer(),
            syscall::TOKEN_CONTROL => self.token_control(),
            syscall::SECURITY_CONTROL => self.security_control(),
            syscall::REDIRECTOR_CONTROL => self.redirector_control(),
            syscall::DRIVER_CONTROL => self.driver_control(),
            syscall::CREATE_EXTRA => self.create_extra(),
            syscall::OBJECT_CONTROL => self.object_control(),
            syscall::SET_CONTEXT_THREAD => self.set_thread_context(),
            syscall::ALERT_THREAD => self.alert_thread(),
            syscall::PORT_CONTROL => self.port_control(),
            syscall::PROFILE => self.profile(),
            syscall::NOTIFICATION => self.notification(),
            syscall::FIRMWARE_VARIABLE => self.firmware_variable(),
            syscall::TRACE => self.trace(),
            syscall::TRANSACTION_CONTROL => self.transaction_control(),
            syscall::QUERY_EA_FILE => self.query_extended(),
            syscall::SET_EA_FILE => self.set_extended(),
            syscall::SET_VOLUME_INFORMATION_FILE => self.set_volume(),
            syscall::PHYSICAL_PAGES => self.physical_pages(),
            _ => Err(Status::INVALID_SYSTEM_SERVICE),
        }
    }

    /// Argument number `index`, starting at zero.
    fn arg(&self, index: u64) -> Result<u64> {
        Ok(match index {
            0 => self.frame.r10,
            1 => self.frame.rdx,
            2 => self.frame.r8,
            3 => self.frame.r9,
            // Above the return address and the 32 bytes that the Windows convention reserves for
            // the first four.
            _ => self.read(self.frame.rsp + 8 + 8 * index)?,
        })
    }

    fn read<T: Copy>(&self, address: u64) -> Result<T> {
        // SAFETY: it is only used with integers and structures of integers and pointers.
        unsafe { self.process.space.lock().read_value(address) }
    }

    fn write<T: Copy>(&self, address: u64, value: T) -> Result {
        self.process.space.lock().write_value(address, &value)
    }

    fn read_string(&self, address: u64) -> Result<String> {
        let string: UnicodeString = self.read(address)?;
        let mut bytes = alloc::vec![0; string.length as usize];
        self.process
            .space
            .lock()
            .read(string.buffer as u64, &mut bytes)?;
        let units = bytes
            .as_chunks()
            .0
            .iter()
            .map(|&pair| u16::from_le_bytes(pair));
        Ok(char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect())
    }

    /// Memory operations only accept the current process.
    fn check_process(&self, index: u64) -> Result {
        match Arc::ptr_eq(&self.process_arg(index, 0)?, self.process) {
            true => Ok(()),
            false => Err(Status::NOT_SUPPORTED),
        }
    }

    /// The process of an argument, if its handle allows all of `needed`.
    fn process_arg(&self, index: u64, needed: u32) -> Result<Arc<Process>> {
        match self.arg(index)? {
            CURRENT_PROCESS => Ok(self.process.clone()),
            _ => match self.object_for(index, needed)? {
                Object::Process(process) => Ok(process),
                _ => Err(Status::OBJECT_TYPE_MISMATCH),
            },
        }
    }

    fn thread_arg(&self, index: u64, needed: u32) -> Result<Arc<UserThread>> {
        match self.arg(index)? {
            CURRENT_THREAD => Ok(self.thread.clone()),
            _ => match self.object_for(index, needed)? {
                Object::Thread(thread) => Ok(thread),
                _ => Err(Status::OBJECT_TYPE_MISMATCH),
            },
        }
    }

    fn object_for(&self, index: u64, needed: u32) -> Result<Object> {
        let handle = self.arg(index)?;
        self.process.handles.lock().get_for(handle, needed)
    }

    /// Something to wait on, whose handle has to allow it.
    fn waitable(&self, handle: u64) -> Result<wait::Waitable> {
        match handle {
            CURRENT_PROCESS => Ok(wait::Waitable::Process(self.process.clone())),
            CURRENT_THREAD => Ok(wait::Waitable::Thread(self.thread.clone())),
            _ => {
                let mut handles = self.process.handles.lock();
                handles.get_for(handle, rights::SYNCHRONIZE)?.waitable()
            }
        }
    }

    fn object(&self, index: u64) -> Result<Object> {
        self.process.handles.lock().get(self.arg(index)?)
    }

    fn terminate_process(&self) -> Result<Status> {
        let status = Status(self.arg(1)? as u32);
        if self.arg(0)? == 0 {
            // The other threads of the process; this one goes on, to finish in order.
            self.process.finish_others(self.thread, status);
        } else {
            self.process_arg(0, rights::process::TERMINATE)?
                .finish(status);
        }
        Ok(Status::SUCCESS)
    }

    fn display_string(&self) -> Result<Status> {
        let console = self.process.console().unwrap_or(Shared::MAIN);
        console.write(&self.read_string(self.arg(0)?)?);
        Ok(Status::SUCCESS)
    }

    fn close(&self) -> Result<Status> {
        let (object, is_last) = {
            let mut handles = self.process.handles.lock();
            let object = handles.remove(self.arg(0)?)?;
            let is_last = matches!(object, Object::File(_)) && !handles.has(&object);
            (object, is_last)
        };
        if let Object::File(file) = &object
            && is_last
        {
            file.drop_locks(self.process.id);
        }
        Ok(Status::SUCCESS)
    }

    fn file(&self, index: u64) -> Result<Arc<OpenFile>> {
        match self.object(index)? {
            Object::File(opened) => Ok(opened),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    /// A `SECURITY_DESCRIPTOR` of the process, in a single block even if it has pointers.
    fn descriptor(&self, at: u64) -> Result<Vec<u8>> {
        const START: usize = 20;
        let invalid = Status::INVALID_SECURITY_DESCRIPTOR;
        let [revision, _, low, high]: [u8; 4] = self.read(at)?;
        let control = u16::from_le_bytes([low, high]);
        if revision != 1 {
            return Err(invalid);
        }
        let places: [u64; 4] = match control & access::SELF_RELATIVE {
            0 => self.read(at + 8)?,
            _ => {
                let places: [u32; 4] = self.read(at + 4)?;
                places.map(|place| match place {
                    0 => 0,
                    place => at + place as u64,
                })
            }
        };
        let (mut positions, mut body) = ([0u32; 4], Vec::new());
        for (index, place) in places.into_iter().enumerate().filter(|(_, at)| *at != 0) {
            // The owner and the group are identifiers, and the rest, lists.
            let size = match index {
                0 | 1 => match self.read::<[u8; 2]>(place)? {
                    [1, count @ 0..=15] => 8 + count as usize * 4,
                    _ => return Err(Status::INVALID_SID),
                },
                _ => {
                    let [_, size]: [u16; 2] = self.read(place)?;
                    size as usize
                }
            };
            let mut part = alloc::vec![0; size];
            self.process.space.lock().read(place, &mut part)?;
            positions[index] = (START + body.len()) as u32;
            body.extend(part);
        }
        let mut data = alloc::vec![1, 0];
        data.extend((control | access::SELF_RELATIVE).to_le_bytes());
        data.extend(positions.iter().flat_map(|at| at.to_le_bytes()));
        data.extend(body);
        Ok(data)
    }

    // Specific to windrost: (operation, file, parts, *descriptor, size, *needed)
    fn security_control(&self) -> Result<Status> {
        if self.arg(0)? as u32 == nt::security::NEXT_NOTE {
            crate::security::require(integrity::SYSTEM)?;
            let (at, size) = (self.arg(1)?, self.arg(2)?);
            let whole = crate::audit::next(self.process, size as usize, || self.thread.is_doomed());
            let (whole, needed) = match whole {
                Ok(whole) => (Some(whole), 0),
                Err((status, 0)) => return Err(status),
                Err((_, needed)) => (None, needed),
            };
            let needed = whole.as_ref().map_or(needed, Vec::len);
            self.write_optional(self.arg(3)?, needed as u64)?;
            let whole = whole.ok_or(Status::BUFFER_TOO_SMALL)?;
            self.process.space.lock().write(at, &whole)?;
            return Ok(Status::SUCCESS);
        }
        if self.arg(0)? as u32 == nt::security::NOTE_KEY {
            let (at, size) = (self.arg(1)?, self.arg(2)? as u32 as usize);
            if size > comun::audit::LARGEST_KEY_NOTE {
                return Err(Status::INVALID_PARAMETER);
            }
            let mut what = alloc::vec![0; size];
            self.process.space.lock().read(at, &mut what)?;
            crate::audit::Note::of_key(self.process, what).send();
            return Ok(Status::SUCCESS);
        }
        let opened = self.file(1)?;
        let (parts, at) = (self.arg(2)? as u32, self.arg(3)?);
        let size = self.arg(4)? as u32 as usize;
        match self.arg(0)? as u32 {
            nt::security::QUERY => {
                let descriptor = opened.security(parts)?;
                self.write_optional(self.arg(5)?, descriptor.len() as u32)?;
                if at == 0 || size < descriptor.len() {
                    return Err(Status::BUFFER_TOO_SMALL);
                }
                self.process.space.lock().write(at, &descriptor)?;
            }
            nt::security::SET => opened.set_security(parts, &self.descriptor(at)?)?,
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    /// What `lanman.exe` does with the folders of other computers (`comun::redirector`).
    fn redirector_control(&self) -> Result<Status> {
        use comun::redirector::{MOST_DATA, Plain, control};
        crate::security::require(integrity::HIGH)?;
        let operation = self.arg(0)? as u32;
        if operation == control::NEXT {
            let (at, size) = (self.arg(1)?, self.arg(2)?);
            let needed = self.arg(3)?;
            redirector::next(
                self.process,
                || self.thread.is_doomed(),
                |request, data| {
                    let whole = [request.bytes(), data].concat();
                    self.write_optional(needed, whole.len() as u64)?;
                    if (size as usize) < whole.len() {
                        return Err(Status::BUFFER_TOO_SMALL);
                    }
                    self.process.space.lock().write(at, &whole)
                },
            )?;
            return Ok(Status::SUCCESS);
        }
        if !redirector::serves(self.process) {
            return Err(Status::ACCESS_DENIED);
        }
        // A folder can have many files.
        const MOST: usize = 32 * MOST_DATA;
        let letter = |value: u64| match u8::try_from(value).map(|c| c.to_ascii_uppercase()) {
            Ok(0) => Ok(None),
            Ok(letter @ b'A'..=b'Z') => Ok(Some(letter as char)),
            _ => Err(Status::INVALID_PARAMETER),
        };
        match operation {
            control::REPLY => {
                let size = self.arg(4)? as usize;
                if size > MOST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let mut data = alloc::vec![0; size];
                self.process.space.lock().read(self.arg(3)?, &mut data)?;
                redirector::reply(self.arg(1)?, Status(self.arg(2)? as u32), data)?;
            }
            control::ATTACH => {
                let name = self.read_string(self.arg(3)?)?;
                let (server, share) = name.split_once('\\').ok_or(Status::INVALID_PARAMETER)?;
                let root = redirector::root_of(self.arg(2)? as u32);
                fs::attach(letter(self.arg(1)?)?, root, server, share)?;
            }
            control::DETACH => {
                let root = redirector::root_of(self.arg(2)? as u32);
                fs::detach(letter(self.arg(1)?)?, root, self.arg(3)? != 0)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    /// The drivers of Windows, and what they want from the registry (`comun::driver`).
    fn driver_control(&self) -> Result<Status> {
        use comun::driver::control;
        use comun::redirector::{MOST_DATA, Plain};
        crate::security::require(integrity::HIGH)?;
        let operation = self.arg(0)? as u32;
        match operation {
            control::LOAD => driver::load(&self.read_string(self.arg(1)?)?)?,
            control::UNLOAD => driver::unload(&self.read_string(self.arg(1)?)?)?,
            control::STATE => {
                let state = driver::query(&self.read_string(self.arg(1)?)?);
                self.write(self.arg(2)?, state)?;
            }
            control::START_DEVICE => {
                let [service, id, key] = [1, 2, 3].map(|at| self.arg(at));
                let service = self.read_string(service?)?;
                let id = self.read_string(id?)?;
                let place = comun::driver::Place::from_bits(self.arg(4)?);
                driver::pnp::start(&service, &id, &self.read_string(key?)?, place)?;
            }
            control::STOP_DEVICE => {
                driver::pnp::stop(comun::driver::Place::from_bits(self.arg(1)?))?;
            }
            control::SWITCH_DEVICE => {
                let [kind, place, controller] = [1, 2, 3].map(|at| self.arg(at));
                let device = [kind? as u32, place? as u32, controller? as u32];
                crate::switching::switch(device, self.arg(4)? as u32 != 0)?;
            }
            control::NEXT => {
                crate::security::require(integrity::SYSTEM)?;
                let (at, size) = (self.arg(1)?, self.arg(2)?);
                let needed = self.arg(3)?;
                driver::HELPER.next(
                    self.process,
                    || self.thread.is_doomed(),
                    |request, data| {
                        let whole = [request.bytes(), data].concat();
                        self.write_optional(needed, whole.len() as u64)?;
                        if (size as usize) < whole.len() {
                            return Err(Status::BUFFER_TOO_SMALL);
                        }
                        self.process.space.lock().write(at, &whole)
                    },
                )?;
            }
            control::REPLY if driver::HELPER.serves(self.process) => {
                // A key can have many values.
                const MOST: usize = 32 * MOST_DATA;
                let size = self.arg(4)? as usize;
                if size > MOST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let mut data = alloc::vec![0; size];
                self.process.space.lock().read(self.arg(3)?, &mut data)?;
                driver::HELPER.reply(self.arg(1)?, Status(self.arg(2)? as u32), data)?;
            }
            control::REPLY => return Err(Status::ACCESS_DENIED),
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    // NtCreateFile(*file, access, *attributes, *status, *allocation, file attributes, share,
    // disposition, options, *extended, size)
    fn create_file(&self) -> Result<Status> {
        self.check_transaction()?;
        let (handle_at, io_status) = (self.arg(0)?, self.arg(3)?);
        let attributes: ObjectAttributes = self.read(self.arg(2)?)?;
        let mut path = self.read_string(attributes.object_name as u64)?;
        if attributes.root_directory != 0 {
            // The path is relative to an open folder.
            let folder = self.process.handles.lock().get(attributes.root_directory)?;
            let folder = match folder {
                Object::File(folder) => folder,
                Object::Pipe(pipe) if path.is_empty() => {
                    // Without a name, it opens the other end of that pipe.
                    let other = pipe.connect(self.pipe_access(self.arg(8)?)?, self.process.id)?;
                    let object = Object::Pipe(Arc::new(other));
                    self.insert(handle_at, object, attributes.attributes)?;
                    return self.finish_io(io_status, file::OPENED);
                }
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            };
            path = inside(&folder, &path)?;
        }
        let how = driver::io::Opening {
            access: self.arg(1)? as u32,
            attributes: self.arg(5)? as u32,
            share: self.arg(6)? as u32,
            disposition: self.arg(7)? as u32,
            options: self.arg(8)? as u32,
        };
        if let Some(opened) = driver::io::open(&path, &how) {
            let (device, information) = opened?;
            self.insert(handle_at, Object::Device(device), attributes.attributes)?;
            return self.finish_io(io_status, information);
        }
        let device = path.strip_prefix(r"\??\").unwrap_or("");
        let is = |name: &str| name.eq_ignore_ascii_case(device);
        let console = || self.process.console().unwrap_or(Shared::MAIN);
        let (object, information) = if let Some(name) = pipes::name(&path) {
            (self.open_pipe(name)?, file::OPENED)
        } else if let Some(name) = mailslot::name(&path) {
            let sender = mailslot::Sender::open(name)?;
            (Object::Extra(Arc::new(sender)), file::OPENED)
        } else if Afd::is_path(&path) {
            (Object::Afd(Arc::new(Afd::open())), file::OPENED)
        } else if path.starts_with(r"\Device\") {
            return Err(Status::OBJECT_NAME_NOT_FOUND);
        } else if is("CONIN$") {
            (Object::ConsoleInput(console()), file::OPENED)
        } else if is("CONOUT$") {
            (Object::ConsoleOutput(console()), file::OPENED)
        } else if is("NUL") {
            (Object::Null, file::OPENED)
        } else if let Some(letter) = fs::device::letter(&path) {
            let drive = fs::device::Device::open(letter, how.access, how.disposition)?;
            (Object::Extra(Arc::new(drive)), file::OPENED)
        } else {
            let options = OpenOptions {
                access: self.arg(1)? as u32,
                attributes: self.arg(5)? as u32,
                share: self.arg(6)? as u32,
                disposition: self.arg(7)? as u32,
                options: self.arg(8)? as u32 & !OpenOptions::FOR_RUNNING,
            };
            let descriptor = match attributes.security_descriptor {
                0 => None,
                at => Some(self.descriptor(at)?),
            };
            let extended = match (self.arg(9)?, self.arg(10)? as u32 as usize) {
                (0, _) | (_, 0) => Vec::new(),
                (at, length) => fs::extended::decode(&self.read_many(at, length.min(0x1_0000))?)?,
            };
            let result = fs::open(&path, &options).map_err(|status| {
                // `\\.\Name`, of a device that is not there.
                let is_device = !device.is_empty() && !device.contains([':', '\\']);
                match status {
                    Status::OBJECT_PATH_NOT_FOUND if is_device => Status::OBJECT_NAME_NOT_FOUND,
                    _ => status,
                }
            });
            let (opened, information) = result?;
            if let Some(descriptor) = descriptor.filter(|_| information == file::CREATED) {
                opened.set_first_security(&descriptor)?;
            }
            // What is replaced loses those that it had.
            let is_new = [file::CREATED, file::OVERWRITTEN, file::SUPERSEDED];
            if is_new.contains(&information)
                && !(extended.is_empty() && information == file::CREATED)
            {
                opened.replace_extended(extended)?;
            }
            (Object::File(Arc::new(opened)), information)
        };
        self.insert(handle_at, object, attributes.attributes)?;
        self.finish_io(io_status, information)
    }

    /// Gives the object a handle and writes it in the process.
    fn insert(&self, handle_at: u64, object: Object, attributes: u32) -> Result {
        self.insert_with(handle_at, object, rights::EVERYTHING, attributes)
    }

    fn insert_with(&self, handle_at: u64, object: Object, access: u32, attributes: u32) -> Result {
        let inherit = attributes & nt::object::INHERIT != 0;
        let handle = self
            .process
            .handles
            .lock()
            .insert_with(object, access, inherit)?;
        self.write(handle_at, handle).inspect_err(|_| {
            // Nobody would ever get to know the handle.
            let _ = self.process.handles.lock().remove(handle);
        })
    }

    /// Position requested when reading or writing: `None` is the file's current one.
    fn offset(&self) -> Result<Option<i64>> {
        match self.arg(7)? {
            0 => Ok(None),
            address => {
                let offset: i64 = self.read(address)?;
                Ok((offset != file::AT_CURRENT_POSITION).then_some(offset))
            }
        }
    }

    // NtWriteFile(file, event, routine, context, status, data, size, position, key)
    fn write_file(&self) -> Result<Status> {
        let object = self.object(0)?;
        let (io_status, buffer, length) = (self.arg(4)?, self.arg(5)?, self.arg(6)? as u32);
        if let Object::Pipe(pipe) = &object {
            return self.write_pipe(pipe);
        }
        if let Object::Device(device) = &object {
            return self.transfer(device.file(), true);
        }
        if let Object::Socket(socket) = &object {
            return self.use_socket(socket, network::SEND);
        }
        if let Object::Extra(_) = &object {
            return self.write_mailslot(object);
        }
        let requested = self.offset()?;
        let key = self.lock_key()?;
        let pages = self.pages(&object)?;
        let mut done = 0;
        while done < length as u64 {
            let (at, size) = pages.at(buffer, done, length as u64);
            let mut chunk: Vec<u8> = alloc::vec![0; size];
            self.process.space.lock().read(at, &mut chunk)?;
            match &object {
                Object::ConsoleOutput(console) => console.write_bytes(&chunk),
                Object::Null => {}
                Object::File(opened) => {
                    let mut position = opened.position.lock();
                    let at = match requested {
                        Some(file::AT_END) => None,
                        Some(offset) if offset >= 0 && done == 0 => Some(offset as u64),
                        Some(offset) if offset < 0 => return Err(Status::INVALID_PARAMETER),
                        _ => Some(*position),
                    };
                    if fs::locks::any() {
                        let place = match at {
                            Some(at) => at,
                            None => opened.entry()?.size,
                        };
                        let size = chunk.len() as u64;
                        opened.check_locks(self.process, key, place, size, true)?;
                    }
                    let at = opened.write(at, &chunk)?;
                    section::written(opened, at, &chunk);
                    *position = at + chunk.len() as u64;
                }
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            }
            done += chunk.len() as u64;
        }
        self.process.io.add_write(done);
        let link = match &object {
            Object::File(opened) => Some(&opened.link),
            _ => None,
        };
        self.complete_io(link, io_status, done)
    }

    // NtReadFile: the same arguments as NtWriteFile.
    fn read_file(&self) -> Result<Status> {
        let object = self.object(0)?;
        let (io_status, buffer, length) = (self.arg(4)?, self.arg(5)?, self.arg(6)? as u32);
        let pages = self.pages(&object)?;
        let opened = match object {
            Object::File(opened) => opened,
            Object::Null => return Err(Status::END_OF_FILE),
            Object::Socket(socket) => return self.use_socket(&socket, network::RECEIVE),
            Object::Device(device) => return self.transfer(device.file(), false),
            Object::Extra(_) => return self.read_mailslot(object),
            Object::Pipe(pipe) => {
                let operation = Operation::Read(length as usize);
                return self.operate_pipe(&pipe, operation, buffer);
            }
            Object::ConsoleInput(console) => {
                let data = console.read_bytes(self.thread, length as usize)?;
                if data.is_empty() && length > 0 {
                    return Err(Status::END_OF_FILE);
                }
                self.process.space.lock().write(buffer, &data)?;
                self.process.io.add_read(data.len() as u64);
                return self.complete_io(None, io_status, data.len() as u64);
            }
            _ => return Err(Status::OBJECT_TYPE_MISMATCH),
        };
        let mut position = opened.position.lock();
        let start = match self.offset()? {
            None => *position,
            Some(offset) => u64::try_from(offset).map_err(|_| Status::INVALID_PARAMETER)?,
        };
        let key = self.lock_key()?;
        let mut done = 0;
        while done < length as u64 {
            let (at, size) = pages.at(buffer, done, length as u64);
            let mut chunk = alloc::vec![0; size];
            opened.check_locks(self.process, key, start + done, chunk.len() as u64, false)?;
            let count = opened.read(start + done, &mut chunk)?;
            section::refresh(&opened, start + done, &mut chunk[..count]);
            self.process.space.lock().write(at, &chunk[..count])?;
            done += count as u64;
            if count < chunk.len() {
                break;
            }
        }
        if done == 0 && length > 0 {
            return Err(Status::END_OF_FILE);
        }
        *position = start + done;
        self.process.io.add_read(done);
        self.complete_io(Some(&opened.link), io_status, done)
    }

    /// Where the data is. In `NtReadFileScatter` and `NtWriteFileGather`, in separate pages.
    fn pages(&self, object: &Object) -> Result<Pages> {
        use crate::memory::PAGE_SIZE;
        let number = self.frame.rax as u32;
        if !matches!(
            number,
            syscall::READ_FILE_SCATTER | syscall::WRITE_FILE_GATHER
        ) {
            return Ok(Pages(None));
        }
        let (list, length) = (self.arg(5)?, self.arg(6)? as u32 as u64);
        if !matches!(object, Object::File(_)) || !length.is_multiple_of(PAGE_SIZE) {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut data = alloc::vec![0; (length / PAGE_SIZE * 8) as usize];
        self.process.space.lock().read(list, &mut data)?;
        let (pages, _) = data.as_chunks();
        let pages: Vec<u64> = pages.iter().map(|&page| u64::from_le_bytes(page)).collect();
        match pages.iter().all(|page| page.is_multiple_of(PAGE_SIZE)) {
            true => Ok(Pages(Some(pages))),
            false => Err(Status::INVALID_PARAMETER),
        }
    }

    /// Reads or writes in the device of a driver.
    fn transfer(&self, file: &Arc<DeviceFile>, is_write: bool) -> Result<Status> {
        let place = (self.arg(5)?, self.arg(6)? as u32);
        let offset = match self.offset()? {
            None | Some(file::AT_END) => file.position(),
            Some(offset) => u64::try_from(offset).map_err(|_| Status::INVALID_PARAMETER)?,
        };
        let request = file.transfer(self.process, is_write, place, offset)?;
        file.start(request, self.completion(Some(&file.link))?)
    }

    /// How the caller of `NtReadFile` or `NtWriteFile` wants to learn that the operation has
    /// finished.
    fn completion(&self, link: Option<&Link>) -> Result<Completion> {
        let event = match self.arg(1)? {
            0 => None,
            _ => Some(self.object(1)?),
        };
        // With the lowest bit of the event, the program asks for the port not to be notified.
        let link = link.filter(|_| self.arg(1).is_ok_and(|event| event & 1 == 0));
        let rest = [self.arg(2)?, self.arg(3)?, self.arg(4)?];
        Completion::new(self.thread, event, link, rest)
    }

    /// Finishes a read or a write that has already been done in full.
    fn complete_io(&self, link: Option<&Link>, io_status: u64, information: u64) -> Result<Status> {
        if self.arg(1)? == 0 && self.arg(2)? == 0 && link.is_none() {
            return self.finish_io(io_status, information);
        }
        self.completion(link)?.finish_now(information)?;
        Ok(Status::SUCCESS)
    }

    /// The number with which `NtReadFile` and `NtWriteFile` say whose locks they respect.
    fn lock_key(&self) -> Result<u32> {
        match self.arg(8)? {
            0 => Ok(0),
            at => self.read(at),
        }
    }

    /// The two numbers that say which part of a file is locked, starting with that argument.
    fn lock_range(&self, first: u64) -> Result<(u64, u64)> {
        let (start, length) = (self.arg(first)?, self.arg(first + 1)?);
        Ok((self.read(start)?, self.read(length)?))
    }

    // NtLockFile(file, event, routine, context, *status, *start, *length, key, fail if it is
    // taken, for writing)
    fn lock_file(&self) -> Result<Status> {
        let file = self.file(0)?;
        let is_exclusive = self.arg(9)? as u8 != 0;
        let (key, range) = (self.arg(7)? as u32, self.lock_range(5)?);
        let lock = file.new_lock(self.process, key, range, is_exclusive)?;
        if self.arg(8)? as u8 != 0 {
            if !lock.take() {
                return Err(Status::LOCK_NOT_GRANTED);
            }
        } else if file.is_asynchronous() {
            let completion = self.completion(Some(&file.link))?;
            return match lock.take_later(completion)? {
                Some(completion) => completion.finish_early(Status::SUCCESS, 0),
                None => Ok(Status::PENDING),
            };
        } else {
            lock.wait(|| self.thread.is_doomed())?;
        }
        self.complete_io(Some(&file.link), self.arg(4)?, 0)
    }

    // NtUnlockFile(file, *status, *start, *length, key)
    fn unlock_file(&self) -> Result<Status> {
        let file = self.file(0)?;
        file.unlock(self.process, self.arg(4)? as u32, self.lock_range(2)?)?;
        self.finish_io(self.arg(1)?, 0)
    }

    // NtFlushBuffersFile(archivo, *estado)
    fn flush_file(&self) -> Result<Status> {
        if let Object::Pipe(pipe) = self.object(0)? {
            pipe.run(self.thread, Operation::Flush)?;
            return self.finish_io(self.arg(1)?, 0);
        }
        match self.object(0)? {
            Object::Device(device) => device.file().flush()?,
            _ => self.file(0)?.flush()?,
        }
        self.finish_io(self.arg(1)?, 0)
    }

    // NtQueryInformationFile(file, status, data, size, class)
    fn query_file(&self) -> Result<Status> {
        if let Object::Pipe(pipe) = self.object(0)? {
            return self.query_pipe(&pipe);
        }
        if let object @ Object::Extra(_) = self.object(0)? {
            return self.query_mailslot(object);
        }
        if let Object::Device(device) = self.object(0)? {
            let class = self.arg(4)? as u32;
            if class == file::POSITION_INFORMATION {
                return self.answer(device.file().position());
            }
            const MOST: u32 = 64 * 1024;
            let data = device
                .file()
                .query(class, (self.arg(3)? as u32).min(MOST))?;
            return self.answer_bytes(&data);
        }
        let opened = self.file(0)?;
        let entry = opened.entry()?;
        let basic = FileBasicInformation {
            creation_time: entry.created,
            last_access_time: entry.modified,
            last_write_time: entry.modified,
            change_time: entry.modified,
            attributes: attributes(&entry),
            reserved: 0,
        };
        let standard = || -> Result<_> {
            Ok(FileStandardInformation {
                allocation_size: entry.length().next_multiple_of(512) as i64,
                end_of_file: entry.length() as i64,
                links: opened.names()?,
                delete_pending: opened.is_delete_pending()? as u8,
                directory: entry.is_folder() as u8,
                reserved: 0,
            })
        };
        // The operations need no alignment and nothing remembers how it was opened.
        const NONE: u32 = 0;
        match self.arg(4)? as u32 {
            file::BASIC_INFORMATION => self.answer(basic),
            file::STANDARD_INFORMATION => self.answer(standard()?),
            file::EXTENDED_ATTRIBUTES_INFORMATION => self.answer(opened.extended_size()),
            file::ACCESS_INFORMATION => self.answer(opened.access()),
            file::ALIGNMENT_INFORMATION => self.answer(NONE),
            file::ALL_INFORMATION => {
                let all = AllInformation {
                    basic,
                    standard: standard()?,
                    number: entry.location.number(),
                    extended_attributes: opened.extended_size(),
                    access: opened.access(),
                    position: *opened.position.lock(),
                    mode: NONE,
                    alignment: NONE,
                };
                self.answer_name(bytes_of(&all), &utf16(&opened.path()?))
            }
            file::POSITION_INFORMATION => {
                let position = *opened.position.lock();
                self.answer(position)
            }
            file::IDENTITY_INFORMATION | file::INTERNAL_INFORMATION => {
                self.answer(entry.location.number())
            }
            // The path of what is open already has the names of the folders.
            file::NAME_INFORMATION | file::NORMALIZED_NAME_INFORMATION => {
                self.answer_name(&[], &utf16(&opened.path()?))
            }
            file::VOLUME_NAME_INFORMATION => {
                self.answer_name(&[], &utf16(&opened.volume()?.device))
            }
            _ => Err(Status::INVALID_INFO_CLASS),
        }
    }

    /// Writes the result of a query with the arguments of `NtQueryInformationFile`.
    fn answer<T: Copy>(&self, value: T) -> Result<Status> {
        if (self.arg(3)? as u32 as usize) < size_of::<T>() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.write(self.arg(2)?, value)?;
        self.finish_io(self.arg(1)?, size_of::<T>() as u64)
    }

    fn answer_bytes(&self, data: &[u8]) -> Result<Status> {
        if (self.arg(3)? as u32 as usize) < data.len() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.process.space.lock().write(self.arg(2)?, data)?;
        self.finish_io(self.arg(1)?, data.len() as u64)
    }

    /// Something followed by a text, with its length in bytes.
    fn answer_name(&self, header: &[u8], text: &[u8]) -> Result<Status> {
        let length = (text.len() as u32).to_le_bytes();
        self.answer_text(&[header, &length].concat(), text)
    }

    /// Something followed by a text. If the text does not fit whole, it gives as much as fits and warns.
    fn answer_text(&self, header: &[u8], text: &[u8]) -> Result<Status> {
        let space = self.arg(3)? as u32 as usize;
        if space < header.len() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        let mut data = [header, text].concat();
        let status = match data.len() > space {
            true => Status::BUFFER_OVERFLOW,
            false => Status::SUCCESS,
        };
        data.truncate(space);
        self.process.space.lock().write(self.arg(2)?, &data)?;
        let result = IoStatus {
            status: status.0 as u64,
            information: data.len() as u64,
        };
        self.write(self.arg(1)?, result)?;
        Ok(status)
    }

    /// Reads the data of `NtSetInformationFile`.
    fn question<T: Copy>(&self) -> Result<T> {
        if (self.arg(3)? as u32 as usize) < size_of::<T>() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.read(self.arg(2)?)
    }

    /// What `NtSetInformationFile` changes about the port of a file or of a pipe. Returns whether
    /// it was that.
    fn set_link(&self) -> Result<bool> {
        let class = self.arg(4)? as u32;
        if class != file::COMPLETION_INFORMATION
            && class != file::COMPLETION_NOTIFICATION_INFORMATION
        {
            return Ok(false);
        }
        let object = self.object(0)?;
        let slot;
        let link = match &object {
            Object::File(opened) => &opened.link,
            Object::Device(device) => &device.file().link,
            Object::Pipe(pipe) => &pipe.link,
            Object::Afd(afd) => &afd.link,
            Object::Socket(socket) => &socket.link,
            Object::Extra(_) => {
                slot = names::cast::<Mailslot>(object.clone())?;
                &slot.link
            }
            _ => return Err(Status::INVALID_PARAMETER),
        };
        if class == file::COMPLETION_INFORMATION {
            let [port, key]: [u64; 2] = self.question()?;
            let Object::Port(port) = self.process.handles.lock().get(port)? else {
                return Err(Status::OBJECT_TYPE_MISMATCH);
            };
            link.bind(port, key)?;
        } else if self.question::<u32>()? & file::SKIP_PORT_ON_SUCCESS != 0 {
            link.skip();
        }
        Ok(true)
    }

    // NtSetInformationFile(file, status, data, size, class)
    fn set_file(&self) -> Result<Status> {
        if self.set_link()? {
            return self.finish_io(self.arg(1)?, 0);
        }
        if let Object::Pipe(pipe) = self.object(0)? {
            return self.set_pipe(&pipe);
        }
        if let object @ Object::Extra(_) = self.object(0)? {
            return self.set_mailslot(object);
        }
        if let Object::Device(device) = self.object(0)? {
            let class = self.arg(4)? as u32;
            if class == file::POSITION_INFORMATION {
                device.file().set_position(not_negative(self.question()?)?);
            } else {
                const MOST: u32 = 64 * 1024;
                let size = self.arg(3)? as u32;
                if size > MOST {
                    return Err(Status::INVALID_PARAMETER);
                }
                let mut data = alloc::vec![0; size as usize];
                self.process.space.lock().read(self.arg(2)?, &mut data)?;
                device.file().set(class, data)?;
            }
            return self.finish_io(self.arg(1)?, 0);
        }
        let opened = self.file(0)?;
        match self.arg(4)? as u32 {
            file::BASIC_INFORMATION => {
                let new: FileBasicInformation = self.question()?;
                opened.set_basic(new.attributes, new.creation_time, new.last_write_time)?;
            }
            file::DISPOSITION_INFORMATION => {
                opened.set_delete(self.question::<u8>()? != 0)?;
            }
            file::POSITION_INFORMATION => {
                *opened.position.lock() = not_negative(self.question()?)?;
            }
            file::END_OF_FILE_INFORMATION => {
                let size = not_negative(self.question()?)?;
                if section::is_mapped(&opened) && size < opened.entry()?.size {
                    return Err(Status::USER_MAPPED_FILE);
                }
                opened.set_size(size)?;
            }
            class @ (file::RENAME_INFORMATION | file::LINK_INFORMATION) => {
                let new: FileRenameInformation = self.question()?;
                let (start, length) = (FileRenameInformation::NAME as u64, new.name_length);
                if !(2..=2048).contains(&length)
                    || start + length as u64 > self.arg(3)? as u32 as u64
                {
                    return Err(Status::INVALID_PARAMETER);
                }
                let mut name = alloc::vec![0; length as usize];
                let address = self.arg(2)?.wrapping_add(start);
                self.process.space.lock().read(address, &mut name)?;
                let units = name.as_chunks::<2>().0.iter();
                let units: Vec<u16> = units.map(|&pair| u16::from_le_bytes(pair)).collect();
                let target = String::from_utf16(&units).map_err(|_| Status::OBJECT_NAME_INVALID)?;
                let target = match new.root {
                    0 => target,
                    root => match self.process.handles.lock().get(root)? {
                        Object::File(folder) => inside(&folder, &target)?,
                        _ => return Err(Status::OBJECT_TYPE_MISMATCH),
                    },
                };
                let replace = new.replace & 1 != 0;
                match class {
                    file::LINK_INFORMATION => opened.add_name(&target, replace)?,
                    _ => opened.rename(&target, replace)?,
                }
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        }
        self.finish_io(self.arg(1)?, 0)
    }

    // NtQueryDirectoryFile(file, event, routine, context, status, data, size, class, only one,
    // *pattern, restart)
    fn query_directory(&self) -> Result<Status> {
        const MAX_NAME_BYTES: usize = 255 * 2;
        let opened = self.file(0)?;
        let (io_status, buffer, length) = (self.arg(4)?, self.arg(5)?, self.arg(6)? as u32);
        // How much goes before the name, and where the number of the file is.
        let (header_size, number_at) = match self.arg(7)? as u32 {
            file::DIRECTORY_INFORMATION => (size_of::<FileDirectoryInformation>(), None),
            file::FULL_DIRECTORY_INFORMATION => (68, None),
            file::BOTH_DIRECTORY_INFORMATION => (94, None),
            file::NAMES_INFORMATION => (12, None),
            file::ID_BOTH_DIRECTORY_INFORMATION => (104, Some(96)),
            file::ID_FULL_DIRECTORY_INFORMATION => (80, Some(72)),
            _ => return Err(Status::INVALID_INFO_CLASS),
        };
        // With room for any name, none has to be returned halfway.
        if (length as usize) < header_size + MAX_NAME_BYTES {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        let pattern = match self.arg(9)? {
            0 => None,
            address => Some(self.read_string(address)?),
        };
        let restart = self.arg(10)? as u8 != 0;
        // Always one at a time: that is valid even if several are requested.
        let entry = opened.next_entry(pattern.as_deref(), restart)?;
        let name: Vec<u8> = entry
            .name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let header = FileDirectoryInformation {
            next_entry_offset: 0,
            file_index: 0,
            creation_time: entry.created,
            last_access_time: entry.modified,
            last_write_time: entry.modified,
            change_time: entry.modified,
            end_of_file: entry.length() as i64,
            allocation_size: entry.length().next_multiple_of(512) as i64,
            attributes: attributes(&entry),
            name_length: name.len() as u32,
        };
        let mut data = alloc::vec![0; header_size];
        match self.arg(7)? as u32 {
            // It only has the length, after the two first numbers.
            file::NAMES_INFORMATION => data[8..].copy_from_slice(&header.name_length.to_le_bytes()),
            _ => data[..size_of_val(&header)].copy_from_slice(bytes_of(&header)),
        }
        if let Some(at) = number_at {
            let number: u64 = entry.location.number();
            data[at..at + 8].copy_from_slice(&number.to_le_bytes());
        }
        data.extend(name);
        self.process.space.lock().write(buffer, &data)?;
        self.finish_io(io_status, data.len() as u64)
    }

    // NtNotifyChangeDirectoryFile(folder, event, routine, context, status, data, size, which
    // changes, with what is inside)
    fn watch_directory(&self) -> Result<Status> {
        let opened = self.file(0)?;
        let completion = self.completion(Some(&opened.link))?;
        let place = (self.arg(5)?, self.arg(6)? as u32 as usize);
        let with_folders = self.arg(8)? as u8 != 0;
        opened.watch(completion, place, self.arg(7)? as u32, with_folders)?;
        Ok(Status::PENDING)
    }

    // NtQueryEaFile(file, status, data, size, single, names, size of the names, *index, restart)
    fn query_extended(&self) -> Result<Status> {
        const MOST: usize = 0x1_0000;
        let opened = self.file(0)?;
        let single = self.arg(4)? as u8 != 0;
        let which = match (self.arg(5)?, self.arg(7)?) {
            (0, 0) => Which::Next {
                restart: self.arg(8)? as u8 != 0,
            },
            (0, index) => Which::From(self.read(index)?),
            (names, _) => {
                let length = self.arg(6)? as u32 as usize;
                Which::Named(self.read_many(names, length.min(MOST))?)
            }
        };
        let space = self.arg(3)? as u32 as usize;
        let (data, status) = opened.query_extended(&which, single, space)?;
        self.process.space.lock().write(self.arg(2)?, &data)?;
        let result = IoStatus {
            status: status.0 as u64,
            information: data.len() as u64,
        };
        self.write(self.arg(1)?, result)?;
        Ok(status)
    }

    // NtSetEaFile(file, status, data, size)
    fn set_extended(&self) -> Result<Status> {
        const MOST: usize = 0x1_0000;
        let opened = self.file(0)?;
        let length = self.arg(3)? as u32 as usize;
        if length > MOST {
            return Err(Status::EXTENDED_TOO_LARGE);
        }
        let data: Vec<u8> = self.read_many(self.arg(2)?, length)?;
        opened.set_extended(fs::extended::decode(&data)?)?;
        self.finish_io(self.arg(1)?, 0)
    }

    // NtSetVolumeInformationFile(file, status, data, size, class)
    fn set_volume(&self) -> Result<Status> {
        const LABEL_INFORMATION: u32 = 2;
        const HEADER: usize = 4;
        let opened = self.file(0)?;
        if self.arg(4)? as u32 != LABEL_INFORMATION {
            return Err(Status::INVALID_INFO_CLASS);
        }
        let (at, size) = (self.arg(2)?, self.arg(3)? as u32 as usize);
        if size < HEADER {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        let length = self.read::<u32>(at)? as usize;
        if length > size - HEADER || !length.is_multiple_of(2) {
            return Err(Status::INVALID_PARAMETER);
        }
        const LONGEST: usize = 256;
        if length > LONGEST {
            return Err(Status::INVALID_VOLUME_LABEL);
        }
        let label: Vec<u16> = self.read_many(at + HEADER as u64, length / 2)?;
        opened.set_label(&String::from_utf16_lossy(&label))?;
        self.finish_io(self.arg(1)?, 0)
    }

    // NtQueryVolumeInformationFile(file, status, data, size, class)
    fn query_volume(&self) -> Result<Status> {
        let device_type = match self.object(0)? {
            Object::ConsoleInput(_) | Object::ConsoleOutput(_) => file::DEVICE_CONSOLE,
            Object::Null => file::DEVICE_NULL,
            Object::Pipe(_) | Object::PipeFolder => file::DEVICE_PIPE,
            Object::Extra(extra) if extra.kind() == nt::object::MAILSLOT => file::DEVICE_MAILSLOT,
            Object::Extra(extra) if extra.kind() == nt::object::VOLUME => file::DEVICE_DISK,
            Object::File(_) => file::DEVICE_DISK,
            Object::Device(device) => device.file().kind().0,
            _ => return Err(Status::OBJECT_TYPE_MISMATCH),
        };
        let is_disk = matches!(self.object(0)?, Object::File(_));
        match self.arg(4)? as u32 {
            file::DEVICE_INFORMATION => self.answer(DeviceInformation {
                device_type,
                characteristics: match self.object(0)? {
                    Object::File(opened) if opened.is_outside() => file::REMOTE_DEVICE,
                    Object::Device(device) => device.file().kind().1,
                    _ => 0,
                },
            }),
            file::SIZE_INFORMATION if is_disk => self.answer(self.file(0)?.space()?),
            file::FULL_SIZE_INFORMATION if is_disk => {
                let space = self.file(0)?.space()?;
                self.answer(VolumeFullSizeInformation {
                    total: space.total,
                    free: space.free,
                    free_for_all: space.free,
                    sectors_per_unit: space.sectors_per_unit,
                    sector_size: space.sector_size,
                })
            }
            file::VOLUME_INFORMATION if is_disk => {
                let volume = self.file(0)?.volume()?;
                let label = utf16(&volume.label);
                let header = VolumeInformation {
                    created: [0; 2],
                    serial: volume.serial,
                    label_length: label.len() as u32,
                    supports_objects: 0,
                };
                let header = &bytes_of(&header)[..VolumeInformation::LABEL];
                self.answer_text(header, &label)
            }
            file::ATTRIBUTE_INFORMATION if is_disk => {
                let volume = self.file(0)?.volume()?;
                let name = utf16(volume.system);
                let header = VolumeAttributes {
                    attributes: volume.attributes,
                    maximum_name: 255,
                    name_length: name.len() as u32,
                };
                self.answer_text(bytes_of(&header), &name)
            }
            _ => Err(Status::INVALID_INFO_CLASS),
        }
    }

    // NtCreateSection(*section, access, attributes, *size, protection, type, file)
    fn create_section(&self) -> Result<Status> {
        let kind = self.arg(5)? as u32;
        if kind & memory::SEC_IMAGE == 0 {
            let file = match self.arg(6)? {
                0 => None,
                _ => Some(self.file(6)?),
            };
            let size = match self.arg(3)? {
                0 => 0,
                address => not_negative(self.read(address)?)?,
            };
            let section = Section::new(file, size, self.arg(4)? as u32, kind)?;
            return self.create_object(Object::Section(Arc::new(section)));
        }
        let image = Image::open(&*self.file(6)?)?;
        self.insert(self.arg(0)?, Object::Image(image), 0)?;
        Ok(Status::SUCCESS)
    }

    // NtMapViewOfSection(section, process, *start, zeros, commit, *position, *size, inheritance,
    // type, protection)
    fn map_view(&self) -> Result<Status> {
        let image = match self.object(0)? {
            Object::Image(image) => image,
            Object::Section(_) => {
                let needed = match self.arg(9)? as u32 {
                    memory::READ_WRITE | memory::EXECUTE_READ_WRITE => rights::section::WRITE,
                    _ => rights::section::READ,
                };
                let Object::Section(section) = self.object_for(0, needed)? else {
                    return Err(Status::OBJECT_TYPE_MISMATCH);
                };
                return self.map_section(&section);
            }
            _ => return Err(Status::OBJECT_TYPE_MISMATCH),
        };
        self.check_process(1)?;
        let (base_at, size_at) = (self.arg(2)?, self.arg(6)?);
        if self.read::<u64>(base_at)? != 0 {
            return Err(Status::NOT_SUPPORTED); // only where the image says
        }
        let mapped = image.map(&mut self.process.space.lock())?;
        let written = self
            .write(base_at, mapped.base)
            .and_then(|()| self.write(size_at, mapped.size));
        if let Err(error) = written {
            self.process.space.lock().release(mapped.base)?;
            return Err(error);
        }
        system::image(self.process.id, mapped.base, &image, system::kind::LOAD);
        debug::image_mapped(self.thread, mapped.base, &image);
        Ok(if mapped.relocated {
            Status::IMAGE_NOT_AT_BASE
        } else {
            Status::SUCCESS
        })
    }

    /// A piece of a section that is not an executable, in this process or in another.
    fn map_section(&self, section: &Section) -> Result<Status> {
        let process = self.memory_owner(1, rights::process::MEMORY)?;
        let (base_at, offset_at, size_at) = (self.arg(2)?, self.arg(5)?, self.arg(6)?);
        let base = self.read::<u64>(base_at)?;
        let offset = match offset_at {
            0 => 0,
            _ => not_negative(self.read(offset_at)?)?,
        };
        let size = self.read::<u64>(size_at)?;
        let protection = self.arg(9)? as u32;
        let base = (base != 0).then_some(base);
        let (_, access) = self.process.handles.lock().get_with(self.arg(0)?)?;
        let mapped = process.space.lock().attach_section(
            base,
            section,
            offset,
            size,
            protection,
            access & rights::section::WRITE != 0,
        );
        let (base, size) = mapped?;
        const NOT_INHERITED: u32 = 2;
        if self.arg(7)? as u32 == NOT_INHERITED {
            process.space.lock().keep_apart(base);
        }
        let written = self
            .write(base_at, base)
            .and_then(|()| self.write(size_at, size));
        if let Err(error) = written {
            process.space.lock().release(base)?;
            return Err(error);
        }
        Ok(Status::SUCCESS)
    }

    // NtFlushVirtualMemory(process, *start, *size, *result)
    fn flush_memory(&self) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let address = self.read::<u64>(self.arg(1)?)?;
        let body = process.space.lock().body_of(address);
        body.ok_or(Status::NOT_MAPPED_VIEW)?.flush()?;
        Ok(Status::SUCCESS)
    }

    // NtUnmapViewOfSection(process, address)
    fn unmap_view(&self) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let address = self.arg(1)?;
        let mut space = process.space.lock();
        let base = space.region_of(address).ok_or(Status::NOT_MAPPED_VIEW)?;
        let is_image = space.is_image(base);
        let gone = match system::is_on(comun::trace::source::IMAGE_LOAD) && is_image {
            true => space.images().into_iter().find(|one| one.0 == base),
            false => None,
        };
        space.release(base)?;
        drop(space);
        if let Some((_, image)) = gone {
            system::image(process.id, base, &image, system::kind::END);
        }
        if is_image && Arc::ptr_eq(&process, self.process) {
            debug::image_leaves(self.thread, base);
        }
        Ok(Status::SUCCESS)
    }

    // NtDelayExecution(alertable, *timeout): negative if it counts from now.
    fn delay(&self) -> Result<Status> {
        let until = self.deadline(self.arg(1)?)?;
        let expired = until.is_some_and(|until| until <= scheduler::ticks());
        if expired && !self.thread.has_apc() {
            scheduler::yield_now();
            return Ok(Status::SUCCESS);
        }
        let alertable = self.arg(0)? as u8 != 0;
        Ok(
            match wait::wait(self.thread, &[], false, alertable, until) {
                ended @ (Status::USER_APC | Status::ALERTED) => ended,
                _ => Status::SUCCESS,
            },
        )
    }

    // NtCreatePagingFile(*path, *smallest, *largest, priority). With two zeros, the system chooses.
    fn create_paging_file(&self) -> Result<Status> {
        security::require(integrity::HIGH)?;
        let path = self.read_string(self.arg(0)?)?;
        let (smallest, largest): (u64, u64) = (self.read(self.arg(1)?)?, self.read(self.arg(2)?)?);
        swap::create(&path, smallest, largest)?;
        Ok(Status::SUCCESS)
    }

    // NtSetSystemTime(*nueva, *anterior)
    fn set_system_time(&self) -> Result<Status> {
        security::require(integrity::HIGH)?;
        let new: i64 = self.read(self.arg(0)?)?;
        let before = time::set(new).ok_or(Status::INVALID_PARAMETER)?;
        match self.arg(1)? {
            0 => {}
            target => self.write(target, before)?,
        }
        Ok(Status::SUCCESS)
    }

    fn system_time(&self) -> Result<Status> {
        self.write(self.arg(0)?, time::now())?;
        Ok(Status::SUCCESS)
    }

    // NtQueryPerformanceCounter(*contador, *frecuencia)
    fn performance_counter(&self) -> Result<Status> {
        self.write(self.arg(0)?, time::uptime())?;
        if self.arg(1)? != 0 {
            self.write(self.arg(1)?, time::UNITS_PER_SECOND)?;
        }
        Ok(Status::SUCCESS)
    }

    fn finish_io(&self, io_status: u64, information: u64) -> Result<Status> {
        let status = Status::SUCCESS;
        self.write(
            io_status,
            IoStatus {
                status: status.0 as u64,
                information,
            },
        )?;
        Ok(status)
    }

    /// The process whose memory is going to be changed. If it has already ended, it has none.
    fn memory_owner(&self, index: u64, needed: u32) -> Result<Arc<Process>> {
        let process = self.process_arg(index, needed)?;
        match process.is_finished() {
            true => Err(Status::PROCESS_IS_TERMINATING),
            false => Ok(process),
        }
    }

    // NtAllocateVirtualMemory(process, *start, zeros, *size, type, protection)
    fn allocate_memory(&self) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let (base_at, size_at) = (self.arg(1)?, self.arg(3)?);
        let (mut base, mut size): (u64, u64) = (self.read(base_at)?, self.read(size_at)?);
        let (kind, protection) = (self.arg(4)? as u32, self.arg(5)? as u32);
        let is_watched = kind & memory::WRITE_WATCH != 0;
        let kind = kind & !memory::WRITE_WATCH;
        if is_watched && kind & memory::RESERVE == 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        if kind & memory::PHYSICAL != 0 {
            let is_right = kind == memory::RESERVE | memory::PHYSICAL
                && protection == memory::READ_WRITE
                && !is_watched;
            if !is_right {
                return Err(Status::INVALID_PARAMETER);
            }
            let wanted = (base != 0).then_some(base);
            (base, size) = process.space.lock().reserve_physical(wanted, size)?;
            self.write(base_at, base)?;
            self.write(size_at, size)?;
            return Ok(Status::SUCCESS);
        }
        if kind == memory::RESERVE | memory::STACK && base == 0 {
            let (start, top) = process.space.lock().reserve_stack(size)?;
            (base, size) = (start, top - start);
        } else if kind & !(memory::COMMIT | memory::RESERVE) != 0 || kind == 0 {
            return Err(Status::INVALID_PARAMETER);
        } else {
            let mut space = process.space.lock();
            let reserve = kind & memory::RESERVE != 0 || base == 0;
            if reserve {
                (base, size) = space.reserve((base != 0).then_some(base), size)?;
                if is_watched {
                    space.watch(base);
                }
            }
            if kind & memory::COMMIT != 0 {
                match space.commit(base, size, protection) {
                    Ok(range) => (base, size) = (range.start, range.end - range.start),
                    Err(error) => {
                        if reserve {
                            space.release(base)?;
                        }
                        return Err(error);
                    }
                }
            }
        }
        self.write(base_at, base)?;
        self.write(size_at, size)?;
        system::memory(process.id, base, size, kind, true);
        Ok(Status::SUCCESS)
    }

    // NtFreeVirtualMemory(process, *start, *size, type)
    fn free_memory(&self) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let (base_at, size_at) = (self.arg(1)?, self.arg(2)?);
        let (base, size): (u64, u64) = (self.read(base_at)?, self.read(size_at)?);
        if process.space.lock().is_view(base) {
            return Err(Status::INVALID_PARAMETER);
        }
        let range = match (self.arg(3)? as u32, size) {
            (memory::RELEASE, 0) => process.space.lock().release(base)?,
            (memory::DECOMMIT, _) => process.space.lock().decommit(base, size)?,
            _ => return Err(Status::INVALID_PARAMETER),
        };
        self.write(base_at, range.start)?;
        self.write(size_at, range.end - range.start)?;
        let (base, size) = (range.start, range.end - range.start);
        system::memory(process.id, base, size, self.arg(3)? as u32, false);
        Ok(Status::SUCCESS)
    }

    // NtLockVirtualMemory and NtUnlockVirtualMemory(process, *start, *size, which list)
    fn lock_memory(&self, locks: bool) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let (base_at, size_at) = (self.arg(1)?, self.arg(2)?);
        let (base, size): (u64, u64) = (self.read(base_at)?, self.read(size_at)?);
        let range = match locks {
            true => process.space.lock().lock(base, size)?,
            false => process.space.lock().unlock(base, size)?,
        };
        self.write(base_at, range.start)?;
        self.write(size_at, range.end - range.start)?;
        Ok(Status::SUCCESS)
    }

    // NtGetWriteWatch(process, forget them, start, size, *addresses, *how many, *size of a page)
    fn written_memory(&self) -> Result<Status> {
        const RESET: u32 = 1;
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let (flags, base, size) = (self.arg(1)? as u32, self.arg(2)?, self.arg(3)?);
        if flags & !RESET != 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        let (target, count_at) = (self.arg(4)?, self.arg(5)?);
        let most: u64 = self.read(count_at)?;
        let forgetting = flags & RESET != 0;
        let space = process.space.lock();
        let written = space.written(base, size, most as usize, forgetting)?;
        drop(space);
        let bytes: Vec<u8> = written.iter().flat_map(|page| page.to_le_bytes()).collect();
        self.process.space.lock().write(target, &bytes)?;
        self.write(count_at, written.len() as u64)?;
        self.write(self.arg(6)?, crate::memory::PAGE_SIZE as u32)?;
        Ok(Status::SUCCESS)
    }

    // NtResetWriteWatch(process, start, size)
    fn forget_written(&self) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let space = process.space.lock();
        space.written(self.arg(1)?, self.arg(2)?, usize::MAX, true)?;
        Ok(Status::SUCCESS)
    }

    // NtProtectVirtualMemory(process, *start, *size, new, *previous)
    fn protect_memory(&self) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::MEMORY)?;
        let (base_at, size_at) = (self.arg(1)?, self.arg(2)?);
        let (base, size): (u64, u64) = (self.read(base_at)?, self.read(size_at)?);
        let old_at = self.arg(4)?;
        let protection = self.arg(3)? as u32;
        let (range, old) = process.space.lock().protect(base, size, protection)?;
        self.write(base_at, range.start)?;
        self.write(size_at, range.end - range.start)?;
        self.write(old_at, old)?;
        Ok(Status::SUCCESS)
    }

    // NtQueryVirtualMemory(process, address, class, data, size, *written)
    fn query_memory(&self) -> Result<Status> {
        let process = self.process_arg(0, rights::process::QUERY)?;
        if self.arg(2)? as u32 != 0 {
            return Err(Status::INVALID_INFO_CLASS);
        }
        let information = process.space.lock().query(self.arg(1)?)?;
        self.describe(information)
    }

    // NtReadVirtualMemory(process, address, *copy, size, *read)
    fn read_memory(&self) -> Result<Status> {
        let process = self.process_arg(0, rights::process::READ_MEMORY)?;
        let (from, to, size) = (self.arg(1)?, self.arg(2)?, self.arg(3)?);
        let mut done = 0;
        let mut status = Status::SUCCESS;
        while done < size {
            let mut chunk = alloc::vec![0; CHUNK.min((size - done) as usize)];
            // One after the other: the two locks are never held at once.
            let source = from.checked_add(done).ok_or(Status::ACCESS_VIOLATION)?;
            let read = process.space.lock().read(source, &mut chunk);
            if read.is_err() {
                status = Status::PARTIAL_COPY;
                break;
            }
            self.process.space.lock().write(to + done, &chunk)?;
            done += chunk.len() as u64;
        }
        self.write_optional(self.arg(4)?, done)?;
        Ok(status)
    }

    // NtWriteVirtualMemory(process, address, *data, size, *written)
    fn write_memory(&self) -> Result<Status> {
        let process = self.memory_owner(0, rights::process::WRITE_MEMORY)?;
        let (to, from, size) = (self.arg(1)?, self.arg(2)?, self.arg(3)?);
        let mut done = 0;
        let mut status = Status::SUCCESS;
        while done < size {
            let mut chunk = alloc::vec![0; CHUNK.min((size - done) as usize)];
            // As when reading: one lock after the other.
            self.process.space.lock().read(from + done, &mut chunk)?;
            let target = to.checked_add(done).ok_or(Status::ACCESS_VIOLATION)?;
            if process.space.lock().write(target, &chunk).is_err() {
                status = Status::PARTIAL_COPY;
                break;
            }
            done += chunk.len() as u64;
        }
        self.write_optional(self.arg(4)?, done)?;
        Ok(status)
    }

    // NtOpenProcess(*process, access, *attributes, *who)
    fn open_process(&self) -> Result<Status> {
        let attributes = match self.arg(2)? {
            0 => 0,
            address => self.read::<ObjectAttributes>(address)?.attributes,
        };
        let who: ClientId = self.read(self.arg(3)?)?;
        if who.process == nt::SYSTEM_PROCESS {
            return Err(Status::ACCESS_DENIED);
        }
        let process = process::find(who.process).ok_or(Status::INVALID_CID)?;
        let level = process.level();
        self.open(Object::Process(process), level, attributes)
    }

    // NtOpenThread(*thread, access, *attributes, *who)
    fn open_thread(&self) -> Result<Status> {
        let attributes = match self.arg(2)? {
            0 => 0,
            address => self.read::<ObjectAttributes>(address)?.attributes,
        };
        let who: ClientId = self.read(self.arg(3)?)?;
        let thread = scheduler::find(who.thread)
            .filter(|thread| who.process == 0 || who.process == thread.process.id)
            .ok_or(Status::INVALID_CID)?;
        let level = thread.process.level();
        self.open(Object::Thread(thread), level, attributes)
    }

    /// Gives a handle to an object that already existed, with the access requested by the
    /// arguments, which are always (*handle, access, …). `owner` is the level of the object.
    fn open(&self, object: Object, owner: u32, attributes: u32) -> Result<Status> {
        let access = security::grant(&object, self.arg(1)? as u32, owner)?;
        self.insert_with(self.arg(0)?, object, access, attributes)?;
        Ok(Status::SUCCESS)
    }

    // NtQuerySystemInformation(class, data, size, *written)
    fn query_system(&self) -> Result<Status> {
        let class = self.arg(0)? as u32;
        if class == nt::system::PROCESS_IMAGE_NAME {
            return self.query_image_name();
        }
        let answer = information::system(class, self.arg(1)?)?;
        self.give(1, &answer)
    }

    /// The caller brings the space for the text, which is given without its null. If it does not
    /// fit, the caller is told how much it takes.
    fn query_image_name(&self) -> Result<Status> {
        const SIZE: usize = size_of::<nt::ProcessImageName>();
        if self.arg(2)? as u32 as usize != SIZE {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        let mut answer: nt::ProcessImageName = self.read(self.arg(1)?)?;
        let process = process::find(answer.process).ok_or(Status::INVALID_CID)?;
        let (device, path) = fs::device(&process.path);
        let units = device.encode_utf16().chain(path.encode_utf16());
        let text: Vec<u8> = units.chain([0]).flat_map(u16::to_le_bytes).collect();
        let fits = answer.name.maximum_length as usize >= text.len();
        if fits {
            let target = answer.name.buffer as u64;
            self.process.space.lock().write(target, &text)?;
            answer.name.length = text.len() as u16 - 2;
        }
        answer.name.maximum_length = text.len() as u16;
        self.write(self.arg(1)?, answer)?;
        self.write_optional(self.arg(3)?, SIZE as u32)?;
        match fits {
            true => Ok(Status::SUCCESS),
            false => Err(Status::INFO_LENGTH_MISMATCH),
        }
    }

    /// Writes an answer of any size into the arguments (…, data, size, *written), which start at
    /// `first`. If it does not fit, says how much it takes.
    fn give(&self, first: u64, answer: &[u8]) -> Result<Status> {
        let fits = self.arg(first + 1)? as u32 as usize >= answer.len();
        if fits {
            let target = self.arg(first)?;
            self.process.space.lock().write(target, answer)?;
        }
        self.write_optional(self.arg(first + 2)?, answer.len() as u32)?;
        match fits {
            true => Ok(Status::SUCCESS),
            false => Err(Status::INFO_LENGTH_MISMATCH),
        }
    }

    /// Writes the result of queries with arguments (…, data, size, *written), where the data is the
    /// third or the fourth.
    fn describe<T: Copy>(&self, value: T) -> Result<Status> {
        let first = match self.frame.rax as u32 {
            syscall::QUERY_VIRTUAL_MEMORY => 3,
            _ => 2,
        };
        if self.arg(first + 1)? < size_of::<T>() as u64 {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.write(self.arg(first)?, value)?;
        self.write_optional(self.arg(first + 2)?, size_of::<T>() as u32)?;
        Ok(Status::SUCCESS)
    }

    fn write_optional<T: Copy>(&self, address: u64, value: T) -> Result {
        if address == 0 {
            return Ok(());
        }
        self.write(address, value)
    }

    // NtCreateThreadEx(*thread, access, *attributes, process, function, argument, options, zeros,
    // initial stack, maximum stack, *list)
    fn create_thread(&self) -> Result<Status> {
        const SUSPENDED: u32 = 1;
        const DEFAULT_STACK: u64 = 1 << 20;
        let process = self.memory_owner(3, rights::process::CREATE_THREAD)?;
        let attributes = match self.arg(2)? {
            0 => 0,
            address => self.read::<ObjectAttributes>(address)?.attributes,
        };
        let stack_size = match self.arg(8)?.max(self.arg(9)?) {
            0 => DEFAULT_STACK,
            size => size,
        };
        let suspended = self.arg(6)? as u32 & SUSPENDED != 0;
        let thread = process.create_thread(self.arg(4)?, self.arg(5)?, stack_size, suspended)?;
        self.insert(self.arg(0)?, Object::Thread(thread), attributes)?;
        Ok(Status::SUCCESS)
    }

    // NtTerminateThread(thread, code)
    fn terminate_thread(&self) -> Result<Status> {
        let thread = match self.arg(0)? {
            0 => self.thread.clone(),
            _ => self.thread_arg(0, rights::thread::TERMINATE)?,
        };
        thread.doom(Status(self.arg(1)? as u32));
        scheduler::interrupt_if(&thread.process, |other| other.id == thread.id);
        Ok(Status::SUCCESS)
    }

    // NtResumeThread(thread, *times it was suspended)
    fn resume_thread(&self) -> Result<Status> {
        let before = self.thread_arg(0, rights::thread::SUSPEND)?.resume();
        self.write_optional(self.arg(1)?, before)?;
        Ok(Status::SUCCESS)
    }

    // NtSuspendThread(thread, *times it was suspended)
    fn suspend_thread(&self) -> Result<Status> {
        let before = self.thread_arg(0, rights::thread::SUSPEND)?.suspend()?;
        self.write_optional(self.arg(1)?, before)?;
        Ok(Status::SUCCESS)
    }

    // NtSuspendProcess(proceso)
    fn suspend_process(&self) -> Result<Status> {
        self.process_arg(0, rights::process::SUSPEND)?.suspend();
        Ok(Status::SUCCESS)
    }

    // NtGetContextThread(thread, *registers). All of them are always given.
    fn thread_context(&self) -> Result<Status> {
        let thread = self.thread_arg(0, rights::thread::GET_CONTEXT)?;
        if thread.id == self.thread.id {
            let float = FpuState::current();
            let debug = *thread.debug_registers.lock();
            let context = exception::context(self.frame, &float, debug);
            exception::give(self.process, self.arg(1)?, context, &float)?;
            return Ok(Status::SUCCESS);
        }
        // One that is running gives no time to look at it.
        let stopped = thread.suspend().is_ok();
        let context = loop {
            match scheduler::context(&thread) {
                Ok(None) if self.thread.is_doomed() => break Err(Status::THREAD_IS_TERMINATING),
                Ok(None) => scheduler::sleep_ms(1),
                Ok(Some(context)) => break Ok(context),
                Err(error) => break Err(error),
            }
        };
        if stopped {
            thread.resume();
        }
        let (context, float) = context?;
        exception::give(self.process, self.arg(1)?, context, &float)?;
        Ok(Status::SUCCESS)
    }

    // NtResumeProcess(proceso)
    fn resume_process(&self) -> Result<Status> {
        self.process_arg(0, rights::process::SUSPEND)?.resume();
        Ok(Status::SUCCESS)
    }

    // NtQueryInformationThread(thread, class, data, size, *written)
    fn query_thread(&self) -> Result<Status> {
        const TIMES: u32 = 1;
        let thread = self.thread_arg(0, rights::thread::QUERY_LIMITED)?;
        match self.arg(1)? as u32 {
            0 => {}
            TIMES => return self.describe(thread.usage.times()),
            _ => return Err(Status::INVALID_INFO_CLASS),
        }
        self.describe(ThreadBasicInformation {
            exit_status: thread.exit_status().0 as u64,
            teb: thread.teb,
            process_id: thread.process.id,
            thread_id: thread.id,
            affinity: scheduler::affinity(&thread) & processor::all(),
            priority: thread.priority() as i32,
            base_priority: thread.relative_priority(),
        })
    }

    /// The processors requested by the next two calls: at least one, and all among the allowed
    /// ones.
    fn affinity_arg(&self, allowed: u64) -> Result<u64> {
        if self.arg(3)? as u32 as usize != size_of::<u64>() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        let affinity: u64 = self.read(self.arg(2)?)?;
        match affinity != 0 && affinity & !(allowed & processor::all()) == 0 {
            true => Ok(affinity),
            false => Err(Status::INVALID_PARAMETER),
        }
    }

    // NtSetInformationThread(thread, class, data, size)
    fn set_thread(&self) -> Result<Status> {
        if self.arg(1)? as u32 == nt::thread::IMPERSONATION_TOKEN {
            let thread = self.thread_arg(0, rights::thread::SET_TOKEN)?;
            if self.arg(3)? as u32 != 8 {
                return Err(Status::INFO_LENGTH_MISMATCH);
            }
            self.impersonate(&thread, self.read(self.arg(2)?)?)?;
            return Ok(Status::SUCCESS);
        }
        let thread = self.thread_arg(0, rights::thread::SET_LIMITED)?;
        match self.arg(1)? as u32 {
            nt::thread::AFFINITY => {
                let affinity = self.affinity_arg(thread.process.affinity())?;
                scheduler::set_affinity(&thread.process, |other| other.id == thread.id, affinity);
            }
            nt::thread::BASE_PRIORITY => {
                if self.arg(3)? as u32 as usize != size_of::<i32>() {
                    return Err(Status::INFO_LENGTH_MISMATCH);
                }
                thread.set_relative_priority(self.read(self.arg(2)?)?)?;
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        }
        Ok(Status::SUCCESS)
    }

    // NtSetInformationProcess(process, class, data, size)
    fn set_process(&self) -> Result<Status> {
        let process = self.process_arg(0, rights::process::SET)?;
        match self.arg(1)? as u32 {
            nt::process::AFFINITY => process.set_affinity(self.affinity_arg(u64::MAX)?),
            nt::process::PRIORITY_CLASS => {
                if self.arg(3)? as u32 as usize != size_of::<[u8; 2]>() {
                    return Err(Status::INFO_LENGTH_MISMATCH);
                }
                let [_, class]: [u8; 2] = self.read(self.arg(2)?)?;
                process.set_priority_class(class)?;
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        }
        Ok(Status::SUCCESS)
    }

    // NtQueryInformationProcess: the same arguments.
    fn query_process(&self) -> Result<Status> {
        let process = self.process_arg(0, rights::process::QUERY_LIMITED)?;
        let class = self.arg(1)? as u32;
        if class == nt::process::DEBUG_OBJECT {
            let object = process.debugger().and_then(|it| it.object());
            let object = Object::Extra(object.ok_or(debug::NOT_DEBUGGED)?);
            if self.arg(3)? as u32 != 8 {
                return Err(Status::INFO_LENGTH_MISMATCH);
            }
            // The same rights as whoever wants to be its debugger.
            let owner = process.level();
            let access = security::grant(&object, rights::GENERIC_ALL, owner)?;
            self.insert_with(self.arg(2)?, object, access, 0)?;
            return Ok(Status::SUCCESS);
        }
        let mut answer = information::process(&process, class, self.arg(2)?)?;
        // `VM_COUNTERS` is the same without the last field.
        let length = self.arg(3)? as u32 as usize;
        if class == nt::process::MEMORY && length == answer.len() - 8 {
            answer.truncate(length);
        }
        self.give(2, &answer)
    }

    /// Tick at which a timeout expires, like the one of `NtDelayExecution`.
    fn deadline(&self, address: u64) -> Result<Option<u64>> {
        const UNITS_PER_MS: u64 = 10_000;
        if address == 0 {
            return Ok(None);
        }
        let interval: i64 = self.read(address)?;
        let units = if interval <= 0 {
            interval.unsigned_abs()
        } else {
            interval.saturating_sub(time::now()).max(0) as u64
        };
        Ok(Some(match units {
            0 => scheduler::ticks(),
            units => scheduler::deadline(units.div_ceil(UNITS_PER_MS)),
        }))
    }

    // NtWaitForSingleObject(objeto, avisable, *plazo)
    fn wait_for_one(&self) -> Result<Status> {
        let object = self.waitable(self.arg(0)?)?;
        let until = self.deadline(self.arg(2)?)?;
        Ok(wait::wait(
            self.thread,
            &[object],
            false,
            self.arg(1)? as u8 != 0,
            until,
        ))
    }

    // NtWaitForMultipleObjects(how many, *objects, only one, alertable, *timeout)
    fn wait_for_many(&self) -> Result<Status> {
        const MAXIMUM: u64 = 64;
        let count = self.arg(0)? as u32 as u64;
        if count == 0 || count > MAXIMUM {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut objects = Vec::new();
        for index in 0..count {
            let handle: u64 = self.read(self.arg(1)? + 8 * index)?;
            objects.push(self.waitable(handle)?);
        }
        let all = self.arg(2)? as u32 == 0;
        let until = self.deadline(self.arg(4)?)?;
        Ok(wait::wait(
            self.thread,
            &objects,
            all,
            self.arg(3)? as u8 != 0,
            until,
        ))
    }

    /// Name and attributes of some `OBJECT_ATTRIBUTES`, which may be missing.
    fn object_name(&self, address: u64, purpose: Purpose) -> Result<(Option<String>, u32)> {
        if address == 0 {
            return Ok((None, 0));
        }
        let attributes: ObjectAttributes = self.read(address)?;
        let name = match attributes.object_name.is_null() {
            true => String::new(),
            false => self.read_string(attributes.object_name as u64)?,
        };
        if name.is_empty() {
            return Ok((None, attributes.attributes));
        }
        let follow = matches!(purpose, Purpose::Any | Purpose::Existing);
        let name = match attributes.root_directory {
            0 => names::resolve(&name, follow)?,
            root => {
                let needed = match purpose {
                    Purpose::New | Purpose::Any => names::CREATE_OBJECT,
                    _ => names::TRAVERSE,
                };
                let folder = self.process.handles.lock().get_for(root, needed)?;
                names::inside(&*names::cast(folder)?, &name, follow)?
            }
        };
        Ok((Some(security::own_name(name)), attributes.attributes))
    }

    /// Gives a handle, and a name if requested, to a newly created object. The arguments are always
    /// (*handle, access, *attributes, …).
    fn create_object(&self, object: Object) -> Result<Status> {
        let (name, attributes) = self.object_name(self.arg(2)?, Purpose::Any)?;
        let name_of_new = name.clone();
        let (object, existed) = match name {
            Some(name) => object::name(name, object)?,
            None => (object, false),
        };
        self.check_folder(name_of_new.as_deref(), existed)?;
        self.insert(self.arg(0)?, object, attributes)?;
        Ok(match existed {
            true => Status::OBJECT_NAME_EXISTS,
            false => Status::SUCCESS,
        })
    }

    // Specific to windrost: (*handle, access, *attributes, type)
    fn open_object(&self) -> Result<Status> {
        let kind = self.arg(3)? as u32;
        let purpose = match kind {
            nt::object::SYMBOLIC_LINK => Purpose::Link,
            _ => Purpose::Existing,
        };
        let (name, attributes) = self.object_name(self.arg(2)?, purpose)?;
        let name = name.ok_or(Status::INVALID_PARAMETER)?;
        let (object, owner) = object::find(&name, kind)?;
        self.open(object, owner, attributes)
    }

    // NtCreateEvent(*suceso, acceso, *atributos, tipo, activo)
    fn create_event(&self) -> Result<Status> {
        let manual = self.arg(3)? as u32 == 0;
        let event = Event::new(manual, self.arg(4)? as u8 != 0);
        self.create_object(Object::Event(Arc::new(event)))
    }

    // NtSetEvent and NtResetEvent(event, *previous state)
    fn change_event(&self, signaled: bool) -> Result<Status> {
        let Object::Event(event) = self.object_for(0, rights::MODIFY)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let before = event.set(signaled);
        self.write_optional(self.arg(1)?, before as u32)?;
        Ok(Status::SUCCESS)
    }

    // NtCreateMutant(*mutant, access, *attributes, already held)
    fn create_mutant(&self) -> Result<Status> {
        let mutant = Mutant::new((self.arg(3)? as u8 != 0).then_some(self.thread));
        self.create_object(Object::Mutant(mutant))
    }

    // NtReleaseMutant(mutant, *previous count)
    fn release_mutant(&self) -> Result<Status> {
        let Object::Mutant(mutant) = self.object(0)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let before = mutant.release(self.thread)?;
        self.write_optional(self.arg(1)?, before)?;
        Ok(Status::SUCCESS)
    }

    // NtCreateSemaphore(*semaphore, access, *attributes, count, maximum)
    fn create_semaphore(&self) -> Result<Status> {
        let semaphore = Semaphore::new(self.arg(3)? as i32, self.arg(4)? as i32)?;
        self.create_object(Object::Semaphore(Arc::new(semaphore)))
    }

    // NtReleaseSemaphore(semaphore, how much, *previous count)
    fn release_semaphore(&self) -> Result<Status> {
        let Object::Semaphore(semaphore) = self.object_for(0, rights::MODIFY)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let before = semaphore.release(self.arg(1)? as i32)?;
        self.write_optional(self.arg(2)?, before)?;
        Ok(Status::SUCCESS)
    }

    // NtCreateTimer(*temporizador, acceso, *atributos, tipo)
    fn create_timer(&self) -> Result<Status> {
        let manual = self.arg(3)? as u32 == 0;
        self.create_object(Object::Timer(Arc::new(Timer::new(manual))))
    }

    fn timer(&self) -> Result<Arc<Timer>> {
        match self.object_for(0, rights::MODIFY)? {
            Object::Timer(timer) => Ok(timer),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    // NtSetTimer(timer, *time, routine, context, wake the machine, period in ms, *whether it was
    // active)
    fn set_timer(&self) -> Result<Status> {
        if self.arg(2)? != 0 {
            return Err(Status::NOT_SUPPORTED); // it does not call anyone yet: it has to be waited for
        }
        let timer = self.timer()?;
        let due = self.deadline(self.arg(1)?)?;
        let due = due.ok_or(Status::INVALID_PARAMETER)?;
        let period = match self.arg(5)? as i32 {
            ..0 => return Err(Status::INVALID_PARAMETER),
            ms => (ms as u64 * scheduler::TICKS_PER_SECOND).div_ceil(1000),
        };
        let before = timer.set(due, period);
        self.write_optional(self.arg(6)?, before as u8)?;
        Ok(Status::SUCCESS)
    }

    // NtCancelTimer(timer, *whether it was active)
    fn cancel_timer(&self) -> Result<Status> {
        let signaled = self.timer()?.cancel();
        self.write_optional(self.arg(1)?, signaled as u8)?;
        Ok(Status::SUCCESS)
    }

    // NtCreateIoCompletion(*port, access, *attributes, threads at once)
    fn create_port(&self) -> Result<Status> {
        self.create_object(Object::Port(Arc::new(Port::new())))
    }

    // NtQueryIoCompletion(port, class, *target, size, *needed)
    fn query_port(&self) -> Result<Status> {
        const SIZE: u32 = size_of::<u32>() as u32;
        let port = self.port()?;
        if self.arg(1)? as u32 != 0 {
            return Err(Status::INVALID_INFO_CLASS);
        }
        let needed = self.arg(4)?;
        if needed != 0 {
            self.write(needed, SIZE)?;
        }
        if self.arg(3)? as u32 != SIZE {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.write(self.arg(2)?, port.pending() as u32)?;
        Ok(Status::SUCCESS)
    }

    fn port(&self) -> Result<Arc<Port>> {
        match self.object(0)? {
            Object::Port(port) => Ok(port),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    fn job(&self, index: u64, needed: u32) -> Result<Arc<job::Job>> {
        match self.object_for(index, needed)? {
            Object::Job(job) => Ok(job.0.clone()),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    /// Fails if one of the process's jobs does not let it do that.
    fn check_job(&self, what: u32) -> Result {
        match job::is_forbidden(self.process, what) {
            true => Err(Status::ACCESS_DENIED),
            false => Ok(()),
        }
    }

    // NtSetInformationJobObject(job, class, *data, size)
    fn set_job(&self) -> Result<Status> {
        use nt::job::*;
        let job = self.job(0, rights::job::SET)?;
        let (class, data, size) = (self.arg(1)? as u32, self.arg(2)?, self.arg(3)? as u32);
        let expect = |expected: usize| match size as usize == expected {
            true => Ok(()),
            false => Err(Status::INFO_LENGTH_MISMATCH),
        };
        match class {
            BASIC_LIMITS | EXTENDED_LIMITS => {
                let (expected, flags) = match class {
                    BASIC_LIMITS => (BASIC_LIMITS_SIZE, BASIC_FLAGS),
                    _ => (size_of::<Limits>(), EXTENDED_FLAGS),
                };
                expect(expected)?;
                let mut bytes = [0; size_of::<Limits>()];
                self.process
                    .space
                    .lock()
                    .read(data, &mut bytes[..expected])?;
                // SAFETY: `Limits` is only integers and has the same size.
                let limits: Limits = unsafe { core::mem::transmute(bytes) };
                if limits.flags & !flags != 0 {
                    return Err(Status::INVALID_PARAMETER);
                }
                job.set_limits(limits)?;
            }
            INTERFACE => {
                expect(size_of::<u32>())?;
                let forbidden: u32 = self.read(data)?;
                if forbidden & !INTERFACE_FLAGS != 0 {
                    return Err(Status::INVALID_PARAMETER);
                }
                job.set_interface(forbidden);
            }
            END_OF_TIME => {
                expect(size_of::<u32>())?;
                match self.read(data)? {
                    how @ (0_u32 | 1) => job.set_end_of_time(how == 1),
                    _ => return Err(Status::INVALID_PARAMETER),
                }
            }
            PORT => {
                expect(size_of::<[u64; 2]>())?;
                let [key, port]: [u64; 2] = self.read(data)?;
                match self.process.handles.lock().get(port)? {
                    Object::Port(port) => job.set_port(port, key),
                    _ => return Err(Status::OBJECT_TYPE_MISMATCH),
                }
            }
            PROCESSOR_RATE => {
                expect(size_of::<[u32; 2]>())?;
                let [flags, value]: [u32; 2] = self.read(data)?;
                job.set_rate(flags, value)?;
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        }
        Ok(Status::SUCCESS)
    }

    // NtQueryInformationJobObject(job, class, *data, size, *written). Without a job, it is the
    // caller's.
    fn query_job(&self) -> Result<Status> {
        let job = match self.arg(0)? {
            0 => {
                let own = self.process.jobs.lock().last().cloned();
                own.ok_or(Status::ACCESS_DENIED)?
            }
            _ => self.job(0, rights::job::QUERY)?,
        };
        let (class, room) = (self.arg(1)? as u32, self.arg(3)? as u32 as usize);
        let answer = job.query(class, room)?;
        // The list of processes is given as far as it fits.
        let is_list = class == nt::job::PROCESSES;
        const FIRST_ID: usize = 16;
        if room < answer.len() || is_list && room < FIRST_ID || !is_list && room != answer.len() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.process.space.lock().write(self.arg(2)?, &answer)?;
        self.write_optional(self.arg(4)?, answer.len() as u32)?;
        let all = u32::from_le_bytes(*answer.first_chunk().expect("lleva algo"));
        Ok(match is_list && 8 + 8 * all as usize > answer.len() {
            true => Status::BUFFER_OVERFLOW,
            false => Status::SUCCESS,
        })
    }

    // NtIsProcessInJob(proceso, trabajo o cero)
    fn is_in_job(&self) -> Result<Status> {
        let process = self.process_arg(0, rights::process::QUERY_LIMITED)?;
        let job = match self.arg(1)? {
            0 => None,
            _ => Some(self.job(1, rights::job::QUERY)?),
        };
        Ok(match job::contains(job.as_ref(), &process) {
            true => Status::PROCESS_IN_JOB,
            false => Status::PROCESS_NOT_IN_JOB,
        })
    }

    // NtSetIoCompletion(port, key, context, status, information)
    fn post_to_port(&self) -> Result<Status> {
        self.port()?.post(CompletionPacket {
            key: self.arg(1)?,
            context: self.arg(2)?,
            status: self.arg(3)? as u32 as u64,
            information: self.arg(4)?,
        });
        Ok(Status::SUCCESS)
    }

    // NtRemoveIoCompletionEx(port, *notifications, how many fit, *how many, *timeout, alertable)
    fn take_from_port(&self) -> Result<Status> {
        let maximum = self.arg(2)? as u32 as usize;
        if maximum == 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        let until = self.deadline(self.arg(4)?)?;
        let alertable = self.arg(5)? as u8 != 0;
        let packets = self.port()?.take(self.thread, maximum, alertable, until);
        let packets = match packets {
            Ok(packets) => packets,
            Err(status) => {
                self.write(self.arg(3)?, 0u32)?;
                return Ok(status);
            }
        };
        let size = size_of::<CompletionPacket>() as u64;
        for (index, packet) in packets.iter().enumerate() {
            self.write(self.arg(1)?.wrapping_add(index as u64 * size), *packet)?;
        }
        self.write(self.arg(3)?, packets.len() as u32)?;
        Ok(Status::SUCCESS)
    }

    // NtCreateWaitCompletionPacket(*packet, access, *attributes)
    fn create_wait_packet(&self) -> Result<Status> {
        let object = Object::WaitPacket(Arc::new(WaitPacket::new()));
        self.insert(self.arg(0)?, object, 0)?;
        Ok(Status::SUCCESS)
    }

    fn wait_packet(&self) -> Result<Arc<WaitPacket>> {
        match self.object(0)? {
            Object::WaitPacket(packet) => Ok(packet),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    // NtAssociateWaitCompletionPacket(packet, port, object, key, context, status, information,
    // *whether it was active)
    fn associate_wait_packet(&self) -> Result<Status> {
        let packet = self.wait_packet()?;
        let Object::Port(port) = self.object(1)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let target = self.waitable(self.arg(2)?)?;
        let notification = CompletionPacket {
            key: self.arg(3)?,
            context: self.arg(4)?,
            status: self.arg(5)? as u32 as u64,
            information: self.arg(6)?,
        };
        let signaled = packet.associate(self.thread, &port, target, notification)?;
        self.write_optional(self.arg(7)?, signaled as u8)?;
        Ok(Status::SUCCESS)
    }

    // NtCancelWaitCompletionPacket(packet, also if it is already in the port)
    fn cancel_wait_packet(&self) -> Result<Status> {
        Ok(self.wait_packet()?.cancel(self.arg(1)? as u8 != 0))
    }

    // NtDuplicateObject(proceso, objeto, otro proceso, *copia, acceso, atributos,
    // opciones)
    fn duplicate(&self) -> Result<Status> {
        const CLOSE_SOURCE: u32 = 1;
        const SAME_ACCESS: u32 = 2;
        const NEEDED: u32 = rights::process::DUPLICATE_HANDLES;
        let options = self.arg(6)? as u32;
        let source = self.process_arg(0, NEEDED)?;
        let is_own = Arc::ptr_eq(&source, self.process);
        let (object, has) = match self.arg(1)? {
            CURRENT_PROCESS if is_own => {
                let own = Object::Process(self.process.clone());
                (own, rights::EVERYTHING)
            }
            CURRENT_THREAD if is_own => {
                let own = Object::Thread(self.thread.clone());
                (own, rights::EVERYTHING)
            }
            handle => source.handles.lock().get_with(handle)?,
        };
        if options & CLOSE_SOURCE != 0 {
            let closed = source.handles.lock().remove(self.arg(1)?);
            drop(closed);
        }
        if self.arg(3)? != 0 {
            let access = match options & SAME_ACCESS {
                0 => self.narrowed(&object, has, self.arg(4)? as u32)?,
                _ => has,
            };
            let inherit = self.arg(5)? as u32 & nt::object::INHERIT != 0;
            let target = self.process_arg(2, NEEDED)?;
            let mut handles = target.handles.lock();
            let handle = handles.insert_with(object, access, inherit)?;
            drop(handles);
            self.write(self.arg(3)?, handle)?;
        }
        Ok(Status::SUCCESS)
    }

    /// The rights of a copy of a handle that has `has`. Asking for more than it had is like opening
    /// the object again.
    fn narrowed(&self, object: &Object, has: u32, wanted: u32) -> Result<u32> {
        let owner = match object {
            Object::Process(process) => process.level(),
            Object::Thread(thread) => thread.process.level(),
            _ => 0,
        };
        let is_open_to_all = matches!(object, Object::Process(_) | Object::Thread(_));
        let granted = security::grant(object, wanted, owner)?;
        if granted & !has != 0 && !is_open_to_all {
            // It is not known who the object belongs to: whoever gave the handle may have wanted
            // to limit it.
            security::require(integrity::HIGH)?;
        }
        Ok(granted)
    }

    // Specific to windrost: (object, inheritable or 2 to leave it unchanged, *state)
    fn set_object(&self) -> Result<Status> {
        let new = match self.arg(1)? as u32 {
            2 => None,
            value => Some(value != 0),
        };
        let inherit = self.process.handles.lock().inherit(self.arg(0)?, new)?;
        self.write_optional(self.arg(2)?, inherit as u32)?;
        Ok(Status::SUCCESS)
    }

    // (handle, handle)
    fn compare_objects(&self) -> Result<Status> {
        let find = |handle| match handle {
            CURRENT_PROCESS => Ok(Object::Process(self.process.clone())),
            CURRENT_THREAD => Ok(Object::Thread(self.thread.clone())),
            handle => self.process.handles.lock().get(handle),
        };
        let (first, second) = (find(self.arg(0)?)?, find(self.arg(1)?)?);
        match first.is_same(&second) {
            true => Ok(Status::SUCCESS),
            false => Err(Status::NOT_SAME_OBJECT),
        }
    }

    /// Wait key of an address of this process. If it matched another one, it would only wake
    /// someone unnecessarily.
    fn address_key(&self, address: u64) -> usize {
        (Arc::as_ptr(self.process) as usize).wrapping_add(address as usize)
    }

    // Specific to windrost: (*value, *undesired value, size, *timeout). Blocks while the two are
    // equal. It may return early.
    fn wait_on_address(&self) -> Result<Status> {
        let (address, size) = (self.arg(0)?, self.arg(2)? as usize);
        let root = self.process.root;
        let undesired = {
            let mut bytes = [0; 8];
            let target = bytes.get_mut(..size).ok_or(Status::INVALID_PARAMETER)?;
            let space = self.process.space.lock();
            space.read(self.arg(1)?, target)?;
            // Looking at it gives the address its memory, if it did not have it yet.
            space.read(address, &mut [0; 8][..size])?;
            u64::from_le_bytes(bytes)
        };
        if !address.is_multiple_of(size.max(1) as u64) || !size.is_power_of_two() {
            return Err(Status::ACCESS_VIOLATION);
        }
        // The page may go to the page file at any moment: then it returns early.
        let until = self.deadline(self.arg(3)?)?;
        let key = scheduler::WaitFor::Key(self.address_key(address));
        let expired = || until.is_some_and(|until| scheduler::ticks() >= until);
        scheduler::block(key, until, || {
            !expired()
                && !self.thread.is_doomed()
                && user::peek(root, address, size) == Some(undesired)
        });
        let same = user::peek(root, address, size) == Some(undesired);
        Ok(if same && expired() {
            Status::TIMEOUT
        } else {
            Status::SUCCESS
        })
    }

    // Specific to windrost: (address, to all)
    fn wake_by_address(&self) -> Result<Status> {
        let key = self.address_key(self.arg(0)?);
        match self.arg(1)? {
            0 => _ = scheduler::wake_one(key),
            _ => scheduler::wake(key),
        }
        Ok(Status::SUCCESS)
    }

    // Specific to windrost: (file, *status of the operation or zero for all)
    fn cancel_io(&self) -> Result<Status> {
        let any = match self.object(0)? {
            Object::Pipe(pipe) => pipe.cancel(self.process, self.arg(1)?),
            object @ Object::Extra(_) => {
                names::cast::<Mailslot>(object)?.cancel(self.process.id, self.arg(1)?)
            }
            Object::Afd(afd) => afd.via().cancel(self.process, self.arg(1)?),
            Object::Socket(socket) => {
                let io_status = self.arg(1)?;
                let polls = socket.via().cancel(self.process, io_status);
                socket.cancel(self.process, io_status) | polls
            }
            Object::ConsoleInput(console) => console.input.cancel(),
            Object::File(file) => {
                let io_status = self.arg(1)?;
                file.cancel(self.process, io_status) | file.cancel_locks(self.process, io_status)
            }
            Object::Device(device) => {
                let io_status = self.arg(1)?;
                driver::io::cancel(device.file(), |one| one.is(self.process, io_status))
            }
            Object::ConsoleOutput(_) | Object::Null => false,
            _ => return Err(Status::OBJECT_TYPE_MISMATCH),
        };
        match any {
            true => Ok(Status::SUCCESS),
            false => Err(Status::NOT_FOUND),
        }
    }

    // NtCancelSynchronousIoFile(thread, *which, *status)
    fn cancel_thread_io(&self) -> Result<Status> {
        let Object::Thread(thread) = self.object_for(0, rights::thread::TERMINATE)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        match thread.cancel_io() {
            true => self.finish_io(self.arg(2)?, 0),
            false => Err(Status::NOT_FOUND),
        }
    }

    /// Nothing if it is not a whole drive, as `\\.\D:`. It is the same in `NtFsControlFile`.
    fn control_volume(&self, object: &Object) -> Option<Result<Status>> {
        let drive: Arc<fs::device::Device> = names::cast(object.clone()).ok()?;
        Some(self.control_drive(&drive))
    }

    fn control_drive(&self, drive: &fs::device::Device) -> Result<Status> {
        /// None of the orders has more.
        const MOST: usize = 128;
        let order = self.arg(5)? as u32;
        let (input, size) = (self.arg(6)?, self.arg(7)? as u32 as usize);
        let (output, room) = (self.arg(8)?, self.arg(9)? as u32 as usize);
        let input = self.read_bytes(input, size.min(MOST))?;
        let mut answer = drive.control(order, &input)?;
        if answer.len() > room {
            if order != nt::volume::QUERY_PROPERTY || room < 8 {
                return Err(Status::BUFFER_TOO_SMALL);
            }
            answer.truncate(room);
        }
        if !answer.is_empty() {
            self.process.space.lock().write(output, &answer)?;
        }
        self.complete_io(None, self.arg(4)?, answer.len() as u64)
    }

    // NtDeviceIoControlFile(file, event, routine, context, status, command, data, size, response,
    // size). Those of the drivers and, of ours, only the wait for a socket.
    fn control_device(&self) -> Result<Status> {
        let object = self.object(0)?;
        if let Some(result) = self.control_volume(&object) {
            return result;
        }
        let (via, link) = match &object {
            Object::Afd(afd) => (afd.via(), &afd.link),
            Object::Socket(socket) => (socket.via(), &socket.link),
            Object::Device(device) => {
                let file = device.file();
                let input = (self.arg(6)?, self.arg(7)? as u32);
                let output = (self.arg(8)?, self.arg(9)? as u32);
                let request = file.control(self.process, self.arg(5)? as u32, input, output)?;
                return file.start(request, self.completion(Some(&file.link))?);
            }
            Object::File(file) if self.arg(5)? as u32 == nt::volume::STEP_ASIDE => {
                let does = self.read_bytes(self.arg(6)?, (self.arg(7)? as usize).min(1))?;
                file.step_aside(does.iter().any(|&byte| byte != 0))?;
                return self.complete_io(None, self.arg(4)?, 0);
            }
            _ => return Err(Status::INVALID_DEVICE_REQUEST),
        };
        if self.arg(5)? as u32 != nt::afd::IOCTL_POLL {
            return Err(Status::INVALID_DEVICE_REQUEST);
        }
        let (input, output) = (self.arg(6)?, self.arg(8)?);
        let smallest = (self.arg(7)? as u32).min(self.arg(9)? as u32);
        if (smallest as usize) < size_of::<AfdPollInfo>() {
            return Err(Status::INVALID_PARAMETER);
        }
        let info: AfdPollInfo = self.read(input)?;
        match info.count {
            0 => return Err(Status::INVALID_PARAMETER),
            1 => {}
            _ => return Err(Status::NOT_SUPPORTED),
        }
        let Object::Socket(socket) = self.process.handles.lock().get(info.socket)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        // The timeout is the first thing in the request.
        let until = self.deadline(input)?;
        let completion = self.completion(Some(link))?;
        via.start_poll(completion, &socket, info, output, until)
    }

    // NtQueueApcThread(thread, function, three arguments)
    fn queue_apc(&self, is_special: bool) -> Result<Status> {
        let thread = self.thread_arg(0, rights::thread::SET_CONTEXT)?;
        let apc = Apc {
            routine: self.arg(1)?,
            arguments: [self.arg(2)?, self.arg(3)?, self.arg(4)?],
        };
        match is_special {
            true => thread.queue_special_apc(apc),
            false => thread.queue_apc(apc),
        }
        Ok(Status::SUCCESS)
    }

    // Specific to windrost: (*function and its three arguments)
    fn take_apc(&self) -> Result<Status> {
        let apc = self.thread.take_apc().ok_or(Status::NOT_FOUND)?;
        let [a, b, c] = apc.arguments;
        self.write(self.arg(0)?, [apc.routine, a, b, c])?;
        Ok(Status::SUCCESS)
    }

    // Specific to windrost: (operation, console, four arguments)
    fn console_control(&self) -> Result<Status> {
        use nt::console::*;
        const MAXIMUM: u64 = 1 << 20;
        let operation = self.arg(0)? as u32;
        let (a, b, c, d) = (self.arg(2)?, self.arg(3)?, self.arg(4)?, self.arg(5)?);
        // Without a handle it is the process's own, for anything other than reading or writing.
        let is_general = matches!(
            operation,
            GET_TITLE
                | SET_TITLE
                | SET_HANDLER
                | IGNORE_CONTROL_C
                | SEND_CONTROL
                | PROCESSES
                | ATTACH
                | HOST
                | WINDOW
                | NEW_PSEUDO
                | GET_PAGES
                | SET_PAGE
        );
        if let Ok(Object::PseudoConsole(pseudo)) = self.object(1) {
            return self.pseudo_control(operation, &pseudo);
        }
        let (console, input) = match self.arg(1)? {
            0 if is_general => (self.process.console().unwrap_or(Shared::MAIN), false),
            _ => match self.object(1)? {
                Object::ConsoleInput(console) => (console, true),
                Object::ConsoleOutput(console) => (console, false),
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        match operation {
            READ | READ_RECORDS | WRITE_RECORDS | FLUSH | COUNT if !input => {
                return Err(Status::INVALID_HANDLE);
            }
            GET_SCREEN | SET_POSITION | SET_ATTRIBUTE | SET_CURSOR | READ_CELLS | WRITE_CELLS
            | WRITE
                if input =>
            {
                return Err(Status::INVALID_HANDLE);
            }
            READ | READ_RECORDS | WRITE_RECORDS | READ_CELLS | WRITE_CELLS | GET_TITLE
            | SET_TITLE | PROCESSES | SELECTED | WRITE
                if b as u32 as u64 > MAXIMUM =>
            {
                return Err(Status::INVALID_PARAMETER);
            }
            _ => {}
        }
        let count = b as u32 as usize;
        match operation {
            READ => {
                let mut control: ReadControl = self.read(c)?;
                let initial = self.read_many(a, (control.initial as usize).min(count))?;
                let units = console.read(self.thread, count, initial, &mut control)?;
                self.write_many(a, &units)?;
                control.count = units.len() as u32;
                self.write(c, control)?;
            }
            READ_RECORDS => {
                let (peek, wait) = (d as u32 & PEEK != 0, d as u32 & NO_WAIT == 0);
                let records = console.input.records(self.thread, count, peek, wait)?;
                self.write_many(a, &records)?;
                self.write(c, records.len() as u32)?;
            }
            WRITE_RECORDS => {
                self.check_console(&console)?;
                console.input.add(&self.read_many::<InputRecord>(a, count)?);
            }
            FLUSH => console.input.flush(),
            COUNT => self.write(a, console.input.count() as u32)?,
            GET_MODE if input => self.write(a, console.input.mode())?,
            GET_MODE => self.write(a, console.mode())?,
            SET_MODE if input => console.input.set_mode(a as u32),
            SET_MODE => console.set_mode(a as u32),
            GET_SCREEN => self.write(a, console.info())?,
            SET_POSITION => console.set_position(a as u16, b as u16)?,
            SET_ATTRIBUTE => console.set_attribute(a as u16),
            SET_CURSOR => console.set_cursor(a as u32 as u16, b as u32 != 0)?,
            READ_CELLS => {
                let cells = console.read_cells(c as u16, d as u16, count)?;
                self.write_many(a, &cells)?;
            }
            WRITE_CELLS => {
                let cells = self.read_many::<CharInfo>(a, count)?;
                console.write_cells(c as u16, d as u16, &cells)?;
            }
            GET_TITLE => {
                let title = console.title();
                self.write_many(a, &title[..title.len().min(count)])?;
                self.write(c, title.len() as u32)?;
            }
            SET_TITLE => console.set_title(self.read_many(a, count)?),
            SET_HANDLER => self.process.set_control_handler(a),
            IGNORE_CONTROL_C => self.process.ignore_control_c(a as u32 != 0),
            SEND_CONTROL => {
                self.check_console(&console)?;
                if !process::send_control(&console, a as u32, b as u32 as u64) {
                    return Err(Status::INVALID_PARAMETER);
                }
            }
            PROCESSES => {
                let processes = process::on_console(&console);
                let ids = processes.iter().rev().map(|process| process.id as u32);
                let ids: Vec<u32> = ids.collect();
                if ids.len() <= count {
                    self.write_many(a, &ids)?;
                }
                self.write(c, ids.len() as u32)?;
            }
            ATTACH => {
                let done = match a as u32 {
                    DETACH => self.process.detach_console().is_some(),
                    NEW if self.process.console().is_none() && desktop::is_ready() => {
                        let new = console::create();
                        self.write(c, new.id())?;
                        self.process.attach_console(new)
                    }
                    NEW => {
                        self.write(c, 0u32)?;
                        self.process.attach_console(Shared::MAIN)
                    }
                    OF_PROCESS => {
                        let id = match b as u32 {
                            PARENT => self.process.parent(),
                            id => id as u64,
                        };
                        let other = process::find(id).ok_or(Status::INVALID_PARAMETER)?;
                        let other = other.console().ok_or(Status::INVALID_HANDLE)?;
                        self.check_console(&other)?;
                        self.process.attach_console(other)
                    }
                    _ => return Err(Status::INVALID_PARAMETER),
                };
                if !done {
                    return Err(match a as u32 {
                        DETACH => Status::INVALID_HANDLE,
                        _ => Status::ACCESS_DENIED, // it already has one
                    });
                }
            }
            HOST => {
                let console = console::find(a as u32).ok_or(Status::NOT_FOUND)?;
                self.check_console(&console)?;
                crate::window::show_console(self.thread, b as u32, &console)?;
                if process::on_console(&console).is_empty() {
                    return Err(Status::NOT_FOUND);
                }
                let (input, output) = {
                    let mut handles = self.process.handles.lock();
                    (
                        handles.insert(Object::ConsoleInput(console.clone()), false)?,
                        handles.insert(Object::ConsoleOutput(console), false)?,
                    )
                };
                let host = Host {
                    input,
                    output,
                    width: console::CELL_W as u32,
                    height: console::CELL_H as u32,
                };
                self.write(c, host)?;
            }
            RESIZE => console.resize(a as u32 as usize, b as u32 as usize)?,
            LOOK => console.look(a as i32),
            SELECT if a as u32 == UNSELECT => console.unselect(),
            SELECT => {
                let place = (b as u32 as usize, c as u32 as usize);
                console.select(place, a as u32 == EXTEND);
            }
            SELECTED => {
                let text: Vec<u16> = console.selected().encode_utf16().collect();
                self.write_many(a, &text[..text.len().min(count)])?;
                self.write(c, text.len() as u32)?;
            }
            CLOSE => {
                self.check_console(&console)?;
                let processes = process::on_console(&console);
                processes
                    .iter()
                    .for_each(|process| process.finish(Status::CONTROL_C_EXIT));
            }
            WINDOW => self.write(a, console.window() as u64)?,
            GET_PAGES => self.write(a, console.pages())?,
            SET_PAGE => {
                let table = self.read_many::<u16>(c, (d as usize).min(LONG_TABLE))?;
                let page = Page::new(b as u32, table)?;
                console.set_page(a as u32 == FOR_OUTPUT, page);
            }
            WRITE => {
                let mut text = alloc::vec![0; count];
                self.process.space.lock().read(a, &mut text)?;
                console.write(&String::from_utf8_lossy(&text));
            }
            NEW_PSEUDO => {
                let size = (a as u32 as usize, b as u32 as usize);
                let pseudo = Arc::new(Pseudo::new(self.process.id, size));
                self.insert(c, Object::PseudoConsole(pseudo), 0)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    /// Fails if someone of a higher level uses that console: typing into it would be giving them
    /// orders.
    fn check_console(&self, console: &Shared) -> Result {
        if *console == Shared::MAIN {
            security::require(integrity::HIGH)?;
        }
        let processes = process::on_console(console);
        processes
            .iter()
            .try_for_each(|process| security::check_process(process))
    }

    /// What whoever displays a virtual console can do with it.
    fn pseudo_control(&self, operation: u32, pseudo: &Pseudo) -> Result<Status> {
        use nt::console::*;
        const MOST: usize = 64 << 10;
        let console = pseudo.console();
        let (a, b, c) = (self.arg(2)?, self.arg(3)?, self.arg(4)?);
        let count = (b as u32 as usize).min(MOST);
        match operation {
            READ_PSEUDO => {
                let bytes = pseudo.read(self.thread, count)?;
                self.process.space.lock().write(a, &bytes)?;
                self.write(c, bytes.len() as u32)?;
            }
            CLOSE_PSEUDO => pseudo.close(a as u32 != 0),
            // As if they were typed, so that Ctrl+C interrupts.
            WRITE_RECORDS => {
                let records = self.read_many::<InputRecord>(a, count)?;
                records.iter().for_each(|&record| console.push(record));
            }
            COUNT => self.write(a, console.input.count() as u32)?,
            GET_MODE => self.write(a, console.input.mode())?,
            RESIZE => console.resize(a as u32 as usize, b as u32 as usize)?,
            SET_POSITION => console.set_position(a as u16, b as u16)?,
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    fn read_many<T: Copy + Default>(&self, address: u64, count: usize) -> Result<Vec<T>> {
        let mut values = alloc::vec![T::default(); count];
        let space = self.process.space.lock();
        for (index, value) in values.iter_mut().enumerate() {
            // SAFETY: it is only used with integers and structures of integers.
            *value = unsafe { space.read_value(address + (index * size_of::<T>()) as u64)? };
        }
        Ok(values)
    }

    fn write_many<T: Copy>(&self, address: u64, values: &[T]) -> Result {
        let space = self.process.space.lock();
        for (index, value) in values.iter().enumerate() {
            space.write_value(address + (index * size_of::<T>()) as u64, value)?;
        }
        Ok(())
    }

    // Specific to windrost: (*NewProcess)
    fn create_process(&self) -> Result<Status> {
        const MAX_ENVIRONMENT: u64 = 32767;
        let request = self.arg(0)?;
        let mut new: NewProcess = self.read(request)?;
        if new.environment_length > MAX_ENVIRONMENT {
            return Err(Status::INVALID_PARAMETER);
        }
        let units = |address: u64, count: usize| -> Result<Vec<u16>> {
            let mut bytes = alloc::vec![0; count * 2];
            self.process.space.lock().read(address, &mut bytes)?;
            let pairs = bytes.as_chunks().0.iter();
            Ok(pairs.map(|&pair| u16::from_le_bytes(pair)).collect())
        };
        let text = |string: UnicodeString| -> Result<String> {
            let text = units(string.buffer as u64, string.length as usize / 2)?;
            Ok(String::from_utf16_lossy(&text))
        };
        let is_copy = new.flags & NewProcess::COPY != 0;
        let is_empty = is_copy || new.flags & NewProcess::WITHOUT_THREAD != 0;
        let image = match new.section {
            0 => None,
            handle => match self.process.handles.lock().get(handle)? {
                Object::Image(image) => Some(image),
                Object::Section(_) => return Err(Status::SECTION_NOT_IMAGE),
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        let other = match new.parent {
            0 => None,
            handle => {
                const NEEDED: u32 = rights::process::CREATE_PROCESS;
                match self.process.handles.lock().get_for(handle, NEEDED)? {
                    Object::Process(process) => Some(process),
                    _ => return Err(Status::OBJECT_TYPE_MISMATCH),
                }
            }
        };
        let parent = other.as_deref().unwrap_or(self.process);
        let path = match &image {
            _ if is_copy => parent.path.clone(),
            Some(image) => image.path().ok_or(Status::INVALID_PARAMETER)?,
            None => text(new.image_path)?,
        };
        let path = path.strip_prefix(r"\??\").unwrap_or(&path);
        let own = self.thread.level();
        let mut level = own.min(parent.level());
        // The system, once the user has agreed, opens programs with more rights than those of the
        // one that asked for them.
        let mut rises = false;
        let mut source = parent.token.clone();
        if new.token != 0 {
            source = self.token(new.token, rights::token::ASSIGN)?;
            let given = source.level();
            rises = own >= integrity::SYSTEM && given > parent.level();
            level = match rises {
                true => given,
                false => level.min(given),
            };
        }
        let mut handles = parent
            .handles
            .lock()
            .for_child(new.inherit != 0, &new.standard);
        if !new.handles.is_null() {
            const MOST: u64 = 1 << 16;
            if new.handle_count > MOST {
                return Err(Status::INVALID_PARAMETER);
            }
            let kept: Vec<u64> = self.read_many(new.handles as u64, new.handle_count as usize)?;
            handles.keep(&kept, &new.standard);
        }
        let console = match new.pseudo_console {
            0 => None,
            handle => match self.process.handles.lock().get(handle)? {
                Object::PseudoConsole(pseudo) => Some(pseudo.console().clone()),
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        let is_pseudo = console.is_some();
        // Whoever has a job can end what is in it.
        let mut jobs = match rises {
            true => Vec::new(),
            false => job::inherited(parent, new.flags & NewProcess::LEAVES_JOBS != 0)?,
        };
        if !new.jobs.is_null() {
            const MOST: u64 = 64;
            if new.job_count > MOST {
                return Err(Status::INVALID_PARAMETER);
            }
            for handle in self.read_many::<u64>(new.jobs as u64, new.job_count as usize)? {
                let needed = rights::job::ASSIGN;
                match self.process.handles.lock().get_for(handle, needed)? {
                    Object::Job(job) => jobs.push(job.0.clone()),
                    _ => return Err(Status::OBJECT_TYPE_MISMATCH),
                }
            }
        }
        // Whoever puts its threads can write other ones.
        let (command_line, folder, environment) = match is_empty {
            true => {
                let line = alloc::format!("\"{path}\"").encode_utf16().collect();
                let environment = process::DEFAULT_ENVIRONMENT.encode_utf16().collect();
                (line, String::from(r"C:\"), environment)
            }
            false => (
                units(
                    new.command_line.buffer as u64,
                    new.command_line.length as usize / 2,
                )?,
                text(new.current_directory)?,
                units(new.environment as u64, new.environment_length as usize)?,
            ),
        };
        let only_this = new.flags & NewProcess::DEBUG_ONLY_THIS != 0;
        let debugger = match new.debug {
            0 if rises => None,
            0 => parent.debugger_of_children().map(|it| (it, false)),
            handle => {
                let object = self
                    .process
                    .handles
                    .lock()
                    .get_for(handle, debugging::ATTACH)?;
                let object = names::cast::<debug::DebugObject>(object)?;
                Some((object.0.clone(), only_this))
            }
        };
        let (process, thread) = process::create(Creation {
            debugger,
            image,
            path,
            command_line: &command_line,
            directory: &folder,
            environment: &environment,
            handles,
            standard: new.standard,
            suspended: new.suspended != 0,
            parent: Some(parent),
            flags: new.flags,
            console,
            jobs,
            token: source.copy(level),
            asks: Some(self.thread.id),
        })?;
        (new.process_id, new.thread_id) = (process.id, thread.as_ref().map_or(0, |one| one.id));
        let own_console = process.console();
        let is_new_console = !is_pseudo && own_console != parent.console();
        {
            let mut handles = self.process.handles.lock();
            new.process = handles.insert(Object::Process(process), false)?;
            new.thread = match thread {
                Some(thread) => handles.insert(Object::Thread(thread), false)?,
                None => 0,
            };
        }
        new.console = own_console
            .filter(|_| is_new_console)
            .map_or(0, |c| c.id() as u64);
        self.write(request, new)?;
        Ok(Status::SUCCESS)
    }

    // The network calls are specific to windrost. The timeouts are like those of `NtDelayExecution`;
    // without a timeout, they wait as long as necessary.

    fn socket(&self) -> Result<Arc<Socket>> {
        match self.object(0)? {
            Object::Socket(socket) => Ok(socket),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    fn endpoint(&self, address: u64) -> Result<Option<SocketAddr>> {
        if address == 0 {
            return Ok(None);
        }
        let endpoint: Endpoint = self.read(address)?;
        Ok(Some(endpoint.socket()))
    }

    // (*information, *timeout)
    fn network_information(&self) -> Result<Status> {
        let until = self.deadline(self.arg(1)?)?;
        let (information, status) = net::information(self.thread, until)?;
        self.write(self.arg(0)?, information)?;
        Ok(status)
    }

    // (*counters)
    fn network_counters(&self) -> Result<Status> {
        let target = self.arg(0)?;
        self.process
            .space
            .lock()
            .write_value(target, &*net::counters())?;
        Ok(Status::SUCCESS)
    }

    // (operation, *settings)
    fn set_network(&self) -> Result<Status> {
        security::require(integrity::HIGH)?;
        match self.arg(0)? as u32 {
            network::SET => net::choose(self.read(self.arg(1)?)?)?,
            network::RENEW => net::renew(false)?,
            network::RELEASE => net::renew(true)?,
            operation @ network::ADD_ROUTE..=network::CHANGE_ROUTE => {
                net::change_routes(operation, &self.read(self.arg(1)?)?)?;
            }
            network::SET_CATEGORY => net::recognize(&self.read(self.arg(1)?)?)?,
            _ => return Err(Status::INVALID_PARAMETER),
        }
        Ok(Status::SUCCESS)
    }

    // (what, *data, how much fits, *how much there is)
    fn query_firewall(&self) -> Result<Status> {
        let found = net::firewall::query(self.arg(0)? as u32)?;
        self.write(self.arg(3)?, found.len() as u32)?;
        if (self.arg(2)? as u32 as usize) < found.len() {
            return Ok(Status::INFO_LENGTH_MISMATCH);
        }
        self.process.space.lock().write(self.arg(1)?, &found)?;
        Ok(Status::SUCCESS)
    }

    // (*data, size)
    fn set_firewall(&self) -> Result<Status> {
        let size = self.arg(1)? as u32 as usize;
        if size > net::firewall::LARGEST {
            return Err(Status::INVALID_PARAMETER);
        }
        // Otherwise, whoever has been confined would open the door for itself.
        security::require(integrity::HIGH)?;
        let mut data = alloc::vec![0; size];
        self.process.space.lock().read(self.arg(0)?, &mut data)?;
        net::firewall::set(&data)?;
        Ok(Status::SUCCESS)
    }

    fn sound(&self) -> Result<Arc<Stream>> {
        match self.object(0)? {
            Object::Sound(stream) => Ok(stream),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    // (*stream, frames that fit)
    fn create_sound(&self) -> Result<Status> {
        let stream = Stream::open(self.process.id, self.arg(1)? as u32 as usize)?;
        self.insert(self.arg(0)?, Object::Sound(stream), 0)?;
        Ok(Status::SUCCESS)
    }

    // (stream, frames, how many, *how many have been queued)
    fn write_sound(&self) -> Result<Status> {
        const SIZE: usize = size_of::<sound::Frame>();
        let stream = self.sound()?;
        let count = (self.arg(2)? as u32 as usize).min(stream.room());
        let mut data = alloc::vec![0; count * SIZE];
        self.process.space.lock().read(self.arg(1)?, &mut data)?;
        let frames = data.as_chunks::<SIZE>().0.iter();
        let written = stream.write(
            frames.map(|&[a, b, c, d]| [i16::from_le_bytes([a, b]), i16::from_le_bytes([c, d])]),
        );
        self.write(self.arg(3)?, written as u32)?;
        Ok(Status::SUCCESS)
    }

    // (*recording, frames that fit)
    fn create_recording(&self) -> Result<Status> {
        security::require(integrity::MEDIUM)?;
        let recording = Recording::open(self.arg(1)? as u32 as usize)?;
        self.insert(self.arg(0)?, Object::Recording(recording), 0)?;
        Ok(Status::SUCCESS)
    }

    // (recording, frames, how many fit, *how many have been read)
    fn read_sound(&self) -> Result<Status> {
        let Object::Recording(recording) = self.object(0)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let frames = recording.read(self.arg(2)? as u32 as usize);
        let bytes = |&[left, right]: &sound::Frame| {
            let ([a, b], [c, d]) = (left.to_le_bytes(), right.to_le_bytes());
            [a, b, c, d]
        };
        let data: Vec<u8> = frames.iter().flat_map(bytes).collect();
        self.process.space.lock().write(self.arg(1)?, &data)?;
        self.write(self.arg(3)?, frames.len() as u32)?;
        Ok(Status::SUCCESS)
    }

    // (stream or zero, action, value)
    fn control_sound(&self) -> Result<Status> {
        let (action, value) = (self.arg(1)? as u32, self.arg(2)?);
        if self.arg(0)? == 0 {
            security::require(integrity::MEDIUM)?;
            sound::control(action, value)?;
        } else if action == nt::sound::EVENT {
            let event = match value {
                0 => None,
                _ => match self.object(2)? {
                    Object::Event(event) => Some(event),
                    _ => return Err(Status::OBJECT_TYPE_MISMATCH),
                },
            };
            match self.object(0)? {
                Object::Recording(recording) => recording.set_event(event),
                _ => self.sound()?.set_event(event),
            }
        } else if let Object::Recording(recording) = self.object(0)? {
            recording.control(action)?;
        } else {
            self.sound()?.control(action, value)?;
        }
        Ok(Status::SUCCESS)
    }

    // (*sessions, how many fit, *how many there are)
    fn list_sound(&self) -> Result<Status> {
        let sessions = sound::sessions();
        let most = self.arg(1)? as u32 as usize;
        for (index, &session) in sessions.iter().take(most).enumerate() {
            let offset = index * size_of::<nt::SoundSession>();
            self.write(self.arg(0)?.wrapping_add(offset as u64), session)?;
        }
        self.write(self.arg(2)?, sessions.len() as u32)?;
        Ok(Status::SUCCESS)
    }

    // (stream or zero, *information)
    fn query_sound(&self) -> Result<Status> {
        let information = match self.arg(0)? {
            0 => sound::information(),
            _ => match self.object(0)? {
                Object::Recording(recording) => recording.information(),
                _ => self.sound()?.information(),
            },
        };
        self.write(self.arg(1)?, information)?;
        Ok(Status::SUCCESS)
    }

    // (action, address, value, *text, size)
    fn control_bluetooth(&self) -> Result<Status> {
        security::require(integrity::MEDIUM)?;
        /// What a PIN can have.
        const LONGEST: usize = 16;
        let size = self.arg(4)? as u32 as usize;
        if size > LONGEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut text = alloc::vec![0; size];
        if size > 0 {
            self.process.space.lock().read(self.arg(3)?, &mut text)?;
        }
        bluetooth::control(self.arg(0)? as u32, self.arg(1)?, self.arg(2)?, &text)?;
        Ok(Status::SUCCESS)
    }

    // (*information)
    fn query_bluetooth(&self) -> Result<Status> {
        self.write(self.arg(0)?, bluetooth::information())?;
        Ok(Status::SUCCESS)
    }

    // (*devices, how many fit, *how many there are)
    fn list_bluetooth(&self) -> Result<Status> {
        let devices = bluetooth::devices();
        let most = self.arg(1)? as u32 as usize;
        for (index, &device) in devices.iter().take(most).enumerate() {
            let offset = index * size_of::<nt::BluetoothDevice>();
            self.write(self.arg(0)?.wrapping_add(offset as u64), device)?;
        }
        self.write(self.arg(2)?, devices.len() as u32)?;
        Ok(Status::SUCCESS)
    }

    // (action, value, *data, size)
    fn control_wifi(&self) -> Result<Status> {
        security::require(integrity::MEDIUM)?;
        let size = self.arg(3)? as u32 as usize;
        if size > nt::wifi::LONGEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut data = alloc::vec![0; size];
        if size > 0 {
            self.process.space.lock().read(self.arg(2)?, &mut data)?;
        }
        wifi::control(self.arg(0)? as u32, self.arg(1)?, &data)?;
        Ok(Status::SUCCESS)
    }

    // (*information)
    fn query_wifi(&self) -> Result<Status> {
        self.write(self.arg(0)?, wifi::information())?;
        Ok(Status::SUCCESS)
    }

    // (*networks, how many fit, *how many there are)
    fn list_wifi(&self) -> Result<Status> {
        let most = self.arg(1)? as u32 as usize;
        let (networks, count) = wifi::networks(most);
        for (index, network) in networks.into_iter().enumerate() {
            let offset = index * size_of::<nt::WifiNetwork>();
            self.write(self.arg(0)?.wrapping_add(offset as u64), network)?;
        }
        self.write(self.arg(2)?, count as u32)?;
        Ok(Status::SUCCESS)
    }

    // (*event, *timeout)
    fn wait_wifi(&self) -> Result<Status> {
        // Whoever reads what happens takes it away from the service.
        security::require(integrity::MEDIUM)?;
        let until = self.deadline(self.arg(1)?)?;
        self.write(self.arg(0)?, wifi::wait(self.thread, until)?)?;
        Ok(Status::SUCCESS)
    }

    fn gpu(&self, at: u64) -> Result<Arc<gpu::Context>> {
        match self.object(at)? {
            Object::Gpu(context) => Ok(context),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    // (*gpu, *information, *protocol, how much fits). What the protocol says is cut if it does not fit.
    fn open_gpu(&self) -> Result<Status> {
        let context = gpu::Context::open()?;
        self.write(self.arg(1)?, context.information())?;
        let protocol = context.protocol();
        let count = protocol.len().min(self.arg(3)? as u32 as usize);
        if count > 0 {
            let space = self.process.space.lock();
            space.write(self.arg(2)?, &protocol[..count])?;
        }
        self.insert(self.arg(0)?, Object::Gpu(Arc::new(context)), 0)?;
        Ok(Status::SUCCESS)
    }

    /// The orders of a program for the graphics card.
    fn gpu_orders(&self, address: u64, size: u32) -> Result<Vec<u8>> {
        if size as usize > nt::gpu::LONGEST {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut data = alloc::vec![0; size as usize];
        if size > 0 {
            self.process.space.lock().read(address, &mut data)?;
        }
        Ok(data)
    }

    // (gpu, ring, *orders, size, *fence)
    fn submit_gpu(&self) -> Result<Status> {
        let context = self.gpu(0)?;
        let data = self.gpu_orders(self.arg(2)?, self.arg(3)? as u32)?;
        let fence = context.submit(self.arg(1)? as u32 as usize, &data)?;
        self.write(self.arg(4)?, fence)?;
        Ok(Status::SUCCESS)
    }

    // (gpu, *fences, how many, whether one is enough, *timeout)
    fn wait_gpu(&self) -> Result<Status> {
        const MOST: usize = 4096;
        let context = self.gpu(0)?;
        let count = self.arg(2)? as u32 as usize;
        if count == 0 || count > MOST {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut fences = Vec::with_capacity(count);
        for index in 0..count {
            let offset = index * size_of::<nt::GpuFence>();
            fences.push(self.read(self.arg(1)?.wrapping_add(offset as u64))?);
        }
        let until = self.deadline(self.arg(4)?)?;
        context.wait(self.thread, &fences, self.arg(3)? as u8 != 0, until)
    }

    // (*memory, gpu, *request)
    fn create_gpu_memory(&self) -> Result<Status> {
        let context = self.gpu(1)?;
        let mut request: nt::GpuMemory = self.read(self.arg(2)?)?;
        let data = self.gpu_orders(request.orders, request.orders_size)?;
        let memory = context.allocate(request.id, request.size, request.flags, &data)?;
        (request.resource, request.size) = (memory.number, memory.size);
        self.write(self.arg(2)?, request)?;
        self.insert(self.arg(0)?, Object::GpuMemory(Arc::new(memory)), 0)?;
        Ok(Status::SUCCESS)
    }

    // (memory, *address). It is removed with `NtUnmapViewOfSection`.
    fn map_gpu_memory(&self) -> Result<Status> {
        let Object::GpuMemory(memory) = self.object(0)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let (physical, kind) = memory.show()?;
        let size = memory.size;
        let mut space = self.process.space.lock();
        let base = space.attach_device(physical, size, kind, memory)?;
        drop(space);
        self.write(self.arg(1)?, base).inspect_err(|_| {
            let _ = self.process.space.lock().release(base);
        })?;
        Ok(Status::SUCCESS)
    }

    fn drm(&self) -> Result<Arc<drm::File>> {
        match self.object(0)? {
            Object::Drm(file) => Ok(file),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    // (*drm)
    fn open_drm(&self) -> Result<Status> {
        let file = drm::File::open()?;
        self.insert(self.arg(0)?, Object::Drm(Arc::new(file)), 0)?;
        Ok(Status::SUCCESS)
    }

    // (drm, number, *data, size, *error). The error is that of the driver, which is one of Unix.
    fn control_drm(&self) -> Result<Status> {
        let file = self.drm()?;
        let address = self.arg(2)?;
        let mut data = drm::Data::new(self.arg(3)? as u32 as usize)?;
        self.process.space.lock().read(address, data.bytes())?;
        let error = file.control(self.arg(1)? as u32, &mut data);
        self.process.space.lock().write(address, data.bytes())?;
        self.write(self.arg(4)?, error)?;
        Ok(Status::SUCCESS)
    }

    // (drm, offset, size, *address). It is removed with `NtUnmapViewOfSection`.
    fn map_drm(&self) -> Result<Status> {
        let base = self.drm()?.map(self.process, self.arg(1)?, self.arg(2)?)?;
        self.write(self.arg(3)?, base).inspect_err(|_| {
            let _ = self.process.space.lock().release(base);
        })?;
        Ok(Status::SUCCESS)
    }

    // (window, address, pitch, width, height)
    fn show_picture(&self) -> Result<Status> {
        let size = (self.arg(3)? as u32, self.arg(4)? as u32);
        let (window, pitch) = (self.arg(0)? as u32, self.arg(2)? as u32);
        direct::show(self.thread, window, self.arg(1)?, pitch, size)?;
        Ok(Status::SUCCESS)
    }

    // (*socket, tipo, heredable)
    fn create_socket(&self) -> Result<Status> {
        let kind = self.arg(1)? as u32;
        if kind & 0xFF == network::RAW {
            // They see what is for the others, can write anything, and the firewall does not look
            // at what reaches them.
            security::require(integrity::HIGH)?;
        }
        let socket = Socket::open(kind, self.process)?;
        let attributes = match self.arg(2)? as u32 {
            0 => 0,
            _ => nt::object::INHERIT,
        };
        self.insert(self.arg(0)?, Object::Socket(Arc::new(socket)), attributes)?;
        Ok(Status::SUCCESS)
    }

    // (socket, *extremo)
    fn bind_socket(&self) -> Result<Status> {
        let local = self.endpoint(self.arg(1)?)?;
        let local = local.ok_or(Status::INVALID_PARAMETER)?;
        let socket = self.socket()?;
        if local.port() != 0 && !socket.is_confined() {
            security::may_listen()?;
        }
        socket.bind(local)?;
        Ok(Status::SUCCESS)
    }

    // (socket, how many connections can wait)
    fn listen_socket(&self) -> Result<Status> {
        let socket = self.socket()?;
        if !socket.is_confined() {
            security::may_listen()?;
        }
        socket.listen(self.arg(1)? as u32 as usize)?;
        Ok(Status::SUCCESS)
    }

    // (socket, *socket nuevo, heredable, *extremo, *plazo)
    fn accept_socket(&self) -> Result<Status> {
        let until = self.deadline(self.arg(4)?)?;
        let (socket, peer) = self.socket()?.accept(self.thread, until)?;
        let attributes = match self.arg(2)? as u32 {
            0 => 0,
            _ => nt::object::INHERIT,
        };
        self.write(self.arg(3)?, peer)?;
        self.insert(self.arg(1)?, Object::Socket(Arc::new(socket)), attributes)?;
        Ok(Status::SUCCESS)
    }

    /// Reads or writes on a socket as if it were a file.
    fn use_socket(&self, socket: &Socket, kind: u32) -> Result<Status> {
        let parts = alloc::vec![(self.arg(5)?, self.arg(6)? as u32 as usize)];
        let completion = self.completion(Some(&socket.link))?;
        let request = SocketRequest::default();
        socket.start(completion, kind, parts, request, None, None)
    }

    // (socket, event, routine, context, status, class, *request)
    fn start_socket(&self) -> Result<Status> {
        const MOST: u32 = 1024;
        let socket = self.socket()?;
        let request: SocketRequest = self.read(self.arg(6)?)?;
        if request.count > MOST {
            return Err(Status::INVALID_PARAMETER);
        }
        let mut parts = alloc::vec::Vec::with_capacity(request.count as usize);
        for at in 0..request.count as u64 {
            // A `WSABUF`.
            let [size, address]: [u64; 2] = self.read(request.buffers + at * 16)?;
            parts.push((address, size as u32 as usize));
        }
        let to = self.endpoint(request.to)?;
        if let Some(to) = to.filter(|_| !socket.is_confined()) {
            security::may_reach(to)?;
        }
        let accepting = match request.socket {
            0 => None,
            handle => match self.process.handles.lock().get(handle)? {
                Object::Socket(socket) => Some(socket),
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        let completion = self.completion(Some(&socket.link))?;
        let kind = self.arg(5)? as u32;
        socket.start(completion, kind, parts, request, to, accepting.as_deref())
    }

    // (socket, *extremo, *plazo)
    fn connect_socket(&self) -> Result<Status> {
        let to = self.endpoint(self.arg(1)?)?;
        let to = to.ok_or(Status::INVALID_PARAMETER)?;
        let socket = self.socket()?;
        if !socket.is_confined() {
            security::may_reach(to)?;
        }
        let until = self.deadline(self.arg(2)?)?;
        socket.connect(self.thread, to, until)?;
        Ok(Status::SUCCESS)
    }

    // (socket, data, size, *endpoint, *sent, *timeout)
    fn send_socket(&self) -> Result<Status> {
        let socket = self.socket()?;
        let mut data = alloc::vec![0; CHUNK.min(self.arg(2)? as u32 as usize)];
        self.process.space.lock().read(self.arg(1)?, &mut data)?;
        let to = self.endpoint(self.arg(3)?)?;
        if let Some(to) = to.filter(|_| !socket.is_confined()) {
            security::may_reach(to)?;
        }
        let until = self.deadline(self.arg(5)?)?;
        let count = socket.send(self.thread, &data, to, until)?;
        self.write(self.arg(4)?, count as u32)?;
        Ok(Status::SUCCESS)
    }

    // (socket, data, size, options, *endpoint, *received, *timeout)
    fn receive_socket(&self) -> Result<Status> {
        let socket = self.socket()?;
        let mut data = alloc::vec![0; CHUNK.min(self.arg(2)? as u32 as usize)];
        let options = self.arg(3)? as u32;
        let peek = options & network::PEEK != 0;
        let until = self.deadline(self.arg(6)?)?;
        let received = socket.receive(self.thread, &mut data, peek, until)?;
        let count = received.count;
        self.process
            .space
            .lock()
            .write(self.arg(1)?, &data[..count])?;
        let from = self.arg(4)?;
        if from != 0 && options & network::DETAILS != 0 {
            let mut arrival = Arrival {
                from: received.from,
                length: received.control.len() as u32,
                ..Arrival::default()
            };
            arrival.control[..received.control.len()].copy_from_slice(&received.control);
            self.write(from, arrival)?;
        } else if from != 0 {
            self.write(from, received.from)?;
        }
        self.write(self.arg(5)?, count as u32)?;
        Ok(match received.is_cut {
            true => Status::BUFFER_OVERFLOW,
            false => Status::SUCCESS,
        })
    }

    // (socket)
    fn finish_socket(&self) -> Result<Status> {
        self.socket()?.finish()?;
        Ok(Status::SUCCESS)
    }

    // (socket, what, a number or *endpoint)
    fn set_socket(&self) -> Result<Status> {
        let (socket, value) = (self.socket()?, self.arg(2)?);
        match self.arg(1)? as u32 {
            network::ONLY_LONG => socket.set_only_long(value != 0)?,
            option @ (network::JOIN | network::LEAVE) => {
                let group = self.endpoint(value)?.ok_or(Status::INVALID_PARAMETER)?;
                socket.set_group(group.ip(), option == network::JOIN)?;
            }
            option => socket.set_option(option, value)?,
        }
        Ok(Status::SUCCESS)
    }

    // (socket, *information)
    fn query_socket(&self) -> Result<Status> {
        self.write(self.arg(1)?, self.socket()?.query()?)?;
        Ok(Status::SUCCESS)
    }
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Win32 attributes of a file.
fn attributes(entry: &fs::Entry) -> u32 {
    match entry.attributes as u32 {
        _ if entry.is_link() => {
            let folder = match entry.is_folder() {
                true => file::ATTRIBUTE_DIRECTORY,
                false => 0,
            };
            let own = entry.attributes & !(fs::LINK | fs::FOLDER_LINK);
            own as u32 | folder | file::ATTRIBUTE_REPARSE_POINT
        }
        0 => file::ATTRIBUTE_NORMAL,
        attributes => attributes,
    }
}

/// The NT path of something relative to an open folder.
fn inside(folder: &OpenFile, path: &str) -> Result<String> {
    let folder = folder.full_path()?;
    // The root already ends in a slash.
    let separator = match path.is_empty() || folder.ends_with('\\') {
        true => "",
        false => "\\",
    };
    Ok(alloc::format!(r"\??\{folder}{separator}{path}"))
}
