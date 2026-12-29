//! Where the bytes come from: files, streams of the program's and web addresses.

use crate::attributes::{Store, Value};
use crate::codecs::Reading;
use crate::common::*;
use crate::has_attributes;
use crate::work;
use std::fs::File;
use std::os::windows::fs::FileExt;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::System::Com::{
    IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_CUR, STREAM_SEEK_SET,
};

/// Something that can be read from anywhere.
enum Place {
    File(File),
    Stream(IStream),
    Web(Web),
}

impl Place {
    fn length(&self) -> Result<u64> {
        match self {
            Self::File(file) => Ok(file.metadata().map_err(from_io)?.len()),
            Self::Stream(stream) => {
                let mut state = STATSTG::default();
                // SAFETY: a call to an object of the program.
                unsafe { stream.Stat(&mut state, STATFLAG_NONAME)? };
                Ok(state.cbSize)
            }
            Self::Web(web) => Ok(web.length),
        }
    }

    fn read(&mut self, at: u64, target: &mut [u8]) -> Result<usize> {
        match self {
            Self::File(file) => file.seek_read(target, at).map_err(from_io),
            Self::Stream(stream) => {
                let mut count = 0;
                // SAFETY: the same, and what is written fits.
                unsafe {
                    stream.Seek(at as i64, STREAM_SEEK_SET, None)?;
                    let room = target.len() as u32;
                    stream
                        .Read(target.as_mut_ptr().cast(), room, Some(&mut count))
                        .ok()?;
                }
                Ok(count as usize)
            }
            Self::Web(web) => web.read(at, target),
        }
    }

    fn write(&mut self, at: u64, data: &[u8]) -> Result<usize> {
        match self {
            Self::File(file) => file.seek_write(data, at).map_err(from_io),
            Self::Stream(stream) => {
                let mut count = 0;
                // SAFETY: the same.
                unsafe {
                    stream.Seek(at as i64, STREAM_SEEK_SET, None)?;
                    let length = data.len() as u32;
                    stream
                        .Write(data.as_ptr().cast(), length, Some(&mut count))
                        .ok()?;
                }
                Ok(count as usize)
            }
            Self::Web(_) => fail(E_ACCESSDENIED),
        }
    }

    fn resize(&mut self, length: u64) -> Result<()> {
        match self {
            Self::File(file) => file.set_len(length).map_err(from_io),
            // SAFETY: the same.
            Self::Stream(stream) => unsafe { stream.SetSize(length) },
            Self::Web(_) => fail(E_ACCESSDENIED),
        }
    }
}

const E_ACCESSDENIED: HRESULT = windows::Win32::Foundation::E_ACCESSDENIED;

fn from_io(error: std::io::Error) -> Error {
    HRESULT::from_win32(error.raw_os_error().unwrap_or(31) as u32).into()
}

// --- From the web ---

/// Closes what WinHTTP gives.
struct Handle(*mut c_void);

impl Handle {
    fn new(handle: *mut c_void) -> Result<Self> {
        if handle.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is ours and it is not used again.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// An address, which is asked for in pieces.
struct Web {
    // They close in this order.
    connection: Handle,
    _session: Handle,
    path: Vec<u16>,
    is_safe: bool,
    length: u64,
    mime: Vec<u16>,
    /// The last pieces, with where each one starts.
    pieces: Vec<(u64, Vec<u8>)>,
}

// SAFETY: the handles can be used from any thread.
unsafe impl Send for Web {}

/// What is asked for each time.
const PIECE: u64 = 1 << 20;
/// How many are kept.
const PIECES: usize = 8;

impl Web {
    fn open(address: &str) -> Result<Self> {
        let address: Vec<u16> = address.encode_utf16().collect();
        let mut parts = URL_COMPONENTS {
            dwStructSize: size_of::<URL_COMPONENTS>() as u32,
            dwHostNameLength: u32::MAX,
            dwUrlPathLength: u32::MAX,
            dwExtraInfoLength: u32::MAX,
            ..Default::default()
        };
        // SAFETY: the parts point into `address`, and each text ends in zero.
        unsafe {
            WinHttpCrackUrl(&address, 0, &mut parts)?;
            let part = |start: PWSTR, length: u32| slice(start.0, length as usize).to_vec();
            let mut host = part(parts.lpszHostName, parts.dwHostNameLength);
            host.push(0);
            let mut path = part(parts.lpszUrlPath, parts.dwUrlPathLength);
            path.extend(part(parts.lpszExtraInfo, parts.dwExtraInfoLength));
            // What goes after `#` is not sent.
            if let Some(end) = path.iter().position(|unit| *unit == b'#' as u16) {
                path.truncate(end);
            }
            path.push(0);
            let agent = windows::core::w!("NSPlayer/12.00");
            let access = WINHTTP_ACCESS_TYPE_DEFAULT_PROXY;
            let session = Handle::new(WinHttpOpen(agent, access, None, None, 0))?;
            let host = PCWSTR(host.as_ptr());
            let connection = WinHttpConnect(session.0, host, parts.nPort, 0);
            let mut web = Self {
                connection: Handle::new(connection)?,
                _session: session,
                path,
                is_safe: parts.nScheme == WINHTTP_INTERNET_SCHEME_HTTPS,
                length: 0,
                mime: Vec::new(),
                pieces: Vec::new(),
            };
            let first = web.fetch(0)?;
            web.pieces.push((0, first));
            Ok(web)
        }
    }

    /// Asks for a piece. Those that cannot give pieces give everything the first time.
    fn fetch(&mut self, at: u64) -> Result<Vec<u8>> {
        const OK: u32 = 200;
        const PART: u32 = 206;
        let end = at + PIECE - 1;
        let range: Vec<u16> = format!("Range: bytes={at}-{end}\r\n")
            .encode_utf16()
            .collect();
        // SAFETY: the texts end in zero, and what is received fits.
        unsafe {
            let flags = if self.is_safe {
                WINHTTP_FLAG_SECURE
            } else {
                Default::default()
            };
            let request = Handle::new(WinHttpOpenRequest(
                self.connection.0,
                windows::core::w!("GET"),
                PCWSTR(self.path.as_ptr()),
                None,
                None,
                std::ptr::null(),
                flags,
            ))?;
            WinHttpSendRequest(request.0, Some(&range), None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
            let status = number(&request, WINHTTP_QUERY_STATUS_CODE);
            if status != Some(OK) && status != Some(PART) {
                return fail(HRESULT(0x8019_0000_u32 as i32 | status.unwrap_or(0) as i32));
            }
            if at == 0 {
                self.mime = header(&request, WINHTTP_QUERY_CONTENT_TYPE).unwrap_or_default();
            }
            // `bytes 0-1048575/52428800`.
            let whole = header(&request, WINHTTP_QUERY_CONTENT_RANGE).and_then(|range| {
                let range = String::from_utf16_lossy(&range);
                range.rsplit('/').next()?.trim().parse::<u64>().ok()
            });
            let mut data = Vec::new();
            loop {
                const ROOM: usize = 1 << 16;
                let (start, mut count) = (data.len(), 0);
                data.resize(start + ROOM, 0);
                let target = data[start..].as_mut_ptr().cast();
                WinHttpReadData(request.0, target, ROOM as u32, &mut count)?;
                data.truncate(start + count as usize);
                if count == 0 {
                    break;
                }
                // Something without an end cannot be kept whole.
                if data.len() > 1 << 30 {
                    return fail(E_OUTOFMEMORY);
                }
            }
            if at == 0 {
                self.length = match status {
                    Some(PART) => whole.unwrap_or(data.len() as u64),
                    _ => data.len() as u64,
                };
            } else if status != Some(PART) {
                return fail(MF_E_BYTESTREAM_NOT_SEEKABLE);
            }
            Ok(data)
        }
    }

    fn read(&mut self, at: u64, target: &mut [u8]) -> Result<usize> {
        if at >= self.length {
            return Ok(0);
        }
        let has = |piece: &(u64, Vec<u8>)| (piece.0..piece.0 + piece.1.len() as u64).contains(&at);
        let index = match self.pieces.iter().position(has) {
            Some(index) => index,
            None => {
                let start = at / PIECE * PIECE;
                let piece = self.fetch(start)?;
                if piece.len() as u64 <= at - start {
                    return Ok(0);
                }
                if self.pieces.len() == PIECES {
                    self.pieces.remove(0);
                }
                self.pieces.push((start, piece));
                self.pieces.len() - 1
            }
        };
        // The one that has just been used is the last to be forgotten.
        let piece = self.pieces.remove(index);
        let data = &piece.1[(at - piece.0) as usize..];
        let count = data.len().min(target.len());
        target[..count].copy_from_slice(&data[..count]);
        self.pieces.push(piece);
        Ok(count)
    }
}

fn number(request: &Handle, what: u32) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4);
    // SAFETY: it writes a number.
    unsafe {
        let target = Some((&mut value as *mut u32).cast());
        let what = what | WINHTTP_QUERY_FLAG_NUMBER;
        let index = std::ptr::null_mut();
        WinHttpQueryHeaders(request.0, what, None, target, &mut size, index).ok()?;
    }
    Some(value)
}

fn header(request: &Handle, what: u32) -> Option<Vec<u16>> {
    let mut text = vec![0u16; 512];
    let mut size = (text.len() * 2) as u32;
    // SAFETY: it does not write more than there is room for.
    unsafe {
        let target = Some(text.as_mut_ptr().cast());
        let index = std::ptr::null_mut();
        WinHttpQueryHeaders(request.0, what, None, target, &mut size, index).ok()?;
    }
    text.truncate(size as usize / 2);
    Some(text)
}

// --- The object ---

const IS_READABLE: u32 = 1;
const IS_WRITABLE: u32 = 2;
const IS_SEEKABLE: u32 = 4;
const IS_REMOTE: u32 = 8;

#[implement(IMFByteStream, IMFAttributes)]
pub struct ByteStream {
    store: Store,
    /// What there is, if it is not closed, and the position.
    place: Mutex<(Option<Place>, u64)>,
    can: u32,
}

has_attributes! { ByteStream_Impl }

/// What an asynchronous reading or writing answers.
#[implement()]
struct Count(u32);

fn stream(place: Place, can: u32, list: Vec<(GUID, Value)>) -> IMFByteStream {
    let store = Store::default();
    list.into_iter()
        .for_each(|(key, value)| store.set(key, value));
    ByteStream {
        store,
        place: Mutex::new((Some(place), 0)),
        can,
    }
    .into()
}

impl ByteStream {
    fn with<T>(&self, work: impl FnOnce(&mut Place, &mut u64) -> Result<T>) -> Result<T> {
        let mut state = lock(&self.place);
        let (place, at) = &mut *state;
        work(place.as_mut().ok_or(Error::from_hresult(E_UNEXPECTED))?, at)
    }

    fn read_at(&self, at: u64, target: &mut [u8]) -> Result<usize> {
        self.with(|place, _| place.read(at, target))
    }

    unsafe fn read(&self, target: *mut u8, room: u32) -> Result<u32> {
        if target.is_null() {
            return fail(E_POINTER);
        }
        // SAFETY: the caller guarantees it.
        let target = unsafe { std::slice::from_raw_parts_mut(target, room as usize) };
        self.with(|place, at| {
            let count = place.read(*at, target)?;
            *at += count as u64;
            Ok(count as u32)
        })
    }

    unsafe fn write(&self, data: *const u8, length: u32) -> Result<u32> {
        // SAFETY: the same.
        let data = unsafe { slice(data, length as usize) };
        self.with(|place, at| {
            let count = place.write(*at, data)?;
            *at += count as u64;
            Ok(count as u32)
        })
    }
}

/// Tells the program that it is already done.
fn done(count: Result<u32>, callback: Ref<IMFAsyncCallback>, state: Ref<IUnknown>) -> Result<()> {
    let (number, status) = match count {
        Ok(count) => (count, HRESULT(0)),
        Err(error) => (0, error.code()),
    };
    let result = work::result(
        Some(Count(number).into()),
        callback.cloned(),
        state.cloned(),
    );
    // SAFETY: a call to our object.
    unsafe { result.SetStatus(status)? };
    work::invoke(&result)
}

fn count_of(result: Ref<IMFAsyncResult>) -> Result<u32> {
    let result = result.ok()?;
    // SAFETY: the same.
    unsafe {
        result.GetStatus()?;
        Ok(result.GetObject()?.cast_object_ref::<Count>()?.0)
    }
}

impl IMFByteStream_Impl for ByteStream_Impl {
    fn GetCapabilities(&self) -> Result<u32> {
        Ok(self.can)
    }
    fn GetLength(&self) -> Result<u64> {
        self.with(|place, _| place.length())
    }
    fn SetLength(&self, length: u64) -> Result<()> {
        self.with(|place, _| place.resize(length))
    }
    fn GetCurrentPosition(&self) -> Result<u64> {
        self.with(|_, at| Ok(*at))
    }
    fn SetCurrentPosition(&self, position: u64) -> Result<()> {
        self.with(|_, at| {
            *at = position;
            Ok(())
        })
    }
    fn IsEndOfStream(&self) -> Result<BOOL> {
        self.with(|place, at| Ok((*at >= place.length()?).into()))
    }
    fn Read(&self, target: *mut u8, room: u32, count: *mut u32) -> Result<()> {
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe {
            let read = self.read(target, room)?;
            put(count, read);
        }
        Ok(())
    }
    fn BeginRead(
        &self,
        target: *mut u8,
        room: u32,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Result<()> {
        done(unsafe { self.read(target, room) }, callback, state)
    }
    fn EndRead(&self, result: Ref<IMFAsyncResult>) -> Result<u32> {
        count_of(result)
    }
    fn Write(&self, data: *const u8, length: u32) -> Result<u32> {
        unsafe { self.write(data, length) }
    }
    fn BeginWrite(
        &self,
        data: *const u8,
        length: u32,
        callback: Ref<IMFAsyncCallback>,
        state: Ref<IUnknown>,
    ) -> Result<()> {
        done(unsafe { self.write(data, length) }, callback, state)
    }
    fn EndWrite(&self, result: Ref<IMFAsyncResult>) -> Result<u32> {
        count_of(result)
    }
    fn Seek(&self, from: MFBYTESTREAM_SEEK_ORIGIN, offset: i64, _flags: u32) -> Result<u64> {
        self.with(|_, at| {
            let start = if from == msoBegin { 0 } else { *at as i64 };
            let place = start
                .checked_add(offset)
                .and_then(|place| u64::try_from(place).ok());
            *at = place.ok_or(Error::from_hresult(E_INVALIDARG))?;
            Ok(*at)
        })
    }
    fn Flush(&self) -> Result<()> {
        self.with(|place, _| match place {
            Place::File(file) => file.sync_data().map_err(from_io),
            _ => Ok(()),
        })
    }
    fn Close(&self) -> Result<()> {
        lock(&self.place).0.take();
        Ok(())
    }
}

/// The type that goes with the extension of a name.
fn mime_of(name: &str) -> Option<&'static str> {
    let end = name.rsplit(['.', '/', '\\']).next()?.to_ascii_lowercase();
    Some(match end.as_str() {
        "mp4" | "m4v" | "mov" => "video/mp4",
        "m4a" => "audio/mp4",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "avi" => "video/avi",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        "aac" | "adts" => "audio/vnd.dlna.adts",
        "ogg" | "opus" => "audio/ogg",
        _ => return None,
    })
}

fn named(name: &str, mime: Option<Vec<u16>>) -> Vec<(GUID, Value)> {
    let mime = mime.or(mime_of(name).map(|mime| mime.encode_utf16().collect()));
    let mut list = vec![(
        MF_BYTESTREAM_ORIGIN_NAME,
        Value::Text(name.encode_utf16().collect()),
    )];
    list.extend(mime.map(|mime| (MF_BYTESTREAM_CONTENT_TYPE, Value::Text(mime))));
    list
}

/// Turns what is after `%` into what it means.
fn plain(text: &str) -> String {
    let bytes = text.as_bytes();
    let (mut out, mut at) = (Vec::new(), 0);
    while at < bytes.len() {
        let code = text
            .get(at + 1..at + 3)
            .and_then(|code| u8::from_str_radix(code, 16).ok());
        match (bytes[at], code) {
            (b'%', Some(code)) => {
                out.push(code);
                at += 3;
            }
            (byte, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or(text.into())
}

/// Opens a path or an address.
pub fn open(address: &str) -> Result<IMFByteStream> {
    let start = address.to_ascii_lowercase();
    if start.starts_with("http://") || start.starts_with("https://") {
        let web = Web::open(address)?;
        let mime = Some(web.mime.clone()).filter(|mime| !mime.is_empty());
        let can = IS_READABLE | IS_SEEKABLE | IS_REMOTE;
        return Ok(stream(Place::Web(web), can, named(address, mime)));
    }
    let path = match start.starts_with("file:") {
        true => {
            let path = plain(&address[5..]).replace('/', "\\");
            match path.strip_prefix("\\\\\\") {
                Some(own) => own.to_string(),
                None => path,
            }
        }
        // A letter with a colon is a drive, and anything longer is something we do not know.
        false if address.find("://").is_some_and(|at| at > 1) => {
            return fail(MF_E_UNSUPPORTED_SCHEME);
        }
        false => address.to_string(),
    };
    let file = File::open(&path).map_err(from_io)?;
    Ok(stream(
        Place::File(file),
        IS_READABLE | IS_SEEKABLE,
        named(&path, None),
    ))
}

/// To read a file from an `IMFByteStream`: ours directly, and the others by their functions.
pub fn reading(from: &IMFByteStream) -> Result<(u64, Box<dyn Reading>)> {
    // SAFETY: calls to objects.
    let length = unsafe {
        if from.GetCapabilities()? & IS_SEEKABLE == 0 {
            return fail(MF_E_BYTESTREAM_NOT_SEEKABLE);
        }
        from.GetLength()?
    };
    Ok((length, Box::new(Foreign(Free(from.clone())))))
}

struct Foreign(Free<IMFByteStream>);

impl Reading for Foreign {
    fn read(&mut self, at: u64, target: &mut [u8]) -> Option<usize> {
        let stream = &self.0.0;
        if let Ok(own) = stream.cast_object_ref::<ByteStream>() {
            return own.read_at(at, target).ok();
        }
        let mut count = 0;
        // SAFETY: calls to an object of the program, and what it writes fits.
        unsafe {
            stream.SetCurrentPosition(at).ok()?;
            stream.Read(target, &mut count).ok()?;
        }
        Some(count as usize)
    }
}

// --- As an `IStream`, for those who ask for the opposite ---

#[implement(IStream)]
struct AsStream(IMFByteStream);

impl windows::Win32::System::Com::ISequentialStream_Impl for AsStream_Impl {
    fn Read(&self, target: *mut c_void, room: u32, count: *mut u32) -> HRESULT {
        let mut own = 0;
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe {
            if target.is_null() {
                return E_POINTER;
            }
            let room = std::slice::from_raw_parts_mut(target.cast(), room as usize);
            let result = self.0.Read(room, &mut own);
            put(count, own);
            answer(result)
        }
    }
    fn Write(&self, data: *const c_void, length: u32, count: *mut u32) -> HRESULT {
        unsafe {
            let result = self.0.Write(slice(data.cast(), length as usize));
            put(count, *result.as_ref().unwrap_or(&0));
            answer(result.map(|_| ()))
        }
    }
}

impl windows::Win32::System::Com::IStream_Impl for AsStream_Impl {
    fn Seek(
        &self,
        offset: i64,
        from: windows::Win32::System::Com::STREAM_SEEK,
        target: *mut u64,
    ) -> Result<()> {
        unsafe {
            let start = match from {
                STREAM_SEEK_SET => 0,
                STREAM_SEEK_CUR => self.0.GetCurrentPosition()?,
                _ => self.0.GetLength()?,
            };
            let place = (start as i64)
                .checked_add(offset)
                .filter(|place| *place >= 0);
            let place = place.ok_or(Error::from_hresult(E_INVALIDARG))? as u64;
            self.0.SetCurrentPosition(place)?;
            put(target, place);
        }
        Ok(())
    }
    fn SetSize(&self, size: u64) -> Result<()> {
        unsafe { self.0.SetLength(size) }
    }
    fn CopyTo(&self, _: Ref<IStream>, _: u64, _: *mut u64, _: *mut u64) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn Commit(&self, _: &windows::Win32::System::Com::STGC) -> Result<()> {
        unsafe { self.0.Flush() }
    }
    fn Revert(&self) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn LockRegion(&self, _: u64, _: u64, _: &windows::Win32::System::Com::LOCKTYPE) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn UnlockRegion(&self, _: u64, _: u64, _: u32) -> Result<()> {
        fail(E_NOTIMPL)
    }
    fn Stat(&self, target: *mut STATSTG, _: &windows::Win32::System::Com::STATFLAG) -> Result<()> {
        /// `STGTY_STREAM`.
        const STREAM: u32 = 2;
        unsafe {
            let cbSize = self.0.GetLength()?;
            put(
                target,
                STATSTG {
                    r#type: STREAM,
                    cbSize,
                    ..Default::default()
                },
            );
        }
        Ok(())
    }
    fn Clone(&self) -> Result<IStream> {
        fail(E_NOTIMPL)
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateFile(
    access: MF_FILE_ACCESSMODE,
    how: MF_FILE_OPENMODE,
    _flags: i32,
    name: PCWSTR,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let name = unsafe { name.to_string() }.map_err(|_| Error::from_hresult(E_INVALIDARG))?;
        let reads = access != MF_ACCESSMODE_WRITE;
        let writes = access != MF_ACCESSMODE_READ;
        let mut options = std::fs::OpenOptions::new();
        options.read(reads).write(writes);
        match how {
            MF_OPENMODE_FAIL_IF_EXIST => options.create_new(true),
            MF_OPENMODE_RESET_IF_EXIST => options.truncate(true),
            MF_OPENMODE_APPEND_IF_EXIST => options.create(true),
            MF_OPENMODE_DELETE_IF_EXIST => options.create(true).truncate(true),
            _ => &mut options,
        };
        let file = options.open(&name).map_err(from_io)?;
        let can = |is: bool, flag| if is { flag } else { 0 };
        let can = can(reads, IS_READABLE) | can(writes, IS_WRITABLE) | IS_SEEKABLE;
        let own = stream(Place::File(file), can, named(&name, None));
        if how == MF_OPENMODE_APPEND_IF_EXIST {
            unsafe { own.SetCurrentPosition(own.GetLength()?)? };
        }
        unsafe { give(target, own) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateTempFile(
    access: MF_FILE_ACCESSMODE,
    how: MF_FILE_OPENMODE,
    flags: i32,
    target: *mut *mut c_void,
) -> HRESULT {
    let name = format!("mf{:x}{:x}.tmp", std::process::id(), system_time());
    let path = std::env::temp_dir().join(name);
    let path: Vec<u16> = path.to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe { MFCreateFile(access, how, flags, PCWSTR(path.as_ptr()), target) }
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMFByteStreamOnStream(
    from: Ref<IStream>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let can = IS_READABLE | IS_WRITABLE | IS_SEEKABLE;
        let own = stream(Place::Stream(from.ok()?.clone()), can, Vec::new());
        unsafe { give(target, own) }
    })
}

/// The streams of WinRT are asked for the usual one.
#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateMFByteStreamOnStreamEx(
    from: Ref<IUnknown>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let from = from.ok()?;
        let own: IStream = match from.cast() {
            Ok(own) => own,
            // SAFETY: a call to the system.
            Err(_) => unsafe {
                windows::Win32::System::WinRT::CreateStreamOverRandomAccessStream(from)?
            },
        };
        let can = IS_READABLE | IS_WRITABLE | IS_SEEKABLE;
        unsafe { give(target, stream(Place::Stream(own), can, Vec::new())) }
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateStreamOnMFByteStream(
    from: Ref<IMFByteStream>,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| unsafe { give(target, IStream::from(AsStream(from.ok()?.clone()))) })
}
