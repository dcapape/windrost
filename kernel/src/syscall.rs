//! Llamadas al sistema. Siguen el convenio de NT: el número en RAX, los cuatro
//! primeros argumentos en R10, RDX, R8 y R9, y los demás en la pila.

use crate::arch::interrupts::TrapFrame;
use crate::console;
use crate::fs::{self, OpenFile, OpenOptions};
use crate::memory::user::bytes_of;
use crate::object::Object;
use crate::pe::Image;
use crate::process::Process;
use crate::{scheduler, time};
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use comun::nt::{
    CURRENT_PROCESS, DeviceInformation, FileBasicInformation, FileDirectoryInformation,
    FileStandardInformation, IoStatus, ObjectAttributes, Status, UnicodeString, file, memory,
    syscall,
};

/// Trozo máximo que se copia de una vez entre el proceso y el núcleo.
const CHUNK: usize = 64 * 1024;

type Result<T = ()> = core::result::Result<T, Status>;

struct Call<'a> {
    process: &'a Process,
    frame: &'a TrapFrame,
}

pub fn dispatch(frame: &mut TrapFrame) {
    let finished = {
        let process = scheduler::current_process().expect("un hilo de usuario tiene proceso");
        let call = Call {
            process: &process,
            frame,
        };
        let status = call.run().unwrap_or_else(|error| error);
        frame.rax = status.0 as u64;
        process.is_finished()
    };
    // Aquí ya no queda nada por liberar en la pila de este hilo.
    if finished {
        scheduler::exit();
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
            syscall::QUERY_VOLUME_INFORMATION_FILE => self.query_volume(),
            syscall::CREATE_SECTION => self.create_section(),
            syscall::MAP_VIEW_OF_SECTION => self.map_view(),
            syscall::UNMAP_VIEW_OF_SECTION => self.unmap_view(),
            syscall::DELAY_EXECUTION => self.delay(),
            syscall::YIELD_EXECUTION => {
                scheduler::yield_now();
                Ok(Status::SUCCESS)
            }
            syscall::QUERY_SYSTEM_TIME => self.system_time(),
            syscall::QUERY_PERFORMANCE_COUNTER => self.performance_counter(),
            syscall::CLOSE => self.close(),
            syscall::ALLOCATE_VIRTUAL_MEMORY => self.allocate_memory(),
            syscall::FREE_VIRTUAL_MEMORY => self.free_memory(),
            syscall::PROTECT_VIRTUAL_MEMORY => self.protect_memory(),
            _ => Err(Status::INVALID_SYSTEM_SERVICE),
        }
    }

    /// Argumento número `index`, empezando en cero.
    fn arg(&self, index: u64) -> Result<u64> {
        Ok(match index {
            0 => self.frame.r10,
            1 => self.frame.rdx,
            2 => self.frame.r8,
            3 => self.frame.r9,
            // Encima de la dirección de vuelta y de los 32 bytes que el convenio
            // de Windows reserva para los cuatro primeros.
            _ => self.read(self.frame.rsp + 8 + 8 * index)?,
        })
    }

    fn read<T: Copy>(&self, address: u64) -> Result<T> {
        // SAFETY: solo se usa con enteros y estructuras de enteros y punteros.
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

    /// Los argumentos de proceso solo admiten, por ahora, el actual.
    fn check_process(&self, index: u64) -> Result {
        match self.arg(index)? {
            CURRENT_PROCESS => Ok(()),
            _ => Err(Status::INVALID_HANDLE),
        }
    }

    fn object(&self, index: u64) -> Result<Object> {
        self.process.handles.lock().get(self.arg(index)?)
    }

    fn terminate_process(&self) -> Result<Status> {
        // En NT, un identificador nulo también es el proceso actual.
        if self.arg(0)? != 0 {
            self.check_process(0)?;
        }
        self.process.finish(Status(self.arg(1)? as u32));
        Ok(Status::SUCCESS)
    }

    fn display_string(&self) -> Result<Status> {
        console::write(&self.read_string(self.arg(0)?)?);
        Ok(Status::SUCCESS)
    }

    fn close(&self) -> Result<Status> {
        let object = self.process.handles.lock().remove(self.arg(0)?);
        object.map(|_| Status::SUCCESS)
    }

    fn file(&self, index: u64) -> Result<Arc<OpenFile>> {
        match self.object(index)? {
            Object::File(opened) => Ok(opened),
            _ => Err(Status::OBJECT_TYPE_MISMATCH),
        }
    }

    // NtCreateFile(*archivo, acceso, *atributos, *estado, *reserva, atributos del
    // archivo, compartir, disposición, opciones, *extendidos, tamaño)
    fn create_file(&self) -> Result<Status> {
        let (handle_at, io_status) = (self.arg(0)?, self.arg(3)?);
        let attributes: ObjectAttributes = self.read(self.arg(2)?)?;
        if attributes.root_directory != 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        let path = self.read_string(attributes.object_name as u64)?;
        let is_console = [r"\??\CONIN$", r"\??\CONOUT$"]
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&path));
        let (object, information) = if is_console {
            (Object::Console, file::OPENED)
        } else {
            let options = OpenOptions {
                access: self.arg(1)? as u32,
                attributes: self.arg(5)? as u32,
                share: self.arg(6)? as u32,
                disposition: self.arg(7)? as u32,
                options: self.arg(8)? as u32,
            };
            let (opened, information) = fs::open(&path, &options)?;
            (Object::File(Arc::new(opened)), information)
        };
        self.insert(handle_at, object)?;
        self.finish_io(io_status, information)
    }

    /// Da un identificador al objeto y lo escribe en el proceso.
    fn insert(&self, handle_at: u64, object: Object) -> Result {
        let handle = self.process.handles.lock().insert(object);
        self.write(handle_at, handle).inspect_err(|_| {
            // Nadie llegaría a conocer el identificador.
            let _ = self.process.handles.lock().remove(handle);
        })
    }

    /// Posición pedida al leer o escribir: `None` es la actual del archivo.
    fn offset(&self) -> Result<Option<i64>> {
        match self.arg(7)? {
            0 => Ok(None),
            address => {
                let offset: i64 = self.read(address)?;
                Ok((offset != file::AT_CURRENT_POSITION).then_some(offset))
            }
        }
    }

    // NtWriteFile(archivo, evento, rutina, contexto, estado, datos, tamaño, posición, clave)
    fn write_file(&self) -> Result<Status> {
        let object = self.object(0)?;
        let (io_status, buffer, length) = (self.arg(4)?, self.arg(5)?, self.arg(6)? as u32);
        let requested = self.offset()?;
        let mut done = 0;
        while done < length as u64 {
            let mut chunk: Vec<u8> = alloc::vec![0; CHUNK.min((length as u64 - done) as usize)];
            self.process.space.lock().read(buffer + done, &mut chunk)?;
            match &object {
                Object::Console => console::write(&String::from_utf8_lossy(&chunk)),
                Object::File(opened) => {
                    let mut position = opened.position.lock();
                    let at = match requested {
                        Some(file::AT_END) => None,
                        Some(offset) if offset >= 0 && done == 0 => Some(offset as u64),
                        Some(offset) if offset < 0 => return Err(Status::INVALID_PARAMETER),
                        _ => Some(*position),
                    };
                    *position = opened.write(at, &chunk)? + chunk.len() as u64;
                }
                Object::Image(_) => return Err(Status::OBJECT_TYPE_MISMATCH),
            }
            done += chunk.len() as u64;
        }
        self.finish_io(io_status, done)
    }

    // NtReadFile: los mismos argumentos que NtWriteFile.
    fn read_file(&self) -> Result<Status> {
        let object = self.object(0)?;
        let (io_status, buffer, length) = (self.arg(4)?, self.arg(5)?, self.arg(6)? as u32);
        let opened = match object {
            Object::File(opened) => opened,
            // Todavía no hay controlador de teclado: la entrada está vacía.
            Object::Console => return Err(Status::END_OF_FILE),
            Object::Image(_) => return Err(Status::OBJECT_TYPE_MISMATCH),
        };
        let mut position = opened.position.lock();
        let start = match self.offset()? {
            None => *position,
            Some(offset) => u64::try_from(offset).map_err(|_| Status::INVALID_PARAMETER)?,
        };
        let mut done = 0;
        while done < length as u64 {
            let mut chunk = alloc::vec![0; CHUNK.min((length as u64 - done) as usize)];
            let count = opened.read(start + done, &mut chunk)?;
            self.process
                .space
                .lock()
                .write(buffer + done, &chunk[..count])?;
            done += count as u64;
            if count < chunk.len() {
                break;
            }
        }
        if done == 0 && length > 0 {
            return Err(Status::END_OF_FILE);
        }
        *position = start + done;
        self.finish_io(io_status, done)
    }

    // NtQueryInformationFile(archivo, estado, datos, tamaño, clase)
    fn query_file(&self) -> Result<Status> {
        let opened = self.file(0)?;
        let entry = opened.entry()?;
        match self.arg(4)? as u32 {
            file::BASIC_INFORMATION => self.answer(FileBasicInformation {
                creation_time: entry.created,
                last_access_time: entry.modified,
                last_write_time: entry.modified,
                change_time: entry.modified,
                attributes: attributes(&entry),
                reserved: 0,
            }),
            file::STANDARD_INFORMATION => self.answer(FileStandardInformation {
                allocation_size: entry.size.next_multiple_of(512) as i64,
                end_of_file: entry.size as i64,
                links: 1,
                delete_pending: opened.is_delete_pending()? as u8,
                directory: entry.is_directory() as u8,
                reserved: 0,
            }),
            file::POSITION_INFORMATION => {
                let position = *opened.position.lock();
                self.answer(position)
            }
            _ => Err(Status::INVALID_INFO_CLASS),
        }
    }

    /// Escribe el resultado de una consulta con los argumentos de
    /// `NtQueryInformationFile`.
    fn answer<T: Copy>(&self, value: T) -> Result<Status> {
        if (self.arg(3)? as u32 as usize) < size_of::<T>() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.write(self.arg(2)?, value)?;
        self.finish_io(self.arg(1)?, size_of::<T>() as u64)
    }

    /// Lee los datos de `NtSetInformationFile`.
    fn question<T: Copy>(&self) -> Result<T> {
        if (self.arg(3)? as u32 as usize) < size_of::<T>() {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        self.read(self.arg(2)?)
    }

    // NtSetInformationFile(archivo, estado, datos, tamaño, clase)
    fn set_file(&self) -> Result<Status> {
        let opened = self.file(0)?;
        let not_negative = |value: i64| u64::try_from(value).map_err(|_| Status::INVALID_PARAMETER);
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
                opened.set_size(not_negative(self.question()?)?)?;
            }
            _ => return Err(Status::INVALID_INFO_CLASS),
        }
        self.finish_io(self.arg(1)?, 0)
    }

    // NtQueryDirectoryFile(archivo, evento, rutina, contexto, estado, datos,
    // tamaño, clase, una sola, *patrón, reiniciar)
    fn query_directory(&self) -> Result<Status> {
        const MAX_NAME_BYTES: usize = 255 * 2;
        let opened = self.file(0)?;
        let (io_status, buffer, length) = (self.arg(4)?, self.arg(5)?, self.arg(6)? as u32);
        if self.arg(7)? as u32 != file::DIRECTORY_INFORMATION {
            return Err(Status::INVALID_INFO_CLASS);
        }
        // Con sitio para cualquier nombre no hay que devolverlos a medias.
        let header_size = size_of::<FileDirectoryInformation>();
        if (length as usize) < header_size + MAX_NAME_BYTES {
            return Err(Status::INFO_LENGTH_MISMATCH);
        }
        let pattern = match self.arg(9)? {
            0 => None,
            address => Some(self.read_string(address)?),
        };
        let restart = self.arg(10)? as u8 != 0;
        // Siempre de una en una: es válido aunque se pidan varias.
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
            end_of_file: entry.size as i64,
            allocation_size: entry.size.next_multiple_of(512) as i64,
            attributes: attributes(&entry),
            name_length: name.len() as u32,
        };
        let data = [bytes_of(&header), &name].concat();
        self.process.space.lock().write(buffer, &data)?;
        self.finish_io(io_status, data.len() as u64)
    }

    // NtQueryVolumeInformationFile(archivo, estado, datos, tamaño, clase)
    fn query_volume(&self) -> Result<Status> {
        let device_type = match self.object(0)? {
            Object::Console => file::DEVICE_CONSOLE,
            Object::File(_) => file::DEVICE_DISK,
            Object::Image(_) => return Err(Status::OBJECT_TYPE_MISMATCH),
        };
        match self.arg(4)? as u32 {
            file::DEVICE_INFORMATION => self.answer(DeviceInformation {
                device_type,
                characteristics: 0,
            }),
            _ => Err(Status::INVALID_INFO_CLASS),
        }
    }

    // NtCreateSection(*sección, acceso, atributos, *tamaño, protección, tipo, archivo)
    fn create_section(&self) -> Result<Status> {
        const MAX_SIZE: u32 = 64 << 20;
        if self.arg(5)? as u32 & memory::SEC_IMAGE == 0 {
            return Err(Status::NOT_SUPPORTED);
        }
        let opened = self.file(6)?;
        let size = opened.entry()?.size;
        if size > MAX_SIZE {
            return Err(Status::INVALID_IMAGE_FORMAT);
        }
        let mut data = Vec::new();
        data.try_reserve_exact(size as usize)
            .map_err(|_| Status::NO_MEMORY)?;
        data.resize(size as usize, 0);
        opened.read(0, &mut data)?;
        Image::parse(&data)?;
        self.insert(self.arg(0)?, Object::Image(Arc::new(data)))?;
        Ok(Status::SUCCESS)
    }

    // NtMapViewOfSection(sección, proceso, *inicio, ceros, reserva, *posición,
    // *tamaño, herencia, tipo, protección)
    fn map_view(&self) -> Result<Status> {
        self.check_process(1)?;
        let Object::Image(data) = self.object(0)? else {
            return Err(Status::OBJECT_TYPE_MISMATCH);
        };
        let (base_at, size_at) = (self.arg(2)?, self.arg(6)?);
        if self.read::<u64>(base_at)? != 0 {
            return Err(Status::NOT_SUPPORTED); // solo donde diga la imagen
        }
        let image = Image::parse(&data)?;
        let mapped = image.map(&mut self.process.space.lock())?;
        let written = self
            .write(base_at, mapped.base)
            .and_then(|()| self.write(size_at, mapped.size));
        if let Err(error) = written {
            self.process.space.lock().release(mapped.base)?;
            return Err(error);
        }
        Ok(if mapped.relocated {
            Status::IMAGE_NOT_AT_BASE
        } else {
            Status::SUCCESS
        })
    }

    // NtUnmapViewOfSection(proceso, dirección)
    fn unmap_view(&self) -> Result<Status> {
        self.check_process(0)?;
        let address = self.arg(1)?;
        let mut space = self.process.space.lock();
        let base = space.region_of(address).ok_or(Status::INVALID_PARAMETER)?;
        space.release(base)?;
        Ok(Status::SUCCESS)
    }

    // NtDelayExecution(avisable, *plazo): negativo si cuenta desde ahora.
    fn delay(&self) -> Result<Status> {
        const UNITS_PER_MS: u64 = 10_000;
        let interval: i64 = self.read(self.arg(1)?)?;
        let units = if interval <= 0 {
            interval.unsigned_abs()
        } else {
            interval.saturating_sub(time::now()).max(0) as u64
        };
        match units {
            0 => scheduler::yield_now(),
            units => scheduler::sleep_ms(units.div_ceil(UNITS_PER_MS)),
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

    // NtAllocateVirtualMemory(proceso, *inicio, ceros, *tamaño, tipo, protección)
    fn allocate_memory(&self) -> Result<Status> {
        self.check_process(0)?;
        let (base_at, size_at) = (self.arg(1)?, self.arg(3)?);
        let (mut base, mut size): (u64, u64) = (self.read(base_at)?, self.read(size_at)?);
        let (kind, protection) = (self.arg(4)? as u32, self.arg(5)? as u32);
        if kind & !(memory::COMMIT | memory::RESERVE) != 0 || kind == 0 {
            return Err(Status::INVALID_PARAMETER);
        }
        {
            let mut space = self.process.space.lock();
            let reserve = kind & memory::RESERVE != 0 || base == 0;
            if reserve {
                (base, size) = space.reserve((base != 0).then_some(base), size)?;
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
        Ok(Status::SUCCESS)
    }

    // NtFreeVirtualMemory(proceso, *inicio, *tamaño, tipo)
    fn free_memory(&self) -> Result<Status> {
        self.check_process(0)?;
        let (base_at, size_at) = (self.arg(1)?, self.arg(2)?);
        let (base, size): (u64, u64) = (self.read(base_at)?, self.read(size_at)?);
        let range = match (self.arg(3)? as u32, size) {
            (memory::RELEASE, 0) => self.process.space.lock().release(base)?,
            (memory::DECOMMIT, _) => self.process.space.lock().decommit(base, size)?,
            _ => return Err(Status::INVALID_PARAMETER),
        };
        self.write(base_at, range.start)?;
        self.write(size_at, range.end - range.start)?;
        Ok(Status::SUCCESS)
    }

    // NtProtectVirtualMemory(proceso, *inicio, *tamaño, nueva, *anterior)
    fn protect_memory(&self) -> Result<Status> {
        self.check_process(0)?;
        let (base_at, size_at) = (self.arg(1)?, self.arg(2)?);
        let (base, size): (u64, u64) = (self.read(base_at)?, self.read(size_at)?);
        let old_at = self.arg(4)?;
        let protection = self.arg(3)? as u32;
        let (range, old) = self.process.space.lock().protect(base, size, protection)?;
        self.write(base_at, range.start)?;
        self.write(size_at, range.end - range.start)?;
        self.write(old_at, old)?;
        Ok(Status::SUCCESS)
    }
}

/// Atributos de Win32 de un archivo.
fn attributes(entry: &fs::Entry) -> u32 {
    match entry.attributes as u32 {
        0 => file::ATTRIBUTE_NORMAL,
        attributes => attributes,
    }
}
