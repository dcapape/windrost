//! The calls that deal with pipes.

use super::*;
use comun::nt::link;
use comun::nt::pipe::{self as nt_pipe, WAIT_NAME};

/// Name of the pipe in a path. Empty if it is the folder of all of them.
pub fn name(path: &str) -> Option<&str> {
    let after = |start: &str| {
        let head = path.get(..start.len())?;
        head.eq_ignore_ascii_case(start)
            .then(|| &path[start.len()..])
    };
    after(nt_pipe::FOLDER).or_else(|| after(r"\??\pipe\"))
}

/// Reserves space for what a program sends, which may ask for too much.
fn buffer(size: usize) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    data.try_reserve_exact(size)
        .map_err(|_| Status::NO_MEMORY)?;
    data.resize(size, 0);
    Ok(data)
}

impl Call<'_> {
    pub fn read_bytes(&self, address: u64, size: usize) -> Result<Vec<u8>> {
        let mut data = buffer(size)?;
        self.process.space.lock().read(address, &mut data)?;
        Ok(data)
    }

    /// What can be done with an end, according to the second argument of the call.
    pub fn pipe_access(&self, options: u64) -> Result<Access> {
        let access = self.arg(1)? as u32;
        let any = |rights: u32| access & (rights | file::GENERIC_ALL) != 0;
        Ok(Access {
            reads: any(file::GENERIC_READ | file::READ_DATA),
            writes: any(file::GENERIC_WRITE | file::WRITE_DATA),
            looks: any(file::GENERIC_READ | file::READ_ATTRIBUTES),
            changes: any(file::GENERIC_WRITE | file::WRITE_ATTRIBUTES),
            asynchronous: options as u32 & file::SYNCHRONOUS_ANY == 0,
        })
    }

    /// What `NtCreateFile` opens with the name of a pipe.
    pub fn open_pipe(&self, name: &str) -> Result<Object> {
        if name.is_empty() {
            return Ok(Object::PipeFolder);
        }
        let access = self.pipe_access(self.arg(8)?)?;
        let end = pipe::open(name, access, self.arg(7)? as u32, self.process.id)?;
        Ok(Object::Pipe(Arc::new(end)))
    }

    // Specific to windrost: (*read, *write, inheritable)
    pub fn create_pipe(&self) -> Result<Status> {
        let attributes = match self.arg(2)? {
            0 => 0,
            _ => nt::object::INHERIT,
        };
        let (reader, writer) = pipe::anonymous(self.process.id)?;
        self.insert(self.arg(0)?, Object::Pipe(Arc::new(reader)), attributes)?;
        self.insert(self.arg(1)?, Object::Pipe(Arc::new(writer)), attributes)?;
        Ok(Status::SUCCESS)
    }

    // NtCreateNamedPipeFile(*handle, access, *attributes, *status, share, disposition, options,
    // messages, read messages, do not wait, instances, input space, output space, *timeout)
    pub fn create_named_pipe(&self) -> Result<Status> {
        const UNITS_PER_MS: u64 = 10_000;
        const DEFAULT_TIMEOUT: u64 = 50;
        let attributes: ObjectAttributes = self.read(self.arg(2)?)?;
        let path = self.read_string(attributes.object_name as u64)?;
        let name = match attributes.root_directory {
            0 => name(&path).ok_or(Status::OBJECT_NAME_INVALID)?,
            folder => match self.process.handles.lock().get(folder)? {
                Object::PipeFolder => &path,
                _ => return Err(Status::OBJECT_TYPE_MISMATCH),
            },
        };
        let flag = |index| Ok(self.arg(index)? as u32 != 0);
        let creation = pipe::Creation {
            access: self.pipe_access(self.arg(6)?)?,
            configuration: match self.arg(4)? as u32 & (file::SHARE_READ | file::SHARE_WRITE) {
                file::SHARE_READ => nt_pipe::OUTBOUND,
                file::SHARE_WRITE => nt_pipe::INBOUND,
                0 => return Err(Status::INVALID_PARAMETER),
                _ => nt_pipe::DUPLEX,
            },
            first: self.arg(5)? as u32 == file::CREATE,
            messages: flag(7)?,
            by_message: flag(8)?,
            no_wait: flag(9)?,
            maximum: self.arg(10)? as u32,
            incoming: self.arg(11)? as u32,
            outgoing: self.arg(12)? as u32,
            timeout: match self.arg(13)? {
                0 => DEFAULT_TIMEOUT,
                address => self.read::<i64>(address)?.unsigned_abs() / UNITS_PER_MS,
            },
            process: self.process.id,
        };
        let end = match name.is_empty() {
            true => pipe::listen(&creation)?,
            false => pipe::create(name, &creation)?,
        };
        let object = Object::Pipe(Arc::new(end));
        self.insert(self.arg(0)?, object, attributes.attributes)?;
        self.finish_io(self.arg(3)?, file::CREATED)
    }

    /// Does one of the operations that can wait, with the first arguments of `NtReadFile`.
    pub fn operate_pipe(
        &self,
        pipe: &PipeEnd,
        operation: Operation,
        buffer: u64,
    ) -> Result<Status> {
        if pipe.is_asynchronous() {
            return pipe.start(self.completion(Some(&pipe.link))?, buffer, operation);
        }
        let outcome = pipe.run(self.thread, operation)?;
        if !outcome.data.is_empty() {
            self.process.space.lock().write(buffer, &outcome.data)?;
            self.process.io.add_read(outcome.count as u64);
        }
        self.completion(None)?
            .finish(outcome.status, outcome.count as u64)?;
        Ok(outcome.status)
    }

    pub fn write_pipe(&self, pipe: &PipeEnd) -> Result<Status> {
        let (from, length) = (self.arg(5)?, self.arg(6)? as u32 as usize);
        self.process.io.add_write(length as u64);
        if pipe.is_asynchronous() || pipe.wants_whole_writes() || length <= CHUNK {
            let data = self.read_bytes(from, length)?;
            return self.operate_pipe(pipe, Operation::Write(data), 0);
        }
        // Loose bytes can be passed little by little.
        let mut done = 0;
        while done < length {
            let data = self.read_bytes(from + done as u64, CHUNK.min(length - done))?;
            done += pipe.run(self.thread, Operation::Write(data))?.count;
        }
        self.complete_io(None, self.arg(4)?, done as u64)
    }

    // NtFsControlFile(file, event, routine, context, *status, command, data, size, response, size)
    pub fn control_file(&self) -> Result<Status> {
        let object = self.object(0)?;
        if let Some(result) = self.control_volume(&object) {
            return result;
        }
        let order = self.arg(5)? as u32;
        let (input, input_size) = (self.arg(6)?, self.arg(7)? as u32 as usize);
        let (output, output_size) = (self.arg(8)?, self.arg(9)? as u32 as usize);
        let pipe = match &object {
            Object::Pipe(pipe) => pipe,
            Object::File(opened) if order == link::GET => {
                let data = opened.link_data()?;
                if data.len() > output_size {
                    return Err(Status::BUFFER_OVERFLOW);
                }
                self.process.space.lock().write(output, &data)?;
                return self.finish_io(self.arg(4)?, data.len() as u64);
            }
            Object::File(opened) if order == link::SET => {
                if input_size > link::MAX_SIZE {
                    return Err(Status::REPARSE_DATA_INVALID);
                }
                opened.set_link(&self.read_bytes(input, input_size)?)?;
                return self.finish_io(self.arg(4)?, 0);
            }
            Object::PipeFolder if order == nt_pipe::WAIT => {
                return self.wait_for_pipe(input, input_size);
            }
            Object::Image(_) | Object::Port(_) | Object::Event(_) => {
                return Err(Status::OBJECT_TYPE_MISMATCH);
            }
            _ => return Err(Status::INVALID_DEVICE_REQUEST),
        };
        match order {
            nt_pipe::LISTEN => self.operate_pipe(pipe, Operation::Listen, 0),
            nt_pipe::TRANSCEIVE => {
                let data = self.read_bytes(input, input_size)?;
                self.operate_pipe(pipe, Operation::Transact(data, output_size), output)
            }
            nt_pipe::DISCONNECT => {
                pipe.disconnect()?;
                self.finish_io(self.arg(4)?, 0)
            }
            nt_pipe::PEEK => {
                let room = output_size.checked_sub(size_of::<PipePeek>());
                let peek = pipe.peek(room.ok_or(Status::INFO_LENGTH_MISMATCH)?)?;
                let header = PipePeek {
                    state: nt_pipe::CONNECTED,
                    available: peek.available as u32,
                    messages: 0,
                    message: peek.message as u32,
                };
                let answer = [bytes_of(&header), &peek.data].concat();
                self.process.space.lock().write(output, &answer)?;
                self.finish_io(self.arg(4)?, answer.len() as u64)
            }
            _ => Err(Status::INVALID_DEVICE_REQUEST),
        }
    }

    fn wait_for_pipe(&self, input: u64, size: usize) -> Result<Status> {
        const MAXIMUM: usize = 0x1_0000;
        let length = size.checked_sub(WAIT_NAME);
        let length = length.ok_or(Status::INVALID_PARAMETER)?;
        let request: PipeWait = self.read(input)?;
        if request.name_length as usize > length.min(MAXIMUM) {
            return Err(Status::INVALID_PARAMETER);
        }
        let name = self.read_bytes(input + WAIT_NAME as u64, request.name_length as usize)?;
        let units = name.as_chunks().0.iter();
        let units: Vec<u16> = units.map(|&pair| u16::from_le_bytes(pair)).collect();
        // The timeout is the first thing in the request.
        let until = match request.has_timeout {
            0 => None,
            _ => self.deadline(input)?,
        };
        pipe::wait(self.thread, &String::from_utf16_lossy(&units), until)?;
        self.finish_io(self.arg(4)?, 0)
    }

    // The arguments of these two are those of `NtQueryInformationFile`.

    pub fn query_pipe(&self, pipe: &PipeEnd) -> Result<Status> {
        match self.arg(4)? as u32 {
            file::PIPE_INFORMATION => {
                let (by_message, no_wait) = pipe.mode()?;
                self.answer([by_message as u32, no_wait as u32])
            }
            file::PIPE_LOCAL_INFORMATION => self.answer(pipe.information()?),
            file::PIPE_PROCESSES => {
                let (client, server) = pipe.processes();
                self.answer([client.unwrap_or(0), server])
            }
            file::BASIC_INFORMATION => self.answer(FileBasicInformation {
                creation_time: 0,
                last_access_time: 0,
                last_write_time: 0,
                change_time: 0,
                attributes: file::ATTRIBUTE_NORMAL,
                reserved: 0,
            }),
            file::STANDARD_INFORMATION => {
                let information = pipe.information()?;
                self.answer(FileStandardInformation {
                    allocation_size: information.incoming as i64 + information.outgoing as i64,
                    end_of_file: information.available as i64,
                    links: 1,
                    delete_pending: 0,
                    directory: 0,
                    reserved: 0,
                })
            }
            file::IDENTITY_INFORMATION => self.answer(&raw const *pipe as u64),
            file::POSITION_INFORMATION => Err(Status::INVALID_PARAMETER),
            _ => Err(Status::INVALID_INFO_CLASS),
        }
    }

    pub fn set_pipe(&self, pipe: &PipeEnd) -> Result<Status> {
        match self.arg(4)? as u32 {
            file::PIPE_INFORMATION => {
                let [read, wait]: [u32; 2] = self.question()?;
                if read > 1 || wait > 1 {
                    return Err(Status::INVALID_PARAMETER);
                }
                pipe.set_mode(read != 0, wait != 0)?;
            }
            _ => return Err(Status::INVALID_PARAMETER),
        }
        self.finish_io(self.arg(1)?, 0)
    }
}
