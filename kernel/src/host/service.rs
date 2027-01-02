//! The services of VirtualBox, such as the clipboard or the shared folders. They are called through
//! the same device as everything else. A call ends later, and says so in its own page.

use super::{HEADER, Host, RESULT, header};
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::scheduler;
use alloc::vec::Vec;
use core::cell::Cell;

const CONNECT: u32 = 60;
const DISCONNECT: u32 = 61;
const CALL: u32 = 63;
const CANCEL: u32 = 65;

/// After the header, whether it has ended and the result of the service.
const ENDED: usize = HEADER;
const SERVICE_RESULT: usize = HEADER + 1;
const BODY: usize = HEADER + 2;

/// A service that is already running in this computer.
const EXISTING: u32 = 2;
const NAME_SIZE: usize = 128;

/// Whoever attends to the call may take its time, such as the program that has what is pasted, or the
/// disk of a busy computer, with a shared folder. Linux does not stop waiting.
const PATIENCE_MS: u64 = 60_000;
/// Most calls end before this many turns, and sleeping would cost much more.
const HURRY: usize = 200;

const PAGE: usize = PAGE_SIZE as usize;
/// The most data in a call whose request takes a page, which is where the list of the data goes,
/// with room for other parameters.
pub const MOST_DATA: usize = 440 * PAGE;

/// Memory that the service reads or writes.
pub struct Pages {
    list: Vec<u64>,
    /// A call without an answer has them, so nobody else can use them.
    is_lost: Cell<bool>,
}

impl Pages {
    pub fn new(size: usize) -> Option<Self> {
        let mut pages = Self {
            list: Vec::new(),
            is_lost: Cell::new(false),
        };
        for _ in 0..size.div_ceil(PAGE).max(1) {
            pages.list.push(frames::allocate_spare().ok()?);
        }
        Some(pages)
    }

    pub fn holding(data: &[u8]) -> Option<Self> {
        let pages = Self::new(data.len())?;
        for (&page, part) in pages.list.iter().zip(data.chunks(PAGE)) {
            // SAFETY: the page is ours, and the part fits.
            unsafe { phys_to_virt::<u8>(page).copy_from_nonoverlapping(part.as_ptr(), part.len()) };
        }
        Some(pages)
    }

    pub fn size(&self) -> usize {
        self.list.len() * PAGE
    }

    /// Copies what there is at the start.
    pub fn copy_to(&self, target: &mut [u8]) {
        for (&page, part) in self.list.iter().zip(target.chunks_mut(PAGE)) {
            // SAFETY: the page is ours, and the service has finished with it.
            let page = unsafe { core::slice::from_raw_parts(phys_to_virt::<u8>(page), part.len()) };
            part.copy_from_slice(page);
        }
    }

    pub fn read(&self, size: usize) -> Vec<u8> {
        let mut data = alloc::vec![0; size.min(self.size())];
        self.copy_to(&mut data);
        data
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        if self.is_lost.get() {
            return;
        }
        for &page in &self.list {
            // SAFETY: they come from `allocate_spare`, and the service has finished with them.
            unsafe { frames::free(page) };
        }
    }
}

/// Which way some data goes.
#[derive(Clone, Copy)]
pub enum Way {
    ToHost = 1,
    FromHost = 2,
    Both = 3,
}

#[derive(Clone, Copy)]
pub enum Parameter<'a> {
    Number(u32),
    Long(u64),
    /// With how many bytes count.
    Data(&'a Pages, usize, Way),
}

/// Why a call has not gone well.
#[derive(Debug)]
pub enum Failure {
    /// The service says no, and why: it is off, or there is nothing.
    Refused(i32),
    /// There is no answer, and the page can no longer be used.
    Lost,
}

pub type Result<T = ()> = core::result::Result<T, Failure>;

/// There is no memory for the data.
pub const NO_MEMORY: Failure = Failure::Refused(-8);

/// Where each parameter is, after the client, the function and how many there are.
const FIRST_PARAMETER: usize = BODY + 3;
const PARAMETER: usize = 4;

/// Someone connected to a service, who calls with the page of `host`.
pub struct Service<'a> {
    pub host: &'a Host,
    pub client: u32,
}

/// Writes a request and hands it over.
fn start(host: &Host, kind: u32, body: &[u32]) {
    let request = phys_to_virt::<u32>(host.page);
    let size = (BODY + body.len()) * size_of::<u32>();
    assert!(size <= host.pages * PAGE, "petición demasiado grande");
    let words = header(size, kind).into_iter().chain([0, 0]);
    for (at, word) in words.chain(body.iter().copied()).enumerate() {
        // SAFETY: the page is ours and there is no request in progress in it.
        unsafe { request.add(at).write_volatile(word) };
    }
    host.submit();
}

fn word(host: &Host, at: usize) -> u32 {
    // SAFETY: the page is ours. The device may be writing in it.
    unsafe { phys_to_virt::<u32>(host.page).add(at).read_volatile() }
}

/// The result, if it has ended.
pub fn ended(host: &Host) -> Option<Result> {
    let result = |result: u32| match result as i32 {
        0.. => Ok(()),
        error => Err(Failure::Refused(error)),
    };
    // If it could not even start, it will not say that it has ended.
    let started = result(word(host, RESULT));
    if started.is_err() {
        return Some(started);
    }
    (word(host, ENDED) & 1 != 0).then(|| result(word(host, SERVICE_RESULT)))
}

fn wait(host: &Host) -> Result {
    for _ in 0..HURRY {
        if let Some(result) = ended(host) {
            return result;
        }
        scheduler::yield_now();
    }
    let limit = scheduler::deadline(PATIENCE_MS);
    loop {
        if let Some(result) = ended(host) {
            return result;
        }
        if scheduler::ticks() >= limit {
            return Err(Failure::Lost);
        }
        scheduler::sleep_ms(1);
    }
}

impl<'a> Service<'a> {
    pub fn connect(host: &'a Host, service: &str) -> Result<Self> {
        let mut name = [0; NAME_SIZE];
        name[..service.len()].copy_from_slice(service.as_bytes());
        let mut body = Vec::from([EXISTING]);
        body.extend(
            name.as_chunks()
                .0
                .iter()
                .map(|&part| u32::from_le_bytes(part)),
        );
        let client = body.len();
        body.push(0);
        start(host, CONNECT, &body);
        wait(host)?;
        Ok(Self {
            host,
            client: word(host, BODY + client),
        })
    }

    pub fn disconnect(self) {
        start(self.host, DISCONNECT, &[self.client]);
        _ = wait(self.host);
    }

    /// Hands over a call without waiting for it.
    pub fn start(&self, host: &Host, function: u32, parameters: &[Parameter]) {
        const NUMBER: u32 = 1;
        const LONG: u32 = 2;
        const PAGE_LIST: u32 = 10;
        let mut body = Vec::from([self.client, function, parameters.len() as u32]);
        let mut lists = Vec::new();
        let lists_at = FIRST_PARAMETER + parameters.len() * PARAMETER;
        for parameter in parameters {
            body.extend(match *parameter {
                Parameter::Number(value) => [NUMBER, value, 0, 0],
                Parameter::Long(value) => [LONG, value as u32, (value >> 32) as u32, 0],
                Parameter::Data(pages, size, way) => {
                    let at = (lists_at + lists.len()) * size_of::<u32>();
                    // The data starts at the beginning of the first page.
                    lists.push(way as u32);
                    lists.push((pages.list.len() as u32) << 16);
                    let halves = |&page: &u64| [page as u32, (page >> 32) as u32];
                    lists.extend(pages.list.iter().flat_map(halves));
                    [PAGE_LIST, size as u32, at as u32, 0]
                }
            });
        }
        body.extend(lists);
        start(host, CALL, &body);
    }

    pub fn call(&self, function: u32, parameters: &[Parameter]) -> Result {
        self.start(self.host, function, parameters);
        let result = wait(self.host);
        if let Err(Failure::Lost) = result {
            for parameter in parameters {
                if let Parameter::Data(pages, ..) = parameter {
                    pages.is_lost.set(true);
                }
            }
        }
        result
    }
}

/// What the service has left in a parameter.
pub fn number(host: &Host, index: usize) -> u32 {
    word(host, FIRST_PARAMETER + index * PARAMETER + 1)
}

pub fn long(host: &Host, index: usize) -> u64 {
    let high = word(host, FIRST_PARAMETER + index * PARAMETER + 2);
    (high as u64) << 32 | number(host, index) as u64
}

/// Withdraws whatever there is in progress in a page. If it cannot be, the page is not used again.
pub fn withdraw(host: &Host, by: &Host) -> bool {
    let is_new = word(host, 0) == 0;
    is_new
        || ended(host).is_some()
        || by.ask(CANCEL, [host.page as u32]).is_some()
        // It may have ended in between.
        || ended(host).is_some()
}
