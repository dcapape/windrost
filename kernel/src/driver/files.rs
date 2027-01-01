//! The files, the devices and the events that the drivers open by their name (`Zw...`).

use super::dispatcher;
use super::io::{self, Opening};
use super::layout::{Header, IoStatusBlock, text};
use super::objects::{self, Kernel};
use crate::fs::{self, OpenFile, OpenOptions};
use crate::object::Object;
use crate::process::UserThread;
use crate::security::Token;
use crate::wait::Event;
use crate::{object, scheduler};
use alloc::string::String;
use alloc::sync::Arc;
use comun::nt::{
    FileBasicInformation, FileStandardInformation, Status, UnicodeString, file, integrity,
};

type Result<T = ()> = core::result::Result<T, Status>;

/// `OBJECT_ATTRIBUTES`.
#[repr(C)]
pub struct Attributes {
    size: u32,
    pub root: u64,
    pub name: *const UnicodeString,
    flags: u32,
    security: u64,
    quality: u64,
}

const _: () = assert!(size_of::<Attributes>() == 48);

/// Does something with the rights of the system, whoever has called the driver.
fn as_system<T>(action: impl FnOnce() -> T) -> T {
    struct Back(Arc<UserThread>, Option<Arc<Token>>);
    impl Drop for Back {
        fn drop(&mut self) {
            *self.0.token.lock() = self.1.take();
        }
    }
    let _back = scheduler::current_thread().map(|thread| {
        let before = thread.token.lock().replace(Token::new(integrity::SYSTEM));
        Back(thread, before)
    });
    action()
}

fn done(result: Result) -> Status {
    result.map_or_else(|error| error, |()| Status::SUCCESS)
}

/// As the kernel writes the paths of the files.
fn file_path(path: &str) -> String {
    let after = |start: &str| {
        let own = path.get(..start.len())?;
        own.eq_ignore_ascii_case(start)
            .then(|| &path[start.len()..])
    };
    match after(r"\SystemRoot\") {
        Some(rest) => alloc::format!(r"\??\C:\Windows\{rest}"),
        None => match after(r"\DosDevices\") {
            Some(rest) => alloc::format!(r"\??\{rest}"),
            None => path.into(),
        },
    }
}

unsafe fn finish(io_status: *mut IoStatusBlock, status: Status, information: u64) {
    if !io_status.is_null() {
        unsafe {
            io_status.write(IoStatusBlock {
                status,
                reserved: 0,
                information,
            });
        }
    }
}

pub unsafe extern "win64" fn create_file(
    handle: *mut u64,
    access: u32,
    attributes: *const Attributes,
    io_status: *mut IoStatusBlock,
    _allocation: *const i64,
    file_attributes: u32,
    share: u32,
    disposition: u32,
    options: u32,
    _extended: u64,
    _extended_size: u32,
) -> Status {
    let create = || {
        let (root, name) = unsafe { ((*attributes).root, text((*attributes).name)) };
        let path = match root {
            0 => name,
            root => match objects::get(root)? {
                Kernel::File(folder) => {
                    alloc::format!(r"\??\{}\{name}", folder.full_path()?)
                }
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        let how = Opening {
            access,
            attributes: file_attributes,
            share,
            disposition,
            options,
        };
        if let Some(opened) = as_system(|| io::open(&path, &how)) {
            let (device, information) = opened?;
            return Ok((Kernel::Device(device), information));
        }
        let options = OpenOptions {
            access,
            attributes: file_attributes,
            share,
            disposition,
            options: options & !OpenOptions::FOR_RUNNING,
        };
        let path = file_path(&path);
        if !path.starts_with(r"\??\") {
            return Err(Status::OBJECT_PATH_NOT_FOUND);
        }
        let (opened, information) = as_system(|| fs::open(&path, &options))?;
        Ok((Kernel::File(Arc::new(opened)), information))
    };
    match create() {
        Ok((object, information)) => unsafe {
            *handle = objects::open(object);
            finish(io_status, Status::SUCCESS, information);
            Status::SUCCESS
        },
        Err(error) => {
            unsafe { finish(io_status, error, 0) };
            error
        }
    }
}

pub unsafe extern "win64" fn open_file(
    handle: *mut u64,
    access: u32,
    attributes: *const Attributes,
    io_status: *mut IoStatusBlock,
    share: u32,
    options: u32,
) -> Status {
    let none = core::ptr::null();
    unsafe {
        create_file(
            handle,
            access,
            attributes,
            io_status,
            none,
            0,
            share,
            file::OPEN,
            options,
            0,
            0,
        )
    }
}

/// A file of the kernel, or one that a program has given.
fn opened(handle: u64) -> Result<Arc<OpenFile>> {
    if objects::is_kernel(handle) {
        return match objects::get(handle)? {
            Kernel::File(file) => Ok(file),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        };
    }
    match objects::of_program(handle, 0)? {
        Object::File(file) => Ok(file),
        _ => Err(Status::OBJECT_TYPE_MISMATCH),
    }
}

fn event_of(handle: u64) -> Result<Option<Arc<Event>>> {
    if handle == 0 {
        return Ok(None);
    }
    if objects::is_kernel(handle) {
        return match objects::get(handle)? {
            Kernel::Event(event) => Ok(Some(event)),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        };
    }
    match objects::of_program(handle, 0)? {
        Object::Event(event) => Ok(Some(event)),
        _ => Err(Status::OBJECT_TYPE_MISMATCH),
    }
}

/// Ends an operation, which is always done before returning.
unsafe fn conclude(event: u64, io_status: *mut IoStatusBlock, result: Result<u64>) -> Status {
    let event = match event_of(event) {
        Ok(event) => event,
        Err(error) => return error,
    };
    let (status, information) = match result {
        Ok(information) => (Status::SUCCESS, information),
        Err(error) => (error, 0),
    };
    unsafe { finish(io_status, status, information) };
    if let Some(event) = event {
        event.set(true);
    }
    status
}

unsafe fn place(file: &OpenFile, offset: *const i64) -> Result<u64> {
    match unsafe { offset.as_ref() } {
        None | Some(&file::AT_CURRENT_POSITION) => Ok(*file.position.lock()),
        Some(&offset) => u64::try_from(offset).map_err(|_| Status::INVALID_PARAMETER),
    }
}

pub unsafe extern "win64" fn read_file(
    handle: u64,
    event: u64,
    _routine: u64,
    _context: u64,
    io_status: *mut IoStatusBlock,
    buffer: *mut u8,
    length: u32,
    offset: *const i64,
    _key: *const u32,
) -> Status {
    let read = || {
        let file = opened(handle)?;
        let start = unsafe { place(&file, offset)? };
        let mut data = alloc::vec![0; (length as usize).min(CHUNK)];
        let mut done = 0;
        while done < length as usize {
            let part = (length as usize - done).min(data.len());
            let count = file.read(start + done as u64, &mut data[..part])?;
            unsafe { super::leaf::driver_move(buffer.add(done), data.as_ptr(), count) };
            done += count;
            if count < part {
                break;
            }
        }
        if done == 0 && length > 0 {
            return Err(Status::END_OF_FILE);
        }
        *file.position.lock() = start + done as u64;
        Ok(done as u64)
    };
    unsafe { conclude(event, io_status, read()) }
}

const CHUNK: usize = 64 * 1024;

pub unsafe extern "win64" fn write_file(
    handle: u64,
    event: u64,
    _routine: u64,
    _context: u64,
    io_status: *mut IoStatusBlock,
    buffer: *const u8,
    length: u32,
    offset: *const i64,
    _key: *const u32,
) -> Status {
    let write = || {
        let file = opened(handle)?;
        let mut at = match unsafe { offset.as_ref() } {
            Some(&file::AT_END) => None,
            _ => Some(unsafe { place(&file, offset)? }),
        };
        let mut done = 0;
        while done < length as usize {
            let mut data = alloc::vec![0; (length as usize - done).min(CHUNK)];
            unsafe {
                super::leaf::driver_move(data.as_mut_ptr(), buffer.add(done), data.len());
            }
            let start = file.write(at, &data)?;
            crate::section::written(&file, start, &data);
            done += data.len();
            at = Some(start + data.len() as u64);
        }
        if let Some(at) = at {
            *file.position.lock() = at;
        }
        Ok(done as u64)
    };
    unsafe { conclude(event, io_status, write()) }
}

pub unsafe extern "win64" fn flush_file(handle: u64, io_status: *mut IoStatusBlock) -> Status {
    let result = opened(handle).and_then(|file| file.flush());
    unsafe { conclude(0, io_status, result.map(|()| 0)) }
}

pub unsafe extern "win64" fn query_file(
    handle: u64,
    io_status: *mut IoStatusBlock,
    target: *mut u8,
    size: u32,
    class: u32,
) -> Status {
    unsafe fn give<T>(target: *mut u8, size: u32, value: T) -> Result<u64> {
        if (size as usize) < size_of::<T>() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        unsafe { target.cast::<T>().write_unaligned(value) };
        Ok(size_of::<T>() as u64)
    }
    let query = || {
        let file = opened(handle)?;
        let entry = file.entry()?;
        match class {
            file::BASIC_INFORMATION => {
                let data = FileBasicInformation {
                    creation_time: entry.created,
                    last_access_time: entry.modified,
                    last_write_time: entry.modified,
                    change_time: entry.modified,
                    attributes: entry.attributes as u32,
                    reserved: 0,
                };
                unsafe { give(target, size, data) }
            }
            file::STANDARD_INFORMATION => {
                let data = FileStandardInformation {
                    allocation_size: entry.length().next_multiple_of(512) as i64,
                    end_of_file: entry.length() as i64,
                    links: file.names()?,
                    delete_pending: file.is_delete_pending()? as u8,
                    directory: entry.is_folder() as u8,
                    reserved: 0,
                };
                unsafe { give(target, size, data) }
            }
            file::POSITION_INFORMATION => {
                let position = *file.position.lock();
                unsafe { give(target, size, position) }
            }
            _ => Err(Status::INVALID_INFO_CLASS),
        }
    };
    unsafe { conclude(0, io_status, query()) }
}

pub unsafe extern "win64" fn set_file(
    handle: u64,
    io_status: *mut IoStatusBlock,
    source: *const u8,
    size: u32,
    class: u32,
) -> Status {
    unsafe fn take<T>(source: *const u8, size: u32) -> Result<T> {
        if (size as usize) < size_of::<T>() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        Ok(unsafe { source.cast::<T>().read_unaligned() })
    }
    let position = || {
        let value: i64 = unsafe { take(source, size)? };
        u64::try_from(value).map_err(|_| Status::INVALID_PARAMETER)
    };
    let set = || {
        let file = opened(handle)?;
        match class {
            file::BASIC_INFORMATION => {
                let new: FileBasicInformation = unsafe { take(source, size)? };
                file.set_basic(new.attributes, new.creation_time, new.last_write_time)?;
            }
            file::DISPOSITION_INFORMATION => {
                let delete: u8 = unsafe { take(source, size)? };
                file.set_delete(delete != 0)?;
            }
            file::POSITION_INFORMATION => *file.position.lock() = position()?,
            file::END_OF_FILE_INFORMATION => {
                let new = u32::try_from(position()?).map_err(|_| Status::DISK_FULL)?;
                if crate::section::is_mapped(&file) && (new as u64) < file.entry()?.size as u64 {
                    return Err(Status::USER_MAPPED_FILE);
                }
                file.set_size(new.into())?;
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        }
        Ok(0)
    };
    unsafe { conclude(0, io_status, set()) }
}

pub unsafe extern "win64" fn delete_file(attributes: *const Attributes) -> Status {
    let mut handle = 0;
    let options = file::DELETE_ON_CLOSE | file::SYNCHRONOUS | file::NON_DIRECTORY_FILE;
    let access = file::DELETE | file::SYNCHRONIZE;
    let share = file::SHARE_READ | file::SHARE_WRITE | file::SHARE_DELETE;
    let none = core::ptr::null_mut();
    let status = unsafe { open_file(&mut handle, access, attributes, none, share, options) };
    if status.is_success() {
        objects::close(handle);
    }
    status
}

pub unsafe extern "win64" fn control_file(
    handle: u64,
    event: u64,
    _routine: u64,
    _context: u64,
    io_status: *mut IoStatusBlock,
    code: u32,
    input: *const u8,
    input_size: u32,
    output: *mut u8,
    output_size: u32,
) -> Status {
    let control = || {
        let device = match objects::is_kernel(handle) {
            true => match objects::get(handle)? {
                Kernel::Device(device) => device,
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
            false => match objects::of_program(handle, 0)? {
                Object::Device(device) => device,
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        let input = match input_size {
            0 => &[][..],
            size => unsafe { core::slice::from_raw_parts(input, size as usize) },
        };
        let output = match output_size {
            0 => &mut [][..],
            size => unsafe { core::slice::from_raw_parts_mut(output, size as usize) },
        };
        device.file().control_from_kernel(code, input, output)
    };
    unsafe { conclude(event, io_status, control()) }
}

/// An event with a name is that of the programs, if it is in their folder.
unsafe fn event_name(attributes: *const Attributes) -> Option<String> {
    unsafe {
        if attributes.is_null() || (*attributes).name.is_null() {
            return None;
        }
        let name = text((*attributes).name);
        let own = name.strip_prefix(r"\BaseNamedObjects\").map(String::from);
        Some(own.unwrap_or(name)).filter(|name| !name.is_empty())
    }
}

pub unsafe extern "win64" fn create_event(
    handle: *mut u64,
    _access: u32,
    attributes: *const Attributes,
    kind: u32,
    signaled: u8,
) -> Status {
    let new = Object::Event(Arc::new(Event::new(kind == 0, signaled != 0)));
    let found = match unsafe { event_name(attributes) } {
        None => Ok((new, false)),
        Some(name) => as_system(|| object::name(name, new)),
    };
    match found {
        Ok((Object::Event(event), existed)) => {
            unsafe { *handle = objects::open(Kernel::Event(event)) };
            match existed {
                true => Status::OBJECT_NAME_EXISTS,
                false => Status::SUCCESS,
            }
        }
        Ok(_) => Status::OBJECT_TYPE_MISMATCH,
        Err(error) => error,
    }
}

/// `IoCreateNotificationEvent`: the event itself, and how to close it. Those with which Windows says
/// that memory is short are of the kernel, and here it is never said, as in `kernel32`.
pub unsafe extern "win64" fn create_notification(
    name: *const UnicodeString,
    handle: *mut u64,
) -> u64 {
    const NOTIFICATION: u32 = 0;
    const EVERYTHING: u32 = 0x1F_0003;
    unsafe {
        let attributes = Attributes {
            name: name.cast_mut(),
            ..core::mem::zeroed()
        };
        let is_short = text(name).starts_with(r"\KernelObjects\Low");
        let signaled = u8::from(!is_short);
        let status = create_event(handle, EVERYTHING, &attributes, NOTIFICATION, signaled);
        if !status.is_success() {
            return 0;
        }
        let mut event = 0;
        let none = core::ptr::null_mut();
        let status = objects::reference_by_handle(*handle, EVERYTHING, 0, 0, &mut event, none);
        if !status.is_success() {
            objects::close(*handle);
            return 0;
        }
        // Whoever has the handle open keeps it, as in Windows.
        objects::dereference(event);
        event
    }
}

pub unsafe extern "win64" fn open_event(
    handle: *mut u64,
    _access: u32,
    attributes: *const Attributes,
) -> Status {
    let Some(name) = (unsafe { event_name(attributes) }) else {
        return Status::OBJECT_NAME_INVALID;
    };
    match object::find(&name, comun::nt::object::EVENT) {
        Ok((Object::Event(event), _)) => {
            unsafe { *handle = objects::open(Kernel::Event(event)) };
            Status::SUCCESS
        }
        Ok(_) => Status::OBJECT_TYPE_MISMATCH,
        Err(error) => error,
    }
}

unsafe fn change_event(handle: u64, before: *mut i32, new: bool) -> Status {
    done(event_of(handle).and_then(|event| {
        let was = event.ok_or(Status::INVALID_HANDLE)?.set(new);
        if !before.is_null() {
            unsafe { *before = was as i32 };
        }
        Ok(())
    }))
}

pub unsafe extern "win64" fn set_event(handle: u64, before: *mut i32) -> Status {
    unsafe { change_event(handle, before, true) }
}

pub unsafe extern "win64" fn reset_event(handle: u64, before: *mut i32) -> Status {
    unsafe { change_event(handle, before, false) }
}

pub extern "win64" fn clear_event(handle: u64) -> Status {
    unsafe { change_event(handle, core::ptr::null_mut(), false) }
}

pub unsafe extern "win64" fn wait_for_object(
    handle: u64,
    _alertable: u8,
    timeout: *const i64,
) -> Status {
    let mut object = 0;
    let status = unsafe {
        objects::reference_by_handle(handle, 0, 0, 0, &mut object, core::ptr::null_mut())
    };
    if !status.is_success() {
        return status;
    }
    unsafe {
        let status = match objects::is_waitable(object) {
            true => dispatcher::wait(
                &[object as *mut Header],
                false,
                false,
                dispatcher::limit(timeout),
            ),
            false => Status::OBJECT_TYPE_MISMATCH,
        };
        objects::dereference(object);
        status
    }
}

pub unsafe extern "win64" fn load_driver(name: *const UnicodeString) -> Status {
    done(super::load(&unsafe { text(name) }))
}

pub unsafe extern "win64" fn unload_driver(name: *const UnicodeString) -> Status {
    done(super::unload(&unsafe { text(name) }))
}
