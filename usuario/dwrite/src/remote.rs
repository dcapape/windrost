//! Fonts downloaded from the Internet (`IDWriteRemoteFontFileLoader`). The key of each one is its
//! address, and it is kept in memory once downloaded.

use crate::files::{self, File};
use crate::object::{Object, Table, query};
use crate::{E_FAIL, E_INVALIDARG, NOT_DONE, Reference, S_OK, text, woff};
use alloc::boxed::Box;
use alloc::string::String;
use alloc::sync::Arc;
use alloc::vec::Vec;
use core::ptr;
use core::sync::atomic::{AtomicI32, Ordering};

pub const LOADER: u128 = 0x68648C83_6EDE_46C0_AB46_20083A887FDE;
const STREAM: u128 = 0x4DB3757A_2C72_4ED9_B2B6_1ABABE1AFF9C;
const RESULT: u128 = 0xCE25F8FD_863B_4D13_9651_C1F88DC73FE2;

/// `DWRITE_E_REMOTEFONT`: it is not here yet.
pub const REMOTE: i32 = 0x8898_500D_u32 as i32;
/// `DWRITE_LOCALITY`.
const IS_REMOTE: u32 = 0;
const IS_LOCAL: u32 = 2;

pub fn place(is_here: bool) -> u32 {
    if is_here { IS_LOCAL } else { IS_REMOTE }
}

// --- The one that downloads them ---

struct Settings {
    /// The headers sent with each request, with the page that says it is asking for it.
    headers: String,
}

type Loader = Object<Settings>;

static LOADER_TABLE: Table<7> = Table([
    query_loader as *const (),
    Loader::add_reference as *const (),
    Loader::release as *const (),
    stream as *const (),
    stream as *const (),
    locality as *const (),
    from_url as *const (),
]);

/// `CreateHttpFontFileLoader`.
pub unsafe extern "system" fn create(
    _: u64,
    referrer: *const u16,
    headers: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe {
        let mut all = text::read(headers);
        if !all.is_empty() && !all.ends_with('\n') {
            all.push_str("\r\n");
        }
        let referrer = text::read(referrer);
        if !referrer.is_empty() {
            all = [&all, "Referer: ", &referrer, "\r\n"].concat();
        }
        *target = Loader::create(&LOADER_TABLE, Settings { headers: all });
    }
    S_OK
}

unsafe extern "system" fn query_loader(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[files::LOADER, LOADER]) }
}

unsafe extern "system" fn stream(this: u64, key: *const u8, size: u32, target: *mut u64) -> i32 {
    unsafe {
        *target = 0;
        let key = crate::face::bytes(key, size).to_vec();
        if address(&key).is_none() {
            return E_INVALIDARG;
        }
        let loader = Reference::new(this);
        *target = Stream::create(&STREAM_TABLE, Remote { loader, key });
    }
    S_OK
}

unsafe extern "system" fn locality(this: u64, key: *const u8, size: u32, target: *mut u32) -> i32 {
    unsafe {
        let key = crate::face::bytes(key, size);
        *target = place(File::known(this, key).is_some());
    }
    S_OK
}

unsafe extern "system" fn from_url(
    this: u64,
    _factory: u64,
    base: *const u16,
    url: *const u16,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        if !files::FILES.has(this) {
            return E_INVALIDARG;
        }
        let (base, url) = (text::read(base), text::read(url));
        let url = match base.is_empty() {
            true => url,
            false => match joined(&base, &url) {
                Some(url) => url,
                None => return E_INVALIDARG,
            },
        };
        let units = url.encode_utf16().chain([0]).flat_map(u16::to_le_bytes);
        *target = files::reference(Reference::new(this), units.collect());
    }
    S_OK
}

/// The address of a key.
fn address(key: &[u8]) -> Option<String> {
    let (units, _) = key.as_chunks::<2>();
    let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
    units.strip_suffix(&[0]).map(String::from_utf16_lossy)
}

// --- Leerlas ---

struct Remote {
    loader: Reference,
    key: Vec<u8>,
}

impl Remote {
    /// Whether it has already been downloaded.
    fn file(&self) -> Option<&'static File> {
        File::known(*self.loader, &self.key)
    }

    /// Downloads it and keeps it.
    fn download(&self) -> Result<(), i32> {
        if self.file().is_some() {
            return Ok(());
        }
        // SAFETY: it is one of ours, since this is what made this reader.
        let settings = unsafe { &Loader::at(*self.loader).data };
        let url = address(&self.key).ok_or(E_INVALIDARG)?;
        let data = fetch(&url, &settings.headers)?;
        // In web pages they are usually compressed.
        let data = match data.get(..4) {
            Some(b"wOFF") => woff::unpack(&data),
            Some(b"wOF2") => woff::unpack_2(&data),
            _ => None,
        }
        .unwrap_or(data);
        File::new(data, self.loader.clone(), self.key.clone(), 0);
        Ok(())
    }
}

type Stream = Object<Remote>;

static STREAM_TABLE: Table<11> = Table([
    query_stream as *const (),
    Stream::add_reference as *const (),
    Stream::release as *const (),
    fragment as *const (),
    fragment_done as *const (),
    size as *const (),
    time as *const (),
    // IDWriteRemoteFontFileStream
    local_size as *const (),
    fragment_locality as *const (),
    stream_locality as *const (),
    download as *const (),
]);

unsafe extern "system" fn query_stream(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[files::STREAM, STREAM]) }
}

fn part(file: &'static File, offset: u64, size: u64) -> Option<&'static [u8]> {
    let end = offset.checked_add(size)?;
    file.data.get(offset as usize..end as usize)
}

unsafe extern "system" fn fragment(
    this: u64,
    start: *mut *const u8,
    offset: u64,
    size: u64,
    context: *mut u64,
) -> i32 {
    unsafe {
        (*start, *context) = (ptr::null(), 0);
        let Some(file) = Stream::at(this).data.file() else {
            return REMOTE;
        };
        match part(file, offset, size) {
            Some(part) => *start = part.as_ptr(),
            None => return E_INVALIDARG,
        }
    }
    S_OK
}

extern "system" fn fragment_done(_: u64, _context: u64) {}

unsafe extern "system" fn size(this: u64, target: *mut u64) -> i32 {
    unsafe {
        let file = Stream::at(this).data.file();
        *target = file.map_or(0, |file| file.data.len() as u64);
        if file.is_some() { S_OK } else { REMOTE }
    }
}

unsafe extern "system" fn local_size(this: u64, target: *mut u64) -> i32 {
    unsafe { size(this, target) };
    S_OK
}

/// The date it has on the server is not known here.
unsafe extern "system" fn time(_: u64, target: *mut u64) -> i32 {
    unsafe { *target = 0 };
    NOT_DONE
}

unsafe extern "system" fn fragment_locality(
    this: u64,
    offset: u64,
    size: u64,
    is_here: *mut i32,
    count: *mut u64,
) -> i32 {
    unsafe {
        (*is_here, *count) = (0, 0);
        let file = Stream::at(this).data.file();
        if file.and_then(|file| part(file, offset, size)).is_none() {
            return E_INVALIDARG;
        }
        (*is_here, *count) = (1, size);
    }
    S_OK
}

unsafe extern "system" fn stream_locality(this: u64) -> u32 {
    place(unsafe { Stream::at(this) }.data.file().is_some())
}

/// It is always downloaded whole: until then it is not known whether it has the requested pieces.
unsafe extern "system" fn download(
    this: u64,
    _operation: *const u8,
    parts: *const [u64; 2],
    count: u32,
    target: *mut u64,
) -> i32 {
    unsafe {
        *target = 0;
        let remote = &Stream::at(this).data;
        let parts = match count {
            0 => &[],
            _ if parts.is_null() => return E_INVALIDARG,
            _ => core::slice::from_raw_parts(parts, count as usize),
        };
        if let Some(file) = remote.file() {
            let mut parts = parts.iter();
            let has_all = parts.all(|&[offset, size]| part(file, offset, size).is_some());
            return if has_all { S_OK } else { E_INVALIDARG };
        }
        if !parts.is_empty() {
            return E_INVALIDARG;
        }
        let Some(done) = Done::new() else {
            return E_FAIL;
        };
        let done = Arc::new(done);
        let own = done.clone();
        // The reader is not released until it finishes.
        let stream = Reference::new(this);
        let job = move || {
            let result = Stream::at(*stream).data.download();
            own.tell(result.err().unwrap_or(S_OK));
        };
        if !run(job) {
            return E_FAIL;
        }
        *target = Operation::create(&RESULT_TABLE, done);
    }
    S_OK
}

// --- A download in progress ---

struct Done {
    event: u64,
    status: AtomicI32,
}

impl Done {
    fn new() -> Option<Self> {
        // SAFETY: an unnamed event, which stays signaled until it is closed.
        let event = unsafe { CreateEventW(0, 1, 0, ptr::null()) };
        let status = AtomicI32::new(REMOTE);
        (event != 0).then_some(Self { event, status })
    }

    fn tell(&self, status: i32) {
        self.status.store(status, Ordering::Release);
        // SAFETY: the event is closed when this object is dropped.
        unsafe { SetEvent(self.event) };
    }
}

impl Drop for Done {
    fn drop(&mut self) {
        // SAFETY: it was created in `new`, and nobody else closes it.
        unsafe { CloseHandle(self.event) };
    }
}

type Operation = Object<Arc<Done>>;

static RESULT_TABLE: Table<5> = Table([
    query_result as *const (),
    Operation::add_reference as *const (),
    Operation::release as *const (),
    wait_handle as *const (),
    result as *const (),
]);

unsafe extern "system" fn query_result(this: u64, id: *const u8, target: *mut u64) -> i32 {
    unsafe { query(this, id, target, &[RESULT]) }
}

unsafe extern "system" fn wait_handle(this: u64) -> u64 {
    unsafe { Operation::at(this) }.data.event
}

unsafe extern "system" fn result(this: u64) -> i32 {
    unsafe { Operation::at(this) }
        .data
        .status
        .load(Ordering::Acquire)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(security: u64, is_manual: i32, is_set: i32, name: *const u16) -> u64;
    fn SetEvent(event: u64) -> i32;
    fn WaitForSingleObject(handle: u64, time: u32) -> u32;
    fn CloseHandle(handle: u64) -> i32;
    fn GetLastError() -> u32;
    fn CreateThread(
        security: u64,
        stack: u64,
        start: unsafe extern "system" fn(u64) -> u32,
        argument: u64,
        flags: u32,
        id: *mut u32,
    ) -> u64;
    fn LoadLibraryW(name: *const u16) -> u64;
    fn GetProcAddress(module: u64, name: *const core::ffi::c_char) -> u64;
}

type Job = Box<dyn FnOnce()>;

/// Does it in another thread. Returns whether it could be started.
pub fn run(job: impl FnOnce() + 'static) -> bool {
    unsafe extern "system" fn start(job: u64) -> u32 {
        // SAFETY: it is the box from below, and it is only opened once.
        let job = unsafe { Box::from_raw(job as *mut Job) };
        job();
        0
    }
    let job: *mut Job = Box::into_raw(Box::new(Box::new(job)));
    // SAFETY: the thread keeps the box; if it does not start, it still belongs here.
    unsafe {
        let thread = CreateThread(0, 0, start, job as u64, 0, ptr::null_mut());
        if thread == 0 {
            drop(Box::from_raw(job));
            return false;
        }
        CloseHandle(thread);
    }
    true
}

/// Downloads a file from any loader, including those written by the program, and waits to have it.
pub unsafe fn bring(loader: u64, key: &[u8]) -> i32 {
    type Open = unsafe extern "system" fn(u64, *const u8, u32, *mut u64) -> i32;
    type Begin =
        unsafe extern "system" fn(u64, *const [u8; 16], *const [u64; 2], u32, *mut u64) -> i32;
    type Handle = unsafe extern "system" fn(u64) -> u64;
    type Status = unsafe extern "system" fn(u64) -> i32;
    const FOREVER: u32 = u32::MAX;
    /// A number for the download, which only serves to recognize it.
    const OPERATION: [u8; 16] = *b"mi-os: una letra";
    use crate::object::method;
    unsafe {
        let Some(loader) = crate::draw::ask(loader, LOADER) else {
            return REMOTE;
        };
        let mut stream = 0;
        let open = method::<Open>(*loader, 4);
        let status = open(*loader, key.as_ptr(), key.len() as u32, &mut stream);
        let stream = Reference(stream);
        if status < 0 || *stream == 0 {
            return if status < 0 { status } else { E_FAIL };
        }
        let mut result = 0;
        let begin = method::<Begin>(*stream, 10);
        let status = begin(*stream, &OPERATION, ptr::null(), 0, &mut result);
        let result = Reference(result);
        if status < 0 || *result == 0 {
            return status;
        }
        let handle = method::<Handle>(*result, 3)(*result);
        WaitForSingleObject(handle, FOREVER);
        method::<Status>(*result, 4)(*result)
    }
}

// --- Pedirlas ---

/// A function of `wininet`, which in windrost is inside `shell32.dll`.
unsafe fn function<F: Copy>(name: &core::ffi::CStr) -> Result<F, i32> {
    const { assert!(size_of::<F>() == size_of::<u64>()) };
    for library in ["wininet.dll", "shell32.dll"] {
        let library: Vec<u16> = library.encode_utf16().chain([0]).collect();
        // SAFETY: the names end in a null, and the caller guarantees the type.
        unsafe {
            let module = LoadLibraryW(library.as_ptr());
            if module == 0 {
                continue;
            }
            let found = GetProcAddress(module, name.as_ptr());
            if found != 0 {
                return Ok(core::mem::transmute_copy(&found));
            }
        }
    }
    Err(E_FAIL)
}

/// Joins an address with that of the page it is written in.
fn joined(base: &str, url: &str) -> Option<String> {
    type Combine =
        unsafe extern "system" fn(*const u16, *const u16, *mut u16, *mut u32, u32) -> i32;
    const MOST: usize = 4096;
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (base, url) = (wide(base), wide(url));
    let mut made = alloc::vec![0; MOST];
    let mut length = MOST as u32;
    // SAFETY: the texts end in a null, and the available space is given.
    let is_done = unsafe {
        let combine = function::<Combine>(c"InternetCombineUrlW").ok()?;
        combine(
            base.as_ptr(),
            url.as_ptr(),
            made.as_mut_ptr(),
            &mut length,
            0,
        )
    };
    (is_done != 0).then(|| String::from_utf16_lossy(&made[..length as usize]))
}

/// `HRESULT_FROM_WIN32` of the last error.
fn last_error() -> i32 {
    // SAFETY: it only looks at the thread's error.
    match unsafe { GetLastError() } {
        0 => E_FAIL,
        error => (error & 0xFFFF | 0x8007_0000) as i32,
    }
}

struct Handle {
    own: u64,
    close: unsafe extern "system" fn(u64) -> i32,
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it belongs to whoever opened it, who no longer uses it.
        unsafe { (self.close)(self.own) };
    }
}

fn fetch(url: &str, headers: &str) -> Result<Vec<u8>, i32> {
    type Open = unsafe extern "system" fn(*const u16, u32, *const u16, *const u16, u32) -> u64;
    type OpenUrl = unsafe extern "system" fn(u64, *const u16, *const u16, u32, u32, u64) -> u64;
    type Ask = unsafe extern "system" fn(u64, u32, *mut u32, *mut u32, *mut u32) -> i32;
    type Read = unsafe extern "system" fn(u64, *mut u8, u32, *mut u32) -> i32;
    /// Without saving anything to disk, sending cookies or asking the user.
    const FLAGS: u32 = 0x0400_0000 | 0x8000_0000 | 0x0008_0000 | 0x0000_0200;
    /// `HTTP_QUERY_STATUS_CODE`, as a number.
    const STATUS: u32 = 19 | 0x2000_0000;
    /// `HTTP_E_STATUS_…`, with the number of the response.
    const HTTP: u32 = 0x8019_0000;
    /// The largest fonts do not reach a quarter of this.
    const MOST: usize = 256 << 20;
    let is_web = |start: &str| {
        let own = url.get(..start.len());
        own.is_some_and(|own| own.eq_ignore_ascii_case(start))
    };
    if !is_web("http://") && !is_web("https://") {
        return Err(E_INVALIDARG);
    }
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (agent, url, headers) = (wide("windrost"), wide(url), wide(headers));
    // SAFETY: the texts end in a null, the types are those in the documentation and only what fits
    // is read.
    unsafe {
        let close = function(c"InternetCloseHandle")?;
        let open = function::<Open>(c"InternetOpenW")?;
        let session = open(agent.as_ptr(), 0, ptr::null(), ptr::null(), 0);
        if session == 0 {
            return Err(last_error());
        }
        let session = Handle {
            own: session,
            close,
        };
        let open = function::<OpenUrl>(c"InternetOpenUrlW")?;
        let count = headers.len() as u32 - 1;
        let request = open(session.own, url.as_ptr(), headers.as_ptr(), count, FLAGS, 0);
        if request == 0 {
            return Err(last_error());
        }
        let request = Handle {
            own: request,
            close,
        };
        let (mut status, mut size) = (0u32, 4u32);
        let ask = function::<Ask>(c"HttpQueryInfoW")?;
        if ask(request.own, STATUS, &mut status, &mut size, ptr::null_mut()) == 0 {
            return Err(last_error());
        }
        if status != 200 {
            return Err((HTTP | status & 0xFFFF) as i32);
        }
        let read = function::<Read>(c"InternetReadFile")?;
        let mut data = Vec::new();
        let mut part = alloc::vec![0; 64 << 10];
        loop {
            let mut done = 0;
            if read(request.own, part.as_mut_ptr(), part.len() as u32, &mut done) == 0 {
                return Err(last_error());
            }
            if done == 0 {
                return Ok(data);
            }
            data.extend_from_slice(&part[..done as usize]);
            if data.len() > MOST {
                return Err(E_FAIL);
            }
        }
    }
}
