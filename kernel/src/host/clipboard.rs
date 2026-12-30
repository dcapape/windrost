//! The clipboard shared with the computer, only for text. The user turns it on, in either direction,
//! in the menu of the machine; meanwhile VirtualBox refuses to give or take anything.
//!
//! VirtualBox has several services, which are called through the same device. A call ends later, and
//! says so in its own page.

use super::{HEADER, Host, RESULT, header};
use crate::memory::{PAGE_SIZE, frames, phys_to_virt};
use crate::{scheduler, window};
use alloc::vec::Vec;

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
const NAME: &[u8] = b"VBoxSharedClipboard";
const NAME_SIZE: usize = 128;

/// What is asked of the service.
mod function {
    pub const REPORT_FORMATS: u32 = 2;
    pub const READ: u32 = 3;
    pub const WRITE: u32 = 4;
    pub const REPORT_FEATURES: u32 = 6;
    /// Waits until there is a message, and says which one.
    pub const WAIT_MESSAGE: u32 = 9;
    pub const GET_MESSAGE: u32 = 10;
}

/// What the service says.
mod message {
    /// The computer has something new.
    pub const FORMATS: u32 = 3;
    /// Someone wants to paste there what there is here.
    pub const READ: u32 = 5;
}

/// UTF-16, with the line endings of Windows.
const TEXT: u32 = 1;
/// Each request for data has a number, which goes back with them.
const HAS_NUMBERS: u64 = 1;
const ALWAYS: u64 = 1 << 63;

const EVERY_MS: u64 = 50;
const RETRY_MS: u64 = 10_000;
/// The program that has the text there may take its time to give it.
const PATIENCE_MS: u64 = 10_000;

const PAGE: usize = PAGE_SIZE as usize;
const FIRST_READ: usize = 16 * PAGE;
/// The list of the pages has to fit in that of the request.
const MOST_PAGES: usize = 480;

/// Memory that the service reads or writes.
struct Pages(Vec<u64>);

impl Pages {
    fn new(size: usize) -> Option<Self> {
        let count = size.div_ceil(PAGE).max(1);
        if count > MOST_PAGES {
            return None;
        }
        let mut pages = Self(Vec::new());
        for _ in 0..count {
            pages.0.push(frames::allocate_spare().ok()?);
        }
        Some(pages)
    }

    fn holding(data: &[u8]) -> Option<Self> {
        let pages = Self::new(data.len())?;
        for (&page, part) in pages.0.iter().zip(data.chunks(PAGE)) {
            // SAFETY: the page is ours, and the part fits.
            unsafe { phys_to_virt::<u8>(page).copy_from_nonoverlapping(part.as_ptr(), part.len()) };
        }
        Some(pages)
    }

    fn size(&self) -> usize {
        self.0.len() * PAGE
    }

    fn read(&self, size: usize) -> Vec<u8> {
        let mut data = Vec::with_capacity(size.min(self.size()));
        for &page in &self.0 {
            let count = (size - data.len()).min(PAGE);
            // SAFETY: the page is ours, and the service has finished with it.
            data.extend(unsafe { core::slice::from_raw_parts(phys_to_virt::<u8>(page), count) });
        }
        data
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: they come from `allocate_spare`, and a call that has not ended keeps them.
        self.0
            .iter()
            .for_each(|&page| unsafe { frames::free(page) });
    }
}

#[derive(Clone, Copy)]
enum Parameter<'a> {
    Number(u32),
    Long(u64),
    /// With how many bytes count, and whether the service writes them.
    Data(&'a Pages, usize, bool),
}

/// Why a call has not gone well.
enum Failure {
    /// The service says no: it is off, or there is nothing.
    Refused,
    /// There is no answer, and the page can no longer be used.
    Lost,
}

type Result<T = ()> = core::result::Result<T, Failure>;

/// Where each parameter is, after the client, the function and how many there are.
const FIRST_PARAMETER: usize = BODY + 3;
const PARAMETER: usize = 4;

struct Service<'a> {
    host: &'a Host,
    client: u32,
}

/// Writes a request and hands it over.
fn start(host: &Host, kind: u32, body: &[u32]) {
    let request = phys_to_virt::<u32>(host.page);
    let size = (BODY + body.len()) * size_of::<u32>();
    assert!(size <= PAGE, "petición demasiado grande");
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
fn ended(host: &Host) -> Option<Result> {
    let refused = |result: u32| match result as i32 {
        0.. => Ok(()),
        _ => Err(Failure::Refused),
    };
    // If it could not even start, it will not say that it has ended.
    if refused(word(host, RESULT)).is_err() {
        return Some(Err(Failure::Refused));
    }
    (word(host, ENDED) & 1 != 0).then(|| refused(word(host, SERVICE_RESULT)))
}

fn wait(host: &Host) -> Result {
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
    fn connect(host: &'a Host) -> Result<Self> {
        let mut name = [0; NAME_SIZE];
        name[..NAME.len()].copy_from_slice(NAME);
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

    /// Hands over a call without waiting for it.
    fn start(&self, host: &Host, function: u32, parameters: &[Parameter]) {
        const NUMBER: u32 = 1;
        const LONG: u32 = 2;
        const PAGE_LIST: u32 = 10;
        const TO_HOST: u32 = 1;
        const FROM_HOST: u32 = 2;
        let mut body = Vec::from([self.client, function, parameters.len() as u32]);
        let mut lists = Vec::new();
        let lists_at = FIRST_PARAMETER + parameters.len() * PARAMETER;
        for parameter in parameters {
            body.extend(match *parameter {
                Parameter::Number(value) => [NUMBER, value, 0, 0],
                Parameter::Long(value) => [LONG, value as u32, (value >> 32) as u32, 0],
                Parameter::Data(pages, size, is_written) => {
                    let at = (lists_at + lists.len()) * size_of::<u32>();
                    // The data starts at the beginning of the first page.
                    lists.push(if is_written { FROM_HOST } else { TO_HOST });
                    lists.push((pages.0.len() as u32) << 16);
                    let halves = |&page: &u64| [page as u32, (page >> 32) as u32];
                    lists.extend(pages.0.iter().flat_map(halves));
                    [PAGE_LIST, size as u32, at as u32, 0]
                }
            });
        }
        body.extend(lists);
        start(host, CALL, &body);
    }

    fn call(&self, function: u32, parameters: &[Parameter]) -> Result {
        self.start(self.host, function, parameters);
        wait(self.host)
    }

    /// What the service has left in a parameter.
    fn number(host: &Host, index: usize) -> u32 {
        word(host, FIRST_PARAMETER + index * PARAMETER + 1)
    }

    fn long(host: &Host, index: usize) -> u64 {
        let high = word(host, FIRST_PARAMETER + index * PARAMETER + 2);
        (high as u64) << 32 | Self::number(host, index) as u64
    }

    /// The text of the computer.
    fn read(&self) -> Result<Vec<u8>> {
        let mut size = FIRST_READ;
        // Between the two times it may have changed.
        for _ in 0..3 {
            let pages = Pages::new(size).ok_or(Failure::Refused)?;
            let data = Parameter::Data(&pages, pages.size(), true);
            let result = self.call(
                function::READ,
                &[Parameter::Number(TEXT), data, Parameter::Number(0)],
            );
            match result {
                Ok(()) => {}
                Err(Failure::Refused) => return Err(Failure::Refused),
                Err(Failure::Lost) => {
                    // It may still write in them.
                    core::mem::forget(pages);
                    return Err(Failure::Lost);
                }
            }
            size = Self::number(self.host, 2) as usize;
            if size <= pages.size() {
                return Ok(pages.read(size));
            }
        }
        Err(Failure::Refused)
    }

    /// Gives the text there is here to whoever has asked for it with that number.
    fn write(&self, number: u64, format: u32) -> Result {
        let text = match format {
            TEXT => window::clipboard_text().unwrap_or_default(),
            _ => Vec::new(),
        };
        let bytes: Vec<u8> = text.into_iter().flat_map(u16::to_le_bytes).collect();
        // If it does not fit, nothing: half a text would be worse. It has to be answered anyway,
        // because the program that pastes is waiting.
        let (pages, size) = match Pages::holding(&bytes) {
            Some(pages) => (pages, bytes.len()),
            None => (Pages::new(0).ok_or(Failure::Refused)?, 0),
        };
        let result = self.call(
            function::WRITE,
            &[
                Parameter::Long(number),
                Parameter::Number(format),
                Parameter::Data(&pages, size, false),
            ],
        );
        if let Err(Failure::Lost) = result {
            core::mem::forget(pages);
        }
        result
    }

    /// Attends to the message that `waiting` has announced. Returns whether it knew it.
    fn attend(&self, waiting: &Host, seen: &mut u32) -> Result<bool> {
        match Self::number(waiting, 0) {
            message::FORMATS => {
                let asked = [Parameter::Number(message::FORMATS), Parameter::Number(0)];
                self.call(function::GET_MESSAGE, &asked)?;
                if Self::number(self.host, 1) & TEXT == 0 {
                    return Ok(true);
                }
                let text = match self.read() {
                    Ok(text) => text,
                    Err(Failure::Refused) => return Ok(true),
                    Err(lost) => return Err(lost),
                };
                let units = text.as_chunks().0.iter();
                let units = units.map(|&unit| u16::from_le_bytes(unit));
                let text: Vec<u16> = units.take_while(|&unit| unit != 0).collect();
                *seen = window::set_clipboard_text(&text);
            }
            message::READ => {
                let asked = [Parameter::Long(message::READ as u64), Parameter::Number(0)];
                self.call(function::GET_MESSAGE, &asked)?;
                let number = Self::long(self.host, 0);
                let format = Self::number(self.host, 1);
                if let Err(Failure::Lost) = self.write(number, format) {
                    return Err(Failure::Lost);
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Passes the text from one side to the other, until something fails.
    fn serve(&self, waiting: &Host, seen: &mut u32) -> Result {
        self.call(
            function::REPORT_FEATURES,
            &[Parameter::Long(HAS_NUMBERS), Parameter::Long(ALWAYS)],
        )?;
        let wait_message = || {
            let parameters = [Parameter::Long(0), Parameter::Number(0)];
            self.start(waiting, function::WAIT_MESSAGE, &parameters);
        };
        wait_message();
        loop {
            if let Some(result) = ended(waiting) {
                result?;
                if !self.attend(waiting, seen)? {
                    return Ok(());
                }
                wait_message();
            }
            let changes = window::clipboard_formats().1;
            if changes != *seen {
                *seen = changes;
                if window::clipboard_text().is_some() {
                    let report = self.call(function::REPORT_FORMATS, &[Parameter::Number(TEXT)]);
                    // It says no if it is off in that direction.
                    if let Err(Failure::Lost) = report {
                        return Err(Failure::Lost);
                    }
                }
            }
            scheduler::sleep_ms(EVERY_MS);
        }
    }
}

/// Withdraws whatever there is in progress in a page. If it cannot be, the page is not used again.
fn withdraw(host: &Host, by: &Host) -> bool {
    let is_new = word(host, 0) == 0;
    is_new
        || ended(host).is_some()
        || by.ask(CANCEL, [host.page as u32]).is_some()
        // It may have ended in between.
        || ended(host).is_some()
}

/// Keeps connected to the service. If it is lost, as when a saved machine comes back, connects again.
pub fn serve(host: &Host) {
    // What there was before does not take the place of what the computer has.
    let mut seen = window::clipboard_formats().1;
    loop {
        // One for the calls, another that is waiting for messages and another to withdraw them.
        let lines = (host.another(), host.another());
        let (Some(calls), Some(waiting)) = lines else {
            return;
        };
        if let Ok(service) = Service::connect(&calls) {
            _ = service.serve(&waiting, &mut seen);
            if withdraw(&calls, host) {
                start(&calls, DISCONNECT, &[service.client]);
                _ = wait(&calls);
            }
        }
        for line in [calls, waiting] {
            if !withdraw(&line, host) {
                core::mem::forget(line);
            }
        }
        scheduler::sleep_ms(RETRY_MS);
    }
}
