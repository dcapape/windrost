//! The clipboard shared with the computer, for text and images. The user turns it on, in either
//! direction, in the menu of the machine; meanwhile VirtualBox refuses to give or take anything.

use super::Host;
use super::service::{
    Failure, NO_MEMORY, Pages, Parameter, Result, Service, Way, ended, long, number, withdraw,
};
use crate::{scheduler, window};
use alloc::vec::Vec;

const NAME: &str = "VBoxSharedClipboard";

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
/// The same as `CF_DIB`.
const IMAGE: u32 = 2;
/// Each request for data has a number, which goes back with them.
const HAS_NUMBERS: u64 = 1;
const ALWAYS: u64 = 1 << 63;

const EVERY_MS: u64 = 50;
const RETRY_MS: u64 = 10_000;
const FIRST_READ: usize = 64 << 10;
/// Enough for the image of a 4K screen.
const MOST_DATA: usize = 40 << 20;
/// What the request with the list of its pages takes: a number of 64 bits for each one.
const LINE_PAGES: usize = 21;

/// Everything of a format that the computer has.
fn read(service: &Service, format: u32) -> Result<Vec<u8>> {
    let mut size = FIRST_READ;
    // Between the two times it may have changed.
    for _ in 0..3 {
        if size > MOST_DATA {
            break;
        }
        let pages = Pages::new(size).ok_or(NO_MEMORY)?;
        let data = Parameter::Data(&pages, pages.size(), Way::FromHost);
        let format = Parameter::Number(format);
        service.call(function::READ, &[format, data, Parameter::Number(0)])?;
        size = number(service.host, 2) as usize;
        if size <= pages.size() {
            return Ok(pages.read(size));
        }
    }
    Err(NO_MEMORY)
}

/// The same, but nothing if the computer does not want to give it.
fn read_if(service: &Service, offered: u32, format: u32) -> Result<Option<Vec<u8>>> {
    if offered & format == 0 {
        return Ok(None);
    }
    match read(service, format) {
        Ok(data) => Ok((!data.is_empty()).then_some(data)),
        Err(Failure::Refused(_)) => Ok(None),
        Err(Failure::Lost) => Err(Failure::Lost),
    }
}

/// Gives what there is here to whoever has asked for it with that number.
fn write(service: &Service, asked: u64, format: u32) -> Result {
    let data = match format {
        TEXT => {
            let text = window::clipboard_text().unwrap_or_default();
            text.into_iter().flat_map(u16::to_le_bytes).collect()
        }
        IMAGE => window::clipboard(window::IMAGE).unwrap_or_default(),
        _ => Vec::new(),
    };
    // If it does not fit, nothing: half of it would be worse. It has to be answered anyway, because
    // the program that pastes is waiting.
    let data = if data.len() > MOST_DATA {
        &[]
    } else {
        &data[..]
    };
    let (pages, size) = match Pages::holding(data) {
        Some(pages) => (pages, data.len()),
        None => (Pages::new(0).ok_or(NO_MEMORY)?, 0),
    };
    service.call(
        function::WRITE,
        &[
            Parameter::Long(asked),
            Parameter::Number(format),
            Parameter::Data(&pages, size, Way::ToHost),
        ],
    )
}

/// Attends to the message that `waiting` has announced. Returns whether it knew it.
fn attend(service: &Service, waiting: &Host, seen: &mut u32) -> Result<bool> {
    match number(waiting, 0) {
        message::FORMATS => {
            let asked = [Parameter::Number(message::FORMATS), Parameter::Number(0)];
            service.call(function::GET_MESSAGE, &asked)?;
            let offered = number(service.host, 1);
            let text = read_if(service, offered, TEXT)?.map(|text| {
                let units = text.as_chunks().0.iter();
                let units = units.map(|&unit| u16::from_le_bytes(unit));
                units.take_while(|&unit| unit != 0).collect::<Vec<u16>>()
            });
            let image = read_if(service, offered, IMAGE)?;
            if text.is_some() || image.is_some() {
                *seen = window::replace_clipboard(text.as_deref(), image);
            }
        }
        message::READ => {
            let asked = [Parameter::Long(message::READ as u64), Parameter::Number(0)];
            service.call(function::GET_MESSAGE, &asked)?;
            let (asked, format) = (long(service.host, 0), number(service.host, 1));
            if let Err(Failure::Lost) = write(service, asked, format) {
                return Err(Failure::Lost);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Passes what is copied from one side to the other, until something fails.
fn pass(service: &Service, waiting: &Host, seen: &mut u32) -> Result {
    service.call(
        function::REPORT_FEATURES,
        &[Parameter::Long(HAS_NUMBERS), Parameter::Long(ALWAYS)],
    )?;
    let wait_message = || {
        let parameters = [Parameter::Long(0), Parameter::Number(0)];
        service.start(waiting, function::WAIT_MESSAGE, &parameters);
    };
    wait_message();
    loop {
        if let Some(result) = ended(waiting) {
            result?;
            if !attend(service, waiting, seen)? {
                return Ok(());
            }
            wait_message();
        }
        let changes = window::clipboard_formats().1;
        if changes != *seen {
            *seen = changes;
            let kinds = [(window::TEXTS, TEXT), (window::IMAGES, IMAGE)];
            let present = kinds.iter().filter(|(own, _)| window::clipboard_has(own));
            let formats = present.fold(0, |all, (_, format)| all | format);
            if formats != 0 {
                let formats = Parameter::Number(formats);
                // It says no if it is off in that direction.
                if let Err(Failure::Lost) = service.call(function::REPORT_FORMATS, &[formats]) {
                    return Err(Failure::Lost);
                }
            }
        }
        scheduler::sleep_ms(EVERY_MS);
    }
}

/// Keeps connected to the service. If it is lost, as when a saved machine comes back, connects again.
pub fn serve(host: &Host) {
    // What there was before does not take the place of what the computer has.
    let mut seen = window::clipboard_formats().1;
    loop {
        // One for the calls, another that is waiting for messages and another to withdraw them.
        let lines = (Host::on(host.port, LINE_PAGES), host.another());
        let (Some(calls), Some(waiting)) = lines else {
            return;
        };
        if let Ok(service) = Service::connect(&calls, NAME) {
            _ = pass(&service, &waiting, &mut seen);
            if withdraw(&calls, host) {
                service.disconnect();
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
